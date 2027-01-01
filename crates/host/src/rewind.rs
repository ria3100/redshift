// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Takes a session's conversation and files back, on a thread of its own. Nothing is touched before
//! the agent has stopped, the conversation is known to be cut where it should, and the folder is
//! saved.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use redshift_agent::Agent;
use redshift_core::log;
use redshift_core::rewind::{Commits, Cut, Facts, Moment, Moved, Obstacle, Rewind, Stage, judge};
use redshift_core::saving::Failing;
use redshift_core::store::{Saved, Store};
use redshift_core::text::{visible, visible_in_one_line};
use redshift_git::{self as git, Altered, Pushed, Reach, Repository};
use redshift_os::files::make_folders;
use redshift_os::lock::SharedLock;
use redshift_os::on_main;

use crate::leftovers;
use crate::operation::Stopping;
use crate::work::{self, repository, spawn};

/// For an agent to end after it was told to.
const STOP_LIMIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(50);
/// The names below which Git keeps what a folder was.
const SAVED: &str = "saved";
const UNDONE: &str = "undone";

/// In the data: what writes files has it. It is never removed.
const LOCK: &str = "rewind.lock";

/// Whether the host ends. Read for as long as something is written.
static ENDS: RwLock<bool> = RwLock::new(false);

fn writing() -> RwLockReadGuard<'static, bool> {
    ENDS.read().unwrap_or_else(PoisonError::into_inner)
}

/// Waits until nothing is being written, and lets nothing more be.
pub(crate) fn settle() {
    *ENDS.write().unwrap_or_else(PoisonError::into_inner) = true;
}

/// What has to be had to write files, which the host keeps in `has` from then on. Fails with what to
/// tell the user if a Git still writes that a host before this one began: it goes on when its host
/// is killed.
pub(crate) fn lock(
    has: &mut Option<Arc<SharedLock>>,
    data: &Path,
) -> Result<Arc<SharedLock>, String> {
    if let Some(lock) = has {
        return Ok(lock.clone());
    }
    let taken = make_folders(data).and_then(|()| SharedLock::try_take(&data.join(LOCK)));
    let lock = taken
        .map_err(|error| tr!("rewind-no-lock", reason = error.to_string()))?
        .ok_or_else(|| tr!("rewind-still-writes"))?;
    Ok(has.insert(Arc::new(lock)).clone())
}

/// The process of the Git because of which [`lock`] failed, if there is one.
pub(crate) fn writer(data: &Path) -> Option<u32> {
    SharedLock::holder(&data.join(LOCK)).ok().flatten()
}

/// As if Git wrote files until this is dropped.
#[cfg(test)]
pub(crate) fn hold_up() -> RwLockReadGuard<'static, bool> {
    writing()
}

/// What taking the files back does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    now: Moment,
    pub(crate) commits: Commits,
    pub(crate) changed: Vec<Altered>,
    /// How many files are left alone because Git ignored them then.
    pub(crate) kept: usize,
    /// What to come back to, which leaves them alone too.
    pub(crate) saved: Moment,
}

#[cfg(test)]
impl Plan {
    /// One that changes nothing.
    pub(crate) fn testing(now: Moment) -> Self {
        Self {
            saved: now.clone(),
            now,
            commits: Commits::Same,
            changed: Vec::new(),
            kept: 0,
        }
    }
}

/// What the main thread knows about the folder.
#[derive(Clone, Copy, Default)]
pub(crate) struct Around {
    pub(crate) shared: bool,
    pub(crate) leftover: bool,
    pub(crate) pushing: bool,
}

/// The files that are to be taken back.
pub(crate) struct Files {
    pub(crate) wanted: Moment,
    pub(crate) around: Around,
    /// What the user has seen. Nothing else is done.
    pub(crate) shown: Option<Plan>,
    pub(crate) lock: Arc<SharedLock>,
}

