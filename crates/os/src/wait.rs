// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Waits until there is something to read.

use std::borrow::Borrow;
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsFd, AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::ChildStdout;
use std::time::Duration;

/// Waits with `poll` for something to read. A `recv` that waits by itself is sometimes not woken
/// when the other side shuts the connection down right after it sent something (macOS 26.7).
pub struct Reading<S> {
    from: S,
    silence: Option<Silence>,
}

/// What is told of a time in which nothing comes.
struct Silence {
    step: Duration,
    /// Gets how many steps it is by now. The reading ends once it returns `false`.
    goes_on: Box<dyn FnMut(u32) -> bool + Send>,
}

impl<S: Borrow<UnixStream>> Reading<S> {
    pub fn new(from: S) -> Self {
        Self {
            from,
            silence: None,
        }
    }

    /// Calls `goes_on` after each `step` in which nothing came, with how many there were since
    /// something did. Once it returns `false`, the reading ends with [`ErrorKind::TimedOut`]. Steps
    /// are counted, so a sleep of the Mac is one at most.
    pub fn watched(
        from: S,
        step: Duration,
        goes_on: impl FnMut(u32) -> bool + Send + 'static,
    ) -> Self {
        let goes_on = Box::new(goes_on);
        Self {
            from,
            silence: Some(Silence { step, goes_on }),
        }
    }

    pub fn stream(&self) -> &UnixStream {
        self.from.borrow()
    }
}

impl<S: Borrow<UnixStream>> Read for Reading<S> {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        let mut stream = self.from.borrow();
        if let Some(silence) = &mut self.silence {
            let mut steps = 0;
            while !has_input(stream, Some(silence.step))? {
                steps += 1;
                if !(silence.goes_on)(steps) {
                    return Err(ErrorKind::TimedOut.into());
                }
            }
            return stream.read(into);
        }
        if has_input(stream, stream.read_timeout()?)? {
            stream.read(into)
        } else {
            Err(ErrorKind::WouldBlock.into())
        }
    }
}

/// Waits until there is something to read, or the other side is gone. `false` if that took longer
/// than `patience`; without it, it waits for as long as it takes.
pub fn has_input(from: &impl AsFd, patience: Option<Duration>) -> Result<bool> {
    let mut asked = libc::pollfd {
        fd: from.as_fd().as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let patience = patience.map_or(-1, |it| {
        libc::c_int::try_from(it.as_millis()).unwrap_or(libc::c_int::MAX)
    });
    loop {
        // SAFETY: One entry is passed, and what it is of is open.
        match unsafe { libc::poll(&raw mut asked, 1, patience) } {
            0 => return Ok(false),
            1.. => return Ok(true),
            _ => {
                let error = Error::last_os_error();
                if error.kind() != ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }
}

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

#[cfg(test)]
mod tests {
    use std::process::{Child, Command, Stdio};

    use std::io::Write as _;

    use super::*;
    use crate::group::{Signal, tell, wait_for_end};

    fn shell(script: &str) -> (Child, ChildStdout, i32) {
        let mut shell = Command::new("/bin/sh");
        let mut child = shell
            .args(["-c", script])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (output, pid) = (child.stdout.take().unwrap(), child.id().cast_signed());
        (child, output, pid)
    }

    fn all_of(output: &ChildStdout, pid: i32) -> String {
        let mut said = String::new();
        let mut output = Output::new(output, pid).unwrap();
        output.read_to_string(&mut said).unwrap();
        said
    }

    #[test]
    fn what_a_program_wrote_is_read_although_another_has_its_output() {
        // The other one says who it is first.
        let script = "/bin/sleep 300 & echo $!; echo last; printf rest; kill -9 $$";
        for has_ended in [false, true] {
            let (mut child, output, pid) = shell(script);
            if has_ended {
                wait_for_end(pid);
            }
            let said = all_of(&output, pid);
            let (other, rest) = said.split_once('\n').unwrap();
            assert_eq!(rest, "last\nrest");
            let went_on = tell(other.parse().unwrap(), Signal::End);
            assert!(went_on, "it did not wait for that one");
            child.wait().unwrap();
        }
    }

    #[test]
    fn a_program_that_ends_well_is_read_to_its_end() {
        let script = "/usr/bin/seq 1 100000; sleep 0.1; echo done";
        let (mut child, output, pid) = shell(script);
        let said = all_of(&output, pid);
        assert_eq!(said.lines().count(), 100_001);
        assert!(said.ends_with("100000\ndone\n"));
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn it_waits_no_longer_than_the_socket_allows() {
        let (mut one, other) = UnixStream::pair().unwrap();
        other
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut reading = Reading::new(other);
        let mut into = [0; 4];
        let error = reading.read(&mut into).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        one.write_all(b"ab").unwrap();
        assert_eq!(reading.read(&mut into).unwrap(), 2);
        // A program that another test starts has it too for a moment.
        let long = Some(Duration::from_secs(20));
        reading.stream().set_read_timeout(long).unwrap();
        drop(one);
        assert_eq!(reading.read(&mut into).unwrap(), 0);
    }

    #[test]
    fn a_silence_in_the_middle_loses_nothing_and_is_counted_anew_after_it() {
        let (mut one, other) = UnixStream::pair().unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let step = Duration::from_millis(10);
        let mut reading = Reading::watched(other, step, move |steps| {
            tell.send(steps).unwrap();
            steps < 3
        });
        one.write_all(b"ab").unwrap();
        let writes = std::thread::spawn(move || {
            assert_eq!(told.recv().unwrap(), 1);
            one.write_all(b"cd").unwrap();
            (one, told)
        });
        let mut into = [0; 4];
        reading.read_exact(&mut into).unwrap();
        assert_eq!(&into, b"abcd");
        let (_one, told) = writes.join().unwrap();
        while told.try_recv().is_ok() {}
        let error = reading.read(&mut into).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        assert_eq!(told.try_iter().collect::<Vec<_>>(), [1, 2, 3]);
    }
}
