// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A line as a program wrote it, which can go over several rows, and what it links to.

use std::ops::Range;
use std::ptr::null_mut;

use crate::{Error, Terminal, check, sys};

/// Rows of one line that are read, before and after the one that is asked about.
const MOST_ROWS: u64 = 64;
/// Rows after which [`Terminal::passage`] counts the rest of a line as another one.
pub const LONGEST_LINE: u64 = 256;

/// Cells side by side in a row, which is counted from the first that is seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub row: i64,
    pub first: u16,
    /// Before this.
    pub end: u16,
}

#[derive(Debug)]
struct Cell {
    /// Where its text begins.
    start: usize,
    row: u64,
    x: u16,
    is_wide: bool,
}

/// Lines one below the other.
#[derive(Debug, PartialEq, Eq)]
pub struct Passage {
    /// Each with its first row, and without what is blank at its end.
    pub lines: Vec<(u64, String)>,
    /// The row after the last line.
    pub end: u64,
}

/// The line that has a certain cell.
#[derive(Debug)]
pub struct Line {
    text: String,
    cells: Vec<Cell>,
    /// Which of the cells it is.
    at: usize,
    is_whole: bool,
    link: Option<(String, Range<usize>)>,
    /// The first row that is seen.
    seen: u64,
}

impl Line {
    /// A cell without a character is a space. `None` if the line is so long that a part is missing.
    pub fn text(&self) -> Option<&str> {
        self.is_whole.then_some(&*self.text)
    }

    /// Where in the text the cell is.
    pub fn at(&self) -> usize {
        self.cells[self.at].start
    }

    /// The text that is there, without what is blank at its end, if it is only a part of the line too.
    pub fn part(&self) -> &str {
        self.text.trim_end_matches(' ')
    }

    /// Its first row and the last of what is there.
    pub fn rows(&self) -> (u64, u64) {
        let row = |cell: Option<&Cell>| cell.map_or(0, |cell| cell.row);
        (row(self.cells.first()), row(self.cells.last()))
    }

    /// The row and the column where the character at a place in the text is.
    pub fn cell(&self, at: usize) -> Option<(u64, u16)> {
        let next = self.cells.partition_point(|cell| cell.start <= at);
        let cell = self.cells.get(next.checked_sub(1)?)?;
        Some((cell.row, cell.x))
    }

    /// Where a program says that the cell leads, whatever the text there is, and what else beside it
    /// leads to the same.
    pub fn link(&self) -> Option<(&str, Vec<Span>)> {
        let (address, cells) = self.link.as_ref()?;
        Some((address, spans(&self.cells[cells.clone()], self.seen)))
    }

    /// Where a part of the text is.
    pub fn spans(&self, text: Range<usize>) -> Vec<Span> {
        let first = self.cells.partition_point(|cell| cell.start < text.start);
        let end = self.cells.partition_point(|cell| cell.start < text.end);
        spans(&self.cells[first..end.max(first)], self.seen)
    }
}

fn spans(cells: &[Cell], seen: u64) -> Vec<Span> {
    let rows = cells.chunk_by(|one, next| one.row == next.row);
    rows.filter_map(|cells| {
        let (first, last) = (cells.first()?, cells.last()?);
        Some(Span {
            row: first.row.cast_signed() - seen.cast_signed(),
            first: first.x,
            end: last.x + 1 + u16::from(last.is_wide),
        })
    })
    .collect()
}

/// A row of the terminal. Only good until that changes.
#[derive(Clone, Copy)]
struct Row {
    place: sys::GridRef,
    /// The line goes on in the next.
    goes_on: bool,
    /// It began in the one before.
    began: bool,
}