pub(crate) struct Job {
    pub(crate) session: String,
    pub(crate) folder: PathBuf,
    pub(crate) store: Store,
    /// Whose conversation it is.
    pub(crate) talks_to: &'static dyn Agent,
    /// The threads of the agents that were told to end.
    pub(crate) agents: Vec<JoinHandle<()>>,
    /// Those that were told to stop because they may change the files.
    pub(crate) operations: Vec<Stopping>,
    /// Where the conversation is to be cut.
    pub(crate) trial: Option<Cut>,
    pub(crate) files: Option<Files>,
    /// The folder is the session's own, so it can be saved.
    pub(crate) saves: bool,
    /// Undoes what `record` has, instead of making that.
    pub(crate) undoes: bool,
    pub(crate) record: Rewind,
    /// The undo there was before, which this one takes the place of.
    pub(crate) old: Option<Rewind>,
}

/// What came of it.
pub(crate) enum Outcome {
    /// The files are there. The session is to follow.
    /// The conversation to go on with may be there already.
    Done(Box<Rewind>, Option<String>),
    /// It would do something else than what was shown. Nothing was touched.
    Differs(Box<Plan>),
    /// Nothing was touched, or all was put back.
    Refused(String),
    /// The files are in between.
    Stuck(Box<Rewind>, String),
}

/// `report` runs on the main thread, with the reason if the files cannot be taken back.
pub(crate) fn look(
    folder: PathBuf,
    wanted: Moment,
    around: Around,
    report: impl FnOnce(Result<Plan, String>) + Send + 'static,
) {
    spawn(move || {
        let plan = plan(&folder, &wanted, around);
        on_main(move || report(plan));
    });
}

/// `report` runs on the main thread.
pub(crate) fn begin(job: Job, report: impl FnOnce(Outcome) + Send + 'static) {
    spawn(move || {
        if !leftovers::wait() {
            return;
        }
        if let Some(outcome) = run(job).unwrap_or_else(Some) {
            on_main(move || report(outcome));
        }
    });
}

fn git_for(folder: &Path) -> Result<Repository, String> {
    repository(folder).ok_or_else(|| tr!("rewind-no-git"))
}

fn plan(folder: &Path, wanted: &Moment, around: Around) -> Result<Plan, String> {
    let look = git_for(folder)?
        .look(&to_git(wanted))
        .map_err(|error| tr!("rewind-look-failed", reason = error.to_string()))?;
    let name = |path: PathBuf| visible_in_one_line(&path.to_string_lossy()).into_owned();
    let facts = Facts {
        now: look.now.map(from_git),
        shared: around.shared,
        leftover: around.leftover,
        pushing: around.pushing,
        ongoing: look.ongoing,
        sparse: look.sparse,
        submodule: look.submodule.map(name),
        in_the_way: look.in_the_way.map(name),
        moved: look.moved.map(|moved| Moved {
            commits: moved.commits,
            pushed: match moved.pushed {
                Pushed::No => Some(false),
                Pushed::Yes => Some(true),
                Pushed::Unknown => None,
            },
        }),
    };
    let commits = judge(&facts, wanted).map_err(reason)?;
    let now = facts.now.ok_or_else(|| reason(Obstacle::Unrecorded))?;
    let saved = look.saved.map(from_git);
    let saved = saved.ok_or_else(|| reason(Obstacle::Unrecorded))?;
    Ok(Plan {
        now,
        commits,
        changed: look.changed,
        kept: look.kept.len(),
        saved,
    })
}

fn reason(obstacle: Obstacle) -> String {
    match obstacle {
        Obstacle::Shared => tr!("rewind-shared"),
        Obstacle::Leftover => tr!("rewind-leftover"),
        Obstacle::Pushing => tr!("rewind-pushing"),
        Obstacle::Ongoing => tr!("rewind-ongoing"),
        Obstacle::Unrecorded => tr!("rewind-unrecorded"),
        Obstacle::OtherBranch { wanted: Some(name) } => {
            tr!("rewind-other-branch", branch = visible(&name).into_owned())
        }
        Obstacle::OtherBranch { wanted: None } => tr!("rewind-had-no-branch"),
        Obstacle::Sparse => tr!("rewind-sparse"),
        Obstacle::Submodule(path) => tr!("rewind-submodule", path = path),
        Obstacle::InTheWay(path) => tr!("rewind-in-the-way", path = path),
    }
}

