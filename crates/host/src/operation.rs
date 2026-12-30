// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Runs a command of a project in the user's login shell, each on a thread of its own that reads
//! what it writes and ends all that it started.

use std::io::{PipeReader, Read as _, pipe};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::os::fd::AsRawFd as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use redshift_core::operation::{Course, Exit, Kind, Phase, Step, Stop};
use redshift_core::output::Output;

use crate::leftovers::{self, KeptGroup, Pack};
use crate::macos::{SHELL, on_main};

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
    let shell = std::env::var("SHELL").unwrap_or_else(|_| SHELL.into());
    let mut shell = Command::new(shell);
    shell
        .args(["-l", "-c", command])
        .current_dir(folder)
        .env("REDSHIFT_PROJECT", project)
        .stdin(Stdio::null());
    match port {
        Some(port) => shell.env("REDSHIFT_PORT", port.to_string()),
        None => shell.env_remove("REDSHIFT_PORT"),
    };
    shell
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
            theirs.supervise(&order, &report);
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

    fn supervise(&self, order: &Order, report: &Arc<dyn Fn() + Send + Sync>) {
        // One of an earlier launch may have the port.
        leftovers::wait();
        let began = Instant::now();
        if !self.state().stops {
            match start(order) {
                Ok((child, reader)) => self.follow(order, child, reader, report),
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
        report: &Arc<dyn Fn() + Send + Sync>,
    ) {
        let Ok(group) = i32::try_from(child.id()) else {
            return;
        };
        let mut reader = Some(reader);
        let mut kept = KeptGroup::new(&order.session, &order.name, group);
        let mut pack = Pack::of(group);
        let mut looked: Option<Instant> = None;
        let mut stop: Option<(Instant, Stop)> = None;
        let mut has_exit = false;
        let mut reported: Option<Instant> = None;
        let mut changed = false;
        loop {
            changed |= self.read(&mut reader);
            // The process is not waited for until its group is empty: nobody else gets its ID.
            if !has_exit && let Some(exit) = exit_of(group) {
                has_exit = true;
                self.state().course.shell_ended(exit);
                changed = true;
                (reported, looked) = (None, None);
            }
            let stops = std::mem::take(&mut self.state().stops);
            if stops && stop.is_none() {
                stop = Some((Instant::now(), Stop::default()));
            }
            if let Some((began, order)) = &mut stop {
                let runs = pack.gather();
                match order.next(began.elapsed(), runs || !has_exit) {
                    Step::Terminate => pack.signal(libc::SIGTERM),
                    Step::Kill => pack.signal(libc::SIGKILL),
                    Step::Wait => {}
                    Step::Ended => break,
                    Step::GiveUp => {
                        stop = None;
                        self.state().course.gave_up();
                        self.0.ended.notify_all();
                        changed = true;
                    }
                }
            } else if looked
                .is_none_or(|at| at.elapsed() >= if has_exit { LAST_LOOK } else { LOOK })
            {
                looked = Some(Instant::now());
                let runs = pack.look();
                if let Some(kept) = &mut kept {
                    kept.update(&pack.members);
                }
                if has_exit && !runs {
                    break;
                }
            }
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
            if !has_input(pipe, wait) {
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

fn start(order: &Order) -> std::io::Result<(Child, PipeReader)> {
    // One pipe for both, so that the lines keep their order.
    let (reader, writer) = pipe()?;
    let mut command = shell(&order.command, &order.folder, &order.project, order.port);
    let child = command
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .process_group(0)
        .spawn()?;
    Ok((child, reader))
}

fn has_input(pipe: &PipeReader, wait: Duration) -> bool {
    let mut asked = libc::pollfd {
        fd: pipe.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let wait = libc::c_int::try_from(wait.as_millis()).unwrap_or(0);
    // SAFETY: One entry is passed, and the pipe is open.
    unsafe { libc::poll(&raw mut asked, 1, wait) > 0 }
}

/// How a child of this process ended, if it has. It can still be waited for afterwards.
fn exit_of(pid: i32) -> Option<Exit> {
    let id = libc::id_t::try_from(pid).ok()?;
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
    let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    // SAFETY: The buffer is of the type that is asked for.
    let result = unsafe { libc::waitid(libc::P_PID, id, info.as_mut_ptr(), options) };
    // SAFETY: Integers and a pointer, for all of which zero is a value.
    let info = unsafe { info.assume_init() };
    if result != 0 || info.si_pid != pid {
        return None;
    }
    Some(if info.si_code == libc::CLD_EXITED {
        Exit::Code(info.si_status)
    } else {
        Exit::Signal(info.si_status)
    })
}

#[cfg(test)]
mod tests {
    use redshift_core::operation::Outcome;

    use super::*;

    /// Runs `command` as [`Run::start`] does, without a main thread to report to.
    fn run(command: &str) -> Run {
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
            theirs.supervise(&order, &report);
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
        // SAFETY: A plain system call that changes nothing.
        unsafe { libc::kill(pid, 0) == 0 }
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
