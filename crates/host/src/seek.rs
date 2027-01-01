// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A user looks for a text in what a shell shows, and in its history. It is looked through in parts,
//! as programs go on writing meanwhile. Lines that left the screen do not change, so they are looked
//! through only once.
//!
//! Rows are counted from one that was the first at some time, so that a row keeps its number when old
//! ones go.

use std::time::{Duration, Instant};

use redshift_core::find::{Place, Places};
use redshift_core::fold::{Folded, byte_ranges};
use redshift_core::log;
use redshift_protocol::message::{Found, FoundAt};
use redshift_vt::{LONGEST_LINE, Mark, Size, Terminal};

/// A part is that many rows, or fewer if they have more than that many bytes.
const PART: u64 = 256;
const PART_BYTES: usize = 64 * 1024;
/// Between two looks while programs do not stop writing.
const PAUSE: Duration = Duration::from_secs(1);
/// Rows are counted anew once more than that many are gone, long before the numbers end.
const MOST_GONE: u32 = u32::MAX / 2;
const END: Place = Place {
    row: u32::MAX,
    nth: u32::MAX,
};
const START: Place = Place {
    row: 0,
    nth: u32::MAX,
};

/// Rows that are being looked through.
#[derive(Debug, Clone, Copy)]
struct Pass {
    next: u32,
    end: u32,
    /// The first row of the screen as it began.
    screen: u32,
}

/// All rows have other numbers once this is another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    size: Size,
    is_full_screen: bool,
}

impl Layout {
    fn of(terminal: &Terminal) -> Self {
        Self {
            size: terminal.size(),
            is_full_screen: terminal.is_full_screen(),
        }
    }
}

/// The search of one screen. [`Self::release`] is to be called at its end.
#[derive(Debug)]
pub(crate) struct Seek {
    text: String,
    needle: Folded,
    places: Places,
    /// The place where the user is, or the last one that they saw as they began.
    from: Place,
    /// The same in the terminal.
    here: Option<Mark>,
    layout: Layout,
    /// The number of the first row that there is.
    first: u32,
    /// A row that does not change, by which `first` is known after more was written. `None` if there is
    /// no history.
    known: Option<(u32, Mark)>,
    /// All before this was looked through and does not change.
    settled: u32,
    /// The last row that begins a part of a line which is too long.
    seam: Option<u32>,
    pass: Option<Pass>,
    began: Instant,
    /// Something was written since the last pass began.
    is_changed: bool,
    /// The screen is to be told, also if nothing is new.
    is_asked: bool,
    /// The user is to be taken there.
    goes: bool,
    turns: Vec<bool>,
}

impl Seek {
    /// Begins with the last place that is no less than `below` rows before the last row.
    pub(crate) fn new(text: String, below: u64, terminal: &mut Terminal, now: Instant) -> Self {
        let last = terminal.place().total.saturating_sub(1);
        let near = last.saturating_sub(below);
        let mut seek = Self {
            needle: Folded::new(&text),
            text,
            places: Places::default(),
            from: Place {
                row: number(near),
                nth: u32::MAX,
            },
            here: terminal.mark(near, 0).ok(),
            layout: Layout::of(terminal),
            first: 0,
            known: None,
            settled: 0,
            seam: None,
            pass: None,
            began: now,
            is_changed: true,
            is_asked: true,
            goes: true,
            turns: Vec::new(),
        };
        seek.know(terminal);
        seek
    }

