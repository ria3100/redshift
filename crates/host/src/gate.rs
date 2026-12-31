// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where an agent asks before each edit whether it can, if it does that with a program: it runs
//! this one again, which asks at a socket of the app. The app answers only the program that its own
//! agent started, and on a thread of its own, so a busy app does not hold up the answer. Whatever
//! goes wrong is a refusal.
//!
//! The agent is given a folder with the file that has it ask, and nothing else is there. The file
//! is written for each start, with the place that the program has then, and cannot be written to.
//! An agent that runs commands could still change that, as it could change the files themselves.

use std::ffi::OsStr;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use redshift_agent::{Edits, Gate};

use crate::leftovers;
use crate::macos::code::Token;
use crate::macos::process::own_program;
use crate::macos::process::peer;
use crate::macos::reading::Reading;
use crate::relay::{check_protocol, new_folder};

/// For either side to say its part.
const PATIENCE: Duration = Duration::from_secs(5);

const SOCKET: &str = "edits";
const FILES: &str = "hooks";

/// Where a gate can be, and the folder with its file.
pub(crate) fn place() -> (PathBuf, PathBuf) {
    let folder = new_folder();
    (folder.join(SOCKET), folder.join(FILES))
}

struct State {
    /// The agent's process, once it runs.
    agent: AtomicU32,
    refuses: AtomicBool,
    ended: AtomicBool,
}

/// The gate of one agent. It is gone when this is dropped.
pub(crate) struct Attended {
    state: Arc<State>,
    socket: PathBuf,
    files: PathBuf,
    file: &'static str,
}

/// Tells the gate whom to answer.
pub(crate) struct Guard(Arc<State>);

impl Guard {
    pub(crate) fn admit(&self, agent: u32) {
        self.0.agent.store(agent, Ordering::Release);
    }
}

impl Attended {
    pub(crate) fn open(socket: PathBuf, files: PathBuf, gate: Gate) -> std::io::Result<Self> {
        let attended = Self {
            state: Arc::new(State {
                agent: AtomicU32::new(0),
                refuses: AtomicBool::new(false),
                ended: AtomicBool::new(false),
            }),
            socket,
            files,
            file: gate.file,
        };
        if let Some(folder) = attended.socket.parent() {
            std::fs::DirBuilder::new().mode(0o700).create(folder)?;
        }
        attended.write(&gate.text)?;
        let listener = UnixListener::bind(&attended.socket)?;
        let own = own_program()?;
        let state = attended.state.clone();
        std::thread::Builder::new()
            .name("agent-edits".into())
            .spawn(move || attend(&listener, &state, own, &gate))?;
        Ok(attended)
    }

    /// Writes the file so that neither it nor the folders are open to changes.
    fn write(&self, text: &str) -> std::io::Result<()> {
        let path = self.files.join(self.file);
        if let Some(folder) = path.parent() {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true).mode(0o700).create(folder)?;
        }
        let mut options = std::fs::OpenOptions::new();
        let mut file = options
            .write(true)
            .create_new(true)
            .mode(0o400)
            .open(&path)?;
        file.write_all(text.as_bytes())?;
        self.set_folders(0o500)
    }

    fn set_folders(&self, mode: u32) -> std::io::Result<()> {
        let path = self.files.join(self.file);
        let folders = path.ancestors().skip(1);
        let folders = folders.take_while(|folder| folder.starts_with(&self.files));
        // From the outside in, as one that is closed cannot be opened from within.
        for folder in folders.collect::<Vec<_>>().into_iter().rev() {
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode))?;
        }
        Ok(())
    }

    pub(crate) fn guard(&self) -> Guard {
        Guard(self.state.clone())
    }

    pub(crate) fn set(&self, edits: Edits) {
        let refuses = edits == Edits::Refused;
        self.state.refuses.store(refuses, Ordering::Release);
    }
}

impl Drop for Attended {
    fn drop(&mut self) {
        self.state.ended.store(true, Ordering::Release);
        // Wakes the thread.
        let _ = UnixStream::connect(&self.socket);
        let _ = std::fs::remove_file(&self.socket);
        let _ = self.set_folders(0o700);
        let _ = std::fs::remove_dir_all(&self.files);
        if let Some(folder) = self.socket.parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

fn attend(listener: &UnixListener, state: &State, own: &Path, gate: &Gate) {
    for stream in listener.incoming() {
        if state.ended.load(Ordering::Acquire) {
            return;
        }
        let Ok(stream) = stream else { continue };
        let agent = state.agent.load(Ordering::Acquire);
        let peer = peer(&stream);
        if !peer.is_some_and(|peer| leftovers::is_running_below(peer, agent, own)) {
            eprintln!("redshift: refused a process that does not ask for the agent: {peer:?}");
            continue;
        }
        let _ = reply(&stream, || {
            if state.refuses.load(Ordering::Acquire) {
                &gate.refuses
            } else {
                &gate.allows
            }
        });
    }
}

/// Answers once it is asked: the other end first looks who is here, which it can only while this
/// one is open.
fn reply<'a>(mut stream: &UnixStream, answer: impl FnOnce() -> &'a str) -> std::io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut question = String::new();
    BufReader::new(Reading(stream)).read_line(&mut question)?;
    writeln!(stream, "{}", answer())
}

/// What this program does for the agent: it says the app's answer. Without one it says nothing and
/// returns `false`.
pub fn ask(socket: &Path, protocol: Option<&OsStr>) -> bool {
    match check_protocol(protocol).and_then(|()| answer(socket)) {
        Ok(answer) => std::io::stdout().write_all(answer.as_bytes()).is_ok(),
        Err(error) => {
            eprintln!("redshift: the app did not answer: {error}");
            false
        }
    }
}

/// A whole line.
fn answer(socket: &Path) -> std::io::Result<String> {
    let mut stream = UnixStream::connect(socket)?;
    let own = own_program()?;
    // The app may have been replaced since the host was started: then its program is elsewhere.
    let is_app = peer(&stream).is_some_and(|peer| leftovers::is_program(peer, own))
        || Token::of(&stream).is_some_and(Token::is_same_program);
    if !is_app {
        return Err(std::io::Error::other("it is not the app"));
    }
    stream.set_read_timeout(Some(PATIENCE))?;
    writeln!(stream)?;
    let mut answer = String::new();
    BufReader::new(Reading(stream)).read_line(&mut answer)?;
    if answer.ends_with('\n') {
        Ok(answer)
    } else {
        Err(std::io::ErrorKind::UnexpectedEof.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_agent_gets_an_answer() {
        let (socket, files) = place();
        let gate = Gate {
            file: ".agents/hooks.json",
            text: "{}".into(),
            allows: "yes".into(),
            refuses: "no".into(),
        };
        let attended = Attended::open(socket.clone(), files.clone(), gate).unwrap();
        let file = files.join(".agents/hooks.json");
        assert!(std::fs::write(&file, "x").is_err());
        assert!(std::fs::write(files.join("other"), "x").is_err());
        assert!(answer(&socket).is_err(), "no agent runs yet");
        let guard = attended.guard();
        guard.admit(std::process::id());
        assert!(answer(&socket).is_err(), "it is not below itself");
        guard.admit(std::os::unix::process::parent_id());
        for _ in 0..50 {
            assert_eq!(answer(&socket).unwrap(), "yes\n");
        }
        attended.set(Edits::Refused);
        assert_eq!(answer(&socket).unwrap(), "no\n");
        drop(attended);
        assert!(!socket.parent().unwrap().exists());
    }
}
