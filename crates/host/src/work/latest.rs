// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a new worktree begins at: the main branch as it is at the remote now, or else what is
//! known of it here. Or a branch that the user chose, and nothing in its place.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use redshift_core::workspace::StartPoint;
use redshift_git::{Base, RemoteBranch, Repository, main_in};

use super::{Commands, POLL, Running, lock, spawn, wait};

/// A session gives the remote up after this long.
const LIMIT: Duration = Duration::from_secs(15);
/// The branch that Git was told of is fetched after this long without an answer. Not at once, as an
/// SSH agent may ask the user for each connection until one was allowed.
const HEAD_START: Duration = Duration::from_secs(5);

/// Where a worktree begins, and what the user should know about that.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Beginning {
    pub(super) base: Base,
    pub(super) note: Option<String>,
}

/// What the remote said of its main branch.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    /// This is known here as it is there now.
    Latest(RemoteBranch),
    /// No answer. The branch is what may be known of it from before.
    Nothing(Option<RemoteBranch>),
    /// There is none to begin at.
    None,
}

/// The branch that a new worktree of `project` begins at, such as `origin/main`, as far as that is
/// known without asking the remote. `None` if it begins at the current commit.
pub(crate) fn expected(project: &Path) -> Option<String> {
    let repository = super::repository(project)?;
    let main = repository.known_main(&repository.base_remote()?)?;
    Some(main.to_string())
}

/// Asks the remote, which `running` can stop. Fails without a commit here.
pub(super) fn beginning(
    repository: &Repository,
    running: &Mutex<Running>,
) -> std::io::Result<Beginning> {
    beginning_within(repository, running, LIMIT)
}

fn beginning_within(
    repository: &Repository,
    running: &Mutex<Running>,
    limit: Duration,
) -> std::io::Result<Beginning> {
    let here = |note| {
        let base = repository.here()?;
        Ok(Beginning { base, note })
    };
    let until = Instant::now() + limit;
    let (branch, is_latest) = match hear(repository, running, until) {
        Heard::Latest(branch) => (Some(branch), true),
        Heard::Nothing(branch) => (branch, false),
        Heard::None => return here(None),
    };
    let known = branch.and_then(|branch| Some((repository.base_at(&branch).ok()?, branch)));
    let Some((base, branch)) = known else {
        return here(Some(tr!("place-note-here")));
    };
    if !has_files(repository, &base, running, until)? {
        return here(Some(tr!("place-note-here")));
    }
    let name = branch.to_string();
    if !repository.has_folder(&base)? {
        return here(Some(tr!("place-note-folder", branch = name)));
    }
    let stale = (!is_latest).then(|| tr!("place-note-stale", branch = name.clone()));
    let left_out = match repository.count_left_out(&base) {
        0 => None,
        count => Some(tr!(
            "place-note-left-out",
            branch = branch.name.clone(),
            base = name.clone(),
            count = count
        )),
    };
    let note = match (stale, left_out) {
        (Some(first), Some(second)) => Some(tr!("place-note-both", first = first, second = second)),
        (first, second) => first.or(second),
    };
    Ok(Beginning { base, note })
}

/// Where a worktree begins that the user chose a branch for. Fails with what the user is told.
pub(super) fn chosen(
    repository: &Repository,
    start: &StartPoint,
    running: &Mutex<Running>,
) -> Result<Base, String> {
    let until = Instant::now() + LIMIT;
    let (base, name) = match start {
        StartPoint::Current => {
            return repository
                .here()
                .map_err(|error| super::no_worktree(&error));
        }
        StartPoint::Local { branch } => (repository.base_here(branch).ok(), branch.clone()),
        // `gh` checks it out.
        StartPoint::Pull { pull } => (None, pull.head.clone()),
        StartPoint::Remote { remote, branch } => {
            let branch = RemoteBranch {
                remote: remote.clone(),
                name: branch.clone(),
            };
            let name = branch.to_string();
            let is_latest = repository
                .shared_dir()
                .ok()
                .and_then(|shared| fetch(repository, &shared, &branch).wait(running, until))
                .is_some_and(|answer| answer != Answer::Failed);
            if !is_latest {
                return Err(tr!("place-branch-not-fetched", branch = name));
            }
            (repository.base_at(&branch).ok(), name)
        }
    };
    let Some(base) = base else {
        return Err(tr!("place-branch-gone", branch = name));
    };
    if !has_files(repository, &base, running, until).unwrap_or_default() {
        return Err(tr!("place-branch-not-fetched", branch = name));
    }
    match repository.has_folder(&base) {
        Ok(true) => Ok(base),
        Ok(false) => Err(tr!("place-branch-no-folder", branch = name)),
        Err(error) => Err(super::no_worktree(&error)),
    }
}

