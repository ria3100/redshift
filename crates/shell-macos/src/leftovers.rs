// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Agents that go on after the app crashed or was killed. Each one is saved before it hears its
//! first message; the next launch ends those that are left before any agent starts.

use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use redshift_core::launched::{Found, Identity, Launched, Verdict};
use redshift_core::store::Store;

/// An agent first ends the commands it runs.
const GRACE: Duration = Duration::from_secs(5);
const LAST_WAIT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);
/// Processes looked at below one agent.
const MAX_CHILDREN: usize = 1000;

struct State {
    store: Option<Store>,
    /// Of this launch.
    running: Vec<Launched>,
    /// Of earlier launches, and not known to have ended.
    left: Vec<Launched>,
    /// What was saved could not be read, so any session may have one.
    unknown: bool,
    /// Those of earlier launches are being ended.
    settles: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    store: None,
    running: Vec::new(),
    left: Vec::new(),
    unknown: false,
    settles: false,
});
static SETTLED: Condvar = Condvar::new();

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    /// A failure is only told: agents run without it.
    fn save(&self) {
        let Some(store) = &self.store else {
            return;
        };
        let all: Vec<Launched> = self.left.iter().chain(&self.running).cloned().collect();
        if let Err(error) = store.save_agents(&all) {
            eprintln!("redshift: could not save the running agents: {error}");
        }
    }
}

/// Begins to end what earlier launches left.
pub(crate) fn begin(store: Store) {
    let mut state = lock();
    match store.load_agents() {
        Ok(saved) => state.left = saved.unwrap_or_default(),
        Err(error) => {
            eprintln!("redshift: could not read the agents of the last launch: {error}");
            state.unknown = true;
        }
    }
    state.store = Some(store);
    if state.left.is_empty() {
        return;
    }
    state.settles = true;
    let left = state.left.clone();
    drop(state);
    let spawned = std::thread::Builder::new()
        .name("leftovers".into())
        .spawn(move || settled(end_all(left)));
    if let Err(error) = spawned {
        eprintln!("redshift: could not start a thread: {error}");
        lock().settles = false;
        SETTLED.notify_all();
    }
}

fn settled(left: Vec<Launched>) {
    let mut state = lock();
    state.left = left;
    state.settles = false;
    state.save();
    SETTLED.notify_all();
}

/// Waits until no agent of an earlier launch is being ended. Not for the main thread.
pub(crate) fn wait() {
    let state = lock();
    drop(
        SETTLED
            .wait_while(state, |state| state.settles)
            .unwrap_or_else(PoisonError::into_inner),
    );
}

/// Whether an agent of an earlier launch may still work for `session`.
pub(crate) fn may_remain(session: &str) -> bool {
    let mut state = lock();
    if state.settles {
        return true;
    }
    let before = state.left.len();
    state.left.retain(|agent| verdict(agent) != Verdict::Gone);
    if state.left.len() != before {
        state.save();
    }
    state.unknown || state.left.iter().any(|agent| agent.session == session)
}

/// Whether an agent of this launch runs for `session`.
pub(crate) fn runs(session: &str) -> bool {
    lock().running.iter().any(|agent| agent.session == session)
}

/// The app ends; what is saved tells the next launch which agents to look for.
pub(crate) fn close() {
    lock().store = None;
}

/// An agent of this launch, saved until it is dropped.
pub(crate) struct Kept {
    session: String,
    pid: i32,
}

/// To be called before the agent hears anything: without a message it ends with the app.
pub(crate) fn keep(session: &str, pid: u32) -> Option<Kept> {
    let kept = Kept {
        session: session.to_owned(),
        pid: i32::try_from(pid).ok()?,
    };
    kept.update();
    Some(kept)
}

impl Kept {
    /// Saves which program it runs, which changes when it was started by a script.
    pub(crate) fn update(&self) {
        let Some(identity) = identity(self.pid) else {
            eprintln!("redshift: could not identify an agent's process");
            return;
        };
        let mut state = lock();
        let agent = Launched {
            session: self.session.clone(),
            pid: self.pid,
            identity,
        };
        if state.running.contains(&agent) {
            return;
        }
        state.running.retain(|other| other.pid != self.pid);
        state.running.push(agent);
        state.save();
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let mut state = lock();
        state.running.retain(|agent| agent.pid != self.pid);
        state.save();
    }
}

/// Ends the agents that are left and returns those that may still run.
fn end_all(mut agents: Vec<Launched>) -> Vec<Launched> {
    signal(&agents, libc::SIGTERM);
    wait_for(&mut agents, GRACE);
    // One that is killed cannot end what it runs.
    let children: Vec<(i32, Identity)> = agents
        .iter()
        .filter(|agent| verdict(agent) == Verdict::Left)
        .flat_map(|agent| below(agent.pid))
        .collect();
    signal(&agents, libc::SIGKILL);
    wait_for(&mut agents, LAST_WAIT);
    for (pid, known) in children {
        if identity(pid).as_ref() == Some(&known) {
            kill(pid, libc::SIGTERM);
        }
    }
    agents
}

