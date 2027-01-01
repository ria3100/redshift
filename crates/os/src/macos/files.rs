// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the file systems of macOS can do.

use std::ffi::CString;
use std::fs::File;
use std::io::{Error, Result};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use crate::files::{bytes_of, is_same, make_private};

/// Opens nothing if any part of the path is a symbolic link.
pub const WITHOUT_LINKS: libc::c_int = libc::O_NOFOLLOW_ANY;
/// The user's files are here too, under a second name.
const DATA_VOLUME: &str = "/System/Volumes/Data";

/// The name that a file goes by, if `path` is a second one that the system has for it.
pub fn first_name(path: PathBuf) -> PathBuf {
    let Ok(rest) = path.strip_prefix(DATA_VOLUME) else {
        return path;
    };
    let first = Path::new("/").join(rest);
    if is_same(&first, &path) { first } else { path }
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

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::files::{is_private_file, make_folder};

    #[test]
    fn a_clone_is_the_users_alone_and_can_be_removed() {
        let root = std::env::temp_dir().join(format!("redshift-clone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        make_folder(&root).unwrap();
        let (one, other) = (root.join("one"), root.join("other"));
        std::fs::write(&one, "a").unwrap();
        std::fs::set_permissions(&one, Permissions::from_mode(0o755)).unwrap();
        let flags = |flag: &str| {
            let mut chflags = std::process::Command::new("/usr/bin/chflags");
            assert!(chflags.arg(flag).arg(&one).status().unwrap().success());
        };
        let file = File::open(&one).unwrap();
        flags("uchg");
        clone_file(&file, &other).unwrap();
        flags("nouchg");
        assert!(is_private_file(&File::open(&other).unwrap()).unwrap());
        assert!(clone_file(&file, &other).is_err(), "something is there");
        std::fs::write(&one, "b").unwrap();
        assert_eq!(std::fs::read(&other).unwrap(), b"a");
        std::fs::remove_dir_all(root).unwrap();
    }
}
