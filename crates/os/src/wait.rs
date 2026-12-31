// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Waits until there is something to read.

use std::borrow::Borrow;
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsFd, AsRawFd as _};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// Waits with `poll` for something to read. A `recv` that waits by itself is sometimes not woken
/// when the other side shuts the connection down right after it sent something (macOS 26.7).
pub struct Reading<S>(pub S);

impl<S: Borrow<UnixStream>> Read for Reading<S> {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        let mut stream = self.0.borrow();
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
    use std::io::Write as _;

    use super::*;

    #[test]
    fn it_waits_no_longer_than_the_socket_allows() {
        let (mut one, other) = UnixStream::pair().unwrap();
        other
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut reading = Reading(other);
        let mut into = [0; 4];
        let error = reading.read(&mut into).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        one.write_all(b"ab").unwrap();
        assert_eq!(reading.read(&mut into).unwrap(), 2);
        drop(one);
        assert_eq!(reading.read(&mut into).unwrap(), 0);
    }
}
