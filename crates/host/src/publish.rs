// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How far a session's work has come on its way to GitHub: commits, pushes and the pull request.
//! Git and the `gh` command are asked on a thread.

use std::io;
use std::path::{Path, PathBuf};

use redshift_core::pull::{LastSeen, PullRef, PullState, Pulls};
use redshift_core::queue::{Asks, Goal};
use redshift_core::timeline::NotAsked;
use redshift_core::watch::Watch;
use redshift_git::{Destination, Known, Publication, PullBranch};
use redshift_os::on_main;
use serde_json::Value;

use crate::checks::{self, Check, Outcome};
use crate::github::{Output, Trouble, gh, is_github, owner};
use redshift_protocol::contract::{Step, StepObstacle};

const PULL_FIELDS: &str = "number,title,url,state,isDraft,mergeable,mergeStateStatus,baseRefName,headRefName,headRefOid,\
    statusCheckRollup";
/// Answers that have to fail to come before that is shown: the network is often gone for a moment.
const FAILURES: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pull {
    pub(crate) number: u32,
    pub(crate) title: String,
    pub(crate) url: String,
    pub(crate) state: PullState,
    pub(crate) base: String,
    /// The branch it is made from, under its name on GitHub.
    head: String,
    /// The last commit of that branch on GitHub.
    pub(crate) commit: String,
    pub(crate) conflicts: bool,
    /// It has to have the latest commit of its base before it can be merged.
    pub(crate) is_behind: bool,
    /// The worst of its checks; `None` without checks.
    pub(crate) checks: Option<Outcome>,
    pub(crate) failed: Vec<Check>,
}

impl Pull {
    pub(crate) fn is_open(&self) -> bool {
        self.state.is_open()
    }

    /// Of two of one branch the greater one counts.
    fn rank(&self) -> (bool, u32) {
        (self.is_open(), self.number)
    }

