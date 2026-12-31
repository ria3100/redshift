// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What macOS knows of the processes that run.

use std::ffi::OsString;
use std::os::fd::AsRawFd as _;
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, Ordering};

/// Processes that are listed at most.
pub const MAX_CHILDREN: usize = 1000;

pub struct Info {
    pub parent: u32,
    pub group: u32,
    /// In microseconds since 1970.
    pub started: u64,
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
        started: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
    })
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

/// The file that it runs.
pub fn program(pid: i32) -> Option<PathBuf> {
    let size = u32::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?;
    let mut path = vec![0_u8; usize::try_from(size).ok()?];
    // SAFETY: The buffer has the size that is passed.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), size) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(OsString::from_vec(path).into())
}

/// Whether a process of the user was started with one of `arguments`. `None` if that is not known.
/// They are looked for in all that it was given, as whoever starts it can give it empty ones. That
/// has its environment too, as `NAME=value`, but not for the programs of macOS.
pub fn has_argument(pid: i32, arguments: &[&str]) -> Option<bool> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size = 0_usize;
    let mut read = |buffer: *mut libc::c_void, size: &mut usize| {
        // SAFETY: The name has three parts. `buffer` is null, to ask for the size, or has it.
        let result =
            unsafe { libc::sysctl(name.as_mut_ptr(), 3, buffer, size, std::ptr::null_mut(), 0) };
        result == 0
    };
    if !read(std::ptr::null_mut(), &mut size) {
        return None;
    }
    let mut bytes = vec![0_u8; size];
    if !read(bytes.as_mut_ptr().cast(), &mut size) {
        return None;
    }
    // How many there are comes first, then all of them with a zero after each.
    let given = bytes.get(size_of::<libc::c_int>()..size)?;
    let mut given = given.split(|byte| *byte == 0);
    Some(given.any(|one| arguments.iter().any(|other| other.as_bytes() == one)))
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
pub fn own_user() -> u32 {
    // SAFETY: It has no preconditions.
    unsafe { libc::geteuid() }
}

/// The user that the process at the other end ran as when it connected.
pub fn peer_user(stream: &UnixStream) -> Option<u32> {
    let (mut user, mut group) = (0, 0);
    // SAFETY: The socket is open, and both can be written.
    let result = unsafe { libc::getpeereid(stream.as_raw_fd(), &raw mut user, &raw mut group) };
    (result == 0).then_some(user)
}

/// The process at the other end.
pub fn peer(stream: &UnixStream) -> Option<i32> {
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
    let mut text = [0_u8; 64];
    let mut size = text.len();
    // SAFETY: The name ends with a zero, and the buffer has the size that is passed.
    let result = unsafe {
        libc::sysctlbyname(
            c"kern.bootsessionuuid".as_ptr(),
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
