// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the system knows of the processes that run.

use std::os::fd::AsRawFd as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, Ordering};

use serde::{Deserialize, Serialize};

pub use crate::system::process::{
    children, in_group, in_session, info, login, program, system_version,
};

/// Processes that are listed at most.
pub const MAX_CHILDREN: usize = 1000;

/// When a process started, to tell it from a later one with its ID. What the number counts is the
/// system's own, so it only is the same or not. It is saved, and has to stay the same as long as the
/// process lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Started(pub(crate) u64);

pub struct Info {
    pub parent: u32,
    pub group: u32,
    /// The group that has the keyboard in the terminal of its session, if that has one.
    pub front: Option<i32>,
    pub started: Started,
    /// The start of the name of the file that it runs, also when that file is gone.
    pub name: String,
}

/// Where this program was when it was asked first, which the host does at its start.
pub fn own_program() -> std::io::Result<&'static Path> {
    static OWN: OnceLock<PathBuf> = OnceLock::new();
    if OWN.get().is_none() {
        let _ = OWN.set(std::env::current_exe()?.canonicalize()?);
    }
    OWN.get()
        .map(PathBuf::as_path)
        .ok_or_else(|| std::io::ErrorKind::NotFound.into())
}

/// Closes the standard streams that are sockets. What this process writes to one would count as
/// said by it, also after a process that shares the socket has written there.
pub fn leave_sockets() {
    let Ok(null) = std::fs::File::options()
        .read(true)
        .write(true)
        .open("/dev/null")
    else {
        return;
    };
    for stream in 0..=2 {
        // SAFETY: Any bytes are a valid `stat`, and it is written to.
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: `stat` can be written to; a stream that is closed is an error.
        let is_open = unsafe { libc::fstat(stream, &raw mut stat) } == 0;
        if is_open && stat.st_mode & libc::S_IFMT == libc::S_IFSOCK {
            // SAFETY: Both are descriptors of this process.
            unsafe { libc::dup2(null.as_raw_fd(), stream) };
        }
    }
}

/// The ID of the user that this process runs as.
pub fn own_user() -> u32 {
    // SAFETY: It has no preconditions.
    unsafe { libc::geteuid() }
}

/// The session of processes that it is in; those that a process starts stay in its own, whoever
/// their parent is later.
pub fn session(pid: i32) -> Option<i32> {
    // SAFETY: It has no preconditions.
    let session = unsafe { libc::getsid(pid) };
    (session > 0).then_some(session)
}

/// A login of the user.
pub struct Login {
    /// Other at each start of the Mac.
    pub boot: String,
    /// Other for each login since then.
    pub session: i32,
}

/// Runs `act` on a thread when this process is asked to end, instead of ending it. What it starts
/// is not concerned.
pub fn when_asked_to_end(act: impl Fn() + Send + 'static) -> std::io::Result<()> {
    static ASKED: AtomicI32 = AtomicI32::new(-1);
    extern "C" fn ask(_: libc::c_int) {
        // SAFETY: `write` may be called in a signal handler; the byte is readable.
        unsafe { libc::write(ASKED.load(Ordering::Relaxed), [0_u8].as_ptr().cast(), 1) };
    }
    let (mut asked, ask_end) = std::io::pipe()?;
    ASKED.store(
        std::os::fd::IntoRawFd::into_raw_fd(ask_end),
        Ordering::Relaxed,
    );
    std::thread::Builder::new()
        .name("asked-to-end".into())
        .spawn(move || {
            while std::io::Read::read_exact(&mut asked, &mut [0]).is_ok() {
                act();
            }
        })?;
    // SAFETY: The handler only does what may be done in one.
    let before = unsafe { libc::signal(libc::SIGTERM, ask as *const () as libc::sighandler_t) };
    if before == libc::SIG_ERR {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
