// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is to be drawn of a terminal: a copy of what can be seen of it.

use std::ffi::{c_int, c_void};
use std::ptr::{NonNull, null, null_mut};

use crate::{Error, Rgb, Terminal, check, sys};

/// Rows beyond each edge, for when a part of one is seen.
const BEYOND: u16 = 1;
/// Bytes that the text of nearly every cell fits in.
const USUAL_TEXT: usize = 64;

/// What there is to draw anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Nothing,
    /// The rows that say so, and the cursor.
    Rows,
    /// Rows moved, or something changed that concerns all. A row with the ID of one that was there
    /// before looks as it did, unless it says otherwise or the colors or the size changed.
    All,
}

/// The same as long as it is the same line, wherever it is seen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[repr(C)]
pub struct RowId(pub [u64; 2]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// 0 is the first that is seen. There can be one before it, and one after the last.
    pub y: i32,
    pub id: RowId,
    pub is_changed: bool,
    /// The first and the last cell that are selected.
    pub selected: Option<(u16, u16)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Underline {
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// How the text of a cell looks, besides its colors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style(u16);

impl Style {
    pub const BOLD: Self = Self(1);
    pub const ITALIC: Self = Self(1 << 1);
    pub const FAINT: Self = Self(1 << 2);
    /// The colors of text and background are to be exchanged.
    pub const INVERSE: Self = Self(1 << 4);
    pub const INVISIBLE: Self = Self(1 << 5);
    pub const STRIKETHROUGH: Self = Self(1 << 6);
    pub const OVERLINE: Self = Self(1 << 7);

    /// All of them, and from 8 on the number of the [`Underline`].
    pub fn bits(self) -> u16 {
        self.0
    }

    pub fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn underline(self) -> Underline {
        match self.0 >> 8 & 7 {
            0 => Underline::None,
            2 => Underline::Double,
            3 => Underline::Curly,
            4 => Underline::Dotted,
            5 => Underline::Dashed,
            _ => Underline::Single,
        }
    }
}

/// A color that is `None` is the one that is usual there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell<'view> {
    pub x: u16,
    /// Takes the room of two. The second one is left out.
    pub is_wide: bool,
    /// One character, of several code points or none.
    pub text: &'view str,
    pub foreground: Option<Rgb>,
    pub background: Option<Rgb>,
    pub underline: Option<Rgb>,
    pub style: Style,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
}

/// On a wide character it is at the first of its cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    /// Programs hide it, but text that is not entered yet belongs there all the same.
    pub is_shown: bool,
    pub x: u16,
    pub y: u16,
    pub shape: CursorShape,
    /// If a program chose one.
    pub color: Option<Rgb>,
}

/// It has nothing of a terminal before [`View::update`].
#[derive(Debug)]
pub struct View {
    state: Owned,
    rows: Owned,
    cells: Owned,
    colors: Box<sys::StateColors>,
    text: Vec<u8>,
}

// SAFETY: The library keeps nothing about threads; only one may use what it made at a time, which
// `&mut` makes sure of. What takes `&self` is not `Sync`.
unsafe impl Send for View {}

/// Something of the library's, and what gives it back.
#[derive(Debug)]
struct Owned(NonNull<c_void>, unsafe extern "C" fn(sys::Handle));

impl Owned {
    /// # Safety
    ///
    /// `free` has to be what the library has for what `new` makes.
    unsafe fn new(
        new: unsafe extern "C" fn(*const c_void, *mut sys::Handle) -> c_int,
        free: unsafe extern "C" fn(sys::Handle),
    ) -> Result<Self, Error> {
        let mut handle = null_mut();
        // SAFETY: The handle is written to a place for one.
        check(unsafe { new(null(), &raw mut handle) })?;
        let handle = NonNull::new(handle).ok_or(Error::OutOfMemory)?;
        Ok(Self(handle, free))
    }

