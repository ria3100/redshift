// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a shell shows, and what each screen that watches it is told of that, so that the screen has
//! the same. It knows of no shell, connection or clock: whoever has it says what happened and when.
//!
//! A screen gets all there is, and from then on what programs write. One that does not keep up is
//! not told what it missed, but what there is to see once it is ready; the history follows when
//! programs are quiet. So no screen keeps the shell or another screen waiting.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use redshift_core::log;
use redshift_vt::{CellSize, Colors, Error, Size, Terminal, screen_length};

use redshift_protocol::message::Found;

use crate::controller::screen::ScreenId;
use crate::seek::Seek;

/// Lines that left the screen.
pub(crate) const HISTORY: usize = 10_000;
/// Bytes that may be on the way to a screen, or wait for it.
const MOST_AHEAD: usize = 256 * 1024;
/// Of a snapshot, which has to fit into an envelope ([`redshift_protocol::envelope::TO_SCREEN`]) in Base64.
const MOST_WHOLE: usize = 128 << 20;
/// Counts for a size, as many of them could come.
const SIZE_BYTES: usize = 64;
/// Between what one screen is sent. What comes after a pause is sent at once.
const GAP: Duration = Duration::from_millis(16);
/// Programs are quiet after this.
const QUIET: Duration = Duration::from_millis(250);

/// How the screen that was used last shows the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fit {
    pub(crate) size: Size,
    pub(crate) cell: CellSize,
    pub(crate) colors: Colors,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Told {
    /// A snapshot, which takes the place of all before.
    Whole {
        snapshot: Vec<u8>,
        /// Else there is one to be had.
        has_history: bool,
    },
    /// What programs wrote next.
    Bytes(Vec<u8>),
    /// It has this size now, between what programs wrote before and after.
    Size(Size, CellSize),
    /// What the user of the screen looks for, in all that it was told before.
    Found(Found),
}

