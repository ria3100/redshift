// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Agents and operations that go on after the app crashed or was killed. An agent is saved before it
//! hears its first message, an operation while it runs; the next launch ends those that are left
//! before any agent starts.

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use redshift_core::launched::{
    Found, FoundGroup, Identity, Known, Launched, LaunchedGroup, Verdict,
};
use redshift_core::operation::{Step, Stop};
use redshift_core::store::Store;

use crate::cocoa::on_main;

/// An agent first ends the commands it runs.
const GRACE: Duration = Duration::from_secs(5);
const LAST_WAIT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);
/// A process that ends cannot be read for a few milliseconds before it is gone.
const ENDING: Duration = Duration::from_millis(500);
/// Processes looked at below one agent.
const MAX_CHILDREN: usize = 1000;
/// Processes that can be between an agent and a program that it runs.
const MOST_BETWEEN: usize = 2;

struct State {
    store: Option<Store>,
    /// Of this launch.
    running: Vec<Launched>,
    /// Of earlier launches, and not known to have ended.
    left: Vec<Launched>,
    /// What was saved could not be read, so any session may have one.
    unknown: bool,
    /// Operations of this launch.
    operations: Vec<LaunchedGroup>,
    operations_left: Vec<LaunchedGroup>,
    /// Those of earlier launches are being ended.
    settles: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    store: None,
    running: Vec::new(),
    left: Vec::new(),
    unknown: false,
    operations: Vec::new(),
    operations_left: Vec::new(),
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

    fn save_operations(&self) {
        let Some(store) = &self.store else {
            return;
        };
        let all = self.operations_left.iter().chain(&self.operations);
        let all: Vec<LaunchedGroup> = all.cloned().collect();
        if let Err(error) = store.save_operations(&all) {
            eprintln!("redshift: could not save the running operations: {error}");
        }
    }
}

/// Begins to end what earlier launches left. `tell` hears on the main thread which operations go on
/// because it is not certain that they are the same.
pub(crate) fn begin(store: Store, tell: impl FnOnce(Vec<LaunchedGroup>) + Send + 'static) {
    let mut state = lock();
    match store.load_agents() {
        Ok(saved) => state.left = saved.unwrap_or_default(),
        Err(error) => {
            eprintln!("redshift: could not read the agents of the last launch: {error}");
            state.unknown = true;
        }
    }
    match store.load_operations() {
        Ok(saved) => state.operations_left = saved.unwrap_or_default(),
        Err(error) => {
            eprintln!("redshift: could not read the operations of the last launch: {error}");
            state.unknown = true;
        }
    }
    state.store = Some(store);
    if state.left.is_empty() && state.operations_left.is_empty() {
        return;
    }
    state.settles = true;
    let (left, operations) = (state.left.clone(), state.operations_left.clone());
    drop(state);
    let spawned = std::thread::Builder::new()
        .name("leftovers".into())
        .spawn(move || {
            let operations = end_groups(operations);
            let unclear = operations.clone();
            settled(end_all(left), operations);
            if !unclear.is_empty() {
                on_main(move || tell(unclear));
            }
        });
    if let Err(error) = spawned {
        eprintln!("redshift: could not start a thread: {error}");
        lock().settles = false;
        SETTLED.notify_all();
    }
}