    fn handle(&self) -> sys::Handle {
        self.0.as_ptr()
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: The handle is valid, and not used after this.
        unsafe { self.1(self.handle()) };
    }
}

impl View {
    /// # Errors
    ///
    /// There is no memory.
    pub fn new() -> Result<Self, Error> {
        // SAFETY: Each is given back as what it is.
        let (state, rows, cells) = unsafe {
            (
                Owned::new(
                    sys::ghostty_render_state_new,
                    sys::ghostty_render_state_free,
                )?,
                Owned::new(
                    sys::ghostty_render_state_row_iterator_new,
                    sys::ghostty_render_state_row_iterator_free,
                )?,
                Owned::new(
                    sys::ghostty_render_state_row_cells_new,
                    sys::ghostty_render_state_row_cells_free,
                )?,
            )
        };
        let beyond = sys::Overscan {
            above: BEYOND,
            below: BEYOND,
        };
        // SAFETY: The handle is valid, and the value has the type that the header names.
        check(unsafe {
            sys::ghostty_render_state_set(
                state.handle(),
                sys::STATE_OPT_OVERSCAN,
                (&raw const beyond).cast(),
            )
        })?;
        let colors = Box::new(sys::StateColors {
            size: size_of::<sys::StateColors>(),
            background: sys::Color::default(),
            foreground: sys::Color::default(),
            cursor: sys::Color::default(),
            has_cursor: false,
            palette: [sys::Color::default(); 256],
        });
        Ok(Self {
            state,
            rows,
            cells,
            colors,
            text: vec![0; USUAL_TEXT],
        })
    }

    /// Takes over what can be seen of `terminal`. The change is that since the last time; a terminal
    /// tells it only once, so each has a view of its own.
    ///
    /// # Errors
    ///
    /// There is no memory.
    pub fn update(&mut self, terminal: &mut Terminal) -> Result<Change, Error> {
        let state = self.state.handle();
        let mut dirty = sys::DIRTY_FALSE;
        // SAFETY: Both handles are valid, and the values have the types that the header names.
        unsafe {
            check(sys::ghostty_render_state_clean(state))?;
            check(sys::ghostty_render_state_update(
                state,
                terminal.handle.as_ptr(),
            ))?;
            check(sys::ghostty_render_state_get(
                state,
                sys::STATE_DIRTY,
                (&raw mut dirty).cast(),
            ))?;
            check(sys::ghostty_render_state_get(
                state,
                sys::STATE_COLORS,
                (&raw mut *self.colors).cast(),
            ))?;
        }
        Ok(match dirty {
            sys::DIRTY_FALSE => Change::Nothing,
            sys::DIRTY_PARTIAL => Change::Rows,
            _ => Change::All,
        })
    }

    pub fn foreground(&self) -> Rgb {
        self.colors.foreground.into()
    }

    pub fn background(&self) -> Rgb {
        self.colors.background.into()
    }

    /// `None` if it is hidden or not in what is seen.
    pub fn cursor(&self) -> Option<Cursor> {
        let mut cursor = sys::Cursor {
            size: size_of::<sys::Cursor>(),
            ..Default::default()
        };
        // SAFETY: The handle is valid, and the value has the type that the header names.
        let code = unsafe {
            sys::ghostty_render_state_get(
                self.state.handle(),
                sys::STATE_CURSOR,
                (&raw mut cursor).cast(),
            )
        };
        let is_there = code == sys::SUCCESS && cursor.is_in_viewport;
        is_there.then(|| Cursor {
            is_shown: cursor.visible,
            x: cursor.x - u16::from(cursor.wide_tail),
            y: cursor.y,
            shape: match cursor.style {
                sys::CURSOR_BAR => CursorShape::Bar,
                sys::CURSOR_UNDERLINE => CursorShape::Underline,
                _ => CursorShape::Block,
            },
            color: (self.colors.has_cursor).then_some(self.colors.cursor.into()),
        })
    }

