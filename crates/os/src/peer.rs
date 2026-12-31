// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Who is at the other end of a socket: its user, its process, who signed the code that runs there,
//! and what it was started with.

use std::ffi::c_void;
use std::fmt::Write as _;
use std::os::fd::AsRawFd as _;
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;

use objc2_core_foundation::{CFData, CFDictionary, CFRetained, CFString, CFType};

type Status = i32;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecGuestAttributeAudit: &'static CFString;
    static kSecCodeInfoUnique: &'static CFString;
    fn SecCodeCopySelf(flags: u32, code: *mut *mut CFType) -> Status;
    fn SecCodeCopyDesignatedRequirement(
        code: &CFType,
        flags: u32,
        requirement: *mut *mut CFType,
    ) -> Status;
    fn SecCodeCopyGuestWithAttributes(
        host: *const c_void,
        attributes: &CFDictionary,
        flags: u32,
        guest: *mut *mut CFType,
    ) -> Status;
    fn SecCodeCopySigningInformation(
        code: &CFType,
        flags: u32,
        information: *mut *mut CFType,
    ) -> Status;
    fn SecCodeCheckValidity(code: &CFType, flags: u32, requirement: &CFType) -> Status;
}

/// What the system knows a process by, and what it runs: both its ID and running another program
/// give another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token([u32; 8]);

impl Token {
    /// That of the process that used the other end last, as it is now. `None` once that end is
    /// closed or the process has ended.
    pub fn of(stream: &UnixStream) -> Option<Self> {
        let mut token = [0_u32; 8];
        let mut size = libc::socklen_t::try_from(size_of_val(&token)).ok()?;
        // SAFETY: The buffer has the size that is passed, and the socket is open.
        let result = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_LOCAL,
                libc::LOCAL_PEERTOKEN,
                token.as_mut_ptr().cast(),
                &raw mut size,
            )
        };
        (result == 0 && usize::try_from(size) == Ok(size_of_val(&token))).then_some(Self(token))
    }

    pub fn pid(self) -> i32 {
        self.0[5].cast_signed()
    }

    /// Whether the process runs code that is signed as this program's is: by the same team and with
    /// the same identifier. Without a certificate it has to be the very same code.
    pub fn is_same_program(self) -> bool {
        self.code()
            .zip(own_requirement())
            .is_some_and(|(code, requirement)| {
                // SAFETY: Both are of the types that it takes.
                unsafe { SecCodeCheckValidity(&code, 0, &requirement) == 0 }
            })
    }

    fn code(self) -> Option<CFRetained<CFType>> {
        let bytes: Vec<u8> = self.0.iter().flat_map(|part| part.to_ne_bytes()).collect();
        let token = CFData::from_bytes(&bytes);
        // SAFETY: A constant of the framework.
        let key = unsafe { kSecGuestAttributeAudit };
        let attributes = CFDictionary::from_slices(&[key], &[&*token]);
        // SAFETY: The dictionary has the token under its key. Without a host, the system's is
        // asked, and it writes an object that is the caller's if it returns 0.
        unsafe {
            copied(|guest| {
                SecCodeCopyGuestWithAttributes(std::ptr::null(), attributes.as_opaque(), 0, guest)
            })
        }
    }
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

/// The hash that the signature of this process has, which no other code has.
pub fn own_hash() -> Option<String> {
    // SAFETY: Each writes an object that is the caller's, if it returns 0. The second also takes the
    // code of a process.
    let information = unsafe {
        let own = copied(|code| SecCodeCopySelf(0, code))?;
        copied(|information| SecCodeCopySigningInformation(&own, 0, information))
    }?;
    let information = information.downcast::<CFDictionary>().ok()?;
    // SAFETY: Its keys are strings, and its values objects.
    let information = unsafe { information.cast_unchecked::<CFString, CFType>() };
    // SAFETY: A constant of the framework.
    let hash = information.get(unsafe { kSecCodeInfoUnique })?;
    let hash = hash.downcast::<CFData>().ok()?.to_vec();
    Some(hash.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    }))
}

fn own_requirement() -> Option<CFRetained<CFType>> {
    // SAFETY: Each writes an object that is the caller's, if it returns 0. The code that the second
    // takes is from the first.
    unsafe {
        let own = copied(|code| SecCodeCopySelf(0, code))?;
        copied(|requirement| SecCodeCopyDesignatedRequirement(&own, 0, requirement))
    }
}

/// # Safety
///
/// If `copy` returns 0, it has written an object that nobody else releases.
unsafe fn copied(copy: impl FnOnce(*mut *mut CFType) -> Status) -> Option<CFRetained<CFType>> {
    let mut object = std::ptr::null_mut();
    if copy(&raw mut object) != 0 {
        return None;
    }
    // SAFETY: The caller promises it.
    Some(unsafe { CFRetained::from_raw(NonNull::new(object)?) })
}