/// Brings what is known here of `branch` up to date, if the remote answers in time.
pub(super) fn freshen(repository: &Repository, branch: &RemoteBranch, running: &Mutex<Running>) {
    if let Ok(shared) = repository.shared_dir() {
        fetch(repository, &shared, branch).wait(running, Instant::now() + LIMIT);
    }
}

/// Whether all files of `base` are here, once those that a partial clone lacks were asked for.
fn has_files(
    repository: &Repository,
    base: &Base,
    running: &Mutex<Running>,
    until: Instant,
) -> std::io::Result<bool> {
    let Some(mut command) = repository.fetch_files(base) else {
        return Ok(true);
    };
    command.stdout(Stdio::null()).stderr(Stdio::null());
    wait(&mut command, running, Some(left(until)), |_| {})
}

/// The fetch of `branch` that is under way for the repository in `shared`, or else a new one.
fn fetch(repository: &Repository, shared: &Path, branch: &RemoteBranch) -> Arc<Inquiry> {
    let key = (shared.to_path_buf(), branch.to_string());
    join(key, || repository.fetch(branch))
}

fn left(until: Instant) -> Duration {
    until.saturating_duration_since(Instant::now())
}

fn hear(repository: &Repository, running: &Mutex<Running>, until: Instant) -> Heard {
    let Some(remote) = repository.base_remote() else {
        return Heard::None;
    };
    let told = repository.told_main(&remote);
    let likely = || repository.known_main(&remote);
    let Ok(shared) = repository.shared_dir() else {
        return Heard::Nothing(likely());
    };
    let fetch = |branch: &RemoteBranch| {
        (!left(until).is_zero()).then(|| fetch(repository, &shared, branch))
    };
    let succeeds = |fetch: Option<Arc<Inquiry>>| {
        fetch
            .and_then(|fetch| fetch.wait(running, until))
            .is_some_and(|answer| answer != Answer::Failed)
    };

    let asked = join((shared.clone(), remote.clone()), || {
        repository.ask_main(&remote)
    });
    let mut answer = asked.wait(running, until.min(Instant::now() + HEAD_START));
    let mut meanwhile = None;
    if answer.is_none() {
        meanwhile = told.as_ref().and_then(&fetch);
        answer = asked.wait(running, until);
    }
    let main = match answer {
        Some(Answer::Wrote(answer)) => Some(main_in(&answer, &remote)),
        Some(Answer::Failed) | None => None,
    };
    match (main, &told) {
        (Some(Some(main)), told) if told.as_ref() != Some(&main) => {
            drop(meanwhile);
            if succeeds(fetch(&main)) {
                Heard::Latest(main)
            } else if repository.base_at(&main).is_ok() {
                Heard::Nothing(Some(main))
            } else {
                Heard::Nothing(likely())
            }
        }
        (main, Some(told)) => {
            if succeeds(meanwhile.or_else(|| fetch(told))) {
                Heard::Latest(told.clone())
            } else if main == Some(None) {
                Heard::None
            } else {
                Heard::Nothing(Some(told.clone()))
            }
        }
        (Some(_), None) => Heard::None,
        (None, None) => Heard::Nothing(likely()),
    }
}

/// What a remote said.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    Wrote(String),
    Failed,
}

/// A command that asks a remote and that sessions wait for. It is stopped once none does any more.
struct Inquiry {
    ended: OnceLock<Answer>,
    _commands: Commands,
}

/// The inquiries under way, by the repository and the remote or its branch: of several fetches at
/// once, Git lets only one through.
static INQUIRIES: Mutex<BTreeMap<(PathBuf, String), Weak<Inquiry>>> = Mutex::new(BTreeMap::new());

impl Inquiry {
    /// `None` if it did not end by `until` or the session was stopped.
    fn wait(&self, running: &Mutex<Running>, until: Instant) -> Option<Answer> {
        loop {
            if let Some(answer) = self.ended.get() {
                return Some(answer.clone());
            }
            if lock(running).stopped || left(until).is_zero() {
                return None;
            }
            std::thread::sleep(POLL);
        }
    }
}

