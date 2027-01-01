// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Images that are made smaller before they are sent, as the host would do it anyway.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use redshift_os::image::{FOR_AGENT, fitted, image_in};

/// The bytes of a pasted image in Base64, made smaller as it would be later. They stay as they are
/// if that cannot be done, and are none if it is no Base64.
pub fn small_enough(data: &str) -> Vec<u8> {
    let bytes = BASE64.decode(data).unwrap_or_default();
    let image = image_in(&bytes).and_then(|image| fitted(&image, &FOR_AGENT));
    image.map_or(bytes, |(small, _)| small)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An uncompressed black image.
    fn bitmap(width: u32, height: u32) -> Vec<u8> {
        let row = (width * 3).next_multiple_of(4);
        let mut bytes = b"BM".to_vec();
        for value in [54 + row * height, 0, 54, 40, width, height] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([1, 0, 24, 0]);
        bytes.resize((54 + row * height) as usize, 0);
        bytes
    }

    #[test]
    fn a_pasted_image_is_made_smaller_before_it_is_sent() {
        let png = small_enough(&BASE64.encode(bitmap(3000, 30)));
        // Its width and height.
        let size = [2000_u32, 20].map(u32::to_be_bytes).concat();
        assert_eq!(&png[16..24], size);
        assert_eq!(small_enough(&BASE64.encode("no image")), b"no image");
        assert_eq!(small_enough("not Base64"), b"");
    }
}
