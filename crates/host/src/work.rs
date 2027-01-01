// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Git work of the sessions, each on a thread of its own: getting a session's folder ready before a
//! turn, recording what a turn changed, and removing worktrees.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use redshift_agent::{Agent, Event};
use redshift_core::clearing::Cleared;
use redshift_core::completion::with_folders;
use redshift_core::log;
use redshift_core::pull::PullRef;
use redshift_core::rewind::{Cut, Moment};
use redshift_core::start::Issue;
use redshift_core::text::visible;
use redshift_core::timeline::TurnChanges;
use redshift_core::workspace::{Place, StartPoint, Worktree, title_of};
use redshift_git::{
    Gone, Left, Made, Repository, Unremoved, Unrestored, branch_name, chance_name, folder_name,
};
use redshift_os::group::{Signal, lead_group, tell_group};
use redshift_os::on_main;

use crate::agent::{explain, host};
use crate::check::{Asked, Until, hear_out};
use crate::error_log::ErrorLog;
use crate::login_path::login_path;
use crate::operation::shell;
use crate::process::{command_of, find_program};
use crate::rewind::from_git;
use crate::snapshot::with_tilde;

pub(crate) mod latest;
mod pull;

pub(crate) use pull::is_same;

/// A branch is named by the first message after this long without an answer.
const NAMING_LIMIT: Duration = Duration::from_secs(15);
const LISTING_LIMIT: Duration = Duration::from_secs(15);
/// Files that can be named in a message.
const MAX_FILES: usize = 50_000;
/// Files and folders looked at in a folder that is no repository.
const MAX_WALKED: usize = 10_000;
/// Worktrees that are looked at together.
const LOOKS: usize = 4;
const POLL: Duration = Duration::from_millis(50);
/// Bytes of the first message that a branch is named by.
const NAMING_INPUT: usize = 4000;

/// Held while a worktree is added: two sessions that begin together would choose the same name, and
/// one worktree may be made again from two sides.
static ADDING: Mutex<()> = Mutex::new(());

/// Git for `folder`, if Git is installed. Asks the login shell for its PATH the first time.
pub(crate) fn repository(folder: &Path) -> Option<Repository> {
    Some(Repository::new(
        find_program("git", &[])?,
        Some(login_path()),
        folder.to_path_buf(),
    ))
}

pub(crate) fn spawn(work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new()
        .name("session-work".into())
        .spawn(work)
    {
        log::could_not("start a thread", &error);
    }
}

/// Does `work` on a thread, and `then` on the main thread with what came of it.
#[cfg(not(test))]
pub(crate) fn away<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(T) + Send + 'static,
) {
    spawn(move || {
        let done = work();
        redshift_os::on_main(move || then(done));
    });
}

/// Waits until the test does both.
#[cfg(test)]
pub(crate) fn away<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(T) + Send + 'static,
) {
    AWAY.with_borrow_mut(|away| away.push_back(Box::new(move || then(work()))));
}

