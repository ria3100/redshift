// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Carries between a shell and the screens that watch it. One thread has the [`Carrier`] and never
//! waits for either side; all others ask it through a [`Line`], and do not wait for it either.

use std::collections::VecDeque;
use std::io::{ErrorKind, PipeReader, PipeWriter, Read, Result, Write, pipe};
use std::os::fd::{AsRawFd as _, BorrowedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use redshift_vt::{CellSize, Size};

use crate::controller::screen::ScreenId;
use crate::display::{Display, Fit, Told};

const CHUNK: usize = 64 * 1024;
/// Chunks read before the rest is looked after.
const MOST_CHUNKS: usize = 16;
/// Bytes of what the user typed or pasted that wait for a shell that does not read.
const MOST_INPUT: usize = 16 << 20;
/// The same, when answers to programs are to be added. One that asks and does not read the answers
/// cannot take the room of the user.
const MOST_ANSWERS: usize = 64 * 1024;

/// Sends a screen what it is told, with its number. It may not wait.
pub(crate) type Tell = Box<dyn Fn(u64, Told) + Send>;

enum Order {
    Enter(Vec<u8>),
    Fit(Fit),
    Watch(ScreenId, Tell),
    Unwatch(ScreenId),
    Shown(ScreenId, u64),
}

struct Shared {
    /// `None` once the carrier is gone.
    orders: Mutex<Option<Vec<Order>>>,
    wake: PipeWriter,
    /// There is something in the pipe, or the carrier is about to look.
    is_woken: AtomicBool,
}

impl Shared {
    fn orders(&self) -> MutexGuard<'_, Option<Vec<Order>>> {
        self.orders.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// All is done in the order it was asked for. Once the carrier is gone, nothing is.
#[derive(Clone)]
pub(crate) struct Line(Arc<Shared>);

impl Line {
    pub(crate) fn new(fit: &Fit) -> Result<(Self, Carrier)> {
        let display = Display::new(fit, Instant::now()).map_err(std::io::Error::other)?;
        let (woken, wake) = pipe()?;
        let shared = Arc::new(Shared {
            orders: Mutex::new(Some(Vec::new())),
            wake,
            is_woken: AtomicBool::new(false),
        });
        let carrier = Carrier {
            shared: shared.clone(),
            woken,
            display,
            tells: Vec::new(),
            input: VecDeque::new(),
            takes_input: true,
            chunk: vec![0; CHUNK],
        };
        Ok((Self(shared), carrier))
    }

    /// What the user typed or pasted.
    pub(crate) fn enter(&self, bytes: Vec<u8>) {
        self.order(Order::Enter(bytes));
    }

    pub(crate) fn fit(&self, fit: Fit) {
        self.order(Order::Fit(fit));
    }

    /// Sends the screen all there is and then what comes, also if it watched before.
    pub(crate) fn watch(&self, screen: ScreenId, tell: Tell) {
        self.order(Order::Watch(screen, tell));
    }

    pub(crate) fn unwatch(&self, screen: ScreenId) {
        self.order(Order::Unwatch(screen));
    }

    /// The screen shows what had this number, and all before it.
    pub(crate) fn shown(&self, screen: ScreenId, number: u64) {
        self.order(Order::Shown(screen, number));
    }

    fn order(&self, order: Order) {
        if let Some(orders) = &mut *self.0.orders() {
            orders.push(order);
        } else {
            return;
        }
        self.wake();
    }

    /// Ends [`Carrier::wait`], or the next one if there is none now.
    pub(crate) fn wake(&self) {
        // At most one byte is in the pipe, so this does not wait.
        if !self.0.is_woken.swap(true, Ordering::AcqRel) {
            let _ = (&self.0.wake).write(&[0]);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    /// More can come.
    Open,
    /// The shell's side is closed, and all that came from it was taken.
    Closed,
}

pub(crate) struct Carrier {
    shared: Arc<Shared>,
    woken: PipeReader,
    display: Display,
    tells: Vec<(ScreenId, Tell)>,
    /// What the shell has not read yet.
    input: VecDeque<u8>,
    /// The other side still reads.
    takes_input: bool,
    chunk: Vec<u8>,
}

impl Carrier {
    /// Until something is to be carried or [`Line::wake`] was called, but not longer than `limit`.
    /// `side` is that of the shell, unless it is closed.
    pub(crate) fn wait(&mut self, side: Option<BorrowedFd<'_>>, limit: Duration) {
        let limit = self.display.due_at().map_or(limit, |at| {
            limit.min(at.saturating_duration_since(Instant::now()))
        });
        // Rounded up, else it would not wait at all for the last part of a millisecond.
        let limit = libc::c_int::try_from(limit.as_micros().div_ceil(1000));
        let asked = |fd, events| libc::pollfd {
            fd,
            events,
            revents: 0,
        };
        let write = if self.input.is_empty() {
            0
        } else {
            libc::POLLOUT
        };
        // One that is negative is passed over.
        let side = side.map_or(-1, |side| side.as_raw_fd());
        let mut all = [
            asked(side, libc::POLLIN | write),
            asked(self.woken.as_raw_fd(), libc::POLLIN),
        ];
        // SAFETY: Two entries are passed, and both descriptors are open.
        unsafe { libc::poll(all.as_mut_ptr(), 2, limit.unwrap_or(libc::c_int::MAX)) };
        if all[1].revents & libc::POLLIN != 0 {
            let _ = self.woken.read(&mut [0; 8]);
            // What was asked for before this is found after it.
            self.shared.is_woken.store(false, Ordering::Release);
        }
    }

    /// Takes what programs wrote, gives the shell what was typed, as far as both go without waiting,
    /// and does what was asked for. `side` may not wait, and `resize` tells it its size.
    pub(crate) fn carry(
        &mut self,
        side: &mut (impl Read + Write),
        mut resize: impl FnMut(Size, CellSize) -> Result<()>,
    ) -> Flow {
        for _ in 0..MOST_CHUNKS {
            self.obey(&mut resize);
            self.give(side);
            match side.read(&mut self.chunk) {
                Ok(0) => return self.close(),
                Ok(length) => {
                    let answer = self.display.write(&self.chunk[..length], Instant::now());
                    self.answer(answer);
                    self.send(Instant::now());
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                // A terminal says so when nobody has it open any more.
                Err(_) => return self.close(),
            }
        }
        self.give(side);
        self.send(Instant::now());
        Flow::Open
    }

    /// The same, without a shell: screens can still come and go.
    pub(crate) fn carry_on(&mut self) {
        self.obey(&mut |_, _| Ok(()));
        self.send(Instant::now());
    }

    /// Sends what still waits.
    pub(crate) fn finish(mut self) {
        self.obey(&mut |_, _| Ok(()));
        self.send_all();
    }

    fn close(&mut self) -> Flow {
        self.stop_input();
        self.send(Instant::now());
        Flow::Closed
    }

    fn stop_input(&mut self) {
        self.takes_input = false;
        self.input = VecDeque::new();
    }

    fn obey(&mut self, resize: &mut impl FnMut(Size, CellSize) -> Result<()>) {
        let orders = self.shared.orders().as_mut().map(std::mem::take);
        for order in orders.into_iter().flatten() {
            match order {
                // Never a part of it: half a command can do something else.
                Order::Enter(bytes) if self.input.len() + bytes.len() > MOST_INPUT => {
                    eprintln!("redshift: a shell does not read, so what was typed is dropped");
                }
                Order::Enter(bytes) => {
                    if self.takes_input {
                        self.input.extend(bytes);
                    }
                }
                Order::Fit(fit) => {
                    let before = self.display.size();
                    let answer = self.display.fit(&fit);
                    self.answer(answer);
                    let (size, cell) = self.display.size();
                    if (size, cell) != before
                        && let Err(error) = resize(size, cell)
                    {
                        eprintln!("redshift: could not resize a shell: {error}");
                    }
                }
                Order::Watch(screen, tell) => {
                    self.tells.retain(|(other, _)| *other != screen);
                    self.tells.push((screen, tell));
                    self.display.watch(screen, Instant::now());
                }
                Order::Unwatch(screen) => {
                    self.tells.retain(|(other, _)| *other != screen);
                    self.display.unwatch(screen);
                }
                Order::Shown(screen, number) => self.display.shown(screen, number),
            }
        }
    }

    fn answer(&mut self, answer: Vec<u8>) {
        if self.takes_input && self.input.len() + answer.len() <= MOST_ANSWERS {
            self.input.extend(answer);
        }
    }

    fn give(&mut self, side: &mut impl Write) {
        while !self.input.is_empty() {
            match side.write(self.input.as_slices().0) {
                Ok(length) if length > 0 => drop(self.input.drain(..length)),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => return,
                // There can still be something to read.
                _ => self.stop_input(),
            }
        }
    }

    fn send(&mut self, now: Instant) {
        for parcel in self.display.take_due(now) {
            if let Some((_, tell)) = self.tells.iter().find(|(to, _)| *to == parcel.to) {
                tell(parcel.number, parcel.what);
            }
        }
    }

    /// Without regard to the time.
    fn send_all(&mut self) {
        while let Some(at) = self.display.due_at() {
            self.send(at);
        }
    }
}

impl Drop for Carrier {
    fn drop(&mut self) {
        // What was asked for has what sends to the screens.
        let orders = self.shared.orders().take();
        drop(orders);
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd as _;
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::thread::{JoinHandle, spawn};

    use redshift_vt::{Colors, Rgb, Scheme, Terminal};

    use super::*;
    use crate::display::HISTORY;

    const WINDOW: ScreenId = ScreenId::WINDOW;
    const OTHER: ScreenId = ScreenId::OTHER;
    const PATIENCE: Duration = Duration::from_secs(10);
    const LOOK: Duration = Duration::from_secs(1);

    fn fit(columns: u16) -> Fit {
        Fit {
            size: Size { columns, rows: 24 },
            cell: CellSize {
                width: 8,
                height: 16,
            },
            colors: Colors {
                scheme: Scheme::Dark,
                foreground: Rgb([250; 3]),
                background: Rgb([10; 3]),
                named: [Rgb([100; 3]); 16],
            },
        }
    }

    /// A line whose carrier has a thread, as that of a shell, and the other end of its side.
    struct Tried {
        line: Line,
        there: UnixStream,
        /// The columns that the side was told.
        sizes: Receiver<u16>,
        /// How often it woke, once the side is closed.
        ends: Receiver<usize>,
        thread: JoinHandle<()>,
    }

    fn pair() -> (UnixStream, UnixStream) {
        let (here, there) = UnixStream::pair().unwrap();
        here.set_nonblocking(true).unwrap();
        there.set_read_timeout(Some(PATIENCE)).unwrap();
        there.set_write_timeout(Some(PATIENCE)).unwrap();
        (here, there)
    }

    fn tried() -> Tried {
        let (mut here, there) = pair();
        let (line, mut carrier) = Line::new(&fit(80)).unwrap();
        let (resized, sizes) = channel();
        let (end, ends) = channel();
        let thread = spawn(move || {
            let mut wakes = 0;
            loop {
                carrier.wait(Some(here.as_fd()), LOOK);
                wakes += 1;
                let resize = |size: Size, _| {
                    let _ = resized.send(size.columns);
                    Ok(())
                };
                if carrier.carry(&mut here, resize) == Flow::Closed {
                    break;
                }
            }
            carrier.finish();
            let _ = end.send(wakes);
        });
        Tried {
            line,
            there,
            sizes,
            ends,
            thread,
        }
    }

    impl Tried {
        /// Closes the other end, and waits for the thread. Returns how often it woke.
        fn end(self) -> usize {
            drop(self.there);
            let wakes = self.ends.recv_timeout(PATIENCE).unwrap();
            self.thread.join().unwrap();
            wakes
        }
    }

    fn tell(to: Sender<(u64, Told)>) -> Tell {
        Box::new(move |number, what| drop(to.send((number, what))))
    }

    /// A screen that shows what it is told at once.
    struct Follower {
        told: Receiver<(u64, Told)>,
        terminal: Terminal,
    }

    impl Follower {
        fn new(line: &Line, screen: ScreenId) -> Self {
            let (to, told) = channel();
            line.watch(screen, tell(to));
            let terminal = Terminal::new(fit(80).size, HISTORY).unwrap();
            Self { told, terminal }
        }

        /// Until `text` is there.
        fn follow_until(&mut self, line: &Line, screen: ScreenId, text: &str) {
            let start = Instant::now();
            let mut written = Vec::new();
            while !String::from_utf8_lossy(&written).contains(text) {
                assert!(start.elapsed() < PATIENCE, "no {text}");
                let (number, what) = self.told.recv_timeout(PATIENCE).unwrap();
                match what {
                    Told::Whole { snapshot, .. } => {
                        self.terminal = Terminal::restore(&snapshot, HISTORY).unwrap();
                        written = snapshot;
                    }
                    Told::Bytes(bytes) => {
                        self.terminal.follow(&bytes);
                        written.extend(bytes);
                    }
                    Told::Size(size, cell) => drop(self.terminal.resize(size, cell).unwrap()),
                }
                line.shown(screen, number);
            }
        }
    }

    fn read(from: &mut UnixStream, length: usize) -> Vec<u8> {
        let mut bytes = vec![0; length];
        from.read_exact(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn all_is_carried_both_ways_in_order() {
        let mut tried = tried();
        let mut follower = Follower::new(&tried.line, WINDOW);
        tried.there.write_all(b"hello\r\n").unwrap();
        follower.follow_until(&tried.line, WINDOW, "hello");
        tried.line.enter(b"one ".to_vec());
        tried.line.fit(fit(70));
        tried.line.fit(fit(70));
        tried.line.fit(fit(0));
        tried.line.enter(b"two".to_vec());
        assert_eq!(read(&mut tried.there, 7), b"one two");
        assert_eq!(tried.sizes.try_iter().collect::<Vec<_>>(), [70]);
        // The answer has the place of the cursor.
        tried.there.write_all(b"ab\x1b[6n").unwrap();
        assert_eq!(read(&mut tried.there, 6), b"\x1b[2;3R");
        follower.follow_until(&tried.line, WINDOW, "ab");
        assert_eq!(follower.terminal.place().rows, 24);
        tried.end();
    }

    #[test]
    fn the_last_that_came_is_sent_before_the_end() {
        let mut tried = tried();
        let mut follower = Follower::new(&tried.line, WINDOW);
        let line = tried.line.clone();
        tried.there.write_all(b"first\r\n").unwrap();
        follower.follow_until(&line, WINDOW, "first");
        tried.there.write_all(&b"more\r\n".repeat(3000)).unwrap();
        tried.there.write_all(b"last\r\n").unwrap();
        tried.end();
        follower.follow_until(&line, WINDOW, "last");
        assert!(follower.told.recv().is_err(), "nothing sends any more");
    }

    #[test]
    fn a_side_that_stops_reading_can_still_write() {
        let mut tried = tried();
        let mut follower = Follower::new(&tried.line, WINDOW);
        tried.there.shutdown(std::net::Shutdown::Read).unwrap();
        for _ in 0..10 {
            tried.line.enter(vec![b'x'; CHUNK]);
        }
        tried.there.write_all(b"still here\r\n").unwrap();
        follower.follow_until(&tried.line, WINDOW, "still here");
        assert!(tried.end() < 100, "it does not try again and again");
    }

    #[test]
    fn a_side_that_fails_is_closed() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> Result<usize> {
                Err(std::io::Error::from_raw_os_error(libc::EIO))
            }
        }
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> Result<usize> {
                Err(std::io::Error::from_raw_os_error(libc::EIO))
            }
            fn flush(&mut self) -> Result<()> {
                Ok(())
            }
        }
        let (line, mut carrier) = Line::new(&fit(80)).unwrap();
        line.enter(b"typed".to_vec());
        assert_eq!(carrier.carry(&mut Broken, |_, _| Ok(())), Flow::Closed);
        assert!(carrier.input.is_empty());
        line.enter(b"later".to_vec());
        let (to, told) = channel();
        line.watch(WINDOW, tell(to));
        carrier.carry_on();
        assert!(carrier.input.is_empty());
        assert!(matches!(told.try_recv(), Ok((1, Told::Whole { .. }))));
    }

    #[test]
    fn input_has_an_end_and_is_never_cut() {
        let (mut here, mut there) = pair();
        let (line, mut carrier) = Line::new(&fit(80)).unwrap();
        let piece = |number: u8| vec![number; MOST_INPUT / 4 - CHUNK];
        for number in 0..8 {
            line.enter(piece(number));
        }
        // It would fit still.
        line.enter(b"\x03".to_vec());
        assert_eq!(carrier.carry(&mut here, |_, _| Ok(())), Flow::Open);
        assert!(carrier.input.len() <= MOST_INPUT);
        there.write_all(b"goes on").unwrap();
        assert_eq!(carrier.carry(&mut here, |_, _| Ok(())), Flow::Open);
        let expected: Vec<u8> = (0..4).flat_map(piece).chain([3]).collect();
        let reads = spawn(move || read(&mut there, expected.len()) == expected);
        let start = Instant::now();
        while !carrier.input.is_empty() {
            assert!(start.elapsed() < PATIENCE, "{}", carrier.input.len());
            carrier.wait(Some(here.as_fd()), LOOK);
            carrier.carry(&mut here, |_, _| Ok(()));
        }
        assert!(reads.join().unwrap(), "all that was taken comes, in order");
    }

    #[test]
    fn answers_that_nobody_reads_leave_room_for_the_user() {
        let (mut here, mut there) = pair();
        let (line, mut carrier) = Line::new(&fit(80)).unwrap();
        let asks = b"\x1b[6n".repeat(100);
        for _ in 0..500 {
            there.write_all(&asks).unwrap();
            carrier.carry(&mut here, |_, _| Ok(()));
        }
        let waits = carrier.input.len();
        assert!(waits > 0 && waits <= MOST_ANSWERS, "{waits}");
        line.enter(b"\x03".to_vec());
        carrier.carry(&mut here, |_, _| Ok(()));
        assert_eq!(carrier.input.back(), Some(&3));
    }

    #[test]
    fn a_flood_and_a_hidden_screen_keep_nobody_waiting() {
        let tried = tried();
        let mut follower = Follower::new(&tried.line, WINDOW);
        let (to, hidden) = channel();
        tried.line.watch(OTHER, tell(to));
        let mut there = tried.there.try_clone().unwrap();
        let writes = spawn(move || {
            for _ in 0..200 {
                there.write_all(&b"y\r\n".repeat(CHUNK / 3)).unwrap();
            }
            there.write_all(b"the end\r\n").unwrap();
        });
        tried.line.enter(b"\x03".to_vec());
        let mut there = tried.there.try_clone().unwrap();
        assert_eq!(read(&mut there, 1), b"\x03");
        drop(there);
        writes.join().unwrap();
        follower.follow_until(&tried.line, WINDOW, "the end");
        tried.end();
        let bytes = hidden.try_iter().map(|(_, what)| match what {
            Told::Bytes(bytes) => bytes.len(),
            _ => 0,
        });
        assert!(bytes.sum::<usize>() <= 256 * 1024);
    }

    #[test]
    fn asking_never_waits_and_waiting_does_not_spin() {
        let (here, _there) = pair();
        let (line, mut carrier) = Line::new(&fit(80)).unwrap();
        // More than a pipe holds.
        for number in 0..200_000 {
            line.shown(WINDOW, number);
        }
        let start = Instant::now();
        carrier.wait(Some(here.as_fd()), LOOK);
        assert!(start.elapsed() < LOOK, "it was woken before");
        carrier.carry_on();
        let start = Instant::now();
        carrier.wait(Some(here.as_fd()), LOOK / 10);
        assert!(start.elapsed() >= LOOK / 10, "nothing is there");
        let start = Instant::now();
        let waker = spawn(move || line.wake());
        carrier.wait(None, PATIENCE);
        assert!(start.elapsed() < PATIENCE);
        waker.join().unwrap();
    }

    #[test]
    fn one_that_does_not_watch_any_more_is_told_nothing() {
        let (mut here, mut there) = pair();
        let (line, mut carrier) = Line::new(&fit(80)).unwrap();
        let (to, told) = channel();
        line.watch(WINDOW, tell(to));
        carrier.carry_on();
        assert_eq!(told.try_iter().count(), 1);
        there.write_all(b"later").unwrap();
        line.unwatch(WINDOW);
        carrier.carry(&mut here, |_, _| Ok(()));
        carrier.finish();
        assert!(told.recv().is_err());
    }

    #[test]
    fn nothing_is_kept_once_the_carrier_is_gone() {
        let (line, carrier) = Line::new(&fit(80)).unwrap();
        let (to, told) = channel();
        line.watch(WINDOW, tell(to.clone()));
        drop(carrier);
        line.watch(OTHER, tell(to));
        line.enter(b"typed".to_vec());
        assert!(line.0.orders().is_none());
        assert!(told.recv().is_err(), "nobody can send");
    }
}