/// An `Err` is an outcome before anything was touched, and so is `None`: the host ends.
fn run(job: Job) -> Result<Option<Outcome>, Outcome> {
    let refused = |text: String| Outcome::Refused(text);
    let Job {
        session,
        folder,
        store,
        mut record,
        old,
        undoes,
        ..
    } = job;
    if !has_ended(&job.agents, &session) {
        return Err(refused(tr!("rewind-not-stopped")));
    }
    if !job.operations.iter().all(Stopping::wait) {
        return Err(refused(tr!("rewind-operation-not-stopped")));
    }
    let copy = match &job.trial {
        Some(cut) => work::can_cut(job.talks_to, &folder, cut)
            .map_err(|reason| refused(tr!("rewind-no-cut", reason = reason)))?,
        None => None,
    };
    let ready = match &job.files {
        Some(files) => {
            let plan = plan(&folder, &files.wanted, files.around).map_err(refused)?;
            if files.shown.as_ref() != Some(&plan) {
                return Err(Outcome::Differs(Box::new(plan)));
            }
            Some((plan, files))
        }
        None => None,
    };

    let writes = writing();
    if *writes {
        return Ok(None);
    }
    let failed = |error: std::io::Error| tr!("rewind-not-saved", reason = error.to_string());
    let git = git_for(&folder);
    let saved = match (&ready, &git) {
        (Some((plan, _)), _) => Some(plan.saved.clone()),
        // Without the files, what they are now is saved if it can be.
        (None, Ok(git)) if job.saves && !undoes => git.moment().ok().map(from_git),
        _ => None,
    };
    if undoes {
        if let (Some(saved), Ok(git)) = (&saved, &git) {
            git.save(&session, UNDONE, &to_git(saved))
                .map_err(|error| refused(failed(error)))?;
        }
    } else {
        let kept = match (&saved, &git) {
            (Some(saved), Ok(git)) => Some(git.save(&session, SAVED, &to_git(saved))),
            _ => None,
        };
        match kept {
            Some(Ok(name)) => (record.moment, record.kept) = (saved.clone(), Some(name)),
            Some(Err(error)) if ready.is_some() => return Err(refused(failed(error))),
            _ => {}
        }
        record.files = ready.is_some();
    }
    record.stage = Stage::Begun;
    store
        .save_rewind(&session, &record)
        .and_then(|()| store.wait_for(Saved::Rewind(&session), Failing::Drop))
        .map_err(|error| refused(failed(error)))?;

    let (Some((plan, files)), Ok(git)) = (ready, git) else {
        return Ok(Some(Outcome::Done(Box::new(record), copy)));
    };
    let reach = match plan.commits {
        Commits::Same | Commits::Back(_) => Reach::Branch,
        Commits::Stay { .. } => Reach::Files,
    };
    let git = git.with_lock(files.lock.clone());
    let went = git.go(&to_git(&plan.now), &to_git(&files.wanted), reach);
    let Err(failure) = went else {
        return Ok(Some(Outcome::Done(Box::new(record), copy)));
    };
    let text = failure.error.to_string();
    if !failure.restored {
        return Ok(Some(Outcome::Stuck(
            Box::new(record),
            tr!("rewind-stuck", reason = text),
        )));
    }
    // The undo there was is there again.
    let restored = match &old {
        Some(old) => {
            if let Some(moment) = &old.moment {
                let _ = git.save(&session, SAVED, &to_git(moment));
            }
            store.save_rewind(&session, old)
        }
        None => store.remove_rewind(&session),
    };
    if let Err(error) = restored {
        log::could_not("save what undoes a rewind", &error);
    }
    Err(refused(tr!("rewind-put-back", reason = text)))
}