/// The inquiry under way for `key`, or else a new one.
fn join(key: (PathBuf, String), command: impl FnOnce() -> Command) -> Arc<Inquiry> {
    let mut inquiries = INQUIRIES.lock().unwrap_or_else(PoisonError::into_inner);
    inquiries.retain(|_, inquiry| inquiry.strong_count() > 0);
    let under_way = inquiries.get(&key).and_then(Weak::upgrade);
    if let Some(inquiry) = under_way.filter(|inquiry| inquiry.ended.get().is_none()) {
        return inquiry;
    }
    let commands = Arc::new(Mutex::new(Running::default()));
    let inquiry = Arc::new(Inquiry {
        ended: OnceLock::new(),
        _commands: Commands(commands.clone()),
    });
    let theirs = Arc::downgrade(&inquiry);
    inquiries.insert(key, theirs.clone());
    let command = command();
    spawn(move || {
        let answer = run(command, &commands);
        if let Some(inquiry) = theirs.upgrade() {
            let _ = inquiry
                .ended
                .set(answer.map_or(Answer::Failed, Answer::Wrote));
        }
    });
    inquiry
}

/// What `command` writes, if it succeeds.
fn run(mut command: Command, running: &Mutex<Running>) -> Option<String> {
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut output = None;
    let done = wait(&mut command, running, None, |child| {
        // It fits in a pipe's buffer.
        output = child.stdout.take();
    });
    let mut answer = String::new();
    if done.is_ok_and(|success| success) {
        output?.read_to_string(&mut answer).ok()?;
        return Some(answer);
    }
    None
}

#[cfg(test)]
mod tests {
    use redshift_git::{Known, Made};

    use super::*;
    use crate::work::tests::{Fixture, git};

