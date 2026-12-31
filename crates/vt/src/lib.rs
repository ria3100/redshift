// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A terminal without a screen: it takes what programs write and knows what a terminal would show.
//! libghostty-vt does the work.

mod input;
mod line;
mod mark;
mod selection;
mod sys;
mod view;

use std::ffi::{c_int, c_void};
use std::fmt;
use std::ptr::{NonNull, null, null_mut};

pub use input::{
    Edit, Key, KeyAction, KeyEvent, Keyboard, Modifiers, Mouse, MouseAction, MouseButton,
    MouseEvent, OptionKey, Wheel, declared, typed,
};
pub use line::{LONGEST_LINE, Line, Passage, Span};
pub use mark::Mark;
use mark::Marks;
use selection::Gesture;
pub use selection::Unit;
pub use view::{Cell, Change, Cursor, CursorShape, Row, RowId, Style, Underline, View};

/// Bytes of a sequence that has not ended yet, which a snapshot can take along.
const MOST_UNFINISHED: usize = 1 << 20;
/// Bytes of history, for very wide lines and characters of many code points.
const MOST_HISTORY: usize = 64 << 20;
/// Has a joined emoji take the room of one, also for programs that do not ask for it.
const GRAPHEME_CLUSTERS: u16 = 2027;
/// A program changes much at once, and nothing of it is to be drawn before it is done.
const SYNCHRONIZED: u16 = 2026;
/// A program wants to hear when it turns dark or light.
const REPORT_SCHEME: u16 = 2031;
/// Of the report of that.
const MOST_REPORT: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    OutOfMemory,
    /// The library refused what it was given.
    Refused(i32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfMemory => write!(f, "out of memory"),
            Self::Refused(code) => write!(f, "refused by libghostty-vt ({code})"),
        }
    }
}

impl std::error::Error for Error {}

fn check(code: c_int) -> Result<(), Error> {
    match code {
        sys::SUCCESS => Ok(()),
        sys::OUT_OF_MEMORY => Err(Error::OutOfMemory),
        code => Err(Error::Refused(code)),
    }
}

/// In cells. Neither is zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub columns: u16,
    pub rows: u16,
}

/// Of a cell, in pixels. Programs can ask for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellSize {
    pub width: u32,
    pub height: u32,
}

/// Red, green and blue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rgb(pub [u8; 3]);

impl From<Rgb> for sys::Color {
    fn from(Rgb([red, green, blue]): Rgb) -> Self {
        Self { red, green, blue }
    }
}

impl From<sys::Color> for Rgb {
    fn from(sys::Color { red, green, blue }: sys::Color) -> Self {
        Self([red, green, blue])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Light,
    Dark,
}

/// Those that programs find, and may change for themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Colors {
    pub scheme: Scheme,
    pub foreground: Rgb,
    pub background: Rgb,
    /// The first of the palette: black, red, green, yellow, blue, magenta, cyan, white, and the same
    /// bright. The rest of the 256 is the same everywhere.
    pub named: [Rgb; 16],
}

/// What can be seen of all lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// Lines of the history and of the screen.
    pub total: u64,
    /// The first that is seen.
    pub first: u64,
    pub rows: u64,
}

/// What programs that write to it ask is answered, but nothing they write reaches anything outside:
/// it takes no images and passes on neither titles, notifications nor the clipboard.
#[derive(Debug)]
pub struct Terminal {
    handle: NonNull<c_void>,
    /// `None` before it has colors; then programs are not told either.
    scheme: Option<Scheme>,
    /// From the first press of the mouse on.
    gesture: Option<Gesture>,
    marks: Marks,
}

// SAFETY: The library keeps nothing about threads; only one may use a terminal at a time, which
// `&mut` makes sure of. What takes `&self` is not `Sync`.
unsafe impl Send for Terminal {}

