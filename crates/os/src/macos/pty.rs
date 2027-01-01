// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How macOS gives out the device of a terminal.

use std::ffi::{CStr, OsStr};
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::AsRawFd as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;
use std::time::Duration;

use crate::pty::done;

/// Asks for the path of the other side; it has room for 128 bytes (`sys/ttycom.h`).
const TIOCPTYGNAME: libc::c_ulong = 0x4080_7453;

/// The system's own mark to open a device again (`EREDRIVEOPEN` in its source). It gets out when
/// several open `/dev/ptmx` at once.
const OPEN_AGAIN: i32 = -6;
/// How often a device is opened at most, and how long to wait in between.
const MOST_TRIES: usize = 100;
const PAUSE: Duration = Duration::from_millis(1);

/// The side of the terminal.
pub fn open() -> Result<libc::c_int> {
    let flags = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC | libc::O_NONBLOCK;
    tried(|| {
        // SAFETY: It has no preconditions.
        let side = unsafe { libc::posix_openpt(flags) };
        done(side).map(|()| side)
    })
}

fn tried<T>(open: impl Fn() -> Result<T>) -> Result<T> {
    for _ in 0..MOST_TRIES {
        match open() {
            Err(error) if error.raw_os_error() == Some(OPEN_AGAIN) => std::thread::sleep(PAUSE),
            result => return result,
        }
    }
    Err(ErrorKind::ResourceBusy.into())
}

/// Where the side of the shell is.
pub fn other_side(side: &File) -> Result<PathBuf> {
    let mut path = [0_u8; 128];
    // SAFETY: The descriptor is open, and the request writes at most 128 bytes.
    done(unsafe { libc::ioctl(side.as_raw_fd(), TIOCPTYGNAME, path.as_mut_ptr()) })?;
    let path = CStr::from_bytes_until_nul(&path).map_err(Error::other)?;
    Ok(OsStr::from_bytes(path.to_bytes()).into())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn a_device_is_opened_again_but_not_for_ever() {
        for (busy, opens) in [(0, true), (3, true), (usize::MAX, false)] {
            let tries = Cell::new(0);
            let opened = tried(|| {
                tries.set(tries.get() + 1);
                if tries.get() <= busy {
                    return Err(Error::from_raw_os_error(OPEN_AGAIN));
                }
                Ok(())
            });
            assert_eq!(opened.is_ok(), opens, "{busy}");
            assert!(tries.get() <= MOST_TRIES);
        }
        let refused = tried(|| Err::<(), _>(Error::from_raw_os_error(libc::ENXIO)));
        assert_eq!(refused.unwrap_err().raw_os_error(), Some(libc::ENXIO));
    }
}
