// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! One end of a connection between a screen and the host. A thread sends and another reads, so a
//! slow other side keeps nobody waiting.

use std::collections::VecDeque;
use std::io::{BufReader, ErrorKind, Result, Write};
use std::net::Shutdown;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

use redshift_os::local::UnixStream;
use redshift_os::wait::Reading;
pub use redshift_shape::Readable;
use serde::Serialize;

use crate::envelope::{Lane, Opened, Reader, Sealed};

/// How something is sent.
pub trait Sent {
    /// What the other side sends.
    type Answer;

    /// What it goes with.
    fn way(&self) -> Way {
        Way::InOrder
    }

    /// After it, what follows can be large. Each side says so once.
    fn opens(&self) -> bool {
        false
    }

    /// What the link of the other side answers by itself, even if nobody there has time. It is not
    /// heard there then.
    fn answer(&self) -> Option<Self::Answer> {
        None
    }
}

/// Finds out that the other side is gone where nobody tells of that, as over a network. Anything that
/// comes shows that it is there.
pub struct Watch<S> {
    /// Between looks at whether something came.
    pub step: Duration,
    /// After so many without anything, `question` is sent, and after so many the connection ends.
    pub asks: u32,
    pub ends: u32,
    /// To be answered by the other side's link.
    pub question: fn() -> S,
}

/// What is sent the same way stays in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Before all else that waits.
    First,
    /// Takes turns with what goes in order.
    Beside,
    InOrder,
    /// In order, and after all that was sent beside it before.
    Last,
}

impl Way {
    fn lane(self) -> Lane {
        match self {
            Self::First => Lane::Pulse,
            Self::Beside => Lane::Shell,
            Self::InOrder | Self::Last => Lane::Main,
        }
    }
}

/// What comes through a [`Link`], in the order it was sent the same [`Way`].
#[derive(Debug, PartialEq, Eq)]
pub enum Heard<R> {
    Message(R),
    /// Some of what goes in order, of which more has to come, or something of a later version there,
    /// which is not for this one.
    Part,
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
    waiting: Arc<Sender<(Way, Make<S>)>>,
    sends: JoinHandle<()>,
}

/// What a link has yet to send.
struct Waiting<S> {
    from: Receiver<(Way, Make<S>)>,
    first: VecDeque<Make<S>>,
    beside: VecDeque<Make<S>>,
    /// With how much was put beside until then, if it goes after that.
    in_order: VecDeque<(Option<u64>, Make<S>)>,
    /// How much was ever put beside, and how much of it was sent.
    put_beside: u64,
    sent_beside: u64,
    /// Those of which some was sent.
    begun_beside: Option<Sealed>,
    begun_in_order: Option<Sealed>,
    was_beside: bool,
    /// The most bytes of an envelope.
    limit: usize,
    /// What opens the connection for large ones was sent.
    is_open: bool,
}

impl<S: Serialize + Sent> Waiting<S> {
    fn new(from: Receiver<(Way, Make<S>)>, limit: usize) -> Self {
        Self {
            from,
            first: VecDeque::new(),
            beside: VecDeque::new(),
            in_order: VecDeque::new(),
            put_beside: 0,
            sent_beside: 0,
            begun_beside: None,
            begun_in_order: None,
            was_beside: false,
            limit,
            is_open: false,
        }
    }

    fn put(&mut self, (way, make): (Way, Make<S>)) {
        match way {
            Way::First => self.first.push_back(make),
            Way::Beside => {
                self.put_beside += 1;
                self.beside.push_back(make);
            }
            Way::InOrder => self.in_order.push_back((None, make)),
            Way::Last => self.in_order.push_back((Some(self.put_beside), make)),
        }
    }

    /// Something beside can go now. What opens the connection is in the other lane.
    fn has_beside(&self) -> bool {
        self.is_open && (self.begun_beside.is_some() || !self.beside.is_empty())
    }

