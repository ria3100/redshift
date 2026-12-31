// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is used of `ghostty/vt.h`, by hand. Tests compare the numbers with the headers,
//! and the layout of the structures with what the library tells of them.

use std::ffi::{c_int, c_void};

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
pub(crate) const OPT_SCROLLBACK_MAX_BYTES: c_int = 28;
pub(crate) const OPT_SCROLLBACK_MAX_LINES: c_int = 29;
pub(crate) const OPT_CONTINUATION_MAX_BYTES: c_int = 32;
pub(crate) const OPT_MODE_DEFAULT: c_int = 34;

pub(crate) const DATA_COLUMNS: c_int = 1;
pub(crate) const DATA_ROWS: c_int = 2;
pub(crate) const DATA_SCROLLBAR: c_int = 9;
pub(crate) const DATA_MODE: c_int = 37;
pub(crate) const SCROLL_BOTTOM: c_int = 1;
pub(crate) const SCROLL_ROW: c_int = 3;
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
pub(crate) const COLOR_PALETTE: u8 = 1;
pub(crate) const COLOR_RGB: u8 = 2;
pub(crate) const CURSOR_BAR: c_int = 0;
pub(crate) const CURSOR_UNDERLINE: c_int = 2;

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
    pub(crate) fn ghostty_cell_get(cell: u64, data: c_int, value: *mut c_void) -> c_int;
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, c_char};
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
            ("Buffer", layout!(Buffer, bytes, capacity, length)),
            ("RenderStateRowId", layout!(RowId, 0)),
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

    #[test]
    fn the_numbers_are_those_of_the_headers() {
        let folder = Path::new(env!("LIBGHOSTTY_VT")).join("Headers/ghostty/vt");
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        let headers = [
            "types.h",
            "terminal.h",
            "snapshot.h",
            "render.h",
            "screen.h",
            "style.h",
            "device.h",
        ]
        .map(read)
        .concat();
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
}
