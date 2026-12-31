// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is used of `ghostty/vt.h`, by hand. Tests compare the numbers with the headers,
//! and the layout of the structures with what the library tells of them.

use std::ffi::{c_char, c_int, c_void};

/// `GhosttyTerminal`, `GhosttySnapshotDecoder`, and those of the render state.
pub(crate) type Handle = *mut c_void;

pub(crate) const SUCCESS: c_int = 0;
pub(crate) const OUT_OF_MEMORY: c_int = -1;
pub(crate) const OUT_OF_SPACE: c_int = -3;
pub(crate) const NO_VALUE: c_int = -4;

pub(crate) const OPT_USERDATA: c_int = 1;
pub(crate) const OPT_WRITE_PTY: c_int = 2;
pub(crate) const OPT_COLOR_SCHEME: c_int = 8;
pub(crate) const OPT_COLOR_FOREGROUND: c_int = 12;
pub(crate) const OPT_COLOR_BACKGROUND: c_int = 13;
pub(crate) const OPT_COLOR_PALETTE: c_int = 15;
pub(crate) const OPT_KITTY_IMAGE_STORAGE_LIMIT: c_int = 16;
pub(crate) const OPT_SELECTION: c_int = 22;
pub(crate) const OPT_SCROLLBACK_MAX_BYTES: c_int = 28;
pub(crate) const OPT_SCROLLBACK_MAX_LINES: c_int = 29;
pub(crate) const OPT_CONTINUATION_MAX_BYTES: c_int = 32;
pub(crate) const OPT_MODE_DEFAULT: c_int = 34;

pub(crate) const DATA_COLUMNS: c_int = 1;
pub(crate) const DATA_ROWS: c_int = 2;
pub(crate) const DATA_ACTIVE_SCREEN: c_int = 6;
pub(crate) const DATA_KITTY_KEYBOARD_FLAGS: c_int = 8;
pub(crate) const DATA_SCROLLBAR: c_int = 9;
pub(crate) const DATA_SELECTION: c_int = 31;
pub(crate) const DATA_MODE: c_int = 37;
pub(crate) const SCROLL_BOTTOM: c_int = 1;
pub(crate) const SCROLL_ROW: c_int = 3;
pub(crate) const SCREEN_PRIMARY: c_int = 0;
pub(crate) const SCHEME_LIGHT: c_int = 0;
pub(crate) const SCHEME_DARK: c_int = 1;

pub(crate) const DECODER_OPT_MAX_CONTINUATION_BYTES: c_int = 1;
pub(crate) const DECODER_OPT_RETAIN_CONTINUATION: c_int = 2;
pub(crate) const DECODER_OPT_KITTY_IMAGE_STORAGE_LIMIT: c_int = 4;
pub(crate) const DECODER_DATA_SOURCE_OFFSET: c_int = 2;

pub(crate) const STATE_DIRTY: c_int = 3;
pub(crate) const STATE_ROW_ITERATOR: c_int = 4;
pub(crate) const STATE_CURSOR: c_int = 18;
pub(crate) const STATE_COLORS: c_int = 19;
pub(crate) const STATE_OPT_OVERSCAN: c_int = 2;
pub(crate) const DIRTY_FALSE: c_int = 0;
pub(crate) const DIRTY_PARTIAL: c_int = 1;
pub(crate) const ROW_DIRTY: c_int = 1;
pub(crate) const ROW_CELLS: c_int = 3;
pub(crate) const ROW_SELECTION: c_int = 4;
pub(crate) const ROW_VIEWPORT_Y: c_int = 6;
pub(crate) const ROW_ID: c_int = 7;
pub(crate) const CELLS_RAW: c_int = 1;
pub(crate) const CELLS_STYLE: c_int = 2;
pub(crate) const CELLS_BG_COLOR: c_int = 5;
pub(crate) const CELLS_FG_COLOR: c_int = 6;
pub(crate) const CELLS_UTF8: c_int = 9;
pub(crate) const CELL_WIDE: c_int = 3;
pub(crate) const WIDE_WIDE: c_int = 1;
pub(crate) const WIDE_SPACER_TAIL: c_int = 2;
pub(crate) const WIDE_SPACER_HEAD: c_int = 3;
pub(crate) const ROW_WRAP: c_int = 1;
pub(crate) const ROW_WRAP_CONTINUATION: c_int = 2;
pub(crate) const COLOR_PALETTE: u8 = 1;
pub(crate) const COLOR_RGB: u8 = 2;
pub(crate) const CURSOR_BAR: c_int = 0;
pub(crate) const CURSOR_UNDERLINE: c_int = 2;

