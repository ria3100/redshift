// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A terminal without a screen: it takes what programs write and knows what a terminal would show.
//! libghostty-vt does the work.

mod sys;

use std::ffi::{c_int, c_void};
use std::fmt;
use std::ptr::{NonNull, null, null_mut};

/// Bytes of a sequence that has not ended yet, which a snapshot can take along.
const MOST_UNFINISHED: usize = 1 << 20;
/// Has a joined emoji take the room of one, also for programs that do not ask for it.
const GRAPHEME_CLUSTERS: u16 = 2027;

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

/// What programs that write to it ask is answered, but nothing they write reaches anything outside:
/// it takes no images and passes on neither titles, notifications nor the clipboard.
#[derive(Debug)]
pub struct Terminal(NonNull<c_void>);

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
        NonNull::new(handle).map(Self).ok_or(Error::OutOfMemory)
    }

    fn set_up(&self, history: usize) -> Result<(), Error> {
        let clusters = sys::ModeConfig {
            mode: GRAPHEME_CLUSTERS,
            value: true,
        };
        // SAFETY: Each value has the type that the header names for its option, and is copied.
        unsafe {
            self.set(sys::OPT_SCROLLBACK_MAX_BYTES, &usize::MAX)?;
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
        check(unsafe { sys::ghostty_terminal_set(self.0.as_ptr(), option, value) })
    }

    /// Takes what a program wrote, cut anywhere. Returns what the terminal answers the program.
    pub fn write(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.answering(|handle| {
            // SAFETY: The handle is valid, and the bytes are only read during the call.
            unsafe { sys::ghostty_terminal_vt_write(handle, bytes.as_ptr(), bytes.len()) };
        })
        .1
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

    /// Gathers what the terminal says while `work` runs.
    fn answering<T>(&mut self, work: impl FnOnce(sys::Handle) -> T) -> (T, Vec<u8>) {
        let mut answer: Vec<u8> = Vec::new();
        let handle = self.0.as_ptr();
        let take: sys::WritePty = take_answer;
        // SAFETY: The library calls `take` only during `work`, with the pointer to `answer`, which
        // nothing else uses until both are taken away again. Neither can fail.
        let done = unsafe {
            sys::ghostty_terminal_set(handle, sys::OPT_USERDATA, (&raw mut answer).cast());
            sys::ghostty_terminal_set(handle, sys::OPT_WRITE_PTY, take as *const c_void);
            let done = work(handle);
            sys::ghostty_terminal_set(handle, sys::OPT_WRITE_PTY, null());
            sys::ghostty_terminal_set(handle, sys::OPT_USERDATA, null());
            done
        };
        (done, answer)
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
                self.0.as_ptr(),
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
        // SAFETY: The handle is valid, and not used after this.
        unsafe { sys::ghostty_terminal_free(self.0.as_ptr()) };
    }
}

extern "C" fn take_answer(_: sys::Handle, answer: *mut c_void, bytes: *const u8, length: usize) {
    if length == 0 {
        return;
    }
    // SAFETY: `answering` set the pointer to its vector, and the bytes are there during the call.
    unsafe {
        let answer = &mut *answer.cast::<Vec<u8>>();
        answer.extend_from_slice(std::slice::from_raw_parts(bytes, length));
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
    fn the_beginning_of_a_snapshot_has_the_screen() {
        let snapshot = filled().snapshot().unwrap();
        let length = screen_length(&snapshot).unwrap();
        assert!(length < snapshot.len(), "{length} of {}", snapshot.len());
        let mut screen = Terminal::restore(&snapshot[..length], HISTORY).unwrap();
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
