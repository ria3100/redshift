// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reads from a socket.

use std::borrow::Borrow;
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::AsRawFd as _;
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// Waits with `poll` for something to read. A `recv` that waits by itself is sometimes not woken
/// when the other side shuts the connection down right after it sent something (macOS 26.7).
pub(crate) struct Reading<S>(pub(crate) S);

impl<S: Borrow<UnixStream>> Read for Reading<S> {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        let mut stream = self.0.borrow();
        wait(stream, stream.read_timeout()?)?;
        stream.read(into)
    }
}

/// Without `patience`, for as long as it takes.
fn wait(stream: &UnixStream, patience: Option<Duration>) -> Result<()> {
    let mut asked = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let patience = patience.map_or(-1, |it| {
        libc::c_int::try_from(it.as_millis()).unwrap_or(libc::c_int::MAX)
    });
    loop {
        // SAFETY: One entry is passed, and the socket is open.
        match unsafe { libc::poll(&raw mut asked, 1, patience) } {
            0 => return Err(ErrorKind::WouldBlock.into()),
            1.. => return Ok(()),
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
