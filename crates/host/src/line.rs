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

pub(crate) enum News {
    /// With its number, for [`Line::shown`].
    Shows(u64, Told),
    /// What was asked for with this number was done, or cannot be.
    Fitted(u64),
}

/// Sends a screen what it is told. It may not wait.
pub(crate) type Tell = Box<dyn Fn(News) + Send>;

enum Order {
    Enter(Vec<u8>),
    Fit(ScreenId, u64, Fit),
    Watch(ScreenId, Tell),
    Unwatch(ScreenId),
    Again(ScreenId),
    LetGo,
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
            is_let_go: false,
            chunk: vec![0; CHUNK],
        };
        Ok((Self(shared), carrier))
    }

    /// What the user typed or pasted.
    pub(crate) fn enter(&self, bytes: Vec<u8>) {
        self.order(Order::Enter(bytes));
    }

    /// The screen, if it watches, is told [`News::Fitted`] with this `number`: at once, while the size
    /// itself comes in its place between what programs wrote.
    pub(crate) fn fit(&self, screen: ScreenId, number: u64, fit: Fit) {
        self.order(Order::Fit(screen, number, fit));
    }

    /// Sends the screen all there is and then what comes, also if it watched before.
    pub(crate) fn watch(&self, screen: ScreenId, tell: Tell) {
        self.order(Order::Watch(screen, tell));
    }

    pub(crate) fn unwatch(&self, screen: ScreenId) {
        self.order(Order::Unwatch(screen));
    }

    /// If the screen watches, it gets all there is once more.
    pub(crate) fn tell_again(&self, screen: ScreenId) {
        self.order(Order::Again(screen));
    }

    /// Nobody is to see the shell any more. Ends [`Carrier::stay`].
    pub(crate) fn let_go(&self) {
        self.order(Order::LetGo);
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
    is_let_go: bool,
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

    /// Shows what a shell left, also to screens that come later, until [`Line::let_go`].
    pub(crate) fn stay(mut self) {
        loop {
            self.obey(&mut |_, _| Ok(()));
            if self.is_let_go {
                return;
            }
            self.send(Instant::now());
            self.wait(None, Duration::MAX);
        }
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
                Order::Fit(screen, number, fit) => {
                    let before = self.display.size();
                    let answer = self.display.fit(&fit);
                    self.answer(answer);
                    let (size, cell) = self.display.size();
                    if (size, cell) != before
                        && let Err(error) = resize(size, cell)
                    {
                        eprintln!("redshift: could not resize a shell: {error}");
                    }
                    self.tell(screen, News::Fitted(number));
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
                Order::Again(screen) => {
                    if self.tells.iter().any(|(other, _)| *other == screen) {
                        self.display.watch(screen, Instant::now());
                    }
                }
                Order::LetGo => self.is_let_go = true,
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
            self.tell(parcel.to, News::Shows(parcel.number, parcel.what));
        }
    }

    fn tell(&self, screen: ScreenId, news: News) {
        if let Some((_, tell)) = self.tells.iter().find(|(to, _)| *to == screen) {
            tell(news);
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
    use std::thread::{Builder, JoinHandle, spawn};

    use redshift_vt::{Colors, Rgb, Scheme, Terminal, View};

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

    fn tell(to: Sender<News>) -> Tell {
        Box::new(move |news| drop(to.send(news)))
    }

    fn told(news: News) -> Told {
        match news {
            News::Shows(_, told) => told,
            News::Fitted(number) => panic!("{number} was not asked for"),
        }
    }

    /// A screen that shows what it is told at once.
    struct Follower {
        told: Receiver<News>,
        terminal: Terminal,
        /// What it was told that it has not taken in.
        held: Vec<(u64, Told)>,
        fitted: Vec<u64>,
    }

    impl Follower {
        fn new(line: &Line, screen: ScreenId) -> Self {
            let (to, told) = channel();
            line.watch(screen, tell(to));
            let terminal = Terminal::new(fit(80).size, HISTORY).unwrap();
            Self {
                told,
                terminal,
                held: Vec::new(),
                fitted: Vec::new(),
            }
        }

        fn hear(&mut self) {
            match self.told.recv_timeout(PATIENCE).unwrap() {
                News::Shows(number, told) => self.held.push((number, told)),
                News::Fitted(number) => self.fitted.push(number),
            }
        }

        fn take_in(&mut self, line: &Line, screen: ScreenId) {
            for (number, what) in self.held.drain(..) {
                match what {
                    Told::Whole { snapshot, .. } => {
                        self.terminal = Terminal::restore(&snapshot, HISTORY).unwrap();
                    }
                    Told::Bytes(bytes) => self.terminal.follow(&bytes),
                    Told::Size(size, cell) => drop(self.terminal.resize(size, cell).unwrap()),
                }
                line.shown(screen, number);
            }
        }

        /// What can be seen, and in how many columns.
        fn look(&mut self) -> (String, usize) {
            let mut view = View::new().unwrap();
            view.update(&mut self.terminal).unwrap();
            let (mut text, mut columns) = (String::new(), 0);
            view.each_row(|_, mut cells| {
                columns = 0;
                while let Some(cell) = cells.next() {
                    text += if cell.text.is_empty() { " " } else { cell.text };
                    columns += 1;
                }
                text += "\n";
            })
            .unwrap();
            (text, columns)
        }

        /// Until the screen shows `text`.
        fn follow_until(&mut self, line: &Line, screen: ScreenId, text: &str) {
            let start = Instant::now();
            while !self.look().0.contains(text) {
                assert!(start.elapsed() < PATIENCE, "no {text}");
                self.hear();
                self.take_in(line, screen);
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
        for (number, columns) in [(1, 70), (2, 70), (3, 0)] {
            tried.line.fit(WINDOW, number, fit(columns));
        }
        tried.line.enter(b"two".to_vec());
        assert_eq!(read(&mut tried.there, 7), b"one two");
        assert_eq!(tried.sizes.try_iter().collect::<Vec<_>>(), [70]);
        // The answer has the place of the cursor.
        tried.there.write_all(b"ab\x1b[6n").unwrap();
        assert_eq!(read(&mut tried.there, 6), b"\x1b[2;3R");
        follower.follow_until(&tried.line, WINDOW, "ab");
        assert_eq!(follower.fitted, [1, 2, 3]);
        tried.end();
    }

    #[test]
    fn what_a_shell_left_can_be_seen_until_it_is_let_go() {
        let (mut here, mut there) = pair();
        let (line, mut carrier) = Line::new(&fit(80)).unwrap();
        let mut slow = Follower::new(&line, OTHER);
        // Never more than a socket holds.
        for _ in 0..100 {
            there.write_all(&b"more\r\n".repeat(1000)).unwrap();
            assert_eq!(carrier.carry(&mut here, |_, _| Ok(())), Flow::Open);
        }
        there.write_all(b"last\r\n").unwrap();
        drop(there);
        // A process that another test starts can have the other end for a moment.
        let start = Instant::now();
        while carrier.carry(&mut here, |_, _| Ok(())) == Flow::Open {
            assert!(start.elapsed() < PATIENCE);
            carrier.wait(Some(here.as_fd()), LOOK);
        }
        let thread = spawn(move || carrier.stay());
        // It was behind when the shell ended.
        slow.follow_until(&line, OTHER, "last");
        let mut late = Follower::new(&line, WINDOW);
        late.follow_until(&line, WINDOW, "last");
        line.fit(WINDOW, 1, fit(70));
        late.hear();
        assert_eq!(late.fitted, [1]);
        assert!(!thread.is_finished());
        line.let_go();
        thread.join().unwrap();
        assert!(late.told.iter().all(|news| matches!(news, News::Shows(..))));
        assert!(line.0.orders().is_none());
    }

    #[test]
    fn what_a_shell_left_sleeps_and_can_be_let_go_before() {
        let (line, carrier) = Line::new(&fit(80)).unwrap();
        line.let_go();
        carrier.stay();
        let (line, carrier) = Line::new(&fit(80)).unwrap();
        let thread = Builder::new().spawn(move || {
            let used = || {
                let mut time = libc::timespec {
                    tv_sec: 0,
                    tv_nsec: 0,
                };
                // SAFETY: It only writes the time that is passed.
                unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
                Duration::new(
                    time.tv_sec.unsigned_abs(),
                    u32::try_from(time.tv_nsec).unwrap(),
                )
            };
            let before = used();
            carrier.stay();
            used().saturating_sub(before)
        });
        std::thread::sleep(LOOK);
        line.let_go();
        let used = thread.unwrap().join().unwrap();
        assert!(used < LOOK / 100, "{used:?}");
    }

    #[test]
    fn a_size_is_answered_at_once_also_to_one_that_is_behind() {
        let tried = tried();
        let mut follower = Follower::new(&tried.line, WINDOW);
        follower.hear();
        // It looks at the history, and takes in nothing.
        let mut there = tried.there.try_clone().unwrap();
        for _ in 0..20 {
            there.write_all(&b"more\r\n".repeat(CHUNK / 6)).unwrap();
        }
        there.write_all(b"last\r\n").unwrap();
        drop(there);
        for (number, columns) in [(1, 70), (2, 60), (3, 50)] {
            tried.line.fit(WINDOW, number, fit(columns));
            while follower.fitted.last() != Some(&number) {
                follower.hear();
            }
        }
        assert_eq!(follower.fitted, [1, 2, 3]);
        let is_size = |(_, told): &(u64, Told)| matches!(told, Told::Size(..));
        assert!(!follower.held.iter().any(is_size), "it is behind");
        assert_eq!(follower.look().1, 80);
        // Back at the end.
        follower.take_in(&tried.line, WINDOW);
        follower.follow_until(&tried.line, WINDOW, "last");
        while follower.look().1 != 50 {
            follower.hear();
            follower.take_in(&tried.line, WINDOW);
        }
        tried.end();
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
        assert_eq!(carrier.carry(&mut Broken, |_, _| Ok(())), Flow::Closed);
        assert!(carrier.input.is_empty());
        assert!(matches!(
            told.try_recv(),
            Ok(News::Shows(1, Told::Whole { .. }))
        ));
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
        let bytes = hidden.try_iter().map(|news| match told(news) {
            Told::Bytes(bytes) => bytes.len(),
            _ => 0,
        });
        assert!(bytes.sum::<usize>() <= 256 * 1024);
    }

    #[test]
    fn asking_never_waits_and_waiting_does_not_spin() {
        let (mut here, _there) = pair();
        let (line, mut carrier) = Line::new(&fit(80)).unwrap();
        // More than a pipe holds.
        for number in 0..200_000 {
            line.shown(WINDOW, number);
        }
        let start = Instant::now();
        carrier.wait(Some(here.as_fd()), LOOK);
        assert!(start.elapsed() < LOOK, "it was woken before");
        carrier.carry(&mut here, |_, _| Ok(()));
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
        carrier.carry(&mut here, |_, _| Ok(()));
        line.tell_again(WINDOW);
        line.tell_again(OTHER);
        std::thread::sleep(LOOK / 50);
        carrier.carry(&mut here, |_, _| Ok(()));
        let news = told.try_iter().map(super::tests::told);
        let wholes = news.filter(|told| matches!(told, Told::Whole { .. }));
        assert_eq!(wholes.count(), 2);
        there.write_all(b"later").unwrap();
        line.unwatch(WINDOW);
        line.tell_again(WINDOW);
        line.fit(WINDOW, 1, fit(70));
        carrier.carry(&mut here, |_, _| Ok(()));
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
