// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The device between a shell and what stands for its terminal.

use std::ffi::{CStr, OsStr};
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command};
use std::time::Duration;

use crate::group::lead_session;

/// Asks for the path of the other side; it has room for 128 bytes (`sys/ttycom.h`).
const TIOCPTYGNAME: libc::c_ulong = 0x4080_7453;

/// The system's own mark to open a device again (`EREDRIVEOPEN` in its source). It gets out when
/// several open `/dev/ptmx` at once.
const OPEN_AGAIN: i32 = -6;
/// How often a device is opened at most, and how long to wait in between.
const MOST_TRIES: usize = 100;
const PAUSE: Duration = Duration::from_millis(1);

/// How many cells there are, and how many pixels they take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    pub columns: u16,
    pub rows: u16,
    pub width: u16,
    pub height: u16,
}

/// The side of the terminal. Reading and writing do not wait.
pub struct Pty(File);

impl Pty {
    /// Starts `command` with a new one as its terminal, in a session of its own.
    pub fn start(mut command: Command, extent: Extent) -> Result<(Self, Child)> {
        let side = open()?;
        // SAFETY: It was opened right now, and nothing else has it.
        let side = unsafe { File::from_raw_fd(side) };
        let mut path = [0_u8; 128];
        // SAFETY: The descriptor is open, and the request writes at most 128 bytes.
        unsafe {
            done(libc::grantpt(side.as_raw_fd()))?;
            done(libc::unlockpt(side.as_raw_fd()))?;
            done(libc::ioctl(
                side.as_raw_fd(),
                TIOCPTYGNAME,
                path.as_mut_ptr(),
            ))?;
        }
        let path = CStr::from_bytes_until_nul(&path).map_err(Error::other)?;
        let other = File::options()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY)
            .open(OsStr::from_bytes(path.to_bytes()))?;
        let pty = Self(side);
        pty.resize(extent)?;
        lead_session(&mut command);
        // SAFETY: It may be called between `fork` and `exec`.
        unsafe {
            command.pre_exec(|| done(libc::ioctl(0, libc::c_ulong::from(libc::TIOCSCTTY), 0)));
        }
        Ok((pty, start_on(command, other.into())?))
    }

    pub fn side(&self) -> &File {
        &self.0
    }

    pub fn resize(&self, extent: Extent) -> Result<()> {
        let size = libc::winsize {
            ws_row: extent.rows,
            ws_col: extent.columns,
            ws_xpixel: extent.width,
            ws_ypixel: extent.height,
        };
        // SAFETY: The descriptor is open, and the request reads a `winsize`.
        done(unsafe { libc::ioctl(self.0.as_raw_fd(), libc::TIOCSWINSZ, &raw const size) })
    }
}

/// Starts `command` with `side` as all it reads and writes. This process does not keep that: it would
/// hold up the end of the terminal, and wait for that when it ends itself.
pub fn start_on(mut command: Command, side: OwnedFd) -> Result<Child> {
    command
        .stdin(side.try_clone()?)
        .stdout(side.try_clone()?)
        .stderr(side);
    command.spawn()
}

fn open() -> Result<libc::c_int> {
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

fn done(result: libc::c_int) -> Result<()> {
    if result < 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::Read as _;
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn only_what_was_started_has_the_other_side() {
        let (mut own, other) = UnixStream::pair().unwrap();
        own.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "echo out; echo err >&2"]);
        let mut child = start_on(command, other.into()).unwrap();
        let mut text = String::new();
        own.read_to_string(&mut text).unwrap();
        assert_eq!(text, "out\nerr\n", "and then it is closed");
        child.wait().unwrap();
    }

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
