// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is in a file that the app shows. It is read from the file that was opened once, so what is at
//! its path later does not matter.

use std::fs::{File, OpenOptions};
use std::io::{self, Error, ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use redshift_os::files::{Opening as _, is_private_folder, make_folder, open_without_links};
use redshift_os::macos::clone_file;
use redshift_protocol::message::Showing;

/// Bytes of a file that are shown as text.
const TEXT_MOST: u64 = 1 << 20;
/// Bytes of a file that is copied if it cannot be cloned.
const COPY_MOST: u64 = 200 << 20;

#[derive(Debug)]
pub(crate) enum Look {
    /// With what would not show written out.
    Text {
        text: String,
        is_cut: bool,
    },
    Copy(Copy),
    /// What the user chose, where it is.
    Itself,
}

/// A file of the app's own, which goes away with this.
#[derive(Debug)]
pub(crate) struct Copy {
    path: PathBuf,
}

impl Copy {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Of what `file` has, in `folder`, which is made if it is not there.
    fn new(file: &File, extension: &str, folder: &Path, most: u64) -> io::Result<Self> {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        if let Err(error) = make_folder(folder)
            && error.kind() != ErrorKind::AlreadyExists
        {
            return Err(error);
        }
        if !is_private_folder(folder)? {
            return Err(Error::other("others can open the folder for copies"));
        }
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("{}-{number}", std::process::id());
        let copy = Self {
            path: folder.join(name).with_extension(extension),
        };
        if clone_file(file, &copy.path).is_err() {
            copy.write(file, most)?;
        }
        Ok(copy)
    }

    fn write(&self, file: &File, most: u64) -> io::Result<()> {
        let too_large = || Err(ErrorKind::FileTooLarge.into());
        if file.metadata()?.len() > most {
            return too_large();
        }
        // A clone may have been made that is of no use.
        let _ = std::fs::remove_file(&self.path);
        let mut to = OpenOptions::new()
            .write(true)
            .create_new(true)
            .private()
            .open(&self.path)?;
        // It can grow meanwhile.
        if io::copy(&mut file.take(most + 1), &mut to)? > most {
            return too_large();
        }
        Ok(())
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// What the user gets to see of the file at `path`. May take long.
///
/// # Errors
///
/// It is no plain file, or there is a link in its path.
pub(crate) fn look_at(path: &Path, how: &Showing, folder: &Path) -> io::Result<Look> {
    let file = open_without_links(path)?;
    look_in(&file, how, folder, COPY_MOST)
}

fn look_in(file: &File, how: &Showing, folder: &Path, most: u64) -> io::Result<Look> {
    let about = file.metadata()?;
    let is_chosen = matches!(
        how,
        Showing::Preview {
            is_chosen: true,
            ..
        }
    );
    if about.is_dir() && is_chosen {
        return Ok(Look::Itself);
    }
    if !about.is_file() {
        return Err(Error::other("it is no plain file"));
    }
    let extension = match how {
        Showing::Text => return start_of(file),
        Showing::Preview { extension, .. } => extension,
    };
    match Copy::new(file, extension, folder, most) {
        Err(error) if error.kind() == ErrorKind::FileTooLarge && is_chosen => Ok(Look::Itself),
        copy => copy.map(Look::Copy),
    }
}

fn start_of(file: &File) -> io::Result<Look> {
    let mut bytes = Vec::new();
    file.take(TEXT_MOST + 1).read_to_end(&mut bytes)?;
    let most = usize::try_from(TEXT_MOST).unwrap_or(usize::MAX);
    let is_cut = bytes.len() > most;
    bytes.truncate(most);
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    Ok(Look::Text {
        text: redshift_screen::visible(&text).into_owned(),
        is_cut,
    })
}

/// Removes all copies, also those that an app left which was killed.
pub(crate) fn clear(folder: &Path) {
    if let Err(error) = std::fs::remove_dir_all(folder)
        && error.kind() != ErrorKind::NotFound
    {
        redshift_screen::log::could_not("remove the copies of files", &error);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Command;

    use super::*;

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().canonicalize().unwrap();
            let root = root.join(format!("redshift-copies-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn file(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, text).unwrap();
            path
        }

        fn copies(&self) -> PathBuf {
            self.0.join("copies")
        }

        fn count(&self) -> usize {
            std::fs::read_dir(self.copies()).map_or(0, Iterator::count)
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn preview(is_chosen: bool) -> Showing {
        Showing::Preview {
            extension: "png".into(),
            is_chosen,
        }
    }

    fn said(look: &Look) -> String {
        match look {
            Look::Text { text, .. } => text.clone(),
            Look::Copy(copy) => std::fs::read_to_string(copy.path()).unwrap(),
            Look::Itself => "itself".into(),
        }
    }

    #[test]
    fn what_takes_the_place_of_a_file_is_not_shown() {
        let place = Place::new("swap");
        let (path, secret) = (place.file("a.png", "picture"), place.file("secret", "no"));
        for how in [Showing::Text, preview(false), preview(true)] {
            let _ = std::fs::remove_file(&path);
            std::fs::write(&path, "picture").unwrap();
            let file = open_without_links(&path).unwrap();
            // After it was opened.
            std::fs::remove_file(&path).unwrap();
            symlink(&secret, &path).unwrap();
            let look = look_in(&file, &how, &place.copies(), COPY_MOST).unwrap();
            assert_eq!(said(&look), "picture", "{how:?}");
            // Before.
            assert!(look_at(&path, &how, &place.copies()).is_err(), "{how:?}");
            // What is shown has nothing to do with the file any more.
            std::fs::remove_file(&path).unwrap();
            std::fs::write(&path, "another").unwrap();
            assert_eq!(said(&look), "picture", "{how:?}");
        }
        let folder = place.0.join("folder");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("b"), "b").unwrap();
        symlink(&folder, place.0.join("way")).unwrap();
        let look = look_at(&place.0.join("way/b"), &preview(true), &place.copies());
        assert!(look.is_err(), "a folder on the way");
        assert_eq!(place.count(), 0);
    }

    #[test]
    fn only_plain_files_are_opened_but_for_a_folder_that_the_user_chose() {
        let place = Place::new("kinds");
        let (folder, pipe) = (place.0.join("folder"), place.0.join("pipe"));
        std::fs::create_dir(&folder).unwrap();
        assert!(
            Command::new("/usr/bin/mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        for how in [Showing::Text, preview(false), preview(true)] {
            let look = |path: &Path| look_at(path, &how, &place.copies()).map(|look| said(&look));
            assert!(look(&pipe).is_err(), "{how:?}");
            assert!(look(&place.0.join("nothing")).is_err(), "{how:?}");
            let itself = (how == preview(true)).then(|| "itself".to_owned());
            assert_eq!(look(&folder).ok(), itself, "{how:?}");
        }
    }

    #[test]
    fn a_copy_has_no_name_or_rights_of_the_file_and_goes_away() {
        let place = Place::new("copy");
        let path = place.file("secret name.png", "picture");
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();
        let Look::Copy(copy) = look_at(&path, &preview(false), &place.copies()).unwrap() else {
            panic!("no copy");
        };
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(copy.path()), mode(&place.copies())), (0o600, 0o700));
        assert_eq!(copy.path().extension().unwrap(), "png");
        assert!(!copy.path().to_string_lossy().contains("secret"));
        let next = look_at(&path, &preview(false), &place.copies()).unwrap();
        assert_eq!(place.count(), 2);
        drop(copy);
        assert_eq!(said(&next), "picture");
        assert_eq!(place.count(), 1);
        drop(next);
        assert_eq!(place.count(), 0);
    }

    #[test]
    fn what_cannot_be_cloned_is_copied_up_to_a_size() {
        let place = Place::new("large");
        make_folder(&place.copies()).unwrap();
        let file = File::open(place.file("a", "12345")).unwrap();
        let copy = Copy {
            path: place.copies().join("a"),
        };
        assert_eq!(
            copy.write(&file, 4).unwrap_err().kind(),
            ErrorKind::FileTooLarge
        );
        copy.write(&file, 5).unwrap();
        assert_eq!(std::fs::read(copy.path()).unwrap(), b"12345");
        drop(copy);
        assert_eq!(place.count(), 0);

        // It is on another disk.
        let far = Path::new("/System/Library/CoreServices/SystemVersion.plist");
        let text = std::fs::read_to_string(far).unwrap();
        let file = open_without_links(far).unwrap();
        let length = file.metadata().unwrap().len();
        let look = |is_chosen, most| {
            let look = look_in(&file, &preview(is_chosen), &place.copies(), most);
            look.map(|look| said(&look)).ok()
        };
        assert_eq!(look(false, length - 1), None);
        assert_eq!(look(true, length - 1), Some("itself".into()));
        assert_eq!(place.count(), 0);
        assert_eq!(look(true, length), Some(text));
    }

    #[test]
    fn a_folder_that_others_can_open_has_no_copies() {
        let place = Place::new("open");
        let path = place.file("a.png", "picture");
        std::fs::create_dir(place.copies()).unwrap();
        std::fs::set_permissions(place.copies(), PermissionsExt::from_mode(0o755)).unwrap();
        assert!(look_at(&path, &preview(false), &place.copies()).is_err());
        std::fs::remove_dir(place.copies()).unwrap();
        symlink(&place.0, place.copies()).unwrap();
        assert!(look_at(&path, &preview(false), &place.copies()).is_err());
        clear(&place.copies());
        assert!(path.exists(), "only the link went");
        assert!(!place.copies().exists());
    }

    #[test]
    fn what_was_left_is_removed_at_the_next_launch() {
        let place = Place::new("left");
        let path = place.file("a.png", "picture");
        let look = look_at(&path, &preview(false), &place.copies()).unwrap();
        std::mem::forget(look);
        clear(&place.copies());
        assert!(!place.copies().exists());
        clear(&place.copies());
    }

    #[test]
    fn a_long_text_is_cut_and_shows_what_is_hidden() {
        let place = Place::new("text");
        let long = "a".repeat(usize::try_from(TEXT_MOST).unwrap() + 1);
        for (text, shown, cut) in [
            ("a\r\n\u{202E}b", "a\n⟨U+202E⟩b", false),
            (&*long, &long[1..], true),
        ] {
            let path = place.file("a.txt", text);
            let look = look_at(&path, &Showing::Text, &place.copies()).unwrap();
            let Look::Text { text, is_cut } = look else {
                panic!("no text");
            };
            assert!(text == shown && is_cut == cut);
        }
    }
}
