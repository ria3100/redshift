// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Agent processes and their I/O. Starting one (which asks the login shell for its PATH) and
//! reading its output run on a thread of its own; lines are handed over on the main thread.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use redshift_agent::{Program, Server};
use redshift_core::log;
use redshift_core::operation::LONGEST_STOP;
use redshift_core::text::plain_output;
use redshift_os::group::{Member, Pack, Signal, tell_child, wait_for_end};
use redshift_os::local::UnixStream;
use redshift_os::on_main;
use redshift_os::shell::{INSTALLED, own_programs};
use redshift_os::wait::Output;

use crate::carrier::{Carrier, Input, Said};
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
const LAST_SIGNAL: Duration = Duration::from_secs(1);

/// What a process reports, on the main thread.
pub(crate) enum Report {
    Started(Input),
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
    pub(crate) server: Option<Server>,
}

#[derive(Default)]
struct Shared {
    child: Option<Child>,
    /// Keeps it on record until what it ran is ended too.
    kept: Option<Arc<Kept>>,
    programs: Programs,
    /// Once it has ended.
    left: Option<Left>,
    /// It is not wanted any more.
    stopped: bool,
    /// The one that ends it was there before its end, and ends what it leaves.
    is_told: bool,
    /// Why it does not say anything any more, although it runs.
    lost: Option<String>,
}

/// The processes that are being ended.
static ENDINGS: Endings = Endings::new();

struct Endings {
    all: Mutex<Vec<Arc<Mutex<Shared>>>>,
    fewer: Condvar,
}

/// A process that is being ended.
struct Ending {
    process: Arc<Mutex<Shared>>,
    among: &'static Endings,
}

impl Endings {
    const fn new() -> Self {
        Self {
            all: Mutex::new(Vec::new()),
            fewer: Condvar::new(),
        }
    }

    fn all(&self) -> MutexGuard<'_, Vec<Arc<Mutex<Shared>>>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&'static self, process: Arc<Mutex<Shared>>) -> Ending {
        self.all().push(process.clone());
        Ending {
            process,
            among: self,
        }
    }

    /// Runs `end` on a thread of its own. `None` if there cannot be one.
    fn begin(
        &'static self,
        process: Arc<Mutex<Shared>>,
        end: impl FnOnce() + Send + 'static,
    ) -> Option<JoinHandle<()>> {
        let ending = self.add(process);
        std::thread::Builder::new()
            .name("agent-end".into())
            .spawn(move || {
                let _ending = ending;
                end();
            })
            .inspect_err(|error| log::could_not("start a thread", error))
            .ok()
    }

    /// Waits until all have ended, and kills those that have not within `limit`. As a signal may not
    /// return either, that is waited for no longer than `last`. Returns whether all had ended.
    fn settle(&self, limit: Duration, last: Duration) -> bool {
        let (all, waited) = self
            .fewer
            .wait_timeout_while(self.all(), limit, |all| !all.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        if !waited.timed_out() {
            return true;
        }
        let left = all.clone();
        drop(all);
        let mut untold = left.len();
        tell_unended(untold, false);
        let (told, hears) = channel();
        for process in left {
            let told = told.clone();
            let thread = std::thread::Builder::new().name("agent-kill".into());
            let kills = thread.spawn(move || {
                if let Some(child) = &lock(&process).child {
                    tell_child(child, Signal::Kill);
                }
                let _ = told.send(());
            });
            if let Err(error) = kills {
                log::could_not("start a thread", &error);
            }
        }
        drop(told);
        let began = Instant::now();
        while untold > 0 {
            let rest = last.saturating_sub(began.elapsed());
            if hears.recv_timeout(rest).is_err() {
                tell_unended(untold, true);
                break;
            }
            untold -= 1;
        }
        false
    }
}

fn tell_unended(processes: usize, is_forced: bool) {
    let entry = log::Entry::Unended {
        processes,
        is_forced,
    };
    log::tell(entry.clone(), entry);
}

impl Drop for Ending {
    fn drop(&mut self) {
        let mut all = self.among.all();
        let at = all.iter().position(|one| Arc::ptr_eq(one, &self.process));
        if let Some(at) = at {
            all.swap_remove(at);
        }
        drop(all);
        self.among.fewer.notify_all();
    }
}

