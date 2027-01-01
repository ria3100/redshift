// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Processes that are started together, looked for and ended.

use std::io::ErrorKind;
use std::os::unix::process::ExitStatusExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus};

pub use crate::system::ancestry::ignores_hang_up;

use crate::process::{MAX_CHILDREN, Started, children, in_group, info, program};

/// Has `command` lead a group of its own.
pub fn lead_group(command: &mut Command) -> &mut Command {
    std::os::unix::process::CommandExt::process_group(command, 0)
}

/// Has `command` lead a session of its own, which does not end with this process.
pub fn lead_session(command: &mut Command) -> &mut Command {
    // SAFETY: `setsid` may be called between `fork` and `exec`.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(command, || {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })
    }
}

/// What a process can be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// To end what it does, and itself.
    End,
    /// That its terminal is gone. It hears of it also if it was stopped (⌃Z).
    HangUp,
    /// To go no further until it is told something else. It has no choice.
    Hold,
    /// It has no choice.
    Kill,
}

impl Signal {
    fn number(self) -> libc::c_int {
        match self {
            Self::End => libc::SIGTERM,
            Self::HangUp => libc::SIGHUP,
            Self::Hold => libc::SIGSTOP,
            Self::Kill => libc::SIGKILL,
        }
    }
}

/// Returns whether there was one to be told.
pub fn tell(pid: i32, signal: Signal) -> bool {
    let is_told = send(pid, signal.number());
    if signal == Signal::HangUp {
        send(pid, libc::SIGCONT);
    }
    is_told
}

/// Whether there is a process of the user with this ID, also if nothing else of it can be read.
pub fn exists(pid: i32) -> bool {
    send(pid, 0)
}

fn send(pid: i32, signal: libc::c_int) -> bool {
    // SAFETY: A plain system call. IDs that stand for groups are not passed.
    pid > 1 && unsafe { libc::kill(pid, signal) } == 0
}

/// `child` was not waited for, so its ID is still its own.
pub fn tell_child(child: &Child, signal: Signal) {
    if let Ok(pid) = i32::try_from(child.id()) {
        tell(pid, signal);
    }
}

/// Tells all of the group that `leader` leads. That was not waited for, so its ID is still its own.
pub fn tell_group(leader: i32, signal: Signal) {
    if leader > 1 {
        // SAFETY: A plain system call. The IDs that stand for other groups are not passed.
        unsafe { libc::killpg(leader, signal.number()) };
    }
}

/// How a process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Signal(i32),
}

/// The signal that ended a process, if one did.
pub fn signal_of(status: ExitStatus) -> Option<i32> {
    status.signal()
}

/// How a child of this process ended, if it has. It can still be waited for afterwards.
pub fn exit_of(pid: i32) -> Option<Exit> {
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

/// Waits until a child of this process has ended. It can still be waited for afterwards, so until
/// then its ID is its own.
pub fn wait_for_end(pid: i32) {
    let Ok(id) = libc::id_t::try_from(pid) else {
        return;
    };
    let options = libc::WEXITED | libc::WNOWAIT;
    loop {
        // SAFETY: Integers and a pointer, for all of which zero is a value.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: The buffer is of the type that is asked for.
        let result = unsafe { libc::waitid(libc::P_PID, id, &raw mut info, options) };
        if result == 0 || std::io::Error::last_os_error().kind() != ErrorKind::Interrupted {
            return;
        }
    }
}

/// A process, told from a later one with its ID by when it started. It may run another program by
/// now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub pid: i32,
    pub started: Started,
    /// `None` if its file is gone.
    pub program: Option<PathBuf>,
}

impl Member {
    /// `None` also for a process of another user.
    pub fn find(pid: i32) -> Option<Self> {
        Some(Self {
            pid,
            started: info(pid)?.started,
            program: program(pid),
        })
    }

    /// `false` also for one that ended and was not waited for.
    pub fn runs_still(&self) -> bool {
        info(self.pid).is_some_and(|info| info.started == self.started)
    }
}

/// The processes that one command started.
pub struct Pack {
    /// The ID of a group that is the command's own.
    group: Option<i32>,
    pub members: Vec<Member>,
}

impl Pack {
    pub fn of(group: i32) -> Self {
        Self::found(Some(group), Vec::new())
    }

    /// Of a command that another process started. `group` is certainly its own.
    pub fn found(group: Option<i32>, members: Vec<Member>) -> Self {
        Self { group, members }
    }

    /// Looks at what runs now: the group, and what those in it started. A process that left both is
    /// on its own. Returns whether there is any.
    pub fn look(&mut self) -> bool {
        self.members.clear();
        self.gather()
    }

