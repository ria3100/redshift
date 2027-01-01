// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user calls this Mac.

use std::ffi::c_void;
use std::ptr::{NonNull, null};

use objc2_core_foundation::{CFRetained, CFString};

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCDynamicStoreCopyComputerName(store: *const c_void, encoding: *mut u32) -> *mut CFString;
}

/// As in the settings of macOS.
pub fn name() -> Option<String> {
    // SAFETY: Both may be null: then it opens a store for itself, and tells no encoding.
    let name = unsafe { SCDynamicStoreCopyComputerName(null(), std::ptr::null_mut()) };
    // SAFETY: What a function with "Copy" in its name returns is the caller's.
    let name = unsafe { CFRetained::from_raw(NonNull::new(name)?) };
    Some(name.to_string()).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_that_of_the_settings() {
        let told = std::process::Command::new("/usr/sbin/scutil")
            .args(["--get", "ComputerName"])
            .output()
            .unwrap();
        let told = String::from_utf8(told.stdout).unwrap();
        assert_eq!(name().unwrap_or_default(), told.trim_end());
    }
}
