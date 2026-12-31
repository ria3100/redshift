// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! One end of a connection between a screen and the host. A thread sends and another reads, so a
//! slow other side keeps nobody waiting.

use std::io::{BufReader, Result};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Weak};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::envelope;

/// What comes through a [`Link`], in the order it was sent.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard<R> {
    Message(R),
    /// Something could not be read.
    Unreadable,
    /// Something of this side could not be sent.
    Unsent,
    /// Nothing more comes.
    Closed,
}

type Make<S> = Box<dyn FnOnce() -> S + Send>;

/// Sends values of `S`. The connection ends when it is dropped, after what was sent before.
pub struct Link<S> {
    waiting: Arc<Sender<Make<S>>>,
    sends: JoinHandle<()>,
}

impl<S: Serialize + 'static> Link<S> {
    /// `sent` and `read` are the most bytes of an envelope in each direction. The connection ends if
    /// `trusts` is false after something came. It and `hear` run on the link's threads.
    ///
    /// # Errors
    ///
    /// There is no room for another thread or file.
    pub fn new<R: DeserializeOwned>(
        stream: &UnixStream,
        (sent, read): (usize, usize),
        trusts: impl Fn(&UnixStream) -> bool + Send + 'static,
        hear: impl Fn(Heard<R>) + Send + Sync + 'static,
    ) -> Result<Self> {
        let (link, waiting) = channel::<Make<S>>();
        let hear = Arc::new(hear);
        let (mut to, from) = (stream.try_clone()?, stream.try_clone()?);
        let tell = hear.clone();
        let sends = Builder::new().name("link-out".into()).spawn(move || {
            for make in waiting {
                match envelope::seal(&make(), sent) {
                    Some(bytes) if envelope::send(&mut to, &bytes).is_err() => break,
                    Some(_) => {}
                    None => tell(Heard::Unsent),
                }
            }
            // Ends the reading too.
            let _ = to.shutdown(Shutdown::Both);
        })?;
        Builder::new().name("link-in".into()).spawn(move || {
            let mut from = BufReader::new(from);
            while let Ok(message) = envelope::open(&mut from, read)
                && trusts(from.get_ref())
            {
                hear(message.map_or(Heard::Unreadable, Heard::Message));
            }
            hear(Heard::Closed);
        })?;
        Ok(Self {
            waiting: Arc::new(link),
            sends,
        })
    }

    /// To send from another thread.
    #[cfg_attr(not(test), expect(dead_code, reason = "no shell sends yet"))]
    pub(crate) fn outlet(&self) -> Outlet<S> {
        Outlet(Arc::downgrade(&self.waiting))
    }

    pub fn send(&self, message: S)
    where
        S: Send,
    {
        self.send_made(move || message);
    }

    /// `make` runs on the link's thread. What is sent later waits for it.
    pub fn send_made(&self, make: impl FnOnce() -> S + Send + 'static) {
        // If the connection ended, that is heard.
        let _ = self.waiting.send(Box::new(make));
    }

    /// Ends the connection, and waits until what was sent before has left. Not longer than
    /// `patience`: the other side may not take it.
    pub(crate) fn finish(self, patience: Duration) {
        drop(self.waiting);
        let start = Instant::now();
        while !self.sends.is_finished() && start.elapsed() < patience {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Sends through a [`Link`], which does not last longer for it. After its end, nothing is sent.
#[cfg_attr(not(test), expect(dead_code, reason = "no shell sends yet"))]
pub(crate) struct Outlet<S>(Weak<Sender<Make<S>>>);

#[cfg_attr(not(test), expect(dead_code, reason = "no shell sends yet"))]
impl<S: Send + 'static> Outlet<S> {
    pub(crate) fn send(&self, message: S) {
        if let Some(waiting) = self.0.upgrade() {
            let _ = waiting.send(Box::new(move || message));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::sync::mpsc::Receiver;

    use super::*;

    const LIMITS: (usize, usize) = (1 << 20, 1 << 20);
    const PATIENCE: Duration = Duration::from_secs(10);

    fn link(
        stream: &UnixStream,
        limits: (usize, usize),
    ) -> (Link<String>, Receiver<Heard<String>>) {
        let (hear, heard) = channel();
        let link = Link::new(stream, limits, |_| true, move |what| drop(hear.send(what))).unwrap();
        (link, heard)
    }

    #[test]
    fn all_comes_in_order_and_then_the_end() {
        let (one, other) = UnixStream::pair().unwrap();
        let (here, _heard) = link(&one, LIMITS);
        let (_there, heard) = link(&other, LIMITS);
        here.send_made(|| {
            std::thread::sleep(Duration::from_millis(20));
            "0".into()
        });
        // More than the socket holds.
        for number in 1..200 {
            here.send(format!("{number}{}", " ".repeat(10_000)));
        }
        drop(here);
        for number in 0..200 {
            let Heard::Message(text) = heard.recv_timeout(PATIENCE).unwrap() else {
                panic!("{number}");
            };
            assert_eq!(text.trim_end(), number.to_string());
        }
        assert_eq!(heard.recv_timeout(PATIENCE), Ok(Heard::Closed));
    }

    #[test]
    fn an_outlet_sends_in_order_and_does_not_keep_the_connection() {
        let (one, other) = UnixStream::pair().unwrap();
        let (here, _own) = link(&one, LIMITS);
        let (_there, heard) = link(&other, LIMITS);
        let outlet = here.outlet();
        here.send("1".into());
        let outlet = std::thread::spawn(move || {
            outlet.send("2".into());
            outlet
        });
        let outlet = outlet.join().unwrap();
        here.send("3".into());
        drop(here);
        outlet.send("4".into());
        for text in ["1", "2", "3"] {
            let expected = Heard::Message(text.to_owned());
            assert_eq!(heard.recv_timeout(PATIENCE), Ok(expected));
        }
        assert_eq!(heard.recv_timeout(PATIENCE), Ok(Heard::Closed));
    }

    #[test]
    fn what_goes_wrong_is_told_and_the_rest_goes_on() {
        let (one, other) = UnixStream::pair().unwrap();
        let (here, own) = link(&one, (16, 16));
        let (_there, heard) = link(&other, LIMITS);
        here.send("x".repeat(100));
        here.send("next".into());
        assert_eq!(own.recv_timeout(PATIENCE), Ok(Heard::Unsent));
        let next = Heard::Message("next".to_owned());
        assert_eq!(heard.recv_timeout(PATIENCE), Ok(next));
        let mut raw = &other;
        raw.write_all(&[0, 0, 0, 1, b'{', 0, 0]).unwrap();
        assert_eq!(own.recv_timeout(PATIENCE), Ok(Heard::Unreadable));
        other.shutdown(Shutdown::Both).unwrap();
        assert_eq!(own.recv_timeout(PATIENCE), Ok(Heard::Closed), "it is cut");
    }
}