pub(crate) const POINT_VIEWPORT: c_int = 1;
pub(crate) const POINT_SCREEN: c_int = 2;
pub(crate) const GESTURE_PRESS: c_int = 0;
pub(crate) const GESTURE_DRAG: c_int = 2;
pub(crate) const GESTURE_CELL: c_int = 0;
pub(crate) const GESTURE_WORD: c_int = 1;
pub(crate) const GESTURE_LINE: c_int = 2;
pub(crate) const GESTURE_OPT_REF: c_int = 1;
pub(crate) const GESTURE_OPT_POSITION: c_int = 2;
pub(crate) const GESTURE_OPT_BEHAVIORS: c_int = 7;
pub(crate) const GESTURE_OPT_GEOMETRY: c_int = 9;
pub(crate) const FORMATTER_UNWRAP: c_int = 2;
pub(crate) const FORMATTER_SELECTION: c_int = 4;

pub(crate) const MODS_SHIFT: u16 = 1;
pub(crate) const MODS_CTRL: u16 = 1 << 1;
pub(crate) const MODS_ALT: u16 = 1 << 2;
pub(crate) const MODS_SUPER: u16 = 1 << 3;
pub(crate) const MODS_CAPS_LOCK: u16 = 1 << 4;
pub(crate) const KEY_ACTION_RELEASE: c_int = 0;
pub(crate) const KEY_ACTION_PRESS: c_int = 1;
pub(crate) const KEY_ACTION_REPEAT: c_int = 2;
pub(crate) const KEY_ENCODER_OPT_OPTION_AS_ALT: c_int = 7;
pub(crate) const OPTION_AS_ALT_FALSE: c_int = 0;
pub(crate) const OPTION_AS_ALT_TRUE: c_int = 1;
pub(crate) const MOUSE_ACTION_PRESS: c_int = 0;
pub(crate) const MOUSE_ACTION_RELEASE: c_int = 1;
pub(crate) const MOUSE_ACTION_MOTION: c_int = 2;
pub(crate) const MOUSE_BUTTON_LEFT: c_int = 1;
pub(crate) const MOUSE_BUTTON_RIGHT: c_int = 2;
pub(crate) const MOUSE_BUTTON_MIDDLE: c_int = 3;
pub(crate) const MOUSE_BUTTON_FOUR: c_int = 4;
pub(crate) const MOUSE_BUTTON_FIVE: c_int = 5;
pub(crate) const MOUSE_ENCODER_OPT_SIZE: c_int = 3;
pub(crate) const MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED: c_int = 4;
pub(crate) const MOUSE_ENCODER_OPT_TRACK_LAST_CELL: c_int = 5;
pub(crate) const FOCUS_GAINED: c_int = 0;
pub(crate) const FOCUS_LOST: c_int = 1;

/// `GhosttyTerminalModeConfig`.
#[repr(C)]
pub(crate) struct ModeConfig {
    pub(crate) mode: u16,
    pub(crate) value: bool,
}

/// `GhosttyColorRgb`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Color {
    pub(crate) red: u8,
    pub(crate) green: u8,
    pub(crate) blue: u8,
}

/// `GhosttyTerminalScrollbar`.
#[repr(C)]
#[derive(Default)]
pub(crate) struct Scrollbar {
    pub(crate) total: u64,
    pub(crate) offset: u64,
    pub(crate) length: u64,
}

/// `GhosttyTerminalScrollViewport`. The value is a union, which begins with the row.
#[repr(C)]
pub(crate) struct Scroll {
    pub(crate) tag: c_int,
    pub(crate) value: [u64; 2],
}

/// `GhosttyRenderStateOverscan`.
#[repr(C)]
pub(crate) struct Overscan {
    pub(crate) above: u16,
    pub(crate) below: u16,
}

/// `GhosttyRenderStateCursor`.
#[repr(C)]
#[derive(Default)]
pub(crate) struct Cursor {
    pub(crate) size: usize,
    pub(crate) is_in_viewport: bool,
    pub(crate) x: u16,
    pub(crate) y: u16,
    pub(crate) wide_tail: bool,
    pub(crate) visible: bool,
    pub(crate) blinking: bool,
    pub(crate) password_input: bool,
    pub(crate) style: c_int,
}

/// `GhosttyRenderStateColors`.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct StateColors {
    pub(crate) size: usize,
    pub(crate) background: Color,
    pub(crate) foreground: Color,
    pub(crate) cursor: Color,
    pub(crate) has_cursor: bool,
    pub(crate) palette: [Color; 256],
}

/// `GhosttyPointCoordinate`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Coordinate {
    pub(crate) x: u16,
    pub(crate) y: u32,
}

/// `GhosttyPoint`.
#[repr(C)]
pub(crate) struct Point {
    pub(crate) tag: c_int,
    pub(crate) value: PointValue,
}