#[cfg(test)]
thread_local! {
    static AWAY: std::cell::RefCell<std::collections::VecDeque<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// Does the first that waits. Returns whether there was one.
#[cfg(test)]
pub(crate) fn go_on() -> bool {
    let next = AWAY.with_borrow_mut(std::collections::VecDeque::pop_front);
    next.map(|next| next()).is_some()
}

/// What a session needs before its agent hears the first message of a turn.
pub(crate) struct Preparation {
    pub(crate) agent: &'static dyn Agent,
    pub(crate) session: String,
    pub(crate) project: PathBuf,
    pub(crate) project_name: String,
    /// Where the session works now.
    pub(crate) folder: PathBuf,
    /// Make a worktree for a session that begins with this message.
    pub(crate) worktree_for: Option<String>,
    /// What the user chose for it to begin at.
    pub(crate) starts_at: Option<StartPoint>,
    /// Names come from it, and no model is asked for them.
    pub(crate) issue: Option<Issue>,
    /// The worktree is there and has to be set up again.
    pub(crate) setup_owed: bool,
    /// Folders of worktrees that may be made again.
    pub(crate) reserved: Vec<PathBuf>,
    /// Make this worktree again.
    pub(crate) again: Option<Cleared>,
    /// It works in a worktree or not at all, and no model is asked for names.
    pub(crate) is_scheduled: bool,
    /// The folder is a worktree of the session's own.
    pub(crate) owns_folder: bool,
    pub(crate) setup: String,
    pub(crate) port: Option<u16>,
    pub(crate) log: PathBuf,
}

#[derive(Default)]
pub(crate) struct Prepared {
    /// Where the session works from now on, if that changed.
    pub(crate) place: Option<Place>,
    /// The tree of the folder before the turn.
    pub(crate) before: Option<String>,
    /// All of the folder then, if it is the session's own.
    pub(crate) moment: Option<Moment>,
    /// What to call the session.
    pub(crate) title: Option<String>,
    /// The pull request that the worktree began with.
    pub(crate) pull: Option<PullRef>,
    /// What the user should know about a worktree that was made.
    pub(crate) note: Option<String>,
    /// Why the turn cannot begin.
    pub(crate) problem: Option<String>,
}

#[derive(Default)]
struct Running {
    /// By their process IDs. Each leads a process group of its own.
    children: HashMap<u32, Child>,
    stopped: bool,
}

/// Commands under way. Dropping it stops them, and no other one is started.
struct Commands(Arc<Mutex<Running>>);

impl Drop for Commands {
    fn drop(&mut self) {
        let mut running = lock(&self.0);
        running.stopped = true;
        for child in running.children.values() {
            end_group(child);
        }
    }
}

/// A preparation under way. Dropping it stops what it runs.
pub(crate) struct Preparing {
    pub(crate) serial: u64,
    /// It has not begun, as the folder is not free.
    pub(crate) waits: bool,
    _commands: Commands,
}

impl Preparing {
    pub(crate) fn waiting(serial: u64) -> Self {
        Self {
            serial,
            waits: true,
            _commands: Commands(Arc::default()),
        }
    }

    /// One that runs nothing.
    #[cfg(test)]
    pub(crate) fn idle(serial: u64) -> Self {
        Self {
            waits: false,
            ..Self::waiting(serial)
        }
    }
}

fn lock(running: &Mutex<Running>) -> std::sync::MutexGuard<'_, Running> {
    running.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `child` leads its group, and was not waited for.
fn end_group(child: &Child) {
    if let Ok(group) = i32::try_from(child.id()) {
        tell_group(group, Signal::End);
    }
}

/// `report` runs on the main thread, also after the preparation was dropped.
pub(crate) fn prepare(
    serial: u64,
    preparation: Preparation,
    report: impl FnOnce(Prepared) + Send + 'static,
) -> Preparing {
    let running = Arc::new(Mutex::new(Running::default()));
    let theirs = running.clone();
    spawn(move || {
        if !crate::leftovers::wait() {
            return;
        }
        let prepared = run(&preparation, &theirs);
        on_main(move || report(prepared));
    });
    Preparing {
        serial,
        waits: false,
        _commands: Commands(running),
    }
}

fn run(preparation: &Preparation, running: &Mutex<Running>) -> Prepared {
    let Some(repository) = repository(&preparation.folder) else {
        return without_git(preparation);
    };
    if let Some(cleared) = &preparation.again {
        return make_again(preparation, &repository, cleared, running);
    }
    let session = &preparation.session;
    let Some(message) = &preparation.worktree_for else {
        let problem = (preparation.setup_owed)
            .then(|| set_up(preparation, &preparation.folder, running).err())
            .flatten();
        let moment = (preparation.owns_folder)
            .then(|| moment(&repository, session))
            .flatten();
        let tree = moment.as_ref().map(|moment| moment.tree.clone());
        return Prepared {
            before: tree.or_else(|| before(&repository, session)),
            moment,
            problem,
            ..Prepared::default()
        };
    };
    if !repository.has_commit() {
        if preparation.is_scheduled {
            return Prepared {
                problem: Some(tr!("schedules-no-repository")),
                ..Prepared::default()
            };
        }
        return Prepared {
            place: Some(Place::Folder),
            before: before(&repository, session),
            ..Prepared::default()
        };
    }
    if let Some(StartPoint::Pull { pull }) = &preparation.starts_at {
        return pull::begin(preparation, &repository, pull, running);
    }
    let ((name, title), beginning) = std::thread::scope(|scope| {
        let beginning = scope.spawn(|| match &preparation.starts_at {
            None => latest::beginning(&repository, running).map_err(|error| no_worktree(&error)),
            Some(start) => latest::chosen(&repository, start, running)
                .map(|base| latest::Beginning { base, note: None }),
        });
        let names = if let Some(issue) = &preparation.issue {
            (issue.branch(), Some(title_of(&visible(&issue.title))))
        } else if preparation.is_scheduled {
            let first = message.lines().next().unwrap_or_default();
            (branch_name(first).unwrap_or_else(chance_name), None)
        } else {
            names_for(preparation.agent, message, running)
        };
        let beginning = beginning
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        (names, beginning)
    });
    let parent = crate::profile::worktrees().join(folder_name(&preparation.project_name));
    let made = beginning.and_then(|beginning| {
        let _alone = ADDING.lock().unwrap_or_else(PoisonError::into_inner);
        let reserved = &preparation.reserved;
        let made = repository.add_worktree_at(&beginning.base, &parent, &name, reserved);
        let made = made.map_err(|error| no_worktree(&error))?;
        Ok((made, beginning.note))
    });
    let (made, note) = match made {
        Ok(made) => made,
        Err(problem) => {
            return Prepared {
                title,
                problem: Some(problem),
                ..Prepared::default()
            };
        }
    };
    let worktree = Worktree {
        root: made.root,
        folder: made.folder,
        branch: made.branch,
        base: made.base,
        base_branch: made.base_branch,
    };
    Prepared {
        title,
        note,
        ..begin_in(preparation, &repository, worktree, running)
    }
}

fn without_git(preparation: &Preparation) -> Prepared {
    let problem = if let Some(cleared) = &preparation.again {
        let reason = tr!("clearing-no-branch", branch = cleared.branch.clone());
        Some(tr!("clearing-not-made", reason = reason))
    } else {
        (preparation.is_scheduled).then(|| tr!("schedules-no-repository"))
    };
    // There is nothing to prepare.
    let goes_on = problem.is_none() && preparation.worktree_for.is_some();
    Prepared {
        place: goes_on.then_some(Place::Folder),
        problem,
        ..Prepared::default()
    }
}

fn no_worktree(error: &std::io::Error) -> String {
    tr!("agent-no-worktree", reason = error.to_string())
}

/// Gets a worktree ready that was just made.
fn begin_in(
    preparation: &Preparation,
    repository: &Repository,
    worktree: Worktree,
    running: &Mutex<Running>,
) -> Prepared {
    let problem = set_up(preparation, &worktree.folder, running).err();
    let moment = moment(&repository.at(&worktree.folder), &preparation.session);
    Prepared {
        before: moment.as_ref().map(|moment| moment.tree.clone()),
        moment,
        place: Some(Place::Worktree(worktree)),
        problem,
        ..Prepared::default()
    }
}

fn make_again(
    preparation: &Preparation,
    repository: &Repository,
    cleared: &Cleared,
    running: &Mutex<Running>,
) -> Prepared {
    match bring_back(repository, cleared) {
        Ok(head) => Prepared {
            note: (head != cleared.head)
                .then(|| tr!("clearing-moved", branch = cleared.branch.clone())),
            ..begin_in(preparation, repository, cleared.worktree.clone(), running)
        },
        Err(reason) => Prepared {
            problem: Some(tr!("clearing-not-made", reason = reason)),
            ..Prepared::default()
        },
    }
}

/// Makes a worktree again that was deleted by itself, or puts it right if its deletion was cut
/// off. Returns the commit it is at, or why it is not there.
pub(crate) fn bring_back(repository: &Repository, cleared: &Cleared) -> Result<String, String> {
    let worktree = &cleared.worktree;
    let branch = Gone {
        name: &cleared.branch,
        head: cleared.is_unused().then_some(&*cleared.head),
        is_deleted: cleared.without_branch,
    };
    let _alone = ADDING.lock().unwrap_or_else(PoisonError::into_inner);
    let restored = repository.restore_worktree(&worktree.root, &branch);
    let name = || cleared.branch.clone();
    let head = restored.map_err(|problem| match problem {
        Unrestored::FolderTaken => {
            tr!("clearing-folder-taken", folder = with_tilde(&worktree.root))
        }
        Unrestored::NoBranch => tr!("clearing-no-branch", branch = name()),
        Unrestored::OtherBranch => tr!("clearing-other-branch", branch = name()),
        Unrestored::Git(error) => visible(&error.to_string()).into_owned(),
    })?;
    if worktree.folder.is_dir() {
        return Ok(head);
    }
    if let Err(error) = repository.clear_worktree(&worktree.root, false) {
        log::could_not_for("remove a worktree", format_args!("{error:?}"));
    }
    Err(tr!(
        "clearing-no-folder",
        folder = with_tilde(&worktree.folder)
    ))
}

/// Deletes the worktree, and its branch if nothing came of that and `drops_branch`. Fails with the
/// worktree still there. Returns whether the branch is gone.
pub(crate) fn clear(
    repository: &Repository,
    cleared: &Cleared,
    drops_branch: bool,
) -> Result<bool, Unremoved> {
    let root = &cleared.worktree.root;
    if let Err(error) = repository.clear_worktree(root, false)
        && root.exists()
    {
        return Err(error);
    }
    leave_parent(root);
    if !drops_branch || !cleared.is_unused() {
        return Ok(false);
    }
    let gone = repository.delete_unused_branch(&cleared.branch, &cleared.head);
    Ok(gone.unwrap_or_else(|error| {
        log::could_not("delete a branch", &error);
        false
    }))
}

/// Whether the worktree is still one with `branch`.
pub(crate) fn is_worktree(worktree: &Worktree, branch: &str) -> bool {
    repository(&worktree.root).is_some_and(|there| there.branch().as_deref() == Some(branch))
        && worktree.root.join(".git").exists()
}

/// Removes the folder of the project's worktrees once nothing is left in it.
fn leave_parent(root: &Path) {
    if let Some(parent) = root.parent() {
        let _ = std::fs::remove_dir(parent);
    }
}

fn before(repository: &Repository, session: &str) -> Option<String> {
    if !repository.is_repository() {
        return None;
    }
    let tree = repository.snapshot().ok()?;
    keep(repository, session, &[&tree], None);
    Some(tree)
}

/// Records a folder to be taken back to it. `None` if that would not last.
fn moment(repository: &Repository, session: &str) -> Option<Moment> {
    let moment = from_git(repository.moment().ok()?);
    let trees = [&*moment.tree, &*moment.index, &*moment.rules];
    keep(repository, session, &trees, Some(&moment.head)).then_some(moment)
}

/// Whether Git keeps them until the session is deleted.
fn keep(repository: &Repository, session: &str, trees: &[&str], commit: Option<&str>) -> bool {
    repository
        .keep(session, trees, commit)
        .inspect_err(|error| log::could_not("keep what a turn began with", error))
        .is_ok()
}

/// Runs the project's setup command in the user's login shell.
fn set_up(
    preparation: &Preparation,
    folder: &Path,
    running: &Mutex<Running>,
) -> Result<(), String> {
    if preparation.setup.is_empty() {
        return Ok(());
    }
    let failed = |reason: String| tr!("agent-setup-failed", reason = reason);
    let log = ErrorLog::create(&preparation.log);
    let log = log.map_err(|error| failed(error.to_string()))?;
    let output = || log.output().map_err(|error| failed(error.to_string()));
    let (project, port) = (&preparation.project, preparation.port);
    let mut command = shell(&preparation.setup, folder, project, port);
    command.stdout(output()?).stderr(output()?);
    match wait(&mut command, running, None, |_| {}) {
        Ok(true) => Ok(()),
        Ok(false) => Err(failed(log.finish())),
        Err(error) => Err(failed(error.to_string())),
    }
}

/// Runs `command` in a process group of its own, so that all it starts can be stopped. Returns
/// whether it succeeded.
fn wait(
    command: &mut Command,
    running: &Mutex<Running>,
    limit: Option<Duration>,
    started: impl FnOnce(&mut Child),
) -> std::io::Result<bool> {
    let began = Instant::now();
    let id;
    {
        let mut running = lock(running);
        if running.stopped {
            return Ok(false);
        }
        let mut child = lead_group(command).spawn()?;
        started(&mut child);
        id = child.id();
        running.children.insert(id, child);
    }
    loop {
        {
            let mut running = lock(running);
            let Some(child) = running.children.get_mut(&id) else {
                return Ok(false);
            };
            if let Some(status) = child.try_wait()? {
                running.children.remove(&id);
                return Ok(status.success());
            }
            if limit.is_some_and(|limit| began.elapsed() > limit) {
                end_group(child);
            }
        }
        std::thread::sleep(POLL);
    }
}

/// A branch name for the work that `message` asks for, and a title if the agent gave one.
fn names_for(
    agent: &dyn Agent,
    message: &str,
    running: &Mutex<Running>,
) -> (String, Option<String>) {
    let answer = ask_for_names(agent, message, running).unwrap_or_default();
    let (branch, title) = names_in(&answer);
    let branch = branch
        .or_else(|| branch_name(message.lines().next().unwrap_or_default()))
        .unwrap_or_else(chance_name);
    (branch, title)
}

/// The branch name and the title in the agent's answer: a line each.
fn names_in(answer: &str) -> (Option<String>, Option<String>) {
    let mut lines = answer
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    // A sentence is no name, and what follows one is no title.
    let Some(branch) = lines
        .next()
        .filter(|line| !line.contains(char::is_whitespace))
        .and_then(branch_name)
    else {
        return (None, None);
    };
    let title = lines.next().map(|line| title_of(&visible(line)));
    (Some(branch), title)
}

fn ask_for_names(agent: &dyn Agent, message: &str, running: &Mutex<Running>) -> Option<String> {
    let input = message[..message.floor_char_boundary(NAMING_INPUT)].to_owned();
    if input.trim().is_empty() {
        return None;
    }
    let began = Instant::now();
    let until = Until {
        limit: NAMING_LIMIT,
        stopped: &|| lock(running).stopped,
    };
    let arguments = agent.naming(&mut Asked::until(agent, until))?;
    let mut command = agent_command(agent, &std::env::temp_dir())?;
    command.args(arguments);
    let mut output = None;
    let left = NAMING_LIMIT.saturating_sub(began.elapsed());
    let done = wait(&mut command, running, Some(left), |child| {
        // Both fit in a pipe's buffer.
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(input.as_bytes());
        }
        output = child.stdout.take();
    });
    if !done.is_ok_and(|success| success) {
        return None;
    }
    let mut answer = String::new();
    output?.read_to_string(&mut answer).ok()?;
    Some(answer)
}

