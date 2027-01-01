// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Shells that the user types into. Each has a thread that starts it once a screen shows it, carries
//! what comes and goes, and in the end ends all that was started there. Another one looks for that.

use std::fs::File;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use redshift_core::id::new_id;
use redshift_core::operation::{Step, Stop};
use redshift_os::group::{Exit, Member, Pack, Signal, exit_of, ignores_hang_up, tell};
use redshift_os::on_main;
use redshift_os::process::{children, in_group, in_session, info, program, session};
use redshift_os::pty::{Extent, Pty};
use redshift_os::shell::{is_name_of_shell, is_shell, shell_in_terminal};
use redshift_vt::{CellSize, Colors, Rgb, Scheme, Size};

use crate::display::Fit;
use crate::leftovers::{self, KeptGroup};
use crate::line::{Carrier, Flow, Line};
use crate::lookout::{Lookout, Seen};
use crate::operation::give_port;
use redshift_protocol::reach;

/// Between looks at what runs.
const LOOK: Duration = Duration::from_secs(1);
/// The same while it ends.
const LAST_LOOK: Duration = Duration::from_millis(50);
/// How long all else has to end after SIGKILL before it is the shell's turn.
const SHELL_LAST: Duration = Duration::from_millis(500);
/// How long the shell has to end after SIGHUP once all else was killed.
const SHELL_GRACE: Duration = Duration::from_secs(1);
/// A process is not seen any more a moment before it has let go of the terminal.
const SETTLED: Duration = Duration::from_millis(100);
/// How long the end may take once the terminal is closed.
const AFTER_CLOSING: Duration = Duration::from_secs(2);
/// A shell that fails so soon did not get to its first prompt, as a rule.
const SOON: Duration = Duration::from_secs(3);
/// Begins the variables that are for Redshift itself.
const OWN_VARIABLES: &str = "REDSHIFT_";

/// The user's login shell as a terminal starts it.
pub(crate) fn command(folder: &Path, project: &Path, port: Option<u16>) -> Command {
    let mut command = shell_in_terminal();
    for (name, _) in std::env::vars_os() {
        let is_own = name.to_string_lossy().starts_with(OWN_VARIABLES);
        if is_own && name != reach::MARK {
            command.env_remove(name);
        }
    }
    command
        .current_dir(folder)
        .env("REDSHIFT_PROJECT", project)
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .env("TERM_PROGRAM", "Redshift")
        .env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    give_port(&mut command, port);
    let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if !["LC_ALL", "LC_CTYPE", "LANG"].into_iter().any(is_set) {
        command.env("LANG", "en_US.UTF-8");
    }
    command
}

pub(crate) fn name_of(program: &Path) -> String {
    let name = program.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// What is between a shell and its line. Closed when it is dropped, see [`let_go`].
pub(crate) trait Device: Send {
    /// Reading and writing do not wait.
    fn side(&self) -> &File;
    fn resize(&self, size: Size, cell: CellSize) -> Result<()>;
}

impl Device for Pty {
    fn side(&self) -> &File {
        self.side()
    }

    fn resize(&self, size: Size, cell: CellSize) -> Result<()> {
        self.resize(extent(size, cell))
    }
}

fn extent(size: Size, cell: CellSize) -> Extent {
    let pixels = |cells: u16, of: u32| {
        u16::try_from(u32::from(cells).saturating_mul(of)).unwrap_or(u16::MAX)
    };
    Extent {
        columns: size.columns,
        rows: size.rows,
        width: pixels(size.columns, cell.width),
        height: pixels(size.rows, cell.height),
    }
}

/// Starts a command with a terminal of this size.
type Start = fn(Command, Size, CellSize) -> Result<(Box<dyn Device>, Child)>;

fn in_terminal(command: Command, size: Size, cell: CellSize) -> Result<(Box<dyn Device>, Child)> {
    let (pty, child) = Pty::start(command, extent(size, cell))?;
    Ok((Box::new(pty), child))
}

/// Finds what was started in the shell with this ID and returns what runs there, unless that is being
/// ended.
type Look = Box<dyn Fn(&mut Pack, i32, bool) -> Vec<(i32, String)> + Send>;

fn look(pack: &mut Pack, shell: i32, ends: bool) -> Vec<(i32, String)> {
    gather(pack, shell);
    if ends { Vec::new() } else { programs(shell) }
}

/// Closes it on a thread of its own: macOS may not return from that while something that used the
/// terminal does not end.
fn let_go(device: Box<dyn Device>) {
    crate::work::spawn(move || drop(device));
}

/// No test opens a terminal by the way.
#[cfg(not(test))]
const START: Start = in_terminal;
#[cfg(test)]
const START: Start = tests::in_plain_shell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// No screen has shown it yet.
    Waits,
    Runs,
    /// It is being ended, or has and something it started has not.
    Ends,
    /// Something cannot be ended.
    Stuck,
    Over,
}

pub(crate) struct State {
    pub(crate) phase: Phase,
    /// Why it did not start.
    pub(crate) problem: Option<String>,
    /// How it ended, if that was soon and not well.
    pub(crate) failure: Option<Exit>,
    /// What ran when it was looked at last, the one in front first.
    pub(crate) ran: Vec<Program>,
    /// How often [`Shell::ask_look`] was called, and how often before the last look began.
    asked: u64,
    looked: u64,
    /// Of the shell, while there are processes of it.
    pid: Option<i32>,
    closes: bool,
}

/// What runs in a shell: a group of processes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Program {
    /// Never of another, as that of the group can be.
    pub(crate) id: String,
    pub(crate) group: i32,
    pub(crate) name: String,
}

struct Shared {
    line: Line,
    state: Mutex<State>,
    ended: Condvar,
    /// A report is on its way to the main thread.
    reports: AtomicBool,
}

/// It goes on when this is dropped.
#[derive(Clone)]
pub(crate) struct Shell(Arc<Shared>);

type Report = Arc<dyn Fn() + Send + Sync>;

impl Shell {
    /// Has `command` start once a screen shows it. `report` is called on the main thread after its
    /// phase or what runs in it changed.
    pub(crate) fn new(
        session: &str,
        command: Command,
        report: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let (shell, carrier) = Self::with_carrier()?;
        let (theirs, session) = (shell.clone(), session.to_owned());
        crate::work::spawn(move || {
            let look = Box::new(look);
            theirs.supervise(
                &session,
                command,
                START,
                look,
                carrier,
                &(Arc::new(report) as _),
            );
        });
        Ok(shell)
    }

    fn with_carrier() -> Result<(Self, Carrier)> {
        let (line, carrier) = Line::new(&unseen())?;
        let shell = Self(Arc::new(Shared {
            line,
            state: Mutex::new(State {
                phase: Phase::Waits,
                problem: None,
                failure: None,
                ran: Vec::new(),
                asked: 0,
                looked: 0,
                pid: None,
                closes: false,
            }),
            ended: Condvar::new(),
            reports: AtomicBool::new(false),
        }));
        Ok((shell, carrier))
    }

