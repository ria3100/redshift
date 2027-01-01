// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Agents, operations and shells that go on after the app crashed or was killed. An agent is saved
//! before it hears its first message, the others while they run; the next launch ends those that are
//! left before any agent starts.

use std::path::Path;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use redshift_core::launched::{
    Found, FoundGroup, Identity, Known, Launched, LaunchedGroup, Verdict,
};
use redshift_core::log;
use redshift_core::operation::{Step, Stop};
use redshift_core::saving::Failing;
use redshift_core::store::{Saved, Store};
use redshift_os::group::{Member, Pack, Signal, below, exists, ignores_hang_up, tell};
use redshift_os::on_main;
use redshift_os::process::{in_group, info, program};
use redshift_protocol::marks::identity;

use crate::shell::{End, Ending, Left};

/// An agent first ends the commands it runs.
pub(crate) const GRACE: Duration = Duration::from_secs(5);
const LAST_WAIT: Duration = Duration::from_secs(2);
/// What an agent and then what it leaves take at most.
pub(crate) const LONGEST_END: Duration = GRACE.saturating_add(LAST_WAIT);
const POLL: Duration = Duration::from_millis(50);
/// A process that ends cannot be read for a few milliseconds before it is gone.
const ENDING: Duration = Duration::from_millis(500);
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
    /// Operations and shells of this launch.
    operations: Vec<LaunchedGroup>,
    operations_left: Vec<LaunchedGroup>,
    /// Those of earlier launches are being ended.
    settles: bool,
    /// The host ends, so nothing is to begin.
    ends: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    store: None,
    running: Vec::new(),
    left: Vec::new(),
    unknown: false,
    operations: Vec::new(),
    operations_left: Vec::new(),
    settles: false,
    ends: false,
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
            log::could_not("save the running agents", &error);
        }
    }

    fn save_operations(&self) {
        let Some(store) = &self.store else {
            return;
        };
        let all = self.operations_left.iter().chain(&self.operations);
        let all: Vec<LaunchedGroup> = all.cloned().collect();
        if let Err(error) = store.save_operations(&all) {
            log::could_not("save the running operations", &error);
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
            log::could_not("read the agents of the last launch", &error);
            state.unknown = true;
        }
    }
    match store.load_operations() {
        Ok(saved) => state.operations_left = saved.unwrap_or_default(),
        Err(error) => {
            log::could_not("read the operations of the last launch", &error);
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
        log::could_not("start a thread", &error);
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

/// Waits until no agent of an earlier launch is being ended. Returns whether what waits may begin: if
/// not, the host ends, and who asked does not hear of it any more. Not for the main thread.
#[must_use]
pub(crate) fn wait() -> bool {
    let state = SETTLED
        .wait_while(lock(), |state| state.settles && !state.ends)
        .unwrap_or_else(PoisonError::into_inner);
    !state.ends
}

/// The host ends: nothing that waits begins any more. Returns whether something may have waited.
pub(crate) fn let_nothing_begin() -> bool {
    let mut state = lock();
    state.ends = true;
    SETTLED.notify_all();
    state.settles
}

/// Whether those of earlier launches are still being ended, which the system may hold up. They are on
/// record for the next launch.
pub(crate) fn is_settling() -> bool {
    lock().settles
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

/// The processes that are on record for the operation or shell with this group.
#[cfg(test)]
pub(crate) fn recorded(group: i32) -> Option<Vec<i32>> {
    let state = lock();
    let found = state.operations.iter().find(|one| one.group == group)?;
    Some(found.members.iter().map(|member| member.pid).collect())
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

/// To be called before the agent hears anything: without a message it ends with the app. Waits until
/// that is saved, so it is not for the main thread.
pub(crate) fn keep(session: &str, pid: u32) -> Option<Kept> {
    let kept = Kept {
        session: session.to_owned(),
        pid: i32::try_from(pid).ok()?,
    };
    kept.update();
    let store = lock().store.clone();
    if let Some(store) = store {
        // A failure is told where it is saved.
        let _ = store.wait_for(Saved::Agents, Failing::Tell);
    }
    Some(kept)
}

impl Kept {
    /// Saves which program it runs, which changes when it was started by a script.
    pub(crate) fn update(&self) {
        let Some(identity) = identity(self.pid) else {
            log::could_not_for("identify the process of an agent", "it is gone");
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

/// An operation or a shell of this launch, saved until it is dropped.
pub(crate) struct KeptGroup(LaunchedGroup);

impl KeptGroup {
    /// `group` is the ID of the shell's process, which leads a group of its own.
    pub(crate) fn new(session: &str, name: &str, group: i32) -> Option<Self> {
        Self::with(session, name, group, false)
    }

    /// Of a shell that the user types into.
    pub(crate) fn in_terminal(session: &str, group: i32) -> Option<Self> {
        Self::with(session, "", group, true)
    }

    fn with(session: &str, name: &str, group: i32, in_terminal: bool) -> Option<Self> {
        let app = i32::try_from(std::process::id()).ok()?;
        Some(Self(LaunchedGroup {
            session: session.to_owned(),
            name: name.to_owned(),
            app: known(app)?,
            group,
            members: Vec::new(),
            in_terminal,
        }))
    }

    /// Saves what runs now, if that is something else than before.
    pub(crate) fn update(&mut self, members: &[Member]) {
        let members: Vec<Known> = members.iter().cloned().map(noted).collect();
        if self.0.members == members {
            return;
        }
        self.0.members = members;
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

fn known(pid: i32) -> Option<Known> {
    Member::find(pid).map(noted)
}

fn noted(member: Member) -> Known {
    Known {
        pid: member.pid,
        identity: Identity {
            started: member.started,
            program: member.program,
        },
    }
}

fn member(known: &Known) -> Member {
    Member {
        pid: known.pid,
        started: known.identity.started,
        program: known.identity.program.clone(),
    }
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
        let group = info(member.pid).and_then(|info| i32::try_from(info.group).ok());
        group == Some(saved.group)
    });
    let members = members.iter().map(member).collect();
    Pack::found(has_group.then_some(saved.group), members)
}

/// Ends all of them: each is asked to by its signal, and killed if it does not. One that ended and
/// was not waited for yet does not count: it does nothing any more. Not for the main thread.
pub(crate) fn end_packs(packs: &mut [(Pack, Signal)]) {
    let mut stop = Stop::default();
    let began = Instant::now();
    loop {
        let mut runs = false;
        for (pack, _) in &mut *packs {
            runs |= pack.gather();
        }
        match stop.next(began.elapsed(), runs) {
            Step::Terminate => packs.iter().for_each(|(pack, signal)| pack.tell(*signal)),
            Step::Kill => packs.iter().for_each(|(pack, _)| pack.tell(Signal::Kill)),
            Step::Wait => std::thread::sleep(POLL),
            Step::Ended => break,
            Step::GiveUp => {
                unkilled(packs.iter().flat_map(|(pack, _)| &pack.members));
                break;
            }
        }
    }
}

fn unkilled<'a>(left: impl IntoIterator<Item = &'a Member>) {
    let left: Vec<i32> = left.into_iter().map(|member| member.pid).collect();
    log::could_not_for("kill processes", format_args!("{left:?} are still there"));
}

/// An agent and what it runs, as last seen while it was there: what it leaves cannot be told from
/// other processes afterwards.
pub(crate) struct Brood {
    agent: Member,
    members: Vec<Member>,
}

impl Brood {
    /// To be called before the agent is told to end, which may be at once.
    pub(crate) fn of(agent: Member) -> Self {
        let members = below(agent.pid);
        Self { agent, members }
    }

    /// Looks again while the agent is there, and returns whether it is. What it started since
    /// belongs to it too, and what left it meanwhile is on its own.
    fn look(&mut self) -> bool {
        let members = while_there(&self.agent, below);
        let is_there = members.is_some();
        self.members = members.unwrap_or_else(|| std::mem::take(&mut self.members));
        is_there
    }

    /// Waits for the agent, which was told to end, and kills it if it does not. What it leaves is
    /// told to end then, and killed too if it does not. Not for the main thread.
    pub(crate) fn outlast(mut self) {
        if !wait_while(GRACE, || self.look()) && self.agent.runs_still() {
            tell(self.agent.pid, Signal::Kill);
        }
        end_rest(self.members, LAST_WAIT);
    }
}

/// What is found of an agent, if that was there until then: once it is gone, its programs have
/// another parent.
pub(crate) fn while_there(
    agent: &Member,
    find: impl Fn(i32) -> Vec<Member>,
) -> Option<Vec<Member>> {
    let found = find(agent.pid);
    agent.runs_still().then_some(found)
}

/// Ends the programs of an agent that ended by itself, with all that they run. Not for the main
/// thread.
pub(crate) fn end_left(programs: Vec<Member>) {
    end_rest(programs, LAST_WAIT);
}

/// Ends what agents that are gone have left. Not for the main thread.
fn end_rest(members: Vec<Member>, limit: Duration) {
    let mut rest = Pack::found(None, members);
    if !rest.gather() {
        return;
    }
    rest.tell(Signal::End);
    if !wait_while(limit, || rest.gather()) {
        rest.tell(Signal::Kill);
    }
}

/// Returns whether that ended within `limit`.
fn wait_while(limit: Duration, mut goes_on: impl FnMut() -> bool) -> bool {
    let began = Instant::now();
    while goes_on() {
        if began.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(POLL);
    }
    true
}

/// Ends shells that users typed into, each after all that it started ([`Ending`]). Not for the main
/// thread.
fn end_shells(shells: Vec<(i32, Pack)>) {
    let began = Instant::now();
    let mut shells: Vec<_> = (shells.into_iter())
        .map(|(shell, pack)| (shell, pack, Ending::default()))
        .collect();
    loop {
        shells.retain_mut(|(shell, pack, order)| {
            let left = if pack.gather() {
                Left::among(&pack.members, *shell)
            } else {
                Left::Nothing
            };
            let tell_shell = |signal| {
                let own = pack.members.iter().find(|member| member.pid == *shell);
                if own.is_some_and(Member::runs_still) {
                    tell(*shell, signal);
                }
            };
            // The terminal went with the app.
            match order.next(began.elapsed(), left, false, || !ignores_hang_up(*shell)) {
                End::HangUpOthers => {
                    tell_shell(Signal::Hold);
                    pack.tell_others(*shell, Signal::HangUp);
                }
                End::HangUpShell => tell_shell(Signal::HangUp),
                End::KillOthers => {
                    tell_shell(Signal::Hold);
                    pack.tell_others(*shell, Signal::Kill);
                }
                End::KillAll => pack.tell(Signal::Kill),
                End::LetGo | End::Wait => {}
                End::Ended => return false,
                End::GiveUp => {
                    unkilled(&pack.members);
                    return false;
                }
            }
            true
        });
        if shells.is_empty() {
            return;
        }
        std::thread::sleep(POLL);
    }
}

/// Ends the operations and shells that are left and returns those that may still run.
fn end_groups(mut groups: Vec<LaunchedGroup>) -> Vec<LaunchedGroup> {
    let (shells, operations): (Vec<_>, Vec<_>) = (groups.iter())
        .filter(|group| group_verdict(group) == Verdict::Left)
        .partition(|group| group.in_terminal);
    let told: Vec<i32> = (shells.iter().chain(&operations))
        .map(|group| group.group)
        .collect();
    let shells = shells.into_iter().map(|one| (one.group, left_of(one)));
    let shells: Vec<(i32, Pack)> = shells.collect();
    let operations = operations
        .into_iter()
        .map(|one| (left_of(one), Signal::End));
    let mut operations: Vec<(Pack, Signal)> = operations.collect();
    let began = Instant::now();
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().name("leftover-shells".into());
        if let Err(error) = thread.spawn_scoped(scope, || end_shells(shells)) {
            log::could_not("start a thread", &error);
        }
        end_packs(&mut operations);
    });
    let rest = (GRACE + LAST_WAIT).saturating_sub(began.elapsed());
    let was_told = |group: &LaunchedGroup| told.contains(&group.group);
    wait_for(
        &mut groups,
        was_told,
        group_verdict,
        || (),
        rest.min(ENDING),
    );
    groups
}

/// Ends the agents that are left and returns those that may still run.
fn end_all(mut agents: Vec<Launched>) -> Vec<Launched> {
    let began = Instant::now();
    let mut broods: Vec<Brood> = agents
        .iter()
        .filter(|agent| verdict(agent) == Verdict::Left)
        .map(|agent| {
            Brood::of(Member {
                pid: agent.pid,
                started: agent.identity.started,
                program: agent.identity.program.clone(),
            })
        })
        .collect();
    for (signal, limit) in [(Signal::End, GRACE), (Signal::Kill, LAST_WAIT)] {
        let told = tell_all(&agents, signal);
        wait_for(
            &mut agents,
            |agent| told.contains(&agent.pid),
            verdict,
            || {
                for brood in &mut broods {
                    brood.look();
                }
            },
            limit,
        );
    }
    // One that could not be ended still has what it runs.
    broods.retain(|brood| !brood.agent.runs_still());
    let rest = broods.into_iter().flat_map(|brood| brood.members).collect();
    let limit = (GRACE + LAST_WAIT).saturating_sub(began.elapsed());
    end_rest(rest, limit.min(LAST_WAIT));
    agents
}

/// Returns the processes that were told.
fn tell_all(agents: &[Launched], signal: Signal) -> Vec<i32> {
    let left = agents
        .iter()
        .filter(|agent| verdict(agent) == Verdict::Left);
    left.map(|agent| agent.pid)
        .filter(|pid| tell(*pid, signal))
        .collect()
}

/// Waits for those that were told to end, and keeps the ones that are not gone. `look` runs before
/// each look at them.
fn wait_for<T>(
    all: &mut Vec<T>,
    was_told: impl Fn(&T) -> bool,
    judge: impl Fn(&T) -> Verdict,
    mut look: impl FnMut(),
    limit: Duration,
) {
    let began = Instant::now();
    let mut last_left = began;
    loop {
        look();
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

fn find(pid: i32) -> Found {
    if let Some(info) = info(pid) {
        return Found::Process {
            started: info.started,
            program: program(pid),
            parent: info.parent,
        };
    }
    // Processes of other users answer with an error too.
    if exists(pid) {
        Found::Unreadable
    } else {
        Found::Nothing
    }
}

/// Whether `pid` runs the program `own` and was started by `agent`, or by something that this
/// started, such as a shell.
pub(crate) fn is_running_below(pid: i32, agent: u32, own: &Path) -> bool {
    let parent = |pid: u32| Some(info(i32::try_from(pid).ok()?)?.parent);
    let first = info(pid).map(|info| info.parent);
    let above = std::iter::successors(first, |pid| parent(*pid));
    agent > 0 && above.take(MOST_BETWEEN + 1).any(|pid| pid == agent) && is_program(pid, own)
}

pub(crate) fn is_program(pid: i32, own: &Path) -> bool {
    program(pid).is_some_and(|program| program == own)
}

/// What a host does that ends cannot be taken back in its process, so such a test has one of its own.
#[cfg(test)]
pub(crate) mod testing {
    use std::process::Command;

    use super::lock;

    const ALONE: &str = "REDSHIFT_TEST_ALONE";

    /// Runs the test `name`, which is ignored otherwise and begins with [`is_alone`].
    pub(crate) fn run_alone(name: &str) {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--ignored", "--nocapture"])
            .env(ALONE, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{said}{errors}");
        assert!(said.contains("1 passed"), "{said}");
    }

    pub(crate) fn is_alone() -> bool {
        std::env::var_os(ALONE).is_some()
    }

    /// As if the system did not return from a look at what an earlier launch left.
    pub(crate) fn hold_up() {
        lock().settles = true;
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::os::unix::process::CommandExt as _;
    use std::process::{Child, Command, Stdio};
    use std::sync::Arc;

    use redshift_os::process::Started;

    use super::*;

    /// For what comes in any case, however busy the Mac is.
    const LONG: Duration = Duration::from_secs(20);

    fn saved(pid: i32) -> Launched {
        Launched {
            session: "s".into(),
            pid,
            identity: sleeping(pid),
        }
    }

    /// The start of a process that is none of those here.
    fn of_another() -> Started {
        serde_json::from_value(1.into()).unwrap()
    }

    /// Who `pid` is once it is `sleep`: between fork and exec it still is the shell.
    fn sleeping(pid: i32) -> Identity {
        for _ in 0..500 {
            let identity = identity(pid).expect("the process runs");
            if (identity.program.as_ref()).is_some_and(|program| program.ends_with("sleep")) {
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

    #[test]
    fn what_an_agent_of_an_earlier_launch_leaves_is_ended_with_it() {
        // The one that is left runs a program, which it leaves; the program may not listen.
        for program in ["", "trap '' TERM;"] {
            let child = orphan(&format!(
                "/bin/sh -c \"({program} exec /bin/sleep 60) & echo \\$!; wait\" &"
            ));
            sleeping(child);
            let shell = i32::try_from(info(child).unwrap().parent).unwrap();
            let agent = Launched {
                session: "s".into(),
                pid: shell,
                identity: identity(shell).unwrap(),
            };
            assert!(wait_while(LONG, || verdict(&agent) != Verdict::Left));
            let began = Instant::now();
            assert_eq!(end_all(vec![agent]), []);
            let took = began.elapsed();
            // One that was just killed is there for a moment.
            assert!(wait_while(LONG, || exists(child)), "{program}");
            assert!(took < GRACE, "it was waited for in vain, {took:?}");
        }
    }

    #[test]
    fn what_left_an_agent_while_that_was_there_goes_on() {
        let script = "(/bin/sleep 300 & echo $!; exec /bin/sleep 300) & exec /bin/sleep 300";
        let mut agent = Command::new("/bin/sh")
            .args(["-c", script])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(agent.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let child = Member::find(line.trim().parse().unwrap()).unwrap();
        let parent = || info(child.pid).unwrap().parent;
        let starter = i32::try_from(parent()).unwrap();
        let brood = Brood::of(Member::find(agent.id().cast_signed()).unwrap());
        assert!(brood.members.iter().any(|member| member.pid == child.pid));
        tell(starter, Signal::End);
        assert!(wait_while(LONG, || parent() != 1), "it is on its own");
        // The agent was not told, so it is there until it is killed.
        assert!(agent.try_wait().unwrap().is_none());
        brood.outlast();
        let goes_on = child.runs_still();
        tell(child.pid, Signal::End);
        assert!(goes_on);
        agent.wait().unwrap();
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
        app.identity.started = of_another();
        LaunchedGroup {
            session: "s".into(),
            name: "Dev".into(),
            app,
            group: i32::try_from(shell.id()).unwrap(),
            members: vec![Known { pid, identity }],
            in_terminal: false,
        }
    }

    /// Leads a session, does not listen when it is to end, and says who it and its job are.
    const SHELL: &str = r#"/usr/bin/perl -MPOSIX -e 'setsid; exec @ARGV' /bin/sh -c \
        'trap "" TERM; /bin/sleep 60 >/dev/null & echo $$ $!; exec >/dev/null; wait' &"#;

    /// Writes down when it and its job hear that the terminal is gone.
    const TELLS: &str = r#"/usr/bin/perl -MPOSIX -e 'setsid; exec @ARGV' /bin/sh -c \
        'trap "echo shell >> \"$ORDER\"; exit" HUP
        (trap "/bin/sleep 0.3; echo job >> \"$ORDER\"; exit" HUP
        : > "$ORDER"; while :; do /bin/sleep 0.05; done) >/dev/null &
        until test -e "$ORDER"; do /bin/sleep 0.05; done; echo $$ $!; exec >/dev/null; wait' &"#;

    /// The IDs of a shell and its job that `script` leaves and writes.
    fn left_shell(script: &str, order: &Path) -> Vec<i32> {
        let mut starter = Command::new("/bin/sh")
            .args(["-c", script])
            .env("ORDER", order)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(starter.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        starter.wait().unwrap();
        line.split(' ')
            .map(|id| id.trim().parse().unwrap())
            .collect()
    }

    /// As its app had these on record.
    fn on_record(ids: &[i32]) -> LaunchedGroup {
        let mut kept = KeptGroup::in_terminal("s", ids[0]).unwrap();
        let members: Vec<Member> = ids.iter().filter_map(|id| Member::find(*id)).collect();
        kept.update(&members);
        kept.0.clone()
    }

    #[test]
    fn a_shell_whose_app_is_gone_ends_after_what_it_started() {
        let order = std::env::temp_dir().join(redshift_core::id::new_id());
        let ids = left_shell(TELLS, &order);
        let mut left = on_record(&ids);
        left.app.identity.started = of_another();
        assert_eq!(end_groups(vec![left]), []);
        let said = std::fs::read_to_string(&order).unwrap();
        std::fs::remove_file(&order).unwrap();
        assert_eq!(said, "job\nshell\n");
        assert!(!ids.iter().any(|id| exists(*id)));
    }

    #[test]
    fn a_shell_whose_app_is_gone_hears_that_its_terminal_is() {
        let ids = left_shell(SHELL, Path::new("/dev/null"));
        sleeping(ids[1]);
        let mut left = on_record(&ids);
        assert_eq!(group_verdict(&left), Verdict::Unclear, "its app runs");
        left.app.identity.started = of_another();
        let mut later = left.clone();
        for member in &mut later.members {
            member.identity.started = of_another();
        }
        assert_eq!(end_groups(vec![later]), [], "others have the IDs now");
        assert!(ids.iter().all(|id| exists(*id)), "and were left alone");
        let began = Instant::now();
        assert_eq!(end_groups(vec![left]), []);
        assert!(began.elapsed() < GRACE, "it was not killed");
        assert!(!ids.iter().any(|id| exists(*id)));
    }

    #[test]
    fn a_command_whose_app_is_gone_is_ended() {
        let group = left_group();
        assert_eq!(group_verdict(&group), Verdict::Left);
        assert_eq!(end_groups(vec![group.clone()]), []);
        assert_eq!(group_verdict(&group), Verdict::Gone);
    }

    #[test]
    fn who_has_an_id_of_a_shell_now_is_left_alone() {
        let mut others = [sleeper(), sleeper()];
        let ids = others.each_ref().map(|other| other.id().cast_signed());
        let earlier = |pid| {
            let mut identity = sleeping(pid);
            identity.started = of_another();
            Known { pid, identity }
        };
        // The job is still the one that was saved, while the shell and another job ended long ago.
        let mut left = left_group();
        let job = left.members[0].pid;
        left.in_terminal = true;
        left.group = ids[0];
        left.members.extend(ids.map(earlier));
        assert_eq!(group_verdict(&left), Verdict::Left);
        assert_eq!(end_groups(vec![left.clone()]), []);
        assert!(!exists(job));
        // Nothing of it is there any more.
        assert_eq!(group_verdict(&left), Verdict::Gone);
        assert_eq!(end_groups(vec![left]), []);
        for other in &mut others {
            assert!(other.try_wait().unwrap().is_none(), "it runs");
            other.kill().unwrap();
            other.wait().unwrap();
        }
    }

    #[test]
    fn what_cannot_be_told_for_sure_goes_on() {
        let mut child = sleeper();
        let pid = i32::try_from(child.id()).unwrap();
        let has_app = saved(pid);
        let mut other_program = has_app.clone();
        other_program.identity.program = Some("/bin/claude".into());
        let mut earlier = has_app.clone();
        earlier.identity.started = of_another();
        let unclear = vec![has_app, other_program];
        let all = [unclear.clone(), vec![earlier]].concat();
        assert_eq!(end_all(all), unclear);
        assert!(child.try_wait().unwrap().is_none(), "it runs");
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(end_all(unclear), []);
    }

    #[test]
    fn an_agent_whose_end_is_not_awaited_stays_on_record() {
        let folder = std::env::temp_dir().join(redshift_core::id::new_id());
        let store = Store::new(folder.clone());
        lock().store = Some(store.clone());
        let (mut ended, mut stays) = (sleeper(), sleeper());
        let (ended_id, stays_id) = (ended.id().cast_signed(), stays.id().cast_signed());
        let first = keep("ended", ended.id()).unwrap();
        let second = Arc::new(keep("stays", stays.id()).unwrap());
        drop(first);
        // The thread that ends it has it too, and may let it go while the host saves the last.
        let theirs = second.clone();
        drop(second);
        close();
        drop(theirs);
        store.end();
        let saved = Store::new(folder.clone()).load_agents().unwrap().unwrap();
        let is_saved = |pid| saved.iter().any(|agent| agent.pid == pid);
        assert!(!is_saved(ended_id) && is_saved(stays_id), "{saved:?}");
        for child in [&mut ended, &mut stays] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
