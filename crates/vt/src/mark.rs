// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Places that stay with what is there.

use std::ptr::{NonNull, null_mut};

use crate::{Error, Terminal, check, sys};

/// A cell of a [`Terminal`], wherever that moves.
#[derive(Debug, PartialEq, Eq)]
pub struct Mark(u64);

/// What the terminal knows of its marks.
#[derive(Debug, Default)]
pub(crate) struct Marks {
    all: Vec<(u64, NonNull<std::ffi::c_void>)>,
    last: u64,
}

impl Marks {
    /// The terminal has to be there still.
    pub(crate) fn free(&mut self) {
        for (_, handle) in self.all.drain(..) {
            // SAFETY: The handle is valid, and not used after this.
            unsafe { sys::ghostty_tracked_grid_ref_free(handle.as_ptr()) };
        }
    }
}

impl Terminal {
    /// Marks a cell until [`Terminal::unmark`].
    ///
    /// # Errors
    ///
    /// There is no such cell, or no memory.
    pub fn mark(&mut self, row: u64, x: u16) -> Result<Mark, Error> {
        let y = u32::try_from(row).unwrap_or(u32::MAX);
        let point = sys::Point {
            tag: sys::POINT_SCREEN,
            value: sys::Coordinate { x, y }.into(),
        };
        let mut handle = null_mut();
        // SAFETY: The terminal is valid, and the handle is written to a place for one.
        check(unsafe {
            sys::ghostty_terminal_grid_ref_track(self.handle.as_ptr(), point, &raw mut handle)
        })?;
        let handle = NonNull::new(handle).ok_or(Error::OutOfMemory)?;
        self.marks.last += 1;
        self.marks.all.push((self.marks.last, handle));
        Ok(Mark(self.marks.last))
    }

    /// The row and the column of the cell. `None` if it is gone. One from before a program took the
    /// whole screen, or gave it back, says nothing about what is there since.
    pub fn marked(&self, mark: &Mark) -> Option<(u64, u16)> {
        let (_, handle) = self
            .marks
            .all
            .iter()
            .find(|(number, _)| *number == mark.0)?;
        let mut at = sys::Coordinate::default();
        // SAFETY: The handle is valid, and the value has the type that the header names.
        check(unsafe {
            sys::ghostty_tracked_grid_ref_point(handle.as_ptr(), sys::POINT_SCREEN, &raw mut at)
        })
        .ok()?;
        Some((at.y.into(), at.x))
    }

    #[expect(clippy::needless_pass_by_value, reason = "it marks nothing after this")]
    pub fn unmark(&mut self, mark: Mark) {
        let Mark(number) = mark;
        if let Some(at) = self
            .marks
            .all
            .iter()
            .position(|(other, _)| *other == number)
        {
            let (_, handle) = self.marks.all.swap_remove(at);
            // SAFETY: The handle is valid, and not used after this.
            unsafe { sys::ghostty_tracked_grid_ref_free(handle.as_ptr()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{LONGEST_LINE, Size, Terminal};

    fn terminal(text: &str) -> Terminal {
        let size = Size {
            columns: 10,
            rows: 4,
        };
        let mut terminal = Terminal::new(size, 1000).unwrap();
        terminal.write(text.as_bytes());
        terminal
    }

    #[test]
    fn a_mark_stays_with_its_cell_until_that_is_gone() {
        let size = Size {
            columns: 10,
            rows: 4,
        };
        let mut terminal = Terminal::new(size, 10_000).unwrap();
        let mut lines = 0;
        let mut write = |terminal: &mut Terminal, more: u64| {
            for _ in 0..more {
                terminal.write(format!("{lines}\r\n").as_bytes());
                lines += 1;
            }
        };
        write(&mut terminal, 9_000);
        let (old, new) = (
            terminal.mark(1, 2).unwrap(),
            terminal.mark(8_999, 0).unwrap(),
        );
        assert_eq!(terminal.marked(&old), Some((1, 2)));
        write(&mut terminal, 3_000);
        assert_eq!(terminal.marked(&old), None);
        let (row, _) = terminal.marked(&new).unwrap();
        assert!(row < 8_999);
        let there = terminal.read_line(row, row).unwrap();
        assert_eq!(there.part(), "8999");
        terminal.write(b"\x1b[3J");
        assert_eq!(terminal.marked(&new), None);
        terminal.unmark(old);
        assert!(terminal.mark(5000, 0).is_err());
    }

    #[test]
    fn a_passage_says_where_each_line_begins() {
        let long = "0123456789".repeat(3);
        let text = format!("\r\n\r\none\r\n{long}\r\n\r\n道 two  \r\n\r\n\r\nend");
        let terminal = terminal(&text);
        let read = |first, rows| {
            let passage = terminal.passage(first, rows, 9999).unwrap();
            (passage.lines, passage.end)
        };
        let all = [
            (0, ""),
            (1, ""),
            (2, "one"),
            (3, &long),
            (6, ""),
            (7, "道 two"),
            (8, ""),
            (9, ""),
            (10, "end"),
        ];
        let all: Vec<_> = all
            .iter()
            .map(|(row, text)| (*row, (*text).to_owned()))
            .collect();
        assert_eq!(read(0, 100), (all.clone(), 11));
        assert_eq!(read(0, 4), (all[..4].to_vec(), 6));
        assert_eq!(read(6, 3), (all[4..7].to_vec(), 9));
        assert_eq!(terminal.passage(0, 100, 33).unwrap().end, 6);
        assert_eq!(read(4, 1), (vec![(4, long[10..].to_owned())], 6));
        assert!(terminal.passage(11, 1, 1).is_err());
        for (row, wanted) in [(2, 2), (3, 3), (5, 3), (6, 6)] {
            assert_eq!(terminal.start_of(row, 9).unwrap(), wanted, "{row}");
        }
        let line = terminal.read_line(3, 100).unwrap();
        assert_eq!((line.part(), line.rows()), (&*long, (3, 5)));
        assert_eq!(
            [0, 9, 10, 29].map(|at| line.cell(at).unwrap()),
            [(3, 0), (3, 9), (4, 0), (5, 9)]
        );
    }

    #[test]
    fn a_line_that_is_too_long_is_read_in_parts() {
        let rows = usize::try_from(LONGEST_LINE).unwrap() + 2;
        let terminal = terminal(&format!("a\r\n{}\r\nz", "0123456789".repeat(rows)));
        let passage = terminal.passage(0, 9999, 9999).unwrap();
        let lines: Vec<_> = passage
            .lines
            .iter()
            .map(|(row, text)| (*row, text.len()))
            .collect();
        let whole = 10 * (rows - 2);
        let end = LONGEST_LINE + 1;
        assert_eq!(lines, [(0, 1), (1, whole), (end, 20), (end + 2, 1)]);
    }
}