    /// As [`Self::look`], but keeps those found before that still run.
    pub fn gather(&mut self) -> bool {
        self.members.retain(Member::runs_still);
        let group = self.group.map_or_default(in_group);
        self.add(group.into_iter().filter_map(Member::find));
        for at in 0..self.members.len() {
            self.add(below(self.members[at].pid).into_iter());
        }
        !self.members.is_empty()
    }

    /// Has these belong to it too.
    pub fn include(&mut self, pids: Vec<i32>) {
        self.add(pids.into_iter().filter_map(Member::find));
    }

    fn add(&mut self, found: impl Iterator<Item = Member>) {
        for process in found {
            if self.members.iter().all(|known| known.pid != process.pid) {
                self.members.push(process);
            }
        }
    }

    pub fn tell(&self, signal: Signal) {
        self.tell_others(0, signal);
    }

    /// All but `one`.
    pub fn tell_others(&self, one: i32, signal: Signal) {
        for process in &self.members {
            if process.pid != one && process.runs_still() {
                tell(process.pid, signal);
            }
        }
    }
}

/// The processes that `pid` started itself.
pub fn started_by(pid: i32) -> Vec<Member> {
    children(pid).into_iter().filter_map(Member::find).collect()
}

/// All processes that `pid` started, and those that they did.
pub fn below(pid: i32) -> Vec<Member> {
    let mut found = Vec::new();
    let mut parents = vec![pid];
    while let Some(parent) = parents.pop() {
        for child in children(parent) {
            if found.len() >= MAX_CHILDREN {
                return found;
            }
            if let Some(member) = Member::find(child) {
                found.push(member);
                parents.push(child);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::process::Stdio;
    use std::time::Duration;

    use super::*;

    /// What `script` runs in a group of its own, and the ID that it writes on its first line.
    fn run(script: &str) -> (Child, i32) {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", script]).stdout(Stdio::piped());
        let mut shell = lead_group(&mut shell).spawn().unwrap();
        let mut line = String::new();
        BufReader::new(shell.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        (shell, line.trim().parse().unwrap())
    }

    fn id(child: &Child) -> i32 {
        i32::try_from(child.id()).unwrap()
    }

    fn until(what: impl Fn() -> bool) {
        for _ in 0..500 {
            if what() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it did not happen");
    }

    /// Between `fork` and `exec` it still is the shell.
    fn until_it_sleeps(pid: i32) {
        until(|| program(pid).is_some_and(|program| program.ends_with("sleep")));
    }

    #[test]
    fn who_ignores_the_end_of_its_terminal_is_told_from_who_hears_of_it() {
        for (trap, ignores) in [("trap '' HUP", true), ("trap : HUP", false), (":", false)] {
            let (mut child, pid) = run(&format!("{trap}; echo $$; while :; do :; done"));
            assert_eq!(ignores_hang_up(pid), ignores, "{trap}");
            assert!(tell(pid, Signal::Kill));
            child.wait().unwrap();
        }
        assert!(!ignores_hang_up(i32::MAX));
    }

    #[test]
    fn what_a_process_started_is_found() {
        let (mut shell, child) = run("/bin/sleep 60 >/dev/null & echo $!; wait");
        until_it_sleeps(child);
        assert_eq!(below(id(&shell)), [Member::find(child).unwrap()]);
        assert!(tell(child, Signal::End));
        shell.wait().unwrap();
    }

    #[test]
    fn a_group_is_found_and_ended_after_its_leader() {
        let (mut shell, child) = run("/bin/sleep 60 >/dev/null & echo $!; exit 3");
        let group = id(&shell);
        until(|| exit_of(group).is_some());
        assert_eq!(exit_of(group), Some(Exit::Code(3)), "as often as asked");
        until_it_sleeps(child);
        let mut pack = Pack::of(group);
        assert!(pack.look());
        assert!(pack.members.iter().any(|member| member.pid == child));
        pack.tell(Signal::Kill);
        until(|| !exists(child));
        assert_eq!(shell.wait().unwrap().code(), Some(3));
    }

    #[test]
    fn a_whole_group_is_told_at_once() {
        let (mut shell, child) = run("/bin/sleep 60 >/dev/null & echo $!; wait");
        let group = id(&shell);
        tell_group(group, Signal::Kill);
        until(|| exit_of(group).is_some());
        assert_eq!(exit_of(group), Some(Exit::Signal(9)));
        until(|| !exists(child));
        shell.wait().unwrap();
    }

    #[test]
    fn no_id_stands_for_more_than_one_process() {
        assert!(!exists(0) && !exists(-1) && !exists(1));
    }
}
