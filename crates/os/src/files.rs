// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Files that only the user can read, links that are not followed, and paths as bytes.

use std::ffi::{CString, OsStr, OsString};
use std::fs::{DirBuilder, File, OpenOptions, Permissions};
use std::io::{Error, Result};
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd as _;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::{
    DirBuilderExt as _, FileExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _,
};
use std::path::{Path, PathBuf};

use crate::process::own_user;

const PRIVATE_FOLDER: u32 = 0o700;
const PRIVATE_FILE: u32 = 0o600;
const WRITE_BY_OTHERS: u32 = 0o022;

/// Makes a folder that only the user can open. It must not be there yet.
pub fn make_folder(path: &Path) -> Result<()> {
    DirBuilder::new().mode(PRIVATE_FOLDER).create(path)
}

/// The same for all that is missing of `path`.
pub fn make_folders(path: &Path) -> Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(PRIVATE_FOLDER)
        .create(path)
}

/// Whether only the user can open the folder, and it is no link.
pub fn is_private_folder(path: &Path) -> Result<bool> {
    let folder = path.symlink_metadata()?;
    let mode = folder.mode() & 0o777;
    Ok(folder.is_dir() && folder.uid() == own_user() && mode == PRIVATE_FOLDER)
}

/// Whether the folder is the user's, only they can change what is in it, and it is no link. Lists of
/// access besides the mode are not looked at.
pub fn is_own_folder(path: &Path) -> Result<bool> {
    let folder = path.symlink_metadata()?;
    Ok(folder.is_dir() && folder.uid() == own_user() && folder.mode() & WRITE_BY_OTHERS == 0)
}

/// Whether it is a plain file of the user that only they can read and write.
pub fn is_private_file(file: &File) -> Result<bool> {
    let about = file.metadata()?;
    let mode = about.mode() & 0o777;
    Ok(about.is_file() && about.uid() == own_user() && mode == PRIVATE_FILE)
}

/// Lets only the user read and write the file, also one that is a socket.
pub fn make_private(path: &Path) -> Result<()> {
    set_mode(path, PRIVATE_FILE)
}

/// Whether what is in the folder can be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    Open,
    Closed,
}

pub fn set_folder(path: &Path, to: Folder) -> Result<()> {
    set_mode(
        path,
        match to {
            Folder::Open => PRIVATE_FOLDER,
            Folder::Closed => 0o500,
        },
    )
}

fn set_mode(path: &Path, mode: u32) -> Result<()> {
    std::fs::set_permissions(path, Permissions::from_mode(mode))
}

/// How a file is opened, beyond what [`OpenOptions`] has.
pub trait Opening {
    /// Only the user can read and write the file if this makes it.
    fn private(&mut self) -> &mut Self;
    /// Only the user can read the file if this makes it, and nobody can write to it later.
    fn read_only_later(&mut self) -> &mut Self;
    /// Fails if any part of the path is a symbolic link.
    fn without_links(&mut self) -> &mut Self;
}

impl Opening for OpenOptions {
    fn private(&mut self) -> &mut Self {
        self.mode(PRIVATE_FILE)
    }

    fn read_only_later(&mut self) -> &mut Self {
        self.mode(0o400)
    }

    fn without_links(&mut self) -> &mut Self {
        self.custom_flags(libc::O_NOFOLLOW_ANY)
    }
}

/// Opens it to be read, unless a part of `path` is a symbolic link.
pub fn open_without_links(path: &Path) -> Result<File> {
    OpenOptions::new()
        .read(true)
        // A pipe would block.
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(path)
}

/// Makes a file at `path`, where nothing may be yet, that has what `file` has now and that only the
/// user can read and write. Both share what is on the disk, so it takes no time and no room.
///
/// # Errors
///
/// It has to be on the same disk, and not every kind of disk can do that.
pub fn clone_file(file: &File, path: &Path) -> Result<()> {
    let to = CString::new(bytes_of(path)).map_err(Error::other)?;
    // SAFETY: The descriptor is open for as long as `file`, and the path ends with a zero.
    let result = unsafe { libc::fclonefileat(file.as_raw_fd(), libc::AT_FDCWD, to.as_ptr(), 0) };
    if result == -1 {
        return Err(Error::last_os_error());
    }
    // A file that is locked would have one that cannot be removed.
    // SAFETY: The path ends with a zero.
    if unsafe { libc::chflags(to.as_ptr(), 0) } == -1 {
        return Err(Error::last_os_error());
    }
    make_private(path)
}

/// Replaces what the file says, wherever it was read or written before.
pub fn rewrite(file: &File, text: &[u8]) -> Result<()> {
    file.set_len(0)?;
    file.write_all_at(text, 0)
}

/// Bytes that the user can still write to the disk that has `path`.
pub fn free_space(path: &Path) -> Result<u64> {
    let path = CString::new(bytes_of(path)).map_err(Error::other)?;
    let mut about = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: The path ends with a zero, and the buffer is one of what the call fills in.
    if unsafe { libc::statfs(path.as_ptr(), about.as_mut_ptr()) } == -1 {
        return Err(Error::last_os_error());
    }
    // SAFETY: The call succeeded, so it was filled in.
    let about = unsafe { about.assume_init() };
    Ok(about.f_bavail.saturating_mul(about.f_bsize.into()))
}

/// The last bytes of a file, at most `most`.
pub fn end_of(file: &File, most: u64) -> Result<Vec<u8>> {
    let length = file.metadata()?.len();
    let start = length.saturating_sub(most);
    let mut end = vec![0; usize::try_from(length - start).map_err(Error::other)?];
    file.read_exact_at(&mut end, start)?;
    Ok(end)
}