/// The files in `folder` that a message can name, with their folders; `report` runs on the main
/// thread.
pub(crate) fn list_files(folder: PathBuf, report: impl FnOnce(Vec<String>) + Send + 'static) {
    spawn(move || {
        let mut files = repository(&folder)
            .and_then(|repository| repository.files().ok())
            .unwrap_or_else(|| walk(&folder));
        // Shown as it is or not at all.
        files.retain(|file| matches!(visible(file), Cow::Borrowed(_)) && !file.contains('\n'));
        files.truncate(MAX_FILES);
        let files = with_folders(files);
        on_main(move || report(files));
    });
}

/// The files in a folder that is no repository, without hidden ones.
fn walk(folder: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = VecDeque::from([folder.to_path_buf()]);
    while let Some(next) = folders.pop_front() {
        for entry in std::fs::read_dir(next).into_iter().flatten().flatten() {
            let path = entry.path();
            let Some(name) = path.strip_prefix(folder).ok().and_then(Path::to_str) else {
                continue;
            };
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push_back(path),
                Ok(kind) if kind.is_file() => files.push(name.to_owned()),
                _ => {}
            }
            if files.len() + folders.len() >= MAX_WALKED {
                return files;
            }
        }
    }
    files
}

/// Asks the agent for its commands in `folder`; `report` runs on the main thread.
pub(crate) fn list_commands(
    agent: &'static dyn Agent,
    folder: PathBuf,
    report: impl FnOnce(Vec<redshift_agent::Command>) + Send + 'static,
) {
    spawn(move || {
        let commands = ask_for_commands(agent, &folder).unwrap_or_default();
        on_main(move || report(commands));
    });
}

