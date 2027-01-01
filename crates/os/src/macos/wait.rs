// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Waits for the output of a child and for its end at once.

use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsFd, AsRawFd as _, FromRawFd as _, OwnedFd};
use std::process::ChildStdout;

/// What a child of this process writes, up to its end. The programs that it started may have the
/// same output, and keep it open for longer.
pub struct Output {
    from: ChildStdout,
    /// Tells when there is something to read, and when the child ends.
    queue: OwnedFd,
    /// Bytes that are still to be read, once the child has ended.
    left: Option<usize>,
}

impl Output {
    /// `pid` was not waited for, so its ID is still its own.
    pub fn new(from: &ChildStdout, pid: i32) -> Result<Self> {
        let from = from.as_fd().try_clone_to_owned()?.into();
        // SAFETY: It has no preconditions.
        let queue = unsafe { libc::kqueue() };
        if queue < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: It was just made, and nothing else closes it.
        let queue = unsafe { OwnedFd::from_raw_fd(queue) };
        let ident = |id: i32| libc::uintptr_t::try_from(id).map_err(|_| ErrorKind::InvalidInput);
        let mut one = Self {
            left: None,
            from,
            queue,
        };
        let output = ident(one.from.as_raw_fd())?;
        kevent(&one.queue, &[asked(output, libc::EVFILT_READ, 0)], &mut [])?;
        let end = asked(ident(pid)?, libc::EVFILT_PROC, libc::NOTE_EXIT);
        match kevent(&one.queue, &[end], &mut []) {
            Ok(_) => {}
            Err(error) if error.raw_os_error() == Some(libc::ESRCH) => {
                one.left = Some(ready(&one.from)?);
            }
            Err(error) => return Err(error),
        }
        Ok(one)
    }

    /// Waits until there is something to read, or the child has ended.
    fn wait(&mut self) -> Result<()> {
        let mut told = [asked(0, 0, 0); 2];
        let count = kevent(&self.queue, &[], &mut told)?;
        if told[..count]
            .iter()
            .any(|one| one.filter == libc::EVFILT_PROC)
        {
            self.left = Some(ready(&self.from)?);
        }
        Ok(())
    }
}

impl Read for Output {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        if self.left.is_none() {
            self.wait()?;
        }
        let Some(left) = &mut self.left else {
            return self.from.read(into);
        };
        let most = into.len().min(*left);
        if most == 0 {
            return Ok(0);
        }
        let count = self.from.read(&mut into[..most])?;
        *left -= count;
        Ok(count)
    }
}

fn asked(ident: libc::uintptr_t, filter: i16, about: u32) -> libc::kevent {
    libc::kevent {
        ident,
        filter,
        flags: libc::EV_ADD,
        fflags: about,
        data: 0,
        udata: std::ptr::null_mut(),
    }
}

/// Asks for `changes`, or waits until something can be `told`. Returns how much that is.
fn kevent(queue: &OwnedFd, changes: &[libc::kevent], told: &mut [libc::kevent]) -> Result<usize> {
    let count = |of: &[libc::kevent]| {
        libc::c_int::try_from(of.len()).map_err(|_| Error::from(ErrorKind::InvalidInput))
    };
    let (asked, room) = (count(changes)?, count(told)?);
    loop {
        // SAFETY: The lists have the lengths that are passed, and no time is one that never comes.
        let result = unsafe {
            libc::kevent(
                queue.as_raw_fd(),
                changes.as_ptr(),
                asked,
                told.as_mut_ptr(),
                room,
                std::ptr::null(),
            )
        };
        if let Ok(count) = usize::try_from(result) {
            return Ok(count);
        }
        let error = Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// How many bytes can be read at once.
fn ready(from: &impl AsFd) -> Result<usize> {
    let mut count: libc::c_int = 0;
    let from = from.as_fd().as_raw_fd();
    // SAFETY: It writes an integer of this size.
    if unsafe { libc::ioctl(from, libc::FIONREAD, &raw mut count) } < 0 {
        return Err(Error::last_os_error());
    }
    Ok(usize::try_from(count).unwrap_or_default())
}
