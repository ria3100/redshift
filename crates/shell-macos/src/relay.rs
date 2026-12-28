// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The way to the app's tools for an agent that starts its MCP servers itself: it starts this
//! program again, which carries the messages between the agent and a socket of the app. The app
//! takes only the program that its own agent started.

use std::io::{BufRead as _, BufReader, Write};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use redshift_core::id::new_id;

use crate::cocoa::on_main;
use crate::leftovers;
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
                let own = std::env::current_exe().and_then(|path| path.canonicalize());
                let Some(stream) = own.ok().and_then(|own| self.admit(agent, &own, &ended)) else {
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
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
        let send = report.clone();
        on_main(move || send(Report::Relayed(line)));
    }
}

/// The process at the other end.
pub(crate) fn peer(stream: &UnixStream) -> Option<i32> {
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

/// What this program does as a relay, until the agent or the app lets go of it. Nothing of the app
/// is touched.
pub(crate) fn carry(socket: &Path) {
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
        copy_lines(BufReader::new(from_app), std::io::stdout());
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
