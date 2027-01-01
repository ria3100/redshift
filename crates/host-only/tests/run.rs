// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Runs the program as a host, with a temporary profile. No program of the user may run: the login
//! shell, `claude`, `agy` and `gh` are stand-ins, and macOS lets the host start nothing else.

use std::fs;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

const PROGRAM: &str = env!("CARGO_BIN_EXE_redshift-host");
/// A Mac that is busy takes long.
const PATIENCE: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(100);
/// What the stand-ins are run with, besides the program itself. `/bin/sh` runs `/bin/bash`.
const TOOLS: [&str; 3] = ["/bin/sh", "/bin/bash", "/bin/sleep"];
/// Stays for long enough to be seen.
const STAND_IN: &str = "/bin/sleep 1\nexit 1";

const DONE: i32 = 0;
const MISUSED: i32 = 2;
const NOT_RUNNING: i32 = 3;

/// A folder with all that a host may read, write and run. It ends its host when it is dropped.
struct Place {
    folder: PathBuf,
    host: Option<Child>,
}

impl Place {
    fn new(name: &str) -> Self {
        // As macOS names it, for the rules of the sandbox.
        let temporary = std::env::temp_dir().canonicalize().expect("is there");
        // Short, as the path of the socket has little room.
        let folder = temporary.join(format!("rs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for inner in ["bin", "home", "tmp"] {
            fs::create_dir_all(folder.join(inner)).expect("can be made");
        }
        let place = Self { folder, host: None };
        let bin = place.folder.join("bin");
        place.stand_in("shell", &format!("printf %s '{}'", bin.display()));
        for name in ["claude", "agy", "gh"] {
            place.stand_in(name, STAND_IN);
        }
        fs::write(place.folder.join("rules"), place.rules()).expect("can be written");
        place
    }

    /// Notes that it was run, and with what.
    fn stand_in(&self, name: &str, script: &str) {
        let path = self.folder.join("bin").join(name);
        let ran = self.folder.join("ran");
        let script = format!(
            "#!/bin/sh\necho \"{name} $*\" >>'{ran}'\n{script}\n",
            ran = ran.display()
        );
        fs::write(&path, script).expect("can be written");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("can be set");
    }

    /// The stand-ins that were run, one on a line.
    fn ran(&self) -> String {
        fs::read_to_string(self.folder.join("ran")).unwrap_or_default()
    }

    /// The last rule that fits counts.
    fn rules(&self) -> String {
        let folder = self.folder.display();
        let tools = TOOLS.map(|tool| format!("(literal \"{tool}\")")).join(" ");
        let home = std::env::home_dir().expect("the user has one");
        let home = home.display();
        format!(
            "(version 1)\n\
             (allow default)\n\
             (deny process-exec*)\n\
             (allow process-exec* (literal \"{PROGRAM}\") (subpath \"{folder}/bin\") {tools})\n\
             (deny file-write* (subpath \"{home}\"))\n\
             (allow file-write* (subpath \"{folder}\"))\n"
        )
    }

    fn data(&self) -> PathBuf {
        self.folder.join("data")
    }

    /// `program` with nothing of this process's environment, and only what the rules allow.
    fn command(&self, program: &str, arguments: &[&str]) -> Command {
        let mut command = Command::new("/usr/bin/sandbox-exec");
        command
            .arg("-f")
            .arg(self.folder.join("rules"))
            .arg(program)
            .args(arguments)
            .current_dir(&self.folder)
            .env_clear()
            .env("HOME", self.folder.join("home"))
            .env("TMPDIR", self.folder.join("tmp"))
            .env("SHELL", self.folder.join("bin/shell"))
            // Without an answer of the shell this counts, before the usual folders.
            .env("PATH", self.folder.join("bin"))
            .env("REDSHIFT_TEMPORARY_PROFILE", self.data())
            .stdin(Stdio::null());
        command
    }

    fn output(&self, arguments: &[&str]) -> Output {
        let output = self.command(PROGRAM, arguments).output();
        output.expect("can be started")
    }

    fn start_host(&mut self) {
        let log = fs::File::create(self.folder.join("log")).expect("can be made");
        let host = self.command(PROGRAM, &["--host"]).stderr(log).spawn();
        self.host = Some(host.expect("can be started"));
    }

    fn host(&mut self) -> &mut Child {
        self.host.as_mut().expect("was started")
    }

    /// How the host ended.
    fn end_of_host(&mut self) -> ExitStatus {
        until("the host ends", || {
            self.host().try_wait().expect("is a child")
        })
    }

    fn log(&self) -> String {
        fs::read_to_string(self.folder.join("log")).unwrap_or_default()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(host) = &mut self.host
            && matches!(host.try_wait(), Ok(None))
        {
            let _ = host.kill();
            let _ = host.wait();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(start.elapsed() < PATIENCE, "not in time: {what}");
        std::thread::sleep(POLL);
    }
}

/// The command lines of all that `pid` started, and what that started.
fn below(pid: u32) -> Vec<String> {
    let output = Command::new("/bin/ps")
        .args(["-axww", "-o", "pid=,ppid=,stat=,args="])
        .output()
        .expect("is part of macOS");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let all: Vec<(u32, u32, &str, String)> = text
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let pid = words.next()?.parse().ok()?;
            let parent = words.next()?.parse().ok()?;
            let state = words.next()?;
            Some((pid, parent, state, words.collect::<Vec<_>>().join(" ")))
        })
        .collect();
    let mut found = vec![pid];
    let mut lines = Vec::new();
    let mut next = 0;
    while let Some(above) = found.get(next).copied() {
        next += 1;
        for (pid, _, state, line) in all.iter().filter(|(_, parent, ..)| *parent == above) {
            found.push(*pid);
            // One that ended has no command line any more.
            if !state.starts_with('Z') {
                lines.push(line.clone());
            }
        }
    }
    lines
}