    fn output(folder: &Path, args: &[&str]) -> String {
        let output = Command::new("git").args(args).current_dir(folder).output();
        let output = output.unwrap();
        assert!(output.status.success(), "{args:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// A repository whose `origin` has a commit on `trunk` that is not known here.
    struct Remote {
        fixture: Fixture,
        project: PathBuf,
        origin: PathBuf,
        latest: String,
    }

    impl Remote {
        fn new() -> Self {
            let fixture = Fixture::new();
            let project = fixture.folder.join("shop");
            let origin = fixture.folder.join("origin.git");
            let address = origin.to_str().unwrap();
            git(&project, &["branch", "-q", "-m", "trunk"]);
            git(&project, &["init", "-q", "--bare", "-b", "trunk", address]);
            git(&project, &["remote", "add", "origin", address]);
            git(&project, &["push", "-q", "origin", "trunk"]);
            git(&project, &["fetch", "-q", "origin"]);
            git(&project, &["remote", "set-head", "origin", "trunk"]);
            let mut remote = Self {
                fixture,
                project,
                origin,
                latest: String::new(),
            };
            remote.latest = remote.others_commit("trunk");
            remote
        }

        fn others_commit(&self, branch: &str) -> String {
            let other = self.fixture.folder.join("other");
            let _ = std::fs::remove_dir_all(&other);
            let (origin, other_path) = (self.origin.to_str().unwrap(), other.to_str().unwrap());
            git(&self.project, &["clone", "-q", origin, other_path]);
            git(&other, &["commit", "-q", "--allow-empty", "-m", "theirs"]);
            let to = format!("HEAD:refs/heads/{branch}");
            git(&other, &["push", "-q", "origin", &to]);
            output(&other, &["rev-parse", "HEAD"])
        }

        fn begin(&self) -> Beginning {
            self.begin_within(LIMIT)
        }

        fn begin_within(&self, limit: Duration) -> Beginning {
            beginning_within(&self.fixture.repository, &Mutex::default(), limit).unwrap()
        }

        fn head(&self) -> String {
            output(&self.project, &["rev-parse", "HEAD"])
        }

        /// `origin` is reached through a stand-in for `ssh` that runs this first.
        fn is_reached_through(&self, script: &str) {
            let path = self.fixture.folder.join("ssh.sh");
            let script = format!("{script}\nfor asked; do :; done\neval \"git ${{asked#git-}}\"\n");
            std::fs::write(&path, script).unwrap();
            let ssh = format!("sh '{}'", path.display());
            git(&self.project, &["config", "core.sshCommand", &ssh]);
            git(&self.project, &["config", "ssh.variant", "ssh"]);
            let address = format!("host:{}", self.origin.display());
            git(&self.project, &["remote", "set-url", "origin", &address]);
        }

        /// `origin` never answers. What was started for it is written to `processes`.
        fn never_answers(&self) {
            let processes = self.processes();
            self.is_reached_through(&format!(
                "sleep 600 & echo \"$$ $!\" >> '{}'; wait",
                processes.display()
            ));
        }

        /// Each connection to `origin` waits until it is let go by its number.
        fn waits_for_go(&self) -> impl Fn(usize) + use<> {
            let go = self.fixture.folder.join("go");
            self.is_reached_through(&format!(
                "echo x >> '{processes}'; number=$(($(wc -l < '{processes}')))
                until test -e '{go}'$number; do sleep 0.1; done",
                processes = self.processes().display(),
                go = go.display()
            ));
            move |number| std::fs::write(format!("{}{number}", go.display()), "").unwrap()
        }

        fn processes(&self) -> PathBuf {
            self.fixture.folder.join("processes")
        }

        /// How often it was asked.
        fn asked(&self) -> usize {
            std::fs::read_to_string(self.processes()).map_or(0, |all| all.lines().count())
        }

        /// Waits until nothing that `never_answers` started is left.
        fn is_left_alone(&self) {
            let all = std::fs::read_to_string(self.processes()).unwrap();
            let began = Instant::now();
            for process in all.split_whitespace() {
                while redshift_os::group::exists(process.parse().unwrap()) {
                    assert!(began.elapsed() < Duration::from_secs(20), "{process}");
                    std::thread::sleep(POLL);
                }
            }
        }
    }

    /// One commit of the branch here is not in `base`.
    fn left_out(base: &str) -> String {
        tr!(
            "place-note-left-out",
            branch = "trunk",
            base = base,
            count = 1
        )
    }

    fn until(condition: impl Fn() -> bool) {
        let began = Instant::now();
        while !condition() {
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::sleep(POLL);
        }
    }

    #[test]
    fn a_worktree_begins_at_the_latest_main_branch() {
        let remote = Remote::new();
        git(&remote.project, &["switch", "-q", "-c", "mine"]);
        let beginning = remote.begin();
        assert_eq!(beginning.base.commit, remote.latest);
        assert_eq!(beginning.base.branch.as_deref(), Some("trunk"));
        assert_eq!(beginning.note, None);
    }

    fn choose(remote: &Remote, start: &StartPoint) -> Result<Base, String> {
        chosen(&remote.fixture.repository, start, &Mutex::default())
    }

    fn at_origin(branch: &str) -> StartPoint {
        StartPoint::Remote {
            remote: "origin".into(),
            branch: branch.into(),
        }
    }

    #[test]
    fn a_chosen_branch_of_a_remote_is_fetched_first() {
        let remote = Remote::new();
        git(&remote.origin, &["branch", "-q", "feature/x", "trunk"]);
        let latest = remote.others_commit("feature/x");
        let base = choose(&remote, &at_origin("feature/x")).unwrap();
        assert_eq!(base.commit, latest);
        assert_eq!(
            base.branch.as_deref(),
            Some("feature/x"),
            "without the remote"
        );
        let repository = &remote.fixture.repository;
        let parent = remote.fixture.folder.join("chosen");
        let made = repository.add_worktree_at(&base, &parent, "mine", &[]);
        let made = made.unwrap();
        let there = repository.at(&made.folder);
        git(
            &made.folder,
            &["commit", "-q", "--allow-empty", "-m", "mine"],
        );
        let known = Known {
            made: Some(Made {
                branch: made.branch,
                base: made.base,
                base_branch: made.base_branch,
            }),
            ..Known::default()
        };
        let compared = there.start(&known).unwrap();
        assert_eq!(compared.name.as_deref(), Some("feature/x"));
        assert_eq!(there.publication(&known).unwrap().ahead, 1);
        let not_fetched = |name: &str| Err(tr!("place-branch-not-fetched", branch = name));
        assert_eq!(
            choose(&remote, &at_origin("gone")),
            not_fetched("origin/gone")
        );
        std::fs::rename(&remote.origin, remote.fixture.folder.join("away")).unwrap();
        let known = choose(&remote, &at_origin("feature/x"));
        assert_eq!(known, not_fetched("origin/feature/x"), "not what was known");
    }

    #[test]
    fn a_chosen_branch_here_is_taken_as_it_is() {
        let remote = Remote::new();
        remote.is_reached_through(&format!("echo x >> '{}'", remote.processes().display()));
        let main = remote.head();
        git(&remote.project, &["switch", "-q", "-c", "mine"]);
        let more = ["commit", "-q", "--allow-empty", "-m", "mine"];
        git(&remote.project, &more);
        let local = |branch: &str| StartPoint::Local {
            branch: branch.into(),
        };
        let base = choose(&remote, &local("trunk")).unwrap();
        assert_eq!((base.commit, base.branch.as_deref()), (main, Some("trunk")));
        let base = choose(&remote, &StartPoint::Current).unwrap();
        assert_eq!(base.commit, remote.head());
        assert_eq!(base.branch.as_deref(), Some("mine"));
        let gone = tr!("place-branch-gone", branch = "gone");
        assert_eq!(choose(&remote, &local("gone")), Err(gone));
        assert_eq!(remote.asked(), 0);
        let folder = remote.project.join("new");
        std::fs::create_dir(&folder).unwrap();
        let repository = remote.fixture.repository.at(&folder);
        let refused = chosen(&repository, &local("trunk"), &Mutex::default());
        assert_eq!(
            refused,
            Err(tr!("place-branch-no-folder", branch = "trunk"))
        );
    }

    #[test]
    fn where_it_will_begin_is_known_without_asking() {
        let remote = Remote::new();
        remote.is_reached_through(&format!("echo x >> '{}'", remote.processes().display()));
        let expected = || expected(&remote.project);
        assert_eq!(expected().as_deref(), Some("origin/trunk"));
        git(&remote.project, &["remote", "set-head", "origin", "-d"]);
        assert_eq!(expected(), None, "nothing tells which it is");
        let main = ["update-ref", "refs/remotes/origin/main", "HEAD"];
        git(&remote.project, &main);
        assert_eq!(expected().as_deref(), Some("origin/main"));
        assert_eq!(remote.asked(), 0);
        git(&remote.project, &["remote", "remove", "origin"]);
        assert_eq!(expected(), None, "there is no remote");
    }

    #[test]
    fn the_name_of_the_main_branch_is_asked_for_if_need_be() {
        let remote = Remote::new();
        let head = ["symbolic-ref", "-d", "refs/remotes/origin/HEAD"];
        git(&remote.project, &head);
        assert_eq!(remote.begin().base.commit, remote.latest);
        git(&remote.project, &["remote", "set-head", "origin", "trunk"]);
        git(&remote.origin, &["branch", "-q", "-m", "trunk", "next"]);
        let beginning = remote.begin();
        assert_eq!(beginning.base.commit, remote.latest);
        assert_eq!(beginning.base.branch.as_deref(), Some("next"));
    }

    #[test]
    fn without_a_main_branch_elsewhere_it_begins_at_the_current_commit() {
        let remote = Remote::new();
        let here = Beginning {
            base: Base {
                commit: remote.head(),
                branch: Some("trunk".to_owned()),
            },
            note: None,
        };
        std::fs::remove_dir_all(&remote.origin).unwrap();
        let origin = remote.origin.to_str().unwrap();
        let tracking = ["update-ref", "-d", "refs/remotes/origin/trunk"];
        git(&remote.project, &["remote", "set-head", "origin", "-d"]);
        git(&remote.project, &tracking);
        git(&remote.project, &["init", "-q", "--bare", origin]);
        assert_eq!(remote.begin(), here, "it is empty");
        std::fs::remove_dir_all(&remote.origin).unwrap();
        let unknown = remote.begin();
        assert_eq!(unknown.base, here.base);
        assert_eq!(unknown.note, Some(tr!("place-note-here")));
        git(&remote.project, &["remote", "remove", "origin"]);
        assert_eq!(remote.begin(), here, "there is no remote");
    }

    #[test]
    fn without_an_answer_it_begins_at_what_is_known() {
        let remote = Remote::new();
        let known = remote.head();
        std::fs::rename(&remote.origin, remote.fixture.folder.join("away")).unwrap();
        let stale = tr!("place-note-stale", branch = "origin/trunk");
        let beginning = remote.begin();
        assert_eq!(beginning.base.commit, known);
        assert_eq!(beginning.note.as_ref(), Some(&stale));
        let more = ["commit", "-q", "--allow-empty", "-m", "not pushed"];
        git(&remote.project, &more);
        let beginning = remote.begin();
        assert_eq!(beginning.base.commit, known);
        let left_out = left_out("origin/trunk");
        let both = tr!("place-note-both", first = stale, second = left_out);
        assert_eq!(beginning.note, Some(both));
    }

    #[test]
    fn commits_that_are_not_pushed_are_told() {
        let remote = Remote::new();
        let more = ["commit", "-q", "--allow-empty", "-m", "not pushed"];
        git(&remote.project, &more);
        let beginning = remote.begin();
        assert_eq!(beginning.base.commit, remote.latest);
        let left_out = left_out("origin/trunk");
        assert_eq!(beginning.note, Some(left_out));
    }

    #[test]
    fn a_folder_that_is_only_here_begins_here() {
        let remote = Remote::new();
        let folder = remote.project.join("new");
        std::fs::create_dir(&folder).unwrap();
        let repository = remote.fixture.repository.at(&folder);
        let beginning = beginning(&repository, &Mutex::default()).unwrap();
        assert_eq!(beginning.base.commit, remote.head());
        let note = tr!("place-note-folder", branch = "origin/trunk");
        assert_eq!(beginning.note, Some(note));
    }

    #[test]
    fn a_remote_that_does_not_answer_is_given_up() {
        let remote = Remote::new();
        remote.never_answers();
        let beginning = remote.begin_within(Duration::from_secs(5));
        assert_eq!(beginning.base.commit, remote.head());
        let note = tr!("place-note-stale", branch = "origin/trunk");
        assert_eq!(beginning.note, Some(note));
        assert_eq!(remote.asked(), 1);
        remote.is_left_alone();
    }

    #[test]
    fn a_new_main_branch_beside_the_old_one_is_taken() {
        let remote = Remote::new();
        git(&remote.origin, &["branch", "-q", "next", "trunk"]);
        let latest = remote.others_commit("next");
        git(&remote.origin, &["symbolic-ref", "HEAD", "refs/heads/next"]);
        let beginning = remote.begin();
        assert_eq!(beginning.base.commit, latest);
        assert_eq!(beginning.base.branch.as_deref(), Some("next"));
        assert_eq!(beginning.note, None);
        let head = ["symbolic-ref", "refs/remotes/origin/HEAD"];
        let told = output(&remote.project, &head);
        assert_eq!(told, "refs/remotes/origin/trunk", "that is the user's");
    }

    #[test]
    fn an_answer_that_comes_late_still_counts() {
        let remote = Remote::new();
        git(&remote.origin, &["branch", "-q", "next", "trunk"]);
        let latest = remote.others_commit("next");
        git(&remote.origin, &["symbolic-ref", "HEAD", "refs/heads/next"]);
        let go = remote.waits_for_go();
        std::thread::scope(|scope| {
            let beginning = scope.spawn(|| remote.begin_within(LIMIT * 40));
            until(|| remote.asked() == 2);
            for connection in 1..=3 {
                go(connection);
            }
            let beginning = beginning.join().unwrap();
            assert_eq!(beginning.base.commit, latest);
            assert_eq!(beginning.note, None);
        });
    }

    #[test]
    fn a_fetch_is_enough_without_the_name() {
        let remote = Remote::new();
        let go = remote.waits_for_go();
        go(2);
        // The first one never answers.
        let beginning = remote.begin_within(HEAD_START * 2);
        assert_eq!(beginning.base.commit, remote.latest);
        assert_eq!(beginning.note, None);
        assert_eq!(remote.asked(), 2);
    }

    #[test]
    fn commits_in_a_fork_are_told_as_what_they_are() {
        let remote = Remote::new();
        let upstream = remote.fixture.folder.join("upstream.git");
        std::fs::rename(&remote.origin, &upstream).unwrap();
        let (origin, upstream) = (remote.origin.to_str().unwrap(), upstream.to_str().unwrap());
        git(&remote.project, &["init", "-q", "--bare", origin]);
        git(&remote.project, &["remote", "add", "upstream", upstream]);
        let resolved = ["config", "remote.upstream.gh-resolved", "base"];
        git(&remote.project, &resolved);
        let more = ["commit", "-q", "--allow-empty", "-m", "in the fork"];
        git(&remote.project, &more);
        git(&remote.project, &["push", "-q", "origin", "trunk"]);
        let beginning = remote.begin();
        assert_eq!(beginning.base.commit, remote.latest);
        assert_eq!(beginning.note, Some(left_out("upstream/trunk")));
    }

    #[test]
    fn sessions_that_begin_together_share_what_they_ask() {
        let remote = Remote::new();
        let go = remote.waits_for_go();
        let repository = &remote.fixture.repository;
        let shared = repository.shared_dir().unwrap();
        let wait_together = |what: &str| {
            let key = || (shared.clone(), what.to_owned());
            until(|| {
                let under_way = INQUIRIES.lock().unwrap().get(&key()).cloned();
                under_way.is_some_and(|inquiry| inquiry.strong_count() == 4)
            });
        };
        std::thread::scope(|scope| {
            let begin = || remote.begin_within(LIMIT * 40);
            let all: Vec<_> = (0..4).map(|_| scope.spawn(begin)).collect();
            wait_together("origin");
            go(1);
            wait_together("origin/trunk");
            go(2);
            for beginning in all {
                let beginning = beginning.join().unwrap();
                assert_eq!(beginning.base.commit, remote.latest);
                assert_eq!(beginning.note, None);
            }
        });
        assert_eq!(remote.asked(), 2);
    }

    #[test]
    fn a_fetch_goes_on_until_nobody_waits_for_it() {
        let remote = Remote::new();
        remote.never_answers();
        let repository = &remote.fixture.repository;
        let branch = repository.told_main("origin").unwrap();
        let key = (repository.shared_dir().unwrap(), branch.to_string());
        let limit = Instant::now() + LIMIT * 40;
        let sessions = [(); 2].map(|()| Arc::new(Mutex::new(Running::default())));
        let [first, second] = sessions.clone().map(Commands);
        let [one, two] = [(); 2].map(|()| join(key.clone(), || repository.fetch(&branch)));
        assert!(Arc::ptr_eq(&one, &two));
        std::thread::scope(|scope| {
            let [one, two] = [(one, &sessions[0]), (two, &sessions[1])]
                .map(|(fetch, running)| scope.spawn(move || fetch.wait(running, limit)));
            until(|| remote.asked() == 1);
            drop(first);
            assert_eq!(one.join().unwrap(), None);
            let fetch = join(key, || unreachable!("it is under way"));
            assert!(fetch.ended.get().is_none(), "the other one waits");
            drop(fetch);
            assert!(!two.is_finished());
            drop(second);
            assert_eq!(two.join().unwrap(), None);
        });
        assert_eq!(remote.asked(), 1);
        remote.is_left_alone();
    }

    #[test]
    fn files_that_cannot_be_brought_leave_it_at_the_current_commit() {
        let remote = Remote::new();
        for key in ["uploadpack.allowFilter", "uploadpack.allowAnySHA1InWant"] {
            git(&remote.origin, &["config", key, "true"]);
        }
        let partial = remote.fixture.folder.join("partial");
        let address = format!("file://{}", remote.origin.display());
        let folder = partial.to_str().unwrap();
        let clone = ["clone", "-q", "--filter=blob:none", &address, folder];
        git(&remote.project, &clone);
        std::fs::write(remote.project.join("new.txt"), "new\n").unwrap();
        git(&remote.project, &["pull", "-q", "origin", "trunk"]);
        git(&remote.project, &["add", "new.txt"]);
        git(&remote.project, &["commit", "-q", "-m", "a file"]);
        git(&remote.project, &["push", "-q", "origin", "trunk"]);
        let repository = remote.fixture.repository.at(&partial);
        let begin = || beginning(&repository, &Mutex::default()).unwrap();
        git(&partial, &["fetch", "-q", "origin"]);
        let away = remote.fixture.folder.join("away");
        std::fs::rename(&remote.origin, &away).unwrap();
        let beginning = begin();
        assert_eq!(beginning.base.commit, remote.latest);
        assert_eq!(beginning.note, Some(tr!("place-note-here")));
        std::fs::rename(&away, &remote.origin).unwrap();
        let beginning = begin();
        assert_eq!(beginning.base.commit, remote.head());
        assert_eq!(beginning.note, None);
    }
}