fn ask_for_commands(agent: &dyn Agent, folder: &Path) -> Option<Vec<redshift_agent::Command>> {
    let start = agent.listing()?;
    let events = hear_out(agent_command(agent, folder)?, start, LISTING_LIMIT)?;
    events.into_iter().find_map(|event| match event {
        Event::Commands(commands) => Some(commands),
        _ => None,
    })
}

/// Whether the agent can cut the conversation there, as far as that can be tried; if not, why.
/// Returns the conversation to go on with if there is one already.
pub(crate) fn can_cut(
    agent: &dyn Agent,
    folder: &Path,
    cut: &Cut,
) -> Result<Option<String>, String> {
    let host = host(folder).map_err(|error| error.to_string())?;
    let Some(trial) = agent.trial(cut, &host) else {
        return Ok(None);
    };
    let command = agent_command(agent, folder);
    let heard = command.and_then(|command| hear_out(command, trial, LISTING_LIMIT));
    agent
        .can_cut(&heard.unwrap_or_default())
        .map_err(|trouble| explain(agent, &trouble))
}

/// The agent's program in `folder`, for a short question.
fn agent_command(agent: &dyn Agent, folder: &Path) -> Option<Command> {
    let mut command = command_of(&agent.program())?;
    command
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Some(command)
}

