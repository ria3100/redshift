// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What macOS tells of any process, also of another user, and of the connections of the user's own.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;

use crate::process::program;

/// The programs of Remote Login. The one that takes a connection runs as root, and has one below it
/// that runs as the user and holds the connection.
pub const LOGIN_SERVERS: [&str; 2] = ["/usr/libexec/sshd-session", "/usr/sbin/sshd"];

/// The size of a `kinfo_proc`, which begins with when the process started, and where in it are the
/// signals that the process ignores.
const KINFO_SIZE: usize = 648;
const KINFO_IGNORED: usize = 232;
/// The size of a `socket_fdinfo` of `sys/proc_info.h`, and where in it is what is read here.
const SOCKET_SIZE: usize = 792;
const SOCKET_KIND: usize = 256;
const SOCKET_VERSION: usize = 288;
const SOCKET_FAR_END: usize = 296;
/// Of the 16 bytes of an address, those before one of IPv4.
const BEFORE_IPV4: usize = 12;
const IS_IPV4: u8 = 1;
const KIND_TCP: i32 = 2;
/// `PROC_PIDFDSOCKETINFO`
const SOCKET_INFO: libc::c_int = 3;
/// Files that may be opened while they are listed.
const SPARE_FILES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ancestor {
    pub pid: i32,
    pub parent: i32,
    /// Those that it runs as and that started it.
    pub users: [u32; 2],
    /// Seconds since 1970, and microseconds.
    pub started: (i64, i32),
    pub program: PathBuf,
}

/// The process `pid`, whoever's it is. `None` if anything of it cannot be read.
pub fn ancestor(pid: i32) -> Option<Ancestor> {
    let size = libc::c_int::try_from(size_of::<libc::proc_bsdshortinfo>()).ok()?;
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdshortinfo>::zeroed();
    // SAFETY: The buffer has the size that is passed.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDT_SHORTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    // SAFETY: Integers for which zero is a value, and all of them were written.
    let info = (written == size).then(|| unsafe { info.assume_init() })?;
    Some(Ancestor {
        pid,
        parent: i32::try_from(info.pbsi_ppid).ok()?,
        users: [info.pbsi_uid, info.pbsi_ruid],
        started: started(pid)?,
        program: program(pid)?,
    })
}

/// Whether a process does not hear that its terminal is gone. `false` if that is not known.
pub fn ignores_hang_up(pid: i32) -> bool {
    let ignored = kinfo(pid).and_then(|bytes| at(&bytes, KINFO_IGNORED));
    // The first bit is that of the first signal.
    ignored.is_some_and(|ignored| u32::from_ne_bytes(ignored) >> (libc::SIGHUP - 1) & 1 == 1)
}

fn started(pid: i32) -> Option<(i64, i32)> {
    let bytes = kinfo(pid)?;
    let seconds = i64::from_ne_bytes(at(&bytes, 0)?);
    Some((seconds, i32::from_ne_bytes(at(&bytes, 8)?))).filter(|(seconds, _)| *seconds > 0)
}

fn kinfo(pid: i32) -> Option<[u8; KINFO_SIZE]> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid];
    let mut bytes = [0_u8; KINFO_SIZE];
    let mut size = bytes.len();
    // SAFETY: The name has four parts, and the buffer the size that is passed.
    let result = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            4,
            bytes.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (result == 0 && size == KINFO_SIZE).then_some(bytes)
}

fn at<const N: usize>(bytes: &[u8], start: usize) -> Option<[u8; N]> {
    bytes.get(start..start + N)?.try_into().ok()
}

/// The other ends of the TCP sockets that a process of the user has open. `None` if one of them
/// cannot be read.
pub fn far_ends(pid: i32) -> Option<Vec<IpAddr>> {
    let each = size_of::<libc::proc_fdinfo>();
    let list = |buffer: *mut libc::c_void, size: usize| {
        let size = libc::c_int::try_from(size).ok()?;
        // SAFETY: The buffer is null, to ask for the size, or has the one that is passed.
        let written = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, buffer, size) };
        usize::try_from(written).ok().filter(|written| *written > 0)
    };
    let room = list(std::ptr::null_mut(), 0)? / each + SPARE_FILES;
    let none = libc::proc_fdinfo {
        proc_fd: 0,
        proc_fdtype: 0,
    };
    let mut files = vec![none; room];
    let written = list(files.as_mut_ptr().cast(), size_of_val(files.as_slice()))? / each;
    // There may be more of them than was asked for.
    if written >= room {
        return None;
    }
    files.truncate(written);
    let mut ends = Vec::new();
    for file in files {
        if i64::from(file.proc_fdtype) == i64::from(libc::PROX_FDTYPE_SOCKET) {
            let socket = socket(pid, file.proc_fd)?;
            if i32::from_ne_bytes(at(&socket, SOCKET_KIND)?) == KIND_TCP {
                ends.push(far_end(&socket)?);
            }
        }
    }
    Some(ends)
}