fn signal(agents: &[Launched], signal: i32) {
    for agent in agents {
        if verdict(agent) == Verdict::Left {
            kill(agent.pid, signal);
        }
    }
}

/// Waits for those that were told to end, and keeps the ones that are not gone.
fn wait_for(agents: &mut Vec<Launched>, limit: Duration) {
    let began = Instant::now();
    loop {
        agents.retain(|agent| verdict(agent) != Verdict::Gone);
        let waits = agents.iter().any(|agent| verdict(agent) == Verdict::Left);
        if !waits || began.elapsed() > limit {
            return;
        }
        std::thread::sleep(POLL);
    }
}

fn verdict(agent: &Launched) -> Verdict {
    agent.judge(&find(agent.pid))
}

fn kill(pid: i32, signal: i32) -> bool {
    // SAFETY: A plain system call. IDs that stand for groups are not passed.
    pid > 1 && unsafe { libc::kill(pid, signal) } == 0
}

fn find(pid: i32) -> Found {
    if let Some(info) = info(pid) {
        return Found::Process {
            started: started(&info),
            program: program(pid),
            parent: info.pbi_ppid,
        };
    }
    // Processes of other users answer with an error too.
    if kill(pid, 0) {
        Found::Unreadable
    } else {
        Found::Nothing
    }
}

fn identity(pid: i32) -> Option<Identity> {
    Some(Identity {
        started: started(&info(pid)?),
        program: program(pid)?,
    })
}

fn started(info: &libc::proc_bsdinfo) -> u64 {
    info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec
}

fn info(pid: i32) -> Option<libc::proc_bsdinfo> {
    let size = libc::c_int::try_from(size_of::<libc::proc_bsdinfo>()).ok()?;
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    // SAFETY: The buffer has the size that is passed.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    // SAFETY: Integers for which zero is a value, and all of them were written.
    (written == size).then(|| unsafe { info.assume_init() })
}

fn program(pid: i32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;

    let size = u32::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?;
    let mut path = vec![0_u8; usize::try_from(size).ok()?];
    // SAFETY: The buffer has the size that is passed.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), size) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(std::ffi::OsString::from_vec(path).into())
}

/// All processes that `pid` started, and those that they did.
fn below(pid: i32) -> Vec<(i32, Identity)> {
    let mut found = Vec::new();
    let mut parents = vec![pid];
    while let Some(parent) = parents.pop() {
        for child in children(parent) {
            if found.len() >= MAX_CHILDREN {
                return found;
            }
            if let Some(identity) = identity(child) {
                found.push((child, identity));
                parents.push(child);
            }
        }
    }
    found
}

fn children(pid: i32) -> Vec<i32> {
    let mut children = vec![0_i32; MAX_CHILDREN];
    let Ok(size) = libc::c_int::try_from(size_of_val(children.as_slice())) else {
        return Vec::new();
    };
    // SAFETY: The buffer has the size that is passed.
    unsafe { libc::proc_listchildpids(pid, children.as_mut_ptr().cast(), size) };
    children.retain(|child| *child > 1);
    children
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::process::{Child, Command, Stdio};

    use super::*;

    fn saved(pid: i32) -> Launched {
        Launched {
            session: "s".into(),
            pid,
            identity: identity(pid).expect("the process runs"),
        }
    }

    /// The ID of a process that `script` leaves behind and names on its first line.
    fn orphan(script: &str) -> i32 {
        let mut shell = Command::new("/bin/sh")
            .args(["-c", script])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(shell.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        shell.wait().unwrap();
        line.trim().parse().unwrap()
    }

    fn sleeper() -> Child {
        Command::new("/bin/sleep").arg("60").spawn().unwrap()
    }

    #[test]
    fn an_agent_whose_app_is_gone_is_ended() {
        let agent = saved(orphan("/bin/sleep 60 >/dev/null & echo $!"));
        assert_eq!(verdict(&agent), Verdict::Left);
        assert_eq!(end_all(vec![agent.clone()]), []);
        assert_eq!(verdict(&agent), Verdict::Gone);
    }

    #[test]
    fn what_cannot_be_told_for_sure_goes_on() {
        let mut child = sleeper();
        let pid = i32::try_from(child.id()).unwrap();
        let has_app = saved(pid);
        let mut other_program = has_app.clone();
        other_program.identity.program = "/bin/claude".into();
        let mut earlier = has_app.clone();
        earlier.identity.started -= 1;
        let unclear = vec![has_app, other_program];
        let all = [unclear.clone(), vec![earlier]].concat();
        assert_eq!(end_all(all), unclear);
        assert!(child.try_wait().unwrap().is_none(), "it runs");
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(end_all(unclear), []);
    }

    #[test]
    fn what_an_agent_started_is_found() {
        let mut shell = Command::new("/bin/sh")
            .args(["-c", "/bin/sleep 60 >/dev/null & echo $!; wait"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(shell.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let child: i32 = line.trim().parse().unwrap();
        let found = below(i32::try_from(shell.id()).unwrap());
        assert_eq!(found, [(child, identity(child).unwrap())]);
        assert!(kill(child, libc::SIGTERM));
        shell.wait().unwrap();
    }
}