impl Told {
    fn cost(&self) -> usize {
        match self {
            // Another one has to wait until this one is shown.
            Self::Whole { .. } => 0,
            Self::Bytes(bytes) => bytes.len(),
            Self::Size(..) | Self::Found(_) => SIZE_BYTES,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Parcel {
    pub(crate) to: ScreenId,
    /// Higher than all before. The screen says it back once it shows this.
    pub(crate) number: u64,
    pub(crate) what: Told,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Due {
    /// All there is.
    Whole,
    /// Only what can be seen.
    Screen,
    /// What waits.
    Next,
}

struct Watcher {
    screen: ScreenId,
    /// It missed something, or has nothing yet: a snapshot is next, and nothing waits.
    lacks: Option<Due>,
    /// The last snapshot had no history.
    lacks_history: bool,
    waits: Vec<Told>,
    /// Numbers of what it was sent and does not show yet, with their cost.
    on_way: VecDeque<(u64, usize)>,
    /// Nothing is sent before.
    free_at: Instant,
    /// What its user looks for.
    seek: Option<Seek>,
}

impl Watcher {
    fn new(screen: ScreenId, now: Instant) -> Self {
        Self {
            screen,
            lacks: Some(Due::Whole),
            lacks_history: false,
            waits: Vec::new(),
            on_way: VecDeque::new(),
            free_at: now,
            seek: None,
        }
    }

    /// Whether something of this `cost` can wait. If not, it is behind from now on.
    fn has_room(&mut self, cost: usize) -> bool {
        if self.lacks.is_some() {
            return false;
        }
        let on_way = self.on_way.iter().map(|(_, cost)| cost);
        let ahead = on_way.sum::<usize>() + self.waits.iter().map(Told::cost).sum::<usize>();
        let has_room = ahead + cost <= MOST_AHEAD;
        if !has_room {
            self.waits = Vec::new();
            self.lacks = Some(Due::Screen);
        }
        has_room
    }

    fn tell_bytes(&mut self, bytes: &[u8]) {
        if !self.has_room(bytes.len()) {
            return;
        }
        if let Some(Told::Bytes(before)) = self.waits.last_mut() {
            before.extend_from_slice(bytes);
        } else {
            self.waits.push(Told::Bytes(bytes.to_vec()));
        }
    }

    fn tell_size(&mut self, size: Size, cell: CellSize) {
        if self.has_room(SIZE_BYTES) {
            self.waits.push(Told::Size(size, cell));
        }
    }

    /// `None` until something happens.
    fn due(&self, quiet_at: Instant) -> Option<(Instant, Due)> {
        match self.lacks {
            Some(Due::Whole) => Some((self.free_at, Due::Whole)),
            Some(due) => self.on_way.is_empty().then_some((self.free_at, due)),
            None if !self.waits.is_empty() => Some((self.free_at, Due::Next)),
            None if self.lacks_history && self.on_way.is_empty() => {
                Some((self.free_at.max(quiet_at), Due::Whole))
            }
            None => None,
        }
    }

    /// The same for what its user looks for. What it lacks comes first.
    fn seek_at(&self, quiet_at: Instant) -> Option<Instant> {
        let seek = self.seek.as_ref().filter(|_| self.lacks.is_none())?;
        seek.due(quiet_at, self.on_way.is_empty())
    }
}

pub(crate) struct Display {
    terminal: Terminal,
    size: Size,
    cell: CellSize,
    watchers: Vec<Watcher>,
    /// The number of the last parcel.
    last: u64,
    quiet_at: Instant,
    /// No snapshot can be made before more is written.
    is_stuck: bool,
    most_whole: usize,
}

impl Display {
    pub(crate) fn new(fit: &Fit, now: Instant) -> Result<Self, Error> {
        let mut terminal = Terminal::new(fit.size, HISTORY)?;
        // Nothing runs that would want to know.
        terminal.resize(fit.size, fit.cell)?;
        terminal.set_colors(&fit.colors)?;
        Ok(Self {
            terminal,
            size: fit.size,
            cell: fit.cell,
            watchers: Vec::new(),
            last: 0,
            quiet_at: now,
            is_stuck: false,
            most_whole: MOST_WHOLE,
        })
    }

    pub(crate) fn terminal(&self) -> &Terminal {
        &self.terminal
    }

    pub(crate) fn size(&self) -> (Size, CellSize) {
        (self.size, self.cell)
    }

    /// Takes what programs wrote, and returns what they are answered.
    pub(crate) fn write(&mut self, bytes: &[u8], now: Instant) -> Vec<u8> {
        self.is_stuck = false;
        self.quiet_at = now + QUIET;
        for watcher in &mut self.watchers {
            watcher.tell_bytes(bytes);
        }
        let answer = self.terminal.write(bytes);
        self.changed();
        answer
    }

    fn changed(&mut self) {
        for seek in self.watchers.iter_mut().filter_map(|it| it.seek.as_mut()) {
            seek.wrote(&mut self.terminal);
        }
    }

    /// Returns what programs are told about that, and whether it has the size now. If it cannot be
    /// had, that stays as it was.
    pub(crate) fn fit(&mut self, fit: &Fit) -> (Vec<u8>, bool) {
        let mut answer = Vec::new();
        if self.size() != (fit.size, fit.cell) {
            match self.terminal.resize(fit.size, fit.cell) {
                Ok(told) => {
                    answer = told;
                    (self.size, self.cell) = (fit.size, fit.cell);
                    for watcher in &mut self.watchers {
                        watcher.tell_size(self.size, self.cell);
                    }
                    self.changed();
                }
                Err(error) => log::could_not_for("give a terminal its size", error),
            }
        }
        match self.terminal.set_colors(&fit.colors) {
            Ok(told) => answer.extend(told),
            Err(error) => log::could_not_for("give a terminal its colors", error),
        }
        (answer, self.size() == (fit.size, fit.cell))
    }

    /// Sends the screen all there is and then what comes, also if it watched before. Its user goes on
    /// with what they look for.
    pub(crate) fn watch(&mut self, screen: ScreenId, now: Instant) {
        let seek = self.take(screen);
        self.watchers.push(Watcher {
            seek,
            ..Watcher::new(screen, now)
        });
    }

    pub(crate) fn unwatch(&mut self, screen: ScreenId) {
        if let Some(seek) = self.take(screen) {
            seek.release(&mut self.terminal);
        }
    }

    /// The screen does not watch any more. Returns its search.
    fn take(&mut self, screen: ScreenId) -> Option<Seek> {
        let at = self.watchers.iter().position(|it| it.screen == screen)?;
        self.watchers.remove(at).seek
    }

    /// Its user looks for `text`, from `below` rows above the last on, or for nothing any more if that
    /// is empty. One that does not watch is not told.
    pub(crate) fn find(&mut self, screen: ScreenId, text: String, below: u64, now: Instant) {
        let Some(watcher) = self.watchers.iter_mut().find(|it| it.screen == screen) else {
            return;
        };
        match &mut watcher.seek {
            Some(seek) if seek.text() == text => seek.ask(),
            seek => {
                if let Some(old) = seek.take() {
                    old.release(&mut self.terminal);
                }
                if !text.is_empty() {
                    *seek = Some(Seek::new(text, below, &mut self.terminal, now));
                }
            }
        }
    }

    pub(crate) fn find_beside(&mut self, screen: ScreenId, forward: bool) {
        let mut watchers = self.watchers.iter_mut();
        let watcher = watchers.find(|watcher| watcher.screen == screen);
        if let Some(seek) = watcher.and_then(|watcher| watcher.seek.as_mut()) {
            seek.turn(forward);
        }
    }

    /// The screen shows the parcel `number`, and all before it.
    pub(crate) fn shown(&mut self, screen: ScreenId, number: u64) {
        for watcher in &mut self.watchers {
            if watcher.screen == screen {
                watcher.on_way.retain(|(other, _)| *other > number);
            }
        }
    }

    /// When [`Self::take_due`] has something, if nothing else happens before.
    pub(crate) fn due_at(&self) -> Option<Instant> {
        let due = (self.watchers.iter())
            .filter_map(|watcher| watcher.due(self.quiet_at))
            .filter(|(_, due)| !self.is_stuck || *due == Due::Next)
            .map(|(at, _)| at);
        let seeks = self.watchers.iter();
        due.chain(seeks.filter_map(|it| it.seek_at(self.quiet_at)))
            .min()
    }

    /// What is to be sent now, in this order.
    pub(crate) fn take_due(&mut self, now: Instant) -> Vec<Parcel> {
        let mut parcels = Vec::new();
        for watcher in &mut self.watchers {
            let due = watcher.due(self.quiet_at).filter(|(at, _)| *at <= now);
            let mut next = match due {
                None => Vec::new(),
                Some((_, Due::Next)) => std::mem::take(&mut watcher.waits),
                Some(_) if self.is_stuck => Vec::new(),
                Some((_, due)) => {
                    let made = snapshot(&self.terminal, due == Due::Whole, self.most_whole);
                    if let Some((snapshot, has_history)) = made {
                        watcher.lacks = None;
                        watcher.lacks_history = !has_history;
                        // Where it was told that something is says nothing there.
                        if let Some(seek) = &mut watcher.seek {
                            seek.ask();
                        }
                        vec![Told::Whole {
                            snapshot,
                            has_history,
                        }]
                    } else {
                        self.is_stuck = true;
                        Vec::new()
                    }
                }
            };
            if (watcher.seek_at(self.quiet_at)).is_some_and(|at| at <= now)
                && let Some(seek) = &mut watcher.seek
                && let Some(found) = seek.go_on(&mut self.terminal, now)
            {
                next.append(&mut watcher.waits);
                next.push(Told::Found(found));
            }
            if next.is_empty() {
                continue;
            }
            watcher.free_at = now + GAP;
            for what in next {
                self.last += 1;
                watcher.on_way.push_back((self.last, what.cost()));
                parcels.push(Parcel {
                    to: watcher.screen,
                    number: self.last,
                    what,
                });
            }
        }
        parcels
    }
}

/// Without the history if that makes it larger than `most`, which nothing can change then. Returns
/// whether there is none to be had besides. `None` if there can be no snapshot now.
fn snapshot(terminal: &Terminal, is_all: bool, most: usize) -> Option<(Vec<u8>, bool)> {
    let mut snapshot = terminal.snapshot().ok()?;
    let is_too_large = snapshot.len() > most;
    if is_too_large {
        log::could_not_for("show the history of a shell", "it is too large");
    }
    if is_too_large || !is_all {
        snapshot.truncate(screen_length(&snapshot).ok()?);
    }
    (snapshot.len() <= most).then_some((snapshot, is_all || is_too_large))
}

#[cfg(test)]
mod tests {
    use redshift_core::fold::byte_ranges;
    use redshift_vt::{Rgb, Scheme};

    use super::*;

    const WINDOW: ScreenId = ScreenId::WINDOW;
    const OTHER: ScreenId = ScreenId::OTHER;
    const CELL: CellSize = CellSize {
        width: 8,
        height: 16,
    };
    const MOMENT: Duration = Duration::from_millis(1);
    const CHUNK: usize = 64 * 1024;

    fn fit(columns: u16, rows: u16) -> Fit {
        Fit {
            size: Size { columns, rows },
            cell: CELL,
            colors: Colors {
                scheme: Scheme::Dark,
                foreground: Rgb([250; 3]),
                background: Rgb([10; 3]),
                named: [Rgb([100; 3]); 16],
            },
        }
    }

    /// Colors, wide characters, progress in one line, another screen, and lines that wrap.
    fn recording() -> Vec<u8> {
        let mut bytes = Vec::new();
        for number in 0..400 {
            bytes.extend(
                format!(
                    "\x1b[3{}mline {number}\x1b[0m 日本語の行 👩\u{200d}💻\r\n",
                    number % 8
                )
                .into_bytes(),
            );
            if number % 50 == 0 {
                bytes.extend(b"\x1b]0;title\x07\x1b[?1049h\x1b[2J\x1b[5;5Hother \x1b[7mscreen\x1b[0m\x1b[?1049l");
                bytes.extend(b"0%\r50%\r\x1b[K100%\r\n".repeat(5));
                bytes.extend("a long line ".repeat(20).into_bytes());
            }
        }
        bytes
    }

    /// What a screen has that does as it is told.
    #[derive(Default)]
    struct Follower {
        terminal: Option<Terminal>,
        shown: u64,
        has_history: bool,
        wholes: usize,
        found: Vec<Found>,
    }

    impl Follower {
        fn take(&mut self, parcel: Parcel) {
            assert!(parcel.number > self.shown, "{} again", parcel.number);
            self.shown = parcel.number;
            match (parcel.what, &mut self.terminal) {
                (
                    Told::Whole {
                        snapshot,
                        has_history,
                    },
                    terminal,
                ) => {
                    *terminal = Some(Terminal::restore(&snapshot, HISTORY).unwrap());
                    self.has_history = has_history;
                    self.wholes += 1;
                }
                (Told::Bytes(bytes), Some(terminal)) => terminal.follow(&bytes),
                (Told::Size(size, cell), Some(terminal)) => {
                    terminal.resize(size, cell).unwrap();
                }
                (Told::Found(found), Some(terminal)) => {
                    if let Some(at) = found.at.as_ref().filter(|_| self.has_history) {
                        let row = terminal.place().total - 1 - at.below;
                        let line = terminal.read_line(row, row + 9).unwrap();
                        let places = byte_ranges(&found.text, line.part());
                        let mut cells = places.iter().map(|place| line.cell(place.start));
                        assert!(cells.any(|cell| cell == Some((row, at.column))));
                    }
                    self.found.push(found);
                }
                (what, None) => panic!("{what:?} before there is anything"),
            }
        }

        fn assert_same(&self, display: &Display, about: &str) {
            let own = self.terminal.as_ref().unwrap().snapshot();
            assert_eq!(own, display.terminal.snapshot(), "{about}");
        }
    }

    fn display(now: Instant) -> Display {
        Display::new(&fit(80, 24), now).unwrap()
    }

    /// Sends the one screen that watches what is due, and has it shown.
    fn pass(display: &mut Display, follower: &mut Follower, now: Instant) -> usize {
        let parcels = display.take_due(now);
        let count = parcels.len();
        for parcel in parcels {
            let to = parcel.to;
            follower.take(parcel);
            display.shown(to, follower.shown);
        }
        count
    }

    #[test]
    fn a_screen_has_the_same_however_the_output_is_cut_and_whenever_it_comes() {
        let recording = recording();
        for (size, joins) in [(1000, 0), (333, 7), (4096, 3), (recording.len(), 0)] {
            let mut now = Instant::now();
            let mut display = display(now);
            let mut follower = Follower::default();
            for (index, part) in recording.chunks(size).enumerate() {
                if index == joins {
                    display.watch(WINDOW, now);
                }
                display.write(part, now);
                if index % 5 == 4 {
                    let columns = 40 + u16::try_from(index % 60).unwrap();
                    display.fit(&fit(columns, 20));
                }
                pass(&mut display, &mut follower, now);
                now += 3 * MOMENT;
            }
            pass(&mut display, &mut follower, now + GAP);
            follower.assert_same(&display, &format!("cut into {size}"));
            assert_eq!(follower.wholes, 1);
            assert_eq!(display.due_at(), None);
        }
    }

    #[test]
    fn what_comes_after_a_pause_goes_at_once_and_more_is_gathered() {
        let start = Instant::now();
        let mut display = display(start);
        display.watch(WINDOW, start);
        assert_eq!(display.due_at(), Some(start));
        assert_eq!(display.take_due(start).len(), 1);
        let later = start + GAP;
        display.write(b"a", later);
        assert!(display.due_at().unwrap() <= later);
        let sent = |parcels: Vec<Parcel>| -> Vec<Told> {
            parcels.into_iter().map(|parcel| parcel.what).collect()
        };
        assert_eq!(sent(display.take_due(later)), [Told::Bytes(b"a".into())]);
        display.write(b"b", later + MOMENT);
        display.write(b"c", later + 2 * MOMENT);
        display.fit(&fit(70, 20));
        display.write(b"d", later + 3 * MOMENT);
        assert_eq!(display.take_due(later + 3 * MOMENT), []);
        assert_eq!(display.due_at(), Some(later + GAP));
        let expected = [
            Told::Bytes(b"bc".into()),
            Told::Size(fit(70, 20).size, CELL),
            Told::Bytes(b"d".into()),
        ];
        assert_eq!(sent(display.take_due(later + GAP)), expected);
    }

    #[test]
    fn one_that_does_not_keep_up_gets_what_can_be_seen_and_later_the_history() {
        let mut now = Instant::now();
        let mut display = display(now);
        let mut follower = Follower::default();
        display.watch(WINDOW, now);
        pass(&mut display, &mut follower, now);
        let lines = b"a line of output\r\n".repeat(CHUNK / 18);
        let mut kept = Vec::new();
        for _ in 0..50 {
            now += GAP;
            display.write(&lines, now);
            kept.extend(display.take_due(now));
            let watcher = &display.watchers[0];
            let waits: usize = watcher.waits.iter().map(Told::cost).sum();
            let on_way: usize = watcher.on_way.iter().map(|(_, cost)| cost).sum();
            assert!(waits + on_way <= MOST_AHEAD, "{waits} and {on_way}");
        }
        assert_eq!(display.due_at(), None, "nothing goes before it is ready");
        for parcel in kept {
            follower.take(parcel);
        }
        display.shown(WINDOW, follower.shown);
        assert_eq!(pass(&mut display, &mut follower, now), 1);
        assert!(!follower.has_history);
        // The library adds the lines that share memory with those that can be seen.
        let total = follower.terminal.as_ref().unwrap().place().total;
        assert!(total * 10 < display.terminal.place().total, "{total}");

        now += GAP;
        display.write(b"goes on\r\n", now);
        assert_eq!(pass(&mut display, &mut follower, now), 1);
        assert!(!follower.has_history);
        assert_eq!(display.due_at(), Some(now + QUIET));
        assert_eq!(pass(&mut display, &mut follower, now + QUIET / 2), 0);
        assert_eq!(pass(&mut display, &mut follower, now + QUIET), 1);
        assert!(follower.has_history);
        follower.assert_same(&display, "once it is quiet");
        assert_eq!(display.due_at(), None);
    }

    #[test]
    fn a_hidden_screen_keeps_neither_the_shell_nor_another_screen_waiting() {
        let mut now = Instant::now();
        let mut display = display(now);
        let mut follower = Follower::default();
        display.watch(OTHER, now);
        display.watch(WINDOW, now);
        for part in recording().repeat(20).chunks(CHUNK / 4) {
            display.write(part, now);
            for parcel in display.take_due(now) {
                if parcel.to == WINDOW {
                    follower.take(parcel);
                    display.shown(WINDOW, follower.shown);
                }
            }
            now += GAP;
        }
        follower.assert_same(&display, "the one that keeps up");
        assert_eq!(follower.wholes, 1);
        let hidden = &display.watchers[0];
        assert_eq!((hidden.screen, hidden.lacks), (OTHER, Some(Due::Screen)));
        assert_eq!(hidden.waits, []);
    }

    #[test]
    fn a_screen_that_watches_again_starts_from_all_there_is() {
        let now = Instant::now();
        let mut display = display(now);
        display.write(&recording(), now);
        display.watch(WINDOW, now);
        // It is lost on the way.
        let lost = display.take_due(now);
        display.write(b"more\r\n", now + GAP);
        let old = display.take_due(now + GAP);
        display.unwatch(WINDOW);
        display.write(b"unseen\r\n", now + GAP);
        assert_eq!(display.due_at(), None);

        display.watch(WINDOW, now + GAP);
        let mut follower = Follower::default();
        assert_eq!(
            display
                .take_due(now + GAP)
                .into_iter()
                .map(|parcel| follower.take(parcel))
                .count(),
            1
        );
        follower.assert_same(&display, "after all");
        assert!(follower.shown > old[0].number && old[0].number > lost[0].number);
        // One from before says nothing about what is on the way now.
        display.shown(WINDOW, old[0].number);
        assert_eq!(display.watchers[0].on_way.len(), 1);
    }

    /// Passes on what is due until nothing is for a while.
    fn settle(display: &mut Display, follower: &mut Follower, now: &mut Instant) {
        *now += 2 * QUIET;
        while display.due_at().is_some_and(|at| at <= *now) {
            pass(display, follower, *now);
            *now += GAP;
        }
    }

    #[test]
    fn a_screen_is_told_where_a_text_is_in_all_that_it_has() {
        let mut now = Instant::now();
        let mut display = display(now);
        let mut follower = Follower::default();
        display.find(WINDOW, "line".into(), 0, now);
        display.watch(WINDOW, now);
        display.write(&recording(), now);
        settle(&mut display, &mut follower, &mut now);
        assert_eq!(follower.found, [], "nobody watched yet");
        display.find(WINDOW, "LINE".into(), 0, now);
        display.write(b"one more line\r\n", now);
        settle(&mut display, &mut follower, &mut now);
        let told = |follower: &mut Follower| {
            let found = std::mem::take(&mut follower.found).pop().unwrap();
            (found.total, found.at.unwrap().number, found.goes)
        };
        let all = 400 + 8 * 20 + 1;
        assert_eq!(told(&mut follower), (all, all, true));
        assert_eq!(display.due_at(), None);

        display.find_beside(WINDOW, false);
        display.find(OTHER, "line".into(), 0, now);
        settle(&mut display, &mut follower, &mut now);
        assert_eq!(told(&mut follower), (all, all - 1, true));
        display.write(b"line\r\n", now);
        display.fit(&fit(50, 20));
        settle(&mut display, &mut follower, &mut now);
        assert_eq!(told(&mut follower), (all + 1, all - 1, false));

        // It does not keep up, and what it missed has the text too.
        for _ in 0..8 {
            display.write(&b"line\r\n".repeat(CHUNK / 6), now);
        }
        assert_eq!(display.watchers[0].lacks, Some(Due::Screen));
        display.find_beside(WINDOW, true);
        settle(&mut display, &mut follower, &mut now);
        assert!(follower.has_history);
        let rows = u32::try_from(display.terminal.place().total).unwrap();
        assert_eq!(told(&mut follower), (rows - 1, 2, true));

        display.watch(WINDOW, now);
        settle(&mut display, &mut follower, &mut now);
        assert_eq!(told(&mut follower), (rows - 1, 2, false));
        display.find(WINDOW, String::new(), 0, now);
        display.write(b"line\r\n", now);
        settle(&mut display, &mut follower, &mut now);
        assert_eq!(follower.found, []);
        assert_eq!(display.due_at(), None);
    }

    /// Programs that never stop keep neither the search nor the screen waiting.
    #[test]
    fn a_text_is_looked_for_while_programs_write() {
        let mut now = Instant::now();
        let mut display = display(now);
        let mut follower = Follower::default();
        display.watch(WINDOW, now);
        display.write(&b"line\r\n".repeat(1000), now);
        pass(&mut display, &mut follower, now);
        display.find(WINDOW, "line".into(), 0, now);
        let mut times = Vec::new();
        for _ in 0..3000 {
            now += MOMENT;
            display.write(b"another line\r\n", now);
            pass(&mut display, &mut follower, now);
            if !follower.found.is_empty() {
                times.push((now, std::mem::take(&mut follower.found).remove(0).total));
            }
        }
        assert!((3..=5).contains(&times.len()), "{times:?}");
        assert!(times.is_sorted_by_key(|(_, total)| *total), "{times:?}");
    }

    #[test]
    fn only_a_size_that_is_new_is_told_and_all_hear_of_it() {
        let now = Instant::now();
        let mut display = display(now);
        display.watch(WINDOW, now);
        display.watch(OTHER, now);
        display.take_due(now);
        display.write(b"\x1b[?2048h", now);
        display.take_due(now + GAP);
        // The one without columns cannot be had.
        for (columns, is_new) in [(80, false), (70, true), (0, false), (70, false), (60, true)] {
            let (answer, is_done) = display.fit(&fit(columns, 24));
            assert_eq!(is_done, columns > 0);
            assert_eq!(!answer.is_empty(), is_new, "{columns}");
        }
        assert_eq!(display.size(), (fit(60, 24).size, CELL));
        let told = display.take_due(now + 2 * GAP);
        for screen in [WINDOW, OTHER] {
            let told = told.iter().filter(|parcel| parcel.to == screen);
            let expected = [70, 60].map(|columns| Told::Size(fit(columns, 24).size, CELL));
            assert!(told.map(|parcel| &parcel.what).eq(&expected));
        }
    }

    #[test]
    fn what_is_too_large_to_send_keeps_no_screen_waiting() {
        let mut now = Instant::now();
        let mut display = display(now);
        display.write(&recording().repeat(5), now);
        let all = display.terminal.snapshot().unwrap().len();
        let mut follower = Follower::default();
        display.watch(WINDOW, now);
        // The screen, and nothing is tried again when it is quiet.
        display.most_whole = all - 1;
        assert_eq!(pass(&mut display, &mut follower, now), 1);
        assert!(follower.has_history);
        assert_eq!(display.due_at(), None);
        now += GAP;
        display.write(b"goes on\r\n", now);
        assert_eq!(pass(&mut display, &mut follower, now), 1);

        // Not even that, until something else is there.
        display.most_whole = 100;
        display.watch(WINDOW, now);
        assert_eq!(display.take_due(now), []);
        assert_eq!(display.due_at(), None);
        display.most_whole = all * 2;
        now += GAP;
        display.write(b"goes on\r\n", now);
        assert_eq!(pass(&mut display, &mut follower, now), 1);
        follower.assert_same(&display, "after all");
    }

    #[test]
    fn many_sizes_do_not_pile_up_for_a_hidden_screen() {
        let now = Instant::now();
        let mut display = display(now);
        display.watch(WINDOW, now);
        display.take_due(now);
        for number in 0..10_000 {
            display.fit(&fit(60 + number % 20, 24));
        }
        assert_eq!(display.watchers[0].lacks, Some(Due::Screen));
        assert_eq!(display.watchers[0].waits, []);
    }

    #[test]
    fn a_sequence_that_does_not_end_only_keeps_a_new_screen_waiting() {
        let mut now = Instant::now();
        let mut display = display(now);
        display.watch(OTHER, now);
        display.take_due(now);
        display.write(b"\x1b_", now);
        for _ in 0..20 {
            now += GAP;
            display.write(&vec![b'x'; CHUNK], now);
            for parcel in display.take_due(now) {
                display.shown(OTHER, parcel.number);
            }
        }
        display.watch(WINDOW, now);
        assert_eq!(display.take_due(now), []);
        assert_eq!(display.due_at(), None, "it is not tried again and again");
        display.write(b"\x1b\\", now);
        assert_eq!(display.due_at(), Some(now));
        now += GAP;
        let to: Vec<_> = (display.take_due(now).iter())
            .map(|parcel| parcel.to)
            .collect();
        assert_eq!(to, [OTHER, WINDOW]);
    }

    #[test]
    fn programs_are_answered_once_and_with_the_colors_of_the_last_fit() {
        let now = Instant::now();
        let mut display = display(now);
        for screen in [WINDOW, OTHER] {
            display.watch(screen, now);
        }
        assert_eq!(
            display.write(b"\x1b]11;?\x07", now),
            b"\x1b]11;rgb:0a0a/0a0a/0a0a\x07"
        );
        display.write(b"\x1b[?2031h", now);
        let mut light = fit(80, 24);
        light.colors.scheme = Scheme::Light;
        light.colors.background = Rgb([255; 3]);
        assert_eq!(display.fit(&light), (b"\x1b[?997;2n".to_vec(), true));
        assert_eq!(
            display.write(b"\x1b]11;?\x07", now),
            b"\x1b]11;rgb:ffff/ffff/ffff\x07"
        );
    }

    /// Screens that are ready at any time, with sizes and output in any order.
    #[test]
    fn all_screens_end_up_with_the_same() {
        let recording = recording();
        for seed in 1..=20_u64 {
            let mut random = seed;
            let mut below = |limit: u64| {
                random = random
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (random >> 33) % limit
            };
            let mut now = Instant::now();
            let mut display = display(now);
            let mut screens = [
                (WINDOW, Follower::default(), Vec::new()),
                (OTHER, Follower::default(), Vec::new()),
            ];
            for (screen, ..) in &screens {
                display.watch(*screen, now);
            }
            let mut rest = &recording.repeat(30)[..];
            while !rest.is_empty() {
                let length = usize::try_from(below(CHUNK as u64) + 1)
                    .unwrap()
                    .min(rest.len());
                display.write(&rest[..length], now);
                rest = &rest[length..];
                if below(10) == 0 {
                    let columns = 30 + u16::try_from(below(90)).unwrap();
                    display.fit(&fit(columns, 24));
                }
                for parcel in display.take_due(now) {
                    let screen = screens.iter_mut().find(|it| it.0 == parcel.to).unwrap();
                    screen.2.push(parcel);
                }
                for (screen, follower, on_way) in &mut screens {
                    if below(20) == 0 {
                        // The connection is lost, with what is on it.
                        on_way.clear();
                        *follower = Follower {
                            shown: follower.shown,
                            ..Follower::default()
                        };
                        display.watch(*screen, now);
                    }
                    if below(12) == 0 {
                        on_way.drain(..).for_each(|parcel| follower.take(parcel));
                        display.shown(*screen, follower.shown);
                    }
                }
                now += Duration::from_millis(below(30));
            }
            for _ in 0..4 {
                now += QUIET;
                for parcel in display.take_due(now) {
                    let screen = screens.iter_mut().find(|it| it.0 == parcel.to).unwrap();
                    screen.2.push(parcel);
                }
                for (screen, follower, on_way) in &mut screens {
                    on_way.drain(..).for_each(|parcel| follower.take(parcel));
                    display.shown(*screen, follower.shown);
                }
            }
            assert_eq!(display.due_at(), None, "{seed}");
            for (_, follower, _) in &screens {
                assert!(follower.has_history, "{seed}");
                follower.assert_same(&display, &format!("{seed}"));
            }
        }
    }
}