/// `GhosttyPointValue`.
#[repr(C)]
pub(crate) union PointValue {
    pub(crate) coordinate: Coordinate,
    /// For its size.
    _padding: [u64; 2],
}

impl From<Coordinate> for PointValue {
    fn from(coordinate: Coordinate) -> Self {
        Self { coordinate }
    }
}

/// `GhosttyGridRef`. Only good until the terminal changes.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct GridRef {
    pub(crate) node: *mut c_void,
    pub(crate) x: u16,
    pub(crate) y: u16,
}

impl Default for GridRef {
    fn default() -> Self {
        Self {
            node: std::ptr::null_mut(),
            x: 0,
            y: 0,
        }
    }
}

/// `GhosttySelection`. Only good until the terminal changes.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Selection {
    pub(crate) start: GridRef,
    pub(crate) end: GridRef,
    pub(crate) rectangle: bool,
}

/// `GhosttySelectionGestureGeometry`.
#[repr(C)]
pub(crate) struct Geometry {
    pub(crate) columns: u32,
    pub(crate) cell_width: u32,
    pub(crate) padding_left: u32,
    pub(crate) screen_height: u32,
}

/// `GhosttyRenderStateRowSelection`.
#[repr(C)]
#[derive(Default)]
pub(crate) struct RowSelection {
    pub(crate) size: usize,
    pub(crate) start_x: u16,
    pub(crate) end_x: u16,
}

/// `GhosttyStyleColor`. The first of the three bytes is the number in the palette, if it is one.
#[repr(C)]
#[derive(Default)]
pub(crate) struct StyleColor {
    pub(crate) tag: u8,
    pub(crate) value: [u8; 3],
}

/// `GhosttyStyle`.
#[repr(C)]
#[derive(Default)]
pub(crate) struct Style {
    pub(crate) foreground: StyleColor,
    pub(crate) background: StyleColor,
    pub(crate) underline: StyleColor,
    pub(crate) flags: u16,
    pub(crate) reserved: u16,
}

/// `GhosttyBuffer`.
#[repr(C)]
pub(crate) struct Buffer {
    pub(crate) bytes: *mut u8,
    pub(crate) capacity: usize,
    pub(crate) length: usize,
}

/// `GhosttyString`.
#[repr(C)]
pub(crate) struct Text {
    pub(crate) bytes: *const u8,
    pub(crate) length: usize,
}

impl Text {
    /// Only as long as `text` is there.
    pub(crate) fn of(text: &str) -> Self {
        Self {
            bytes: text.as_ptr(),
            length: text.len(),
        }
    }
}

/// `GhosttyMouseEncoderSize`.
#[repr(C)]
#[derive(Default)]
pub(crate) struct MouseSize {
    pub(crate) size: usize,
    pub(crate) screen_width: u32,
    pub(crate) screen_height: u32,
    pub(crate) cell_width: u32,
    pub(crate) cell_height: u32,
    pub(crate) padding_top: u32,
    pub(crate) padding_bottom: u32,
    pub(crate) padding_right: u32,
    pub(crate) padding_left: u32,
}

