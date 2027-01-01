// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Agent processes and their I/O. Starting one (which asks the login shell for its PATH) and
//! reading its output run on a thread of its own; lines are handed over on the main thread.

use std::io::{BufRead as _, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use redshift_agent::Program;
use redshift_core::log;
use redshift_os::group::{Member, Pack, Signal, tell_child, wait_for_end};
use redshift_os::local::UnixStream;
use redshift_os::on_main;
use redshift_os::shell::{INSTALLED, own_programs};
use redshift_os::wait::Output;

use crate::error_log::ErrorLog;
use crate::gate::Guard;
use crate::leftovers::{Brood, Kept, LONGEST_END};
use crate::login_path::login_path;
use crate::operation::give_port;
use crate::relay::Door;
use crate::sudden::Programs;

/// Bytes at the end of the error output shown when a program fails.
const ERROR_TAIL: usize = 1000;
/// For the looks at the processes that end, which take longer on a busy Mac.
const SLACK: Duration = Duration::from_secs(3);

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
    /// The first of the session's ports.
    pub(crate) port: Option<u16>,
    pub(crate) log: PathBuf,
    /// Ends what has to be gone before it begins.
    pub(crate) after: Option<JoinHandle<()>>,
    /// Where the agent finds the app's tools, if it does not over its connection.
    pub(crate) door: Option<Door>,
    /// Hears which process may ask about edits.
    pub(crate) guard: Option<Guard>,
}

#[derive(Default)]
struct Shared {
    child: Option<Child>,
    /// Keeps it on record until what it ran is ended too.
    kept: Option<Arc<Kept>>,
    programs: Programs,
    /// Once it has ended.
    left: Option<Left>,
    stopped: bool,
}

/// How many processes are being ended.
static ENDING: Mutex<usize> = Mutex::new(0);
static ENDED: Condvar = Condvar::new();

/// A process that is being ended.
struct Ending;

impl Ending {
    fn new() -> Self {
        *ENDING.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Self
    }

    /// Runs `end` on a thread of its own. `None` if there cannot be one.
    fn begin(end: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
        let ending = Self::new();
        std::thread::Builder::new()
            .name("agent-end".into())
            .spawn(move || {
                let _ending = ending;
                end();
            })
            .inspect_err(|error| eprintln!("redshift: could not start a thread: {error}"))
            .ok()
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        *ENDING.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        ENDED.notify_all();
    }
}

/// Waits for the processes that are being ended, but not for good: the system may not answer when
/// one is looked at. Those that are left stay on record for the next launch.
pub(crate) fn settle() {
    settle_within(LONGEST_END + SLACK);
}

fn settle_within(limit: Duration) {
    let ending = ENDING.lock().unwrap_or_else(PoisonError::into_inner);
    let (ending, waited) = ENDED
        .wait_timeout_while(ending, limit, |ending| *ending > 0)
        .unwrap_or_else(PoisonError::into_inner);
    if waited.timed_out() {
        eprintln!("redshift: {ending} processes did not end in time");
    }
}

/// Tells it to end, so it can end what it started, and kills it if it does not. What it leaves is
/// ended after it.
fn end_child(child: &Child, kept: Option<Arc<Kept>>) -> Option<JoinHandle<()>> {
    let agent = i32::try_from(child.id()).ok().and_then(Member::find);
    let brood = agent.map(Brood::of);
    tell_child(child, Signal::End);
    brood.and_then(|brood| {
        Ending::begin(move || {
            let _kept = kept;
            brood.outlast();
        })
    })
}

/// What a process has left that ended without being told to.
struct Left {
    programs: Vec<Member>,
    _kept: Option<Arc<Kept>>,
    _ending: Ending,
}

