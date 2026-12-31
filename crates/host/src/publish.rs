// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How far a session's work has come on its way to GitHub: commits, pushes and the pull request.
//! Git and the `gh` command are asked on a thread.

use std::io;
use std::path::{Path, PathBuf};

use redshift_core::watch::Watch;
use redshift_git::{Destination, Known, Publication, PullBranch};
use serde_json::Value;

use crate::checks::{self, Check, Outcome};
use crate::contract::Step;
use crate::github::{Output, Trouble, gh, is_github, owner};
use crate::macos::on_main;

const PULL_FIELDS: &str = "number,title,url,state,isDraft,mergeable,baseRefName,headRefName,headRefOid,\
    statusCheckRollup";
/// Answers that have to fail to come before that is shown: the network is often gone for a moment.
const FAILURES: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PullState {
    Draft,
    Open,
    Merged,
    Closed,
}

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
    commit: String,
    pub(crate) conflicts: bool,
    /// The worst of its checks; `None` without checks.
    pub(crate) checks: Option<Outcome>,
    pub(crate) failed: Vec<Check>,
}

impl Pull {
    pub(crate) fn is_open(&self) -> bool {
        matches!(self.state, PullState::Draft | PullState::Open)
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

/// What is known about a session's branch.
#[derive(Default)]
pub(crate) struct Publish {
    /// Where the session worked when this was read.
    folder: PathBuf,
    pub(crate) local: Option<Publication>,
    pub(crate) pull: Option<Pull>,
    /// GitHub has answered whether there is a pull request.
    on_github: bool,
    /// GitHub has answered about this folder, whatever the branch was.
    answered: bool,
    /// Why GitHub gave no answer the last time, and how often in a row.
    trouble: Option<(Trouble, u32)>,
    pub(crate) pushing: bool,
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
                Reading::Pull(pull) => {
                    // A branch begun from another one that has a pull request is not that one.
                    self.pull = pull.filter(|pull| {
                        !matches!(
                            self.local.as_ref().map(|local| &local.destination),
                            Some(Destination::To { branch, .. }) if *branch != pull.head
                        )
                    });
                    self.on_github = true;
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
                }
            }
        }
        ends && std::mem::take(&mut self.progress) == Progress::ReadingOld
    }

    fn forget_pull(&mut self) {
        self.pull = None;
        self.on_github = false;
    }

    pub(crate) fn can_push(&self) -> bool {
        self.local
            .as_ref()
            .is_some_and(|local| local.destination != Destination::Nowhere && local.unpushed > 0)
    }

    /// Why nothing is known of GitHub, if the user should know.
    pub(crate) fn trouble(&self) -> Option<&Trouble> {
        let (trouble, times) = self.trouble.as_ref()?;
        let is_certain = !matches!(trouble, Trouble::NoAnswer(_));
        (is_certain || *times >= FAILURES).then_some(trouble)
    }

    /// Whether GitHub is asked again before anything happens here.
    pub(crate) fn is_looked_at(&self) -> bool {
        self.trouble.is_some() || self.pull.as_ref().is_some_and(Pull::is_open)
    }

    /// What the user can do about the branch, the next step first.
    pub(crate) fn steps(&self) -> Vec<Step> {
        let Some(local) = &self.local else {
            return Vec::new();
        };
        let open = self.pull.as_ref().filter(|pull| pull.is_open());
        let has_conflicts = open.is_some_and(|pull| pull.conflicts);
        let has_failed = open.is_some_and(|pull| pull.checks == Some(Outcome::Failed));
        let creates = self.can_create_pull();
        let pushes = self.can_push();
        // What was committed may be what solves it.
        let pushes_first = pushes && (has_conflicts || has_failed);
        let steps = [
            (Step::Push, pushes_first),
            (Step::Commit, local.uncommitted > 0),
            // Creating a pull request pushes too.
            (Step::Push, pushes && !pushes_first && !creates),
            (Step::ResolveConflicts, has_conflicts),
            (Step::FixChecks, has_failed),
            (Step::CreatePull, creates),
            (Step::Push, pushes && creates),
        ];
        let steps = steps.into_iter().filter(|(_, makes_sense)| *makes_sense);
        steps.map(|(step, _)| step).collect()
    }

    /// The pull request in the terms of Git.
    pub(crate) fn pull_branch(&self) -> Option<PullBranch> {
        let (local, pull) = (self.local.as_ref()?, self.pull.as_ref()?);
        pull_branch(&local.branch, pull)
    }

    /// A watch over the pull request, if it is open.
    pub(crate) fn watch(&self) -> Option<Watch> {
        let local = self.local.as_ref()?;
        let pull = self.pull.as_ref().filter(|pull| pull.is_open())?;
        let host = pull.url.strip_prefix("https://")?.split('/').next()?;
        let repository = self.pull_branch()?.repository;
        let place = (host, repository.as_str());
        Some(Watch::new(pull.number, place, &local.branch, &pull.head))
    }

    pub(crate) fn can_create_pull(&self) -> bool {
        let Some(local) = &self.local else {
            return false;
        };
        let work = match &self.pull {
            None => local.ahead,
            Some(pull) if pull.is_open() => return false,
            // What was merged or closed is no reason for another one.
            Some(_) => local.unpushed,
        };
        self.on_github && !local.is_main && (work > 0 || local.uncommitted > 0)
    }
}

