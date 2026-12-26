// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Random IDs. Claude Code requires a UUID for a new conversation, so everything uses one.

use std::fmt::Write as _;
use std::io::Read as _;

/// A random (version 4) UUID.
pub fn new_id() -> String {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .expect("/dev/urandom is readable on macOS");
    uuid_v4(bytes)
}

fn uuid_v4(mut bytes: [u8; 16]) -> String {
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let mut out = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Whether `id` is safe to use as a file name.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_has_version_and_variant() {
        assert_eq!(
            uuid_v4([0xff; 16]),
            "ffffffff-ffff-4fff-bfff-ffffffffffff",
            "uuid"
        );
        assert!(is_valid_id(&new_id()), "an ID is a valid file name");
    }

    #[test]
    fn paths_are_not_ids() {
        for id in ["", "../x", "a/b", ".", "a.b"] {
            assert!(!is_valid_id(id), "{id:?}");
        }
    }
}