impl Terminal {
    /// The line at a place, counted in cells from the top left of what is seen, with parts of them.
    /// `None` if there is no cell.
    ///
    /// # Errors
    ///
    /// The library refuses to read it.
    pub fn line_at(&self, (x, y): (f32, f32)) -> Result<Option<Line>, Error> {
        let (size, seen) = (self.size(), self.place().first);
        let is_within = |at: f32, cells: u16| (0.0..f32::from(cells)).contains(&at);
        if !is_within(x, size.columns) || !is_within(y, size.rows) {
            return Ok(None);
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "it is within the cells"
        )]
        let (x, at) = (x as u16, seen + y as u64);
        let first = self.start_of(at, MOST_ROWS)?;
        let mut line = self.read_line(first, at + MOST_ROWS)?;
        line.at = (line.cells).partition_point(|cell| (cell.row, cell.x) <= (at, x));
        line.at = line.at.saturating_sub(1);
        if line.cells.is_empty() {
            return Ok(None);
        }
        line.link = self.link_in(&line)?;
        Ok(Some(line))
    }

    /// The first row of the line that `row` is in, or one that is `most` rows before it.
    ///
    /// # Errors
    ///
    /// There is no such row.
    pub fn start_of(&self, row: u64, most: u64) -> Result<u64, Error> {
        let mut first = row;
        while first > 0 && row - first < most && self.row(first)?.began {
            first -= 1;
        }
        Ok(first)
    }

    /// Whether the line that `row` is in began before it.
    ///
    /// # Errors
    ///
    /// There is no such row.
    pub fn goes_on_at(&self, row: u64) -> Result<bool, Error> {
        Ok(self.row(row)?.began)
    }

    /// The line from the row `first` to its end, or to the row `last`.
    ///
    /// # Errors
    ///
    /// The library refuses to read it.
    pub fn read_line(&self, first: u64, last: u64) -> Result<Line, Error> {
        let place = self.place();
        let last = last.min(place.total.saturating_sub(1));
        let columns = self.size().columns;
        let mut line = Line {
            text: String::new(),
            cells: Vec::new(),
            at: 0,
            is_whole: !self.row(first)?.began,
            link: None,
            seen: place.first,
        };
        for number in first..=last {
            let row = self.row(number)?;
            for x in 0..columns {
                line.read(&sys::GridRef { x, ..row.place }, number, x)?;
            }
            if !row.goes_on {
                break;
            }
            line.is_whole &= number < last;
        }
        Ok(line)
    }

    /// Lines from the row `first` on, until they have `rows` rows or `bytes` bytes. The first row begins
    /// a line, also if it goes on with one.
    ///
    /// # Errors
    ///
    /// There is no such row, or no memory.
    pub fn passage(&self, first: u64, rows: u64, bytes: usize) -> Result<Passage, Error> {
        let total = self.place().total;
        let last_column = self.size().columns.saturating_sub(1);
        let mut lines = Vec::new();
        let (mut end, mut length) = (first, 0);
        while lines.is_empty() || end < total && end - first < rows && length < bytes {
            let start = end;
            let begin = self.row(start)?;
            let mut last = begin;
            end += 1;
            while last.goes_on && end < total && end - start < LONGEST_LINE {
                last = self.row(end)?;
                end += 1;
            }
            let part = sys::Selection {
                start: begin.place,
                end: sys::GridRef {
                    x: last_column,
                    ..last.place
                },
                ..sys::Selection::default()
            };
            let text = self.text_of(&part)?;
            length += text.len();
            lines.push((start, text));
        }
        Ok(Passage { lines, end })
    }

    fn link_in(&self, line: &Line) -> Result<Option<(String, Range<usize>)>, Error> {
        let address_of = |cell: &Cell| -> Result<String, Error> {
            let place = sys::GridRef {
                x: cell.x,
                ..self.row(cell.row)?.place
            };
            address(&place)
        };
        let wanted = address_of(&line.cells[line.at])?;
        if wanted.is_empty() {
            return Ok(None);
        }
        let (mut first, mut end) = (line.at, line.at + 1);
        while first > 0 && address_of(&line.cells[first - 1])? == wanted {
            first -= 1;
        }
        while end < line.cells.len() && address_of(&line.cells[end])? == wanted {
            end += 1;
        }
        Ok(Some((wanted, first..end)))
    }

    fn row(&self, number: u64) -> Result<Row, Error> {
        let y = u32::try_from(number).unwrap_or(u32::MAX);
        let point = sys::Point {
            tag: sys::POINT_SCREEN,
            value: sys::Coordinate { x: 0, y }.into(),
        };
        let mut place = sys::GridRef::default();
        let (mut row, mut goes_on, mut began) = (0, false, false);
        // SAFETY: The handle is valid, the place is of this moment, and the values have the types that
        // the header names.
        unsafe {
            check(sys::ghostty_terminal_grid_ref(
                self.handle.as_ptr(),
                point,
                &raw mut place,
            ))?;
            check(sys::ghostty_grid_ref_row(&raw const place, &raw mut row))?;
            check(sys::ghostty_row_get(
                row,
                sys::ROW_WRAP,
                (&raw mut goes_on).cast(),
            ))?;
            check(sys::ghostty_row_get(
                row,
                sys::ROW_WRAP_CONTINUATION,
                (&raw mut began).cast(),
            ))?;
        }
        Ok(Row {
            place,
            goes_on,
            began,
        })
    }
}

impl Line {
    /// Adds the cell at `place`, unless it only belongs to a wide one.
    fn read(&mut self, place: &sys::GridRef, row: u64, x: u16) -> Result<(), Error> {
        let (mut cell, mut width) = (0, 0);
        // SAFETY: The place is of this moment, and the values have the types that the header names.
        unsafe {
            check(sys::ghostty_grid_ref_cell(place, &raw mut cell))?;
            check(sys::ghostty_cell_get(
                cell,
                sys::CELL_WIDE,
                (&raw mut width).cast(),
            ))?;
        }
        if width == sys::WIDE_SPACER_TAIL || width == sys::WIDE_SPACER_HEAD {
            return Ok(());
        }
        self.cells.push(Cell {
            start: self.text.len(),
            row,
            x,
            is_wide: width == sys::WIDE_WIDE,
        });
        let before = self.text.len();
        // SAFETY: The place is of this moment, and the function writes no more than there is room for.
        let scalars = read_all(|buffer, room, length| unsafe {
            sys::ghostty_grid_ref_graphemes(place, buffer, room, length)
        })?;
        self.text
            .extend(scalars.into_iter().filter_map(char::from_u32));
        if self.text.len() == before {
            self.text.push(' ');
        }
        Ok(())
    }
}

