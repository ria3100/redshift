// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user selects with the mouse, and its text.

use std::ffi::{c_int, c_void};
use std::ptr::{NonNull, null, null_mut};

use crate::{Error, Terminal, check, sys};

/// The library asks for pixels and gets parts of cells.
const CELL: u32 = 100;

/// What a press selects, and what is added when the mouse is moved then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// A press alone selects nothing.
    Character,
    Word,
    Line,
}

/// Something that the mouse did, for the library.
#[derive(Debug)]
struct Event(NonNull<c_void>);

impl Event {
    fn new(kind: c_int) -> Result<Self, Error> {
        let mut event = null_mut();
        // SAFETY: The handle is written to a place for one.
        check(unsafe { sys::ghostty_selection_gesture_event_new(null(), &raw mut event, kind) })?;
        NonNull::new(event).map(Self).ok_or(Error::OutOfMemory)
    }

    /// # Safety
    ///
    /// `T` has to be what the library takes for `option`.
    unsafe fn set<T>(&self, option: c_int, value: &T) -> Result<(), Error> {
        let value = std::ptr::from_ref(value).cast();
        // SAFETY: The handle is valid; the caller sees to the value.
        check(unsafe { sys::ghostty_selection_gesture_event_set(self.0.as_ptr(), option, value) })
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: The handle is valid, and not used after this.
        unsafe { sys::ghostty_selection_gesture_event_free(self.0.as_ptr()) };
    }
}

/// How the user drags the mouse, as the library follows it.
#[derive(Debug)]
pub(crate) struct Gesture {
    press: Event,
    drag: Event,
    /// It keeps places in the terminal, so [`Gesture::free`] needs that.
    handle: NonNull<c_void>,
}

impl Gesture {
    fn new() -> Result<Self, Error> {
        let (press, drag) = (
            Event::new(sys::GESTURE_PRESS)?,
            Event::new(sys::GESTURE_DRAG)?,
        );
        let mut handle = null_mut();
        // SAFETY: The handle is written to a place for one.
        check(unsafe { sys::ghostty_selection_gesture_new(null(), &raw mut handle) })?;
        let handle = NonNull::new(handle).ok_or(Error::OutOfMemory)?;
        Ok(Self {
            press,
            drag,
            handle,
        })
    }

    /// `terminal` is the one that it was used with.
    pub(crate) fn free(self, terminal: sys::Handle) {
        // SAFETY: The handle is valid, and not used after this.
        unsafe { sys::ghostty_selection_gesture_free(self.handle.as_ptr(), terminal) };
    }
}

impl Terminal {
    /// The user presses the mouse at a place, counted in cells from the top left of what is seen, with
    /// parts of them. What was selected before is not any more.
    ///
    /// # Errors
    ///
    /// There is no memory.
    pub fn begin_selection(&mut self, at: (f32, f32), unit: Unit) -> Result<(), Error> {
        if self.gesture.is_none() {
            self.gesture = Some(Gesture::new()?);
        }
        let Some(gesture) = &self.gesture else {
            return Ok(());
        };
        let unit = match unit {
            Unit::Character => sys::GESTURE_CELL,
            Unit::Word => sys::GESTURE_WORD,
            Unit::Line => sys::GESTURE_LINE,
        };
        // SAFETY: The handles are valid, and each value has the type that the header names. The
        // terminal does not change between taking the place and using it.
        unsafe {
            sys::ghostty_selection_gesture_reset(gesture.handle.as_ptr(), self.handle.as_ptr());
            // Each press is the first to the library: macOS says which of several it is.
            gesture.press.set(sys::GESTURE_OPT_BEHAVIORS, &[unit; 3])?;
        }
        self.point(&gesture.press, at)?;
        self.apply(gesture, &gesture.press)
    }

    /// The mouse is moved to a place while it is held. One that is not seen counts as the next that is.
    ///
    /// # Errors
    ///
    /// There is no memory.
    pub fn drag_selection(&mut self, at: (f32, f32)) -> Result<(), Error> {
        let Some(gesture) = &self.gesture else {
            return Ok(());
        };
        let size = self.size();
        let geometry = sys::Geometry {
            columns: size.columns.into(),
            cell_width: CELL,
            padding_left: 0,
            screen_height: u32::from(size.rows) * CELL,
        };
        // SAFETY: The value has the type that the header names.
        unsafe { gesture.drag.set(sys::GESTURE_OPT_GEOMETRY, &geometry)? };
        self.point(&gesture.drag, at)?;
        self.apply(gesture, &gesture.drag)
    }

