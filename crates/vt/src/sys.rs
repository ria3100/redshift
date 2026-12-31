// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is used of `ghostty/vt.h`, by hand. A test compares the numbers with the headers.

use std::ffi::{c_int, c_void};

/// `GhosttyTerminal`, `GhosttySnapshotDecoder`.
pub(crate) type Handle = *mut c_void;

pub(crate) const SUCCESS: c_int = 0;
pub(crate) const OUT_OF_MEMORY: c_int = -1;
pub(crate) const NO_VALUE: c_int = -4;

pub(crate) const OPT_USERDATA: c_int = 1;
pub(crate) const OPT_WRITE_PTY: c_int = 2;
pub(crate) const OPT_KITTY_IMAGE_STORAGE_LIMIT: c_int = 16;
pub(crate) const OPT_SCROLLBACK_MAX_BYTES: c_int = 28;
pub(crate) const OPT_SCROLLBACK_MAX_LINES: c_int = 29;
pub(crate) const OPT_CONTINUATION_MAX_BYTES: c_int = 32;
pub(crate) const OPT_MODE_DEFAULT: c_int = 34;

pub(crate) const DECODER_OPT_MAX_CONTINUATION_BYTES: c_int = 1;
pub(crate) const DECODER_OPT_RETAIN_CONTINUATION: c_int = 2;
pub(crate) const DECODER_OPT_KITTY_IMAGE_STORAGE_LIMIT: c_int = 4;
pub(crate) const DECODER_DATA_SOURCE_OFFSET: c_int = 2;

/// `GhosttyTerminalModeConfig`.
#[repr(C)]
pub(crate) struct ModeConfig {
    pub(crate) mode: u16,
    pub(crate) value: bool,
}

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
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn the_numbers_are_those_of_the_headers() {
        let folder = Path::new(env!("LIBGHOSTTY_VT")).join("Headers/ghostty/vt");
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        let headers = [read("types.h"), read("terminal.h"), read("snapshot.h")].concat();
        for (name, number) in [
            ("SUCCESS", SUCCESS),
            ("OUT_OF_MEMORY", OUT_OF_MEMORY),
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
