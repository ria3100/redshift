// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reads images and makes them smaller.

use std::path::Path;

use objc2_core_foundation::{
    CFBoolean, CFData, CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CFType, CFURL,
};
use objc2_core_graphics::CGImage;
use objc2_image_io::{
    CGImageDestination, CGImageSource, kCGImageDestinationLossyCompressionQuality,
    kCGImagePropertyOrientation, kCGImagePropertyPixelHeight, kCGImagePropertyPixelWidth,
    kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
    kCGImageSourceThumbnailMaxPixelSize,
};

/// The most that an image may have.
pub struct Limits {
    /// Pixels of the longer side.
    side: i64,
    pub bytes: usize,
}

/// The agent takes 5 MB in Base64.
pub const FOR_AGENT: Limits = Limits {
    side: 2000,
    bytes: 3_600_000,
};
/// For a small picture in the chat, which may come over a slow connection.
pub const FOR_CHAT: Limits = Limits {
    side: 320,
    bytes: 200_000,
};
/// Pixels of an image that is read at all; more would take gigabytes of memory.
const MAX_PIXELS: i64 = 150_000_000;
/// Tried in order until the image is small enough.
const JPEG_QUALITIES: [f64; 3] = [0.85, 0.6, 0.3];

/// The orientation of an image that is not turned.
const UPRIGHT: i64 = 1;

const PNG: &str = "public.png";
const JPEG: &str = "public.jpeg";
const PDF: &str = "com.adobe.pdf";
const ICONS: [&str; 6] = [
    PNG,
    JPEG,
    "com.microsoft.ico",
    "com.apple.icns",
    "com.compuserve.gif",
    "org.webmproject.webp",
];
/// The longest side of an icon that is read, and how many sizes of one are looked at.
const MAX_ICON_SIDE: i64 = 4096;
const MAX_SIZES: usize = 64;

/// The image in a file, if it is one.
pub fn image_at(path: &Path) -> Option<CFRetained<CGImageSource>> {
    let url = CFURL::from_file_path(path)?;
    // SAFETY: No options are passed.
    unsafe { CGImageSource::with_url(&url, None) }.filter(|source| is_image(source))
}

pub fn image_in(bytes: &[u8]) -> Option<CFRetained<CGImageSource>> {
    // SAFETY: No options are passed.
    unsafe { CGImageSource::with_data(&CFData::from_bytes(bytes), None) }
        .filter(|source| is_image(source))
}