/// Waits for the processes that are being ended, but not for good: the system may keep who looks at
/// one waiting. What cannot be killed either is on record for the next launch. Returns whether all
/// had ended in time.
pub(crate) fn settle() -> bool {
    ENDINGS.settle(LONGEST_END.max(LONGEST_STOP) + SLACK, LAST_SIGNAL)
}

/// How a process is ended.
#[derive(Clone, Copy)]
enum How {
    /// It is told to end, so it can end what it started, and killed if it does not. What it leaves
    /// is ended after it.
    Asked,
    /// It and all that it started are told at once, and those that do not listen are killed.
    Forced,
}

/// Ends the process `pid` on a thread of its own, as the system may keep who looks at a process or
/// signals it waiting. `input` closes once it was told. If it ended by itself before, `thread`, which
/// runs it, is waited for.
fn end_child(
    shared: &Arc<Mutex<Shared>>,
    pid: u32,
    how: How,
    input: Option<Sender<String>>,
    thread: Option<JoinHandle<()>>,
    find: impl FnOnce(i32) -> Option<Member> + Send + 'static,
) -> Option<JoinHandle<()>> {
    let theirs = shared.clone();
    let ends = ENDINGS.begin(shared.clone(), move || {
        let found = find(pid.cast_signed());
        let is_ended = found.is_some_and(|agent| end_now(&theirs, agent, how, input));
        if !is_ended && let Some(thread) = thread {
            let _ = thread.join();
        }
    });
    if ends.is_none()
        && let Some(child) = &lock(shared).child
    {
        tell_child(child, Signal::End);
    }
    ends
}

/// Returns `false` if it ended by itself before.
fn end_now(shared: &Mutex<Shared>, agent: Member, how: How, input: Option<Sender<String>>) -> bool {
    // What it started is found before it is told: it may end at once.
    match how {
        How::Asked => {
            let brood = Brood::of(agent);
            let Some(_claimed) = claim(shared, |child| tell_child(child, Signal::End)) else {
                return false;
            };
            drop(input);
            brood.outlast();
        }
        How::Forced => {
            let mut packs = [(Pack::found(None, vec![agent]), Signal::End)];
            packs[0].0.gather();
            let Some(_claimed) = claim(shared, |_| ()) else {
                return false;
            };
            drop(input);
            crate::leftovers::end_packs(&mut packs);
        }
    }
    true
}

/// Keeps a process on record until what it ran is ended too.
struct Claimed {
    _kept: Option<Arc<Kept>>,
}

