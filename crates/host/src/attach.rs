// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Files that go with a message. An image is copied, no larger than the agent takes; any other file
//! is only named to the agent, which reads it.

use std::path::{Path, PathBuf};

use redshift_core::id::new_id;
use redshift_core::timeline::Attachment;
use redshift_os::image::{FOR_AGENT, FOR_CHAT, fits, fitted, image_at, image_in};
use redshift_os::on_main;

/// Files with one message.
pub(crate) const MAX_ATTACHMENTS: usize = 10;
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
            // The screen made it so before it sent it.
            if let Some(extension) = fits(&image, bytes.len(), &FOR_AGENT) {
                return keep(name, bytes, extension, folder);
            }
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
    let (bytes, extension) = fitted(&image, &FOR_AGENT).ok_or_else(|| name.clone())?;
    keep(name, &bytes, extension, folder)
}

fn keep(name: String, image: &[u8], extension: &str, folder: &Path) -> Result<Attachment, String> {
    let path = folder.join(format!("{}.{extension}", new_id()));
    if std::fs::write(&path, image).is_err() {
        // What was written of it is of no use.
        let _ = std::fs::remove_file(&path);
        return Err(name);
    }
    Ok(Attachment {
        name,
        path,
        is_image: true,
    })
}

/// A small picture of a copy that [`read`] made, if it is there.
pub(crate) fn small(copy: &Path) -> Option<Vec<u8>> {
    Some(fitted(&*image_at(copy)?, &FOR_CHAT)?.0)
}

/// The MIME type of a copy that [`read`] made.
pub(crate) fn kind_of(copy: &Path) -> &'static str {
    if copy.extension().is_some_and(|extension| extension == "jpg") {
        "image/jpeg"
    } else {
        "image/png"
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use redshift_os::image::pixels;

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
    fn a_brought_image_that_is_small_enough_is_kept_as_it_came() {
        let folder = std::env::temp_dir().join(format!("redshift-attach-{}", new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        let png = fitted(&image_in(&bitmap(30, 20)).unwrap(), &FOR_AGENT);
        let (png, _) = png.unwrap();
        let copy = attach(&Source::Image(png.clone()), &folder).unwrap();
        assert_eq!(std::fs::read(&copy.path).unwrap(), png);
        let copy = attach(&Source::Image(bitmap(30, 20)), &folder).unwrap();
        assert_eq!(kind_of(&copy.path), "image/png");
        assert_eq!(size(&std::fs::read(&copy.path).unwrap()), (30, 20));
        assert!(attach(&Source::Image(Vec::new()), &folder).is_err());
        std::fs::remove_dir_all(folder).unwrap();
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
        assert!(std::fs::read(&noisy.path).unwrap().len() <= FOR_AGENT.bytes);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_picture_for_the_chat_is_small() {
        let folder = std::env::temp_dir().join(format!("redshift-attach-{}", new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        let put = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let wide = small(&put("wide", &bitmap(1280, 40))).unwrap();
        assert_eq!(size(&wide), (320, 10));
        let noisy = small(&put("noisy", &bitmap(900, 900))).unwrap();
        assert!(noisy.len() <= FOR_CHAT.bytes);
        assert_eq!(small(&put("text", b"no image")), None);
        assert_eq!(small(&folder.join("gone")), None);
        assert_eq!(small(&folder), None);
        assert_eq!(small(Path::new("/dev/zero")), None);
        let pipe = folder.join("pipe");
        let made = Command::new("/usr/bin/mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        assert_eq!(small(&pipe), None, "nobody writes to it");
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