fn settled(left: Vec<Launched>, operations: Vec<LaunchedGroup>) {
    let mut state = lock();
    state.left = left;
    state.operations_left = operations;
    state.settles = false;
    state.save();
    state.save_operations();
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

/// Whether an agent or an operation of an earlier launch may still work for `session`.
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
    let before = state.operations_left.len();
    let operations = &mut state.operations_left;
    operations.retain(|group| group_verdict(group) != Verdict::Gone);
    if state.operations_left.len() != before {
        state.save_operations();
    }
    state.unknown
        || state.left.iter().any(|agent| agent.session == session)
        || (state.operations_left.iter()).any(|group| group.session == session)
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

/// An operation of this launch, saved until it is dropped.
pub(crate) struct KeptGroup(LaunchedGroup);

impl KeptGroup {
    /// `group` is the ID of the shell's process, which leads a group of its own.
    pub(crate) fn new(session: &str, name: &str, group: i32) -> Option<Self> {
        let app = i32::try_from(std::process::id()).ok()?;
        Some(Self(LaunchedGroup {
            session: session.to_owned(),
            name: name.to_owned(),
            app: known(app)?,
            group,
            members: Vec::new(),
        }))
    }

    /// Saves what runs now, if that is something else than before.
    pub(crate) fn update(&mut self, members: &[Known]) {
        if self.0.members == members {
            return;
        }
        self.0.members = members.to_vec();
        let mut state = lock();
        state.operations.retain(|other| other.group != self.0.group);
        state.operations.push(self.0.clone());
        state.save_operations();
    }
}

impl Drop for KeptGroup {
    fn drop(&mut self) {
        let mut state = lock();
        state.operations.retain(|other| other.group != self.0.group);
        state.save_operations();
    }
}

/// The processes of an operation.
pub(crate) struct Pack {
    /// The ID of a process group that is the operation's own.
    group: Option<i32>,
    pub(crate) members: Vec<Known>,
}

impl Pack {
    pub(crate) fn of(group: i32) -> Self {
        Self {
            group: Some(group),
            members: Vec::new(),
        }
    }

    /// Looks at what runs now: the group, and what those in it started. A process that left both is
    /// on its own. Returns whether there is any.
    pub(crate) fn look(&mut self) -> bool {
        self.members.clear();
        self.gather()
    }

    /// As [`Self::look`], but keeps those found before that still run.
    pub(crate) fn gather(&mut self) -> bool {
        self.members.retain(runs_still);
        let group = self.group.map_or_default(in_group);
        self.add(group.into_iter().filter_map(known));
        for at in 0..self.members.len() {
            let below = below(self.members[at].pid).into_iter();
            self.add(below.map(|(pid, identity)| Known { pid, identity }));
        }
        !self.members.is_empty()
    }

    fn add(&mut self, found: impl Iterator<Item = Known>) {
        for process in found {
            if self.members.iter().all(|known| known.pid != process.pid) {
                self.members.push(process);
            }
        }
    }

    pub(crate) fn signal(&self, signal: i32) {
        for process in &self.members {
            if runs_still(process) {
                kill(process.pid, signal);
            }
        }
    }
}

fn known(pid: i32) -> Option<Known> {
    let identity = identity(pid)?;
    Some(Known { pid, identity })
}

/// It may run another program by now.
fn runs_still(process: &Known) -> bool {
    info(process.pid).is_some_and(|info| started(&info) == process.identity.started)
}

fn group_verdict(group: &LaunchedGroup) -> Verdict {
    group.judge(&FoundGroup {
        app: find(group.app.pid),
        members: (group.members.iter())
            .map(|member| find(member.pid))
            .collect(),
        is_there: in_group(group.group).iter().any(|pid| info(*pid).is_some()),
    })
}

/// What is left of a saved group and certainly of it.
fn left_of(saved: &LaunchedGroup) -> Pack {
    let members: Vec<Known> = (saved.members.iter())
        .filter(|member| member.is(&find(member.pid)))
        .cloned()
        .collect();
    let has_group = members.iter().any(|member| {
        let group = info(member.pid).and_then(|info| i32::try_from(info.pbi_pgid).ok());
        group == Some(saved.group)
    });
    Pack {
        group: has_group.then_some(saved.group),
        members,
    }
}

/// Ends the operations that are left and returns those that may still run.
fn end_groups(mut groups: Vec<LaunchedGroup>) -> Vec<LaunchedGroup> {
    let left = (groups.iter()).filter(|group| group_verdict(group) == Verdict::Left);
    let (told, mut packs): (Vec<i32>, Vec<Pack>) =
        left.map(|group| (group.group, left_of(group))).unzip();
    let mut stop = Stop::default();
    let began = Instant::now();
    loop {
        let mut runs = false;
        for pack in &mut packs {
            runs |= pack.gather();
        }
        match stop.next(began.elapsed(), runs) {
            Step::Terminate => packs.iter().for_each(|pack| pack.signal(libc::SIGTERM)),
            Step::Kill => packs.iter().for_each(|pack| pack.signal(libc::SIGKILL)),
            Step::Wait => std::thread::sleep(POLL),
            Step::Ended | Step::GiveUp => break,
        }
    }
    let rest = (GRACE + LAST_WAIT).saturating_sub(began.elapsed());
    let was_told = |group: &LaunchedGroup| told.contains(&group.group);
    wait_for(&mut groups, was_told, group_verdict, rest.min(ENDING));
    groups
}

/// Ends the agents that are left and returns those that may still run.
fn end_all(mut agents: Vec<Launched>) -> Vec<Launched> {
    let told = signal(&agents, libc::SIGTERM);
    wait_for(
        &mut agents,
        |agent| told.contains(&agent.pid),
        verdict,
        GRACE,
    );
    // One that is killed cannot end what it runs.
    let children: Vec<(i32, Identity)> = agents
        .iter()
        .filter(|agent| verdict(agent) == Verdict::Left)
        .flat_map(|agent| below(agent.pid))
        .collect();
    let told = signal(&agents, libc::SIGKILL);
    wait_for(
        &mut agents,
        |agent| told.contains(&agent.pid),
        verdict,
        LAST_WAIT,
    );
    for (pid, known) in children {
        if identity(pid).as_ref() == Some(&known) {
            kill(pid, libc::SIGTERM);
        }
    }
    agents
}

/// Returns the processes that were told.
fn signal(agents: &[Launched], signal: i32) -> Vec<i32> {
    let left = agents
        .iter()
        .filter(|agent| verdict(agent) == Verdict::Left);
    left.map(|agent| agent.pid)
        .filter(|pid| kill(*pid, signal))
        .collect()
}

/// Waits for those that were told to end, and keeps the ones that are not gone.
fn wait_for<T>(
    all: &mut Vec<T>,
    was_told: impl Fn(&T) -> bool,
    judge: impl Fn(&T) -> Verdict,
    limit: Duration,
) {
    let began = Instant::now();
    let mut last_left = began;
    loop {
        let mut waits = false;
        all.retain(|one| {
            match judge(one) {
                Verdict::Gone => return false,
                Verdict::Left => {
                    last_left = Instant::now();
                    waits = true;
                }
                Verdict::Unclear => waits |= was_told(one) && last_left.elapsed() < ENDING,
            }
            true
        });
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

/// Whether `pid` runs the program `own` and was started by `parent`.
pub(crate) fn is_child_running(pid: i32, parent: u32, own: &Path) -> bool {
    info(pid).is_some_and(|info| info.pbi_ppid == parent) && is_program(pid, own)
}

/// The same if there is another process between the two, such as a shell.
pub(crate) fn is_running_below(pid: i32, agent: u32, own: &Path) -> bool {
    let parent = |pid: u32| Some(info(i32::try_from(pid).ok()?)?.pbi_ppid);
    let first = info(pid).map(|info| info.pbi_ppid);
    let above = std::iter::successors(first, |pid| parent(*pid));
    agent > 0 && above.take(MOST_BETWEEN + 1).any(|pid| pid == agent) && is_program(pid, own)
}

pub(crate) fn is_program(pid: i32, own: &Path) -> bool {
    program(pid).is_some_and(|program| program == own)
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
    // SAFETY: The buffer has the size that is passed.
    list(|buffer, size| unsafe { libc::proc_listchildpids(pid, buffer, size) })
}

/// The processes of a group, also those that have ended and were not waited for.
fn in_group(group: i32) -> Vec<i32> {
    // SAFETY: The buffer has the size that is passed.
    list(|buffer, size| unsafe { libc::proc_listpgrppids(group, buffer, size) })
}

fn list(fill: impl FnOnce(*mut libc::c_void, libc::c_int) -> libc::c_int) -> Vec<i32> {
    let mut found = vec![0_i32; MAX_CHILDREN];
    let Ok(size) = libc::c_int::try_from(size_of_val(found.as_slice())) else {
        return Vec::new();
    };
    fill(found.as_mut_ptr().cast(), size);
    found.retain(|pid| *pid > 1);
    found
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::os::unix::process::CommandExt as _;
    use std::process::{Child, Command, Stdio};

    use super::*;

    fn saved(pid: i32) -> Launched {
        Launched {
            session: "s".into(),
            pid,
            identity: sleeping(pid),
        }
    }

    /// Who `pid` is once it is `sleep`: between fork and exec it still is the shell.
    fn sleeping(pid: i32) -> Identity {
        for _ in 0..500 {
            let identity = identity(pid).expect("the process runs");
            if identity.program.ends_with("sleep") {
                return identity;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("process {pid} did not become sleep");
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

    /// A command that an app left behind, whose shell has ended.
    fn left_group() -> LaunchedGroup {
        let mut shell = Command::new("/bin/sh")
            .args(["-c", "/bin/sleep 60 >/dev/null & echo $!"])
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(shell.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        shell.wait().unwrap();
        let pid = line.trim().parse().unwrap();
        let identity = sleeping(pid);
        let mut app = known(i32::try_from(std::process::id()).unwrap()).unwrap();
        app.identity.started -= 1;
        LaunchedGroup {
            session: "s".into(),
            name: "Dev".into(),
            app,
            group: i32::try_from(shell.id()).unwrap(),
            members: vec![Known { pid, identity }],
        }
    }

    #[test]
    fn a_command_whose_app_is_gone_is_ended() {
        let group = left_group();
        assert_eq!(group_verdict(&group), Verdict::Left);
        assert_eq!(end_groups(vec![group.clone()]), []);
        assert_eq!(group_verdict(&group), Verdict::Gone);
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
        let expected = [(child, sleeping(child))];
        let found = below(i32::try_from(shell.id()).unwrap());
        assert_eq!(found, expected);
        assert!(kill(child, libc::SIGTERM));
        shell.wait().unwrap();
    }
}