fn is_stand_in(line: &str, place: &Path) -> bool {
    let bin = place.join("bin");
    line == "/bin/sleep 1"
        || line.starts_with(&format!("/bin/sh {}/", bin.display()))
        // As it ends, `ps` has only the name.
        || ["(sh)", "(bash)", "(sleep)"].contains(&line)
        // Between being made and running something else.
        || line == format!("{PROGRAM} --host")
}

#[test]
fn it_runs_as_a_host_that_only_this_program_can_talk_to() {
    let mut place = Place::new("run");
    let folder = place.folder.clone();
    assert_eq!(
        place.output(&["host", "status"]).status.code(),
        Some(NOT_RUNNING)
    );
    place.start_host();
    let pid = place.host().id();

    let mut seen: Vec<String> = Vec::new();
    until("the host has looked for the agents", || {
        let lines = below(pid);
        for line in &lines {
            assert!(is_stand_in(line, &folder), "the host started {line}");
            if !seen.contains(line) {
                seen.push(line.clone());
            }
        }
        let ran = place.ran();
        let has = |name: &str| ran.lines().any(|line| line.starts_with(name));
        (has("shell ") && has("claude ") && has("agy ") && lines.is_empty()).then_some(())
    });
    println!(
        "below the host:\n{}\n\nran:\n{}",
        seen.join("\n"),
        place.ran()
    );

    let status = until("the host answers", || {
        let output = place.output(&["host", "status", "--json"]);
        match output.status.code() {
            Some(DONE) => Some(String::from_utf8_lossy(&output.stdout).into_owned()),
            Some(NOT_RUNNING) => None,
            other => panic!(
                "{other:?}: {}\n{}",
                String::from_utf8_lossy(&output.stderr),
                place.log()
            ),
        }
    });
    assert!(status.contains(r#""isRunning":true"#), "{status}");
    assert!(status.contains(r#""isOtherBuild":false"#), "{status}");

    // This test is of the same user, but another program.
    let mut stranger = UnixStream::connect(place.data().join("host.sock")).unwrap();
    // This fails if the host has already hung up, and then nothing has to be waited for.
    let _ = stranger.set_read_timeout(Some(PATIENCE));
    let heard = stranger.read(&mut [0]).unwrap();
    assert_eq!(heard, 0, "the host greets a stranger");
    assert!(place.log().contains("refused the host"), "{}", place.log());

    let logs = fs::read_dir(place.data().join("logs")).expect("it notes what it does");
    let notes: Vec<_> = logs.map(|file| file.unwrap().path()).collect();
    let [notes] = &notes[..] else {
        panic!("{notes:?}");
    };
    let notes = fs::read_to_string(notes).unwrap();
    assert!(notes.contains(" began version="), "{notes}");
    assert!(!notes.contains('/'), "{notes}");

    let stopped = place.output(&["host", "stop"]);
    assert_eq!(stopped.status.code(), Some(DONE), "{stopped:?}");
    assert_eq!(place.end_of_host().code(), Some(DONE));
    // All had ended, so the system does that.
    assert!(!place.log().contains("the lock"), "{}", place.log());
    assert_eq!(
        place.output(&["host", "status"]).status.code(),
        Some(NOT_RUNNING)
    );
}

#[test]
fn without_a_command_it_says_how_to_use_it() {
    let place = Place::new("none");
    for arguments in [&[][..], &["--window"][..]] {
        let output = place.output(arguments);
        assert_eq!(output.status.code(), Some(MISUSED));
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("status [--json]"), "{said}");
    }
}

/// What the other tests rely on, so that nothing of the user runs.
#[test]
fn the_rules_let_only_stand_ins_run() {
    let place = Place::new("rules");
    let runs = |program: &str| {
        let output = place.command(program, &[]).output().unwrap();
        output.status.code() == Some(1)
    };
    let bin = place.folder.join("bin");
    assert!(runs(&bin.join("claude").display().to_string()));
    let refused = place.command("/usr/bin/true", &[]).status().unwrap();
    assert!(!refused.success());
    // Nor from below a stand-in.
    place.stand_in("nested", "/usr/bin/true && exit 0\nexit 1");
    assert!(runs(&bin.join("nested").display().to_string()));
}