fn is_image(source: &CGImageSource) -> bool {
    // SAFETY: Plain reads of a valid source.
    let (kind, count) = unsafe { (source.r#type(), source.count()) };
    count > 0 && kind.is_some_and(|kind| kind.to_string() != PDF)
}

/// The image upright and small enough, with the extension of its format.
pub fn fitted(source: &CGImageSource, limits: &Limits) -> Option<(Vec<u8>, &'static str)> {
    if pixels(source)? > MAX_PIXELS {
        return None;
    }
    let image = reduced(source, 0, limits.side)?;
    let fits = |bytes: &Vec<u8>| bytes.len() <= limits.bytes;
    if let Some(png) = encoded(&image, PNG, 1.0).filter(fits) {
        return Some((png, "png"));
    }
    JPEG_QUALITIES
        .iter()
        .find_map(|quality| encoded(&image, JPEG, *quality).filter(fits))
        .map(|jpeg| (jpeg, "jpg"))
}

/// The extension of the format of an image that is upright and small enough, as [`fitted`] makes them.
pub fn fits(source: &CGImageSource, bytes: usize, limits: &Limits) -> Option<&'static str> {
    // SAFETY: Plain reads of a valid source.
    let (kind, count) = unsafe { (source.r#type()?, source.count()) };
    let extension = match &*kind.to_string() {
        PNG => "png",
        JPEG => "jpg",
        _ => return None,
    };
    let (width, height) = size(source, 0)?;
    // SAFETY: A constant of the framework.
    let turned = number(source, 0, unsafe { kCGImagePropertyOrientation });
    let is_fine = count == 1
        && bytes <= limits.bytes
        && width.max(height) <= limits.side
        && turned.is_none_or(|turned| turned == UPRIGHT)
        // Its head alone does not say that there is an image.
        && reduced(source, 0, limits.side).is_some();
    is_fine.then_some(extension)
}

/// An icon upright and at most `side` pixels wide and high, as PNG. Of one in several sizes the
/// smallest that is large enough is taken. `None` if it is in no format that icons have, or larger
/// than any icon is.
pub fn icon(bytes: &[u8], side: u32) -> Option<Vec<u8>> {
    let source = image_in(bytes)?;
    // SAFETY: Plain reads of a valid source.
    let (kind, count) = unsafe { (source.r#type()?.to_string(), source.count()) };
    if !ICONS.contains(&&*kind) {
        return None;
    }
    let side = i64::from(side);
    let sizes = (0..count.min(MAX_SIZES)).filter_map(|index| {
        let (width, height) = size(&source, index)?;
        let longer = width.max(height);
        (1..=MAX_ICON_SIDE)
            .contains(&longer)
            .then_some((longer, index))
    });
    let (_, index) = sizes.min_by_key(|(longer, _)| (*longer < side, (longer - side).abs()))?;
    encoded(&*reduced(&source, index, side)?, PNG, 1.0)
}

/// Upright, and with no side longer than `side`. It is never made larger.
fn reduced(source: &CGImageSource, index: usize, side: i64) -> Option<CFRetained<CGImage>> {
    let side = CFNumber::new_i64(side);
    let yes = CFBoolean::new(true);
    // SAFETY: Constants of the framework.
    let keys = unsafe {
        [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceThumbnailMaxPixelSize,
        ]
    };
    let options = CFDictionary::<CFString, CFType>::from_slices(&keys, &[yes, yes, &side]);
    // SAFETY: The options have the types their keys ask for.
    unsafe { source.thumbnail_at_index(index, Some(options.as_opaque())) }
}

fn encoded(image: &CGImage, format: &str, quality: f64) -> Option<Vec<u8>> {
    let data = CFMutableData::new(None, 0)?;
    let quality = CFNumber::new_f64(quality);
    // SAFETY: A constant of the framework.
    let key = unsafe { kCGImageDestinationLossyCompressionQuality };
    let options = CFDictionary::<CFString, CFType>::from_slices(&[key], &[&quality]);
    // SAFETY: The options have the types their keys ask for, and one image is announced and added.
    let done = unsafe {
        let destination =
            CGImageDestination::with_data(&data, &CFString::from_str(format), 1, None)?;
        destination.add_image(image, Some(options.as_opaque()));
        destination.finalize()
    };
    done.then(|| data.to_vec())
}

pub fn pixels(source: &CGImageSource) -> Option<i64> {
    let (width, height) = size(source, 0)?;
    width.checked_mul(height)
}

/// The width and the height, without reading the image itself.
fn size(source: &CGImageSource, index: usize) -> Option<(i64, i64)> {
    let side = |key| number(source, index, key);
    // SAFETY: Constants of the framework.
    unsafe {
        Some((
            side(kCGImagePropertyPixelWidth)?,
            side(kCGImagePropertyPixelHeight)?,
        ))
    }
}

fn number(source: &CGImageSource, index: usize, key: &CFString) -> Option<i64> {
    // SAFETY: No options are passed. ImageIO returns a dictionary with string keys.
    let properties = unsafe {
        let properties = source.properties_at_index(index, None)?;
        CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(properties)
    };
    properties.get(key)?.downcast::<CFNumber>().ok()?.as_i64()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes of a PNG before the image itself.
    const HEAD: usize = 33;

    #[test]
    fn an_image_stays_as_it_is_only_if_it_can_be_read_and_is_small() {
        let fits = |bytes: &[u8], limits: &Limits| fits(&*image_in(bytes)?, bytes.len(), limits);
        let image = png(200);
        assert_eq!(fits(&image, &FOR_AGENT), Some("png"));
        let sides = |side, bytes| Limits { side, bytes };
        assert_eq!(fits(&image, &sides(200, image.len())), Some("png"));
        assert_eq!(fits(&image, &sides(199, image.len())), None);
        assert_eq!(fits(&image, &sides(200, image.len() - 1)), None);
        assert_eq!(fits(&image[..HEAD], &FOR_AGENT), None);
    }

    /// A PNG of one color.
    fn png(side: u32) -> Vec<u8> {
        let chunk = |kind: &[u8; 4], data: &[u8]| {
            let length = u32::try_from(data.len()).unwrap();
            let body = [&kind[..], data].concat();
            let sum = body.iter().fold(u32::MAX, |sum, byte| {
                (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
                    (sum >> 1) ^ (0xEDB8_8320 * (sum & 1))
                })
            });
            [&length.to_be_bytes()[..], &body, &(!sum).to_be_bytes()].concat()
        };
        let row = [vec![0], vec![200; usize::try_from(side).unwrap()]].concat();
        let rows = row.repeat(usize::try_from(side).unwrap());
        let length = u16::try_from(rows.len()).unwrap();
        let (a, b) = rows.iter().fold((1, 0), |(a, b), byte| {
            let a = (a + u32::from(*byte)) % 65521;
            (a, (b + a) % 65521)
        });
        let stored = [
            &[0x78, 1, 1][..],
            &length.to_le_bytes(),
            &(!length).to_le_bytes(),
            &rows,
            &(b << 16 | a).to_be_bytes(),
        ];
        let sides = [side.to_be_bytes(), side.to_be_bytes()].concat();
        [
            b"\x89PNG\r\n\x1a\n".to_vec(),
            chunk(b"IHDR", &[&sides[..], &[8, 0, 0, 0, 0]].concat()),
            chunk(b"IDAT", &stored.concat()),
            chunk(b"IEND", &[]),
        ]
        .concat()
    }

    /// An ICO with a PNG of each side.
    fn ico(sides: &[u8]) -> Vec<u8> {
        let count = u8::try_from(sides.len()).unwrap();
        let mut head = vec![0, 0, 1, 0, count, 0];
        let mut body = Vec::new();
        for side in sides {
            let image = png(u32::from(*side));
            let at = 6 + 16 * sides.len() + body.len();
            head.extend([*side, *side, 0, 0, 1, 0, 8, 0]);
            head.extend(u32::try_from(image.len()).unwrap().to_le_bytes());
            head.extend(u32::try_from(at).unwrap().to_le_bytes());
            body.extend(image);
        }
        [head, body].concat()
    }

    fn side_of(icon: Option<Vec<u8>>) -> Option<(i64, i64)> {
        size(&*image_in(&icon?)?, 0)
    }

    #[test]
    fn an_icon_is_made_small_but_never_large() {
        assert_eq!(side_of(icon(&png(200), 64)), Some((64, 64)));
        assert_eq!(side_of(icon(&png(16), 64)), Some((16, 16)));
    }

    #[test]
    fn of_several_sizes_the_one_that_fits_best_is_taken() {
        assert_eq!(side_of(icon(&ico(&[16, 48, 128]), 64)), Some((64, 64)));
        assert_eq!(side_of(icon(&ico(&[48, 16, 32]), 64)), Some((48, 48)));
    }

    #[test]
    fn other_formats_are_no_icons() {
        for bytes in [&b""[..], b"text", b"%PDF-1.4\n", b"II*\0\x08\0\0\0\0\0"] {
            assert_eq!(icon(bytes, 64), None);
        }
    }
}
