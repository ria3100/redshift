// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What macOS knows of the processes that run.

use std::ffi::OsString;
use std::os::fd::AsRawFd as _;
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, Ordering};

/// Processes that are listed at most.
pub const MAX_CHILDREN: usize = 1000;
/// More than macOS lets run.
const MAX_PROCESSES: usize = 20_000;

pub struct Info {
    pub parent: u32,
    pub group: u32,
    /// The group that has the keyboard in the terminal of its session, if that has one.
    pub front: Option<i32>,
    /// In microseconds since 1970.
    pub started: u64,
    /// The start of the name of the file that it runs, also when that file is gone.
    pub name: String,
}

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
        started: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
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

/// The file that it runs. `None` also once that was deleted, although the process goes on.
pub fn program(pid: i32) -> Option<PathBuf> {
    let size = u32::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?;
    let mut path = vec![0_u8; usize::try_from(size).ok()?];
    // SAFETY: The buffer has the size that is passed.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), size) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(OsString::from_vec(path).into())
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
