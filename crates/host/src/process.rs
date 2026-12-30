// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Agent processes and their I/O. Starting one (which asks the login shell for its PATH) and
//! reading its output run on a thread of its own; lines are handed over on the main thread.

use std::io::{BufRead as _, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use redshift_agent::Program;

use crate::gate::Guard;
use crate::login_path::login_path;
use crate::macos::on_main;
use crate::relay::Door;

/// Bytes at the end of the error output shown when a program fails.
const ERROR_TAIL: usize = 1000;

/// What a process reports, on the main thread.
pub(crate) enum Report {
    Started(ChildStdin),
    Line(String),
    /// The agent's way to the app's tools is there.
    Relay(UnixStream),
    /// What it says to them.
    Relayed(String),
    /// An answer is due that the connection awaits.
    Overdue(u64),
    /// Its program was not found.
    Missing,
    /// It ended; why, as far as is known.
    Exited(String),
    /// It could not be started, for this reason.
    Unstarted(String),
}

pub(crate) struct Spawn {
    pub(crate) session: String,
    pub(crate) program: Program,
    pub(crate) arguments: Vec<String>,
    pub(crate) folder: PathBuf,
    pub(crate) log: PathBuf,
    /// Where the agent finds the app's tools, if it does not over its connection.
    pub(crate) door: Option<Door>,
    /// Hears which process may ask about edits.
    pub(crate) guard: Option<Guard>,
}

#[derive(Default)]
struct Shared {
    child: Option<Child>,
    stopped: bool,
}

/// A process, from before it starts. Dropping it stops the process.
pub(crate) struct Process {
    /// To the thread that writes: a large line would keep the caller waiting.
    lines: Option<Sender<String>>,
    /// Lines written before it started.
    waiting: Vec<String>,
    /// To its relay.
    relay: Option<Sender<String>>,
    shared: Arc<Mutex<Shared>>,
    thread: Option<JoinHandle<()>>,
}

impl Process {
    /// `report` runs on the main thread.
    pub(crate) fn spawn(
        mut spawn: Spawn,
        report: impl Fn(Report) + Clone + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let theirs = shared.clone();
        let thread = std::thread::Builder::new()
            .name("agent-process".into())
            .spawn(move || {
                let end = run(&mut spawn, &theirs, &report);
                on_main(move || report(end));
            })?;
        Ok(Self {
            lines: None,
            waiting: Vec::new(),
            relay: None,
            shared,
            thread: Some(thread),
        })
    }

    /// Stops the process. The thread ends when it is gone.
    pub(crate) fn end(mut self) -> Option<JoinHandle<()>> {
        self.thread.take()
    }

    pub(crate) fn started(&mut self, stdin: ChildStdin) {
        self.lines = Some(writer(stdin));
        let waiting = std::mem::take(&mut self.waiting);
        self.write(waiting);
    }

    pub(crate) fn relays(&mut self, stream: UnixStream) {
        self.relay = Some(writer(stream));
    }

    pub(crate) fn write_to_relay(&mut self, lines: Vec<String>) {
        if let Some(relay) = &self.relay {
            for line in lines {
                let _ = relay.send(line);
            }
        }
    }

    pub(crate) fn write(&mut self, lines: impl IntoIterator<Item = String>) {
        match &self.lines {
            Some(sender) => {
                for line in lines {
                    let _ = sender.send(line);
                }
            }
            None => self.waiting.extend(lines),
        }
    }
}

/// Writes lines on a thread of its own until the other end is gone, which is reported on its own.
fn writer(mut to: impl Write + Send + 'static) -> Sender<String> {
    let (lines, received) = channel::<String>();
    let writer = std::thread::Builder::new()
        .name("agent-input".into())
        .spawn(move || {
            for line in received {
                if writeln!(to, "{line}").and_then(|()| to.flush()).is_err() {
                    break;
                }
            }
        });
    if let Err(error) = writer {
        eprintln!("redshift: could not start a thread: {error}");
    }
    lines
}

impl Drop for Process {
    fn drop(&mut self) {
        let mut shared = lock(&self.shared);
        shared.stopped = true;
        if let Some(child) = &shared.child {
            terminate(child);
        }
    }
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks a process that has not been waited for to end, so it can end what it started.
fn terminate(child: &Child) {
    if let Ok(pid) = libc::pid_t::try_from(child.id()) {
        // SAFETY: A plain system call. The child was not waited for, so its ID is still its own.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
}

/// Runs the process to its end and returns how it ended.
fn run(
    spawn: &mut Spawn,
    shared: &Mutex<Shared>,
    report: &(impl Fn(Report) + Clone + Send + 'static),
) -> Report {
    crate::leftovers::wait();
    if !spawn.folder.is_dir() {
        return Report::Unstarted(tr!(
            "agent-no-folder",
            folder = spawn.folder.display().to_string()
        ));
    }
    let Some(mut command) = command_of(&spawn.program) else {
        return Report::Missing;
    };
    let stderr = std::fs::File::create(&spawn.log).map_or_else(|_| Stdio::null(), Stdio::from);
    command
        .args(&spawn.arguments)
        .current_dir(&spawn.folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return Report::Unstarted(error.to_string()),
    };
    let kept = crate::leftovers::keep(&spawn.session, child.id());
    let agent = child.id();
    if let Some(guard) = &spawn.guard {
        guard.admit(agent);
    }
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    {
        let mut shared = lock(shared);
        if shared.stopped {
            terminate(&child);
        }
        shared.child = Some(child);
    }
    let door = spawn.door.take();
    let attended = door.map(|door| door.attend(agent, report.clone()));
    let _attended = attended.and_then(|attended| {
        let failed = |error| eprintln!("redshift: could not wait for the agent's relay: {error}");
        attended.map_err(failed).ok()
    });
    if let (Some(stdin), Some(stdout)) = (stdin, stdout) {
        let send = report.clone();
        on_main(move || send(Report::Started(stdin)));
        for (index, line) in BufReader::new(stdout).lines().enumerate() {
            let Ok(line) = line else { break };
            if let Some(kept) = kept.as_ref().filter(|_| index == 0) {
                kept.update();
            }
            let send = report.clone();
            on_main(move || send(Report::Line(line)));
        }
    }
    let child = lock(shared).child.take();
    let status = child.and_then(|mut child| child.wait().ok());
    drop(kept);
    let errors = error_tail(&spawn.log);
    Report::Exited(if errors.is_empty() {
        status.map_or_else(String::new, |status| status.to_string())
    } else {
        errors
    })
}

pub(crate) fn error_tail(log: &Path) -> String {
    tail_of(&std::fs::read(log).unwrap_or_default())
}

/// The part of an error output that is shown.
pub(crate) fn tail_of(bytes: &[u8]) -> String {
    let tail = &bytes[bytes.len().saturating_sub(ERROR_TAIL)..];
    String::from_utf8_lossy(tail).trim().to_owned()
}

/// An agent's program with the environment it gets. `None` if it is not installed.
pub(crate) fn command_of(program: &Program) -> Option<Command> {
    let mut command = Command::new(find_program(program.name, program.folders)?);
    for name in program.unset {
        command.env_remove(name);
    }
    command.envs(program.set.iter().copied());
    command.env("PATH", login_path());
    Some(command)
}

/// Searches the login shell's PATH and common install locations, and `folders` in the user's.
pub(crate) fn find_program(name: &str, folders: &[&str]) -> Option<PathBuf> {
    let home = crate::profile::home();
    std::env::split_paths(&login_path())
        .filter(|dir| dir.is_absolute())
        .chain([home.join(".local/bin")])
        .chain(folders.iter().map(|folder| home.join(folder)))
        .chain(["/opt/homebrew/bin".into(), "/usr/local/bin".into()])
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}