    pub(crate) fn line(&self) -> &Line {
        &self.0.line
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether there are processes of it.
    pub(crate) fn is_active(&self) -> bool {
        !matches!(self.state().phase, Phase::Waits | Phase::Over)
    }

    /// Ends it and all that was started there.
    pub(crate) fn close(&self) {
        self.state().closes = true;
        self.0.line.wake();
    }

    /// Waits until it has ended after [`Self::close`]. Returns `false` if something cannot be ended.
    pub(crate) fn wait(&self) -> bool {
        let goes_on = |state: &mut State| !matches!(state.phase, Phase::Over | Phase::Stuck);
        let state = (self.0.ended)
            .wait_while(self.state(), goes_on)
            .unwrap_or_else(PoisonError::into_inner);
        state.phase == Phase::Over
    }

    /// What ran at the last look, the one in front first. Empty while it waits for a command.
    pub(crate) fn ran(&self) -> Vec<Program> {
        let state = self.state();
        if state.phase == Phase::Runs {
            state.ran.clone()
        } else {
            Vec::new()
        }
    }

    /// Has a look begin as soon as it can. Returns its number for [`Self::has_looked`].
    pub(crate) fn ask_look(&self) -> u64 {
        let look = {
            let mut state = self.state();
            state.asked += 1;
            state.asked
        };
        self.0.line.wake();
        look
    }

    /// Whether [`Self::ran`] is from that look or a later one, or nothing can run.
    pub(crate) fn has_looked(&self, look: u64) -> bool {
        let state = self.state();
        state.phase != Phase::Runs || state.looked >= look
    }

    /// Whether what runs is being looked at for someone.
    pub(crate) fn awaits_look(&self) -> bool {
        let state = self.state();
        state.phase == Phase::Runs && state.looked < state.asked
    }

    fn set_phase(&self, phase: Phase) {
        self.state().phase = phase;
        self.0.ended.notify_all();
    }

    fn report(&self, report: &Report) {
        if self.0.reports.swap(true, Ordering::AcqRel) {
            return;
        }
        let (shared, report) = (self.0.clone(), report.clone());
        on_main(move || {
            shared.reports.store(false, Ordering::Release);
            report();
        });
    }

    fn supervise(
        &self,
        session: &str,
        command: Command,
        start: Start,
        look: Look,
        mut carrier: Carrier,
        report: &Report,
    ) {
        // One of an earlier launch may have the port.
        let may_begin = leftovers::wait();
        if let Some((size, cell)) = carrier.await_fit(|| !may_begin || self.state().closes) {
            match start(command, size, cell) {
                Ok((device, child)) => {
                    let mut state = self.state();
                    state.phase = Phase::Runs;
                    state.pid = Some(child.id().cast_signed());
                    drop(state);
                    self.report(report);
                    self.follow(session, child, device, look, &mut carrier, report);
                }
                Err(error) => self.state().problem = Some(error.to_string()),
            }
        }
        let mut state = self.state();
        state.pid = None;
        state.ran.clear();
        drop(state);
        self.set_phase(Phase::Over);
        self.report(report);
        carrier.stay();
    }

    /// `runs` are the groups that were seen, and their names, by the look with this number.
    fn has_seen(&self, runs: Vec<(i32, String)>, look: u64, report: &Report) {
        let mut state = self.state();
        let is_awaited = state.looked < look;
        state.looked = look;
        let runs = if state.phase == Phase::Runs {
            recognized(&state.ran, runs)
        } else {
            Vec::new()
        };
        if is_awaited || runs != state.ran {
            state.ran = runs;
            drop(state);
            self.report(report);
        }
    }

    /// Until all that was started there has ended.
    fn follow(
        &self,
        session: &str,
        mut child: Child,
        device: Box<dyn Device>,
        look: Look,
        carrier: &mut Carrier,
        report: &Report,
    ) {
        let mut device = Some(device);
        let began = Instant::now();
        let shell = child.id().cast_signed();
        let mut kept = KeptGroup::in_terminal(session, shell);
        let line = self.line().clone();
        let mut lookout = Lookout::new(
            shell,
            move |pack: &mut Pack, ends| look(pack, shell, ends),
            move || line.wake(),
        );
        let mut stop: Option<(Instant, Ending)> = None;
        // Of the last look that began.
        let mut look = 0;
        let mut has_exit = false;
        loop {
            let pause = if stop.is_some() { LAST_LOOK } else { LOOK };
            carrier.wait(device.as_ref().map(|device| device.side()), pause);
            match device.take() {
                Some(open) if carry(carrier, &*open) == Flow::Open => device = Some(open),
                Some(closed) => let_go(closed),
                None => carrier.go_on(),
            }
            let closes = std::mem::take(&mut self.state().closes);
            // The process is not waited for until its group is empty: nobody else gets its ID.
            if !has_exit && let Some(exit) = exit_of(shell) {
                has_exit = true;
                lookout.leader_ended();
                let failed = exit != Exit::Code(0) && !closes && stop.is_none();
                self.state().failure = (failed && began.elapsed() < SOON).then_some(exit);
            }
            if (closes || has_exit && self.state().phase == Phase::Runs) && stop.is_none() {
                stop = Some((Instant::now(), Ending::default()));
                self.set_phase(Phase::Ends);
                self.report(report);
            }
            let seen = lookout.seen();
            let left = seen.as_ref().map(|seen| match Left::of(seen, shell) {
                // The shell may have started something since.
                Left::Shell if lookout.has_to_tell() => Left::More,
                left => left,
            });
            if let Some((since, order)) = &mut stop {
                if left.is_some() || lookout.is_late() {
                    let left = left.unwrap_or(Left::More);
                    let hears = || !ignores_hang_up(shell);
                    match order.next(since.elapsed(), left, device.is_some(), hears) {
                        End::HangUpOthers => {
                            tell(shell, Signal::Hold);
                            lookout.tell_others(Signal::HangUp);
                        }
                        End::HangUpShell => {
                            tell(shell, Signal::HangUp);
                        }
                        End::KillOthers => {
                            tell(shell, Signal::Hold);
                            lookout.tell_others(Signal::Kill);
                        }
                        End::KillAll => lookout.tell(Signal::Kill),
                        End::LetGo => device.take().into_iter().for_each(let_go),
                        End::Wait => {}
                        End::Ended => break,
                        End::GiveUp => {
                            stop = None;
                            self.set_phase(Phase::Stuck);
                            self.report(report);
                        }
                    }
                }
            } else if let Some(seen) = seen {
                if let Some(kept) = &mut kept {
                    kept.update(&seen.members);
                }
                if left == Some(Left::Nothing) {
                    break;
                }
                self.has_seen(seen.more, look, report);
            }
            let asked = self.state().asked;
            let pause = match stop {
                Some(_) => LAST_LOOK,
                None if asked > look => Duration::ZERO,
                None => LOOK,
            };
            if lookout.go_on(pause, stop.is_some()) {
                look = asked;
            }
        }
        if let Some(device) = device {
            carry(carrier, &*device);
            let_go(device);
        }
        let _ = child.wait();
    }
}

/// What still runs of a shell that is being ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Left {
    Nothing,
    Shell,
    More,
}

