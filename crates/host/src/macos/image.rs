// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reads images and makes them small enough for an agent.

use std::path::Path;

use objc2_core_foundation::{
    CFBoolean, CFData, CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CFType, CFURL,
};
use objc2_image_io::{
    CGImageDestination, CGImageSource, kCGImageDestinationLossyCompressionQuality,
    kCGImagePropertyPixelHeight, kCGImagePropertyPixelWidth,
    kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
    kCGImageSourceThumbnailMaxPixelSize,
};

/// The longer side of an image that is sent, in pixels.
const MAX_SIDE: i64 = 2000;
/// Pixels of an image that is read at all; more would take gigabytes of memory.
const MAX_PIXELS: i64 = 150_000_000;
/// Bytes of an image that is sent; the agent takes 5 MB in Base64.
pub(crate) const MAX_BYTES: usize = 3_600_000;
/// Tried in order until the image is small enough.
const JPEG_QUALITIES: [f64; 3] = [0.85, 0.6, 0.3];

const PNG: &str = "public.png";
const JPEG: &str = "public.jpeg";
const PDF: &str = "com.adobe.pdf";

/// The image in a file, if it is one.
pub(crate) fn image_at(path: &Path) -> Option<CFRetained<CGImageSource>> {
    let url = CFURL::from_file_path(path)?;
    // SAFETY: No options are passed.
    unsafe { CGImageSource::with_url(&url, None) }.filter(|source| is_image(source))
}

pub(crate) fn image_in(bytes: &[u8]) -> Option<CFRetained<CGImageSource>> {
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
pub(crate) fn fitted(source: &CGImageSource) -> Option<(Vec<u8>, &'static str)> {
    if pixels(source)? > MAX_PIXELS {
        return None;
    }
    let side = CFNumber::new_i64(MAX_SIDE);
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
    let image = unsafe { source.thumbnail_at_index(0, Some(options.as_opaque())) }?;
    let encoded = |format: &str, quality: f64| {
        let data = CFMutableData::new(None, 0)?;
        let quality = CFNumber::new_f64(quality);
        // SAFETY: A constant of the framework.
        let key = unsafe { kCGImageDestinationLossyCompressionQuality };
        let options = CFDictionary::<CFString, CFType>::from_slices(&[key], &[&quality]);
        // SAFETY: The options have the types their keys ask for, and one image is announced and added.
        let done = unsafe {
            let destination =
                CGImageDestination::with_data(&data, &CFString::from_str(format), 1, None)?;
            destination.add_image(&image, Some(options.as_opaque()));
            destination.finalize()
        };
        done.then(|| data.to_vec())
    };
    let fits = |bytes: &Vec<u8>| bytes.len() <= MAX_BYTES;
    if let Some(png) = encoded(PNG, 1.0).filter(fits) {
        return Some((png, "png"));
    }
    JPEG_QUALITIES
        .iter()
        .find_map(|quality| encoded(JPEG, *quality).filter(fits))
        .map(|jpeg| (jpeg, "jpg"))
}

pub(crate) fn pixels(source: &CGImageSource) -> Option<i64> {
    // SAFETY: No options are passed. ImageIO returns a dictionary with string keys.
    let properties = unsafe {
        let properties = source.properties_at_index(0, None)?;
        CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(properties)
    };
    let side = |key: &CFString| properties.get(key)?.downcast::<CFNumber>().ok()?.as_i64();
    // SAFETY: Constants of the framework.
    let (width, height) = unsafe {
        (
            side(kCGImagePropertyPixelWidth)?,
            side(kCGImagePropertyPixelHeight)?,
        )
    };
    width.checked_mul(height)
}