impl Terminal {
    /// Keeps about `history` lines that left the screen. The oldest go many at a time, so it can be
    /// some hundreds fewer, and with a small `history` some hundreds more.
    ///
    /// # Errors
    ///
    /// There is no memory, or a side is zero.
    pub fn new(size: Size, history: usize) -> Result<Self, Error> {
        let mut handle = null_mut();
        // SAFETY: The handle is written to a place for one.
        check(unsafe {
            sys::ghostty_terminal_new(null(), &raw mut handle, size.columns, size.rows)
        })?;
        let terminal = Self::from_handle(handle)?;
        terminal.set_up(history)?;
        Ok(terminal)
    }

    /// The terminal that `snapshot` was made of. If only its beginning is there, up to
    /// [`screen_length`], it has what is on the screen.
    ///
    /// # Errors
    ///
    /// It is no snapshot, or one of another version of the library.
    pub fn restore(snapshot: &[u8], history: usize) -> Result<Self, Error> {
        let mut decoder = Decoder::new(snapshot)?;
        let terminal = decoder.screen()?;
        if decoder.offset()? < snapshot.len() {
            decoder.history()?;
        }
        terminal.set_up(history)?;
        Ok(terminal)
    }

    fn from_handle(handle: sys::Handle) -> Result<Self, Error> {
        let handle = NonNull::new(handle).ok_or(Error::OutOfMemory)?;
        Ok(Self {
            handle,
            scheme: None,
            gesture: None,
            marks: Marks::default(),
        })
    }

    fn set_up(&self, history: usize) -> Result<(), Error> {
        let clusters = sys::ModeConfig {
            mode: GRAPHEME_CLUSTERS,
            value: true,
        };
        // SAFETY: Each value has the type that the header names for its option, and is copied.
        unsafe {
            self.set(sys::OPT_SCROLLBACK_MAX_BYTES, &MOST_HISTORY)?;
            self.set(sys::OPT_SCROLLBACK_MAX_LINES, &history)?;
            self.set(sys::OPT_CONTINUATION_MAX_BYTES, &MOST_UNFINISHED)?;
            self.set(sys::OPT_KITTY_IMAGE_STORAGE_LIMIT, &0_u64)?;
            self.set(sys::OPT_MODE_DEFAULT, &clusters)
        }
    }

    /// # Safety
    ///
    /// `T` has to be what the library takes for `option`.
    unsafe fn set<T>(&self, option: c_int, value: &T) -> Result<(), Error> {
        let value = std::ptr::from_ref(value).cast();
        // SAFETY: The handle is valid as long as `self`; the caller sees to the value.
        check(unsafe { sys::ghostty_terminal_set(self.handle.as_ptr(), option, value) })
    }

    /// Takes what a program wrote, cut anywhere. Returns what the terminal answers the program.
    pub fn write(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.answering(|handle| {
            // SAFETY: The handle is valid, and the bytes are only read during the call.
            unsafe { sys::ghostty_terminal_vt_write(handle, bytes.as_ptr(), bytes.len()) };
        })
        .1
    }

    /// The same for one that only shows what another terminal answers.
    pub fn follow(&mut self, bytes: &[u8]) {
        // SAFETY: The handle is valid, and the bytes are only read during the call.
        unsafe {
            sys::ghostty_terminal_vt_write(self.handle.as_ptr(), bytes.as_ptr(), bytes.len());
        };
    }

    /// Returns what the terminal tells the program about that, if it wants to know.
    ///
    /// # Errors
    ///
    /// There is no memory, or a side is zero.
    pub fn resize(&mut self, size: Size, cell: CellSize) -> Result<Vec<u8>, Error> {
        let (code, answer) = self.answering(|handle| {
            // SAFETY: The handle is valid.
            unsafe {
                sys::ghostty_terminal_resize(
                    handle,
                    size.columns,
                    size.rows,
                    cell.width,
                    cell.height,
                )
            }
        });
        check(code).map(|()| answer)
    }

