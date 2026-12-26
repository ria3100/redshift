// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Files that go with a message. An image is copied, no larger than the agent takes; any other file
//! is only named to the agent, which reads it.

use std::path::{Path, PathBuf};

use objc2_core_foundation::{
    CFBoolean, CFData, CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CFType, CFURL,
};
use objc2_image_io::{
    CGImageDestination, CGImageSource, kCGImageDestinationLossyCompressionQuality,
    kCGImagePropertyPixelHeight, kCGImagePropertyPixelWidth,
    kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
    kCGImageSourceThumbnailMaxPixelSize,
};
use redshift_core::id::new_id;
use redshift_core::timeline::Attachment;

use crate::cocoa::on_main;

/// Files with one message.
pub(crate) const MAX_ATTACHMENTS: usize = 10;
/// The longer side of an image that is sent, in pixels.
const MAX_SIDE: i64 = 2000;
/// Pixels of an image that is read at all; more would take gigabytes of memory.
const MAX_PIXELS: i64 = 150_000_000;
/// Bytes of an image that is sent; the agent takes 5 MB in Base64.
const MAX_BYTES: usize = 3_600_000;
/// Tried in order until the image is small enough.
const JPEG_QUALITIES: [f64; 3] = [0.85, 0.6, 0.3];

const PNG: &str = "public.png";
const JPEG: &str = "public.jpeg";
const PDF: &str = "com.adobe.pdf";

pub(crate) enum Source {
    File(PathBuf),
    /// Pasted, in any image format.
    Image(Vec<u8>),
}

/// What became of files the user attached.
#[derive(Default)]
pub(crate) struct Attached {
    pub(crate) files: Vec<Attachment>,
    /// Names of those that could not be read.
    pub(crate) failed: Vec<String>,
}

/// Reads `sources`, keeping copies of images in `folder`; `report` runs on the main thread.
pub(crate) fn read(
    sources: Vec<Source>,
    folder: PathBuf,
    report: impl FnOnce(Attached) + Send + 'static,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("attachments".into())
        .spawn(move || {
            let mut attached = Attached::default();
            for source in sources {
                match attach(&source, &folder) {
                    Ok(file) => attached.files.push(file),
                    Err(name) => attached.failed.push(name),
                }
            }
            on_main(move || report(attached));
        })?;
    Ok(())
}

/// The error is the file's name.
fn attach(source: &Source, folder: &Path) -> Result<Attachment, String> {
    let (name, image) = match source {
        Source::File(path) => {
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            // Not a pipe or a device, which could be read forever.
            let kind = path.metadata().map_err(|_| name.clone())?;
            if !kind.is_file() && !kind.is_dir() {
                return Err(name);
            }
            let image = kind.is_file().then(|| image_at(path)).flatten();
            (name, image)
        }
        Source::Image(bytes) => {
            let name = tr!("attach-pasted");
            let image = image_in(bytes).ok_or_else(|| name.clone())?;
            (name, Some(image))
        }
    };
    let Some(image) = image else {
        let Source::File(path) = source else {
            return Err(name);
        };
        return Ok(Attachment {
            name,
            path: path.clone(),
            is_image: false,
        });
    };
    let (bytes, extension) = fitted(&image).ok_or_else(|| name.clone())?;
    let path = folder.join(format!("{}.{extension}", new_id()));
    std::fs::write(&path, bytes).map_err(|_| name.clone())?;
    Ok(Attachment {
        name,
        path,
        is_image: true,
    })
}

/// The MIME type of a copy that [`read`] made.
pub(crate) fn kind_of(copy: &Path) -> &'static str {
    if copy.extension().is_some_and(|extension| extension == "jpg") {
        "image/jpeg"
    } else {
        "image/png"
    }
}

fn image_at(path: &Path) -> Option<CFRetained<CGImageSource>> {
    let url = CFURL::from_file_path(path)?;
    // SAFETY: No options are passed.
    unsafe { CGImageSource::with_url(&url, None) }.filter(|source| is_image(source))
}

fn image_in(bytes: &[u8]) -> Option<CFRetained<CGImageSource>> {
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
fn fitted(source: &CGImageSource) -> Option<(Vec<u8>, &'static str)> {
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

fn pixels(source: &CGImageSource) -> Option<i64> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// An uncompressed image of noise.
    fn bitmap(width: u32, height: u32) -> Vec<u8> {
        let row = (width * 3).next_multiple_of(4);
        let mut bytes = b"BM".to_vec();
        for value in [54 + row * height, 0, 54, 40, width, height] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([1, 0, 24, 0]);
        bytes.extend([0; 24]);
        let mut noise = 1_u32;
        bytes.extend((0..row * height).map(|_| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            noise.to_le_bytes()[0]
        }));
        bytes
    }

    fn size(bytes: &[u8]) -> (i64, i64) {
        let source = image_in(bytes).unwrap();
        let all = pixels(&source).unwrap();
        let png_width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        (i64::from(png_width), all / i64::from(png_width))
    }

    #[test]
    fn a_large_image_is_made_smaller() {
        let folder = std::env::temp_dir().join(format!("redshift-attach-{}", new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        let large = attach(&Source::Image(bitmap(3000, 30)), &folder).unwrap();
        let bytes = std::fs::read(&large.path).unwrap();
        assert_eq!(size(&bytes), (2000, 20));
        let small = attach(&Source::Image(bitmap(30, 30)), &folder).unwrap();
        assert_eq!(
            size(&std::fs::read(&small.path).unwrap()),
            (30, 30),
            "as it is"
        );
        let noisy = attach(&Source::Image(bitmap(1900, 1900)), &folder).unwrap();
        assert_eq!(kind_of(&noisy.path), "image/jpeg", "too large as PNG");
        assert!(std::fs::read(&noisy.path).unwrap().len() <= MAX_BYTES);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_images_are_copied() {
        let folder = std::env::temp_dir().join(format!("redshift-attach-{}", new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        let text = folder.join("a.png");
        std::fs::write(&text, "no image").unwrap();
        let file = attach(&Source::File(text.clone()), &folder).unwrap();
        assert_eq!((file.path, file.is_image), (text, false));
        assert!(attach(&Source::Image(b"no image".to_vec()), &folder).is_err());
        assert!(attach(&Source::File("/dev/zero".into()), &folder).is_err());
        assert!(attach(&Source::File(folder.join("gone")), &folder).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
