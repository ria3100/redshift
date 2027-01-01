// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The way to the app's tools for an agent that starts its MCP servers itself: it starts this
//! program again, which carries the messages between the agent and a socket of the app. The app
//! takes only the program that its own agent started for that. A command of the agent can start it
//! too, and can find the socket, so where a process comes from does not tell the two apart. What
//! does is a token that the app gives the agent for the relay alone.

use std::ffi::OsStr;
use std::io::{BufRead as _, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use redshift_agent::RELAY_TOKEN;
use redshift_core::id::new_id;
use redshift_core::log;
use redshift_os::files::make_folder;
use redshift_os::local::{UnixListener, UnixStream};
use redshift_os::on_main;
use redshift_os::peer::{has_argument, peer};
use redshift_os::process::own_program;
use redshift_os::wait::Reading;

use crate::leftovers;
use crate::process::Report;
use redshift_protocol::message::PROTOCOL;

/// Characters of an ID in the folder's name: a socket's path has room for about 100.
const NAME_LENGTH: usize = 12;

/// A temporary folder that does not exist yet.
pub(crate) fn new_folder() -> PathBuf {
    let id: String = new_id().chars().filter(|c| *c != '-').collect();
    let name = format!("redshift-{}", &id[..NAME_LENGTH.min(id.len())]);
    std::env::temp_dir().join(name)
}

/// Where a socket can be, in a folder of its own that does not exist yet.
pub(crate) fn place() -> PathBuf {
    new_folder().join("tools")
}

/// A socket that waits for the relay of one agent. It is gone once that has come.
pub(crate) struct Door {
    listener: UnixListener,
    path: PathBuf,
    /// The variable that the relay has, with its value.
    token: String,
}

/// Dropping it closes the door if nobody has come.
pub(crate) struct Attended {
    path: PathBuf,
    ended: Arc<AtomicBool>,
}

impl Door {
    pub(crate) fn open(path: PathBuf, token: &str) -> std::io::Result<Self> {
        if let Some(folder) = path.parent() {
            make_folder(folder)?;
        }
        let listener = UnixListener::bind(&path)?;
        Ok(Self {
            listener,
            path,
            token: format!("{RELAY_TOKEN}={token}"),
        })
    }

    /// Lets in the relay that the process `agent` starts, and reports what comes through it.
    pub(crate) fn attend(
        self,
        agent: u32,
        report: impl Fn(Report) + Clone + Send + 'static,
    ) -> std::io::Result<Attended> {
        let attended = Attended {
            path: self.path.clone(),
            ended: Arc::default(),
        };
        let ended = attended.ended.clone();
        std::thread::Builder::new()
            .name("agent-tools".into())
            .spawn(move || {
                let own = own_program().ok();
                let Some(stream) = own.and_then(|own| self.admit(agent, own, &ended)) else {
                    return;
                };
                carry_in(stream, &report);
            })?;
        Ok(attended)
    }

    fn admit(self, agent: u32, own: &Path, ended: &AtomicBool) -> Option<UnixStream> {
        loop {
            let (stream, _) = self.listener.accept().ok()?;
            if ended.load(Ordering::Acquire) {
                return None;
            }
            let peer = peer(&stream);
            if peer.is_some_and(|peer| self.is_relay(peer, agent, own)) {
                return Some(stream);
            }
            let who = format_args!("a process that is not the agent's relay: {peer:?}");
            log::refused("the door of the relay", None, who);
        }
    }

    /// An agent may be started by a program of its own, which stays between.
    fn is_relay(&self, pid: i32, agent: u32, own: &Path) -> bool {
        leftovers::is_running_below(pid, agent, own)
            && has_argument(pid, &[&self.token]) == Some(true)
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

impl Drop for Attended {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::Release);
        // Wakes the thread if it still waits.
        let _ = UnixStream::connect(&self.path);
    }
}

fn carry_in(stream: UnixStream, report: &(impl Fn(Report) + Clone + Send + 'static)) {
    let Ok(out) = stream.try_clone() else {
        return;
    };
    let send = report.clone();
    on_main(move || send(Report::Relay(out)));
    for line in BufReader::new(Reading::new(stream))
        .lines()
        .map_while(Result::ok)
    {
        let send = report.clone();
        on_main(move || send(Report::Relayed(line)));
    }
}

/// The program of the app can be replaced while the host runs. What that starts then is the new
/// one, and may not say the same.
pub(crate) fn check_protocol(theirs: Option<&OsStr>) -> std::io::Result<()> {
    if theirs.is_some_and(|theirs| *theirs == *PROTOCOL.to_string()) {
        Ok(())
    } else {
        Err(std::io::Error::other("the app is of another version"))
    }
}

/// What this program does as a relay, until the agent or the app lets go of it. Nothing of the app
/// is touched.
pub fn carry(socket: &Path, protocol: Option<&OsStr>) {
    if let Err(error) = check_protocol(protocol) {
        eprintln!("redshift: the relay cannot be used: {error}");
        return;
    }
    let Ok(app) = UnixStream::connect(socket) else {
        eprintln!("redshift: the app does not listen");
        return;
    };
    let Ok(from_app) = app.try_clone() else {
        return;
    };
    // The process ends with either side.
    let (ends, ended) = std::sync::mpsc::channel();
    let other = ends.clone();
    std::thread::spawn(move || {
        copy_lines(BufReader::new(Reading::new(from_app)), std::io::stdout());
        let _ = ends.send(());
    });
    std::thread::spawn(move || {
        copy_lines(BufReader::new(std::io::stdin()), app);
        let _ = other.send(());
    });
    let _ = ended.recv();
}

fn copy_lines(from: impl std::io::BufRead, mut to: impl Write) {
    for line in from.lines().map_while(Result::ok) {
        if writeln!(to, "{line}").and_then(|()| to.flush()).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_of_another_version_is_told_by_its_number() {
        let own = PROTOCOL.to_string();
        assert!(check_protocol(Some(own.as_ref())).is_ok());
        assert!(check_protocol(Some("0".as_ref())).is_err());
        assert!(check_protocol(None).is_err());
    }

    #[test]
    fn a_stranger_is_not_let_in() {
        let path = place();
        let door = Door::open(path.clone(), "secret").unwrap();
        let ended = Arc::new(AtomicBool::new(false));
        let theirs = ended.clone();
        let own = std::env::current_exe().unwrap().canonicalize().unwrap();
        // This process is not a child of itself.
        let waits = std::thread::spawn(move || {
            let agent = std::process::id();
            door.admit(agent, &own, &theirs).is_none()
        });
        let mut refused = BufReader::new(UnixStream::connect(&path).unwrap());
        let mut line = String::new();
        assert_eq!(refused.read_line(&mut line).unwrap(), 0, "it is closed");
        drop(Attended {
            path: path.clone(),
            ended,
        });
        assert!(waits.join().unwrap());
        assert!(!path.parent().unwrap().exists());
    }

    const SOCKET: &str = "REDSHIFT_TEST_SOCKET";

    /// Not a test: what `start` runs.
    #[test]
    fn as_a_relay() {
        if let Some(socket) = std::env::var_os(SOCKET) {
            carry(socket.as_ref(), Some(PROTOCOL.to_string().as_ref()));
        }
    }

    /// Has a shell run `script`, in which `"$@"` is this program as a relay.
    fn start(script: &str, socket: &Path, token: Option<&str>) -> std::process::Child {
        let mut shell = std::process::Command::new("/bin/sh");
        shell.args(["-c", script, "sh"]);
        shell.arg(std::env::current_exe().unwrap());
        shell.args(["--exact", "relay::tests::as_a_relay", "--nocapture"]);
        shell.env(SOCKET, socket);
        shell.envs(token.map(|token| (RELAY_TOKEN, token)));
        // It ends with its input.
        shell.stdin(std::process::Stdio::piped());
        shell.stdout(std::process::Stdio::null());
        shell.spawn().unwrap()
    }

    #[test]
    fn a_relay_that_a_command_starts_is_not_let_in() {
        /// The shell becomes the relay, as with a command that is the last one.
        const AT_ONCE: &str = r#"exec "$@""#;
        const BETWEEN: &str = r#""$@"; true"#;
        let own = std::env::current_exe().unwrap().canonicalize().unwrap();
        let path = place();
        let door = Door::open(path.clone(), "secret").unwrap();
        let ended = AtomicBool::new(false);
        let agent = std::process::id();
        std::thread::scope(|scope| {
            let let_in = scope.spawn(|| door.admit(agent, &own, &ended));
            for script in [AT_ONCE, BETWEEN] {
                for token in [None, Some("other"), Some("")] {
                    let mut command = start(script, &path, token);
                    // It ends as nobody listens to it.
                    command.wait().unwrap();
                    assert!(!let_in.is_finished(), "{script}: {token:?}");
                }
            }
            let mut relay = start(BETWEEN, &path, Some("secret"));
            assert!(let_in.join().unwrap().is_some());
            relay.wait().unwrap();
        });
        assert!(!path.exists(), "only one comes in");
    }

    #[test]
    fn the_token_is_of_no_use_elsewhere() {
        let own = std::env::current_exe().unwrap().canonicalize().unwrap();
        let door = Door::open(place(), "secret").unwrap();
        let other = Door::open(place(), "secret").unwrap();
        let mut relay = start(r#"exec "$@""#, &other.path, Some("secret"));
        let (stream, _) = other.listener.accept().unwrap();
        let pid = peer(&stream).unwrap();
        assert!(door.is_relay(pid, std::process::id(), &own));
        assert!(!door.is_relay(pid, relay.id(), &own), "of another agent");
        assert!(!door.is_relay(pid, std::process::id(), Path::new("/bin/sh")));
        drop(stream);
        relay.wait().unwrap();
    }
}