    /// What programs changed of them stays. Returns what the terminal tells the program about that,
    /// if it wants to know.
    ///
    /// # Errors
    ///
    /// There is no memory.
    pub fn set_colors(&mut self, colors: &Colors) -> Result<Vec<u8>, Error> {
        let mut palette = [sys::Color::default(); 256];
        // SAFETY: There is room for the 256 that it writes.
        unsafe { sys::ghostty_color_palette_default(palette.as_mut_ptr()) };
        for (place, color) in palette.iter_mut().zip(colors.named) {
            *place = color.into();
        }
        // SAFETY: Each value has the type that the header names for its option, and is copied.
        unsafe {
            self.set(
                sys::OPT_COLOR_FOREGROUND,
                &sys::Color::from(colors.foreground),
            )?;
            self.set(
                sys::OPT_COLOR_BACKGROUND,
                &sys::Color::from(colors.background),
            )?;
            self.set(sys::OPT_COLOR_PALETTE, &palette)?;
        }
        let before = self.scheme.replace(colors.scheme);
        if before == self.scheme || !self.has_mode(REPORT_SCHEME) {
            return Ok(Vec::new());
        }
        let (mut report, mut length) = (vec![0; MOST_REPORT], 0);
        // SAFETY: It writes no more than there is room for, and the length to a place for one.
        check(unsafe {
            sys::ghostty_color_scheme_report_encode(
                code_of(colors.scheme),
                report.as_mut_ptr(),
                report.len(),
                &raw mut length,
            )
        })?;
        report.truncate(length);
        Ok(report)
    }

    /// Whether a program has not finished what it is changing. It may never.
    pub fn is_held(&self) -> bool {
        self.has_mode(SYNCHRONIZED)
    }

    fn has_mode(&self, mode: u16) -> bool {
        let mut asked = sys::ModeConfig { mode, value: false };
        // SAFETY: The value has the type that the header names. Only a mode that is not known fails,
        // and leaves it.
        unsafe { self.get(sys::DATA_MODE, &mut asked) };
        asked.value
    }

    pub fn size(&self) -> Size {
        let (mut columns, mut rows) = (0, 0);
        // SAFETY: The values have the type that the header names, and it does not fail.
        unsafe {
            self.get(sys::DATA_COLUMNS, &mut columns);
            self.get(sys::DATA_ROWS, &mut rows);
        }
        Size { columns, rows }
    }

    pub fn place(&self) -> Place {
        let mut bar = sys::Scrollbar::default();
        // SAFETY: The value has the type that the header names, and it does not fail.
        unsafe { self.get(sys::DATA_SCROLLBAR, &mut bar) };
        Place {
            total: bar.total,
            first: bar.offset,
            rows: bar.length,
        }
    }

    /// Has the line `first` of all be the first that is seen, as far as there are enough below. It
    /// stays when more is written, unless it is the last that can be.
    pub fn scroll_to(&mut self, first: u64) {
        self.scroll(sys::Scroll {
            tag: sys::SCROLL_ROW,
            value: [first, 0],
        });
    }

    /// From then on what is written is seen.
    pub fn scroll_to_end(&mut self) {
        self.scroll(sys::Scroll {
            tag: sys::SCROLL_BOTTOM,
            value: [0; 2],
        });
    }

    fn scroll(&mut self, to: sys::Scroll) {
        // SAFETY: The handle is valid. Only a tag that is not known fails.
        unsafe { sys::ghostty_terminal_scroll_viewport(self.handle.as_ptr(), to) };
    }

    /// # Safety
    ///
    /// `T` has to be what the library writes for `data`.
    unsafe fn get<T>(&self, data: c_int, value: &mut T) -> c_int {
        let value = std::ptr::from_mut(value).cast();
        // SAFETY: The handle is valid as long as `self`; the caller sees to the value.
        unsafe { sys::ghostty_terminal_get(self.handle.as_ptr(), data, value) }
    }

    /// Gathers what the terminal says while `work` runs.
    fn answering<T>(&mut self, work: impl FnOnce(sys::Handle) -> T) -> (T, Vec<u8>) {
        let mut asked = Asked {
            answer: Vec::new(),
            scheme: self.scheme,
        };
        let handle = self.handle.as_ptr();
        let take: sys::WritePty = take_answer;
        let tell: sys::ColorScheme = tell_scheme;
        // SAFETY: The library calls both only during `work`, with the pointer to `asked`, which
        // nothing else uses until all are taken away again. None of it can fail.
        let done = unsafe {
            sys::ghostty_terminal_set(handle, sys::OPT_USERDATA, (&raw mut asked).cast());
            sys::ghostty_terminal_set(handle, sys::OPT_WRITE_PTY, take as *const c_void);
            sys::ghostty_terminal_set(handle, sys::OPT_COLOR_SCHEME, tell as *const c_void);
            let done = work(handle);
            sys::ghostty_terminal_set(handle, sys::OPT_COLOR_SCHEME, null());
            sys::ghostty_terminal_set(handle, sys::OPT_WRITE_PTY, null());
            sys::ghostty_terminal_set(handle, sys::OPT_USERDATA, null());
            done
        };
        (done, asked.answer)
    }