impl Left {
    fn of<T>(seen: &Seen<T>, shell: i32) -> Self {
        if seen.is_over() {
            Self::Nothing
        } else {
            Self::among(&seen.members, shell)
        }
    }

    /// Of a shell that is not known to have ended.
    pub(crate) fn among(members: &[Member], shell: i32) -> Self {
        if members.iter().all(|member| member.pid == shell) {
            Self::Shell
        } else {
            Self::More
        }
    }
}

/// What to do next to end a shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// Hold the shell, which would go on with its next command, and tell all but it.
    HangUpOthers,
    /// It goes on with that if it was held.
    HangUpShell,
    /// Hold the shell, and kill all but it.
    KillOthers,
    KillAll,
    /// Close the terminal.
    LetGo,
    Wait,
    Ended,
    GiveUp,
}

/// As the shell ends, macOS takes the terminal from all who use it, and waits for them. If one of
/// them lets go of it at that moment, both can wait for each other for good. So the shell ends last,
/// and what waits for the terminal itself is freed by closing it.
#[derive(Default)]
pub(crate) struct Ending {
    stop: Stop,
    /// Since when nothing but the shell was seen.
    alone: Option<Duration>,
    /// When the shell was told that its terminal is gone, or zero if it does not hear that.
    told: Option<Duration>,
    /// When the others were killed.
    killed: Option<Duration>,
    shell_killed: bool,
    closed: Option<Duration>,
}

impl Ending {
    /// `elapsed` is the time since the first step, and `hears` whether the shell does not ignore
    /// SIGHUP. One that does would only go on with its next command.
    pub(crate) fn next(
        &mut self,
        elapsed: Duration,
        left: Left,
        is_open: bool,
        hears: impl FnOnce() -> bool,
    ) -> End {
        let step = self.stop.next(elapsed, left != Left::Nothing);
        self.alone = (left == Left::Shell).then(|| self.alone.unwrap_or(elapsed));
        if step == Step::Kill {
            self.killed = Some(elapsed);
        }
        match step {
            Step::Ended => return End::Ended,
            Step::Terminate if left == Left::More => return End::HangUpOthers,
            Step::Kill if left == Left::More => {
                // It is held again.
                self.told = None;
                return End::KillOthers;
            }
            _ => {}
        }
        let has = |at: Option<Duration>, time| at.is_some_and(|at| elapsed >= at + time);
        let is_its_turn =
            step == Step::Terminate || has(self.alone, SETTLED) || has(self.killed, SHELL_LAST);
        if self.told.is_none() && is_its_turn {
            if hears() {
                self.told = Some(elapsed);
                return End::HangUpShell;
            }
            self.told = Some(Duration::ZERO);
        }
        if self.killed.is_some() && !self.shell_killed {
            self.shell_killed = has(self.told, SHELL_GRACE);
            return if self.shell_killed {
                End::KillAll
            } else {
                End::Wait
            };
        }
        match step {
            Step::GiveUp if is_open => {
                self.closed = Some(elapsed);
                End::LetGo
            }
            Step::GiveUp if self.closed.is_some_and(|at| elapsed < at + AFTER_CLOSING) => End::Wait,
            Step::GiveUp => End::GiveUp,
            _ => End::Wait,
        }
    }
}

/// How a shell is that no screen has shown. No program sees it.
fn unseen() -> Fit {
    Fit {
        size: Size {
            columns: 80,
            rows: 24,
        },
        cell: CellSize {
            width: 8,
            height: 16,
        },
        colors: Colors {
            scheme: Scheme::Dark,
            foreground: Rgb([255; 3]),
            background: Rgb([0; 3]),
            named: [Rgb([255; 3]); 16],
        },
    }
}

fn carry(carrier: &mut Carrier, device: &dyn Device) -> Flow {
    carrier.carry(&mut device.side(), |size, cell| device.resize(size, cell))
}

/// Finds what was started in the shell. What made a session of its own and let go of the shell is on
/// its own.
fn gather(pack: &mut Pack, shell: i32) {
    pack.include(in_session(shell));
    pack.gather();
    pack.members.retain(|member| {
        let has_parent = info(member.pid).is_some_and(|info| info.parent != 1);
        has_parent || session(member.pid) == Some(shell)
    });
}

/// A process that the shell or a program in it started, or the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    pid: i32,
    parent: i32,
    group: i32,
    session: Option<i32>,
    program: Option<PathBuf>,
    /// What macOS calls it, also without the file of its program.
    name: String,
}

impl Found {
    fn of(pid: i32) -> Option<Self> {
        let info = info(pid)?;
        Some(Self {
            pid,
            parent: info.parent.cast_signed(),
            group: info.group.cast_signed(),
            session: session(pid),
            program: program(pid),
            name: info.name,
        })
    }

    fn name(&self) -> String {
        let of_file = self.program.as_deref().map(name_of);
        of_file.unwrap_or_else(|| self.name.clone())
    }

    fn is_shell(&self) -> bool {
        match &self.program {
            Some(program) => is_shell(program),
            None => is_name_of_shell(&self.name),
        }
    }
}

/// What runs now, where those of `ran` that still do keep their IDs.
fn recognized(ran: &[Program], runs: Vec<(i32, String)>) -> Vec<Program> {
    let program = |(group, name)| {
        let before = ran.iter().find(|program| program.group == group);
        let id = before.map_or_else(new_id, |program| program.id.clone());
        Program { id, group, name }
    };
    runs.into_iter().map(program).collect()
}

fn programs(shell: i32) -> Vec<(i32, String)> {
    let front = info(shell).and_then(|info| info.front);
    let mut found: Vec<Found> = std::iter::once(shell)
        .chain(children(shell))
        .filter_map(Found::of)
        .collect();
    let groups: Vec<i32> = found.iter().map(|one| one.group).chain(front).collect();
    let others = groups.into_iter().flat_map(in_group).filter_map(Found::of);
    for one in others.collect::<Vec<_>>() {
        if found.iter().all(|known| known.pid != one.pid) {
            found.push(one);
        }
    }
    names(shell, front, &found, Found::is_shell)
}