/// The bytes that a file takes on the disk, which are fewer than its length if a part was given back.
pub fn on_disk(file: &File) -> Result<u64> {
    // Of 512 bytes each, whatever the disk has.
    Ok(file.metadata()?.blocks() * 512)
}

/// Gives back what the disk has of the first `length` bytes, which read as zeros then. The rest stays
/// where it is, also for others that write to the file meanwhile.
///
/// # Errors
///
/// Not every kind of disk can do that.
pub fn free_start(file: &File, length: u64) -> Result<()> {
    // Only whole blocks can go.
    let length = length - length % file.metadata()?.blksize().max(1);
    if length == 0 {
        return Ok(());
    }
    let hole = libc::fpunchhole_t {
        fp_flags: 0,
        reserved: 0,
        fp_offset: 0,
        fp_length: i64::try_from(length).map_err(Error::other)?,
    };
    // SAFETY: The descriptor is open for as long as `file`, and the call only reads `hole`.
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_PUNCHHOLE, &raw const hole) };
    if result == -1 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

/// Whether a file was not opened as there is a link in its path.
pub fn is_link(error: &Error) -> bool {
    error.raw_os_error() == Some(libc::ELOOP)
}

/// Whether it was not opened as a part of its path is a file.
pub fn is_below_file(error: &Error) -> bool {
    error.raw_os_error() == Some(libc::ENOTDIR)
}

/// Whether both paths lead to one file or folder.
pub fn is_same(one: &Path, other: &Path) -> bool {
    let identity = |path: &Path| path.metadata().ok().map(|file| (file.dev(), file.ino()));
    identity(one).is_some_and(|file| Some(file) == identity(other))
}

pub fn path_of(bytes: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(bytes))
}

pub fn into_path(bytes: Vec<u8>) -> PathBuf {
    OsString::from_vec(bytes).into()
}

pub fn bytes_of(path: &Path) -> &[u8] {
    path.as_os_str().as_bytes()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn mode(path: &Path) -> u32 {
        path.symlink_metadata().unwrap().mode() & 0o777
    }

    #[test]
    fn what_is_made_is_the_users_alone() {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let root = root.join(format!("redshift-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        make_folder(&root).unwrap();
        assert!(make_folder(&root).is_err());
        let folder = root.join("a/b");
        make_folders(&folder).unwrap();
        make_folders(&folder).unwrap();
        assert_eq!((mode(&root), mode(&folder)), (0o700, 0o700));
        let (file, fixed) = (folder.join("file"), folder.join("fixed"));
        let new = |path: &Path, how: fn(&mut OpenOptions) -> &mut OpenOptions| {
            how(OpenOptions::new().write(true).create_new(true)).open(path)
        };
        new(&file, Opening::private).unwrap();
        new(&fixed, Opening::read_only_later).unwrap();
        assert_eq!((mode(&file), mode(&fixed)), (0o600, 0o400));
        assert!(is_private_folder(&folder).unwrap());
        set_folder(&folder, Folder::Closed).unwrap();
        assert!(!is_private_folder(&folder).unwrap());
        assert!(new(&folder.join("late"), Opening::private).is_err());
        set_folder(&folder, Folder::Open).unwrap();

        let link = root.join("link");
        symlink(&folder, &link).unwrap();
        assert!(!is_private_folder(&link).unwrap());
        assert!(is_same(&link, &folder) && !is_same(&file, &fixed));
        assert!(open_without_links(&file).is_ok());
        assert!(is_link(
            &open_without_links(&link.join("file")).unwrap_err()
        ));
        assert!(is_below_file(
            &open_without_links(&file.join("x")).unwrap_err()
        ));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_clone_is_the_users_alone_and_can_be_removed() {
        let root = std::env::temp_dir().join(format!("redshift-clone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        make_folder(&root).unwrap();
        let (one, other) = (root.join("one"), root.join("other"));
        std::fs::write(&one, "a").unwrap();
        set_mode(&one, 0o755).unwrap();
        let flags = |flag: &str| {
            let mut chflags = std::process::Command::new("/usr/bin/chflags");
            assert!(chflags.arg(flag).arg(&one).status().unwrap().success());
        };
        let file = File::open(&one).unwrap();
        flags("uchg");
        clone_file(&file, &other).unwrap();
        flags("nouchg");
        assert_eq!(mode(&other), 0o600);
        assert!(clone_file(&file, &other).is_err(), "something is there");
        std::fs::write(&one, "b").unwrap();
        assert_eq!(std::fs::read(&other).unwrap(), b"a");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_room_on_a_disk_is_known() {
        assert!(free_space(&std::env::temp_dir()).unwrap() > 0);
        assert!(free_space(Path::new("/dev")).unwrap() == 0, "it has none");
        assert!(free_space(Path::new("/is/not/there")).is_err());
    }

    #[test]
    fn the_start_of_a_file_can_go_without_the_rest() {
        let name = format!("redshift-start-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let written = vec![b'x'; 1 << 20];
        std::fs::write(&path, &written).unwrap();
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.sync_all().unwrap();
        let before = path.metadata().unwrap().blocks();
        free_start(&file, 100).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), written, "less than a block");
        free_start(&file, (1 << 19) + 100).unwrap();
        file.sync_all().unwrap();
        let read = std::fs::read(&path).unwrap();
        assert!(read[..1 << 19].iter().all(|byte| *byte == 0));
        assert_eq!(read[1 << 19..], written[1 << 19..]);
        assert!(path.metadata().unwrap().blocks() <= before / 2 + 8);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_path_can_be_any_bytes() {
        let bytes = b"/a\xff/b";
        assert_eq!(bytes_of(path_of(bytes)), bytes);
        assert_eq!(into_path(bytes.to_vec()), path_of(bytes));
    }
}
