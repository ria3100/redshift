// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Runs a command of a project in the user's login shell, each on a thread of its own that reads
//! what it writes and ends all that it started. Another one looks for that.

use std::io::{PipeReader, Read as _, pipe};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use redshift_core::operation::{Course, Exit, Kind, Phase, Step, Stop};
use redshift_core::output::Output;
use redshift_os::group::{self, Pack, Signal, exit_of, lead_group};
use redshift_os::on_main;
use redshift_os::shell::login_shell;
use redshift_os::wait::has_input;

use crate::leftovers::{self, KeptGroup};
use crate::lookout::Lookout;
use crate::shell::Shell;

const POLL: Duration = Duration::from_millis(50);
/// Between looks at the processes of a command that runs.
const LOOK: Duration = Duration::from_secs(1);
/// The same once its shell has ended.
const LAST_LOOK: Duration = Duration::from_millis(200);
/// Between reports of new output.
const REPORT: Duration = Duration::from_millis(200);
const CHUNK: usize = 64 * 1024;
/// Chunks read before the rest is looked after.
const MOST_CHUNKS: usize = 16;

/// The user's login shell with `command`, with nothing to read.
pub(crate) fn shell(command: &str, folder: &Path, project: &Path, port: Option<u16>) -> Command {
    let mut shell = login_shell(command);
    shell
        .current_dir(folder)
        .env("REDSHIFT_PROJECT", project)
        .stdin(Stdio::null());
    give_port(&mut shell, port);
    shell
}

/// Tells `command` the first port of its session, and nothing of one that this process was given.
pub(crate) fn give_port(command: &mut Command, port: Option<u16>) {
    match port {
        Some(port) => command.env("REDSHIFT_PORT", port.to_string()),
        None => command.env_remove("REDSHIFT_PORT"),
    };
}

/// Whether nothing on this Mac listens on `port`.
pub(crate) fn is_free(port: u16) -> bool {
    // Each on its own: one address can be taken while another is free.
    let addresses: [SocketAddr; 4] = [
        (Ipv4Addr::UNSPECIFIED, port).into(),
        (Ipv4Addr::LOCALHOST, port).into(),
        (Ipv6Addr::UNSPECIFIED, port).into(),
        (Ipv6Addr::LOCALHOST, port).into(),
    ];
    addresses
        .into_iter()
        .all(|address| match TcpListener::bind(address) {
            Ok(_) => true,
            Err(error) => error.kind() != std::io::ErrorKind::AddrInUse,
        })
}

/// Something that was told to stop.
pub(crate) enum Stopping {
    Run(Run),
    Shell(Shell),
}

impl Stopping {
    /// Waits for its end. Returns `false` if it cannot be stopped.
    pub(crate) fn wait(&self) -> bool {
        match self {
            Self::Run(run) => run.wait(),
            Self::Shell(shell) => shell.wait(),
        }
    }
}

pub(crate) struct Order {
    pub(crate) session: String,
    pub(crate) name: String,
    pub(crate) command: String,
    pub(crate) kind: Kind,
    pub(crate) folder: PathBuf,
    pub(crate) project: PathBuf,
    pub(crate) port: Option<u16>,
}

pub(crate) struct State {
    pub(crate) output: Output,
    pub(crate) course: Course,
    /// Why it did not start.
    pub(crate) problem: Option<String>,
    pub(crate) took: Option<Duration>,
    stops: bool,
}

struct Shared {
    state: Mutex<State>,
    ended: Condvar,
    /// A report is on its way to the main thread.
    reports: AtomicBool,
}

/// A command that was started. It goes on when this is dropped.
#[derive(Clone)]
pub(crate) struct Run(Arc<Shared>);

impl Run {
    fn new(kind: Kind) -> Self {
        Self(Arc::new(Shared {
            state: Mutex::new(State {
                output: Output::default(),
                course: Course::new(kind),
                problem: None,
                took: None,
                stops: false,
            }),
            ended: Condvar::new(),
            reports: AtomicBool::new(false),
        }))
    }