    /// All of the terminal, for [`Terminal::restore`]: what is on the screen, then the history. Two
    /// that are the same have the same. Only this version of the library can read it.
    ///
    /// # Errors
    ///
    /// There is no memory, or a sequence began that is too long; then it works once that ended.
    pub fn snapshot(&self) -> Result<Vec<u8>, Error> {
        let (mut bytes, mut length) = (null_mut(), 0);
        // SAFETY: The handle is valid, and both are written to places for them.
        check(unsafe {
            sys::ghostty_snapshot_encode_alloc(
                self.handle.as_ptr(),
                null(),
                &raw mut bytes,
                &raw mut length,
            )
        })?;
        // SAFETY: The library made `length` bytes there, which are given back once.
        unsafe {
            let snapshot = std::slice::from_raw_parts(bytes, length).to_vec();
            sys::ghostty_free(null(), bytes, length);
            Ok(snapshot)
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some(gesture) = self.gesture.take() {
            gesture.free(self.handle.as_ptr());
        }
        self.marks.free();
        // SAFETY: The handle is valid, and not used after this.
        unsafe { sys::ghostty_terminal_free(self.handle.as_ptr()) };
    }
}

/// For what the library calls while it reads what a program wrote.
struct Asked {
    answer: Vec<u8>,
    scheme: Option<Scheme>,
}

fn code_of(scheme: Scheme) -> c_int {
    match scheme {
        Scheme::Light => sys::SCHEME_LIGHT,
        Scheme::Dark => sys::SCHEME_DARK,
    }
}

extern "C" fn tell_scheme(_: sys::Handle, asked: *mut c_void, scheme: *mut c_int) -> bool {
    // SAFETY: `answering` set the pointer to its `Asked`, and there is a place for the scheme.
    unsafe {
        let known = (*asked.cast::<Asked>()).scheme.map(code_of);
        if let Some(known) = known {
            *scheme = known;
        }
        known.is_some()
    }
}

extern "C" fn take_answer(_: sys::Handle, asked: *mut c_void, bytes: *const u8, length: usize) {
    if length == 0 {
        return;
    }
    // SAFETY: `answering` set the pointer to its `Asked`, and the bytes are there during the call.
    unsafe {
        let asked = &mut *asked.cast::<Asked>();
        asked
            .answer
            .extend_from_slice(std::slice::from_raw_parts(bytes, length));
    }
}

/// How much of the beginning of a snapshot is enough for what is on the screen.
///
/// # Errors
///
/// It is no snapshot, or one of another version of the library.
pub fn screen_length(snapshot: &[u8]) -> Result<usize, Error> {
    let mut decoder = Decoder::new(snapshot)?;
    let _screen = decoder.screen()?;
    decoder.offset()
}

/// Reads a snapshot. It has to go before the terminal that came of it.
struct Decoder<'snapshot> {
    handle: sys::Handle,
    _snapshot: &'snapshot [u8],
}

impl<'snapshot> Decoder<'snapshot> {
    fn new(snapshot: &'snapshot [u8]) -> Result<Self, Error> {
        let mut handle = null_mut();
        // SAFETY: The handle is written to a place for one. The bytes stay as long as `Self`.
        check(unsafe {
            sys::ghostty_snapshot_decoder_new_buf(
                null(),
                &raw mut handle,
                snapshot.as_ptr(),
                snapshot.len(),
            )
        })?;
        let decoder = Self {
            handle,
            _snapshot: snapshot,
        };
        // SAFETY: Each value has the type that the header names for its option.
        unsafe {
            decoder.set(sys::DECODER_OPT_MAX_CONTINUATION_BYTES, &MOST_UNFINISHED)?;
            decoder.set(sys::DECODER_OPT_RETAIN_CONTINUATION, &true)?;
            decoder.set(sys::DECODER_OPT_KITTY_IMAGE_STORAGE_LIMIT, &0_u64)?;
        }
        Ok(decoder)
    }

