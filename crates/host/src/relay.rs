// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The way to the app's tools for an agent that starts its MCP servers itself: it starts this
//! program again, which carries the messages between the agent and a socket of the app. The app
//! takes only the program that its own agent started.

use std::ffi::OsStr;
use std::io::{BufRead as _, BufReader, Write};
use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use redshift_core::id::new_id;

use crate::leftovers;
use crate::macos::on_main;
use crate::macos::process::{own_program, peer};
use crate::macos::reading::Reading;
use crate::message::PROTOCOL;
use crate::process::Report;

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
}

/// Dropping it closes the door if nobody has come.
pub(crate) struct Attended {
    path: PathBuf,
    ended: Arc<AtomicBool>,
}

impl Door {
    pub(crate) fn open(path: PathBuf) -> std::io::Result<Self> {
        if let Some(folder) = path.parent() {
            std::fs::DirBuilder::new().mode(0o700).create(folder)?;
        }
        let listener = UnixListener::bind(&path)?;
        Ok(Self { listener, path })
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
            if peer.is_some_and(|peer| leftovers::is_child_running(peer, agent, own)) {
                return Some(stream);
            }
            eprintln!("redshift: refused a process that is not the agent's relay: {peer:?}");
        }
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
    for line in BufReader::new(Reading(stream))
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
        copy_lines(BufReader::new(Reading(from_app)), std::io::stdout());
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
        let door = Door::open(path.clone()).unwrap();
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
}