/// Records what changed in `folder` since `before`, if something did; `report` runs on the main
/// thread.
pub(crate) fn capture(
    session: String,
    folder: PathBuf,
    before: String,
    report: impl FnOnce(Option<TurnChanges>) + Send + 'static,
) {
    spawn(move || {
        let changes = repository(&folder).and_then(|repository| {
            let after = repository.snapshot().ok()?;
            if after == before {
                return None;
            }
            keep(&repository, &session, &[&before, &after], None);
            let stats = repository.stats(&before, &after).ok()?;
            Some(TurnChanges {
                before,
                after,
                files: stats.files,
                added: stats.added,
                removed: stats.removed,
            })
        });
        on_main(move || report(changes));
    });
}

/// The branch that was made with `worktree`.
pub(crate) fn made(worktree: Worktree) -> Made {
    Made {
        branch: worktree.branch,
        base: worktree.base,
        base_branch: worktree.base_branch,
    }
}

/// What only one worktree has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    /// `None` if that cannot be told, as when it is gone.
    pub(crate) left: Option<Left>,
    /// All of it, to tell whether something changed.
    pub(crate) moment: Option<Moment>,
}

impl Kept {
    pub(crate) fn loses_nothing(&self) -> bool {
        loses_nothing(self.left.as_ref())
    }
}

