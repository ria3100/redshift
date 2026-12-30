// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How far a session's work has come on its way to GitHub: commits, pushes and the pull request.
//! Git and the `gh` command are asked on a thread.

use std::collections::BTreeMap;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use redshift_core::watch::Watch;
use redshift_git::{Destination, Known, Publication, PullBranch};
use serde_json::Value;

use crate::cocoa::on_main;
use crate::login_path::login_path;
use crate::process::find_program;

const GH_LIMIT: Duration = Duration::from_secs(20);
/// Bytes of what `gh` says about an error that are kept.
const MOST_ERROR: u64 = 64 * 1024;
const POLL: Duration = Duration::from_millis(50);
const PULL_FIELDS: &str = "number,title,url,state,isDraft,mergeable,baseRefName,headRefName,headRefOid,\
    statusCheckRollup";
/// Characters of a check's name or address that are passed on.
const MAX_CHECK_TEXT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PullState {
    Draft,
    Open,
    Merged,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Outcome {
    Passed,
    Pending,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Check {
    pub(crate) name: String,
    pub(crate) url: String,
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

/// What the user can do about a branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Commit,
    Push,
    CreatePull,
    FixChecks,
    ResolveConflicts,
    OpenPull,
}

impl Step {
    pub(crate) const ALL: [Self; 6] = [
        Self::Commit,
        Self::Push,
        Self::CreatePull,
        Self::FixChecks,
        Self::ResolveConflicts,
        Self::OpenPull,
    ];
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
                Reading::Pull(Ok(pull)) => {
                    // A branch begun from another one that has a pull request is not that one.
                    self.pull = pull.filter(|pull| {
                        !matches!(
                            self.local.as_ref().map(|local| &local.destination),
                            Some(Destination::To { branch, .. }) if *branch != pull.head
                        )
                    });
                    self.on_github = true;
                }
                // Without an answer, what was known stays.
                Reading::Pull(Err(_)) => {}
                Reading::NoPull => self.forget_pull(),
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

    /// Whether `step` makes sense now. The agent takes some of them, which it cannot while it
    /// works.
    pub(crate) fn can_take(&self, step: Step, agent_is_idle: bool) -> bool {
        let Some(local) = &self.local else {
            return false;
        };
        let pull = self.pull.as_ref();
        let open = pull.filter(|pull| pull.is_open());
        match step {
            Step::Commit => agent_is_idle && local.uncommitted > 0,
            Step::Push => self.can_push() && !self.pushing,
            Step::CreatePull => agent_is_idle && self.can_create_pull(),
            Step::FixChecks => {
                agent_is_idle && open.is_some_and(|pull| pull.checks == Some(Outcome::Failed))
            }
            Step::ResolveConflicts => agent_is_idle && open.is_some_and(|pull| pull.conflicts),
            Step::OpenPull => pull.is_some(),
        }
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
        Some(Watch {
            pull: pull.number,
            host: host.to_owned(),
            repository: self.pull_branch()?.repository,
            branch: local.branch.clone(),
            remote_branch: pull.head.clone(),
            auto_push: false,
            records: Vec::new(),
            awaits_push: false,
            paused: false,
            rewound: false,
            ended: None,
            news: None,
            checked_at: None,
        })
    }

    /// GitHub has said that there is no pull request.
    pub(crate) fn has_no_pull(&self) -> bool {
        self.on_github && self.pull.is_none()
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
    /// An error leaves open whether there is a pull request.
    Pull(io::Result<Option<Pull>>),
    /// The branch is not one that a pull request is made from.
    NoPull,
}

/// Asks Git, then GitHub; `report` runs on the main thread for each.
pub(crate) fn read(
    folder: PathBuf,
    mut known: Known,
    report: impl Fn(Reading) + Send + Clone + 'static,
) {
    std::thread::spawn(move || {
        let look = |known: &Known| {
            crate::work::repository(&folder)
                .and_then(|repository| repository.publication(known).ok())
        };
        let tell = |reading| {
            let report = report.clone();
            on_main(move || report(reading));
        };
        let local = look(&known);
        tell(Reading::Local(local.clone()));
        let asked =
            local.filter(|local| local.destination != Destination::Nowhere && !local.is_main);
        let last = match asked {
            Some(local) => {
                let pull = pull(&folder);
                if let Ok(Some(pull)) = &pull {
                    // It tells where the branch began and what is on GitHub.
                    let found = pull_branch(&local.branch, pull);
                    if found != known.pull {
                        known.pull = found;
                        tell(Reading::Local(look(&known)));
                    }
                }
                Reading::Pull(pull)
            }
            None => Reading::NoPull,
        };
        on_main(move || report(last));
    });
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

/// The pull request of the current branch.
fn pull(folder: &Path) -> io::Result<Option<Pull>> {
    let output = gh(folder, &["pr", "view", "--json", PULL_FIELDS], u64::MAX)?;
    if output.succeeded {
        let value: Value = serde_json::from_slice(&output.stdout)?;
        return parse(&value)
            .map(Some)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData));
    }
    if output.stderr.contains("no pull requests found") {
        Ok(None)
    } else {
        Err(io::Error::other(output.stderr.trim().to_owned()))
    }
}

pub(crate) struct Output {
    pub(crate) succeeded: bool,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: String,
}

/// Runs `gh` in `folder`. An answer of more than `most` bytes is an error.
pub(crate) fn gh(folder: &Path, args: &[&str], most: u64) -> io::Result<Output> {
    let gh = find_program("gh", &[]).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let mut command = Command::new(gh);
    command
        .args(args)
        .current_dir(folder)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.env("PATH", login_path());
    let mut child = command.spawn()?;
    // One byte more tells that there is more.
    let output = reader(child.stdout.take(), most.saturating_add(1));
    let error = reader(child.stderr.take(), MOST_ERROR);
    let began = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if began.elapsed() > GH_LIMIT {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        std::thread::sleep(POLL);
    };
    let stdout = output.join().unwrap_or_default();
    if stdout.len() as u64 > most {
        return Err(io::Error::from(io::ErrorKind::FileTooLarge));
    }
    Ok(Output {
        succeeded: status.success(),
        stdout,
        stderr: String::from_utf8_lossy(&error.join().unwrap_or_default()).into_owned(),
    })
}

/// Reads on a thread, so that neither pipe fills up while the other is read.
fn reader(
    pipe: Option<impl io::Read + Send + 'static>,
    most: u64,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            // What was read before an error is still of use.
            let _ = pipe.take(most).read_to_end(&mut bytes);
        }
        bytes
    })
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
    let latest = latest_checks(checks, |check| {
        check["workflowName"].as_str().unwrap_or_default()
    });
    let failed = latest
        .iter()
        .filter(|check| outcome(check) == Outcome::Failed)
        .map(|check| Check {
            name: one_line(name_of(check)),
            url: one_line(
                check["detailsUrl"]
                    .as_str()
                    .or_else(|| check["targetUrl"].as_str())
                    .unwrap_or_default(),
            ),
        })
        .collect();
    Some(Pull {
        number: u32::try_from(value["number"].as_u64()?).ok()?,
        title: text("title")?,
        url: text("url").filter(|url| url.starts_with("https://"))?,
        state,
        base: text("baseRefName")?,
        head: text("headRefName")?,
        commit: text("headRefOid")?,
        conflicts: value["mergeable"] == "CONFLICTING",
        checks: latest.iter().map(|check| outcome(check)).max(),
        failed,
    })
}