    pub(crate) fn release(self, terminal: &mut Terminal) {
        let known = self.known.map(|(_, mark)| mark);
        for mark in self.here.into_iter().chain(known) {
            terminal.unmark(mark);
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Goes to the next place, or the one before.
    pub(crate) fn turn(&mut self, forward: bool) {
        self.turns.push(forward);
        self.is_asked = true;
        self.goes = true;
    }

    /// The screen is to be told again.
    pub(crate) fn ask(&mut self) {
        self.is_asked = true;
    }

    /// More was written, or the size is another. To be called before still more is.
    pub(crate) fn wrote(&mut self, terminal: &mut Terminal) {
        self.is_changed = true;
        let layout = Layout::of(terminal);
        let first = self.known.as_ref().and_then(|(row, mark)| {
            let (now, _) = terminal.marked(mark)?;
            row.checked_sub(number(now))
        });
        match first {
            Some(first) if layout == self.layout && first <= MOST_GONE => {
                if first != self.first {
                    self.first = first;
                    self.drop_old(terminal);
                }
            }
            _ => self.count_anew(terminal, layout),
        }
        self.know(terminal);
    }

    /// Remembers the last row that left the screen.
    fn know(&mut self, terminal: &mut Terminal) {
        if let Some((_, mark)) = self.known.take() {
            terminal.unmark(mark);
        }
        let place = terminal.place();
        let row = place.total.checked_sub(place.rows + 1);
        self.known = row.and_then(|row| {
            let mark = terminal.mark(row, 0).ok()?;
            Some((self.first + number(row), mark))
        });
    }

    fn count_anew(&mut self, terminal: &Terminal, layout: Layout) {
        let here = self.here.as_ref().and_then(|mark| terminal.marked(mark));
        let here = here.and_then(|(row, _)| terminal.start_of(row, LONGEST_LINE).ok());
        self.from = if layout.is_full_screen != self.layout.is_full_screen {
            END
        } else if let Some(row) = here {
            Place {
                row: number(row),
                nth: self.from.nth,
            }
        } else {
            START
        };
        self.layout = layout;
        self.places.keep(0..0);
        (self.first, self.settled) = (0, 0);
        (self.seam, self.pass) = (None, None);
    }

    /// Rows before `first` are gone, maybe with the beginning of a line.
    fn drop_old(&mut self, terminal: &Terminal) {
        let first = self.first;
        self.places.keep(first..u32::MAX);
        if let Some(pass) = &mut self.pass {
            pass.next = pass.next.max(first);
        }
        if self.settled <= first {
            self.settled = first;
            return;
        }
        if !terminal.goes_on_at(0).unwrap_or(false) {
            return;
        }
        // Its parts would be others.
        if self.seam.is_some_and(|seam| first <= seam) {
            self.count_anew(terminal, self.layout);
        } else if let Ok(passage) = terminal.passage(0, 1, 1) {
            let count = passage.lines.iter().map(|(_, rest)| self.count(rest)).sum();
            self.places.add_first(first, count);
        }
    }

    fn count(&self, text: &str) -> u32 {
        number(Folded::new(text).places(&self.needle).count() as u64)
    }

    /// When [`Self::go_on`] has something to do. The screen that is not `ready` has not shown what it
    /// was told last.
    pub(crate) fn due(&self, quiet_at: Instant, is_ready: bool) -> Option<Instant> {
        if self.pass.is_some() || self.is_asked {
            return Some(self.began);
        }
        (self.is_changed && is_ready).then(|| quiet_at.min(self.began + PAUSE))
    }

    /// Looks through the next part. Returns what there is once that was the last.
    pub(crate) fn go_on(&mut self, terminal: &mut Terminal, now: Instant) -> Option<Found> {
        let place = terminal.place();
        let end = self.first + number(place.total);
        if self.pass.is_none() && self.is_changed {
            self.is_changed = false;
            self.began = now;
            self.places.keep(self.first..self.settled);
            self.pass = Some(Pass {
                next: self.settled,
                end,
                screen: end - number(place.rows),
            });
        }
        if let Some(pass) = self.pass {
            let next = self.look(terminal, pass);
            if next < pass.end.min(end) {
                self.pass = Some(Pass { next, ..pass });
                return None;
            }
            self.pass = None;
        }
        Some(self.tell(terminal))
    }

    /// Returns the row to go on with.
    fn look(&mut self, terminal: &Terminal, pass: Pass) -> u32 {
        let from = pass.next.saturating_sub(self.first);
        let passage = match terminal.passage(from.into(), PART, PART_BYTES) {
            Ok(passage) => passage,
            Err(error) => {
                log::could_not_for("look through a terminal", error);
                return u32::MAX;
            }
        };
        let mut before = None;
        for (row, text) in &passage.lines {
            self.see_seam(before, *row);
            before = Some(*row);
            let row = self.first + number(*row);
            let count = self.count(text);
            self.places.add(row, count);
            if row <= pass.screen {
                self.settled = row;
            }
        }
        self.see_seam(before, passage.end);
        self.first + number(passage.end)
    }

    fn see_seam(&mut self, before: Option<u64>, row: u64) {
        if before.is_some_and(|before| row - before >= LONGEST_LINE) {
            self.seam = Some(self.first + number(row));
        }
    }

    fn tell(&mut self, terminal: &mut Terminal) -> Found {
        self.places.settle(self.from);
        for forward in self.turns.drain(..) {
            self.places.go(forward);
        }
        let found = self.places.found();
        let at = found.at.map(|(count, at)| {
            self.from = at;
            let (row, x) = self.cell(terminal, at);
            if let Some(mark) = self.here.take() {
                terminal.unmark(mark);
            }
            self.here = terminal.mark(row, x).ok();
            FoundAt {
                number: count,
                below: terminal.place().total.saturating_sub(row + 1),
                column: x,
            }
        });
        self.is_asked = false;
        Found {
            text: self.text.clone(),
            total: found.total,
            at,
            goes: std::mem::take(&mut self.goes),
        }
    }

    /// Where the text begins.
    fn cell(&self, terminal: &Terminal, at: Place) -> (u64, u16) {
        let row = u64::from(at.row.saturating_sub(self.first));
        let line = terminal.read_line(row, row + LONGEST_LINE - 1);
        let cell = line.ok().and_then(|line| {
            let places = byte_ranges(&self.text, line.part());
            line.cell(places.get(at.nth as usize)?.start)
        });
        cell.unwrap_or((row, 0))
    }
}

fn number(row: u64) -> u32 {
    u32::try_from(row).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use redshift_vt::CellSize;

    use super::*;

    const CELL: CellSize = CellSize {
        width: 8,
        height: 16,
    };

    fn terminal(columns: u16, rows: u16) -> Terminal {
        Terminal::new(Size { columns, rows }, 10_000).unwrap()
    }

    fn write(terminal: &mut Terminal, seek: &mut Seek, text: &str) {
        terminal.write(text.as_bytes());
        seek.wrote(terminal);
    }

    fn finish(seek: &mut Seek, terminal: &mut Terminal) -> Found {
        let now = Instant::now();
        for _ in 0..1000 {
            if let Some(found) = seek.go_on(terminal, now) {
                return found;
            }
        }
        panic!("it does not end");
    }

    /// What is there without having looked before, with the row counted from the end.
    fn all(terminal: &Terminal, text: &str) -> Vec<(u64, u16)> {
        let total = terminal.place().total;
        let (mut row, mut all) = (0, Vec::new());
        while row < total {
            let line = terminal.read_line(row, row + LONGEST_LINE - 1).unwrap();
            for range in byte_ranges(text, line.part()) {
                let (at, x) = line.cell(range.start).unwrap();
                all.push((total - 1 - at, x));
            }
            row = line.rows().1 + 1;
        }
        all
    }

    fn assert_right(found: &Found, terminal: &Terminal, context: &str) {
        let all = all(terminal, &found.text);
        assert_eq!(found.total as usize, all.len(), "{context}");
        let at = (found.at.as_ref()).map(|at| (at.number, (at.below, at.column)));
        let wanted = at.map(|(number, _)| (number, all[number as usize - 1]));
        assert_eq!(at, wanted, "{context}");
        assert_eq!(at.is_none(), all.is_empty(), "{context}");
    }

    #[test]
    fn it_begins_above_the_last_row_that_was_seen_and_goes_round() {
        let mut terminal = terminal(20, 4);
        terminal.write("make a\r\n\r\nMAKE make\r\n1\r\n2\r\nmake\r\n3\r\n4\r\n5".as_bytes());
        let mut seek = Seek::new("make".into(), 4, &mut terminal, Instant::now());
        let found = finish(&mut seek, &mut terminal);
        let at = |number, below, column| {
            Some(FoundAt {
                number,
                below,
                column,
            })
        };
        assert_eq!((found.total, found.at, found.goes), (4, at(3, 6, 5), true));
        for (forward, wanted) in [
            (true, at(4, 3, 0)),
            (true, at(1, 8, 0)),
            (false, at(4, 3, 0)),
            (false, at(3, 6, 5)),
            (false, at(2, 6, 0)),
        ] {
            seek.turn(forward);
            assert_eq!(finish(&mut seek, &mut terminal).at, wanted);
        }
        assert_eq!(seek.due(Instant::now(), true), None);
        seek.release(&mut terminal);
    }

    #[test]
    fn where_the_user_is_stays_while_programs_write_until_it_is_gone() {
        let mut terminal = terminal(20, 4);
        terminal.write(b"fail 1\r\nfail 2\r\nfail 3\r\n");
        let mut seek = Seek::new("fail".into(), 2, &mut terminal, Instant::now());
        let found = finish(&mut seek, &mut terminal);
        assert_eq!(found.at.unwrap().number, 2);
        write(&mut terminal, &mut seek, &"fail\r\n".repeat(50));
        let found = finish(&mut seek, &mut terminal);
        assert_eq!((found.total, found.goes), (53, false));
        assert_eq!(found.at.unwrap().number, 2);
        // It is in the middle of the line now, which goes over two rows.
        let size = Size {
            columns: 5,
            rows: 6,
        };
        terminal.resize(size, CELL).unwrap();
        seek.wrote(&mut terminal);
        let found = finish(&mut seek, &mut terminal);
        assert_right(&found, &terminal, "narrow");
        assert_eq!(found.at.unwrap().number, 2);
        for _ in 0..200 {
            write(&mut terminal, &mut seek, &"fail\r\n".repeat(100));
        }
        let found = finish(&mut seek, &mut terminal);
        assert_right(&found, &terminal, "the first is gone");
        assert_eq!(found.at.unwrap().number, 1);
    }

    #[test]
    fn a_program_with_the_whole_screen_is_looked_through_by_itself() {
        let mut terminal = terminal(20, 4);
        terminal.write("one\r\n".repeat(9).as_bytes());
        let mut seek = Seek::new("one".into(), 0, &mut terminal, Instant::now());
        assert_eq!(finish(&mut seek, &mut terminal).total, 9);
        write(&mut terminal, &mut seek, "\x1b[?1049h\x1b[Hone two one");
        assert_eq!(finish(&mut seek, &mut terminal).total, 2);
        write(&mut terminal, &mut seek, "\x1b[?1049l");
        let found = finish(&mut seek, &mut terminal);
        assert_eq!((found.total, found.at.unwrap().number), (9, 9));
    }

    #[test]
    fn rows_are_counted_anew_before_their_numbers_end() {
        let mut terminal = terminal(20, 4);
        terminal.write("no\r\n".repeat(9_000).as_bytes());
        terminal.write(b"fail 1\r\nfail fail 2\r\nfail 3\r\n");
        let mut seek = Seek::new("fail".into(), 2, &mut terminal, Instant::now());
        // As if that many had gone since it began.
        seek.first = MOST_GONE;
        seek.settled = MOST_GONE;
        seek.from.row += MOST_GONE;
        seek.know(&mut terminal);
        let found = finish(&mut seek, &mut terminal);
        assert_right(&found, &terminal, "at the most");
        assert_eq!(found.at.unwrap().number, 3, "the second of that line");
        let mut was_anew = false;
        for turn in 0..=120 {
            write(&mut terminal, &mut seek, &"fail\r\n".repeat(40));
            assert!(seek.first <= MOST_GONE, "{turn}");
            was_anew |= seek.first < MOST_GONE;
            let _ = seek.go_on(&mut terminal, Instant::now());
            if turn % 20 == 0 {
                while seek.is_changed || seek.pass.is_some() {
                    let _ = seek.go_on(&mut terminal, Instant::now());
                }
                seek.ask();
                let found = finish(&mut seek, &mut terminal);
                assert_right(&found, &terminal, &format!("{turn}"));
                assert_eq!(found.at.unwrap().number, 3, "{turn}: the user stays there");
            }
        }
        assert!(was_anew, "none was gone");
        seek.turn(true);
        let found = finish(&mut seek, &mut terminal);
        assert_eq!(found.at.unwrap().number, 4);
    }

    /// Whatever is written between the parts, it ends up with what a new look finds.
    #[test]
    fn it_never_miscounts() {
        for seed in 1..=12_u64 {
            let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let mut random = |below: u64| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state % below
            };
            let mut terminal = terminal(12, 5);
            terminal.write(b"ab ab\r\n");
            let mut seek = Seek::new("ab".into(), 0, &mut terminal, Instant::now());
            for turn in 0..60 {
                let text = match random(12) {
                    0 => "ab".repeat(usize::try_from(random(3000)).unwrap()),
                    1 => "\x1b[H\x1b[Jab".into(),
                    2 => "\x1b[3J".into(),
                    3 => "\x1b[2;4r\x1b[2H\x1b[Mx\x1b[r".into(),
                    4 => "\x1b[2A\x1b[Lab\r\n".into(),
                    5 => "\x1b[?1049h".into(),
                    6 | 7 => "\x1b[?1049l".into(),
                    8 => "a道ab\r\n".repeat(usize::try_from(random(900)).unwrap()),
                    _ => "ab x ab\r\nno\r\n".repeat(usize::try_from(random(1500)).unwrap()),
                };
                write(&mut terminal, &mut seek, &text);
                if random(9) == 0 {
                    let columns = 4 + u16::try_from(random(20)).unwrap();
                    terminal.resize(Size { columns, rows: 5 }, CELL).unwrap();
                    seek.wrote(&mut terminal);
                }
                if random(3) == 0 {
                    seek.turn(random(2) == 0);
                }
                for _ in 0..random(8) {
                    let _ = seek.go_on(&mut terminal, Instant::now());
                }
                if random(4) == 0 {
                    while seek.is_changed || seek.pass.is_some() {
                        let _ = seek.go_on(&mut terminal, Instant::now());
                    }
                    seek.ask();
                    let found = finish(&mut seek, &mut terminal);
                    assert_right(&found, &terminal, &format!("{seed}, {turn}"));
                }
            }
        }
    }

    /// Run by hand, with `--release --ignored --nocapture`.
    #[test]
    #[ignore = "it only measures"]
    fn how_long_a_part_takes() {
        for (name, columns, line) in [
            ("short lines", 120, "the quick brown fox\r\n".to_owned()),
            (
                "full lines",
                200,
                format!("{}\r\n", "lorem ipsum ".repeat(16)),
            ),
            (
                "Japanese",
                200,
                format!("{}\r\n", "端末の中を探す".repeat(14)),
            ),
            ("one line", 200, "lorem ipsum ".repeat(16)),
            (
                "much for each cell",
                500,
                format!("{}\r\n", "👩\u{200d}💻\x1b[1me\u{301}\x1b[m".repeat(160)),
            ),
        ] {
            let mut terminal = terminal(columns, 50);
            for _ in 0..16_000 {
                terminal.write(line.as_bytes());
            }
            // What else this Mac does only makes it longer.
            let tries = (0..5).map(|_| {
                let began = Instant::now();
                let mut seek = Seek::new("ip".into(), 0, &mut terminal, began);
                let mut parts = Vec::new();
                loop {
                    let part = Instant::now();
                    let found = seek.go_on(&mut terminal, part);
                    parts.push(part.elapsed());
                    if found.is_some() {
                        let all = began.elapsed();
                        seek.release(&mut terminal);
                        break (parts.iter().copied().max().unwrap(), parts.len(), all);
                    }
                }
            });
            let least = tries.min().unwrap();
            let rows = terminal.place().total;
            println!("{name}: {rows} rows, longest part, parts, all: {least:?}");
            let mut seek = Seek::new("ip".into(), 0, &mut terminal, Instant::now());
            finish(&mut seek, &mut terminal);
            write(&mut terminal, &mut seek, &line);
            let again = Instant::now();
            finish(&mut seek, &mut terminal);
            println!("  after one more line {:?}", again.elapsed());
        }
    }
}