/// The programs that run in `shell` as [`Shell::ran`] has them, with their groups. `front` is the group that has the
/// keyboard, and `found` are the shell, what it started, and all in the groups of those.
fn names(
    shell: i32,
    front: Option<i32>,
    found: &[Found],
    is_shell: impl Fn(&Found) -> bool,
) -> Vec<(i32, String)> {
    // The parts of a prompt can have a session of their own.
    let jobs = (found.iter())
        .filter(|one| one.parent == shell && one.session == Some(shell))
        .map(|one| one.group);
    let mut groups: Vec<i32> = Vec::new();
    for group in front.into_iter().chain(jobs) {
        if group != shell && !groups.contains(&group) {
            groups.push(group);
        }
    }
    let name = |group: &i32| {
        let of = || found.iter().filter(|one| one.group == *group);
        let first = of().find(|one| one.pid == *group);
        let one = first.or_else(|| of().next());
        one.map(|one| (*group, one.name()))
    };
    let own = found.iter().find(|one| one.pid == shell);
    // It runs another program in its own place.
    let instead = own.filter(|own| !is_shell(own));
    let instead = instead.map(|own| (shell, own.name()));
    instead
        .into_iter()
        .chain(groups.iter().filter_map(name))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::AtomicUsize;

    use redshift_os::group::{exists, lead_session};
    use redshift_os::pty::start_on;
    use redshift_vt::{Key, KeyAction, KeyEvent, Modifiers, OptionKey};

    use super::*;
    use crate::controller::screen::ScreenId;
    use crate::display::Told;
    use crate::line::News;
    use crate::lookout::tests::Gate;
    use redshift_protocol::message::{Input, Typed};

    const PATIENCE: Duration = Duration::from_secs(15);

    impl State {
        pub(crate) fn closes(&self) -> bool {
            self.closes
        }
    }

    impl Shell {
        /// The names of what runs now, whatever was seen last.
        pub(crate) fn programs(&self) -> Vec<String> {
            let pid = {
                let state = self.state();
                state.pid.filter(|_| state.phase == Phase::Runs)
            };
            let runs = pid.map_or_else(Vec::new, programs);
            runs.into_iter().map(|(_, name)| name).collect()
        }

        /// Has one that never began be as if it ran, and no look return.
        pub(crate) fn pretend_to_run(&self) {
            self.state().phase = Phase::Runs;
        }

        /// As if the look that was asked for last had found these.
        pub(crate) fn pretend_to_look(&self, names: &[&str]) {
            let mut state = self.state();
            let runs = (1..).zip(names.iter().map(|name| (*name).to_owned()));
            state.ran = recognized(&state.ran, runs.collect());
            state.looked = state.asked;
        }
    }

    /// Has the tests that open terminals begin, which is not enough by `--ignored` alone.
    const OPENS_TERMINALS: &str = "REDSHIFT_OPEN_TERMINALS";

    /// Stands in for a terminal: what is entered is read as lines.
    struct Socket(File);

    impl Device for Socket {
        fn side(&self) -> &File {
            &self.0
        }

        fn resize(&self, _: Size, _: CellSize) -> Result<()> {
            Ok(())
        }
    }

    /// One that macOS does not return from closing.
    struct Held(Socket);

    impl Device for Held {
        fn side(&self) -> &File {
            self.0.side()
        }

        fn resize(&self, size: Size, cell: CellSize) -> Result<()> {
            self.0.resize(size, cell)
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            std::thread::sleep(PATIENCE * 2);
        }
    }

    fn with_held(command: Command, size: Size, _: CellSize) -> Result<(Box<dyn Device>, Child)> {
        let (socket, child) = with_socket(command, size)?;
        Ok((Box::new(Held(socket)), child))
    }

    /// As [`without_terminal`], in a shell that is the same for everyone and reads no files of the user.
    #[expect(clippy::needless_pass_by_value, reason = "as every `Start`")]
    pub(crate) fn in_plain_shell(
        chosen: Command,
        size: Size,
        cell: CellSize,
    ) -> Result<(Box<dyn Device>, Child)> {
        let mut command = Command::new("/bin/sh");
        if let Some(folder) = chosen.get_current_dir() {
            command.current_dir(folder);
        }
        for (name, value) in chosen.get_envs() {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        without_terminal(command, size, cell)
    }

    /// Reads commands in a session of its own, and knows its size when it starts.
    fn without_terminal(
        command: Command,
        size: Size,
        _: CellSize,
    ) -> Result<(Box<dyn Device>, Child)> {
        let (socket, child) = with_socket(command, size)?;
        Ok((Box::new(socket), child))
    }

    fn with_socket(mut command: Command, size: Size) -> Result<(Socket, Child)> {
        let (own, theirs) = UnixStream::pair()?;
        own.set_nonblocking(true)?;
        command.env("COLUMNS", size.columns.to_string());
        lead_session(&mut command);
        let child = start_on(command, theirs.into())?;
        Ok((Socket(OwnedFd::from(own).into()), child))
    }

    const CONTROL: Modifiers = Modifiers {
        shift: false,
        control: true,
        option: false,
        command: false,
        caps_lock: false,
    };

    /// As a screen of this width does.
    pub(crate) fn show(shell: &Shell, columns: u16) {
        show_at(ScreenId::WINDOW, shell, columns);
    }

    pub(crate) fn show_at(at: ScreenId, shell: &Shell, columns: u16) {
        let mut fit = unseen();
        fit.size.columns = columns;
        shell.line().fit(at, 1, fit);
    }

    fn enter(at: ScreenId, shell: &Shell, text: &str) {
        let input = Input::Text {
            number: 1,
            text: Typed(text.into()),
            is_pasted: false,
        };
        shell.line().enter(at, input);
    }

    fn press(at: ScreenId, shell: &Shell, key: Key, modifiers: Modifiers) {
        let event = KeyEvent {
            key,
            action: KeyAction::Press,
            modifiers,
            text: String::new(),
            alone: None,
            option: OptionKey::Types,
        };
        shell.line().enter(at, Input::Key { event });
    }

    /// Has a shell without a terminal do it. That would make the end of a line of what Return sends.
    pub(crate) fn type_line(shell: &Shell, line: &str) {
        type_line_at(ScreenId::WINDOW, shell, line);
    }

    pub(crate) fn type_line_at(at: ScreenId, shell: &Shell, line: &str) {
        enter(at, shell, line);
        press(at, shell, Key::J, CONTROL);
    }

    struct Tried {
        shell: Shell,
        folder: PathBuf,
        /// Locked while it has a terminal.
        _turn: Option<File>,
    }

    impl Drop for Tried {
        fn drop(&mut self) {
            self.shell.close();
            self.wait();
            self.shell.line().let_go();
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    fn tried(program: &[&str], start: Start) -> Tried {
        in_turn(program, start, Box::new(look), None)
    }

    /// Without the user's settings, and without a main thread to report to.
    fn in_turn(program: &[&str], start: Start, look: Look, turn: Option<File>) -> Tried {
        let folder = std::env::temp_dir().join(format!("redshift-shell-{}", new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut command = Command::new(program[0]);
        command.args(&program[1..]).current_dir(&folder);
        let (shell, carrier) = Shell::with_carrier().unwrap();
        shell.0.reports.store(true, Ordering::Release);
        let theirs = shell.clone();
        std::thread::spawn(move || {
            let report: Report = Arc::new(|| {});
            theirs.supervise("s", command, start, look, carrier, &report);
        });
        Tried {
            shell,
            folder,
            _turn: turn,
        }
    }

    fn plain() -> Tried {
        tried(&["/bin/sh"], without_terminal)
    }

    /// In a terminal, with a size and with its first prompt. Only one is open at a time, however many
    /// threads and programs run the tests.
    fn in_a_terminal() -> Tried {
        assert!(
            std::env::var_os(OPENS_TERMINALS).is_some(),
            "opens a terminal, so it only begins with {OPENS_TERMINALS} set"
        );
        let turn = File::create(std::env::temp_dir().join("redshift-terminal.lock")).unwrap();
        turn.lock().unwrap();
        let tried = in_turn(
            &["/bin/zsh", "-f", "-i"],
            in_terminal,
            Box::new(look),
            Some(turn),
        );
        tried.fit(80);
        tried
    }

    impl Tried {
        /// A program of its own: this one, as macOS lets no copies of those it came with run.
        fn server(&self) -> PathBuf {
            let server = self.folder.join("server");
            std::fs::copy(std::env::current_exe().unwrap(), &server).unwrap();
            server
        }

        fn fit(&self, columns: u16) {
            show(&self.shell, columns);
        }

        fn enter(&self, text: &str) {
            enter(ScreenId::WINDOW, &self.shell, text);
        }

        fn press(&self, key: Key, modifiers: Modifiers) {
            press(ScreenId::WINDOW, &self.shell, key, modifiers);
        }

        /// Has the shell in a terminal do it.
        fn run(&self, line: &str) {
            self.enter(line);
            self.press(Key::Enter, Modifiers::default());
        }

        fn line(&self, line: &str) {
            type_line(&self.shell, line);
        }

        /// What a command wrote into `file`, once it did.
        fn told(&self, file: &str) -> String {
            let file = self.folder.join(file);
            let read = || std::fs::read_to_string(&file).ok();
            until(file.to_str().unwrap(), || {
                assert_eq!(self.shell.state().problem, None);
                read().is_some_and(|text| text.ends_with('\n'))
            });
            read().unwrap().trim().to_owned()
        }

        fn pid(&self, file: &str) -> i32 {
            self.told(file).parse().unwrap()
        }

        fn pid_of_shell(&self) -> i32 {
            self.shell.state().pid.unwrap()
        }

        fn is(&self, phase: Phase) {
            until(&format!("{phase:?}"), || self.shell.state().phase == phase);
        }

        fn wait(&self) {
            let goes_on = |state: &mut State| !matches!(state.phase, Phase::Over | Phase::Stuck);
            let (state, late) = (self.shell.0.ended)
                .wait_timeout_while(self.shell.state(), PATIENCE, goes_on)
                .unwrap_or_else(PoisonError::into_inner);
            let phase = state.phase;
            drop(state);
            assert!(std::thread::panicking() || !late.timed_out(), "{phase:?}");
        }

        fn awaits(&self, programs: &[&str]) {
            until(&format!("{programs:?}"), || {
                self.shell.programs() == programs
            });
        }
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < PATIENCE, "in vain: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_shell_starts_once_when_screens_show_it_and_gets_what_was_typed_before() {
        let tried = plain();
        tried.line("echo \"$COLUMNS $$\" >> started");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(tried.shell.state().phase, Phase::Waits);
        assert!(!tried.shell.is_active() && tried.shell.programs().is_empty());
        // One that goes takes nothing along.
        tried.shell.line().unwatch(ScreenId::WINDOW);
        tried.fit(70);
        tried.fit(90);
        let started = tried.told("started");
        let sizes = [70, 90].map(|columns| format!("{columns} {}", tried.pid_of_shell()));
        assert!(sizes.contains(&started), "{started}");
        tried.line("echo \"$$\" > again");
        assert_eq!(tried.pid("again"), tried.pid_of_shell(), "the same");
        assert_eq!(tried.told("started").lines().count(), 1);
    }

    #[test]
    fn who_asks_what_runs_is_answered_by_a_look_that_began_afterwards() {
        let (returns, waits) = std::sync::mpsc::channel::<()>();
        let made = Arc::new(AtomicUsize::new(0));
        let count = made.clone();
        // What was seen is told once the test says so.
        let look = move |pack: &mut Pack, shell, ends| {
            let seen = look(pack, shell, ends);
            count.fetch_add(1, Ordering::SeqCst);
            let _ = waits.recv();
            seen
        };
        let tried = in_turn(&["/bin/sh"], without_terminal, Box::new(look), None);
        tried.fit(80);
        until("a look", || made.load(Ordering::SeqCst) == 1);
        tried.line("set -m; /bin/sleep 60 & echo $! > job");
        tried.pid("job");
        let asked = tried.shell.ask_look();
        returns.send(()).unwrap();
        // That does not begin before the one before was heard of.
        until("the next look", || made.load(Ordering::SeqCst) == 2);
        assert!(!tried.shell.has_looked(asked) && tried.shell.awaits_look());
        assert_eq!(tried.shell.ran(), []);
        returns.send(()).unwrap();
        until("its end", || tried.shell.has_looked(asked));
        assert!(!tried.shell.ran().is_empty() && !tried.shell.awaits_look());
        drop(returns);
    }

    #[test]
    fn a_shell_is_on_record_with_what_it_runs_until_it_is_over() {
        let tried = plain();
        tried.line("echo $$ > shell; /bin/sleep 60 & echo $! > job");
        tried.fit(80);
        let (shell, job) = (tried.pid("shell"), tried.pid("job"));
        until("the record", || {
            leftovers::recorded(shell).is_some_and(|all| all.contains(&shell) && all.contains(&job))
        });
        tried.shell.close();
        tried.is(Phase::Over);
        until("its end", || leftovers::recorded(shell).is_none());
    }

    #[test]
    fn one_that_never_started_is_over_at_once() {
        let tried = plain();
        tried.line("echo > started");
        tried.shell.close();
        tried.is(Phase::Over);
        assert!(!tried.folder.join("started").exists());
        let state = tried.shell.state();
        assert!(state.problem.is_none() && state.failure.is_none());
    }

    #[test]
    fn closing_ends_what_was_started_but_not_what_let_go() {
        let tried = plain();
        tried.fit(80);
        tried.line("/bin/sleep 51 & echo $! > job; (/bin/sleep 52 & echo $! > loose)");
        tried.line("nohup /bin/sleep 53 >/dev/null 2>&1 & echo $! > nohup");
        tried.line("/usr/bin/perl -MPOSIX -e 'fork and exit; setsid; open F, \">daemon\"; print F \"$$\\n\"; close F; exec \"/bin/sleep\", 55' &");
        let pids = ["job", "loose", "nohup"].map(|file| tried.pid(file));
        let daemon = tried.pid("daemon");
        assert!(pids.into_iter().all(exists));
        until("the end of who started it", || {
            info(daemon).is_some_and(|info| info.parent == 1)
        });
        tried.shell.close();
        tried.wait();
        assert_eq!(tried.shell.state().phase, Phase::Over);
        until("the end of all", || !pids.into_iter().any(exists));
        assert!(tell(daemon, Signal::Kill), "it runs");
    }

    #[test]
    fn a_shell_that_does_not_listen_does_not_get_to_its_next_command() {
        let tried = plain();
        tried.fit(80);
        tried.line("trap '' HUP; echo > ready; /bin/sleep 57; echo > next");
        tried.told("ready");
        tried.shell.close();
        tried.is(Phase::Over);
        assert!(!tried.folder.join("next").exists());
    }

    #[test]
    fn a_terminal_that_cannot_be_closed_holds_nothing_up() {
        let tried = tried(&["/bin/sh"], with_held);
        tried.fit(80);
        tried.is(Phase::Runs);
        tried.shell.close();
        tried.is(Phase::Over);
    }

    #[test]
    fn the_shell_ends_after_what_it_started() {
        let tried = plain();
        tried.fit(80);
        tried.line("trap 'echo shell >> order; exit' HUP");
        tried.line(
            "/bin/sh -c 'trap \"/bin/sleep 0.3; echo job >> order; exit\" HUP; echo > ready; \
             while :; do /bin/sleep 0.05; done' & wait",
        );
        tried.told("ready");
        tried.shell.close();
        tried.is(Phase::Over);
        assert_eq!(tried.told("order"), "job\nshell");
    }

    #[test]
    fn a_shell_hears_of_the_end_also_if_something_had_to_be_killed() {
        let tried = plain();
        tried.fit(80);
        tried.line("trap 'echo shell > order; exit' HUP");
        tried.line("nohup /bin/sleep 58 >/dev/null 2>&1 & echo $! > nohup; wait; echo > next");
        let nohup = tried.pid("nohup");
        tried.shell.close();
        tried.is(Phase::Over);
        assert_eq!(tried.told("order"), "shell");
        assert!(!exists(nohup) && !tried.folder.join("next").exists());
    }

    #[test]
    fn a_shell_does_not_get_to_its_next_command_when_the_one_before_is_ended() {
        let tried = plain();
        tried.fit(80);
        tried.line("echo > ready; /bin/sleep 59; echo > next");
        tried.told("ready");
        tried.shell.close();
        tried.is(Phase::Over);
        assert!(!tried.folder.join("next").exists());
    }

    #[test]
    fn the_shell_ends_last_and_the_terminal_is_closed_before_giving_up() {
        let seconds = Duration::from_secs;
        let mut ending = Ending::default();
        let mut next = |elapsed, left, is_open| ending.next(elapsed, left, is_open, || true);
        assert_eq!(next(seconds(0), Left::More, true), End::HangUpOthers);
        assert_eq!(next(seconds(1), Left::More, true), End::Wait);
        assert_eq!(next(seconds(5), Left::More, true), End::KillOthers);
        assert_eq!(next(seconds(5), Left::More, true), End::Wait);
        let last = seconds(5) + SHELL_LAST;
        assert_eq!(next(last, Left::More, true), End::HangUpShell);
        assert_eq!(next(last, Left::More, true), End::Wait);
        assert_eq!(next(last + SHELL_GRACE, Left::More, true), End::KillAll);
        assert_eq!(next(last + SHELL_GRACE, Left::Shell, true), End::Wait);
        assert_eq!(next(seconds(7), Left::Shell, true), End::LetGo);
        assert_eq!(next(seconds(8), Left::Shell, false), End::Wait);
        assert_eq!(next(seconds(9), Left::Shell, false), End::GiveUp);

        let mut ending = Ending::default();
        let mut next = |elapsed, left| ending.next(elapsed, left, true, || true);
        assert_eq!(next(seconds(0), Left::Shell), End::HangUpShell, "at once");
        assert_eq!(next(seconds(4), Left::Shell), End::Wait);
        assert_eq!(next(seconds(5), Left::Shell), End::KillAll, "it had time");
        assert_eq!(next(seconds(7), Left::Shell), End::LetGo);
        assert_eq!(next(seconds(7), Left::Nothing), End::Ended, "that helped");
    }

    #[test]
    fn the_shell_is_told_once_the_others_have_let_go() {
        let seconds = Duration::from_secs;
        let mut ending = Ending::default();
        let mut next = |elapsed, left| ending.next(elapsed, left, true, || true);
        assert_eq!(next(seconds(0), Left::More), End::HangUpOthers);
        assert_eq!(next(seconds(1), Left::Shell), End::Wait, "only just");
        assert_eq!(next(seconds(2), Left::More), End::Wait, "another one");
        assert_eq!(next(seconds(3), Left::Shell), End::Wait);
        assert_eq!(next(seconds(3) + SETTLED, Left::Shell), End::HangUpShell);
        // What it starts as it ends has time too.
        assert_eq!(next(seconds(4), Left::More), End::Wait);
        assert_eq!(next(seconds(5), Left::More), End::KillOthers);
        assert_eq!(next(seconds(5), Left::Shell), End::Wait);
        let again = seconds(5) + SETTLED;
        assert_eq!(next(again, Left::Shell), End::HangUpShell, "it was held");
        assert_eq!(next(again + SHELL_GRACE, Left::Shell), End::KillAll);
    }

    #[test]
    fn a_shell_that_ignores_the_end_of_its_terminal_stays_held_until_it_is_killed() {
        let seconds = Duration::from_secs;
        let mut ending = Ending::default();
        let mut next = |elapsed, left| ending.next(elapsed, left, true, || false);
        assert_eq!(next(seconds(0), Left::More), End::HangUpOthers);
        assert_eq!(next(seconds(1), Left::Shell), End::Wait);
        assert_eq!(next(seconds(2), Left::Shell), End::Wait);
        assert_eq!(next(seconds(5), Left::Shell), End::KillAll);
    }

    #[test]
    fn no_shell_is_left_held() {
        const LOOKS: u32 = 10;
        for (seen, hears) in (0..1_u32 << LOOKS).flat_map(|seen| [(seen, true), (seen, false)]) {
            let (mut ending, mut is_open, mut is_held) = (Ending::default(), true, false);
            let mut was_killed = false;
            for look in 0.. {
                let left = if seen >> (look % LOOKS) & 1 == 0 {
                    Left::Shell
                } else {
                    Left::More
                };
                // Some looks take long.
                let elapsed = Duration::from_millis(170) * (look + look / 4 * 2);
                match ending.next(elapsed, left, is_open, || hears) {
                    End::HangUpOthers | End::KillOthers => is_held = true,
                    End::HangUpShell => is_held = false,
                    End::KillAll => (is_held, was_killed) = (false, true),
                    End::LetGo => is_open = false,
                    End::Wait => {}
                    End::GiveUp => break,
                    End::Ended => unreachable!("the shell is there"),
                }
                assert!(elapsed < Duration::from_secs(20), "{seen:b}");
            }
            assert!(was_killed && !is_held, "{seen:b}, {hears}");
        }
    }

    /// One where looks can be held up.
    fn with_gate() -> (Tried, Gate) {
        let gate = Gate::default();
        let theirs = gate.clone();
        let look = move |pack: &mut Pack, shell, ends| {
            theirs.pass();
            look(pack, shell, ends)
        };
        let tried = in_turn(&["/bin/sh"], without_terminal, Box::new(look), None);
        tried.fit(80);
        (tried, gate)
    }

    #[test]
    fn a_look_that_does_not_return_holds_up_neither_the_user_nor_quitting() {
        let (tried, gate) = with_gate();
        let (tell, shown) = std::sync::mpsc::channel();
        let tell = move |news| {
            if let News::Shows(_, Told::Bytes(bytes)) = news {
                let _ = tell.send(String::from_utf8_lossy(&bytes).into_owned());
            }
        };
        (tried.shell.line()).watch(ScreenId::WINDOW, Box::new(tell));
        tried.line("trap 'echo > heard' HUP; echo $$ > shell");
        tried.told("shell");
        gate.set(true);
        let count = gate.count();
        until("a look", || gate.count() > count);
        let mut all = String::new();
        for number in 0..5 {
            tried.line(&format!("echo it-is-{number}"));
            while !all.contains(&format!("it-is-{number}")) {
                all += &shown.recv_timeout(PATIENCE).expect("what was written");
            }
        }
        assert_eq!(gate.count(), count + 1, "none began meanwhile");
        // It only hears of signals between commands.
        tried.line("until test -e heard; do /bin/sleep 0.1; done");

        tried.shell.close();
        tried.told("heard");
        assert!(!tried.shell.wait(), "nobody saw it end");
        assert_eq!(tried.shell.state().phase, Phase::Stuck);
        until("its end", || exit_of(tried.pid("shell")).is_some());
        assert_eq!(tried.shell.state().phase, Phase::Stuck, "nobody saw it");
        gate.set(false);
        tried.is(Phase::Over);
    }

    #[test]
    fn the_shell_ends_last_also_if_a_look_returned_late() {
        let (tried, gate) = with_gate();
        tried.line("trap 'echo shell >> order; exit' HUP");
        tried.line("/bin/sh -c 'trap \"echo job >> order; exit\" HUP; echo > ready; while :; do /bin/sleep 0.05; done' & wait");
        tried.told("ready");
        // What is seen is from before it was closed.
        gate.set(true);
        let count = gate.count();
        until("a look", || gate.count() > count);
        tried.shell.close();
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(tried.shell.state().phase, Phase::Ends);
        gate.set(false);
        tried.is(Phase::Over);
        assert_eq!(tried.told("order"), "job\nshell");
    }

    #[test]
    fn a_failure_is_kept_only_if_it_came_soon_and_nobody_asked_for_it() {
        for (line, wanted) in [("exit 3", Some(Exit::Code(3))), ("exit", None)] {
            let tried = plain();
            tried.fit(80);
            tried.line(line);
            tried.is(Phase::Over);
            assert_eq!(tried.shell.state().failure, wanted, "{line}");
        }
        let tried = plain();
        tried.fit(80);
        tried.is(Phase::Runs);
        tried.shell.close();
        tried.is(Phase::Over);
        assert_eq!(tried.shell.state().failure, None, "it was closed");
        let missing = self::tried(&["/nowhere/shell"], without_terminal);
        missing.fit(80);
        missing.is(Phase::Over);
        assert!(missing.shell.state().problem.is_some());
    }

    #[test]
    fn what_runs_is_told_from_a_shell_that_waits() {
        const SHELL: i32 = 10;
        let is_shell = |one: &Found| one.name() == "zsh";
        let one = |pid, parent, group, session, program: &str| Found {
            pid,
            parent,
            group,
            session: Some(session),
            program: Path::new(program).is_absolute().then(|| program.into()),
            name: program.to_owned(),
        };
        let own = one(SHELL, 1, SHELL, SHELL, "/bin/zsh");
        let told = |front, others: &[Found]| {
            let found = [std::slice::from_ref(&own), others].concat();
            let all = names(SHELL, Some(front), &found, is_shell);
            all.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
        };
        let none: [&str; 0] = [];
        assert_eq!(told(SHELL, &[]), none);
        let vim = one(20, SHELL, 20, SHELL, "/usr/bin/vim");
        let server = one(30, SHELL, 30, SHELL, "/usr/bin/node");
        let both = [server.clone(), vim.clone()];
        assert_eq!(told(20, &both), ["vim", "node"], "the one in front first");
        assert_eq!(told(SHELL, &both), ["node", "vim"], "in the background");
        let prompt = one(40, SHELL, 40, 40, "/usr/bin/gitstatusd");
        assert_eq!(told(SHELL, &[prompt]), none, "it has a session of its own");
        let loose = one(50, 1, 50, SHELL, "/bin/sleep");
        assert_eq!(told(SHELL, &[loose]), none, "it was let go of");
        // The first of a pipeline has ended.
        let less = one(61, SHELL, 60, SHELL, "/usr/bin/less");
        assert_eq!(told(60, &[less]), ["less"]);
        let gone = one(70, SHELL, 70, SHELL, "server");
        assert_eq!(told(70, &[gone]), ["server"], "its file was deleted");
        assert_eq!(told(80, &[]), none, "nothing is left of the one in front");
        // `exec`
        let own = one(SHELL, 1, SHELL, SHELL, "/bin/cat");
        let all = names(SHELL, Some(SHELL), &[own], is_shell);
        assert_eq!(all, [(SHELL, "cat".to_owned())]);
        for (name, runs) in [("zsh", 0), ("server", 1)] {
            let own = one(SHELL, 1, SHELL, SHELL, name);
            let all = names(SHELL, Some(SHELL), &[own], is_shell);
            assert_eq!(all.len(), runs, "{name}, whose file was deleted");
        }
    }

    #[test]
    fn closing_ends_a_program_whose_file_was_gone_before_it_was_seen() {
        let tried = plain();
        let server = tried.server();
        tried.fit(80);
        tried.line("set -m; echo > ready; until test -e go; do /bin/sleep 0.1; done");
        tried.line("./server --ignored --exact admit::tests::waits > said & echo $! > job");
        tried.told("ready");
        let job = {
            // Nobody looks meanwhile.
            let _state = tried.shell.state();
            std::fs::write(tried.folder.join("go"), "").unwrap();
            let read = |file| std::fs::read_to_string(tried.folder.join(file)).unwrap_or_default();
            until("its start", || read("said").contains("running"));
            std::fs::remove_file(&server).unwrap();
            until("its ID", || read("job").ends_with('\n'));
            read("job").trim().parse().unwrap()
        };
        assert!(info(job).is_some() && program(job).is_none());
        tried.shell.close();
        tried.is(Phase::Over);
        assert!(info(job).is_none(), "it runs on");
    }

    #[test]
    fn a_program_runs_on_without_its_file() {
        let tried = plain();
        let server = tried.server();
        tried.fit(80);
        tried.line("set -m; ./server --ignored --exact admit::tests::waits > said &");
        tried.awaits(&["server"]);
        let said = || std::fs::read_to_string(tried.folder.join("said")).unwrap();
        until("its start, for which it needs its file", || {
            said().contains("running")
        });
        until("a look", || !tried.shell.ran().is_empty());
        let before = tried.shell.ran();
        std::fs::remove_file(&server).unwrap();
        assert_eq!(program(before[0].group), None, "its file is not known");
        assert_eq!(tried.shell.programs(), ["server"]);
        let look = tried.shell.ask_look();
        until("a look without its file", || tried.shell.has_looked(look));
        assert_eq!(tried.shell.ran(), before, "it and nothing else");
        std::thread::sleep(LOOK * 2);
        assert_eq!(tried.shell.ran()[0].id, before[0].id);
    }

    #[test]
    fn a_program_keeps_its_id_until_it_ends() {
        let first = recognized(&[], vec![(7, "sleep".into())]);
        let both = recognized(&first, vec![(8, "vim".into()), (7, "sleep".into())]);
        assert_eq!(both[1], first[0]);
        assert_ne!(both[0].id, first[0].id);
        let none = recognized(&both, Vec::new());
        let again = recognized(&none, vec![(7, "sleep".into())]);
        assert_ne!(again[0].id, first[0].id, "another one");
    }

    #[test]
    fn the_command_has_what_programs_need_and_nothing_of_the_host() {
        let command = command(Path::new("/work"), Path::new("/project"), Some(4100));
        assert_eq!(command.get_current_dir(), Some(Path::new("/work")));
        let set = |name: &str| {
            let mut all = command.get_envs();
            all.find(|(other, _)| *other == name)
                .and_then(|(_, value)| value)
        };
        for (name, value) in [
            ("REDSHIFT_PROJECT", "/project"),
            ("REDSHIFT_PORT", "4100"),
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
            ("TERM_PROGRAM", "Redshift"),
        ] {
            assert_eq!(set(name), Some(value.as_ref()), "{name}");
        }
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy().into_owned();
            let is_own = text.starts_with(OWN_VARIABLES) && text != reach::MARK;
            if is_own && !["REDSHIFT_PROJECT", "REDSHIFT_PORT"].contains(&&*text) {
                assert!(
                    command
                        .get_envs()
                        .any(|(other, value)| other == name && value.is_none())
                );
            }
        }
    }

    #[test]
    #[ignore = "opens a terminal"]
    fn a_shell_has_a_terminal_of_the_right_size() {
        let tried = in_a_terminal();
        tried.run("stty size > size; tty > tty");
        assert_eq!(tried.told("size"), "24 80");
        assert!(tried.told("tty").starts_with("/dev/ttys"));
        tried.fit(132);
        tried.run("stty size > wide");
        assert_eq!(tried.told("wide"), "24 132");
    }

    #[test]
    #[ignore = "opens a terminal"]
    fn a_program_is_answered_by_the_terminal() {
        let tried = in_a_terminal();
        tried.run("printf '\\e[2J\\e[5;7H\\e[6n'; read -rs -d R place; echo ${place#*\\[} > place");
        assert_eq!(tried.told("place"), "5;7");
    }

    #[test]
    #[ignore = "opens a terminal"]
    fn what_runs_in_a_terminal_is_told_from_a_shell_that_waits() {
        let tried = in_a_terminal();
        tried.run("echo > ready");
        tried.told("ready");
        tried.awaits(&[]);
        tried.run("/bin/sleep 50");
        tried.awaits(&["sleep"]);
        tried.press(Key::Z, CONTROL);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(tried.shell.programs(), ["sleep"], "it was stopped");
        tried.run("kill %1; /bin/cat");
        tried.awaits(&["cat"]);
        tried.press(Key::C, CONTROL);
        tried.awaits(&[]);
        tried.run("/bin/sleep 50 &");
        tried.awaits(&["sleep"]);
        tried.run("kill %1; (/bin/sleep 50 & echo $! > loose)");
        let loose = tried.pid("loose");
        tried.awaits(&[]);
        assert!(exists(loose), "but it is let go of");
        tried.run("exec /bin/bash --norc");
        tried.run("echo > bash");
        tried.told("bash");
        tried.awaits(&[]);
        tried.run("exec /bin/cat");
        tried.awaits(&["cat"]);
    }

    #[test]
    #[ignore = "opens a terminal"]
    fn closing_ends_all_that_was_started_in_a_terminal() {
        let tried = in_a_terminal();
        tried.run("/bin/sleep 51 & echo $! > job; (/bin/sleep 52 & echo $! > loose)");
        tried.run("nohup /bin/sleep 53 >/dev/null 2>&1 & echo $! > nohup");
        let pids = ["job", "loose", "nohup"].map(|file| tried.pid(file));
        // It is looked at once a second.
        std::thread::sleep(LOOK * 2);
        assert!(pids.into_iter().all(exists));
        tried.shell.close();
        tried.wait();
        assert!(!tried.shell.is_active() && !pids.into_iter().any(exists));
    }

    #[test]
    #[ignore = "opens a terminal"]
    fn a_shell_that_the_user_leaves_is_over() {
        let tried = in_a_terminal();
        tried.run("/bin/sleep 54 & echo $! > job");
        let job = tried.pid("job");
        // The first is refused, as a job runs.
        tried.run("exit");
        tried.run("exit");
        tried.is(Phase::Over);
        assert!(!exists(job));
    }

    #[test]
    #[ignore = "opens a terminal"]
    fn what_was_never_seen_is_ended_too() {
        let tried = in_a_terminal();
        // All at once, so that nothing looks in between.
        tried.run("(/bin/sleep 56 & echo $! > loose); exit");
        let loose = tried.pid("loose");
        tried.is(Phase::Over);
        assert!(!exists(loose));
    }

    #[test]
    #[ignore = "opens a terminal"]
    fn a_daemon_goes_on() {
        let tried = in_a_terminal();
        tried.run("/usr/bin/perl -MPOSIX -e 'fork and exit; setsid; $|=1; print \"$$\\n\"; exec \"/bin/sleep\", 55' > daemon");
        let daemon = tried.pid("daemon");
        std::thread::sleep(LOOK * 2);
        tried.shell.close();
        tried.wait();
        assert!(tell(daemon, Signal::Kill), "it runs");
    }

    #[test]
    #[ignore = "opens a terminal"]
    fn a_flood_leaves_room_for_the_keyboard() {
        let tried = in_a_terminal();
        tried.run("/usr/bin/yes");
        tried.awaits(&["yes"]);
        std::thread::sleep(Duration::from_millis(300));
        tried.press(Key::C, CONTROL);
        tried.awaits(&[]);
    }

    #[test]
    #[ignore = "opens a terminal"]
    fn a_long_paste_arrives_whole() {
        let tried = in_a_terminal();
        tried.run("stty raw -echo; echo > ready; /usr/bin/head -c 300000 | /usr/bin/wc -c > count; stty sane");
        tried.told("ready");
        tried.enter(&"x".repeat(300_000));
        assert_eq!(tried.told("count"), "300000");
    }

    #[test]
    fn a_shell_that_waits_for_leftovers_does_not_begin_when_the_host_ends() {
        leftovers::testing::run_alone("shell::tests::waits_while_the_host_ends");
    }

    #[test]
    #[ignore = "it is run by the test above"]
    fn waits_while_the_host_ends() {
        if !leftovers::testing::is_alone() {
            return;
        }
        leftovers::testing::hold_up();
        let (shell, carrier) = Shell::with_carrier().unwrap();
        shell.0.reports.store(true, Ordering::Release);
        let theirs = shell.clone();
        let (command, report): (_, Report) = (Command::new("/bin/sh"), Arc::new(|| {}));
        std::thread::spawn(move || {
            let start: Start = |_, _, _| Err(std::io::Error::other("it begins"));
            theirs.supervise("s", command, start, Box::new(look), carrier, &report);
        });
        show(&shell, 80);
        assert!(leftovers::let_nothing_begin());
        assert!(shell.wait(), "it is over without being closed");
        assert_eq!(shell.state().problem, None);
        shell.line().let_go();
    }
}