/// Whether nothing is lost without a worktree that has this. Not if that could not be told.
pub(crate) fn loses_nothing(left: Option<&Left>) -> bool {
    left.is_some_and(Left::loses_nothing)
}

/// What only the worktree has; `None` if that cannot be told.
pub(crate) fn left(worktree: Worktree) -> Option<Left> {
    repository(&worktree.folder)?.left(&made(worktree)).ok()
}

/// What `look` finds in the worktrees of sessions, in their order and without those that are not
/// there.
pub(crate) fn look_at_all<T: Send>(
    worktrees: Vec<(String, Worktree)>,
    look: impl Fn(Worktree) -> T + Sync,
) -> Vec<(String, T)> {
    let there = worktrees.into_iter().enumerate();
    let queue = Mutex::new(there.filter(|(_, (_, worktree))| worktree.root.exists()));
    let next = || {
        let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.next()
    };
    let looked = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..LOOKS {
            scope.spawn(|| {
                while let Some((place, (session, worktree))) = next() {
                    let found = look(worktree);
                    let mut looked = looked.lock().unwrap_or_else(PoisonError::into_inner);
                    looked.insert(place, (session, found));
                }
            });
        }
    });
    let looked = looked.into_inner().unwrap_or_else(PoisonError::into_inner);
    looked.into_values().collect()
}

pub(crate) fn inspect(worktree: Worktree) -> Kept {
    let Some(repository) = repository(&worktree.folder) else {
        return Kept::default();
    };
    Kept {
        left: repository.left(&made(worktree)).ok(),
        moment: repository.moment().ok().map(from_git),
    }
}

/// Whether nothing was done in a worktree. Not if that cannot be told.
pub(crate) fn is_unused(worktree: Worktree) -> bool {
    repository(&worktree.folder)
        .is_some_and(|there| there.is_unused(&made(worktree)).unwrap_or(false))
}

/// What may be lost with a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Loss {
    Nothing,
    /// What the user agreed to, and nothing if it has something else by now.
    Agreed(Kept),
    Anything,
}

impl Loss {
    /// Whether the worktree may go with what it has now.
    fn covers(self, worktree: &Worktree) -> bool {
        match self {
            Self::Nothing => false,
            Self::Agreed(kept) => {
                kept.left.is_some() && !kept.loses_nothing() && inspect(worktree.clone()) == kept
            }
            Self::Anything => true,
        }
    }
}

/// Removes a worktree of the repository `project` is in. One with which more than `loss` would be
/// lost stays, and `kept` hears why on the main thread.
pub(crate) fn remove(
    project: PathBuf,
    worktree: Worktree,
    loss: Loss,
    kept: impl FnOnce(PathBuf, String) + Send + 'static,
) {
    spawn(move || {
        let Some(repository) = repository(&project) else {
            return;
        };
        if let Err(why) = remove_now(&repository, &worktree, loss) {
            on_main(move || {
                let reason = match why {
                    Unremoved::Loses => tr!("removal-would-lose"),
                    Unremoved::Git(error) => visible(&error.to_string()).into_owned(),
                };
                kept(worktree.root, reason);
            });
        }
    });
}