fn pull_branch(branch: &str, pull: &Pull) -> Option<PullBranch> {
    let mut path = pull.url.strip_prefix("https://")?.split('/').skip(1);
    Some(PullBranch {
        branch: branch.to_owned(),
        base: pull.base.clone(),
        head: pull.commit.clone(),
        repository: format!("{}/{}", path.next()?, path.next()?),
    })
}

/// `Local` comes first, and once more if there is a pull request; then one of the others.
pub(crate) enum Reading {
    Local(Option<Publication>),
    Pull(Option<Pull>),
    /// That leaves open whether there is a pull request.
    NoAnswer {
        trouble: Trouble,
        /// A remote is on GitHub, so there should have been one.
        is_on_github: bool,
    },
    /// The branch is not one that a pull request is made from.
    NoPull,
}

/// Asks Git, then GitHub; `report` runs on the main thread for each.
pub(crate) fn read(
    folder: PathBuf,
    known: Known,
    report: impl Fn(Reading) + Send + Clone + 'static,
) {
    std::thread::spawn(move || {
        let tell = |reading| {
            let report = report.clone();
            on_main(move || report(reading));
        };
        ask(&folder, known, &|args| gh(&folder, args, u64::MAX), &tell);
    });
}

fn ask(
    folder: &Path,
    mut known: Known,
    gh: &dyn Fn(&[&str]) -> Result<Output, Trouble>,
    tell: &dyn Fn(Reading),
) {
    let look = |known: &Known| {
        crate::work::repository(folder).and_then(|repository| repository.publication(known).ok())
    };
    let local = look(&known);
    tell(Reading::Local(local.clone()));
    let asked = local.filter(|local| local.destination != Destination::Nowhere && !local.is_main);
    let Some(local) = asked else {
        return tell(Reading::NoPull);
    };
    let head = head_elsewhere(&local);
    let mut args = vec!["pr", "view"];
    args.extend(head.as_deref());
    args.extend(["--json", PULL_FIELDS]);
    let pull = pull(gh(&args));
    if let Ok(Some(pull)) = &pull {
        // It tells where the branch began and what is on GitHub.
        let found = pull_branch(&local.branch, pull);
        if found != known.pull {
            known.pull = found;
            tell(Reading::Local(look(&known)));
        }
    }
    tell(match pull {
        Ok(pull) => Reading::Pull(pull),
        Err(trouble) => Reading::NoAnswer {
            trouble,
            is_on_github: crate::work::repository(folder)
                .and_then(|repository| repository.addresses().ok())
                .is_some_and(|all| all.iter().any(|address| is_github(address))),
        },
    });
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

/// The pull request of the current branch, from what `gh` said.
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

fn parse(value: &Value) -> Option<Pull> {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    let state = match value["state"].as_str()? {
        "MERGED" => PullState::Merged,
        "CLOSED" => PullState::Closed,
        _ if value["isDraft"] == true => PullState::Draft,
        _ => PullState::Open,
    };
    let checks = value["statusCheckRollup"].as_array().into_iter().flatten();
    let checks = checks::read(checks, |check| {
        check["workflowName"].as_str().unwrap_or_default()
    });
    Some(Pull {
        number: u32::try_from(value["number"].as_u64()?).ok()?,
        title: text("title")?,
        url: text("url").filter(|url| url.starts_with("https://"))?,
        state,
        base: text("baseRefName")?,
        head: text("headRefName")?,
        commit: text("headRefOid")?,
        conflicts: value["mergeable"] == "CONFLICTING",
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
        publish.on_github = true;
        assert!(publish.can_create_pull());
        publish.pull = Some(pull(""));
        assert!(!publish.can_create_pull(), "it is open");
        publish.pull.as_mut().unwrap().state = PullState::Merged;
        assert!(!publish.can_create_pull(), "nothing new since");
        assert_eq!(publish.steps(), [], "merged");
        publish.pull.as_mut().unwrap().state = PullState::Open;
        assert_eq!(publish.steps(), [Step::ResolveConflicts]);
    }

    #[test]
    fn the_next_step_comes_first() {
        const FAILED: &str = r#"{"context":"deploy","state":"FAILURE"}"#;
        let steps = |uncommitted, unpushed, pull: Option<Pull>| {
            let local = Publication {
                destination: to("work"),
                ahead: 1,
                uncommitted,
                unpushed,
                ..Publication::default()
            };
            let publish = Publish {
                local: Some(local),
                on_github: true,
                pull,
                ..Publish::default()
            };
            publish.steps()
        };
        assert_eq!(steps(0, 0, None), [Step::CreatePull]);
        let all = [Step::Commit, Step::CreatePull, Step::Push];
        assert_eq!(steps(1, 1, None), all, "creating one pushes too");
        let sound = || Pull {
            conflicts: false,
            ..pull("")
        };
        assert_eq!(steps(0, 0, Some(sound())), []);
        assert_eq!(steps(1, 1, Some(sound())), [Step::Commit, Step::Push]);
        let (resolve, fix) = (Step::ResolveConflicts, Step::FixChecks);
        assert_eq!(steps(0, 0, Some(pull(FAILED))), [resolve, fix]);
        let resolve = Step::ResolveConflicts;
        let fixed = [Step::Push, Step::Commit, resolve, Step::FixChecks];
        assert_eq!(steps(1, 1, Some(pull(FAILED))), fixed, "it may be solved");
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
            hear(&mut publish, Reading::Pull(None));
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
        publish.heard(folder, Reading::Pull(None));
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

    #[test]
    fn a_pull_request_of_another_branch_is_ignored() {
        let folder = Path::new("/project");
        let mut publish = Publish::default();
        publish.begin(folder);
        let local = |name: &str| {
            Reading::Local(Some(Publication {
                branch: "alice/main".to_owned(),
                destination: to(name),
                ..Publication::default()
            }))
        };
        publish.heard(folder, local("work"));
        publish.heard(folder, Reading::Pull(Some(pull(""))));
        let known = publish.pull_branch().unwrap();
        assert_eq!(known.branch, "alice/main");
        assert_eq!(known.repository, "o/r");
        publish.begin(folder);
        publish.heard(folder, local("alice/main"));
        publish.heard(folder, Reading::Pull(Some(pull(""))));
        assert!(publish.pull.is_none());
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
        assert!(publish.heard(old, Reading::Pull(Some(pull("")))));
        assert!(publish.pull.is_none() && !publish.on_github);
        assert!(publish.begin(new));
        assert!(!publish.heard(new, on_branch("new")));
        assert!(!publish.heard(new, Reading::Pull(None)));
        assert!(publish.can_create_pull());
    }

    #[test]
    fn a_pull_request_stays_known_only_for_its_branch() {
        let folder = Path::new("/project");
        let failed = || no_answer(offline(), true);
        let mut publish = Publish::default();
        publish.begin(folder);
        publish.heard(folder, on_branch("a"));
        publish.heard(folder, Reading::Pull(Some(pull(""))));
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
    struct Project(PathBuf);

    impl Project {
        fn new() -> Self {
            let folder = std::env::temp_dir().join(format!("redshift-pull-{}", new_id()));
            std::fs::create_dir(&folder).unwrap();
            let project = Self(folder);
            project.git(&["init", "-q", "-b", "main"]);
            project.git(&["config", "user.name", "Test"]);
            project.git(&["config", "user.email", "test@example.com"]);
            project.git(&["commit", "-q", "--allow-empty", "-m", "first"]);
            project.git(&["remote", "add", "origin", "https://github.com/o/r.git"]);
            project
        }

        fn git(&self, args: &[&str]) {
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
            let gh = |args: &[&str]| {
                let about = match args {
                    ["pr", "view", "--json", _] => None,
                    ["pr", "view", about, "--json", _] => Some(*about),
                    _ => panic!("{args:?}"),
                };
                *asked.borrow_mut() = about.map(str::to_owned);
                Ok(answer(about))
            };
            super::ask(&self.0, Known::default(), &gh, &|reading| {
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
    fn said(number: u32, head: &str, state: &str) -> Output {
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
    }
}