    /// Goes through the rows from above.
    ///
    /// # Errors
    ///
    /// There is no memory.
    pub fn each_row(&mut self, mut look: impl FnMut(Row, Cells<'_>)) -> Result<(), Error> {
        let mut rows = self.rows.handle();
        // SAFETY: Both handles are valid, and the state is not updated while the rows are used.
        check(unsafe {
            sys::ghostty_render_state_get(
                self.state.handle(),
                sys::STATE_ROW_ITERATOR,
                (&raw mut rows).cast(),
            )
        })?;
        // SAFETY: The handle is valid.
        while unsafe { sys::ghostty_render_state_row_iterator_next(rows) } {
            let mut row = Row {
                y: 0,
                id: RowId::default(),
                is_changed: false,
                selected: None,
            };
            let mut cells = self.cells.handle();
            for (data, value) in [
                (sys::ROW_VIEWPORT_Y, (&raw mut row.y).cast()),
                (sys::ROW_ID, (&raw mut row.id).cast()),
                (sys::ROW_DIRTY, (&raw mut row.is_changed).cast()),
                (sys::ROW_CELLS, (&raw mut cells).cast()),
            ] {
                // SAFETY: The handles are valid, and each value has the type that the header names.
                check(unsafe { sys::ghostty_render_state_row_get(rows, data, value) })?;
            }
            let mut selected = sys::RowSelection {
                size: size_of::<sys::RowSelection>(),
                ..Default::default()
            };
            // SAFETY: The handle is valid, and the value has the type that the header names. It has
            // none if nothing of the row is selected.
            let code = unsafe {
                sys::ghostty_render_state_row_get(
                    rows,
                    sys::ROW_SELECTION,
                    (&raw mut selected).cast(),
                )
            };
            row.selected = (code == sys::SUCCESS).then_some((selected.start_x, selected.end_x));
            look(
                row,
                Cells {
                    handle: cells,
                    next: 0,
                    palette: &self.colors.palette,
                    text: &mut self.text,
                },
            );
        }
        Ok(())
    }
}

/// Those of one row.
#[derive(Debug)]
pub struct Cells<'view> {
    handle: sys::Handle,
    next: u16,
    palette: &'view [sys::Color; 256],
    text: &'view mut Vec<u8>,
}