    /// `report` is called on the main thread after something changed.
    pub(crate) fn start(order: Order, report: impl Fn() + Send + Sync + 'static) -> Self {
        let run = Self::new(order.kind);
        let theirs = run.clone();
        crate::work::spawn(move || {
            let report: Arc<dyn Fn() + Send + Sync> = Arc::new(report);
            theirs.supervise(&order, Box::new(look), &report);
        });
        run
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn is_active(&self) -> bool {
        self.state().course.is_active()
    }

    pub(crate) fn stop(&self) {
        let mut state = self.state();
        state.stops = true;
        state.course.stop();
    }

    /// Waits until all of it has ended, or it is clear that it does not. Returns whether it has.
    /// It has to be told to stop before.
    pub(crate) fn wait(&self) -> bool {
        let goes_on =
            |state: &mut State| !matches!(state.course.phase(), Phase::Over | Phase::Stuck);
        let state = (self.0.ended)
            .wait_while(self.state(), goes_on)
            .unwrap_or_else(PoisonError::into_inner);
        !state.course.is_active()
    }

    fn supervise(&self, order: &Order, look: Look, report: &Arc<dyn Fn() + Send + Sync>) {
        // One of an earlier launch may have the port.
        let may_begin = leftovers::wait();
        let began = Instant::now();
        if may_begin && !self.state().stops {
            match start(order) {
                Ok((child, reader)) => self.follow(order, child, reader, look, report),
                Err(error) => self.state().problem = Some(error.to_string()),
            }
        }
        let mut state = self.state();
        state.course.all_ended();
        state.took = Some(began.elapsed());
        drop(state);
        self.0.ended.notify_all();
        self.report(report);
    }

    fn report(&self, report: &Arc<dyn Fn() + Send + Sync>) {
        if self.0.reports.swap(true, Ordering::AcqRel) {
            return;
        }
        let (shared, report) = (self.0.clone(), report.clone());
        on_main(move || {
            shared.reports.store(false, Ordering::Release);
            report();
        });
    }

    /// Until all that the command started has ended.
    fn follow(
        &self,
        order: &Order,
        mut child: Child,
        reader: PipeReader,
        look: Look,
        report: &Arc<dyn Fn() + Send + Sync>,
    ) {
        let Ok(group) = i32::try_from(child.id()) else {
            return;
        };
        let mut reader = Some(reader);
        let mut kept = KeptGroup::new(&order.session, &order.name, group);
        let mut lookout = Lookout::new(group, look, || {});
        let mut stop: Option<(Instant, Stop)> = None;
        let mut has_exit = false;
        let mut reported: Option<Instant> = None;
        let mut changed = false;
        loop {
            changed |= self.read(&mut reader);
            // The process is not waited for until its group is empty: nobody else gets its ID.
            if !has_exit && let Some(exit) = exit_of(group) {
                has_exit = true;
                lookout.leader_ended();
                self.state().course.shell_ended(match exit {
                    group::Exit::Code(code) => Exit::Code(code),
                    group::Exit::Signal(signal) => Exit::Signal(signal),
                });
                changed = true;
                reported = None;
            }
            let stops = std::mem::take(&mut self.state().stops);
            if stops && stop.is_none() {
                stop = Some((Instant::now(), Stop::default()));
            }
            let seen = lookout.seen();
            let runs = seen.as_ref().is_none_or(|seen| !seen.is_over());
            if let Some((began, order)) = &mut stop {
                if seen.is_some() || lookout.is_late() {
                    match order.next(began.elapsed(), runs) {
                        Step::Terminate => lookout.tell(Signal::End),
                        Step::Kill => lookout.tell(Signal::Kill),
                        Step::Wait => {}
                        Step::Ended => break,
                        Step::GiveUp => {
                            stop = None;
                            self.state().course.gave_up();
                            self.0.ended.notify_all();
                            changed = true;
                        }
                    }
                }
            } else if let Some(seen) = seen {
                if let Some(kept) = &mut kept {
                    kept.update(&seen.members);
                }
                if !runs {
                    break;
                }
            }
            let pause = match (&stop, has_exit) {
                (Some(_), _) => POLL,
                (None, true) => LAST_LOOK,
                (None, false) => LOOK,
            };
            lookout.go_on(pause, stop.is_some());
            if changed && reported.is_none_or(|at| at.elapsed() >= REPORT) {
                changed = false;
                reported = Some(Instant::now());
                self.report(report);
            }
        }
        while self.read(&mut reader) {}
        let _ = child.wait();
    }

    /// Reads what there is, and waits a moment if there is nothing. Returns whether there was
    /// something.
    fn read(&self, reader: &mut Option<PipeReader>) -> bool {
        let Some(pipe) = reader else {
            std::thread::sleep(POLL);
            return false;
        };
        let mut chunk = vec![0; CHUNK];
        for number in 0..MOST_CHUNKS {
            let wait = if number == 0 { POLL } else { Duration::ZERO };
            if !has_input(pipe, Some(wait)).unwrap_or_default() {
                return number > 0;
            }
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => {
                    *reader = None;
                    return number > 0;
                }
                Ok(length) => self.state().output.push(&chunk[..length]),
            }
        }
        true
    }
}

/// Finds what the command started, with the pack of its group. A process that left while that is not
/// being ended is on its own.
type Look = Box<dyn Fn(&mut Pack, bool) + Send>;

fn look(pack: &mut Pack, ends: bool) {
    if ends {
        pack.gather();
    } else {
        pack.look();
    }
}

fn start(order: &Order) -> std::io::Result<(Child, PipeReader)> {
    // One pipe for both, so that the lines keep their order.
    let (reader, writer) = pipe()?;
    let mut command = shell(&order.command, &order.folder, &order.project, order.port);
    command.stdout(writer.try_clone()?).stderr(writer);
    let child = lead_group(&mut command).spawn()?;
    Ok((child, reader))
}

#[cfg(test)]
mod tests {
    use redshift_core::operation::Outcome;

    use super::*;
    use crate::lookout::tests::Gate;

    /// Runs `command` as [`Run::start`] does, without a main thread to report to.
    fn run(command: &str) -> Run {
        run_with(command, Box::new(look))
    }

