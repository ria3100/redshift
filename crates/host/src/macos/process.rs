// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What macOS knows of the processes that run.

use std::ffi::OsString;
use std::os::fd::AsRawFd as _;
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

/// Processes that are listed at most.
pub(crate) const MAX_CHILDREN: usize = 1000;

pub(crate) struct Info {
    pub(crate) parent: u32,
    pub(crate) group: u32,
    /// In microseconds since 1970.
    pub(crate) started: u64,
}

/// `None` also for a process of another user.
pub(crate) fn info(pid: i32) -> Option<Info> {
    let size = libc::c_int::try_from(size_of::<libc::proc_bsdinfo>()).ok()?;
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    // SAFETY: The buffer has the size that is passed.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    // SAFETY: Integers for which zero is a value, and all of them were written.
    let info = (written == size).then(|| unsafe { info.assume_init() })?;
    Some(Info {
        parent: info.pbi_ppid,
        group: info.pbi_pgid,
        started: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
    })
}

/// The file that it runs.
pub(crate) fn program(pid: i32) -> Option<PathBuf> {
    let size = u32::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?;
    let mut path = vec![0_u8; usize::try_from(size).ok()?];
    // SAFETY: The buffer has the size that is passed.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), size) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(OsString::from_vec(path).into())
}

pub(crate) fn children(pid: i32) -> Vec<i32> {
    // SAFETY: The buffer has the size that is passed.
    list(|buffer, size| unsafe { libc::proc_listchildpids(pid, buffer, size) })
}

/// The processes of a group, also those that have ended and were not waited for.
pub(crate) fn in_group(group: i32) -> Vec<i32> {
    // SAFETY: The buffer has the size that is passed.
    list(|buffer, size| unsafe { libc::proc_listpgrppids(group, buffer, size) })
}

fn list(fill: impl FnOnce(*mut libc::c_void, libc::c_int) -> libc::c_int) -> Vec<i32> {
    let mut found = vec![0_i32; MAX_CHILDREN];
    let Ok(size) = libc::c_int::try_from(size_of_val(found.as_slice())) else {
        return Vec::new();
    };
    fill(found.as_mut_ptr().cast(), size);
    found.retain(|pid| *pid > 1);
    found
}

/// The ID of the user that this process runs as.
pub(crate) fn own_user() -> u32 {
    // SAFETY: It has no preconditions.
    unsafe { libc::geteuid() }
}

/// The user that the process at the other end ran as when it connected.
pub(crate) fn peer_user(stream: &UnixStream) -> Option<u32> {
    let (mut user, mut group) = (0, 0);
    // SAFETY: The socket is open, and both can be written.
    let result = unsafe { libc::getpeereid(stream.as_raw_fd(), &raw mut user, &raw mut group) };
    (result == 0).then_some(user)
}

/// The process at the other end.
pub(crate) fn peer(stream: &UnixStream) -> Option<i32> {
    let mut pid: libc::pid_t = 0;
    let mut size = libc::socklen_t::try_from(size_of_val(&pid)).ok()?;
    // SAFETY: The buffer has the size that is passed, and the socket is open.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &raw mut size,
        )
    };
    (result == 0 && pid > 0).then_some(pid)
}