/// Runs `tell`, unless the process was waited for: then what was found with its ID may be another
/// one.
fn claim(shared: &Mutex<Shared>, tell: impl FnOnce(&Child)) -> Option<Claimed> {
    let mut shared = lock(shared);
    tell(shared.child.as_ref()?);
    shared.is_told = true;
    Some(Claimed {
        _kept: shared.kept.clone(),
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
    programs: Programs,
    thread: Option<JoinHandle<()>>,
    /// The thread that ends it may have the lock from then on, for as long as the system likes.
    is_ending: bool,
}

impl Process {
    /// `report` runs on the main thread.
    pub(crate) fn spawn(
        mut spawn: Spawn,
        report: impl Fn(Report) + Clone + Send + 'static,
    ) -> std::io::Result<Self> {
        let programs = Programs::default();
        let shared = Arc::new(Mutex::new(Shared {
            programs: programs.clone(),
            ..Shared::default()
        }));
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
            programs,
            thread: Some(thread),
            is_ending: false,
        })
    }

    /// Lets the process end, and then what it leaves, as dropping it does. The thread ends when both
    /// are gone. One that did not begin yet never does.
    pub(crate) fn end(mut self) -> Option<JoinHandle<()>> {
        self.let_go(How::Asked, Member::find)
    }

    /// Stops the process and all that it started, and kills those that do not listen. The thread ends
    /// when none is left. One that did not begin yet never does.
    pub(crate) fn force_end(mut self) -> Option<JoinHandle<()>> {
        self.let_go(How::Forced, Member::find)
    }

    /// `find` tells what the process is, and may take long.
    fn let_go(
        &mut self,
        how: How,
        find: impl FnOnce(i32) -> Option<Member> + Send + 'static,
    ) -> Option<JoinHandle<()>> {
        if std::mem::replace(&mut self.is_ending, true) {
            return None;
        }
        let pid = {
            let mut shared = lock(&self.shared);
            shared.stopped = true;
            shared.child.as_ref().map(Child::id)
        };
        let (input, thread) = (self.lines.take(), self.thread.take());
        match pid {
            Some(pid) => end_child(&self.shared, pid, how, input, thread, find),
            None => thread,
        }
    }

    /// What it runs is known while it works, to be ended if the process ends by itself.
    pub(crate) fn set_working(&self, works: bool) {
        self.programs.set_working(works);
    }

    pub(crate) fn started(&mut self, mut input: Input) {
        self.lines = Some(writer(move |line| input.say(line)));
        let waiting = std::mem::take(&mut self.waiting);
        self.write(waiting);
    }

    pub(crate) fn relays(&mut self, mut stream: UnixStream) {
        self.relay = Some(writer(move |line| writeln!(stream, "{line}")));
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

/// Says lines on a thread of its own until the other end is gone, which is reported on its own.
pub(crate) fn writer(
    mut say: impl FnMut(&str) -> std::io::Result<()> + Send + 'static,
) -> Sender<String> {
    let (lines, received) = channel::<String>();
    let writer = std::thread::Builder::new()
        .name("agent-input".into())
        .spawn(move || {
            for line in received {
                if say(&line).is_err() {
                    break;
                }
            }
        });
    if let Err(error) = writer {
        log::could_not("start a thread", &error);
    }
    lines
}

impl Drop for Process {
    fn drop(&mut self) {
        // Also if it never began, or ended before that was heard.
        self.set_working(false);
        self.let_go(How::Asked, Member::find);
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs the process to its end and returns how it ended.
fn run(
    spawn: &mut Spawn,
    shared: &Arc<Mutex<Shared>>,
    report: &(impl Fn(Report) + Clone + Send + 'static),
) -> Report {
    let may_begin = crate::leftovers::wait();
    if let Some(before) = spawn.after.take() {
        let _ = before.join();
    }
    if !may_begin || lock(shared).stopped {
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
    let carrier = Carrier::new(spawn.server, &mut command);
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
    // Not under the lock, which the main thread takes.
    let found = Member::find(agent.cast_signed());
    let is_unwanted = {
        let mut shared = lock(shared);
        shared.programs.begin(found);
        shared.child = Some(child);
        shared.kept.clone_from(&kept);
        shared.stopped
    };
    if is_unwanted {
        end_child(shared, agent, How::Asked, None, None, Member::find);
    }
    let door = spawn.door.take();
    let attended = door.map(|door| door.attend(agent, report.clone()));
    let _attended = attended.and_then(|attended| {
        let failed = |error: &_| log::could_not("wait for the relay of an agent", error);
        attended.inspect_err(failed).ok()
    });
    if let (Some(stdin), Some(stdout)) = (stdin, stdout) {
        let lines = lines_of(stdout, agent).map_while(Result::ok).enumerate();
        let lines = lines.map(|(index, line)| {
            if let Some(kept) = kept.as_ref().filter(|_| index == 0) {
                kept.update();
            }
            line
        });
        let (report, shared) = (report.clone(), shared.clone());
        carrier.carry(stdin, lines, move |said| {
            let report = report.clone();
            match said {
                Said::Ready(input) => on_main(move || report(Report::Started(input))),
                Said::Line(line) => on_main(move || report(Report::Line(line))),
                Said::Lost(reason) => {
                    lock(&shared).lost = Some(reason);
                    end_child(&shared, agent, How::Asked, None, None, Member::find);
                }
            }
        });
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
    let lost = lock(shared).lost.take();
    Report::Exited(if errors.is_empty() {
        lost.or_else(|| status.map(|status| status.to_string()))
            .unwrap_or_default()
    } else {
        errors
    })
}

/// What it writes until it ends, whoever else has its output.
fn lines_of(stdout: ChildStdout, pid: u32) -> Box<dyn Iterator<Item = std::io::Result<String>>> {
    match Output::new(&stdout, pid.cast_signed()) {
        Ok(output) => Box::new(BufReader::new(output).lines()),
        Err(error) => {
            log::could_not("wait for the end of an agent", &error);
            Box::new(BufReader::new(stdout).lines())
        }
    }
}

/// Waits until it has ended. Until then it can be told to.
fn wait(process: &Arc<Mutex<Shared>>, pid: u32) -> Option<ExitStatus> {
    wait_for_end(pid.cast_signed());
    let mut shared = lock(process);
    let (kept, programs) = (shared.kept.take(), shared.programs.end());
    if !shared.is_told && !programs.is_empty() {
        shared.left = Some(Left {
            programs,
            _kept: kept,
            _ending: ENDINGS.add(process.clone()),
        });
    }
    let child = shared.child.take();
    drop(shared);
    child?.wait().ok()
}

/// The part of an error output that is shown, as a terminal would leave it.
pub(crate) fn tail_of(bytes: &[u8]) -> String {
    let tail = &bytes[bytes.len().saturating_sub(ERROR_TAIL)..];
    plain_output(&String::from_utf8_lossy(tail))
        .trim()
        .to_owned()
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
            self.programs.works()
        }

        pub(crate) fn programs(&self) -> Programs {
            self.programs.clone()
        }
    }

    /// One that never starts.
    pub(crate) fn idle() -> Process {
        Process {
            lines: None,
            waiting: Vec::new(),
            relay: None,
            shared: Arc::new(Mutex::new(Shared::default())),
            programs: Programs::default(),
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
        let programs = Programs::default();
        programs.begin(Member::find(pid.cast_signed()));
        let shared = Arc::new(Mutex::new(Shared {
            child: Some(child),
            programs: programs.clone(),
            ..Shared::default()
        }));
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
            programs,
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
    use std::sync::mpsc::TryRecvError;

    use redshift_core::id::new_id;
    use redshift_os::group::exists;
    use redshift_os::process::program;

    use super::testing::{ids, process, until_gone};
    use super::*;
    use crate::leftovers::GRACE;
    use crate::lookout::tests::Gate;
    use crate::sudden::testing::is_watched;

    #[test]
    fn the_end_of_an_output_is_as_a_terminal_leaves_it() {
        let output = b"\x1B[31mno access\x1B[0m\r\n10%\r100%\n";
        assert_eq!(tail_of(output), "no access\n100%");
    }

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
        all_settle();
        assert!(began.elapsed().as_secs() < 15);
        until_gone(all, "one that is let go");
    }

    const LONG: Duration = Duration::from_secs(20);

    /// Fails instead of hanging if `what` waits.
    fn is_soon_done(what: impl FnOnce() + Send + 'static) -> bool {
        let thread = std::thread::spawn(what);
        let began = Instant::now();
        while !thread.is_finished() && began.elapsed() < LONG {
            std::thread::sleep(Duration::from_millis(10));
        }
        thread.is_finished()
    }

    #[test]
    fn who_lets_one_go_waits_neither_for_a_look_nor_for_a_signal() {
        for how in [How::Asked, How::Forced] {
            let (mut process, child) = process("/bin/sleep 60 & echo $!; wait");
            let all = ids(&process, child);
            let shared = process.shared.clone();
            let (lines, input) = channel();
            process.lines = Some(lines);
            let gate = Gate::default();
            gate.set(true);
            let looks = gate.clone();
            let ending = process.let_go(how, move |pid| {
                looks.pass();
                Member::find(pid)
            });
            // The signal is sent under this lock.
            let signals = lock(&shared);
            assert!(is_soon_done(move || drop(process)));
            assert_eq!(all.map(exists), [true; 2], "it is looked at first");
            drop(signals);
            assert!(!ending.as_ref().unwrap().is_finished());
            // It would end too when its input does.
            assert_eq!(input.try_recv(), Err(TryRecvError::Empty));
            gate.set(false);
            ending.unwrap().join().unwrap();
            assert_eq!(input.try_recv(), Err(TryRecvError::Disconnected));
            until_gone(all, "one that was looked at late");
        }
    }

    #[test]
    fn another_process_that_got_its_id_meanwhile_is_not_told() {
        for how in [How::Asked, How::Forced] {
            let (mut process, child) = process("/bin/sleep 60 & echo $!; wait");
            let [agent, _] = ids(&process, child);
            lock(&process.shared).programs.look();
            let mut other = Command::new("/bin/sleep").arg("60").spawn().unwrap();
            let found = Member::find(other.id().cast_signed());
            let gate = Gate::default();
            gate.set(true);
            let looks = gate.clone();
            let ending = process.let_go(how, move |_| {
                looks.pass();
                found
            });
            redshift_os::group::tell(agent, Signal::Kill);
            until_gone([agent; 2], "one that ended by itself");
            gate.set(false);
            ending.unwrap().join().unwrap();
            // The thread that ran it has ended what it left, and was waited for.
            until_gone([child; 2], "what it left");
            assert!(other.try_wait().unwrap().is_none());
            other.kill().unwrap();
            other.wait().unwrap();
        }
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
                all_settle();
            } else {
                process.force_end().unwrap().join().unwrap();
            }
            until_gone(all, "one without its file");
            std::fs::remove_file(&said).unwrap();
        }
    }

    /// Without killing those of other tests.
    fn all_settle() {
        assert!(ENDINGS.settle(Duration::MAX, Duration::ZERO));
    }

    #[test]
    fn one_whose_end_hangs_is_killed_and_not_awaited_for_good() {
        static OWN: Endings = Endings::new();
        const SHORT: Duration = Duration::from_millis(100);
        for is_signal_late in [false, true] {
            let (process, child) = process("trap '' TERM; /bin/sleep 60 & echo $!; wait");
            let [agent, _] = ids(&process, child);
            let gate = Gate::default();
            gate.set(true);
            let looks = gate.clone();
            let ending = OWN.begin(process.shared.clone(), move || looks.pass());
            let signals = is_signal_late.then(|| lock(&process.shared));
            let last = if is_signal_late { SHORT } else { LONG };
            let began = Instant::now();
            assert!(!OWN.settle(SHORT, last), "it did not end in time");
            let took = began.elapsed();
            assert!(took >= SHORT && took < LONG, "{took:?}");
            assert!(!ending.as_ref().unwrap().is_finished());
            if let Some(signals) = signals {
                assert!(exists(agent), "it was told without the lock");
                drop(signals);
            }
            until_gone([agent; 2], "one whose end hangs");
            gate.set(false);
            ending.unwrap().join().unwrap();
            assert!(OWN.settle(Duration::ZERO, Duration::ZERO));
            redshift_os::group::tell(child, Signal::Kill);
        }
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
            server: None,
        };
        Process::spawn(spawn, |_| {}).unwrap()
    }

    #[test]
    fn an_agent_that_waits_for_leftovers_does_not_begin_when_the_host_ends() {
        crate::leftovers::testing::run_alone("process::tests::waits_while_the_host_ends");
    }

    #[test]
    #[ignore = "it is run by the test above"]
    fn waits_while_the_host_ends() {
        use crate::leftovers::testing::{hold_up, is_alone};
        if !is_alone() {
            return;
        }
        hold_up();
        let order = order();
        let process = that_says("begun", &order, None);
        assert!(crate::leftovers::let_nothing_begin());
        assert!(has_ended(&process));
        assert!(!order.exists());
        std::fs::remove_dir_all(order.parent().unwrap()).unwrap();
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
    fn a_server_that_says_nothing_any_more_is_ended() {
        use crate::carrier::testing::{reply, serve};
        let first = serve(|_, stream| reply(stream, 401, "{}"));
        let spawn = Spawn {
            session: "server".into(),
            program: SHELL,
            arguments: vec!["-c".into(), format!("echo '{first}'; exec /bin/sleep 300")],
            folder: std::env::temp_dir(),
            port: None,
            log: "/dev/null".into(),
            after: None,
            door: None,
            guard: None,
            server: Some(Server {
                user: "me",
                password: "A_PASSWORD",
                events: "/events",
            }),
        };
        let process = Process::spawn(spawn, |_| {}).unwrap();
        assert!(has_ended(&process));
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
        let pid = lock(&process.shared).child.as_ref().unwrap().id();
        end_child(&process.shared, pid, How::Asked, None, None, Member::find);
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
            server: None,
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
            programs: Programs::default(),
            thread: Some(std::thread::spawn(|| {})),
            is_ending: false,
        };
        assert!(process.force_end().is_some(), "its end can be waited for");
        assert!(lock(&shared).stopped);
    }
}