/// `GhosttyMousePosition`.
#[repr(C)]
pub(crate) struct MousePosition {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// `GhosttyTerminalColorSchemeFn`.
pub(crate) type ColorScheme = extern "C" fn(Handle, *mut c_void, *mut c_int) -> bool;

/// `GhosttyTerminalWritePtyFn`.
pub(crate) type WritePty = extern "C" fn(Handle, *mut c_void, *const u8, usize);

// The first argument of those that allocate is an allocator; null is the library's own.
unsafe extern "C" {
    pub(crate) fn ghostty_free(allocator: *const c_void, bytes: *mut u8, length: usize);

    pub(crate) fn ghostty_terminal_new(
        allocator: *const c_void,
        terminal: *mut Handle,
        columns: u16,
        rows: u16,
    ) -> c_int;
    pub(crate) fn ghostty_terminal_free(terminal: Handle);
    pub(crate) fn ghostty_terminal_set(
        terminal: Handle,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub(crate) fn ghostty_terminal_get(terminal: Handle, data: c_int, value: *mut c_void) -> c_int;
    pub(crate) fn ghostty_terminal_scroll_viewport(terminal: Handle, to: Scroll) -> c_int;
    pub(crate) fn ghostty_terminal_vt_write(terminal: Handle, bytes: *const u8, length: usize);
    pub(crate) fn ghostty_terminal_resize(
        terminal: Handle,
        columns: u16,
        rows: u16,
        cell_width: u32,
        cell_height: u32,
    ) -> c_int;

    pub(crate) fn ghostty_terminal_grid_ref(
        terminal: Handle,
        point: Point,
        place: *mut GridRef,
    ) -> c_int;
    pub(crate) fn ghostty_terminal_grid_ref_track(
        terminal: Handle,
        point: Point,
        mark: *mut Handle,
    ) -> c_int;
    pub(crate) fn ghostty_tracked_grid_ref_free(mark: Handle);
    pub(crate) fn ghostty_tracked_grid_ref_point(
        mark: Handle,
        tag: c_int,
        at: *mut Coordinate,
    ) -> c_int;
    pub(crate) fn ghostty_terminal_point_from_grid_ref(
        terminal: Handle,
        place: *const GridRef,
        tag: c_int,
        point: *mut Coordinate,
    ) -> c_int;
    pub(crate) fn ghostty_terminal_select_all(terminal: Handle, selection: *mut Selection)
    -> c_int;
    pub(crate) fn ghostty_selection_gesture_new(
        allocator: *const c_void,
        gesture: *mut Handle,
    ) -> c_int;
    /// Takes the terminal that the gesture was used with, or null if that is gone.
    pub(crate) fn ghostty_selection_gesture_free(gesture: Handle, terminal: Handle);
    pub(crate) fn ghostty_selection_gesture_reset(gesture: Handle, terminal: Handle);
    pub(crate) fn ghostty_selection_gesture_event_new(
        allocator: *const c_void,
        event: *mut Handle,
        kind: c_int,
    ) -> c_int;
    pub(crate) fn ghostty_selection_gesture_event_free(event: Handle);
    pub(crate) fn ghostty_selection_gesture_event_set(
        event: Handle,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub(crate) fn ghostty_selection_gesture_event(
        gesture: Handle,
        terminal: Handle,
        event: Handle,
        selection: *mut Selection,
    ) -> c_int;
    pub(crate) fn ghostty_formatter_terminal_new(
        allocator: *const c_void,
        formatter: *mut Handle,
        terminal: Handle,
    ) -> c_int;
    pub(crate) fn ghostty_formatter_free(formatter: Handle);
    pub(crate) fn ghostty_formatter_set(
        formatter: Handle,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub(crate) fn ghostty_formatter_format_alloc(
        formatter: Handle,
        allocator: *const c_void,
        bytes: *mut *mut u8,
        length: *mut usize,
    ) -> c_int;

    pub(crate) fn ghostty_snapshot_encode_alloc(
        terminal: Handle,
        allocator: *const c_void,
        bytes: *mut *mut u8,
        length: *mut usize,
    ) -> c_int;
    pub(crate) fn ghostty_snapshot_decoder_new_buf(
        allocator: *const c_void,
        decoder: *mut Handle,
        bytes: *const u8,
        length: usize,
    ) -> c_int;
    pub(crate) fn ghostty_snapshot_decoder_free(decoder: Handle);
    pub(crate) fn ghostty_snapshot_decoder_set(
        decoder: Handle,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub(crate) fn ghostty_snapshot_decoder_get(
        decoder: Handle,
        data: c_int,
        value: *mut c_void,
    ) -> c_int;
    pub(crate) fn ghostty_snapshot_decoder_ready(decoder: Handle, terminal: *mut Handle) -> c_int;
    pub(crate) fn ghostty_snapshot_decoder_next(decoder: Handle) -> c_int;

    /// Writes 256.
    pub(crate) fn ghostty_color_palette_default(palette: *mut Color);
    pub(crate) fn ghostty_color_scheme_report_encode(
        scheme: c_int,
        bytes: *mut u8,
        capacity: usize,
        length: *mut usize,
    ) -> c_int;

    pub(crate) fn ghostty_render_state_new(allocator: *const c_void, state: *mut Handle) -> c_int;
    pub(crate) fn ghostty_render_state_free(state: Handle);
    pub(crate) fn ghostty_render_state_update(state: Handle, terminal: Handle) -> c_int;
    pub(crate) fn ghostty_render_state_clean(state: Handle) -> c_int;
    pub(crate) fn ghostty_render_state_get(state: Handle, data: c_int, value: *mut c_void)
    -> c_int;
    pub(crate) fn ghostty_render_state_set(
        state: Handle,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub(crate) fn ghostty_render_state_row_iterator_new(
        allocator: *const c_void,
        rows: *mut Handle,
    ) -> c_int;
    pub(crate) fn ghostty_render_state_row_iterator_free(rows: Handle);
    pub(crate) fn ghostty_render_state_row_iterator_next(rows: Handle) -> bool;
    pub(crate) fn ghostty_render_state_row_get(
        rows: Handle,
        data: c_int,
        value: *mut c_void,
    ) -> c_int;
    pub(crate) fn ghostty_render_state_row_cells_new(
        allocator: *const c_void,
        cells: *mut Handle,
    ) -> c_int;
    pub(crate) fn ghostty_render_state_row_cells_free(cells: Handle);
    pub(crate) fn ghostty_render_state_row_cells_next(cells: Handle) -> bool;
    pub(crate) fn ghostty_render_state_row_cells_get(
        cells: Handle,
        data: c_int,
        value: *mut c_void,
    ) -> c_int;
    pub(crate) fn ghostty_key_encoder_new(allocator: *const c_void, encoder: *mut Handle) -> c_int;
    pub(crate) fn ghostty_key_encoder_free(encoder: Handle);
    pub(crate) fn ghostty_key_encoder_set(
        encoder: Handle,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub(crate) fn ghostty_key_encoder_set_from_terminal(encoder: Handle, terminal: Handle)
    -> c_int;
    pub(crate) fn ghostty_key_encoder_encode(
        encoder: Handle,
        event: Handle,
        bytes: *mut u8,
        capacity: usize,
        length: *mut usize,
    ) -> c_int;
    pub(crate) fn ghostty_key_event_new(allocator: *const c_void, event: *mut Handle) -> c_int;
    pub(crate) fn ghostty_key_event_free(event: Handle);
    pub(crate) fn ghostty_key_event_set_action(event: Handle, action: c_int) -> c_int;
    pub(crate) fn ghostty_key_event_set_key(event: Handle, key: c_int) -> c_int;
    pub(crate) fn ghostty_key_event_set_mods(event: Handle, modifiers: u16) -> c_int;
    pub(crate) fn ghostty_key_event_set_consumed_mods(event: Handle, modifiers: u16) -> c_int;
    pub(crate) fn ghostty_key_event_set_unshifted_codepoint(event: Handle, scalar: u32) -> c_int;
    /// Does not copy the text.
    pub(crate) fn ghostty_key_event_set_utf8(event: Handle, text: Text) -> c_int;

    pub(crate) fn ghostty_mouse_encoder_new(
        allocator: *const c_void,
        encoder: *mut Handle,
    ) -> c_int;
    pub(crate) fn ghostty_mouse_encoder_free(encoder: Handle);
    pub(crate) fn ghostty_mouse_encoder_set(
        encoder: Handle,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub(crate) fn ghostty_mouse_encoder_set_from_terminal(
        encoder: Handle,
        terminal: Handle,
    ) -> c_int;
    pub(crate) fn ghostty_mouse_encoder_encode(
        encoder: Handle,
        event: Handle,
        bytes: *mut u8,
        capacity: usize,
        length: *mut usize,
    ) -> c_int;
    pub(crate) fn ghostty_mouse_event_new(allocator: *const c_void, event: *mut Handle) -> c_int;
    pub(crate) fn ghostty_mouse_event_free(event: Handle);
    pub(crate) fn ghostty_mouse_event_set_action(event: Handle, action: c_int) -> c_int;
    pub(crate) fn ghostty_mouse_event_set_button(event: Handle, button: c_int) -> c_int;
    pub(crate) fn ghostty_mouse_event_clear_button(event: Handle) -> c_int;
    pub(crate) fn ghostty_mouse_event_set_mods(event: Handle, modifiers: u16) -> c_int;
    pub(crate) fn ghostty_mouse_event_set_position(event: Handle, place: MousePosition) -> c_int;

    /// Changes the text where it is.
    pub(crate) fn ghostty_paste_encode(
        text: *mut c_char,
        text_length: usize,
        is_bracketed: bool,
        bytes: *mut u8,
        capacity: usize,
        length: *mut usize,
    ) -> c_int;
    pub(crate) fn ghostty_focus_encode(
        event: c_int,
        bytes: *mut u8,
        capacity: usize,
        length: *mut usize,
    ) -> c_int;

    pub(crate) fn ghostty_grid_ref_cell(place: *const GridRef, cell: *mut u64) -> c_int;
    pub(crate) fn ghostty_grid_ref_row(place: *const GridRef, row: *mut u64) -> c_int;
    pub(crate) fn ghostty_grid_ref_graphemes(
        place: *const GridRef,
        scalars: *mut u32,
        room: usize,
        length: *mut usize,
    ) -> c_int;
    pub(crate) fn ghostty_grid_ref_hyperlink_uri(
        place: *const GridRef,
        address: *mut u8,
        room: usize,
        length: *mut usize,
    ) -> c_int;
    pub(crate) fn ghostty_row_get(row: u64, data: c_int, value: *mut c_void) -> c_int;
    pub(crate) fn ghostty_cell_get(cell: u64, data: c_int, value: *mut c_void) -> c_int;
}

#[cfg(test)]
mod tests {
    use std::ffi::CStr;
    use std::mem::offset_of;
    use std::path::Path;

    use serde_json::Value;

    use super::*;
    use crate::RowId;

    unsafe extern "C" {
        fn ghostty_type_json() -> *const c_char;
    }

    fn size_of_field<S, F>(_: impl Fn(&S) -> &F) -> usize {
        size_of::<F>()
    }

    /// The size and alignment, then the place and size of each field, as they are here.
    macro_rules! layout {
        ($type:ty, $($field:tt),+) => {
            (
                (size_of::<$type>(), align_of::<$type>()),
                vec![$((
                    offset_of!($type, $field),
                    size_of_field(|it: &$type| &it.$field),
                )),+],
            )
        };
    }

    #[test]
    fn the_structures_are_laid_out_as_the_library_has_them() {
        // SAFETY: It returns text that ends with a zero and stays.
        let told = unsafe { CStr::from_ptr(ghostty_type_json()) };
        let told: Value = serde_json::from_slice(told.to_bytes()).unwrap();
        for (name, here) in [
            ("TerminalModeConfig", layout!(ModeConfig, mode, value)),
            ("ColorRgb", layout!(Color, red, green, blue)),
            (
                "TerminalScrollbar",
                layout!(Scrollbar, total, offset, length),
            ),
            ("TerminalScrollViewport", layout!(Scroll, tag, value)),
            ("RenderStateOverscan", layout!(Overscan, above, below)),
            (
                "RenderStateCursor",
                layout!(
                    Cursor,
                    size,
                    is_in_viewport,
                    x,
                    y,
                    wide_tail,
                    visible,
                    blinking,
                    password_input,
                    style
                ),
            ),
            (
                "RenderStateColors",
                layout!(
                    StateColors,
                    size,
                    background,
                    foreground,
                    cursor,
                    has_cursor,
                    palette
                ),
            ),
            ("StyleColor", layout!(StyleColor, tag, value)),
            (
                "Style",
                layout!(Style, foreground, background, underline, flags, reserved),
            ),
            ("PointCoordinate", layout!(Coordinate, x, y)),
            ("Point", layout!(Point, tag, value)),
            ("GridRef", layout!(GridRef, node, x, y)),
            ("Selection", layout!(Selection, start, end, rectangle)),
            (
                "SelectionGestureGeometry",
                layout!(Geometry, columns, cell_width, padding_left, screen_height),
            ),
            (
                "RenderStateRowSelection",
                layout!(RowSelection, size, start_x, end_x),
            ),
            ("Buffer", layout!(Buffer, bytes, capacity, length)),
            ("RenderStateRowId", layout!(RowId, 0)),
            ("String", layout!(Text, bytes, length)),
            (
                "MouseEncoderSize",
                layout!(
                    MouseSize,
                    size,
                    screen_width,
                    screen_height,
                    cell_width,
                    cell_height,
                    padding_top,
                    padding_bottom,
                    padding_right,
                    padding_left
                ),
            ),
            ("MousePosition", layout!(MousePosition, x, y)),
        ] {
            let told = &told["types"][format!("Ghostty{name}")];
            let number = |value: &Value| usize::try_from(value.as_u64().unwrap()).unwrap();
            let fields = told["fields"].as_object().unwrap().values();
            let there = (
                (number(&told["size"]), number(&told["align"])),
                fields
                    .map(|field| (number(&field["offset"]), number(&field["size"])))
                    .collect::<Vec<_>>(),
            );
            assert_eq!(here, there, "{name}");
        }
    }

    fn headers(names: &[&str]) -> String {
        let folder = Path::new(env!("LIBGHOSTTY_VT")).join("Headers/ghostty/vt");
        let read = |name| std::fs::read_to_string(folder.join(name)).unwrap();
        names.iter().map(read).collect()
    }

    #[test]
    fn the_numbers_are_those_of_the_headers() {
        let headers = headers(&[
            "types.h",
            "terminal.h",
            "snapshot.h",
            "render.h",
            "screen.h",
            "style.h",
            "device.h",
        ]);
        for (name, number) in [
            ("SUCCESS", SUCCESS),
            ("OUT_OF_MEMORY", OUT_OF_MEMORY),
            ("OUT_OF_SPACE", OUT_OF_SPACE),
            ("NO_VALUE", NO_VALUE),
            ("TERMINAL_OPT_USERDATA", OPT_USERDATA),
            ("TERMINAL_OPT_WRITE_PTY", OPT_WRITE_PTY),
            (
                "TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT",
                OPT_KITTY_IMAGE_STORAGE_LIMIT,
            ),
            (
                "TERMINAL_OPT_SCROLLBACK_MAX_BYTES",
                OPT_SCROLLBACK_MAX_BYTES,
            ),
            (
                "TERMINAL_OPT_SCROLLBACK_MAX_LINES",
                OPT_SCROLLBACK_MAX_LINES,
            ),
            (
                "TERMINAL_OPT_CONTINUATION_MAX_BYTES",
                OPT_CONTINUATION_MAX_BYTES,
            ),
            ("TERMINAL_OPT_MODE_DEFAULT", OPT_MODE_DEFAULT),
            ("TERMINAL_OPT_COLOR_SCHEME", OPT_COLOR_SCHEME),
            ("TERMINAL_OPT_COLOR_FOREGROUND", OPT_COLOR_FOREGROUND),
            ("TERMINAL_OPT_COLOR_BACKGROUND", OPT_COLOR_BACKGROUND),
            ("TERMINAL_OPT_COLOR_PALETTE", OPT_COLOR_PALETTE),
            ("TERMINAL_DATA_COLS", DATA_COLUMNS),
            ("TERMINAL_DATA_ROWS", DATA_ROWS),
            (
                "TERMINAL_DATA_KITTY_KEYBOARD_FLAGS",
                DATA_KITTY_KEYBOARD_FLAGS,
            ),
            ("TERMINAL_DATA_ACTIVE_SCREEN", DATA_ACTIVE_SCREEN),
            ("TERMINAL_SCREEN_PRIMARY", SCREEN_PRIMARY),
            ("TERMINAL_DATA_SCROLLBAR", DATA_SCROLLBAR),
            ("TERMINAL_DATA_MODE", DATA_MODE),
            ("TERMINAL_SCROLL_VIEWPORT_BOTTOM", SCROLL_BOTTOM),
            ("TERMINAL_SCROLL_VIEWPORT_ROW", SCROLL_ROW),
            ("COLOR_SCHEME_LIGHT", SCHEME_LIGHT),
            ("COLOR_SCHEME_DARK", SCHEME_DARK),
            ("RENDER_STATE_DATA_DIRTY", STATE_DIRTY),
            ("RENDER_STATE_DATA_ROW_ITERATOR", STATE_ROW_ITERATOR),
            ("RENDER_STATE_DATA_CURSOR", STATE_CURSOR),
            ("RENDER_STATE_DATA_COLORS", STATE_COLORS),
            ("RENDER_STATE_OPT_OVERSCAN", STATE_OPT_OVERSCAN),
            ("RENDER_STATE_DIRTY_FALSE", DIRTY_FALSE),
            ("RENDER_STATE_DIRTY_PARTIAL", DIRTY_PARTIAL),
            ("RENDER_STATE_ROW_DATA_DIRTY", ROW_DIRTY),
            ("RENDER_STATE_ROW_DATA_CELLS", ROW_CELLS),
            ("RENDER_STATE_ROW_DATA_VIEWPORT_Y", ROW_VIEWPORT_Y),
            ("RENDER_STATE_ROW_DATA_ID", ROW_ID),
            ("RENDER_STATE_ROW_CELLS_DATA_RAW", CELLS_RAW),
            ("RENDER_STATE_ROW_CELLS_DATA_STYLE", CELLS_STYLE),
            ("RENDER_STATE_ROW_CELLS_DATA_BG_COLOR", CELLS_BG_COLOR),
            ("RENDER_STATE_ROW_CELLS_DATA_FG_COLOR", CELLS_FG_COLOR),
            ("RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8", CELLS_UTF8),
            ("CELL_DATA_WIDE", CELL_WIDE),
            ("CELL_WIDE_WIDE", WIDE_WIDE),
            ("CELL_WIDE_SPACER_TAIL", WIDE_SPACER_TAIL),
            ("CELL_WIDE_SPACER_HEAD", WIDE_SPACER_HEAD),
            ("ROW_DATA_WRAP", ROW_WRAP),
            ("ROW_DATA_WRAP_CONTINUATION", ROW_WRAP_CONTINUATION),
            ("STYLE_COLOR_PALETTE", COLOR_PALETTE.into()),
            ("STYLE_COLOR_RGB", COLOR_RGB.into()),
            ("CURSOR_STYLE_BAR", CURSOR_BAR),
            ("CURSOR_STYLE_UNDERLINE", CURSOR_UNDERLINE),
            (
                "SNAPSHOT_DECODER_OPT_MAX_CONTINUATION_BYTES",
                DECODER_OPT_MAX_CONTINUATION_BYTES,
            ),
            (
                "SNAPSHOT_DECODER_OPT_RETAIN_CONTINUATION",
                DECODER_OPT_RETAIN_CONTINUATION,
            ),
            (
                "SNAPSHOT_DECODER_OPT_KITTY_IMAGE_STORAGE_LIMIT",
                DECODER_OPT_KITTY_IMAGE_STORAGE_LIMIT,
            ),
            (
                "SNAPSHOT_DECODER_DATA_SOURCE_OFFSET",
                DECODER_DATA_SOURCE_OFFSET,
            ),
        ] {
            let line = format!(" GHOSTTY_{name} = {number},");
            assert!(headers.contains(&line), "not in the headers: {line}");
        }
    }

    #[test]
    fn the_numbers_of_selecting_are_those_of_the_headers() {
        let headers = headers(&[
            "terminal.h",
            "render.h",
            "point.h",
            "selection.h",
            "formatter.h",
        ]);
        for (name, number) in [
            ("TERMINAL_OPT_SELECTION", OPT_SELECTION),
            ("TERMINAL_DATA_SELECTION", DATA_SELECTION),
            ("RENDER_STATE_ROW_DATA_SELECTION", ROW_SELECTION),
            ("POINT_TAG_VIEWPORT", POINT_VIEWPORT),
            ("POINT_TAG_SCREEN", POINT_SCREEN),
            ("SELECTION_GESTURE_EVENT_TYPE_PRESS", GESTURE_PRESS),
            ("SELECTION_GESTURE_EVENT_TYPE_DRAG", GESTURE_DRAG),
            ("SELECTION_GESTURE_BEHAVIOR_CELL", GESTURE_CELL),
            ("SELECTION_GESTURE_BEHAVIOR_WORD", GESTURE_WORD),
            ("SELECTION_GESTURE_BEHAVIOR_LINE", GESTURE_LINE),
            ("SELECTION_GESTURE_EVENT_OPT_REF", GESTURE_OPT_REF),
            ("SELECTION_GESTURE_EVENT_OPT_POSITION", GESTURE_OPT_POSITION),
            (
                "SELECTION_GESTURE_EVENT_OPT_BEHAVIORS",
                GESTURE_OPT_BEHAVIORS,
            ),
            ("SELECTION_GESTURE_EVENT_OPT_GEOMETRY", GESTURE_OPT_GEOMETRY),
            ("FORMATTER_OPT_UNWRAP", FORMATTER_UNWRAP),
            ("FORMATTER_OPT_SELECTION", FORMATTER_SELECTION),
        ] {
            let line = format!(" GHOSTTY_{name} = {number},");
            assert!(headers.contains(&line), "not in the headers: {line}");
        }
    }

    #[test]
    fn the_numbers_of_input_are_those_of_the_headers() {
        let headers = headers(&[
            "key/event.h",
            "key/encoder.h",
            "mouse/event.h",
            "mouse/encoder.h",
            "focus.h",
        ]);
        for (name, number) in [
            ("KEY_ACTION_RELEASE", KEY_ACTION_RELEASE),
            ("KEY_ACTION_PRESS", KEY_ACTION_PRESS),
            ("KEY_ACTION_REPEAT", KEY_ACTION_REPEAT),
            (
                "KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT",
                KEY_ENCODER_OPT_OPTION_AS_ALT,
            ),
            ("OPTION_AS_ALT_FALSE", OPTION_AS_ALT_FALSE),
            ("OPTION_AS_ALT_TRUE", OPTION_AS_ALT_TRUE),
            ("MOUSE_ACTION_PRESS", MOUSE_ACTION_PRESS),
            ("MOUSE_ACTION_RELEASE", MOUSE_ACTION_RELEASE),
            ("MOUSE_ACTION_MOTION", MOUSE_ACTION_MOTION),
            ("MOUSE_BUTTON_LEFT", MOUSE_BUTTON_LEFT),
            ("MOUSE_BUTTON_RIGHT", MOUSE_BUTTON_RIGHT),
            ("MOUSE_BUTTON_MIDDLE", MOUSE_BUTTON_MIDDLE),
            ("MOUSE_BUTTON_FOUR", MOUSE_BUTTON_FOUR),
            ("MOUSE_BUTTON_FIVE", MOUSE_BUTTON_FIVE),
            ("MOUSE_ENCODER_OPT_SIZE", MOUSE_ENCODER_OPT_SIZE),
            (
                "MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED",
                MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED,
            ),
            (
                "MOUSE_ENCODER_OPT_TRACK_LAST_CELL",
                MOUSE_ENCODER_OPT_TRACK_LAST_CELL,
            ),
            ("FOCUS_GAINED", FOCUS_GAINED),
            ("FOCUS_LOST", FOCUS_LOST),
        ] {
            let line = format!(" GHOSTTY_{name} = {number},");
            assert!(headers.contains(&line), "not in the headers: {line}");
        }
        for (name, bit) in [
            ("SHIFT", MODS_SHIFT),
            ("CTRL", MODS_CTRL),
            ("ALT", MODS_ALT),
            ("SUPER", MODS_SUPER),
            ("CAPS_LOCK", MODS_CAPS_LOCK),
        ] {
            let line = format!("GHOSTTY_MODS_{name} (1 << {})", bit.trailing_zeros());
            assert!(headers.contains(&line), "not in the headers: {line}");
        }
    }
}