/// A check that ran again is listed with each of its runs; only the last one counts.
pub(crate) fn latest_checks<'a>(
    checks: impl Iterator<Item = &'a Value>,
    workflow: impl Fn(&'a Value) -> &'a str,
) -> Vec<&'a Value> {
    let mut latest: BTreeMap<(&str, &str), &Value> = BTreeMap::new();
    for check in checks {
        let key = (workflow(check), name_of(check));
        let is_later = latest
            .get(&key)
            .is_none_or(|other| check["startedAt"].as_str() >= other["startedAt"].as_str());
        if is_later {
            latest.insert(key, check);
        }
    }
    latest.into_values().collect()
}

/// GitHub lists runs of Actions and results that other services report, in two shapes.
pub(crate) fn name_of(check: &Value) -> &str {
    check["name"]
        .as_str()
        .or_else(|| check["context"].as_str())
        .unwrap_or_default()
}

/// `None` while a run has none.
pub(crate) fn result_of(check: &Value) -> Option<&str> {
    check["state"].as_str().or_else(|| {
        (check["status"] == "COMPLETED")
            .then(|| check["conclusion"].as_str())
            .flatten()
    })
}

fn outcome(check: &Value) -> Outcome {
    match result_of(check) {
        Some("SUCCESS" | "NEUTRAL" | "SKIPPED") => Outcome::Passed,
        None | Some("PENDING" | "EXPECTED") => Outcome::Pending,
        Some(_) => Outcome::Failed,
    }
}

/// Others choose these texts, and they end up in a message to the agent.
pub(crate) fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_CHECK_TEXT)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull(checks: &str) -> Pull {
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
        let all = pull(&format!("{passed},{runs},{failed}"));
        assert_eq!(all.checks, Some(Outcome::Failed));
        assert_eq!(all.failed.len(), 1);
        assert_eq!(all.failed[0].name, "deploy");
        assert!(all.conflicts && all.is_open());
    }

    #[test]
    fn only_the_latest_run_of_a_check_counts() {
        let run = |conclusion: &str, hour: u32| {
            format!(
                r#"{{"name":"test","workflowName":"CI","status":"COMPLETED","conclusion":"{conclusion}","startedAt":"2026-01-01T0{hour}:00:00Z"}}"#
            )
        };
        let pull = pull(&format!("{},{}", run("SUCCESS", 2), run("FAILURE", 1)));
        assert_eq!(pull.checks, Some(Outcome::Passed));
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
        assert!(publish.can_take(Step::OpenPull, false));
        assert!(!publish.can_take(Step::ResolveConflicts, true), "merged");
        publish.pull.as_mut().unwrap().state = PullState::Open;
        assert!(publish.can_take(Step::ResolveConflicts, true));
        assert!(!publish.can_take(Step::ResolveConflicts, false), "it works");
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
        publish.heard(folder, Reading::Pull(Ok(Some(pull("")))));
        let known = publish.pull_branch().unwrap();
        assert_eq!(known.branch, "alice/main");
        assert_eq!(known.repository, "o/r");
        publish.begin(folder);
        publish.heard(folder, local("alice/main"));
        publish.heard(folder, Reading::Pull(Ok(Some(pull("")))));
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
        assert!(publish.heard(old, Reading::Pull(Ok(Some(pull(""))))));
        assert!(publish.pull.is_none() && !publish.on_github);
        assert!(publish.begin(new));
        assert!(!publish.heard(new, on_branch("new")));
        assert!(!publish.heard(new, Reading::Pull(Ok(None))));
        assert!(publish.can_create_pull());
    }

    #[test]
    fn a_pull_request_stays_known_only_for_its_branch() {
        let folder = Path::new("/project");
        let failed = || Reading::Pull(Err(io::Error::from(io::ErrorKind::TimedOut)));
        let mut publish = Publish::default();
        publish.begin(folder);
        publish.heard(folder, on_branch("a"));
        publish.heard(folder, Reading::Pull(Ok(Some(pull("")))));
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
}
