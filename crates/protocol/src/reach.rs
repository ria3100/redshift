// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The way from a screen or a command to the host of the same data: where its socket is, whether it
//! is this program that listens there, and starting a host.

use std::ffi::OsString;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use redshift_os::group::{Signal, lead_session, tell};
use redshift_os::local::UnixStream;
use redshift_os::peer::{Token, has_argument, peer_user};
use redshift_os::process::{Started, info, own_user};
use redshift_os::sha256;

use crate::arguments::HOST_ARGUMENT;
use crate::marks::identity;
use crate::place;

/// The name of the socket.
pub const NAME: &str = "host.sock";

/// Characters of a hash that tells the folders of different data apart.
const HASH_LENGTH: usize = 16;

/// Of what a host starts: the hash of the host's data. Whatever that starts has it too, also in a
/// session of its own.
pub const MARK: &str = "REDSHIFT_HOST";

pub(crate) fn hash(data: &Path) -> String {
    let mut hash = sha256(data.as_os_str().as_encoded_bytes());
    hash.truncate(HASH_LENGTH);
    hash
}

/// The variable that the host of `data` has in its environment, and its value.
pub fn mark(data: &Path) -> (&'static str, String) {
    (MARK, hash(data))
}

/// Where the socket can be: with the data, or else in a temporary folder, as the path of a socket
/// has room for about 100 bytes.
pub fn places(data: &Path) -> [PathBuf; 2] {
    let folder = format!("redshift-host-{}", hash(data));
    [data.to_owned(), std::env::temp_dir().join(folder)].map(|folder| folder.join(NAME))
}

/// A host that this process is not.
#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    pid: i32,
    started: Started,
    program: PathBuf,
}

impl Peer {
    fn new(pid: i32) -> Option<Self> {
        let identity = identity(pid)?;
        Some(Self {
            pid,
            started: identity.started,
            program: identity.program?,
        })
    }

    /// Whether it still runs; another process with its ID is not taken for it.
    #[must_use]
    pub fn is_running(&self) -> bool {
        info(self.pid).is_some_and(|info| info.started == self.started)
    }

    #[must_use]
    pub fn pid(&self) -> i32 {
        self.pid
    }

    #[must_use]
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Has it end its work and itself, if it is still the same.
    pub fn end(&self) {
        self.tell(Signal::End);
    }

    /// Ends it at once, if it is still the same. Returns whether it was.
    pub fn kill(&self) -> bool {
        self.tell(Signal::Kill)
    }

    fn tell(&self, signal: Signal) -> bool {
        Self::new(self.pid).as_ref() == Some(self) && tell(self.pid, signal)
    }
}

/// Why there is no connection.
#[derive(Debug)]
pub enum Refusal {
    NoHost(Error),
    /// Something that is not of this program. It is told if it is a host all the same, of another
    /// build.
    Stranger(Option<Peer>),
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        Self::NoHost(error)
    }
}

/// A connection with the host.
pub struct Reached {
    pub stream: UnixStream,
    pub host: Peer,
    token: Token,
}

impl Reached {
    /// Whether what came is from the host. It may have ended since.
    pub fn trusts(&self) -> impl Fn(&UnixStream) -> bool + Send + use<> {
        let token = self.token;
        move |stream| Token::of(stream).is_none_or(|now| now == token)
    }
}

/// Connects a screen to the host of the same data.
///
/// # Errors
///
/// No host listens there, or something else does.
pub fn connect() -> std::result::Result<Reached, Refusal> {
    connect_to(&place::data())
}

/// The same for the host of `data`.
///
/// # Errors
///
/// As above.
pub fn connect_to(data: &Path) -> std::result::Result<Reached, Refusal> {
    let mut last = Error::from(ErrorKind::NotFound);
    for path in places(data) {
        match UnixStream::connect(path) {
            Ok(stream) => {
                // It may have ended right after that.
                let Some(token) = Token::of(&stream) else {
                    continue;
                };
                let host = Peer::new(token.pid());
                if !is_own(&stream, token) {
                    let is_host = is_own_user(&stream)
                        && has_argument(token.pid(), &[HOST_ARGUMENT]) == Some(true);
                    return Err(Refusal::Stranger(host.filter(|_| is_host)));
                }
                if let Some(host) = host {
                    return Ok(Reached {
                        stream,
                        host,
                        token,
                    });
                }
            }
            Err(error) => last = error,
        }
    }
    Err(last.into())
}

/// Whether the process at the other end is of this user and runs this program.
pub fn is_own(stream: &UnixStream, token: Token) -> bool {
    is_own_user(stream) && token.is_same_program()
}

fn is_own_user(stream: &UnixStream) -> bool {
    peer_user(stream) == Some(own_user())
}

/// Starts the host apart from this process, so that it does not end with it. `arguments` are such as
/// the languages.
///
/// # Errors
///
/// It cannot be started.
pub fn launch(arguments: impl IntoIterator<Item = OsString>) -> std::io::Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg(HOST_ARGUMENT)
        .args(arguments)
        .env_remove(MARK)
        .envs(place::environment())
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    lead_session(&mut command).spawn()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another build of the app looks for the host there too.
    #[test]
    fn the_socket_and_the_variable_keep_their_names() {
        let data = Path::new("/a/data");
        assert_eq!(mark(data), ("REDSHIFT_HOST", "23ab06b272099638".to_owned()));
        let [with_data, apart] = places(data);
        assert_eq!(with_data, Path::new("/a/data/host.sock"));
        let folder = std::env::temp_dir().join("redshift-host-23ab06b272099638");
        assert_eq!(apart, folder.join("host.sock"));
    }
}