    fn pull_ref(&self, branch: &str) -> Option<PullRef> {
        let mut path = self.url.strip_prefix("https://")?.split('/');
        Some(PullRef {
            host: path.next()?.to_owned(),
            repository: format!("{}/{}", path.next()?, path.next()?),
            number: self.number,
            branch: branch.to_owned(),
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Progress {
    #[default]
    Idle,
    Reading,
    /// Something changed since the reading began.
    ReadingOld,
}

/// What is known of whether the branch has a pull request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Answer {
    #[default]
    Unknown,
    /// It is not a branch that one is made from.
    NotAsked,
    Heard,
}

/// What is known about a session's branch.
#[derive(Default)]
pub(crate) struct Publish {
    /// Where the session worked when this was read.
    folder: PathBuf,
    pub(crate) local: Option<Publication>,
    pub(crate) pull: Option<Pull>,
    answer: Answer,
    /// GitHub has answered about this folder, whatever the branch was.
    answered: bool,
    /// Why GitHub gave no answer the last time, and how often in a row.
    trouble: Option<(Trouble, u32)>,
    pub(crate) pushing: bool,
    /// The agent was asked to create a pull request, which then takes the place of the one before.
    pub(crate) expects_new: bool,
    progress: Progress,
}

impl Publish {
    /// Whether to read `folder` now. One reading runs at a time; what changes meanwhile is read
    /// after it.
    pub(crate) fn begin(&mut self, folder: &Path) -> bool {
        if self.folder != folder {
            folder.clone_into(&mut self.folder);
            self.local = None;
            self.answered = false;
            self.trouble = None;
            self.forget_pull();
        }
        let begins = self.progress == Progress::Idle;
        self.progress = if begins {
            Progress::Reading
        } else {
            Progress::ReadingOld
        };
        begins
    }

    /// Takes in what was read of `folder`. Returns whether to read again.
    pub(crate) fn heard(&mut self, folder: &Path, reading: Reading) -> bool {
        let ends = !matches!(reading, Reading::Local(_));
        let mut is_of_another = false;
        if self.folder == folder {
            match reading {
                Reading::Local(local) => {
                    let branch = |local: &Option<Publication>| {
                        local.as_ref().map(|local| local.branch.clone())
                    };
                    if branch(&self.local) != branch(&local) {
                        self.forget_pull();
                    }
                    self.local = local;
                }
                // The agent switched to another one meanwhile.
                Reading::Pull { branch, .. }
                    if self.local.as_ref().map(|local| &local.branch) != Some(&branch) =>
                {
                    is_of_another = true;
                }
                Reading::Pull { pull, .. } => {
                    self.pull = pull;
                    self.answer = Answer::Heard;
                    self.answered = true;
                    self.trouble = None;
                }
                // Without an answer, what was known stays.
                Reading::NoAnswer {
                    trouble,
                    is_on_github,
                } => {
                    let before = self.trouble.take().map_or(0, |(_, times)| times);
                    self.trouble = (is_on_github || self.answered).then_some((trouble, before + 1));
                }
                Reading::NoPull => {
                    self.trouble = None;
                    self.forget_pull();
                    if self.local.is_some() {
                        self.answer = Answer::NotAsked;
                    }
                }
            }
        }
        ends && (std::mem::take(&mut self.progress) == Progress::ReadingOld || is_of_another)
    }

    /// It is not known yet whether there is a pull request, but it soon will be.
    pub(crate) fn is_awaited(&self) -> bool {
        self.answer == Answer::Unknown && self.is_reading()
    }

    pub(crate) fn is_reading(&self) -> bool {
        self.progress != Progress::Idle
    }

    /// Why what a button asked for does not have to be said to the agent any more.
    pub(crate) fn is_needless(&self, asks: &Asks) -> Option<NotAsked> {
        let local = self.local.as_ref();
        let Some(local) = local.filter(|local| local.branch == asks.branch) else {
            return Some(NotAsked::OtherBranch);
        };
        // The agent finds out itself what GitHub did not tell.
        let creates = |commits| {
            let obstacle = self.obstacle_to_pull(local, commits);
            matches!(obstacle, None | Some(StepObstacle::Unknown))
        };
        let makes_sense = match asks.goal {
            Goal::Commit => local.uncommitted > 0,
            Goal::CommitAndPush => local.uncommitted > 0 || local.unpushed > 0,
            Goal::CommitAndCreatePull => creates(true),
            Goal::CreatePull => creates(false),
        };
        (!makes_sense).then_some(NotAsked::Done)
    }

    fn forget_pull(&mut self) {
        self.pull = None;
        self.answer = Answer::Unknown;
    }

    pub(crate) fn can_push(&self) -> bool {
        self.local
            .as_ref()
            .is_some_and(|local| cannot_push(&local.destination).is_none() && local.unpushed > 0)
    }

    /// Why nothing is known of GitHub, if the user should know.
    pub(crate) fn trouble(&self) -> Option<&Trouble> {
        let (trouble, times) = self.trouble.as_ref()?;
        let is_certain = !matches!(trouble, Trouble::NoAnswer(_));
        (is_certain || *times >= FAILURES).then_some(trouble)
    }

    /// The last reading made sure that the branch has no open pull request.
    pub(crate) fn has_no_open_pull(&self) -> bool {
        self.answer != Answer::Unknown
            && self.trouble.is_none()
            && !self.pull.as_ref().is_some_and(Pull::is_open)
    }

    /// Whether GitHub is asked again before anything happens here.
    pub(crate) fn is_looked_at(&self) -> bool {
        self.trouble.is_some() || self.pull.as_ref().is_some_and(Pull::is_open)
    }

    /// What the main button does: as much of the way to a pull request as can be gone at once.
    pub(crate) fn next_step(&self) -> Option<Step> {
        let local = self.local.as_ref()?;
        let open = self.pull.as_ref().filter(|pull| pull.is_open());
        let creates = self.can_create_pull();
        Some(if local.uncommitted > 0 {
            let goes_somewhere = matches!(local.destination, Destination::To { .. });
            match (local.behind > 0, creates) {
                (false, true) => Step::CommitAndCreatePull,
                (false, false) if goes_somewhere => Step::CommitAndPush,
                _ => Step::Commit,
            }
        } else if self.can_push() {
            if creates {
                Step::PushAndCreatePull
            } else {
                Step::Push
            }
        } else if open.is_some_and(|pull| pull.conflicts) {
            Step::ResolveConflicts
        } else if open.is_some_and(|pull| pull.checks == Some(Outcome::Failed)) {
            Step::FixChecks
        } else if open.is_some_and(|pull| pull.is_behind) {
            Step::UpdateBranch
        } else if creates {
            Step::CreatePull
        } else {
            return None;
        })
    }

    /// Each step on its own, and what about the branch keeps it from being taken. None if there is
    /// nothing to do.
    pub(crate) fn steps(&self) -> Vec<(Step, Option<StepObstacle>)> {
        let Some(local) = self.local.as_ref().filter(|_| self.next_step().is_some()) else {
            return Vec::new();
        };
        let commit = (local.uncommitted == 0).then_some(StepObstacle::NoChanges);
        let push = cannot_push(&local.destination)
            .or_else(|| (local.unpushed == 0).then_some(StepObstacle::NothingToPush));
        let open = self.pull.as_ref().filter(|pull| pull.is_open());
        let conflicts = open.is_some_and(|pull| pull.conflicts);
        let failed = open.is_some_and(|pull| pull.checks == Some(Outcome::Failed));
        let steps = [
            (Step::Commit, commit),
            (Step::Push, push),
            (Step::CreatePull, self.obstacle_to_pull(local, false)),
        ];
        let solves = [
            (Step::ResolveConflicts, conflicts),
            (Step::FixChecks, failed),
            (Step::UpdateBranch, open.is_some_and(|pull| pull.is_behind)),
        ];
        let solves = solves.into_iter().filter(|(_, makes_sense)| *makes_sense);
        steps
            .into_iter()
            .chain(solves.map(|(step, _)| (step, None)))
            .collect()
    }

    /// The pull request in the terms of Git.
    pub(crate) fn pull_branch(&self) -> Option<PullBranch> {
        let (local, pull) = (self.local.as_ref()?, self.pull.as_ref()?);
        pull_branch(&local.branch, pull)
    }

    /// The pull request that shows, with the branch it is for.
    pub(crate) fn pull_ref(&self) -> Option<PullRef> {
        let (local, pull) = (self.local.as_ref()?, self.pull.as_ref()?);
        pull.pull_ref(&local.branch)
    }

    /// The pull request as it is remembered.
    pub(crate) fn to_remember(&self) -> Option<(PullRef, LastSeen)> {
        let (local, pull) = (self.local.as_ref()?, self.pull.as_ref()?);
        let seen = LastSeen {
            title: pull.title.clone(),
            state: pull.state,
        };
        Some((pull.pull_ref(&local.branch)?, seen))
    }

    /// A watch over the pull request, if it is open.
    pub(crate) fn watch(&self) -> Option<Watch> {
        let local = self.local.as_ref()?;
        let pull = self.pull.as_ref().filter(|pull| pull.is_open())?;
        let found = pull.pull_ref(&local.branch)?;
        let place = (found.host.as_str(), found.repository.as_str());
        Some(Watch::new(pull.number, place, &local.branch, &pull.head))
    }

    /// With what is not committed yet.
    pub(crate) fn can_create_pull(&self) -> bool {
        self.local
            .as_ref()
            .is_some_and(|local| self.obstacle_to_pull(local, true).is_none())
    }

    fn obstacle_to_pull(&self, local: &Publication, commits: bool) -> Option<StepObstacle> {
        let work = match &self.pull {
            None => local.ahead,
            Some(pull) if pull.is_open() => return Some(StepObstacle::HasPull),
            // There may be an open one by now.
            Some(_) if self.trouble.is_some() => return Some(StepObstacle::Unknown),
            // What was merged or closed is no reason for another one.
            Some(_) => local.unpushed,
        };
        if local.is_main {
            Some(StepObstacle::MainBranch)
        } else if let Some(obstacle) = cannot_push(&local.destination) {
            Some(obstacle)
        } else if self.answer != Answer::Heard {
            Some(StepObstacle::Unknown)
        } else {
            let has_work = work > 0 || (commits && local.uncommitted > 0);
            (!has_work).then_some(StepObstacle::NoCommits)
        }
    }
}

fn pull_branch(branch: &str, pull: &Pull) -> Option<PullBranch> {
    Some(PullBranch {
        branch: branch.to_owned(),
        base: pull.base.clone(),
        head: pull.commit.clone(),
        repository: pull.pull_ref(branch)?.repository,
    })
}

/// `Local` comes first, and once more if there is a pull request; then one of the others.
pub(crate) enum Reading {
    Local(Option<Publication>),
    Pull {
        /// The branch that was asked about.
        branch: String,
        pull: Option<Pull>,
    },
    /// That leaves open whether there is a pull request.
    NoAnswer {
        trouble: Trouble,
        /// A remote is on GitHub, so there should have been one.
        is_on_github: bool,
    },
    /// The branch is not one that a pull request is made from.
    NoPull,
}

/// What is known before Git and GitHub are asked.
pub(crate) struct Lookup {
    pub(crate) known: Known,
    pub(crate) pulls: Pulls,
    /// A newer pull request takes the place of an open one that is remembered.
    pub(crate) expects_new: bool,
}

/// Asks Git, then GitHub; `report` runs on the main thread for each.
pub(crate) fn read(
    folder: PathBuf,
    lookup: Lookup,
    report: impl Fn(Reading) + Send + Clone + 'static,
) {
    std::thread::spawn(move || {
        let tell = |reading| {
            let report = report.clone();
            on_main(move || report(reading));
        };
        ask(&folder, lookup, &|args| gh(&folder, args, u64::MAX), &tell);
    });
}

pub(crate) fn ask(folder: &Path, lookup: Lookup, gh: Gh<'_>, tell: &dyn Fn(Reading)) {
    let Lookup {
        mut known,
        pulls,
        expects_new,
    } = lookup;
    let look = |known: &Known| {
        crate::work::repository(folder).and_then(|repository| repository.publication(known).ok())
    };
    let local = look(&known);
    tell(Reading::Local(local.clone()));
    let remembered = local.as_ref().and_then(|local| pulls.on(&local.branch));
    let asked = local.as_ref().filter(|local| {
        remembered.is_some() || (local.destination != Destination::Nowhere && !local.is_main)
    });
    let Some(local) = asked else {
        return tell(Reading::NoPull);
    };
    let pull = match remembered {
        Some(remembered) => follow(remembered, local, expects_new, gh),
        None => search(local, gh),
    };
    if let Ok(Some(pull)) = &pull {
        // It tells where the branch began and what is on GitHub.
        let found = pull_branch(&local.branch, pull);
        if found != known.pull {
            known.pull = found;
            tell(Reading::Local(look(&known)));
        }
    }
    tell(match pull {
        Ok(pull) => Reading::Pull {
            branch: local.branch.clone(),
            pull,
        },
        Err(trouble) => Reading::NoAnswer {
            trouble,
            is_on_github: remembered.is_some()
                || crate::work::repository(folder)
                    .and_then(|repository| repository.addresses().ok())
                    .is_some_and(|all| all.iter().any(|address| is_github(address))),
        },
    });
}

pub(crate) type Gh<'a> = &'a dyn Fn(&[&str]) -> Result<Output, Trouble>;

/// The pull request that `remembered` tells, or the one that took its place. If it cannot be read,
/// only an open one is an answer: that there is none would not be certain.
fn follow(
    remembered: &PullRef,
    local: &Publication,
    expects_new: bool,
    gh: Gh<'_>,
) -> Result<Option<Pull>, Trouble> {
    let before = match view(Some(&remembered.url()), gh) {
        Ok(pull) => pull,
        Err(trouble) if trouble.is_gone() => {
            let other = search(local, gh)?.filter(Pull::is_open);
            return other.map(Some).ok_or(trouble);
        }
        Err(trouble) => return Err(trouble),
    };
    if before.as_ref().is_some_and(Pull::is_open) && !expects_new {
        return Ok(before);
    }
    let all = before.into_iter().chain(search(local, gh)?);
    Ok(all.max_by_key(Pull::rank))
}

/// The pull request that `gh` finds by the branch: the newest one, open ones first.
fn search(local: &Publication, gh: Gh<'_>) -> Result<Option<Pull>, Trouble> {
    let pull = view(head_elsewhere(local).as_deref(), gh)?;
    // A branch begun from another one that has a pull request is not that one.
    Ok(pull.filter(|pull| {
        !matches!(
            &local.destination,
            Destination::To { branch, .. } if *branch != pull.head
        )
    }))
}

fn view(about: Option<&str>, gh: Gh<'_>) -> Result<Option<Pull>, Trouble> {
    let mut args = vec!["pr", "view"];
    args.extend(about);
    args.extend(["--json", PULL_FIELDS]);
    pull(gh(&args))
}

/// Why no push can go to `destination`.
fn cannot_push(destination: &Destination) -> Option<StepObstacle> {
    match destination {
        Destination::Nowhere => Some(StepObstacle::Nowhere),
        Destination::Closed { .. } => Some(StepObstacle::NoAccess),
        Destination::To { .. } | Destination::Unclear { .. } => None,
    }
}

/// The branch that is pushed to, as `owner:name`, if it is one of a fork that has another name
/// here. `gh` looks for the name here by itself, and so finds no pull request.
fn head_elsewhere(local: &Publication) -> Option<String> {
    match &local.destination {
        Destination::To { remote, branch } if *branch != local.branch => {
            Some(format!("{}:{branch}", owner(remote)?))
        }
        _ => None,
    }
}

/// Pushes `branch` to `name` at `remote`; `report` runs on the main thread.
pub(crate) fn push(
    folder: PathBuf,
    branch: String,
    (remote, name): (String, String),
    report: impl FnOnce(io::Result<()>) + Send + 'static,
) {
    std::thread::spawn(move || {
        let result = crate::work::repository(&folder)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
            .and_then(|repository| repository.push(&branch, &remote, &name));
        on_main(move || report(result));
    });
}

/// The pull request that was asked about, from what `gh` said.
fn pull(output: Result<Output, Trouble>) -> Result<Option<Pull>, Trouble> {
    let output = output?;
    if output.stderr.contains("no pull requests found") {
        return Ok(None);
    }
    let value: Value = serde_json::from_slice(&output.answer()?)?;
    match parse(&value) {
        Some(pull) => Ok(Some(pull)),
        None => Err(io::Error::from(io::ErrorKind::InvalidData).into()),
    }
}

/// `value` has the `title`, `state` and `isDraft` of a pull request.
pub(crate) fn last_seen(value: &Value) -> Option<LastSeen> {
    Some(LastSeen {
        title: value["title"].as_str()?.to_owned(),
        state: match value["state"].as_str()? {
            "MERGED" => PullState::Merged,
            "CLOSED" => PullState::Closed,
            _ if value["isDraft"] == true => PullState::Draft,
            _ => PullState::Open,
        },
    })
}

fn parse(value: &Value) -> Option<Pull> {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    let seen = last_seen(value)?;
    let checks = value["statusCheckRollup"].as_array().into_iter().flatten();
    let checks = checks::read(checks, |check| {
        check["workflowName"].as_str().unwrap_or_default()
    });
    Some(Pull {
        number: u32::try_from(value["number"].as_u64()?).ok()?,
        title: seen.title,
        url: text("url").filter(|url| url.starts_with("https://"))?,
        state: seen.state,
        base: text("baseRefName")?,
        head: text("headRefName")?,
        commit: text("headRefOid")?,
        conflicts: value["mergeable"] == "CONFLICTING",
        is_behind: value["mergeStateStatus"] == "BEHIND",
        checks: checks.iter().map(|check| check.outcome).max(),
        failed: checks
            .into_iter()
            .filter(|check| check.outcome == Outcome::Failed)
            .collect(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;
    use std::process::Command;

    use redshift_core::id::new_id;

    use super::*;
    use crate::github::tests::output;
    use crate::process::find_program;

    /// Pull request 12 with conflicts and these checks.
    pub(crate) fn pull(checks: &str) -> Pull {
        let json = format!(
            r#"{{"number":12,"title":"Add zip","url":"https://github.com/o/r/pull/12","state":"OPEN","isDraft":false,"mergeable":"CONFLICTING","baseRefName":"main","headRefName":"work","headRefOid":"abc","statusCheckRollup":[{checks}]}}"#
        );
        parse(&serde_json::from_str(&json).unwrap()).unwrap()
    }

    #[test]
    fn the_worst_check_counts() {
        let passed = r#"{"name":"lint","workflowName":"CI","status":"COMPLETED","conclusion":"SUCCESS","startedAt":"2026-01-01T00:00:00Z"}"#;
        let runs = r#"{"name":"test","workflowName":"CI","status":"IN_PROGRESS","conclusion":"","startedAt":"2026-01-01T00:00:00Z"}"#;
        let failed = r#"{"context":"deploy","state":"FAILURE","targetUrl":"https://e.com/1"}"#;
        assert_eq!(pull("").checks, None);
        assert_eq!(pull(passed).checks, Some(Outcome::Passed));
        assert_eq!(
            pull(&format!("{passed},{runs}")).checks,
            Some(Outcome::Pending)
        );
        let cancelled = r#"{"name":"old","status":"COMPLETED","conclusion":"CANCELLED"}"#;
        let held = pull(&format!("{passed},{cancelled}"));
        assert_eq!(held.checks, Some(Outcome::Held));
        assert!(held.failed.is_empty(), "no change of the code solves it");
        let all = pull(&format!("{passed},{runs},{failed}"));
        assert_eq!(all.checks, Some(Outcome::Failed));
        assert_eq!(all.failed.len(), 1);
        assert_eq!(all.failed[0].name, "deploy");
        assert!(all.conflicts && all.is_open());
    }

    #[test]
    fn a_pull_request_is_offered_once() {
        let local = Publication {
            destination: to("work"),
            ahead: 1,
            ..Publication::default()
        };
        let mut publish = Publish {
            local: Some(local),
            ..Publish::default()
        };
        assert!(!publish.can_create_pull(), "GitHub was not heard yet");
        publish.answer = Answer::Heard;
        assert!(publish.can_create_pull());
        publish.pull = Some(pull(""));
        assert!(!publish.can_create_pull(), "it is open");
        publish.pull.as_mut().unwrap().state = PullState::Merged;
        assert!(!publish.can_create_pull(), "nothing new since");
        assert_eq!((publish.next_step(), publish.steps()), (None, Vec::new()));
        publish.pull.as_mut().unwrap().state = PullState::Open;
        assert_eq!(publish.next_step(), Some(Step::ResolveConflicts));
    }

    const FAILED: &str = r#"{"context":"deploy","state":"FAILURE"}"#;

    /// On branch "work" with one commit, and GitHub has answered.
    fn on_the_way(uncommitted: usize, unpushed: usize, pull: Option<Pull>) -> Publish {
        Publish {
            local: Some(Publication {
                destination: to("work"),
                ahead: 1,
                uncommitted,
                unpushed,
                ..Publication::default()
            }),
            answer: Answer::Heard,
            pull,
            ..Publish::default()
        }
    }

    fn sound() -> Pull {
        Pull {
            conflicts: false,
            ..pull("")
        }
    }

    #[test]
    fn the_main_button_goes_as_far_as_it_can() {
        let next =
            |uncommitted, unpushed, pull| on_the_way(uncommitted, unpushed, pull).next_step();
        assert_eq!(next(1, 0, None), Some(Step::CommitAndCreatePull));
        assert_eq!(next(1, 1, None), Some(Step::CommitAndCreatePull));
        assert_eq!(next(0, 1, None), Some(Step::PushAndCreatePull));
        assert_eq!(next(0, 0, None), Some(Step::CreatePull));
        assert_eq!(next(1, 1, Some(sound())), Some(Step::CommitAndPush));
        assert_eq!(next(0, 1, Some(sound())), Some(Step::Push));
        assert_eq!(next(0, 0, Some(sound())), None);
        // What was committed may be what solves it.
        assert_eq!(next(1, 1, Some(pull(FAILED))), Some(Step::CommitAndPush));
        assert_eq!(next(0, 1, Some(pull(FAILED))), Some(Step::Push));
        assert_eq!(next(0, 0, Some(pull(FAILED))), Some(Step::ResolveConflicts));
        let behind = Pull {
            is_behind: true,
            ..sound()
        };
        assert_eq!(next(0, 0, Some(behind.clone())), Some(Step::UpdateBranch));
        assert_eq!(next(0, 1, Some(behind)), Some(Step::Push));

        let with = |uncommitted, change: &dyn Fn(&mut Publication)| {
            let mut publish = on_the_way(uncommitted, 1, None);
            change(publish.local.as_mut().unwrap());
            publish.next_step()
        };
        let main = |local: &mut Publication| local.is_main = true;
        assert_eq!(with(1, &main), Some(Step::CommitAndPush));
        assert_eq!(with(0, &main), Some(Step::Push));
        let behind = |local: &mut Publication| local.behind = 1;
        assert_eq!(with(1, &behind), Some(Step::Commit), "a push would fail");
        let nowhere = |local: &mut Publication| {
            (local.destination, local.unpushed) = (Destination::Nowhere, 0);
        };
        assert_eq!(with(1, &nowhere), Some(Step::Commit));
        assert_eq!(with(0, &nowhere), None);
        let mut unheard = on_the_way(1, 1, None);
        unheard.answer = Answer::Unknown;
        assert_eq!(unheard.next_step(), Some(Step::CommitAndPush));
    }

    #[test]
    fn each_step_tells_what_is_in_its_way() {
        use StepObstacle::{
            HasPull, MainBranch, NoAccess, NoChanges, NoCommits, NothingToPush, Nowhere, Unknown,
        };
        let steps = |publish: &Publish| {
            let steps = publish.steps();
            let all: Vec<Step> = steps.iter().map(|(step, _)| *step).collect();
            assert_eq!(all[..3], [Step::Commit, Step::Push, Step::CreatePull]);
            [steps[0].1, steps[1].1, steps[2].1]
        };
        let mut publish = on_the_way(1, 1, None);
        assert_eq!(steps(&publish), [None, None, None]);
        publish.answer = Answer::Unknown;
        assert_eq!(steps(&publish), [None, None, Some(Unknown)]);
        publish.local.as_mut().unwrap().is_main = true;
        assert_eq!(steps(&publish), [None, None, Some(MainBranch)]);
        publish = on_the_way(1, 0, None);
        publish.local.as_mut().unwrap().ahead = 0;
        let new = [None, Some(NothingToPush), Some(NoCommits)];
        assert_eq!(steps(&publish), new, "it commits nothing by itself");
        publish.local.as_mut().unwrap().destination = Destination::Nowhere;
        assert_eq!(steps(&publish), [None, Some(Nowhere), Some(Nowhere)]);
        publish = on_the_way(1, 1, None);
        publish.local.as_mut().unwrap().destination = Destination::Closed {
            remote: "origin".into(),
            pull: 12,
        };
        assert_eq!(steps(&publish), [None, Some(NoAccess), Some(NoAccess)]);
        assert_eq!(publish.next_step(), Some(Step::Commit));
        publish.local.as_mut().unwrap().uncommitted = 0;
        assert_eq!(publish.next_step(), None, "there is nowhere to push to");
        // Also once the base branch was merged into it here.
        publish.pull = Some(Pull {
            conflicts: false,
            is_behind: true,
            ..pull("")
        });
        assert_eq!(publish.next_step(), Some(Step::UpdateBranch));
        assert_eq!(steps(&publish)[1], Some(NoAccess));
        let publish = on_the_way(0, 1, Some(pull(FAILED)));
        assert_eq!(steps(&publish), [Some(NoChanges), None, Some(HasPull)]);
        let solves = [(Step::ResolveConflicts, None), (Step::FixChecks, None)];
        assert_eq!(publish.steps()[3..], solves);
    }

    #[test]
    fn what_gh_says_of_a_pull_request_is_read() {
        let none = output(1, "", "no pull requests found for branch \"work\"");
        assert_eq!(super::pull(Ok(none)), Ok(None));
        let signed_out = super::pull(Ok(output(4, "", "")));
        assert_eq!(signed_out, Err(Trouble::SignedOut));
        assert!(matches!(
            super::pull(Ok(output(0, "{}", ""))),
            Err(Trouble::NoAnswer(_))
        ));
        assert_eq!(super::pull(Err(Trouble::Missing)), Err(Trouble::Missing));
    }

    fn no_answer(trouble: Trouble, is_on_github: bool) -> Reading {
        Reading::NoAnswer {
            trouble,
            is_on_github,
        }
    }

    fn offline() -> Trouble {
        Trouble::NoAnswer("error connecting to api.github.com".to_owned())
    }

    #[test]
    fn what_keeps_github_from_answering_is_shown() {
        let folder = Path::new("/project");
        let hear = |publish: &mut Publish, reading| {
            publish.begin(folder);
            publish.heard(folder, on_branch("work"));
            publish.heard(folder, reading);
        };
        for trouble in [Trouble::Missing, Trouble::SignedOut] {
            let mut publish = Publish::default();
            hear(&mut publish, no_answer(trouble.clone(), true));
            assert_eq!(publish.trouble(), Some(&trouble), "at once");
            hear(&mut publish, answered("work", None));
            assert_eq!(publish.trouble(), None);
        }
        let mut publish = Publish::default();
        hear(&mut publish, no_answer(offline(), true));
        assert_eq!(publish.trouble(), None, "it may be back in a moment");
        assert!(publish.is_looked_at());
        hear(&mut publish, no_answer(offline(), true));
        assert_eq!(publish.trouble(), Some(&offline()));
        publish.begin(Path::new("/other"));
        assert_eq!(publish.trouble(), None);
    }

    #[test]
    fn a_repository_elsewhere_has_no_trouble_with_github() {
        let folder = Path::new("/project");
        let mut publish = Publish::default();
        publish.begin(folder);
        publish.heard(folder, on_branch("work"));
        publish.heard(folder, no_answer(Trouble::Missing, false));
        assert_eq!(publish.trouble(), None);
        assert!(!publish.is_looked_at());
        // On a company's server, which the address does not tell.
        publish.begin(folder);
        publish.heard(folder, answered("work", None));
        publish.begin(folder);
        publish.heard(folder, on_branch("other"));
        publish.heard(folder, no_answer(Trouble::SignedOut, false));
        assert_eq!(publish.trouble(), Some(&Trouble::SignedOut));
    }

    fn to(branch: &str) -> Destination {
        Destination::To {
            remote: "origin".to_owned(),
            branch: branch.to_owned(),
        }
    }

    fn answered(branch: &str, pull: Option<Pull>) -> Reading {
        Reading::Pull {
            branch: branch.to_owned(),
            pull,
        }
    }

    #[test]
    fn an_answer_about_a_branch_that_was_left_is_dropped() {
        let folder = Path::new("/project");
        let mut publish = Publish::default();
        publish.begin(folder);
        publish.heard(folder, on_branch("a"));
        publish.heard(folder, on_branch("b"));
        let again = publish.heard(folder, answered("a", Some(pull(""))));
        assert!(again && publish.to_remember().is_none());
        assert!(!publish.has_no_open_pull(), "it was not asked about");
    }

    fn on_branch(name: &str) -> Reading {
        Reading::Local(Some(Publication {
            branch: name.to_owned(),
            destination: to("work"),
            ahead: 1,
            ..Publication::default()
        }))
    }

    #[test]
    fn a_report_on_another_folder_is_ignored() {
        let (old, new) = (Path::new("/project"), Path::new("/worktree"));
        let mut publish = Publish::default();
        assert!(publish.begin(old));
        assert!(!publish.heard(old, on_branch("old")));
        assert!(!publish.begin(new), "one reading at a time");
        assert!(publish.local.is_none(), "it was of the old folder");
        assert!(publish.heard(old, answered("old", Some(pull("")))));
        assert!(publish.pull.is_none() && publish.answer == Answer::Unknown);
        assert!(publish.begin(new));
        assert!(!publish.heard(new, on_branch("new")));
        assert!(!publish.heard(new, answered("new", None)));
        assert!(publish.can_create_pull());
    }

    #[test]
    fn a_pull_request_stays_known_only_for_its_branch() {
        let folder = Path::new("/project");
        let failed = || no_answer(offline(), true);
        let mut publish = Publish::default();
        publish.begin(folder);
        publish.heard(folder, on_branch("a"));
        publish.heard(folder, answered("a", Some(pull(""))));
        publish.begin(folder);
        publish.heard(folder, on_branch("a"));
        publish.heard(folder, failed());
        assert!(publish.pull.is_some(), "GitHub did not answer");
        publish.begin(folder);
        publish.heard(folder, on_branch("b"));
        publish.heard(folder, failed());
        assert!(publish.pull.is_none(), "it is of another branch");
        assert!(!publish.can_create_pull(), "there may be one");
    }

    #[test]
    fn no_pull_request_is_offered_without_a_remote() {
        let folder = Path::new("/project");
        let mut publish = Publish::default();
        publish.begin(folder);
        let local = Publication {
            branch: "work".to_owned(),
            ahead: 1,
            uncommitted: 1,
            ..Publication::default()
        };
        publish.heard(folder, Reading::Local(Some(local)));
        publish.heard(folder, Reading::NoPull);
        assert!(!publish.can_create_pull() && !publish.can_push());
    }

    /// A project whose settings can be made those that `gh pr checkout` leaves.
    pub(crate) struct Project(PathBuf);

    impl Project {
        fn new() -> Self {
            let folder = std::env::temp_dir().join(format!("redshift-pull-{}", new_id()));
            std::fs::create_dir(&folder).unwrap();
            Self::at(folder)
        }

        /// Is deleted in the end.
        pub(crate) fn at(folder: PathBuf) -> Self {
            let project = Self(folder);
            project.git(&["init", "-q", "-b", "main"]);
            project.git(&["config", "user.name", "Test"]);
            project.git(&["config", "user.email", "test@example.com"]);
            project.git(&["commit", "-q", "--allow-empty", "-m", "first"]);
            project.git(&["remote", "add", "origin", "https://github.com/o/r.git"]);
            project
        }

        pub(crate) fn git(&self, args: &[&str]) {
            let git = find_program("git", &[]).unwrap();
            let mut command = Command::new(git);
            command.args(args).current_dir(&self.0);
            assert!(command.status().unwrap().success(), "{args:?}");
        }

        /// Checks out `branch`, which follows `merge` of `remote`.
        fn check_out(&self, branch: &str, remote: &str, merge: &str) {
            self.git(&["switch", "-q", "-c", branch]);
            for (name, value) in [("remote", remote), ("pushRemote", remote), ("merge", merge)] {
                self.git(&["config", &format!("branch.{branch}.{name}"), value]);
            }
        }

        /// What `gh` is asked about, and what comes of its answer.
        fn read(&self, answer: &dyn Fn(Option<&str>) -> Output) -> (Option<String>, Publish) {
            let asked = RefCell::new(None);
            let publish = RefCell::new(Publish::default());
            publish.borrow_mut().begin(&self.0);
            let lookup = Lookup {
                known: Known::default(),
                pulls: Pulls::default(),
                expects_new: false,
            };
            let gh = |args: &[&str]| {
                let about = match args {
                    ["pr", "view", "--json", _] => None,
                    ["pr", "view", about, "--json", _] => Some(*about),
                    _ => panic!("{args:?}"),
                };
                *asked.borrow_mut() = about.map(str::to_owned);
                Ok(answer(about))
            };
            super::ask(&self.0, lookup, &gh, &|reading| {
                publish.borrow_mut().heard(&self.0, reading);
            });
            (asked.into_inner(), publish.into_inner())
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// What `gh` says of pull request `number`, made from `head`.
    pub(crate) fn said(number: u32, head: &str, state: &str) -> Output {
        let json = format!(
            r#"{{"number":{number},"title":"Add zip","url":"https://github.com/o/r/pull/{number}","state":"{state}","isDraft":false,"mergeable":"MERGEABLE","baseRefName":"main","headRefName":"{head}","headRefOid":"abc","statusCheckRollup":[]}}"#
        );
        output(0, &json, "")
    }

    const FORK: &str = "git@github.com:alice/r.git";

    #[test]
    fn a_pull_request_from_the_main_branch_of_a_fork_is_found() {
        let project = Project::new();
        project.check_out("alice/main", FORK, "refs/heads/main");
        for (state, is_open) in [("OPEN", true), ("MERGED", false), ("CLOSED", false)] {
            let (asked, publish) = project.read(&|about| match about {
                Some("alice:main") => said(7, "main", state),
                // As `gh` does with the name here.
                _ => output(
                    1,
                    "",
                    "no pull requests found for branch \"alice:alice/main\"",
                ),
            });
            assert_eq!(asked.as_deref(), Some("alice:main"));
            assert_eq!(publish.pull.as_ref().unwrap().number, 7, "{state}");
            // The watch and a push are about the same branch as the pull request.
            let watch = publish.watch();
            assert_eq!(watch.is_some(), is_open, "{state}");
            if let Some(watch) = watch {
                assert_eq!((watch.pull, &*watch.branch), (7, "alice/main"));
                assert_eq!(watch.remote_branch, "main");
            }
            let pushes_to = Destination::To {
                remote: FORK.to_owned(),
                branch: "main".to_owned(),
            };
            assert_eq!(publish.local.unwrap().destination, pushes_to);
        }
    }

    #[test]
    fn pull_requests_of_forks_with_one_branch_name_are_told_apart() {
        let project = Project::new();
        project.check_out("patch-1", FORK, "refs/heads/patch-1");
        project.check_out(
            "second",
            "https://github.com/bob/r.git",
            "refs/heads/patch-1",
        );
        let answer = |about: Option<&str>| match about {
            None => said(7, "patch-1", "OPEN"),
            Some("bob:patch-1") => said(8, "patch-1", "OPEN"),
            Some(other) => panic!("{other}"),
        };
        let number = |publish: Publish| publish.pull.unwrap().number;
        assert_eq!(number(project.read(&answer).1), 8);
        project.git(&["switch", "-q", "patch-1"]);
        assert_eq!(number(project.read(&answer).1), 7, "gh reads the settings");
    }

    #[test]
    fn gh_finds_other_pull_requests_by_itself() {
        let project = Project::new();
        let none = |_: Option<&str>| output(1, "", "no pull requests found");
        // Its branch cannot be pushed to, so the settings name the pull request.
        project.check_out("alice/main", "origin", "refs/pull/7/head");
        let (asked, publish) = project.read(&|_| said(7, "main", "OPEN"));
        assert_eq!((asked, publish.pull.unwrap().number), (None, 7));
        // Begun from a branch that may have a pull request, which is not this one's.
        project.check_out("mine", "origin", "refs/heads/work");
        assert_eq!(project.read(&none).0, None);
        project.git(&["switch", "-q", "-c", "new"]);
        let (asked, publish) = project.read(&none);
        assert!(asked.is_none() && publish.pull.is_none());
        let publish = project.read(&|_| said(7, "work", "OPEN")).1;
        assert!(publish.pull.is_none(), "it is of the branch before");
    }
}