    /// # Safety
    ///
    /// `T` has to be what the library takes for `option`.
    unsafe fn set<T>(&self, option: c_int, value: &T) -> Result<(), Error> {
        let value = std::ptr::from_ref(value).cast();
        // SAFETY: The handle is valid; the caller sees to the value.
        check(unsafe { sys::ghostty_snapshot_decoder_set(self.handle, option, value) })
    }

    fn screen(&mut self) -> Result<Terminal, Error> {
        let mut terminal = null_mut();
        // SAFETY: The handle is valid, and the terminal is written to a place for one.
        check(unsafe { sys::ghostty_snapshot_decoder_ready(self.handle, &raw mut terminal) })?;
        Terminal::from_handle(terminal)
    }

    /// Puts the rest into the terminal of [`Self::screen`], which has to be there still.
    fn history(&mut self) -> Result<(), Error> {
        loop {
            // SAFETY: The handle is valid, and so is the terminal that it fills.
            match unsafe { sys::ghostty_snapshot_decoder_next(self.handle) } {
                sys::NO_VALUE => return Ok(()),
                code => check(code)?,
            }
        }
    }

    /// Bytes that were read.
    fn offset(&self) -> Result<usize, Error> {
        let mut offset = 0_usize;
        // SAFETY: The handle is valid, and the value is a `size_t`.
        check(unsafe {
            sys::ghostty_snapshot_decoder_get(
                self.handle,
                sys::DECODER_DATA_SOURCE_OFFSET,
                (&raw mut offset).cast(),
            )
        })?;
        Ok(offset)
    }
}