    fn run_with(command: &str, look: Look) -> Run {
        let run = Run::new(Kind::Ends);
        run.0.reports.store(true, Ordering::Release);
        let theirs = run.clone();
        let order = Order {
            session: "s".into(),
            name: "Test".into(),
            command: command.into(),
            kind: Kind::Ends,
            folder: std::env::temp_dir(),
            project: "/project".into(),
            port: Some(20_010),
        };
        std::thread::spawn(move || {
            let report: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
            theirs.supervise(&order, look, &report);
        });
        run
    }

    fn until(run: &Run, done: impl Fn(&State) -> bool) {
        let began = Instant::now();
        while !done(&run.state()) {
            assert!(
                began.elapsed() < Duration::from_secs(20),
                "it takes too long"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn outcome(run: &Run) -> Option<Outcome> {
        assert!(run.wait(), "it ends");
        run.state().course.outcome()
    }

    /// The process IDs that the command writes, one in each line.
    fn pids(run: &Run, count: usize) -> Vec<i32> {
        until(run, |state| state.output.end() >= count as u64);
        let lines = run.state().output.lines_from(0);
        lines.iter().map(|line| line.parse().unwrap()).collect()
    }

    fn is_alive(pid: i32) -> bool {
        group::exists(pid)
    }

    #[test]
    fn a_port_of_the_host_is_not_passed_on() {
        let given = |port| {
            let mut command = Command::new("true");
            command.env("REDSHIFT_PORT", "1");
            give_port(&mut command, port);
            let port = command.get_envs().next().unwrap().1;
            port.map(|port| port.to_str().unwrap().to_owned())
        };
        assert_eq!(given(Some(20_010)).as_deref(), Some("20010"));
        assert_eq!(given(None), None);
    }

    #[test]
    fn a_command_has_its_surroundings_and_a_result() {
        let done = run("read x; echo \"$REDSHIFT_PROJECT $REDSHIFT_PORT\"; echo bad >&2; exit 3");
        assert_eq!(outcome(&done), Some(Outcome::Failed));
        let state = done.state();
        assert_eq!(state.course.exit(), Some(Exit::Code(3)));
        let lines = state.output.lines_from(0);
        assert!(
            lines.ends_with(&["/project 20010".into(), "bad".into()]),
            "{lines:?}"
        );
    }

    #[test]
    fn stopping_ends_what_the_command_started() {
        let run = run("/bin/sleep 60 & echo $!; (/bin/sleep 60 & echo $!; wait) & wait");
        let children = pids(&run, 2);
        assert!(children.iter().all(|pid| is_alive(*pid)));
        run.stop();
        assert_eq!(outcome(&run), Some(Outcome::Stopped));
        assert!(!children.iter().any(|pid| is_alive(*pid)), "{children:?}");
    }

    #[test]
    fn a_command_goes_on_as_long_as_its_children() {
        let run = run("/bin/sleep 60 & echo $!; exit 0");
        let children = pids(&run, 1);
        until(&run, |state| state.course.phase() == Phase::Lingers);
        assert!(is_alive(children[0]) && run.is_active());
        run.stop();
        assert_eq!(outcome(&run), Some(Outcome::Done), "it came to a result");
        assert!(!is_alive(children[0]));
    }

    #[test]
    fn a_command_that_does_not_listen_is_killed() {
        let run = run("trap '' TERM; echo $$; while :; do /bin/sleep 0.1; done");
        let shell = pids(&run, 1);
        run.stop();
        assert_eq!(outcome(&run), Some(Outcome::Stopped));
        assert!(!is_alive(shell[0]));
    }

    #[test]
    fn a_look_that_does_not_return_holds_up_neither_what_is_written_nor_quitting() {
        let gate = Gate::default();
        gate.set(true);
        let theirs = gate.clone();
        let look = move |pack: &mut Pack, ends| {
            theirs.pass();
            look(pack, ends);
        };
        let script = "for number in 1 2 3 4 5; do echo $number; /bin/sleep 0.1; done; \
            /bin/sleep 60 & echo $!; wait";
        let run = run_with(script, Box::new(look));
        let child = pids(&run, 6)[5];
        assert_eq!(gate.count(), 1, "one that does not return");
        run.stop();
        assert!(!run.wait(), "nobody saw it end");
        assert_eq!(run.state().course.phase(), Phase::Stuck);
        assert_eq!(gate.count(), 1);
        gate.set(false);
        until(&run, |state| state.course.phase() == Phase::Over);
        assert!(!is_alive(child));
    }

    #[test]
    fn a_flood_can_be_stopped() {
        let run = run("yes flood");
        until(&run, |state| state.output.first() > 10_000);
        run.stop();
        assert_eq!(outcome(&run), Some(Outcome::Stopped));
    }

    #[test]
    fn a_port_that_is_listened_on_is_not_free() {
        for address in ["127.0.0.1:0", "0.0.0.0:0", "[::1]:0", "[::]:0"] {
            let listener = TcpListener::bind(address).unwrap();
            let port = listener.local_addr().unwrap().port();
            assert!(!is_free(port), "{address}");
        }
    }
}
