// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What macOS knows of the processes that run.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;

use crate::process::{Info, Login, MAX_CHILDREN, Started, own_user, session};

/// More than macOS lets run.
const MAX_PROCESSES: usize = 20_000;

/// `None` also for a process of another user.
pub fn info(pid: i32) -> Option<Info> {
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
        front: Some(info.e_tpgid.cast_signed()).filter(|group| *group > 1),
        started: Started(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec),
        name: [&info.pbi_name[..], &info.pbi_comm[..]]
            .into_iter()
            .map(text)
            .find(|name| !name.is_empty())
            .unwrap_or_default(),
    })
}

/// Up to the first zero.
fn text(chars: &[libc::c_char]) -> String {
    let bytes = chars.iter().map(|char| char.cast_unsigned());
    let bytes: Vec<u8> = bytes.take_while(|byte| *byte != 0).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The file that it runs. `None` also once that was deleted, although the process goes on.
pub fn program(pid: i32) -> Option<PathBuf> {
    let size = u32::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?;
    let mut path = vec![0_u8; usize::try_from(size).ok()?];
    // SAFETY: The buffer has the size that is passed.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), size) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(OsString::from_vec(path).into())
}

pub fn children(pid: i32) -> Vec<i32> {
    // SAFETY: The buffer has the size that is passed.
    list(|buffer, size| unsafe { libc::proc_listchildpids(pid, buffer, size) })
}

/// The processes of a group, also those that have ended and were not waited for.
pub fn in_group(group: i32) -> Vec<i32> {
    // SAFETY: The buffer has the size that is passed.
    list(|buffer, size| unsafe { libc::proc_listpgrppids(group, buffer, size) })
}

/// The user's processes in the session that `leader` made, also once it has ended.
pub fn in_session(leader: i32) -> Vec<i32> {
    /// `sys/proc_info.h`.
    const PROC_UID_ONLY: u32 = 4;
    // SAFETY: The buffer has the size that is passed.
    let mut all = list_up_to(MAX_PROCESSES, |buffer, size| unsafe {
        libc::proc_listpids(PROC_UID_ONLY, own_user(), buffer, size)
    });
    all.retain(|pid| session(*pid) == Some(leader));
    all
}

fn list(fill: impl FnOnce(*mut libc::c_void, libc::c_int) -> libc::c_int) -> Vec<i32> {
    list_up_to(MAX_CHILDREN, fill)
}

fn list_up_to(
    most: usize,
    fill: impl FnOnce(*mut libc::c_void, libc::c_int) -> libc::c_int,
) -> Vec<i32> {
    let mut found = vec![0_i32; most];
    let Ok(size) = libc::c_int::try_from(size_of_val(found.as_slice())) else {
        return Vec::new();
    };
    fill(found.as_mut_ptr().cast(), size);
    found.retain(|pid| *pid > 1);
    found
}

/// The login that this process belongs to. It stays in it when the user logs out.
pub fn login() -> Option<Login> {
    /// `auditinfo_addr` of `bsm/audit.h`.
    #[repr(C)]
    struct Audit {
        user: u32,
        mask: [u32; 2],
        terminal: [u32; 6],
        session: i32,
        flags: u64,
    }
    unsafe extern "C" {
        fn getaudit_addr(audit: *mut Audit, size: libc::c_int) -> libc::c_int;
    }
    let size = libc::c_int::try_from(size_of::<Audit>()).ok()?;
    let mut audit = std::mem::MaybeUninit::<Audit>::zeroed();
    // SAFETY: The buffer has the size that is passed.
    let result = unsafe { getaudit_addr(audit.as_mut_ptr(), size) };
    // SAFETY: Integers for which zero is a value.
    let audit = (result == 0).then(|| unsafe { audit.assume_init() })?;
    Some(Login {
        boot: boot()?,
        session: audit.session,
    })
}

fn boot() -> Option<String> {
    system_text(c"kern.bootsessionuuid")
}

/// The version of macOS, as `26.3`.
pub fn system_version() -> Option<String> {
    system_text(c"kern.osproductversion")
}

fn system_text(name: &std::ffi::CStr) -> Option<String> {
    let mut text = [0_u8; 64];
    let mut size = text.len();
    // SAFETY: The name ends with a zero, and the buffer has the size that is passed.
    let result = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            text.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    let text = text.get(..size).filter(|_| result == 0)?;
    let text = std::ffi::CStr::from_bytes_until_nul(text).ok()?;
    Some(text.to_str().ok()?.to_owned())
}
