// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What characters are made of, and hashes.

use std::ffi::c_void;

use objc2_foundation::NSString;

/// The letters and marks that Unicode takes a character apart into, also if they only read alike
/// (NFKD).
pub fn decomposed(character: char) -> String {
    let text = NSString::from_str(character.encode_utf8(&mut [0; 4]));
    text.decomposedStringWithCompatibilityMapping().to_string()
}

pub fn sha256_digest(bytes: &[u8]) -> [u8; 32] {
    unsafe extern "C" {
        fn CC_SHA256(data: *const c_void, length: u32, digest: *mut u8) -> *mut u8;
    }
    let mut digest = [0; 32];
    let length = u32::try_from(bytes.len()).expect("less than 4 GB is hashed");
    // SAFETY: It reads `length` bytes of `bytes` and writes the 32 bytes of a digest.
    unsafe { CC_SHA256(bytes.as_ptr().cast(), length, digest.as_mut_ptr()) };
    digest
}