    /// Something in order can go now.
    fn has_in_order(&self) -> bool {
        let is_due = |after: &Option<u64>| after.is_none_or(|count| count <= self.sent_beside);
        let next = self.in_order.front();
        self.begun_in_order.is_some() || next.is_some_and(|(after, _)| is_due(after))
    }

    /// Takes in what came meanwhile, and waits for something if there is nothing to send. Returns
    /// whether there is.
    fn wait(&mut self) -> bool {
        while let Ok(next) = self.from.try_recv() {
            self.put(next);
        }
        if self.first.is_empty() && !self.has_beside() && !self.has_in_order() {
            let Ok(next) = self.from.recv() else {
                return false;
            };
            self.put(next);
        }
        true
    }

    /// Sends one piece. `Ok(false)` if what was to be sent cannot be.
    fn send_piece(&mut self, to: &mut impl Write) -> Result<bool> {
        if let Some(make) = self.first.pop_front() {
            let sealed = self.seal(Way::First, make);
            return sealed.map_or(Ok(false), |mut sealed| {
                sealed.send_piece(to)?;
                Ok(true)
            });
        }
        let is_beside = self.has_beside() && !(self.was_beside && self.has_in_order());
        self.was_beside = is_beside;
        let begun = if is_beside {
            self.begun_beside.take()
        } else {
            self.begun_in_order.take()
        };
        let sealed = begun.or_else(|| {
            let (way, make) = if is_beside {
                (Way::Beside, self.beside.pop_front()?)
            } else {
                (Way::InOrder, self.in_order.pop_front()?.1)
            };
            self.seal(way, make)
        });
        let mut is_done = true;
        let is_sealed = sealed.is_some();
        if let Some(mut sealed) = sealed {
            is_done = sealed.send_piece(to)?;
            if !is_done {
                let begun = if is_beside {
                    &mut self.begun_beside
                } else {
                    &mut self.begun_in_order
                };
                *begun = Some(sealed);
            }
        }
        if is_beside && is_done {
            self.sent_beside += 1;
        }
        Ok(is_sealed)
    }

    /// `None` if it cannot be sent, or not yet.
    fn seal(&mut self, way: Way, make: Make<S>) -> Option<Sealed> {
        let value = make();
        let sealed = Sealed::new(&value, way.lane(), self.limit)?;
        self.is_open |= value.opens();
        (self.is_open || !sealed.is_large()).then_some(sealed)
    }
}