fn end_left(shared: &Mutex<Shared>) {
    let left = lock(shared).left.take();
    if let Some(left) = left {
        crate::leftovers::end_left(left.programs.clone());
    }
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
    /// It was told to end.
    is_ending: bool,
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
                end_left(&theirs);
            })?;
        Ok(Self {
            lines: None,
            waiting: Vec::new(),
            relay: None,
            shared,
            thread: Some(thread),
            is_ending: false,
        })
    }

    /// Lets the process end, and then what it leaves, as dropping it does. The thread ends when both
    /// are gone. One that did not begin yet never does.
    pub(crate) fn end(mut self) -> Option<JoinHandle<()>> {
        self.let_go().or_else(|| self.thread.take())
    }

    fn let_go(&mut self) -> Option<JoinHandle<()>> {
        let mut shared = lock(&self.shared);
        shared.stopped = true;
        let child = shared.child.as_ref().filter(|_| !self.is_ending)?;
        self.is_ending = true;
        end_child(child, shared.kept.clone())
    }

    /// Stops the process and all that it started, and kills those that do not listen. The thread ends
    /// when none is left. One that did not begin yet never does.
    pub(crate) fn force_end(mut self) -> Option<JoinHandle<()>> {
        let ends = self.end_all();
        self.is_ending = ends.is_some();
        ends.or_else(|| self.thread.take())
    }

    fn end_all(&self) -> Option<JoinHandle<()>> {
        let shared = lock(&self.shared);
        let pid = shared.child.as_ref().map(Child::id)?;
        let kept = shared.kept.clone();
        drop(shared);
        let agent = Member::find(i32::try_from(pid).ok()?)?;
        let mut packs = [(Pack::found(None, vec![agent]), Signal::End)];
        // While it is there to tell what it started.
        packs[0].0.gather();
        Ending::begin(move || {
            let _kept = kept;
            crate::leftovers::end_packs(&mut packs);
        })
    }

    /// What it runs is known while it works, to be ended if the process ends by itself.
    pub(crate) fn set_working(&self, works: bool) {
        lock(&self.shared).programs.set_working(works);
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
        // Also if it never began, or ended before that was heard.
        self.set_working(false);
        self.let_go();
    }
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs the process to its end and returns how it ended.
fn run(
    spawn: &mut Spawn,
    shared: &Mutex<Shared>,
    report: &(impl Fn(Report) + Clone + Send + 'static),
) -> Report {
    crate::leftovers::wait();
    if let Some(before) = spawn.after.take() {
        let _ = before.join();
    }
    if lock(shared).stopped {
        return Report::Exited(String::new());
    }
    if !spawn.folder.is_dir() {
        return Report::Unstarted(tr!(
            "agent-no-folder",
            folder = spawn.folder.display().to_string()
        ));
    }
    let Some(mut command) = command_of(&spawn.program) else {
        return Report::Missing;
    };
    let errors = ErrorLog::create(&spawn.log).ok();
    let stderr = errors.as_ref().and_then(|errors| errors.output().ok());
    command
        .args(&spawn.arguments)
        .current_dir(&spawn.folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr.unwrap_or_else(Stdio::null));
    give_port(&mut command, spawn.port);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return Report::Unstarted(error.to_string()),
    };
    let began = Instant::now();
    let kept = crate::leftovers::keep(&spawn.session, child.id()).map(Arc::new);
    let agent = child.id();
    if let Some(guard) = &spawn.guard {
        guard.admit(agent);
    }
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    {
        let mut shared = lock(shared);
        if shared.stopped {
            end_child(&child, kept.clone());
        }
        let agent = Member::find(agent.cast_signed());
        shared.programs.begin(agent);
        shared.child = Some(child);
        shared.kept.clone_from(&kept);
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
        for (index, line) in lines_of(stdout, agent).enumerate() {
            let Ok(line) = line else { break };
            if let Some(kept) = kept.as_ref().filter(|_| index == 0) {
                kept.update();
            }
            let send = report.clone();
            on_main(move || send(Report::Line(line)));
        }
    }
    let status = wait(shared, agent);
    log::note(log::Entry::AgentEnded {
        session: log::Tag::of(&spawn.session),
        agent: spawn.program.name,
        exit: status.into(),
        after: began.elapsed(),
        is_asked: lock(shared).stopped,
    });
    drop(kept);
    let errors = errors.map_or_else(String::new, ErrorLog::finish);
    Report::Exited(if errors.is_empty() {
        status.map_or_else(String::new, |status| status.to_string())
    } else {
        errors
    })
}

/// What it writes until it ends, whoever else has its output.
fn lines_of(stdout: ChildStdout, pid: u32) -> Box<dyn Iterator<Item = std::io::Result<String>>> {
    match Output::new(&stdout, pid.cast_signed()) {
        Ok(output) => Box::new(BufReader::new(output).lines()),
        Err(error) => {
            eprintln!("redshift: could not wait for the end of an agent: {error}");
            Box::new(BufReader::new(stdout).lines())
        }
    }
}