/// The address that a program gave to the cell at `place`. Empty if there is none.
fn address(place: &sys::GridRef) -> Result<String, Error> {
    // SAFETY: The place is of this moment, and the function writes no more than there is room for.
    let bytes = read_all(|buffer, room, length| unsafe {
        sys::ghostty_grid_ref_hyperlink_uri(place, buffer, room, length)
    })?;
    // One that is no text would only look like another.
    Ok(String::from_utf8(bytes).unwrap_or_default())
}

/// What `read` writes, which is asked for its length first.
fn read_all<T: Clone + Default>(
    read: impl Fn(*mut T, usize, *mut usize) -> i32,
) -> Result<Vec<T>, Error> {
    let mut length = 0;
    let code = read(null_mut(), 0, &raw mut length);
    if code != sys::OUT_OF_SPACE {
        check(code)?;
    }
    let mut all = vec![T::default(); length];
    if length > 0 {
        check(read(all.as_mut_ptr(), length, &raw mut length))?;
        all.truncate(length);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Size;

    fn terminal(text: &str) -> Terminal {
        let size = Size {
            columns: 10,
            rows: 4,
        };
        let mut terminal = Terminal::new(size, 1000).unwrap();
        terminal.write(text.as_bytes());
        terminal
    }

    fn span(row: i64, first: u16, end: u16) -> Span {
        Span { row, first, end }
    }

    #[test]
    fn a_line_goes_over_rows() {
        let terminal = terminal("one\r\n0123456789abc def\r\nend");
        let line = terminal.line_at((2.5, 2.1)).unwrap().unwrap();
        let text = line.text().unwrap();
        assert_eq!(text.trim_end(), "0123456789abc def");
        assert_eq!(&text[line.at()..=line.at()], "c");
        assert_eq!(line.spans(8..13), [span(1, 8, 10), span(2, 0, 3)]);
        assert_eq!(line.spans(3..3), []);
        assert_eq!(line.link(), None);
        for nowhere in [(-0.5, 0.0), (10.0, 0.0), (0.0, 4.0)] {
            assert!(terminal.line_at(nowhere).unwrap().is_none());
        }
    }

    #[test]
    fn wide_characters_are_one_with_both_cells() {
        // The last does not fit into the first row.
        let terminal = terminal("a道e\u{301}56789道b");
        let line = terminal.line_at((2.5, 0.5)).unwrap().unwrap();
        let text = line.text().unwrap();
        assert!(text.starts_with("a道e\u{301}56789"), "{text}");
        assert_eq!(line.at(), 1);
        assert_eq!(line.spans(1..4), [span(0, 1, 3)]);
        let after = text.rfind('道').unwrap();
        assert!(!text[..after].contains(' ') || text[..after].ends_with(' '));
        assert_eq!(line.spans(after..after + 3).len(), 1);
    }

    #[test]
    fn a_link_is_what_the_program_says_and_not_its_text() {
        let linked = |to: &str, text: &str| format!("\x1b]8;;{to}\x1b\\{text}\x1b]8;;\x1b\\");
        let (one, other) = (
            linked("https://a.b/c", "http://x.y"),
            linked("file:///c", "z"),
        );
        let terminal = terminal(&format!("- {one}{other} d"));
        let at = |at| terminal.line_at(at).unwrap().unwrap();
        let line = at((0.5, 1.5));
        let spans = vec![span(0, 2, 10), span(1, 0, 2)];
        assert_eq!(line.link(), Some(("https://a.b/c", spans)));
        let other = Some(("file:///c", vec![span(1, 2, 3)]));
        assert_eq!(at((2.5, 1.5)).link(), other);
        assert_eq!(at((0.5, 0.5)).link(), None);
    }

    #[test]
    fn rows_are_counted_from_what_is_seen_and_a_part_is_no_line() {
        let mut terminal = terminal(&"0123456789".repeat(6));
        terminal.scroll_to(1);
        let line = terminal.line_at((0.5, 0.5)).unwrap().unwrap();
        assert_eq!(line.spans(0..12), [span(-1, 0, 10), span(0, 0, 2)]);
        terminal.write("0123456789".repeat(80).as_bytes());
        let line = terminal.line_at((0.5, 0.5)).unwrap().unwrap();
        assert_eq!(line.text(), None);
    }
}