impl Drop for Decoder<'_> {
    fn drop(&mut self) {
        // SAFETY: The handle is valid, and not used after this.
        unsafe { sys::ghostty_snapshot_decoder_free(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const SIZE: Size = Size {
        columns: 40,
        rows: 6,
    };
    const CELL: CellSize = CellSize {
        width: 8,
        height: 16,
    };
    const HISTORY: usize = 10_000;
    /// Colors, wide and joined characters, a title, modes, the other screen, a link, tabs.
    const MIXED: &str = "\x1b]0;a title\x07\x1b[1;38;2;1;200;3mgreen\x1b[0m 日本語が 👩\u{200d}💻\r\n\
        \x1b[?2004h\x1b[?1006h\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\\ta long line that \
        does not fit into the forty columns\r\n\x1b[?1049h\x1b[2J\x1b[3;5Hother\x1b[7m screen\x1b[?1049l\
        \x1b[2 q\x1b[2;4r\x1b[sback\x1bcanew\r\n";

    fn terminal() -> Terminal {
        Terminal::new(SIZE, HISTORY).unwrap()
    }

    fn filled() -> Terminal {
        let mut terminal = terminal();
        for number in 0..300 {
            terminal.write(format!("\x1b[3{}mline {number} 行\r\n", number % 8).as_bytes());
        }
        terminal
    }

    /// They are the same, and stay so whatever comes.
    fn assert_same(one: &mut Terminal, other: &mut Terminal, about: &str) {
        assert_eq!(one.snapshot(), other.snapshot(), "{about}");
        for terminal in [&mut *one, &mut *other] {
            terminal.write(MIXED.as_bytes());
            for columns in [17, 90, SIZE.columns] {
                let rows = columns / 3;
                terminal.resize(Size { columns, rows }, CELL).unwrap();
                terminal.write(b"more\r\n");
            }
        }
        assert_eq!(one.snapshot(), other.snapshot(), "later, {about}");
    }

    #[test]
    fn a_restored_terminal_goes_on_as_the_first_wherever_it_was_cut() {
        let bytes = MIXED.as_bytes();
        for cut in 0..=bytes.len() {
            let mut first = filled();
            first.write(&bytes[..cut]);
            let mut second = Terminal::restore(&first.snapshot().unwrap(), HISTORY).unwrap();
            for terminal in [&mut first, &mut second] {
                terminal.write(&bytes[cut..]);
            }
            assert_same(&mut first, &mut second, &format!("cut at {cut}"));
        }
    }

    #[test]
    fn a_history_of_large_lines_is_shorter() {
        let size = Size {
            columns: 200,
            rows: 20,
        };
        let mut terminal = Terminal::new(size, HISTORY).unwrap();
        let line = format!("e{}", "\u{301}".repeat(20)).repeat(200);
        for _ in 0..1500 {
            terminal.write(line.as_bytes());
            terminal.write(b"\r\n");
        }
        let total = terminal.place().total;
        assert!(total > 100 && total < 1400, "{total}");
        assert!(terminal.snapshot().unwrap().len() < MOST_HISTORY);
    }

    #[test]
    fn the_beginning_of_a_snapshot_has_the_screen() {
        let snapshot = filled().snapshot().unwrap();
        let length = screen_length(&snapshot).unwrap();
        assert!(length < snapshot.len(), "{length} of {}", snapshot.len());
        let mut screen = Terminal::restore(&snapshot[..length], HISTORY).unwrap();
        assert_eq!(screen.size(), SIZE);
        // The answer has the place of the cursor.
        assert_eq!(screen.write(b"\x1b[6n"), b"\x1b[6;1R");
        assert_eq!(filled().write(b"\x1b[6n"), b"\x1b[6;1R");
        assert!(Terminal::restore(&snapshot[..length - 1], HISTORY).is_err());
        assert!(Terminal::restore(&snapshot[..snapshot.len() - 1], HISTORY).is_err());
        assert!(Terminal::restore(b"something else", HISTORY).is_err());
    }

    #[test]
    fn history_has_an_end() {
        let mut terminal = terminal();
        let mut length_after = |lines: usize| {
            for number in 0..lines {
                terminal.write(format!("line {number:08}\r\n").as_bytes());
            }
            terminal.snapshot().unwrap().len()
        };
        let full = length_after(HISTORY);
        for _ in 0..3 {
            let later = length_after(HISTORY + 777);
            let share = full / 5;
            assert!(later.abs_diff(full) < share, "{later} after {full}");
        }
    }

    #[test]
    fn only_harmless_questions_are_answered() {
        let mut terminal = terminal();
        assert!(!terminal.write(b"\x1b[c").is_empty(), "what it is");
        assert_eq!(terminal.write(b"ab\x1b[6n"), b"\x1b[1;3R");
        terminal.write(b"\x1b]0;rm -rf\x07\x1b]52;c;aGVsbG8=\x07");
        for (question, about) in [
            ("\x1b[21t", "the title"),
            ("\x1b]52;c;?\x07", "the clipboard"),
            ("\x1b[1;1;1;1;1;1*y", "a checksum of the screen"),
            (
                "\x1b_Gi=1,a=q,s=1,v=1,t=f;L2V0Yy9ob3N0cw==\x1b\\",
                "a file as an image",
            ),
        ] {
            assert_eq!(terminal.write(question.as_bytes()), b"", "{about}");
        }
    }

    #[test]
    fn a_program_that_wants_to_know_hears_of_a_new_size() {
        let mut terminal = terminal();
        let wide = Size {
            columns: 50,
            rows: 7,
        };
        assert_eq!(terminal.resize(wide, CELL), Ok(Vec::new()));
        terminal.write(b"\x1b[?2048h");
        let told = terminal.resize(SIZE, CELL).unwrap();
        assert_eq!(told, b"\x1b[48;6;40;96;320t");
    }

    fn colors(scheme: Scheme, background: u8) -> Colors {
        Colors {
            scheme,
            foreground: Rgb([1, 2, 3]),
            background: Rgb([background; 3]),
            named: std::array::from_fn(|index| Rgb([u8::try_from(index).unwrap(); 3])),
        }
    }

    #[test]
    fn programs_are_told_the_colors_once_there_are_some() {
        let mut terminal = terminal();
        let questions = b"\x1b]11;?\x1b\\\x1b[?996n";
        assert_eq!(terminal.write(questions), b"");
        assert_eq!(terminal.set_colors(&colors(Scheme::Dark, 9)), Ok(vec![]));
        assert_eq!(
            terminal.write(questions),
            b"\x1b]11;rgb:0909/0909/0909\x1b\\\x1b[?997;1n"
        );
        assert_eq!(
            terminal.write(b"\x1b]4;2;?\x1b\\"),
            b"\x1b]4;2;rgb:0202/0202/0202\x1b\\"
        );
    }

    #[test]
    fn a_program_that_wants_to_know_hears_that_it_turned_light() {
        let mut terminal = terminal();
        terminal.set_colors(&colors(Scheme::Dark, 9)).unwrap();
        assert_eq!(terminal.set_colors(&colors(Scheme::Light, 200)), Ok(vec![]));
        terminal.write(b"\x1b[?2031h");
        let told = terminal.set_colors(&colors(Scheme::Dark, 9)).unwrap();
        assert_eq!(told, b"\x1b[?997;1n");
        let again = terminal.set_colors(&colors(Scheme::Dark, 10));
        assert_eq!(again, Ok(vec![]), "it is dark still");
    }

    #[test]
    fn one_that_follows_is_the_same_and_says_nothing() {
        let (mut first, mut second) = (filled(), filled());
        for part in MIXED.as_bytes().chunks(7) {
            first.write(part);
            second.follow(part);
        }
        second.follow(b"\x1b[c\x1b[6n");
        assert_eq!(second.write(b""), b"", "nothing is kept for later");
        assert_ne!(first.write(b"\x1b[c\x1b[6n"), b"");
        assert_same(&mut first, &mut second, "one that follows");
    }

    #[test]
    fn what_is_looked_at_stays_until_the_end_is_wanted() {
        let mut terminal = filled();
        let place = |first| Place {
            total: 301,
            first,
            rows: 6,
        };
        assert_eq!(terminal.place(), place(295));
        terminal.scroll_to(100);
        assert_eq!(terminal.place(), place(100));
        terminal.write(b"more\r\n");
        assert_eq!(terminal.place().first, 100);
        terminal.scroll_to(1000);
        assert_eq!(terminal.place().first, 296, "there is no more");
        terminal.scroll_to(100);
        terminal.scroll_to_end();
        terminal.write(b"more\r\n");
        assert_eq!(terminal.place().first, 297);
    }

    #[test]
    fn a_program_can_hold_the_screen() {
        let mut terminal = terminal();
        assert!(!terminal.is_held());
        terminal.write(b"\x1b[?2026h");
        assert!(terminal.is_held());
        terminal.write(b"\x1b[?2026l");
        assert!(!terminal.is_held());
    }

    #[test]
    fn a_size_of_nothing_is_refused() {
        let nothing = Size {
            columns: 0,
            rows: 1,
        };
        assert!(Terminal::new(nothing, HISTORY).is_err());
        assert!(terminal().resize(nothing, CELL).is_err());
    }

    #[test]
    fn a_sequence_that_does_not_end_keeps_a_snapshot_back_only_until_it_does() {
        let mut terminal = terminal();
        terminal.write(b"\x1b_");
        terminal.write(&vec![b'x'; MOST_UNFINISHED + 1]);
        assert!(terminal.snapshot().is_err());
        terminal.write(b"\x1b\\");
        assert!(terminal.snapshot().is_ok());
    }

    #[test]
    fn the_licenses_are_those_of_this_version() {
        let header = Path::new(env!("LIBGHOSTTY_VT")).join("Headers/ghostty/vt/version.h");
        let header = std::fs::read_to_string(header).unwrap();
        let version = header
            .lines()
            .find_map(|line| line.strip_prefix("#define GHOSTTY_VT_VERSION \""))
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap();
        let licenses = include_str!("../../../licenses/libghostty-vt.txt");
        assert!(licenses.starts_with(&format!("libghostty-vt {version} ")));
    }
}