fn socket(pid: i32, file: i32) -> Option<[u8; SOCKET_SIZE]> {
    let mut bytes = [0_u8; SOCKET_SIZE];
    let size = libc::c_int::try_from(bytes.len()).ok()?;
    // SAFETY: The buffer has the size that is passed.
    let written =
        unsafe { libc::proc_pidfdinfo(pid, file, SOCKET_INFO, bytes.as_mut_ptr().cast(), size) };
    (written == size).then_some(bytes)
}

/// Of a socket of TCP.
fn far_end(socket: &[u8]) -> Option<IpAddr> {
    let [version] = at(socket, SOCKET_VERSION)?;
    Some(if version & IS_IPV4 == 0 {
        Ipv6Addr::from(at::<16>(socket, SOCKET_FAR_END)?).into()
    } else {
        Ipv4Addr::from(at::<4>(socket, SOCKET_FAR_END + BEFORE_IPV4)?).into()
    })
}

/// The addresses of this Mac. `None` if they cannot be read.
pub fn own_addresses() -> Option<Vec<IpAddr>> {
    let mut first = std::ptr::null_mut();
    // SAFETY: The pointer can be written.
    if unsafe { libc::getifaddrs(&raw mut first) } != 0 {
        return None;
    }
    let mut found = Vec::new();
    let mut next = first;
    // SAFETY: Each entry is there until all are freed, and the last one has no next.
    while let Some(entry) = unsafe { next.as_ref() } {
        // SAFETY: An address, if there is one, has the size that its family says.
        found.extend(unsafe { address(entry.ifa_addr) });
        next = entry.ifa_next;
    }
    // SAFETY: It is from `getifaddrs`, and nothing refers to it any more.
    unsafe { libc::freeifaddrs(first) };
    Some(found)
}

/// # Safety
///
/// `of` is null or an address as large as its family says.
unsafe fn address(of: *const libc::sockaddr) -> Option<IpAddr> {
    // SAFETY: The caller promises it.
    let family = i32::from(unsafe { of.as_ref() }?.sa_family);
    match family {
        libc::AF_INET => {
            // SAFETY: So does its family. It may not be aligned.
            let of = unsafe { of.cast::<libc::sockaddr_in>().read_unaligned() };
            Some(Ipv4Addr::from(of.sin_addr.s_addr.to_ne_bytes()).into())
        }
        libc::AF_INET6 => {
            // SAFETY: As above.
            let of = unsafe { of.cast::<libc::sockaddr_in6>().read_unaligned() };
            Some(Ipv6Addr::from(of.sin6_addr.s6_addr).into())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream};

    use super::*;

    fn own() -> i32 {
        i32::try_from(std::process::id()).unwrap()
    }

    #[test]
    fn processes_of_others_can_be_read_too() {
        let own = ancestor(own()).unwrap();
        let user = crate::process::own_user();
        assert_eq!(own.users, [user; 2]);
        assert_eq!(own.program, std::env::current_exe().unwrap());
        let parent = ancestor(own.parent).unwrap();
        assert!(parent.started <= own.started);
        let first = ancestor(1).unwrap();
        assert_eq!((first.users, first.parent), ([0; 2], 0));
        assert_eq!(first.program, PathBuf::from("/sbin/launchd"));
        assert!(ancestor(i32::MAX).is_none());
    }

    #[test]
    fn the_other_end_of_a_connection_is_found() {
        for host in ["127.0.0.1", "::1"] {
            let listener = TcpListener::bind((host, 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let _stream = TcpStream::connect((host, port)).unwrap();
            // Other tests close files while they are read.
            let ends = (0..1000).find_map(|_| far_ends(own())).unwrap();
            assert!(ends.contains(&host.parse().unwrap()), "{ends:?}");
        }
        // One of another user.
        assert!(far_ends(1).is_none());
    }

    #[test]
    fn this_mac_has_addresses() {
        let own = own_addresses().unwrap();
        for address in ["127.0.0.1", "::1"] {
            assert!(own.contains(&address.parse().unwrap()), "{address}");
        }
    }
}
