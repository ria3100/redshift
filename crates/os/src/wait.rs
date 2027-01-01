// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Waits until there is something to read.

use std::borrow::Borrow;
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsFd, AsRawFd as _};
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub use crate::system::wait::Output;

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

#[cfg(test)]
mod tests {
    use std::process::{Child, ChildStdout, Command, Stdio};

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