    /// Says where the mouse is. The place is only good until the terminal changes.
    fn point(&self, event: &Event, (x, y): (f32, f32)) -> Result<(), Error> {
        let size = self.size();
        let within = |at: f32, cells: u16| at.clamp(0.0, (f32::from(cells) - 0.01).max(0.0));
        let (x, y) = (within(x, size.columns), within(y, size.rows));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "it is within the cells"
        )]
        let point = sys::Point {
            tag: sys::POINT_VIEWPORT,
            value: sys::Coordinate {
                x: x as u16,
                y: y as u32,
            }
            .into(),
        };
        let mut place = sys::GridRef::default();
        let pixels = [x, y].map(|at| f64::from(at) * f64::from(CELL));
        // SAFETY: The handles are valid, and the values have the types that the header names.
        unsafe {
            check(sys::ghostty_terminal_grid_ref(
                self.handle.as_ptr(),
                point,
                &raw mut place,
            ))?;
            event.set(sys::GESTURE_OPT_REF, &place)?;
            event.set(sys::GESTURE_OPT_POSITION, &pixels)
        }
    }

    fn apply(&self, gesture: &Gesture, event: &Event) -> Result<(), Error> {
        let mut selection = sys::Selection::default();
        // SAFETY: The handles are valid, the place of the event is of this moment, and the selection
        // is written to a place for one.
        let code = unsafe {
            sys::ghostty_selection_gesture_event(
                gesture.handle.as_ptr(),
                self.handle.as_ptr(),
                event.0.as_ptr(),
                &raw mut selection,
            )
        };
        self.select(code, &selection)
    }

    /// Has what the library returned with `code` be what is selected.
    fn select(&self, code: c_int, selection: &sys::Selection) -> Result<(), Error> {
        if code == sys::NO_VALUE {
            self.set_selection(null())
        } else {
            check(code)?;
            self.set_selection(selection)
        }
    }

    fn set_selection(&self, selection: *const sys::Selection) -> Result<(), Error> {
        // SAFETY: The handle is valid, and the selection is of this moment and copied, or null.
        check(unsafe {
            sys::ghostty_terminal_set(self.handle.as_ptr(), sys::OPT_SELECTION, selection.cast())
        })
    }

    /// # Errors
    ///
    /// There is no memory.
    pub fn select_all(&mut self) -> Result<(), Error> {
        let mut selection = sys::Selection::default();
        // SAFETY: The handle is valid, and the selection is written to a place for one.
        let code =
            unsafe { sys::ghostty_terminal_select_all(self.handle.as_ptr(), &raw mut selection) };
        self.select(code, &selection)
    }

    /// Nothing is selected any more, and nothing is until the next press.
    pub fn clear_selection(&mut self) {
        if let Some(gesture) = &self.gesture {
            // SAFETY: Both handles are valid.
            unsafe {
                sys::ghostty_selection_gesture_reset(gesture.handle.as_ptr(), self.handle.as_ptr());
            }
        }
        // Without a selection there is nothing that could fail.
        let _ = self.set_selection(null());
    }

    fn selection(&self) -> Option<sys::Selection> {
        let mut selection = sys::Selection::default();
        // SAFETY: The value has the type that the header names.
        let code = unsafe { self.get(sys::DATA_SELECTION, &mut selection) };
        (code == sys::SUCCESS).then_some(selection)
    }

    /// How many lines have something of what is selected; 0 if nothing is.
    pub fn selected_lines(&self) -> u32 {
        let Some(selection) = self.selection() else {
            return 0;
        };
        let line = |place: &sys::GridRef| {
            let mut at = sys::Coordinate::default();
            // SAFETY: The handle is valid, and the place is of this moment. It fails only for one that
            // is not there, and leaves the value.
            unsafe {
                sys::ghostty_terminal_point_from_grid_ref(
                    self.handle.as_ptr(),
                    place,
                    sys::POINT_SCREEN,
                    &raw mut at,
                );
            }
            at.y
        };
        line(&selection.start).abs_diff(line(&selection.end)) + 1
    }

    /// The text that is selected. A line that only did not fit is one. `None` if there is none.
    ///
    /// # Errors
    ///
    /// There is no memory.
    pub fn selected_text(&self) -> Result<Option<String>, Error> {
        let Some(selection) = self.selection() else {
            return Ok(None);
        };
        let text = self.text_of(&selection)?;
        Ok((!text.is_empty()).then_some(text))
    }

    /// The text of a part, with a line that only did not fit as one. Nothing is left of blank lines at
    /// the end, nor of what is blank at the end of a line.
    pub(crate) fn text_of(&self, part: &sys::Selection) -> Result<String, Error> {
        let mut formatter = null_mut();
        let (mut bytes, mut length) = (null_mut(), 0);
        // SAFETY: The handles are valid, the values have the types that the header names, and the
        // part is of this moment. What the library made is given back once, as what it is.
        unsafe {
            check(sys::ghostty_formatter_terminal_new(
                null(),
                &raw mut formatter,
                self.handle.as_ptr(),
            ))?;
            let whole = true;
            let made = check(sys::ghostty_formatter_set(
                formatter,
                sys::FORMATTER_UNWRAP,
                (&raw const whole).cast(),
            ))
            .and_then(|()| {
                check(sys::ghostty_formatter_set(
                    formatter,
                    sys::FORMATTER_SELECTION,
                    std::ptr::from_ref(part).cast(),
                ))
            })
            .and_then(|()| {
                check(sys::ghostty_formatter_format_alloc(
                    formatter,
                    null(),
                    &raw mut bytes,
                    &raw mut length,
                ))
            });
            sys::ghostty_formatter_free(formatter);
            made?;
            if bytes.is_null() {
                return Ok(String::new());
            }
            let text = std::slice::from_raw_parts(bytes, length);
            let text = String::from_utf8_lossy(text).into_owned();
            sys::ghostty_free(null(), bytes, length);
            Ok(text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Change, Size, View};

    fn terminal(text: &str) -> Terminal {
        let size = Size {
            columns: 20,
            rows: 4,
        };
        let mut terminal = Terminal::new(size, 100).unwrap();
        terminal.write(text.as_bytes());
        terminal
    }

    fn text(terminal: &Terminal) -> String {
        terminal.selected_text().unwrap().unwrap_or_default()
    }

    #[test]
    fn a_press_and_a_move_select_what_is_between() {
        let mut terminal = terminal("one two\r\nthree four\r\n");
        terminal
            .begin_selection((4.1, 0.5), Unit::Character)
            .unwrap();
        assert_eq!(terminal.selected_lines(), 0);
        terminal.drag_selection((4.9, 1.5)).unwrap();
        assert_eq!(text(&terminal), "two\nthree");
        terminal.drag_selection((0.0, -3.0)).unwrap();
        assert_eq!(text(&terminal), "one", "up and beyond the edge");
        terminal
            .begin_selection((0.5, 0.5), Unit::Character)
            .unwrap();
        assert_eq!(text(&terminal), "", "a press alone");
    }

    #[test]
    fn words_and_lines_are_selected_whole() {
        let mut terminal = terminal("one two-x\r\nthree 日本語 four\r\n");
        terminal.begin_selection((5.5, 0.5), Unit::Word).unwrap();
        assert_eq!(text(&terminal), "two-x");
        terminal.drag_selection((8.5, 1.5)).unwrap();
        assert_eq!(text(&terminal), "two-x\nthree 日本語");
        terminal.begin_selection((8.5, 1.5), Unit::Line).unwrap();
        assert_eq!(text(&terminal), "three 日本語 four");
    }

    #[test]
    fn a_line_that_did_not_fit_is_copied_as_one() {
        let mut terminal = terminal("0123456789012345678901234\r\nnext   \r\n");
        terminal.select_all().unwrap();
        assert_eq!(text(&terminal), "0123456789012345678901234\nnext");
        terminal.clear_selection();
        assert_eq!(text(&terminal), "");
        assert_eq!(terminal.selected_lines(), 0);
    }

    #[test]
    fn what_is_selected_moves_with_the_lines_and_is_drawn() {
        let mut terminal = terminal("one\r\ntwo\r\nthree\r\n");
        let mut view = View::new().unwrap();
        let mut rows = |terminal: &mut Terminal| {
            let change = view.update(terminal).unwrap();
            let mut rows = Vec::new();
            view.each_row(|row, _| rows.extend(row.selected.map(|at| (row.y, at))))
                .unwrap();
            (change, rows)
        };
        rows(&mut terminal);
        terminal
            .begin_selection((0.1, 1.5), Unit::Character)
            .unwrap();
        terminal.drag_selection((2.9, 1.5)).unwrap();
        let (change, selected) = rows(&mut terminal);
        assert_ne!(change, Change::Nothing);
        assert_eq!(selected, [(1, (0, 2))]);
        terminal.write(b"four\r\n");
        assert_eq!(rows(&mut terminal).1, [(0, (0, 2))]);
        assert_eq!(text(&terminal), "two");
        terminal.clear_selection();
        let (change, selected) = rows(&mut terminal);
        assert_ne!(change, Change::Nothing);
        assert_eq!(selected, []);
    }

    #[test]
    fn a_drag_goes_on_in_the_history() {
        let lines: Vec<String> = (0..30).map(|line| format!("line {line}")).collect();
        let mut terminal = terminal(&lines.join("\r\n"));
        terminal
            .begin_selection((6.9, 3.5), Unit::Character)
            .unwrap();
        let place = terminal.place();
        terminal.scroll_to(place.first - 2);
        terminal.drag_selection((0.0, -1.0)).unwrap();
        assert_eq!(terminal.selected_lines(), 6);
        assert!(text(&terminal).starts_with("line 24"));
    }

    #[test]
    fn what_was_let_go_of_can_be_dropped_at_any_time() {
        let mut terminal = terminal("one");
        terminal.drag_selection((1.0, 0.0)).unwrap();
        assert_eq!(terminal.selected_lines(), 0, "nothing was pressed");
        terminal.begin_selection((0.0, 0.0), Unit::Word).unwrap();
        terminal.write(b"\x1bc");
        terminal.drag_selection((1.0, 0.0)).unwrap();
        drop(terminal);
    }
}