/// Whether the session has no agent any more. One that was told to end counts until what it ran is
/// ended too.
pub(crate) fn has_ended(agents: &[JoinHandle<()>], session: &str) -> bool {
    let began = Instant::now();
    loop {
        let runs = agents.iter().any(|agent| !agent.is_finished());
        if !runs && !leftovers::runs(session) {
            return true;
        }
        if began.elapsed() > STOP_LIMIT {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

/// Where Git has the moment to undo to, if there is one.
pub(crate) fn saved_name(session: &str) -> String {
    format!("refs/redshift/{session}/{SAVED}")
}

/// Lets go of what Git keeps for a session that is gone, or only of the moment that an undo went
/// back to.
pub(crate) fn release(folder: PathBuf, session: String, all: bool) {
    spawn(move || {
        let Some(repository) = repository(&folder).filter(Repository::is_repository) else {
            return;
        };
        if let Err(error) = repository.release(&session, (!all).then_some(SAVED)) {
            log::could_not("remove references", &error);
        }
    });
}

pub(crate) fn to_git(moment: &Moment) -> git::Moment {
    git::Moment {
        head: moment.head.clone(),
        branch: moment.branch.clone(),
        index: moment.index.clone(),
        tree: moment.tree.clone(),
        rules: moment.rules.clone(),
    }
}

pub(crate) fn from_git(moment: git::Moment) -> Moment {
    Moment {
        head: moment.head,
        branch: moment.branch,
        index: moment.index,
        tree: moment.tree,
        rules: moment.rules,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use redshift_core::rewind::Talk;

    use super::*;

    #[test]
    fn the_file_in_the_way_is_named_in_one_line() {
        let folder =
            std::env::temp_dir().join(format!("redshift-rewind-{}", redshift_core::id::new_id()));
        fs::create_dir(&folder).unwrap();
        for arguments in [
            &["init", "-q"][..],
            &["commit", "-q", "--allow-empty", "-m", "one"],
        ] {
            let done = Command::new("git")
                .args(["-c", "user.name=a", "-c", "user.email=a@example.com"])
                .args(["-c", "commit.gpgsign=false"])
                .args(arguments)
                .current_dir(&folder)
                .status();
            assert!(done.unwrap().success());
        }
        let file = folder.join("a\n\u{202E}b");
        fs::write(&file, "of then").unwrap();
        let then = from_git(repository(&folder).unwrap().moment().unwrap());
        fs::remove_file(&file).unwrap();
        fs::write(folder.join(".gitignore"), "a*\n").unwrap();
        fs::write(&file, "ignored now").unwrap();
        let why = plan(&folder, &then, Around::default()).unwrap_err();
        assert!(why.contains("a⟨U+000A⟩⟨U+202E⟩b"), "{why}");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn nothing_is_touched_once_the_host_ends() {
        crate::leftovers::testing::run_alone("rewind::tests::begins_when_the_host_has_ended");
    }

    #[test]
    #[ignore = "it is run by the test above"]
    fn begins_when_the_host_has_ended() {
        if !crate::leftovers::testing::is_alone() {
            return;
        }
        let data = std::env::temp_dir().join(redshift_core::id::new_id());
        let store = Store::new(&data);
        let record = Rewind {
            stage: Stage::Begun,
            at: 0,
            items: Vec::new(),
            talk: Talk {
                conversation: None,
                started: false,
                cut: None,
                last: None,
                lost: None,
            },
            moment: None,
            files: false,
            kept: None,
        };
        let job = || Job {
            session: "a".into(),
            folder: data.clone(),
            store: store.clone(),
            talks_to: redshift_agent::agent(&redshift_core::agent::AgentId::ClaudeCode).unwrap(),
            agents: Vec::new(),
            operations: Vec::new(),
            trial: None,
            files: None,
            saves: false,
            undoes: false,
            record: record.clone(),
            old: None,
        };
        let record = || data.join("sessions/a.rewind").exists();
        settle();
        assert!(matches!(run(job()), Ok(None)));
        assert!(!record(), "it is not halfway");
        *ENDS.write().unwrap() = false;
        assert!(matches!(run(job()), Ok(Some(Outcome::Done(..)))));
        assert!(record());
        fs::remove_dir_all(&data).unwrap();
    }
}
