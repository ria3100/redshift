// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Agent processes and their I/O. Starting one (which asks the login shell for its PATH) and
//! reading its output run on a thread of its own; lines are handed over on the main thread.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use redshift_agent::claude;

use crate::cocoa::on_main;

/// Bytes at the end of the error output shown when a process fails.
const ERROR_TAIL: usize = 1000;

/// What a process reports, on the main thread.
pub(crate) enum Report {
    Started(ChildStdin),
    Line(String),
    /// It ended, or never started; why, as far as is known.
    Exited(String),
}

pub(crate) struct Spawn {
    pub(crate) args: Vec<String>,
    pub(crate) folder: PathBuf,
    pub(crate) log: PathBuf,
}

#[derive(Default)]
struct Shared {
    child: Option<Child>,
    stopped: bool,
}

/// A process, from before it starts. Dropping it stops the process.
pub(crate) struct Process {
    stdin: Option<ChildStdin>,
    /// Lines written before it started.
    waiting: Vec<String>,
    shared: Arc<Mutex<Shared>>,
}

impl Process {
    /// `report` runs on the main thread.
    pub(crate) fn spawn(
        spawn: Spawn,
        report: impl Fn(Report) + Clone + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let theirs = shared.clone();
        std::thread::Builder::new()
            .name("agent-process".into())
            .spawn(move || {
                let reason = run(&spawn, &theirs, &report);
                on_main(move || report(Report::Exited(reason)));
            })?;
        Ok(Self {
            stdin: None,
            waiting: Vec::new(),
            shared,
        })
    }

    pub(crate) fn started(&mut self, stdin: ChildStdin) {
        self.stdin = Some(stdin);
        let waiting = std::mem::take(&mut self.waiting);
        self.write(waiting);
    }

    pub(crate) fn write(&mut self, lines: impl IntoIterator<Item = String>) {
        match &mut self.stdin {
            Some(stdin) => {
                for line in lines {
                    // A failure means the process is gone, which is reported on its own.
                    let _ = writeln!(stdin, "{line}");
                }
                let _ = stdin.flush();
            }
            None => self.waiting.extend(lines),
        }
    }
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

/// Runs the process to its end and returns why it ended.
fn run(
    spawn: &Spawn,
    shared: &Mutex<Shared>,
    report: &(impl Fn(Report) + Clone + Send + 'static),
) -> String {
    if !spawn.folder.is_dir() {
        return tr!(
            "agent-no-folder",
            folder = spawn.folder.display().to_string()
        );
    }
    let Some(program) = find_program(claude::PROGRAM) else {
        return tr!("agent-not-found", program = claude::PROGRAM);
    };
    let stderr = std::fs::File::create(&spawn.log).map_or_else(|_| Stdio::null(), Stdio::from);
    let mut command = Command::new(program);
    command
        .args(&spawn.args)
        .current_dir(&spawn.folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr)
        // Not the ones of a Claude Code this app was started from.
        .env_remove("CLAUDECODE")
        .env_remove("CLAUDE_CODE_ENTRYPOINT");
    if let Some(path) = login_path() {
        command.env("PATH", path);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return error.to_string(),
    };
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    {
        let mut shared = lock(shared);
        if shared.stopped {
            terminate(&child);
        }
        shared.child = Some(child);
    }
    if let (Some(stdin), Some(stdout)) = (stdin, stdout) {
        let send = report.clone();
        on_main(move || send(Report::Started(stdin)));
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let send = report.clone();
            on_main(move || send(Report::Line(line)));
        }
    }
    let child = lock(shared).child.take();
    let status = child.and_then(|mut child| child.wait().ok());
    let errors = error_tail(&spawn.log);
    if errors.is_empty() {
        status.map_or_else(String::new, |status| status.to_string())
    } else {
        errors
    }
}

fn error_tail(log: &Path) -> String {
    let bytes = std::fs::read(log).unwrap_or_default();
    let tail = &bytes[bytes.len().saturating_sub(ERROR_TAIL)..];
    String::from_utf8_lossy(tail).trim().to_owned()
}

/// The login shell's PATH: an app opened from the Finder gets only the system's.
fn login_path() -> Option<String> {
    static PATH: OnceLock<Option<String>> = OnceLock::new();
    PATH.get_or_init(|| {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        let output = Command::new(shell)
            .args(["-l", "-c", "printf %s \"$PATH\""])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let path = String::from_utf8(output.stdout).ok()?;
        (!path.trim().is_empty()).then(|| path.trim().to_owned())
    })
    .clone()
}

/// Searches the login shell's PATH and common install locations.
fn find_program(name: &str) -> Option<PathBuf> {
    let home = crate::profile::home();
    let path = login_path()
        .or_else(|| std::env::var("PATH").ok())
        .unwrap_or_default();
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .chain([
            home.join(".local/bin"),
            home.join(".claude/local"),
            "/opt/homebrew/bin".into(),
            "/usr/local/bin".into(),
        ])
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}
