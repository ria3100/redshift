// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! One end of a connection between a screen and the host. A thread sends and another reads, so a
//! slow other side keeps nobody waiting.

use std::collections::VecDeque;
use std::io::{BufReader, ErrorKind, Result, Write};
use std::net::Shutdown;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Weak};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

use redshift_os::local::UnixStream;
use redshift_os::wait::Reading;
pub use redshift_shape::Readable;
use serde::Serialize;

use crate::envelope::{Lane, Opened, Reader, Sealed, tell_came};
use crate::flow::{End, Flow};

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
    /// Takes turns with both, and only some of it is on its way at once, so that it holds up neither on
    /// a slow connection. What of it was not sent when the link is dropped never is.
    Bulk,
}

impl Way {
    fn lane(self) -> Lane {
        match self {
            Self::First => Lane::Pulse,
            Self::Beside => Lane::Shell,
            Self::InOrder | Self::Last => Lane::Main,
            Self::Bulk => Lane::Bulk,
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

/// What the sending thread gets.
enum Post<S> {
    Send(Way, Make<S>),
    /// For [`Way::Bulk`]. `None` if it cannot be sent.
    Bulk(Option<Sealed>),
    /// To look at the [`Flow`].
    Look,
}

fn bulk<S: Serialize>(message: &S, limit: usize) -> Option<Sealed> {
    Sealed::new(message, Lane::Bulk, limit)
}

/// Sends values of `S`. The connection ends when it is dropped, after what was sent before except
/// [`Way::Bulk`].
pub struct Link<S> {
    waiting: Arc<Sender<Post<S>>>,
    flow: Arc<Flow>,
    /// The most bytes of an envelope.
    limit: usize,
    sends: JoinHandle<()>,
    end: End,
}

/// Whose piece goes next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Beside,
    InOrder,
    Bulk,
}

/// What a link has yet to send.
struct Waiting<S> {
    from: Receiver<Post<S>>,
    flow: Arc<Flow>,
    first: VecDeque<Make<S>>,
    beside: VecDeque<Make<S>>,
    /// With how much was put beside until then, if it goes after that.
    in_order: VecDeque<(Option<u64>, Make<S>)>,
    bulk: VecDeque<Sealed>,
    /// How much was ever put beside, and how much of it was sent.
    put_beside: u64,
    sent_beside: u64,
    /// Those of which some was sent.
    begun_beside: Option<Sealed>,
    begun_in_order: Option<Sealed>,
    begun_bulk: Option<Sealed>,
    last: Turn,
    /// How many of [`Way::Bulk`] could not be sent, which was not told yet.
    unsent: usize,
    /// The most bytes of an envelope.
    limit: usize,
    /// What opens the connection for large ones was sent.
    is_open: bool,
    /// The link was dropped.
    is_over: bool,
}

impl<S: Serialize + Sent> Waiting<S> {
    fn new(from: Receiver<Post<S>>, flow: Arc<Flow>, limit: usize) -> Self {
        Self {
            from,
            flow,
            first: VecDeque::new(),
            beside: VecDeque::new(),
            in_order: VecDeque::new(),
            bulk: VecDeque::new(),
            put_beside: 0,
            sent_beside: 0,
            begun_beside: None,
            begun_in_order: None,
            begun_bulk: None,
            last: Turn::Bulk,
            unsent: 0,
            limit,
            is_open: false,
            is_over: false,
        }
    }

    fn put(&mut self, post: Post<S>) {
        let (way, make) = match post {
            Post::Send(way, make) => (way, make),
            Post::Bulk(Some(sealed)) => return self.bulk.push_back(sealed),
            Post::Bulk(None) => return self.unsent += 1,
            Post::Look => return self.flow.look(),
        };
        match way {
            Way::First => self.first.push_back(make),
            Way::Beside => {
                self.put_beside += 1;
                self.beside.push_back(make);
            }
            Way::InOrder => self.in_order.push_back((None, make)),
            Way::Last => self.in_order.push_back((Some(self.put_beside), make)),
            Way::Bulk => {
                let sealed = bulk(&make(), self.limit);
                self.flow.add(sealed.as_ref().map_or(0, Sealed::rest));
                self.put(Post::Bulk(sealed));
            }
        }
    }

    /// Something of it can go now. What opens the connection goes in order.
    fn has(&self, turn: Turn) -> bool {
        match turn {
            Turn::Beside => {
                self.is_open && (self.begun_beside.is_some() || !self.beside.is_empty())
            }
            Turn::InOrder => {
                let is_due =
                    |after: &Option<u64>| after.is_none_or(|count| count <= self.sent_beside);
                let next = self.in_order.front();
                self.begun_in_order.is_some() || next.is_some_and(|(after, _)| is_due(after))
            }
            Turn::Bulk => {
                self.is_open
                    && (self.begun_bulk.is_some() || !self.bulk.is_empty())
                    && self.flow.has_room_on_way(Instant::now())
            }
        }
    }

    /// The first after the last one that has something.
    fn turn(&self) -> Option<Turn> {
        let order = match self.last {
            Turn::Bulk => [Turn::Beside, Turn::InOrder, Turn::Bulk],
            Turn::Beside => [Turn::InOrder, Turn::Bulk, Turn::Beside],
            Turn::InOrder => [Turn::Bulk, Turn::Beside, Turn::InOrder],
        };
        order.into_iter().find(|turn| self.has(*turn))
    }

    fn begun(&mut self, turn: Turn) -> &mut Option<Sealed> {
        match turn {
            Turn::Beside => &mut self.begun_beside,
            Turn::InOrder => &mut self.begun_in_order,
            Turn::Bulk => &mut self.begun_bulk,
        }
    }

    /// The other side waits to hear what of [`Way::Bulk`] came. Not any more after the end: it could
    /// go on sending.
    fn has_to_tell(&self) -> bool {
        !self.is_over && self.flow.has_to_tell()
    }

    /// Takes in what came meanwhile, and waits for something if there is nothing to send. Returns
    /// whether more can be sent.
    fn wait(&mut self) -> bool {
        loop {
            match self.from.try_recv() {
                Ok(next) => self.put(next),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.is_over = true;
                    self.bulk.clear();
                    self.begun_bulk = None;
                    break;
                }
            }
        }
        let has_any = self.unsent > 0 || self.has_to_tell() || !self.first.is_empty();
        if !has_any && self.turn().is_none() {
            let Ok(next) = self.from.recv() else {
                return false;
            };
            self.put(next);
        }
        true
    }

    /// Sends one piece. `Ok(false)` if what was to be sent cannot be.
    fn send_piece(&mut self, to: &mut impl Write) -> Result<bool> {
        if self.has_to_tell() {
            tell_came(self.flow.tell(), to)?;
            return Ok(true);
        }
        if self.unsent > 0 {
            self.unsent -= 1;
            return Ok(false);
        }
        if let Some(make) = self.first.pop_front() {
            let sealed = self.seal(Way::First, make);
            return sealed.map_or(Ok(false), |mut sealed| {
                sealed.send_piece(to)?;
                Ok(true)
            });
        }
        let Some(turn) = self.turn() else {
            return Ok(true);
        };
        self.last = turn;
        let begun = self.begun(turn).take();
        let sealed = begun.or_else(|| {
            let (way, make) = match turn {
                Turn::Bulk => return self.bulk.pop_front(),
                Turn::Beside => (Way::Beside, self.beside.pop_front()?),
                Turn::InOrder => (Way::InOrder, self.in_order.pop_front()?.1),
            };
            self.seal(way, make)
        });
        let mut is_done = true;
        let is_sealed = sealed.is_some();
        if let Some(mut sealed) = sealed {
            let rest = sealed.rest();
            is_done = sealed.send_piece(to)?;
            if turn == Turn::Bulk {
                self.flow.sent(rest - sealed.rest());
            }
            if !is_done {
                *self.begun(turn) = Some(sealed);
            }
        }
        if turn == Turn::Beside && is_done {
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
        let flow = Arc::new(Flow::new());
        let outlet = Outlet {
            waiting: Arc::downgrade(&link),
            flow: flow.clone(),
            limit: sent,
        };
        let hear = Arc::new(hear);
        let (mut to, from) = (stream.try_clone()?, stream.try_clone()?);
        let tell = hear.clone();
        let ends = [(); 3].map(|()| End(flow.clone()));
        let [end, end_of_sending, end_of_reading] = ends;
        let of_sending = flow.clone();
        let sends = Builder::new().name("link-out".into()).spawn(move || {
            let _end = end_of_sending;
            let mut waiting = Waiting::new(waiting, of_sending, sent);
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
            let _end = end_of_reading;
            let mut from = BufReader::new(match watch {
                Some(watch) => {
                    let asks = outlet.clone();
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
                if outlet.flow.came_here(reader.take_bulk()) {
                    outlet.post(Post::Look);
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
                    Opened::Came(bytes) => {
                        if outlet.flow.came_there(bytes, Instant::now()) {
                            outlet.post(Post::Look);
                        }
                        continue;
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
            flow,
            limit: sent,
            sends,
            end,
        })
    }

    /// To send from another thread.
    pub fn outlet(&self) -> Outlet<S> {
        Outlet {
            waiting: Arc::downgrade(&self.waiting),
            flow: self.flow.clone(),
            limit: self.limit,
        }
    }

    pub fn send(&self, message: S) {
        let way = message.way();
        // If the connection ended, that is heard.
        let _ = self
            .waiting
            .send(Post::Send(way, Box::new(move || message)));
    }

    /// `make` runs on the link's thread, and everything waits for it. What it makes goes in order.
    pub fn send_made(&self, make: impl FnOnce() -> S + Send + 'static) {
        let _ = self.waiting.send(Post::Send(Way::InOrder, Box::new(make)));
    }

    /// Ends the connection, and waits until what was sent before has left. Not longer than
    /// `patience`: the other side may not take it.
    pub fn finish(self, patience: Duration) {
        drop(self.waiting);
        drop(self.end);
        let start = Instant::now();
        while !self.sends.is_finished() && start.elapsed() < patience {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Sends through a [`Link`], which does not last longer for it. After its end, nothing is sent.
pub struct Outlet<S> {
    waiting: Weak<Sender<Post<S>>>,
    flow: Arc<Flow>,
    /// The most bytes of an envelope.
    limit: usize,
}

impl<S> Clone for Outlet<S> {
    fn clone(&self) -> Self {
        Self {
            waiting: self.waiting.clone(),
            flow: self.flow.clone(),
            limit: self.limit,
        }
    }
}

impl<S> Outlet<S> {
    fn post(&self, post: Post<S>) -> bool {
        let waiting = self.waiting.upgrade();
        waiting.is_some_and(|waiting| waiting.send(post).is_ok())
    }
}

impl<S: Serialize + Sent + Send + 'static> Outlet<S> {
    pub fn send(&self, message: S) {
        self.post(Post::Send(message.way(), Box::new(move || message)));
    }

    /// Sends it as [`Way::Bulk`], and waits for that as long as much else of it waits: for a thread
    /// that makes one after another. Returns whether the connection is still there.
    pub fn send_in_turn(&self, message: &S) -> bool {
        let sealed = bulk(message, self.limit);
        self.flow
            .add_in_turn(sealed.as_ref().map_or(0, Sealed::rest))
            && self.post(Post::Bulk(sealed))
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
                Some(b'#') => Way::Bulk,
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
            to.send(Post::Send(text.way(), make)).unwrap();
        }
        let flow = Arc::new(Flow::new());
        let mut waiting = Waiting::new(from, flow.clone(), 1 << 20);
        let mut reader = Reader::new(1 << 20);
        reader.take_large();
        let mut order = Vec::new();
        assert!(waiting.wait());
        while !waiting.first.is_empty() || waiting.turn().is_some() {
            let mut piece = Vec::new();
            assert!(waiting.send_piece(&mut piece).unwrap());
            flow.came_there(usize::MAX, Instant::now());
            order.push(match reader.next(&mut &piece[..], Said::read).unwrap() {
                Opened::Whole(Said(text)) => text.chars().take(2).collect(),
                Opened::Part(lane) => format!("{lane:?}"),
                Opened::Unreadable | Opened::Unknown(_) | Opened::Came(_) => panic!(),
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
    fn what_is_large_takes_its_turn_and_a_lane_without_anything_is_left_out() {
        let all = ["open".into(), large("#a", 3), large("1", 3), "#b".into()];
        let all = [&all[..], &[large("|", 3), "!".into()]].concat();
        let expected = [
            "!", "op", "Bulk", "Shell", "Main", "Bulk", "Shell", "Main", "#a", "|x", "1x", "#b",
        ];
        assert_eq!(order(&all), expected);
        let all = ["open".into(), large("#a", 3), "1".into()];
        assert_eq!(order(&all), ["op", "Bulk", "1", "Bulk", "#a"]);
        let all = ["#a", "1", "open"].map(Said::from);
        assert_eq!(order(&all), ["1", "op", "#a"], "it waits for that");
    }

    /// Pieces of something large, before something else is sent.
    const BEFORE: usize = 3;
    /// Those of it that can come before what was sent later: what may be on its way after so many, and
    /// the turns of the others.
    const AFTER: usize = 2 * BEFORE + 3;
    const LONG: usize = 200;

    /// A link that sends something large of which a few pieces came, and the other end to read by hand.
    fn in_something_large() -> (Link<Said>, BufReader<UnixStream>, Reader) {
        let (one, other) = UnixStream::pair().unwrap();
        let (here, _heard) = link(&one, (LONG * PIECE, LIMITS.1));
        here.send("open".into());
        here.send(large("#", LONG));
        let (mut from, mut reader) = (BufReader::new(other), Reader::new(LONG * PIECE));
        reader.take_large();
        assert_eq!(
            reader.next(&mut from, Said::read).unwrap(),
            Opened::Whole("open".into())
        );
        for _ in 0..BEFORE {
            let opened = reader.next(&mut from, Said::read).unwrap();
            assert_eq!(opened, Opened::Part(Lane::Bulk));
            tell(&from, &mut reader);
        }
        (here, from, reader)
    }

    /// As the link of the other side would.
    fn tell(from: &BufReader<UnixStream>, reader: &mut Reader) {
        let mut rest = reader.take_bulk();
        while rest > 0 {
            let bytes = u16::try_from(rest).unwrap_or(u16::MAX);
            tell_came(bytes, &mut from.get_ref()).unwrap();
            rest -= usize::from(bytes);
        }
    }

    #[test]
    fn only_some_is_on_its_way_until_the_other_side_tells_that_it_came() {
        let (here, mut from, mut reader) = in_something_large();
        let mut pieces = 0;
        // Nothing of this is told. What goes in order still comes, however long that lasts.
        for number in 0..LONG {
            here.send(Said(number.to_string()));
            loop {
                match reader.next(&mut from, Said::read).unwrap() {
                    Opened::Whole(said) => break assert_eq!(said, Said(number.to_string())),
                    opened => assert_eq!(opened, Opened::Part(Lane::Bulk)),
                }
                pieces += 1;
            }
        }
        assert!((1..=2 * BEFORE).contains(&pieces), "{pieces} came");
        tell(&from, &mut reader);
        while let Opened::Part(_) = reader.next(&mut from, Said::read).unwrap() {
            tell(&from, &mut reader);
        }
    }

    #[test]
    fn two_links_tell_each_other_what_came() {
        let (one, other) = UnixStream::pair().unwrap();
        let links = [link(&one, LIMITS), link(&other, LIMITS)];
        let bulk = large("#", 20);
        for (here, _) in &links {
            here.send("open".into());
            here.send(bulk.clone());
        }
        for (_, heard) in &links {
            for said in ["open".into(), bulk.clone()] {
                assert_eq!(heard.recv_timeout(PATIENCE), Ok(Heard::Message(said)));
            }
        }
    }

    #[test]
    fn a_link_that_is_dropped_does_not_keep_on_telling_what_came() {
        let (to, from) = channel::<Post<Said>>();
        let flow = Arc::new(Flow::new());
        let mut waiting = Waiting::new(from, flow.clone(), LIMITS.0);
        flow.came_here(1);
        assert!(waiting.wait());
        drop(to);
        assert!(!waiting.wait());
    }

    #[test]
    fn a_thread_that_sends_in_turn_ends_with_the_connection() {
        // Each leaves open what it returns.
        type Left = (Option<Link<Said>>, Option<UnixStream>);
        let ends: [fn(Link<Said>, UnixStream) -> Left; 3] = [
            // The sending still waits for the other side.
            |here, other| {
                here.finish(Duration::ZERO);
                (None, Some(other))
            },
            |here, other| {
                drop(here);
                (None, Some(other))
            },
            // The owner of the link did not hear of it yet.
            |here, other| {
                drop(other);
                (Some(here), None)
            },
        ];
        for end in ends {
            let (one, other) = UnixStream::pair().unwrap();
            let (here, _heard) = link(&one, LIMITS);
            here.send("open".into());
            let outlet = here.outlet();
            let (done, is_done) = channel();
            std::thread::spawn(move || {
                let mut count = 0;
                while outlet.send_in_turn(&large("#", 4)) {
                    count += 1;
                }
                done.send(count).unwrap();
            });
            let nobody_reads = Duration::from_millis(50);
            assert!(is_done.recv_timeout(nobody_reads).is_err());
            let start = Instant::now();
            let _left = end(here, other);
            let count = is_done.recv_timeout(PATIENCE).unwrap();
            assert!((1..=4).contains(&count), "{count} without room");
            assert!(start.elapsed() < PATIENCE / 2);
        }
    }

    #[test]
    fn something_large_on_its_way_holds_up_nothing_else() {
        let (here, mut from, mut reader) = in_something_large();
        let others = ["|line", "draft", ".bye", "!are you there"].map(Said::from);
        for other in others.clone() {
            here.send(other);
        }
        let mut came = Vec::new();
        let mut pieces = 0;
        while came.len() < others.len() {
            match reader.next(&mut from, Said::read).unwrap() {
                Opened::Whole(said) => came.push(said),
                opened => {
                    assert_eq!(opened, Opened::Part(Lane::Bulk));
                    tell(&from, &mut reader);
                    pieces += 1;
                }
            }
        }
        assert!(others.iter().all(|other| came.contains(other)), "{came:?}");
        assert!(pieces <= AFTER, "{pieces} came before");
    }

    #[test]
    fn a_link_that_is_dropped_sends_the_rest_but_nothing_large() {
        let (here, mut from, mut reader) = in_something_large();
        here.send("#later".into());
        here.send("bye".into());
        drop(here);
        let mut opened = Vec::new();
        while let Ok(next) = reader.next(&mut from, Said::read) {
            opened.push(next);
        }
        assert_eq!(opened.last(), Some(&Opened::Whole("bye".into())));
        assert!(opened.len() <= AFTER, "{} came", opened.len());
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