/// Waits until it has ended. Until then it can be told to.
fn wait(shared: &Mutex<Shared>, pid: u32) -> Option<ExitStatus> {
    wait_for_end(pid.cast_signed());
    let mut shared = lock(shared);
    let (kept, programs) = (shared.kept.take(), shared.programs.end());
    if !shared.stopped && !programs.is_empty() {
        shared.left = Some(Left {
            programs,
            _kept: kept,
            _ending: Ending::new(),
        });
    }
    let child = shared.child.take();
    drop(shared);
    child?.wait().ok()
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
    let home = redshift_protocol::place::home();
    std::env::split_paths(&login_path())
        .filter(|dir| dir.is_absolute())
        .chain([own_programs(&home)])
        .chain(folders.iter().map(|folder| home.join(folder)))
        .chain(INSTALLED.map(PathBuf::from))
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

#[cfg(test)]
pub(crate) mod testing {
    use redshift_os::group::exists;
    use redshift_os::process::program;

    use super::*;

    impl Process {
        pub(crate) fn is_working(&self) -> bool {
            self.programs().works()
        }

        pub(crate) fn programs(&self) -> Programs {
            lock(&self.shared).programs.clone()
        }
    }

    /// One that never starts.
    pub(crate) fn idle() -> Process {
        Process {
            lines: None,
            waiting: Vec::new(),
            relay: None,
            shared: Arc::new(Mutex::new(Shared::default())),
            thread: None,
            is_ending: false,
        }
    }

    /// A process that runs `script`, and the ID that it writes on its first line.
    pub(crate) fn process(script: &str) -> (Process, i32) {
        let mut child = Command::new("/bin/sh")
            .args(["-c", script])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut line = String::new();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        output.read_line(&mut line).unwrap();
        let shared = Arc::new(Mutex::new(Shared {
            child: Some(child),
            kept: None,
            programs: Programs::default(),
            left: None,
            stopped: false,
        }));
        lock(&shared)
            .programs
            .begin(Member::find(pid.cast_signed()));
        let theirs = shared.clone();
        // As `run` does.
        let thread = std::thread::spawn(move || {
            wait(&theirs, pid);
            end_left(&theirs);
            drop(output);
        });
        let process = Process {
            lines: None,
            waiting: Vec::new(),
            relay: None,
            shared,
            thread: Some(thread),
            is_ending: false,
        };
        (process, line.trim().parse().unwrap())
    }

    /// Returns what it runs, and what it started.
    pub(crate) fn ids(process: &Process, child: i32) -> [i32; 2] {
        while !program(child).is_some_and(|program| program.ends_with("sleep")) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let id = lock(&process.shared).child.as_ref().unwrap().id();
        [i32::try_from(id).unwrap(), child]
    }

    /// One that ended has its ID until its parent waited for it, which others do here.
    pub(crate) fn until_gone(all: [i32; 2], script: &str) {
        let began = std::time::Instant::now();
        while all.map(exists) != [false; 2] {
            if began.elapsed().as_secs() >= 20 {
                let ids = all.map(|pid| pid.to_string()).join(",");
                let mut look = Command::new("/bin/ps");
                look.args(["-o", "pid,ppid,state,lstart,command", "-p", &ids]);
                let found = look.output().unwrap().stdout;
                panic!("{script}\n{}", String::from_utf8_lossy(&found));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use redshift_core::id::new_id;
    use redshift_os::group::exists;
    use redshift_os::process::program;

    use super::testing::{ids, process, until_gone};
    use super::*;
    use crate::leftovers::GRACE;
    use crate::sudden::testing::is_watched;

    #[test]
    fn a_process_that_does_not_listen_is_ended_with_what_it_started() {
        for script in [
            // Neither listens.
            "trap '' TERM; /bin/sleep 60 & echo $!; while :; do wait; done",
            // It leaves what it started.
            "/bin/sleep 60 & echo $!; wait",
        ] {
            let (process, child) = process(script);
            let all = ids(&process, child);
            process.force_end().unwrap().join().unwrap();
            until_gone(all, script);
        }
    }

    #[test]
    fn one_that_is_let_go_and_does_not_listen_is_killed_in_time() {
        let (process, child) =
            process("trap '' TERM; /bin/sleep 60 & echo $!; while :; do wait; done");
        let all = ids(&process, child);
        let began = std::time::Instant::now();
        drop(process);
        assert_eq!(all.map(exists), [true; 2], "it is asked first");
        settle();
        assert!(began.elapsed().as_secs() < 15);
        until_gone(all, "one that is let go");
    }

    #[test]
    fn one_whose_program_was_replaced_meanwhile_is_ended_with_what_it_started() {
        for is_let_go in [true, false] {
            // This program, as macOS lets no copies of those it came with run.
            let copy = std::env::temp_dir().join(format!("agent-{}", new_id()));
            let said = copy.with_extension("said");
            std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
            // Neither listens.
            let (process, child) = process(&format!(
                "trap '' TERM; /bin/sleep 60 & echo $!; \
                 exec '{}' --ignored --exact admit::tests::waits > '{}'",
                copy.display(),
                said.display()
            ));
            let all = ids(&process, child);
            // It needs its file until then.
            while !std::fs::read_to_string(&said).is_ok_and(|said| said.contains("running")) {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            std::fs::remove_file(&copy).unwrap();
            assert!(exists(all[0]) && program(all[0]).is_none());
            if is_let_go {
                drop(process);
                settle();
            } else {
                process.force_end().unwrap().join().unwrap();
            }
            until_gone(all, "one without its file");
            std::fs::remove_file(&said).unwrap();
        }
    }

    #[test]
    fn an_end_that_hangs_is_not_awaited_for_good() {
        let (goes_on, waits) = channel::<()>();
        let ending = Ending::begin(move || {
            let _ = waits.recv();
        });
        let began = Instant::now();
        settle_within(Duration::from_millis(100));
        let took = began.elapsed();
        assert!(!ending.as_ref().unwrap().is_finished());
        assert!(
            took >= Duration::from_millis(100) && took < LONGEST_END,
            "{took:?}"
        );
        drop(goes_on);
        ending.unwrap().join().unwrap();
    }

    #[test]
    fn what_one_that_is_let_go_leaves_is_ended_after_it() {
        // Nothing is left, it is left, and it is left and does not listen.
        for script in [
            "trap 'kill $!; exit' TERM; /bin/sleep 60 & echo $!; wait",
            "/bin/sleep 60 & echo $!; wait",
            "trap 'kill $!; exit' TERM; \
             (trap '' TERM; exec /bin/sleep 60) & echo $!; wait",
        ] {
            let (process, child) = process(script);
            let [agent, _] = ids(&process, child);
            let began = std::time::Instant::now();
            let brood = Brood::of(Member::find(agent).unwrap());
            tell_child(lock(&process.shared).child.as_ref().unwrap(), Signal::End);
            brood.outlast();
            let took = began.elapsed();
            assert!(
                took < GRACE,
                "it was waited for in vain, {took:?}: {script}"
            );
            until_gone([child, child], script);
        }
    }

    /// Runs `script` as an agent, whose lines nobody hears.
    fn as_agent(script: &str) -> Process {
        let spawn = Spawn {
            session: "agent".into(),
            program: SHELL,
            arguments: vec!["-c".into(), script.into()],
            folder: std::env::temp_dir(),
            port: None,
            log: "/dev/null".into(),
            after: None,
            door: None,
            guard: None,
        };
        Process::spawn(spawn, |_| {}).unwrap()
    }

    /// Waits for the thread of an agent, which ends once its end was told.
    fn has_ended(process: &Process) -> bool {
        let began = std::time::Instant::now();
        let thread = process.thread.as_ref().unwrap();
        while !thread.is_finished() && began.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        thread.is_finished()
    }

    #[test]
    fn the_end_of_an_agent_is_told_although_what_it_ran_has_its_output() {
        let process = as_agent("exec 2>/dev/null; /bin/sleep 40 & kill -9 $$");
        assert!(has_ended(&process));
    }

    #[test]
    fn what_one_that_crashed_ran_is_ended_and_what_left_it_goes_on() {
        // What its shell runs may not listen, and that has started one that is on its own.
        for deaf in ["", "trap \\\"\\\" TERM;"] {
            let order = order();
            let (process, child) = process(&format!(
                "/bin/sh -c \"{deaf} (/bin/sleep 300 & echo \\$! > '{}'); \
                 /bin/sleep 300 & echo \\$!; wait\" & wait",
                order.display()
            ));
            let [agent, _] = ids(&process, child);
            let left = std::fs::read_to_string(&order).unwrap();
            let left = Member::find(left.trim().parse().unwrap()).unwrap();
            lock(&process.shared).programs.look();
            redshift_os::group::tell(agent, Signal::Kill);
            assert!(has_ended(&process));
            until_gone([agent, child], deaf);
            assert!(left.runs_still(), "{deaf}");
            redshift_os::group::tell(left.pid, Signal::Kill);
            std::fs::remove_dir_all(order.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn one_that_closed_its_output_can_still_be_ended() {
        let process = as_agent("exec >&- 2>&-; exec /bin/sleep 300");
        while lock(&process.shared).child.is_none() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // It is most likely waited for by then.
        std::thread::sleep(std::time::Duration::from_millis(300));
        lock(&process.shared).stopped = true;
        let shared = lock(&process.shared);
        end_child(shared.child.as_ref().unwrap(), None);
        drop(shared);
        assert!(has_ended(&process));
    }

    const SHELL: Program = Program {
        name: "/bin/sh",
        folders: &[],
        unset: &[],
        set: &[],
    };

    /// One that adds a word to `order`, beside which it runs.
    fn that_says(word: &str, order: &Path, after: Option<JoinHandle<()>>) -> Process {
        let folder = order.parent().unwrap().to_path_buf();
        let spawn = Spawn {
            session: "says".into(),
            program: SHELL,
            arguments: vec!["-c".into(), format!("echo {word} >> '{}'", order.display())],
            log: folder.join("log"),
            folder,
            port: None,
            after,
            door: None,
            guard: None,
        };
        Process::spawn(spawn, |_| {}).unwrap()
    }

    fn order() -> PathBuf {
        let folder = std::env::temp_dir().join(redshift_core::id::new_id());
        std::fs::create_dir_all(&folder).unwrap();
        folder.join("order")
    }

    #[test]
    fn the_next_one_begins_once_the_one_before_is_gone_with_what_it_ran() {
        let order = order();
        let at = order.display();
        // Both take a while to end.
        let (process, child) = process(&format!(
            "trap 'sleep 0.5; echo old >> \"{at}\"; exit' TERM; \
             /bin/sh -c 'trap \"sleep 0.5; echo child >> \\\"{at}\\\"; exit\" TERM; \
             /bin/sleep 60 & echo $!; wait' & wait"
        ));
        ids(&process, child);
        let mut exchange = crate::exchange::Exchange {
            agent: Some(crate::agent::testing::caller(process).0),
            ..Default::default()
        };
        exchange.end_agent();
        exchange.end_agent();
        let ending = exchange.take_ending();
        assert!(ending.is_some(), "also if it was let go twice");
        let mut next = that_says("new", &order, ending);
        next.thread.take().unwrap().join().unwrap();
        let said = std::fs::read_to_string(&order).unwrap();
        assert_eq!(said, "old\nchild\nnew\n");
        redshift_os::group::tell(child, Signal::End);
        std::fs::remove_dir_all(order.parent().unwrap()).unwrap();
    }

    /// Waits until the thread that looks at agents is done with it.
    fn is_let_go(programs: &Programs) -> bool {
        let began = std::time::Instant::now();
        while is_watched(programs) && began.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        !is_watched(programs)
    }

    #[test]
    fn one_that_crashed_is_not_looked_at_for_good() {
        let (process, child) = process("/bin/sleep 300 & echo $!; wait");
        let [agent, _] = ids(&process, child);
        let programs = process.programs();
        process.set_working(true);
        redshift_os::group::tell(agent, Signal::Kill);
        assert!(has_ended(&process));
        // The controller takes it for working until it hears of the end.
        process.set_working(true);
        drop(process);
        assert!(is_let_go(&programs));
        redshift_os::group::tell(child, Signal::End);
    }

    #[test]
    fn one_that_never_began_is_not_looked_at_for_good() {
        let process = that_says("new", Path::new("/nowhere/order"), None);
        let programs = process.programs();
        process.set_working(true);
        assert!(has_ended(&process));
        process.end();
        assert!(is_let_go(&programs));
    }

    #[test]
    fn one_that_is_let_go_while_it_waits_never_begins() {
        let order = order();
        let (goes_on, waits) = channel::<()>();
        let before = std::thread::spawn(move || {
            let _ = waits.recv();
        });
        let process = that_says("new", &order, Some(before));
        let ending = process.end().unwrap();
        assert!(!ending.is_finished(), "the next one waits for both");
        drop(goes_on);
        ending.join().unwrap();
        assert!(!order.exists());
        std::fs::remove_dir_all(order.parent().unwrap()).unwrap();
    }

    #[test]
    fn one_that_did_not_begin_yet_never_does() {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let process = Process {
            lines: None,
            waiting: Vec::new(),
            relay: None,
            shared: shared.clone(),
            thread: Some(std::thread::spawn(|| {})),
            is_ending: false,
        };
        assert!(process.force_end().is_some(), "its end can be waited for");
        assert!(lock(&shared).stopped);
    }
}