impl<S: Serialize + Sent + Send + 'static> Link<S> {
    /// `sent` and `read` are the most bytes of an envelope in each direction. The connection ends if
    /// `trusts` is false after something came, or by `watch`. It and `hear` run on the link's threads.
    ///
    /// # Errors
    ///
    /// There is no room for another thread or file.
    pub fn new<R: Readable + Sent<Answer = S>>(
        stream: &UnixStream,
        (sent, read): (usize, usize),
        watch: Option<Watch<S>>,
        trusts: impl Fn(&UnixStream) -> bool + Send + 'static,
        hear: impl Fn(Heard<R>) + Send + Sync + 'static,
    ) -> Result<Self> {
        let (link, waiting) = channel();
        let link = Arc::new(link);
        let outlet = Outlet(Arc::downgrade(&link));
        let hear = Arc::new(hear);
        let (mut to, from) = (stream.try_clone()?, stream.try_clone()?);
        let tell = hear.clone();
        let sends = Builder::new().name("link-out".into()).spawn(move || {
            let mut waiting = Waiting::new(waiting, sent);
            while waiting.wait() {
                match waiting.send_piece(&mut to) {
                    Ok(true) => {}
                    Ok(false) => tell(Heard::Unsent),
                    Err(_) => break,
                }
            }
            // Ends the reading too.
            let _ = to.shutdown(Shutdown::Both);
        })?;
        Builder::new().name("link-in".into()).spawn(move || {
            let mut from = BufReader::new(match watch {
                Some(watch) => {
                    let asks = Outlet(outlet.0.clone());
                    Reading::watched(from, watch.step, move |steps| {
                        if steps == watch.asks {
                            asks.send((watch.question)());
                        }
                        steps < watch.ends
                    })
                }
                None => Reading::new(from),
            });
            let mut reader = Reader::new(read);
            loop {
                let opened = match reader.next(&mut from, R::read) {
                    Ok(opened) => opened,
                    Err(error) => {
                        if error.kind() == ErrorKind::TimedOut {
                            // The sending may wait for the other side, too.
                            let _ = from.get_ref().stream().shutdown(Shutdown::Both);
                        }
                        break;
                    }
                };
                if !trusts(from.get_ref().stream()) {
                    break;
                }
                hear(match opened {
                    Opened::Whole(message) => {
                        if message.opens() {
                            reader.take_large();
                        }
                        if let Some(answer) = message.answer() {
                            outlet.send(answer);
                            continue;
                        }
                        Heard::Message(message)
                    }
                    Opened::Unreadable => Heard::Unreadable,
                    Opened::Part(Lane::Main) | Opened::Unknown(Lane::Main) => Heard::Part,
                    // It does not come by the main thread, so it says nothing of that.
                    Opened::Part(_) | Opened::Unknown(_) => continue,
                });
            }
            hear(Heard::Closed);
        })?;
        Ok(Self {
            waiting: link,
            sends,
        })
    }

    /// To send from another thread.
    pub fn outlet(&self) -> Outlet<S> {
        Outlet(Arc::downgrade(&self.waiting))
    }

    pub fn send(&self, message: S) {
        let way = message.way();
        // If the connection ended, that is heard.
        let _ = self.waiting.send((way, Box::new(move || message)));
    }

    /// `make` runs on the link's thread, and everything waits for it. What it makes goes in order.
    pub fn send_made(&self, make: impl FnOnce() -> S + Send + 'static) {
        let _ = self.waiting.send((Way::InOrder, Box::new(make)));
    }

    /// Ends the connection, and waits until what was sent before has left. Not longer than
    /// `patience`: the other side may not take it.
    pub fn finish(self, patience: Duration) {
        drop(self.waiting);
        let start = Instant::now();
        while !self.sends.is_finished() && start.elapsed() < patience {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Sends through a [`Link`], which does not last longer for it. After its end, nothing is sent.
pub struct Outlet<S>(Weak<Sender<(Way, Make<S>)>>);

impl<S: Sent + Send + 'static> Outlet<S> {
    pub fn send(&self, message: S) {
        if let Some(waiting) = self.0.upgrade() {
            let _ = waiting.send((message.way(), Box::new(move || message)));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use super::*;
    use crate::envelope::PIECE;

    const LIMITS: (usize, usize) = (1 << 20, 1 << 20);
    const PATIENCE: Duration = Duration::from_secs(10);

    /// Its first letter says how it goes.
    #[derive(Debug, Clone, PartialEq, Serialize)]
    struct Said(String);

    impl From<&str> for Said {
        fn from(text: &str) -> Self {
            Self(text.into())
        }
    }

    impl Readable for Said {
        fn read(bytes: &[u8]) -> serde_json::Result<Self> {
            serde_json::from_slice(bytes).map(Self)
        }
    }

    impl Sent for Said {
        type Answer = Self;

        fn answer(&self) -> Option<Self> {
            (self.0 == "!are you there").then(|| "!yes".into())
        }

        fn way(&self) -> Way {
            match self.0.as_bytes().first() {
                Some(b'!') => Way::First,
                Some(b'|') => Way::Beside,
                Some(b'.') => Way::Last,
                _ => Way::InOrder,
            }
        }

        fn opens(&self) -> bool {
            self.0 == "open"
        }
    }

    /// What the link would send, piece by piece, if all of it waited.
    fn order(all: &[Said]) -> Vec<String> {
        let (to, from) = channel();
        for text in all {
            let make: Make<Said> = Box::new({
                let text = text.clone();
                move || text
            });
            to.send((text.way(), make)).unwrap();
        }
        drop(to);
        let mut waiting = Waiting::new(from, 1 << 20);
        let mut reader = Reader::new(1 << 20);
        reader.take_large();
        let mut order = Vec::new();
        while waiting.wait() {
            let mut piece = Vec::new();
            assert!(waiting.send_piece(&mut piece).unwrap());
            order.push(match reader.next(&mut &piece[..], Said::read).unwrap() {
                Opened::Whole(Said(text)) => text.chars().take(2).collect(),
                Opened::Part(lane) => format!("{lane:?}"),
                Opened::Unreadable | Opened::Unknown(_) => panic!(),
            });
        }
        order
    }

    fn large(name: &str, pieces: usize) -> Said {
        Said(format!("{name}{}", "x".repeat((pieces - 1) * PIECE)))
    }

    #[test]
    fn a_shell_and_the_rest_take_turns_and_a_pulse_goes_first() {
        let all = ["open".into(), large("|a", 3), large("1a", 3)];
        let all = [&all[..], &["2".into(), "|b".into(), "!".into()]].concat();
        let expected = [
            "!", "op", "Shell", "Main", "Shell", "Main", "|a", "1a", "|b", "2",
        ];
        assert_eq!(order(&all), expected);
    }

    #[test]
    fn what_goes_last_waits_for_all_before_it_and_for_no_more() {
        let all = ["open".into(), large("|a", 4), "1".into(), ".".into()];
        let all = [&all[..], &["2".into(), "|b".into(), "|c".into()]].concat();
        let expected = [
            "op", "Shell", "1", "Shell", "Shell", "|a", ".", "|b", "2", "|c",
        ];
        assert_eq!(order(&all), expected);
    }

    fn link(stream: &UnixStream, limits: (usize, usize)) -> (Link<Said>, Receiver<Heard<Said>>) {
        watched(stream, limits, None)
    }

    fn watched(
        stream: &UnixStream,
        limits: (usize, usize),
        watch: Option<Watch<Said>>,
    ) -> (Link<Said>, Receiver<Heard<Said>>) {
        let (hear, heard) = channel();
        let hear = move |what| drop(hear.send(what));
        let link = Link::new(stream, limits, watch, |_| true, hear).unwrap();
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
            here.send(Said(format!("{number}{}", " ".repeat(10_000))));
        }
        drop(here);
        for number in 0..200 {
            let Heard::Message(Said(text)) = heard.recv_timeout(PATIENCE).unwrap() else {
                panic!("{number}");
            };
            assert_eq!(text.trim_end(), number.to_string());
        }
        assert_eq!(heard.recv_timeout(PATIENCE), Ok(Heard::Closed));
    }

    /// How many connections at once, and how often, for the one in a hundred that is not told.
    const AT_ONCE: usize = 16;
    const TIMES: usize = 300;

    #[test]
    fn the_end_is_heard_right_after_the_last_message() {
        std::thread::scope(|scope| {
            for _ in 0..AT_ONCE {
                scope.spawn(|| {
                    for _ in 0..TIMES {
                        let (one, other) = UnixStream::pair().unwrap();
                        let (_there, heard) = link(&other, LIMITS);
                        let (here, _heard) = link(&one, LIMITS);
                        here.send("last".into());
                        drop(here);
                        let last = Heard::Message("last".into());
                        assert_eq!(heard.recv_timeout(PATIENCE), Ok(last));
                        assert_eq!(heard.recv_timeout(PATIENCE), Ok(Heard::Closed));
                    }
                });
            }
        });
    }

    #[test]
    fn what_is_large_waits_until_the_connection_is_open() {
        let (one, other) = UnixStream::pair().unwrap();
        let (here, own) = link(&one, LIMITS);
        let (_there, heard) = link(&other, LIMITS);
        here.send(large("0", 2));
        assert_eq!(own.recv_timeout(PATIENCE), Ok(Heard::Unsent));
        here.send("open".into());
        here.send(large("|", 2));
        here.send(large("1", 2));
        let mut all = Vec::new();
        while all.len() < 4 {
            all.push(heard.recv_timeout(PATIENCE).unwrap());
        }
        // The two may have come in turns, or one after another.
        assert_eq!(all[0], Heard::Message("open".into()));
        assert_eq!(all.iter().filter(|it| **it == Heard::Part).count(), 1);
        for text in [large("|", 2), large("1", 2)] {
            assert!(all.contains(&Heard::Message(text)));
        }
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
            let expected = Heard::Message(text.into());
            assert_eq!(heard.recv_timeout(PATIENCE), Ok(expected));
        }
        assert_eq!(heard.recv_timeout(PATIENCE), Ok(Heard::Closed));
    }

    const WATCH: Watch<Said> = Watch {
        step: Duration::from_millis(20),
        asks: 2,
        ends: 50,
        question: || "!are you there".into(),
    };

    #[test]
    fn who_is_there_answers_by_itself_and_the_connection_stays() {
        let (one, other) = UnixStream::pair().unwrap();
        let (here, own) = watched(&one, LIMITS, Some(WATCH));
        let (_there, heard) = link(&other, LIMITS);
        for _ in 0..3 {
            let yes = Heard::Message("!yes".into());
            assert_eq!(own.recv_timeout(PATIENCE), Ok(yes));
        }
        here.send("last".into());
        let last = Heard::Message("last".into());
        assert_eq!(
            heard.recv_timeout(PATIENCE),
            Ok(last),
            "nobody has to answer"
        );
    }

    #[test]
    fn a_connection_ends_if_nothing_comes_even_if_the_other_side_takes_nothing() {
        let (one, other) = UnixStream::pair().unwrap();
        let watch = Watch { ends: 4, ..WATCH };
        let (here, own) = watched(&one, LIMITS, Some(watch));
        // More than the socket holds.
        here.send("open".into());
        here.send(large("0", 30));
        assert_eq!(own.recv_timeout(PATIENCE), Ok(Heard::Closed));
        let start = Instant::now();
        here.finish(PATIENCE);
        assert!(start.elapsed() < PATIENCE, "it still sends");
        drop(other);
    }

    #[test]
    fn who_is_watched_is_asked_once_in_a_silence() {
        let (one, other) = UnixStream::pair().unwrap();
        let watch = Watch { ends: 8, ..WATCH };
        let (_here, own) = watched(&one, LIMITS, Some(watch));
        assert_eq!(own.recv_timeout(PATIENCE), Ok(Heard::Closed));
        let mut from = BufReader::new(&other);
        let mut reader = Reader::new(1 << 20);
        let Ok(Opened::Whole(question)) = reader.next(&mut from, Said::read) else {
            panic!("it does not ask");
        };
        assert_eq!(question, "!are you there".into());
        assert!(reader.next(&mut from, Said::read).is_err());
    }

    #[test]
    fn a_link_that_watches_ends_when_it_is_dropped() {
        let (one, other) = UnixStream::pair().unwrap();
        let (here, _own) = watched(&one, LIMITS, Some(WATCH));
        let (_there, heard) = link(&other, LIMITS);
        drop(here);
        assert_eq!(heard.recv_timeout(PATIENCE), Ok(Heard::Closed));
    }

    #[test]
    fn what_goes_wrong_is_told_and_the_rest_goes_on() {
        let (one, other) = UnixStream::pair().unwrap();
        let (here, own) = link(&one, (16, 16));
        let (_there, heard) = link(&other, LIMITS);
        here.send(Said("x".repeat(100)));
        here.send("next".into());
        assert_eq!(own.recv_timeout(PATIENCE), Ok(Heard::Unsent));
        let next = Heard::Message("next".into());
        assert_eq!(heard.recv_timeout(PATIENCE), Ok(next));
        let mut raw = &other;
        raw.write_all(&[0, 0, 0, 1, b'{', 0, 0]).unwrap();
        assert_eq!(own.recv_timeout(PATIENCE), Ok(Heard::Unreadable));
        other.shutdown(Shutdown::Both).unwrap();
        assert_eq!(own.recv_timeout(PATIENCE), Ok(Heard::Closed), "it is cut");
    }
}