fn remove_now(repository: &Repository, worktree: &Worktree, loss: Loss) -> Result<(), Unremoved> {
    let discard = loss.covers(worktree);
    let (root, branch, base) = (&worktree.root, &worktree.branch, &worktree.base);
    repository.remove_worktree(root, branch, base, discard)?;
    leave_parent(root);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use redshift_agent::{
        Abilities, Ask, Guide, Health, Host, Launch, Model, Program, Start, Trouble,
    };

    use super::*;

    /// Its program does not answer what it is asked before it is to give names.
    struct Silent {
        /// Made by the program when it is to give names.
        asked: PathBuf,
    }

    impl Agent for Silent {
        fn name(&self) -> &'static str {
            "Silent"
        }

        fn program(&self) -> Program {
            Program {
                name: "sh",
                folders: &[],
                unset: &[],
                set: &[],
            }
        }

        fn naming(&self, ask: &mut dyn Ask) -> Option<Vec<String>> {
            assert_eq!(ask.run(&["-c", "exec sleep 60"], ""), None);
            let script = format!("echo > '{}'", self.asked.display());
            Some(vec!["-c".into(), script])
        }

        fn abilities(&self) -> Abilities {
            unimplemented!()
        }

        fn models(&self) -> Option<Vec<Model>> {
            unimplemented!()
        }

        fn health(&self, _: &mut dyn Ask) -> Health {
            unimplemented!()
        }

        fn guide(&self) -> Guide {
            unimplemented!()
        }

        fn mention(&self, _: &str) -> String {
            unimplemented!()
        }

        fn launch(&self, _: &Launch, _: &Host) -> Start {
            unimplemented!()
        }

        fn listing(&self) -> Option<Start> {
            unimplemented!()
        }

        fn trial(&self, _: &Cut, _: &Host) -> Option<Start> {
            unimplemented!()
        }

        fn can_cut(&self, _: &[Event]) -> Result<Option<String>, Trouble> {
            unimplemented!()
        }
    }

    /// A repository with a commit and a worktree of it, in a folder that goes with this.
    pub(crate) struct Fixture {
        pub(crate) folder: PathBuf,
        pub(crate) repository: Repository,
        worktree: Worktree,
    }

    impl Fixture {
        pub(crate) fn new() -> Self {
            let folder =
                std::env::temp_dir().join(format!("redshift-work-{}", redshift_core::id::new_id()));
            let project = folder.join("shop");
            std::fs::create_dir_all(&project).unwrap();
            git(&project, &["init", "-q", "-b", "main"]);
            git(&project, &["commit", "-q", "--allow-empty", "-m", "one"]);
            let repository = repository(&project).unwrap();
            let made = repository
                .add_worktree_at(
                    &repository.here().unwrap(),
                    &folder.join("worktrees"),
                    "fix",
                    &[],
                )
                .unwrap();
            let worktree = Worktree {
                root: made.root,
                folder: made.folder,
                branch: made.branch,
                base: made.base,
                base_branch: made.base_branch,
            };
            Self {
                folder,
                repository,
                worktree,
            }
        }

        fn commit_on_no_branch(&self) {
            let there = &self.worktree.folder;
            git(there, &["switch", "-q", "--detach"]);
            git(there, &["commit", "-q", "--allow-empty", "-m", "loose"]);
        }

        fn remove(&self, loss: Loss) -> Result<(), Unremoved> {
            remove_now(&self.repository, &self.worktree, loss)
        }

        fn is_there(&self) -> bool {
            self.worktree.root.exists()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    pub(crate) fn git(folder: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(folder)
            .status();
        assert!(status.unwrap().success(), "{args:?}");
    }

    #[test]
    fn a_folder_that_is_in_the_way_of_a_worktree_is_named_in_one_line() {
        let fixture = Fixture::new();
        let taken = fixture.folder.join("a\nb");
        std::fs::create_dir(&taken).unwrap();
        let cleared = Cleared {
            worktree: Worktree {
                root: taken.clone(),
                folder: taken.clone(),
                ..fixture.worktree.clone()
            },
            branch: "fix".into(),
            head: fixture.worktree.base.clone(),
            without_branch: false,
            at: 0,
        };
        let why = bring_back(&fixture.repository, &cleared).unwrap_err();
        let folder = with_tilde(&taken);
        assert!(!folder.contains('\n'));
        assert_eq!(why, tr!("clearing-folder-taken", folder = folder));
    }

    #[test]
    fn a_worktree_goes_only_if_nothing_is_lost() {
        let fixture = Fixture::new();
        assert!(loses_nothing(left(fixture.worktree.clone()).as_ref()));
        // After the look.
        fixture.commit_on_no_branch();
        assert!(!loses_nothing(left(fixture.worktree.clone()).as_ref()));
        assert!(matches!(
            fixture.remove(Loss::Nothing),
            Err(Unremoved::Loses)
        ));
        assert!(fixture.is_there());
        git(&fixture.worktree.folder, &["branch", "-q", "saved"]);
        fixture.remove(Loss::Nothing).unwrap();
        assert!(!fixture.is_there());
    }

    #[test]
    fn many_worktrees_are_told_in_their_order() {
        let fixture = Fixture::new();
        let here = fixture.repository.here().unwrap();
        let mut all = Vec::new();
        for number in 0..2 * LOOKS {
            let name = format!("w{number}");
            let made = fixture
                .repository
                .add_worktree_at(&here, &fixture.folder.join("worktrees"), &name, &[])
                .unwrap();
            for file in 0..number {
                std::fs::write(made.folder.join(format!("{file}.txt")), "mine\n").unwrap();
            }
            let worktree = Worktree {
                root: made.root,
                folder: made.folder,
                branch: made.branch,
                base: made.base,
                base_branch: made.base_branch,
            };
            all.push((name, worktree));
        }
        std::fs::remove_dir_all(&all[1].1.root).unwrap();
        let looked = look_at_all(all, left);
        let files: Vec<_> = looked
            .into_iter()
            .map(|(name, left)| (name, left.unwrap().files))
            .collect();
        let there = (0..2 * LOOKS).filter(|number| *number != 1);
        let expected: Vec<_> = there.map(|number| (format!("w{number}"), number)).collect();
        assert_eq!(files, expected);
    }

    #[test]
    fn only_what_the_user_agreed_to_is_lost() {
        let fixture = Fixture::new();
        fixture.commit_on_no_branch();
        let before = inspect(fixture.worktree.clone());
        std::fs::write(fixture.worktree.folder.join("new.txt"), "mine\n").unwrap();
        assert!(matches!(
            fixture.remove(Loss::Agreed(before)),
            Err(Unremoved::Loses)
        ));
        assert!(fixture.is_there(), "there is a new file by now");
        let now = inspect(fixture.worktree.clone());
        fixture.remove(Loss::Agreed(now)).unwrap();
        assert!(!fixture.is_there());
    }

    #[test]
    fn a_stop_ends_what_is_asked_before_the_names() {
        let asked = std::env::temp_dir().join(redshift_core::id::new_id());
        let silent = Silent {
            asked: asked.clone(),
        };
        let running = Arc::new(Mutex::new(Running::default()));
        let commands = Commands(running.clone());
        let began = Instant::now();
        let names = std::thread::scope(|scope| {
            let names = scope.spawn(|| ask_for_names(&silent, "Fix it", &running));
            std::thread::sleep(Duration::from_millis(300));
            drop(commands);
            names.join().unwrap()
        });
        assert_eq!(names, None);
        assert!(began.elapsed() < NAMING_LIMIT / 2);
        assert!(!asked.exists(), "the names are not asked for any more");
    }

    #[test]
    fn an_answer_has_a_branch_and_a_title() {
        let names = |answer| {
            let (branch, title) = names_in(answer);
            (branch.unwrap_or_default(), title.unwrap_or_default())
        };
        let both = |branch: &str, title: &str| (branch.to_owned(), title.to_owned());
        assert_eq!(
            names("add-zip-shipping\n\n 郵便番号で送料を計算 \n"),
            both("add-zip-shipping", "郵便番号で送料を計算")
        );
        assert_eq!(names("add-zip"), both("add-zip", ""));
        assert_eq!(names("I cannot do that.\nSorry"), both("", ""));
        assert_eq!(names(""), both("", ""));
        assert_eq!(names("fix\na\u{202E}b"), both("fix", "a⟨U+202E⟩b"));
    }
}
