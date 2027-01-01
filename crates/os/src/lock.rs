// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A lock that a process has together with programs it starts, and that each of them has by itself.

use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd as _, RawFd};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use crate::files::Opening as _;

/// A process loses it when it closes the file, however often it has that open. So there is to be
/// one of these for a file in a process, until the process ends.
#[derive(Debug)]
pub struct SharedLock {
    file: File,
}

impl SharedLock {
    /// Makes the file if there is none. `None` if another process has the lock. The file is not to
    /// be removed: others could have the lock of the one that is gone.
    pub fn try_take(path: &Path) -> Result<Option<Self>> {
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .private()
            .open(path)?;
        let fd = file.as_raw_fd();
        // Nobody else may have it at first.
        match lock(fd, libc::F_WRLCK).and_then(|()| lock(fd, libc::F_RDLCK)) {
            Ok(()) => Ok(Some(Self { file })),
            Err(error) if is_held(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The process that has the lock of the file, if another one does. Not for a file that this
    /// process has the lock of: it would lose that.
    pub fn holder(path: &Path) -> Result<Option<u32>> {
        let file = File::options().read(true).write(true).open(path)?;
        let mut found = whole(libc::F_WRLCK);
        // SAFETY: A plain system call, which writes only to `found`.
        done(unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &raw mut found) })?;
        let is_held = found.l_type != libc::F_UNLCK;
        Ok(is_held.then(|| u32::try_from(found.l_pid).ok()).flatten())
    }

    /// Has the program have the lock too, until it ends. What it starts does not have it, nor does
    /// anything else that this process starts. The program does not start if it cannot have it.
    pub fn share<'a>(self: &Arc<Self>, command: &'a mut Command) -> &'a mut Command {
        let shared = Arc::clone(self);
        // SAFETY: `fcntl` may be called between `fork` and `exec`, and nothing is allocated.
        unsafe {
            command.pre_exec(move || {
                let fd = shared.file.as_raw_fd();
                lock(fd, libc::F_RDLCK)?;
                keep_open(fd)
            })
        }
    }
}

fn is_held(error: &Error) -> bool {
    error.kind() == ErrorKind::WouldBlock || error.raw_os_error() == Some(libc::EACCES)
}

/// Of all of a file.
fn whole(kind: libc::c_short) -> libc::flock {
    libc::flock {
        l_start: 0,
        l_len: 0,
        l_pid: 0,
        l_type: kind,
        l_whence: 0,
    }
}

fn lock(fd: RawFd, kind: libc::c_short) -> Result<()> {
    let whole = whole(kind);
    // SAFETY: A plain system call, which only reads `whole`.
    done(unsafe { libc::fcntl(fd, libc::F_SETLK, &raw const whole) })
}

/// Also in the program that this process becomes.
fn keep_open(fd: RawFd) -> Result<()> {
    // SAFETY: A plain system call.
    done(unsafe { libc::fcntl(fd, libc::F_SETFD, 0) })
}

fn done(result: libc::c_int) -> Result<()> {
    if result < 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::process::{Child, Stdio};

    use super::*;
    use crate::group::{Signal, tell};

    fn start(command: &mut Command) -> (Child, String) {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        output.read_line(&mut line).unwrap();
        (child, line.trim().to_owned())
    }

    fn end(mut child: Child) {
        drop(child.stdin.take());
        child.wait().unwrap();
    }

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn a_program_has_it_until_it_ends_and_what_it_starts_does_not() {
        let path = std::env::temp_dir().join(format!("redshift-lock-{}", std::process::id()));
        let lock = Arc::new(SharedLock::try_take(&path).unwrap().unwrap());
        let fd = lock.file.as_raw_fd();
        // SAFETY: A plain system call.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        assert_eq!(flags, libc::FD_CLOEXEC, "the file is closed in others");
        let (other, _) = start(&mut shell("echo; read x"));
        let mut with = shell("/bin/sleep 60 >/dev/null 2>&1 </dev/null & echo $!; read x");
        let (with, helper) = start(lock.share(&mut with));
        drop(lock);
        let is_free = || SharedLock::try_take(&path).unwrap().is_some();
        assert!(!is_free(), "the program has it alone");
        let holder = || SharedLock::holder(&path).unwrap();
        assert_eq!(holder(), Some(with.id()));
        end(with);
        assert_eq!(holder(), None);
        let helper = helper.parse().unwrap();
        assert!(crate::group::exists(helper));
        assert!(is_free(), "what the program left does not have it");
        tell(helper, Signal::Kill);
        end(other);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_made_is_an_error() {
        let path = std::env::temp_dir().join("redshift-none/redshift.lock");
        assert!(SharedLock::try_take(&path).is_err());
    }
}