impl Cells<'_> {
    /// The next from the left. Its text is there until the one after it.
    pub fn next(&mut self) -> Option<Cell<'_>> {
        let (x, width) = loop {
            // SAFETY: The handle is valid.
            if !unsafe { sys::ghostty_render_state_row_cells_next(self.handle) } {
                return None;
            }
            let x = self.next;
            self.next += 1;
            let width = self.width();
            if width != sys::WIDE_SPACER_TAIL {
                break (x, width);
            }
        };
        let mut style = sys::Style::default();
        // SAFETY: The value has the type that the header names.
        unsafe { self.get(sys::CELLS_STYLE, &mut style) };
        let underline = match style.underline.tag {
            sys::COLOR_PALETTE => Some(self.palette[usize::from(style.underline.value[0])].into()),
            sys::COLOR_RGB => Some(Rgb(style.underline.value)),
            _ => None,
        };
        let foreground = self.color(sys::CELLS_FG_COLOR);
        let background = self.color(sys::CELLS_BG_COLOR);
        let length = self.read_text();
        Some(Cell {
            x,
            is_wide: width == sys::WIDE_WIDE,
            text: std::str::from_utf8(&self.text[..length]).unwrap_or("\u{fffd}"),
            foreground,
            background,
            underline,
            style: Style(style.flags),
        })
    }

    /// # Safety
    ///
    /// `T` has to be what the library writes for `data`.
    unsafe fn get<T>(&self, data: c_int, value: &mut T) -> c_int {
        let value = std::ptr::from_mut(value).cast();
        // SAFETY: The handle is valid; the caller sees to the value.
        unsafe { sys::ghostty_render_state_row_cells_get(self.handle, data, value) }
    }

    fn width(&self) -> c_int {
        let (mut raw, mut width) = (0_u64, 0);
        // SAFETY: The values have the types that the header names.
        unsafe {
            self.get(sys::CELLS_RAW, &mut raw);
            sys::ghostty_cell_get(raw, sys::CELL_WIDE, (&raw mut width).cast());
        }
        width
    }

    fn color(&self, data: c_int) -> Option<Rgb> {
        let mut color = sys::Color::default();
        // SAFETY: The value has the type that the header names for both colors.
        let code = unsafe { self.get(data, &mut color) };
        (code == sys::SUCCESS).then_some(color.into())
    }

    /// Returns the bytes that are there now.
    fn read_text(&mut self) -> usize {
        loop {
            let mut buffer = sys::Buffer {
                bytes: self.text.as_mut_ptr(),
                capacity: self.text.len(),
                length: 0,
            };
            // SAFETY: The value has the type that the header names, with the room that it says.
            match unsafe { self.get(sys::CELLS_UTF8, &mut buffer) } {
                sys::SUCCESS => return buffer.length,
                sys::OUT_OF_SPACE if buffer.length > self.text.len() => {
                    self.text.resize(buffer.length, 0);
                }
                _ => return 0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::{CellSize, Colors, Scheme, Size};

    const SIZE: Size = Size {
        columns: 12,
        rows: 4,
    };
    const RED: Rgb = Rgb([200, 1, 2]);

    fn terminal() -> Terminal {
        let mut terminal = Terminal::new(SIZE, 1000).unwrap();
        let mut named = [Rgb::default(); 16];
        named[1] = RED;
        let colors = Colors {
            scheme: Scheme::Dark,
            foreground: Rgb([250; 3]),
            background: Rgb([10; 3]),
            named,
        };
        terminal.set_colors(&colors).unwrap();
        terminal
    }

    fn shown(terminal: &mut Terminal) -> View {
        let mut view = View::new().unwrap();
        assert_eq!(view.update(terminal), Ok(Change::All));
        view
    }

    /// The text of each row, with its place, ID and whether it changed.
    fn lines(view: &mut View) -> Vec<(Row, String)> {
        let mut lines = Vec::new();
        view.each_row(|row, mut cells| {
            let mut line = String::new();
            while let Some(cell) = cells.next() {
                line.push_str(if cell.text.is_empty() { " " } else { cell.text });
            }
            lines.push((row, line.trim_end().to_owned()));
        })
        .unwrap();
        lines
    }

    /// The cells of the first row, as `look` sees them.
    fn first<T>(written: &str, look: impl Fn(Cell<'_>) -> T) -> Vec<T> {
        let mut terminal = terminal();
        terminal.write(written.as_bytes());
        let mut seen = Vec::new();
        let mut view = shown(&mut terminal);
        view.each_row(|row, mut cells| {
            while let Some(cell) = cells.next().filter(|_| row.y == 0) {
                seen.push(look(cell));
            }
        })
        .unwrap();
        seen
    }

    #[test]
    fn characters_have_the_room_that_they_take() {
        let written = "aが👩\u{200d}💻e\u{301}|";
        let cells = first(written, |cell| (cell.x, cell.is_wide, cell.text.to_owned()));
        let expected = [
            (0, false, "a"),
            (1, true, "が"),
            (3, true, "👩\u{200d}💻"),
            (5, false, "e\u{301}"),
            (6, false, "|"),
            (7, false, ""),
        ]
        .map(|(x, is_wide, text)| (x, is_wide, text.to_owned()));
        assert_eq!(cells[..6], expected);
        assert_eq!(cells.len(), 10, "two cells are the second of another");
    }

    #[test]
    fn text_of_many_code_points_is_whole() {
        let written = format!("e{}", "\u{301}".repeat(USUAL_TEXT));
        let cells = first(&written, |cell| cell.text.to_owned());
        assert_eq!(cells[0], written);
        assert_eq!(cells[1], "");
    }

    #[test]
    fn colors_are_told_only_where_a_program_chose_them() {
        let written = "a\x1b[31mb\x1b[48;2;1;2;3mc\x1b[0;4;58;5;1md\x1b[0;38;5;231me";
        let cells = first(written, |cell| {
            (cell.foreground, cell.background, cell.underline)
        });
        let white = Some(Rgb([255; 3]));
        assert_eq!(cells[0], (None, None, None));
        assert_eq!(cells[1], (Some(RED), None, None));
        assert_eq!(cells[2], (Some(RED), Some(Rgb([1, 2, 3])), None));
        assert_eq!(cells[3], (None, None, Some(RED)));
        assert_eq!(cells[4], (white, None, None));
    }

    #[test]
    fn an_empty_cell_can_have_a_background() {
        let cells = first("\x1b[41m\x1b[K", |cell| (cell.text.len(), cell.background));
        assert_eq!(cells, [(0, Some(RED)); 12]);
    }

    #[test]
    fn styles_are_told_apart() {
        for (code, style) in [
            (1, Style::BOLD),
            (2, Style::FAINT),
            (3, Style::ITALIC),
            (7, Style::INVERSE),
            (8, Style::INVISIBLE),
            (9, Style::STRIKETHROUGH),
            (53, Style::OVERLINE),
        ] {
            let cells = first(&format!("a\x1b[{code}mb"), |cell| cell.style);
            assert_eq!(cells[0], Style::default(), "{code}");
            assert_eq!(cells[1], style, "{code}");
            assert!(cells[1].has(style), "{code}");
            assert_eq!(cells[1].underline(), Underline::None, "{code}");
        }
        for (number, underline) in [
            Underline::None,
            Underline::Single,
            Underline::Double,
            Underline::Curly,
            Underline::Dotted,
            Underline::Dashed,
        ]
        .into_iter()
        .enumerate()
        {
            let cells = first(&format!("\x1b[4:{number}ma"), |cell| cell.style);
            assert_eq!(cells[0].underline(), underline);
        }
    }

    #[test]
    fn only_what_changed_says_so() {
        let mut terminal = terminal();
        terminal.write(b"one\r\ntwo\r\n");
        let mut view = shown(&mut terminal);
        assert_eq!(view.update(&mut terminal), Ok(Change::Nothing));
        terminal.write(b"\x1b[1;4H!");
        assert_eq!(view.update(&mut terminal), Ok(Change::Rows));
        let changed: Vec<_> = (lines(&mut view).into_iter())
            .filter(|(row, _)| row.is_changed)
            .map(|(row, line)| (row.y, line))
            .collect();
        // The other is where the cursor was.
        assert_eq!(changed, [(0, "one!".to_owned()), (2, String::new())]);
    }

    #[test]
    fn a_line_is_known_again_where_it_moves_to() {
        let mut terminal = terminal();
        for number in 0..20 {
            terminal.write(format!("line {number}\r\n").as_bytes());
        }
        let mut view = shown(&mut terminal);
        let before: HashMap<_, _> = (lines(&mut view).into_iter())
            .map(|(row, line)| (row.id, line))
            .collect();
        terminal.write(b"new\r\n\x1b[2;1Hother\x1b[4;1H");
        assert_eq!(view.update(&mut terminal), Ok(Change::All));
        let mut known = 0;
        for (row, line) in lines(&mut view) {
            if let Some(before) = before.get(&row.id) {
                assert!(row.is_changed || *before == line, "{before} became {line}");
                known += 1;
            }
        }
        assert_eq!(known, 4, "all but the last");
    }

    #[test]
    fn there_is_a_row_beyond_each_edge_if_there_is_a_line() {
        let mut terminal = terminal();
        for number in 0..20 {
            terminal.write(format!("line {number}\r\n").as_bytes());
        }
        let mut view = View::new().unwrap();
        let mut places = |terminal: &mut Terminal| -> Vec<(i32, String)> {
            view.update(terminal).unwrap();
            let lines = lines(&mut view).into_iter();
            lines.map(|(row, line)| (row.y, line)).collect()
        };
        let line = |y, number: i32| (y, format!("line {number}"));
        let end = [line(-1, 16), line(0, 17), line(1, 18), line(2, 19)];
        assert_eq!(places(&mut terminal)[..4], end);
        assert_eq!(places(&mut terminal).len(), 5);
        terminal.scroll_to(5);
        let middle: Vec<_> = (-1..=4).map(|y| line(y, y + 5)).collect();
        assert_eq!(places(&mut terminal), middle);
        terminal.scroll_to(0);
        assert_eq!(places(&mut terminal)[0], line(0, 0));
    }

    #[test]
    fn the_cursor_is_where_the_terminal_has_it() {
        let mut terminal = terminal();
        terminal.write("aが".as_bytes());
        let mut view = shown(&mut terminal);
        let mut cursor = Cursor {
            is_shown: true,
            x: 3,
            y: 0,
            shape: CursorShape::Block,
            color: None,
        };
        assert_eq!(view.cursor(), Some(cursor));
        let mut after = |bytes: &str| {
            terminal.write(bytes.as_bytes());
            view.update(&mut terminal).unwrap();
            view.cursor()
        };
        cursor.x = 1;
        cursor.shape = CursorShape::Bar;
        assert_eq!(
            after("\x1b[1;3H\x1b[6 q"),
            Some(cursor),
            "on the second half"
        );
        cursor.shape = CursorShape::Underline;
        cursor.color = Some(Rgb([1, 2, 3]));
        assert_eq!(after("\x1b[4 q\x1b]12;#010203\x1b\\"), Some(cursor));
        cursor.is_shown = false;
        assert_eq!(after("\x1b[?25l"), Some(cursor));
        assert!(after("\x1b[?25h").is_some());
        assert!(after("\r\n\n\n\n\n\n").is_some());
        terminal.scroll_to(0);
        view.update(&mut terminal).unwrap();
        assert_eq!(view.cursor(), None, "it is below");
    }

    #[test]
    fn what_a_program_chose_goes_before_the_usual_colors() {
        let mut terminal = terminal();
        terminal.write(b"\x1b]11;#010203\x1b\\\x1b]4;1;#040506\x1b\\\x1b[31ma");
        let mut other = Terminal::restore(&terminal.snapshot().unwrap(), 1000).unwrap();
        let light = Colors {
            scheme: Scheme::Light,
            foreground: Rgb([20; 3]),
            background: Rgb([240; 3]),
            named: [Rgb([7; 3]); 16],
        };
        other.set_colors(&light).unwrap();
        let mut view = shown(&mut other);
        assert_eq!(view.foreground(), Rgb([20; 3]));
        assert_eq!(view.background(), Rgb([1, 2, 3]));
        let mut color = None;
        view.each_row(|row, mut cells| {
            if row.y == 0 {
                color = cells.next().unwrap().foreground;
            }
        })
        .unwrap();
        assert_eq!(color, Some(Rgb([4, 5, 6])));
        other.write(b"\x1b]111\x1b\\\x1b]104\x1b\\");
        assert_eq!(view.update(&mut other), Ok(Change::All));
        assert_eq!(view.background(), Rgb([240; 3]));
    }

    #[test]
    fn another_size_is_all_new() {
        let mut terminal = terminal();
        terminal.write(b"0123456789ab");
        let mut view = shown(&mut terminal);
        let size = Size {
            columns: 6,
            rows: 3,
        };
        let cell = CellSize {
            width: 8,
            height: 16,
        };
        terminal.resize(size, cell).unwrap();
        assert_eq!(view.update(&mut terminal), Ok(Change::All));
        let texts: Vec<_> = lines(&mut view).into_iter().map(|(_, line)| line).collect();
        assert_eq!(texts[..2], ["012345", "6789ab"]);
    }
}
