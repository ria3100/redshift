// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use redshift_os::files::{make_folder, path_of};
use redshift_os::lock::SharedLock;

use crate::diff::{FileDiff, kept, parse};
use crate::folder_name;
use crate::latest::Base;

/// How many names are tried when the wanted one is taken.
const MAX_ATTEMPTS: usize = 10_000;

/// A folder in a repository, and the Git to run there.
#[derive(Debug, Clone)]
pub struct Repository {
    git: PathBuf,
    /// The `PATH` for Git and the hooks it runs.
    path: Option<String>,
    pub(crate) folder: PathBuf,
    /// Had by every Git that runs.
    lock: Option<Arc<SharedLock>>,
}

/// A worktree made for a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWorktree {
    pub root: PathBuf,
    /// The folder in it that corresponds to the project's.
    pub folder: PathBuf,
    pub branch: String,
    /// The commit it started from.
    pub base: String,
    /// The branch that commit was the end of.
    pub base_branch: Option<String>,
}

/// A worktree without a branch, until one is checked out in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detached {
    pub root: PathBuf,
    /// The folder in it that corresponds to the project's. It is not there if what is checked out
    /// has none.
    pub folder: PathBuf,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

/// How far the work on the current branch has come on its way to others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Publication {
    pub branch: String,
    /// Files with changes that are not committed.
    pub uncommitted: usize,
    /// Commits since the branch began.
    pub ahead: usize,
    /// Commits that are not known to be where a push goes.
    pub unpushed: usize,
    /// Commits that are known to be where a push goes, but not here.
    pub behind: usize,
    pub destination: Destination,
    /// Work usually starts from this branch.
    pub is_main: bool,
}

/// Where a push of the current branch goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Destination {
    /// There is no remote.
    #[default]
    Nowhere,
    To {
        /// A name, or an address: `gh pr checkout` sets one for a branch of a fork.
        remote: String,
        branch: String,
    },
    /// The branch follows `upstream` of `remote`, which has another name or is no branch, so a
    /// push under either name could go to the wrong one.
    Unclear { remote: String, upstream: String },
    /// The branch is of a pull request that the user may only read, at `remote`.
    Closed { remote: String, pull: u32 },
}

/// The branch that was made with a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub branch: String,
    /// The commit it started from.
    pub base: String,
    /// The branch that commit was the end of.
    pub base_branch: Option<String>,
}

/// What GitHub says about the pull request of a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullBranch {
    /// Its name here.
    pub branch: String,
    /// The name of the branch it is to be merged into.
    pub base: String,
    /// The last commit GitHub has.
    pub head: String,
    /// The owner and name of the repository it is in, as in `owner/name`.
    pub repository: String,
}

/// What is known about where branches began. Each part counts only for its own branch: an agent
/// may have switched to another one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    pub made: Option<Made>,
    pub pull: Option<PullBranch>,
}

/// Where the current branch began.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The branch it began from.
    pub name: Option<String>,
    /// Commits that are not its own, and neither is what came before them. Never empty.
    commits: Vec<String>,
}

/// What a worktree has that only it has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    /// Files with changes that are not committed.
    pub files: usize,
    /// The current branch, if it stays without the worktree.
    pub branch: Option<String>,
    /// Commits that are on no branch.
    pub loose: usize,
}

impl Left {
    /// All that was done in the worktree is committed to a branch, so nothing is lost without it.
    pub fn loses_nothing(&self) -> bool {
        self.files == 0 && self.loose == 0
    }
}

/// Why a worktree was not removed.
#[derive(Debug)]
pub enum Unremoved {
    /// Something in it would be lost.
    Loses,
    Git(io::Error),
}

impl From<io::Error> for Unremoved {
    fn from(error: io::Error) -> Self {
        Self::Git(error)
    }
}

/// The branch of a worktree that was removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gone<'a> {
    pub name: &'a str,
    /// The commit to make it at again if it is not there, for one that nothing came of.
    pub head: Option<&'a str>,
    /// It was deleted, so one with its name at another commit is not it.
    pub is_deleted: bool,
}

/// Why a worktree was not made again.
#[derive(Debug)]
pub enum Unrestored {
    /// Something else is at its path.
    FolderTaken,
    /// The branch, or the commit to make it at, is not there any more.
    NoBranch,
    /// Another branch has the name now.
    OtherBranch,
    Git(io::Error),
}

impl From<io::Error> for Unrestored {
    fn from(error: io::Error) -> Self {
        Self::Git(error)
    }
}

/// Runs `command` with `input`, and returns what it wrote.
pub(crate) fn feed(mut command: Command, input: &[u8]) -> io::Result<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // Git may end before it has read all; it then says why.
        let _ = stdin.write_all(input);
    }
    outcome(child.wait_with_output()?)
}

fn text_of(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| io::Error::from(ErrorKind::InvalidFilename))
}

impl Repository {
    pub fn new(git: PathBuf, path: Option<String>, folder: PathBuf) -> Self {
        Self {
            git,
            path,
            folder,
            lock: None,
        }
    }

    /// Every Git has `lock` as long as it runs, also when this process is gone.
    #[must_use]
    pub fn with_lock(self, lock: Arc<SharedLock>) -> Self {
        Self {
            lock: Some(lock),
            ..self
        }
    }

    #[must_use]
    pub fn at(&self, folder: &Path) -> Self {
        Self {
            folder: folder.to_path_buf(),
            ..self.clone()
        }
    }

    pub(crate) fn command(&self) -> Command {
        let mut command = Command::new(&self.git);
        command
            .current_dir(&self.folder)
            .stdin(Stdio::null())
            // A status in the background must not make the user's own commands wait.
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C");
        for variable in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
            command.env_remove(variable);
        }
        if let Some(path) = &self.path {
            command.env("PATH", path);
        }
        if let Some(lock) = &self.lock {
            lock.share(&mut command);
        }
        command
    }

    pub(crate) fn bytes(&self, args: &[&str], index: Option<&Path>) -> io::Result<Vec<u8>> {
        let mut command = self.command();
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        outcome(command.args(args).output()?)
    }

    pub(crate) fn run(&self, args: &[&str]) -> io::Result<String> {
        let bytes = self.bytes(args, None)?;
        Ok(String::from_utf8_lossy(&bytes)
            .trim_end_matches('\n')
            .to_owned())
    }

    /// The files in the folder that are not ignored, from the folder on.
    pub fn files(&self) -> io::Result<Vec<String>> {
        let list = |args: &[&str]| {
            let bytes = self.bytes(args, None)?;
            let names = bytes
                .split(|byte| *byte == 0)
                .filter(|name| !name.is_empty());
            // A name that is no text cannot be written in a message.
            io::Result::Ok(
                names
                    .filter_map(|name| String::from_utf8(name.to_vec()).ok())
                    .collect::<Vec<_>>(),
            )
        };
        let deleted: HashSet<String> = list(&["ls-files", "-z", "--deleted"])?
            .into_iter()
            .collect();
        let mut files = list(&[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--deduplicate",
        ])?;
        files.retain(|file| !deleted.contains(file));
        Ok(files)
    }

    /// Whether the folder is in a repository with a commit, which a worktree needs.
    pub fn has_commit(&self) -> bool {
        self.commit("HEAD").is_ok()
    }

    pub fn is_repository(&self) -> bool {
        self.run(&["rev-parse", "--is-inside-work-tree"])
            .is_ok_and(|answer| answer == "true")
    }

    pub(crate) fn commit(&self, name: &str) -> io::Result<String> {
        let commit = format!("{name}^{{commit}}");
        self.run(&[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &commit,
        ])
    }

    pub fn branch(&self) -> Option<String> {
        self.run(&["symbolic-ref", "--quiet", "--short", "HEAD"])
            .ok()
    }

    /// Makes a worktree in `parent` with a new branch from `base`. Folder and branch are called
    /// `name`, or `name-2` and so on when that is taken. A folder in `reserved` is taken though it
    /// is not there.
    pub fn add_worktree_at(
        &self,
        base: &Base,
        parent: &Path,
        name: &str,
        reserved: &[PathBuf],
    ) -> io::Result<NewWorktree> {
        let prefix = self.run(&["rev-parse", "--show-prefix"])?;
        std::fs::create_dir_all(parent)?;
        for attempt in 1..=MAX_ATTEMPTS {
            let branch = match attempt {
                1 => name.to_owned(),
                n => format!("{name}-{n}"),
            };
            let root = parent.join(folder_name(&branch));
            let reference = format!("refs/heads/{branch}");
            let taken = reserved.contains(&root)
                || root.symlink_metadata().is_ok()
                || self
                    .run(&["show-ref", "--verify", "--quiet", &reference])
                    .is_ok();
            if taken {
                continue;
            }
            let path = root
                .to_str()
                .ok_or_else(|| io::Error::from(ErrorKind::InvalidFilename))?;
            // The new branch must not follow the base's remote one: a push would go there.
            self.run(&[
                "worktree",
                "add",
                "--quiet",
                "--no-track",
                "-b",
                &branch,
                "--",
                path,
                &base.commit,
            ])?;
            let folder = match prefix.trim_end_matches('/') {
                "" => root.clone(),
                prefix => root.join(prefix),
            };
            return Ok(NewWorktree {
                root,
                folder,
                branch,
                base: base.commit.clone(),
                base_branch: base.branch.clone(),
            });
        }
        Err(io::Error::from(ErrorKind::AlreadyExists))
    }

    /// What would be lost or left behind without the worktree this is in.
    pub fn left(&self, made: &Made) -> io::Result<Left> {
        let at_risk = self.at_risk()?;
        let branch = self.branch();
        // Only the branch made with the worktree goes with it, and only while it is unused.
        let goes = branch.as_ref() == Some(&made.branch) && self.commit("HEAD")? == made.base;
        Ok(Left {
            branch: branch.filter(|_| !goes),
            ..at_risk
        })
    }

    /// What would be lost without the worktree this is in, and nothing of what stays.
    fn at_risk(&self) -> io::Result<Left> {
        Ok(Left {
            files: self.at_stake()?,
            branch: None,
            loose: match self.branch() {
                Some(_) => 0,
                None => self.count(&["HEAD", "--not", "--branches", "--remotes", "--tags"])?,
            },
        })
    }

    /// Whether the worktree this is in is as it was made: on its branch, with no commit and no
    /// change that is not committed.
    pub fn is_unused(&self, made: &Made) -> io::Result<bool> {
        Ok(self.branch().as_ref() == Some(&made.branch)
            && self.commit("HEAD")? == made.base
            && self.at_stake()? == 0)
    }

    fn uncommitted(&self) -> io::Result<usize> {
        self.count_changes(None)
    }

    /// Makes a worktree in `parent` at the current commit, without a branch. Its folder is called
    /// as with [`Self::add_worktree_at`].
    pub fn add_detached_worktree(
        &self,
        parent: &Path,
        name: &str,
        reserved: &[PathBuf],
    ) -> io::Result<Detached> {
        let prefix = self.run(&["rev-parse", "--show-prefix"])?;
        std::fs::create_dir_all(parent)?;
        let name = folder_name(name);
        let root = (1..=MAX_ATTEMPTS)
            .map(|attempt| match attempt {
                1 => parent.join(&name),
                n => parent.join(format!("{name}-{n}")),
            })
            .find(|root| !reserved.contains(root) && root.symlink_metadata().is_err())
            .ok_or_else(|| io::Error::from(ErrorKind::AlreadyExists))?;
        let path = text_of(&root)?;
        self.run(&["worktree", "add", "--quiet", "--detach", "--", path])?;
        let folder = match prefix.trim_end_matches('/') {
            "" => root.clone(),
            prefix => root.join(prefix),
        };
        Ok(Detached { root, folder })
    }

    /// The worktree that has `branch` checked out, if there is one.
    pub fn worktree_on(&self, branch: &str) -> io::Result<Option<PathBuf>> {
        let wanted = format!("branch refs/heads/{branch}");
        let mut root = None;
        for line in self.worktrees()? {
            if let Some(path) = line.strip_prefix("worktree ") {
                root = Some(PathBuf::from(path));
            } else if line == wanted {
                return Ok(root);
            }
        }
        Ok(None)
    }

    /// The files with changes that would be lost with the folder. As [`Self::uncommitted`], and also
    /// those that Git was told to overlook.
    fn at_stake(&self) -> io::Result<usize> {
        let root = self.root()?;
        let overlooked = root.overlooked()?;
        if overlooked.is_empty() {
            return self.uncommitted();
        }
        let scratch = Scratch::new()?;
        let index = scratch.0.join("index");
        self.copy_index(&index)?;
        // Git takes only one of the two at a time.
        for flag in ["--no-assume-unchanged", "--no-skip-worktree"] {
            let mut command = root.command();
            command
                .args(["update-index", "-z", flag, "--stdin"])
                .env("GIT_INDEX_FILE", &index);
            feed(command, &overlooked)?;
        }
        self.count_changes(Some(&index))
    }

    /// The files whose changes Git was told not to see, each with a zero byte after it. Without those
    /// that are left out of a sparse checkout. `self` is at the top folder.
    fn overlooked(&self) -> io::Result<Vec<u8>> {
        let list = self.bytes(&["ls-files", "-v", "-z"], None)?;
        let mut found = Vec::new();
        for entry in list.split(|byte| *byte == 0) {
            let [tag, b' ', name @ ..] = entry else {
                continue;
            };
            let is_skipped = tag.eq_ignore_ascii_case(&b'S');
            let is_there = || {
                let path = self.folder.join(path_of(name));
                path.symlink_metadata().is_ok()
            };
            if tag.is_ascii_lowercase() && !is_skipped || is_skipped && is_there() {
                found.extend_from_slice(name);
                found.push(0);
            }
        }
        Ok(found)
    }

    fn count_changes(&self, index: Option<&Path>) -> io::Result<usize> {
        // The user may have set that new files are not listed.
        let args = [
            "status",
            "--porcelain",
            "-z",
            "--no-renames",
            "--untracked-files=normal",
        ];
        let status = self.bytes(&args, index)?;
        Ok(status
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty())
            .count())
    }

    /// Fails when no branch is checked out.
    pub fn publication(&self, known: &Known) -> io::Result<Publication> {
        let branch = self.current_branch()?;
        let ahead = match self.start(known) {
            Some(start) => self.count_beyond(&start.commits)?,
            None => 0,
        };
        let destination = self.destination(&branch);
        let unpushed = match &destination {
            Destination::Nowhere => 0,
            Destination::To { .. } | Destination::Unclear { .. } | Destination::Closed { .. } => {
                self.count_beyond(&self.pushed(&branch, &destination, known))?
            }
        };
        Ok(Publication {
            uncommitted: self.uncommitted()?,
            ahead,
            unpushed,
            behind: self.behind(&destination)?,
            destination,
            is_main: self.main_name().as_ref() == Some(&branch),
            branch,
        })
    }

    fn behind(&self, destination: &Destination) -> io::Result<usize> {
        let Destination::To { remote, branch } = destination else {
            return Ok(0);
        };
        let tracked = format!("refs/remotes/{remote}/{branch}");
        // An address has no branches here.
        if self.commit(&tracked).is_err() {
            return Ok(0);
        }
        self.count(&[&tracked, "--not", "HEAD"])
    }

    /// What is known to be where a push goes.
    fn pushed(&self, branch: &str, destination: &Destination, known: &Known) -> Vec<String> {
        let tracked = match destination {
            Destination::To { remote, branch } => Some(format!("refs/remotes/{remote}/{branch}")),
            Destination::Nowhere | Destination::Unclear { .. } | Destination::Closed { .. } => None,
        };
        // An address has no branches here; only GitHub tells what is there.
        let head = known
            .pull
            .as_ref()
            .filter(|pull| pull.branch == branch)
            .map(|pull| pull.head.clone());
        let mut pushed: Vec<String> = tracked
            .into_iter()
            .chain(head)
            .filter(|commit| self.commit(commit).is_ok())
            .collect();
        if pushed.is_empty() {
            pushed.push(match destination {
                Destination::To { remote, .. } if self.is_remote(remote) => {
                    format!("--remotes={remote}")
                }
                _ => "--remotes".to_owned(),
            });
        }
        pushed
    }

    /// Pushes `branch` to `name` at `remote`. Never forces.
    pub fn push(&self, branch: &str, remote: &str, name: &str) -> io::Result<()> {
        let mut args = vec!["push", "--quiet"];
        if self.config(&format!("branch.{branch}.merge")).is_none() {
            args.push("--set-upstream");
        }
        let target = format!("refs/heads/{branch}:refs/heads/{name}");
        args.extend(["--", remote, &target]);
        self.run(&args).map(drop)
    }

    /// The addresses of its remotes, as Git uses them.
    pub fn addresses(&self) -> io::Result<Vec<String>> {
        let remotes = self.remotes()?.into_iter();
        Ok(remotes.map(|(_, address)| address).collect())
    }

    /// Its remotes, each with its address as Git uses it.
    pub(crate) fn remotes(&self) -> io::Result<Vec<(String, String)>> {
        let remotes = self.run(&["remote", "-v"])?;
        let remotes = remotes.lines().filter_map(|line| {
            let (name, rest) = line.split_once('\t')?;
            let (address, _) = rest.rsplit_once(" (fetch)")?;
            Some((name.to_owned(), address.to_owned()))
        });
        Ok(remotes.collect())
    }

    /// The address of `origin`, or else of the only remote.
    pub fn usual_address(&self) -> Option<String> {
        let remote = self.usual_remote()?;
        self.run(&["remote", "get-url", "--", &remote]).ok()
    }

    /// The commit that is checked out.
    pub fn head(&self) -> io::Result<String> {
        self.commit("HEAD")
    }

    /// The commit that the branch `name` has at `remote` now.
    pub fn remote_head(&self, remote: &str, name: &str) -> io::Result<String> {
        let reference = format!("refs/heads/{name}");
        self.run(&["ls-remote", "--", remote, &reference])?
            .lines()
            .find_map(|line| {
                let (commit, found) = line.split_once('\t')?;
                (found == reference).then(|| commit.to_owned())
            })
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    /// Whether `later` has `commit` in its past. Not so for a commit that is not here.
    pub fn is_after(&self, later: &str, commit: &str) -> bool {
        self.run(&["merge-base", "--is-ancestor", commit, later])
            .is_ok()
    }

    /// Pushes only `commit` and what is before it to `name` at `remote`. Never forces.
    pub fn push_commit(&self, commit: &str, remote: &str, name: &str) -> io::Result<()> {
        let target = format!("{commit}:refs/heads/{name}");
        self.run(&["push", "--quiet", "--", remote, &target])
            .map(drop)
    }

    fn current_branch(&self) -> io::Result<String> {
        self.branch()
            .ok_or_else(|| io::Error::other("no branch is checked out"))
    }

    pub(crate) fn count(&self, commits: &[&str]) -> io::Result<usize> {
        let args = [&["rev-list", "--count"], commits].concat();
        self.run(&args)?.parse().map_err(io::Error::other)
    }

    /// The commits of the current branch without those that `others` have.
    fn count_beyond(&self, others: &[String]) -> io::Result<usize> {
        let others = others.iter().map(String::as_str);
        let commits: Vec<&str> = ["HEAD", "--not"].into_iter().chain(others).collect();
        self.count(&commits)
    }

    pub(crate) fn config(&self, key: &str) -> Option<String> {
        self.run(&["config", "--get", key])
            .ok()
            .filter(|value| !value.is_empty())
    }

    fn is_remote(&self, name: &str) -> bool {
        self.run(&["remote"])
            .is_ok_and(|remotes| remotes.lines().any(|remote| remote == name))
    }

    /// Where a push of `branch` belongs: under its own name, unless it is set to follow another.
    pub(crate) fn destination(&self, branch: &str) -> Destination {
        let setting = |name: &str| self.config(&format!("branch.{branch}.{name}"));
        // "." is this repository: the branch follows another one in it.
        let followed = setting("remote").filter(|remote| remote != ".");
        let Some(remote) = setting("pushRemote")
            .or_else(|| self.config("remote.pushDefault"))
            .or_else(|| followed.clone())
            .or_else(|| self.usual_remote())
        else {
            return Destination::Nowhere;
        };
        let to = |name: &str| Destination::To {
            remote: remote.clone(),
            branch: name.to_owned(),
        };
        // What it follows elsewhere says nothing about where it is pushed to.
        let Some(upstream) = setting("merge").filter(|_| followed.as_ref() == Some(&remote)) else {
            return to(branch);
        };
        if let Some(pull) = crate::pull::number_in(&upstream) {
            return Destination::Closed { remote, pull };
        }
        match upstream.strip_prefix("refs/heads/") {
            Some(name) if name == branch => to(branch),
            // An address is only set for the one branch, as `gh pr checkout` does.
            Some(name) if !self.is_remote(&remote) => to(name),
            // Begun from the main branch, and not one of that name from someone else.
            Some(name)
                if self.main_name().as_deref() == Some(name)
                    && !branch.ends_with(&format!("/{name}")) =>
            {
                to(branch)
            }
            name => Destination::Unclear {
                upstream: name.unwrap_or(&upstream).to_owned(),
                remote,
            },
        }
    }

    /// `origin`, or else the only one.
    pub(crate) fn usual_remote(&self) -> Option<String> {
        let remotes = self.run(&["remote"]).ok()?;
        let remotes: Vec<&str> = remotes.lines().collect();
        match remotes[..] {
            [only] => Some(only.to_owned()),
            _ => remotes.contains(&"origin").then(|| "origin".to_owned()),
        }
    }

    /// The remote whose address is that of `repository` (`owner/name`).
    pub fn remote_of(&self, repository: &str) -> Option<String> {
        let wanted = repository.to_lowercase();
        self.run(&["config", "--get-regexp", r"^remote\..*\.url$"])
            .ok()?
            .lines()
            .find_map(|line| {
                let (key, address) = line.split_once(' ')?;
                let address = address.trim_end_matches('/').to_lowercase();
                let before = address
                    .strip_suffix(".git")
                    .unwrap_or(&address)
                    .strip_suffix(&wanted)?;
                let name = key.strip_prefix("remote.")?.strip_suffix(".url")?;
                before.ends_with(['/', ':']).then(|| name.to_owned())
            })
    }

    /// Where the current branch began; `None` for the main branch and when nothing tells.
    pub fn start(&self, known: &Known) -> Option<Start> {
        let current = self.branch();
        let existing = |names: Vec<String>| -> Vec<String> {
            names
                .into_iter()
                .filter(|name| self.commit(name).is_ok())
                .collect()
        };
        if let Some(pull) = &known.pull
            && current.as_ref() == Some(&pull.branch)
        {
            let remote = self
                .remote_of(&pull.repository)
                .or_else(|| self.usual_remote())
                .unwrap_or_default();
            let commits = existing(vec![
                format!("refs/remotes/{remote}/{}", pull.base),
                format!("refs/heads/{}", pull.base),
            ]);
            if !commits.is_empty() {
                return Some(Start {
                    name: Some(pull.base.clone()),
                    commits,
                });
            }
        }
        if let Some(made) = &known.made {
            let is_made = current.as_ref() == Some(&made.branch)
                // It was renamed.
                || self.commit(&format!("refs/heads/{}", made.branch)).is_err();
            if is_made {
                let mut commits = vec![made.base.clone()];
                if let Some(branch) = &made.base_branch {
                    let mut names = vec![format!("refs/heads/{branch}")];
                    if let Some(remote) = self.base_remote() {
                        names.push(format!("refs/remotes/{remote}/{branch}"));
                    }
                    commits.extend(existing(names));
                }
                return Some(Start {
                    name: made.base_branch.clone(),
                    commits,
                });
            }
        }
        let main = self
            .main_name()
            .filter(|main| Some(main) != current.as_ref())?;
        Some(Start {
            commits: existing(vec![
                format!("refs/heads/{main}"),
                format!("refs/remotes/origin/{main}"),
            ]),
            name: Some(main),
        })
    }

    /// Removes the worktree at `root`, and its branch if nothing came of that. Without
    /// `discard`, fails when anything would be lost.
    pub fn remove_worktree(
        &self,
        root: &Path,
        branch: &str,
        base: &str,
        discard: bool,
    ) -> Result<(), Unremoved> {
        self.clear_worktree(root, discard)?;
        if self.commit(&format!("refs/heads/{branch}")).is_ok() {
            self.delete_unused_branch(branch, base)?;
        }
        Ok(())
    }

    /// Removes the worktree at `root` and leaves its branch. Without `discard`, fails when anything
    /// would be lost.
    pub fn clear_worktree(&self, root: &Path, discard: bool) -> Result<(), Unremoved> {
        if !root.exists() {
            self.run(&["worktree", "prune"])?;
            return Ok(());
        }
        if !discard && !self.at(root).at_risk()?.loses_nothing() {
            return Err(Unremoved::Loses);
        }
        // Git itself looks for changes too, and does not see new files if the user set so.
        let mut args = vec![
            "-c",
            "status.showUntrackedFiles=normal",
            "worktree",
            "remove",
        ];
        if discard {
            args.push("--force");
        }
        args.extend(["--", text_of(root)?]);
        self.run(&args)?;
        Ok(())
    }

    /// Makes the worktree at `root` again, with `branch` checked out. One whose removal was cut off
    /// gets back what is missing. Returns the commit it is at.
    pub fn restore_worktree(&self, root: &Path, branch: &Gone<'_>) -> Result<String, Unrestored> {
        if root.symlink_metadata().is_ok() {
            return self.mend_worktree(root, branch.name);
        }
        let path = text_of(root)?;
        let tip = self.commit(&format!("refs/heads/{}", branch.name)).ok();
        let new = match (&tip, branch.head) {
            (Some(tip), Some(head)) if branch.is_deleted && tip != head => {
                return Err(Unrestored::OtherBranch);
            }
            (Some(_), _) => None,
            (None, Some(head)) if self.commit(head).is_ok() => Some(head),
            (None, _) => return Err(Unrestored::NoBranch),
        };
        if self.has_worktree(root)? {
            self.run(&["worktree", "prune"])?;
        }
        let mut args = vec!["worktree", "add", "--quiet"];
        match new {
            Some(head) => args.extend(["--no-track", "-b", branch.name, "--", path, head]),
            None => args.extend(["--", path, branch.name]),
        }
        self.run(&args)?;
        Ok(self.at(root).commit("HEAD")?)
    }

    /// Puts a worktree right whose removal was cut off, if this is one with `branch`.
    fn mend_worktree(&self, root: &Path, branch: &str) -> Result<String, Unrestored> {
        if !self.has_worktree(root)? {
            return Err(Unrestored::FolderTaken);
        }
        self.run(&["worktree", "repair"])?;
        let there = self.at(root);
        if there.branch().as_deref() != Some(branch) {
            return Err(Unrestored::FolderTaken);
        }
        // Leaves alone what is there, and says so as a failure.
        let _ = there.run(&["checkout-index", "--all", "--quiet"]);
        Ok(there.commit("HEAD")?)
    }

    /// Deletes a branch that was made with a worktree, if nothing came of it: it is still at `base`,
    /// it was not pushed, and it is not checked out. Returns whether it is gone.
    pub fn delete_unused_branch(&self, branch: &str, base: &str) -> io::Result<bool> {
        let reference = format!("refs/heads/{branch}");
        if self.commit(&reference).is_ok_and(|commit| commit != base)
            || self.is_published(branch)?
            || (self.worktrees()?.iter()).any(|line| *line == format!("branch {reference}"))
        {
            return Ok(false);
        }
        // Only if it is still at that commit.
        Ok(self.run(&["update-ref", "-d", &reference, base]).is_ok())
    }

    /// Whether the branch belongs to one of a remote, or a remote has one of that name.
    fn is_published(&self, branch: &str) -> io::Result<bool> {
        let follows = format!("branch.{branch}.merge");
        if self.run(&["config", "--get", &follows]).is_ok() {
            return Ok(true);
        }
        let known = self.run(&["for-each-ref", "--format=%(refname)", "refs/remotes"])?;
        let end = format!("/{branch}");
        Ok(known.lines().any(|name| name.ends_with(&end)))
    }

    /// Whether Git knows a worktree at `root`, be it there or not.
    fn has_worktree(&self, root: &Path) -> io::Result<bool> {
        let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let is_it = |path: &Path| path == root || path == real;
        let list = self.worktrees()?;
        let mut paths = list
            .iter()
            .filter_map(|line| line.strip_prefix("worktree "));
        Ok(paths.any(|path| is_it(Path::new(path))))
    }

    /// What Git lists of all worktrees, one thing in each text.
    pub(crate) fn worktrees(&self) -> io::Result<Vec<String>> {
        let list = self.run(&["worktree", "list", "--porcelain", "-z"])?;
        Ok(list.split('\0').map(str::to_owned).collect())
    }

    /// Records the files as they are, including new ones that are not ignored, and returns the
    /// tree's ID. The user's index is not touched.
    pub fn snapshot(&self) -> io::Result<String> {
        let scratch = Scratch::new()?;
        let copy = scratch.0.join("index");
        self.copy_index(&copy)?;
        self.root()?.record(&copy)
    }

    /// The top folder.
    pub(crate) fn root(&self) -> io::Result<Self> {
        Ok(self.at(Path::new(&self.run(&["rev-parse", "--show-toplevel"])?)))
    }

    /// Where Git keeps what belongs to this worktree only.
    pub(crate) fn own_dir(&self) -> io::Result<PathBuf> {
        Ok(PathBuf::from(
            self.run(&["rev-parse", "--absolute-git-dir"])?,
        ))
    }

    /// From a copy of the index, Git reads only the files that changed since.
    pub(crate) fn copy_index(&self, to: &Path) -> io::Result<()> {
        match std::fs::copy(self.own_dir()?.join("index"), to) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Brings `index` up to date with the files below this folder, and returns its tree.
    pub(crate) fn record(&self, index: &Path) -> io::Result<String> {
        self.bytes(&["add", "--all", "--ignore-errors", "--", "."], Some(index))?;
        self.written(index)
    }

    pub(crate) fn written(&self, index: &Path) -> io::Result<String> {
        let tree = self.bytes(&["write-tree"], Some(index))?;
        Ok(String::from_utf8_lossy(&tree).trim().to_owned())
    }

    /// The tree of the last commit; the empty one before the first.
    pub fn head_tree(&self) -> io::Result<String> {
        match self.commit("HEAD") {
            Ok(commit) => self.tree(&commit),
            Err(_) => self.run(&["hash-object", "-t", "tree", "--stdin"]),
        }
    }

    /// The tree of the commit where the current branch left what it began from.
    pub fn fork_tree(&self, start: &Start) -> io::Result<String> {
        let commits = start.commits.iter().map(String::as_str);
        let args: Vec<&str> = ["merge-base", "HEAD"].into_iter().chain(commits).collect();
        match self.run(&args) {
            Ok(fork) => self.tree(&fork),
            // They have nothing in common.
            Err(_) => self.tree(&start.commits[0]),
        }
    }

    fn main_name(&self) -> Option<String> {
        let remote = self
            .run(&[
                "symbolic-ref",
                "--quiet",
                "--short",
                "refs/remotes/origin/HEAD",
            ])
            .ok()
            .and_then(|name| name.strip_prefix("origin/").map(str::to_owned));
        remote
            .into_iter()
            .chain(["main".to_owned(), "master".to_owned()])
            .find(|name| self.commit(&format!("refs/heads/{name}")).is_ok())
    }

    pub(crate) fn tree(&self, commit: &str) -> io::Result<String> {
        self.run(&[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{commit}^{{tree}}"),
        ])
    }

    pub fn diff(&self, from: &str, to: &str) -> io::Result<Vec<FileDiff>> {
        // Without the user's own diff programs and filters, whose output is not a patch.
        let patch = self.bytes(
            &[
                "diff-tree",
                "-r",
                "-p",
                "-M",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--unified=3",
                from,
                to,
            ],
            None,
        )?;
        Ok(parse(&String::from_utf8_lossy(&patch)))
    }

    /// The lines of a file in `tree`, as [`Self::diff`] gives them. `None` if it is not there.
    pub fn lines(&self, tree: &str, path: &str) -> Option<Vec<String>> {
        let file = format!("{tree}:{path}");
        let bytes = self.bytes(&["cat-file", "blob", &file], None).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        Some(text.split_terminator('\n').map(kept).collect())
    }

    pub fn stats(&self, from: &str, to: &str) -> io::Result<Stats> {
        let lines = self.run(&["diff-tree", "-r", "-M", "--numstat", from, to])?;
        let mut stats = Stats::default();
        for line in lines.lines() {
            // "-" for a binary file.
            let mut counts = line.split('\t').map(|n| n.parse::<usize>().unwrap_or(0));
            stats.files += 1;
            stats.added += counts.next().unwrap_or(0);
            stats.removed += counts.next().unwrap_or(0);
        }
        Ok(stats)
    }
}

/// What Git printed, or why it failed.
pub(crate) fn outcome(output: Output) -> io::Result<Vec<u8>> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(io::Error::other(if error.is_empty() {
        output.status.to_string()
    } else {
        error
    }))
}

/// A folder of its own that is removed again.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new() -> io::Result<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "redshift-index-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(OsStr::new(&name));
        let _ = std::fs::remove_dir_all(&path);
        make_folder(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Change;

    pub(crate) struct Fixture {
        _folder: Scratch,
        pub(crate) parent: PathBuf,
        pub(crate) repository: Repository,
    }

    /// A repository on `main` with `a.txt` in `sub`, opened at `sub`.
    pub(crate) fn fixture() -> Fixture {
        let folder = Scratch::new().unwrap();
        let root = folder.0.canonicalize().unwrap();
        let sub = root.join("shop/sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(root.join("shop/.gitignore"), "ignored\n").unwrap();
        let repository = Repository::new("git".into(), None, sub);
        for args in [
            &["init", "-q", "-b", "main", ".."][..],
            &["config", "user.name", "T"],
            &["config", "user.email", "t@example.com"],
            &["config", "commit.gpgsign", "false"],
            &["add", "--all", ".."],
            &["commit", "-q", "-m", "first"],
        ] {
            repository.run(args).unwrap();
        }
        Fixture {
            parent: root.join("worktrees"),
            _folder: folder,
            repository,
        }
    }

    #[test]
    fn files_are_those_git_does_not_ignore() {
        let Fixture { repository, .. } = &fixture();
        let write = |name: &str| std::fs::write(repository.folder.join(name), "x").unwrap();
        std::fs::create_dir(repository.folder.join("メモ")).unwrap();
        for name in ["ignored", "gone.txt", "メモ/plan one.md"] {
            write(name);
        }
        repository.run(&["add", "gone.txt"]).unwrap();
        std::fs::remove_file(repository.folder.join("gone.txt")).unwrap();
        let mut files = repository.files().unwrap();
        files.sort();
        assert_eq!(files, ["a.txt", "メモ/plan one.md"]);
    }

    #[test]
    fn a_worktree_has_a_branch_of_its_own() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "add-zip", &[]).unwrap();
        assert_eq!(made.branch, "add-zip");
        assert_eq!(made.folder, parent.join("add-zip/sub"), "same subfolder");
        assert!(made.folder.join("a.txt").is_file(), "checked out");
        assert_eq!(made.base_branch.as_deref(), Some("main"));
        let second = repository.add_worktree(parent, "add-zip", &[]).unwrap();
        assert_eq!(second.branch, "add-zip-2");
        assert_eq!(repository.branch().as_deref(), Some("main"));
    }

    fn made(worktree: &NewWorktree) -> Made {
        Made {
            branch: worktree.branch.clone(),
            base: worktree.base.clone(),
            base_branch: worktree.base_branch.clone(),
        }
    }

    fn only_made(worktree: &NewWorktree) -> Known {
        Known {
            made: Some(made(worktree)),
            pull: None,
        }
    }

    fn to(remote: &str, branch: &str) -> Destination {
        Destination::To {
            remote: remote.to_owned(),
            branch: branch.to_owned(),
        }
    }

    impl Repository {
        pub(crate) fn runs(&self, commands: &[&[&str]]) {
            for args in commands {
                self.run(args).unwrap();
            }
        }

        /// A worktree that begins at the current commit.
        pub(crate) fn add_worktree(
            &self,
            parent: &Path,
            name: &str,
            reserved: &[PathBuf],
        ) -> io::Result<NewWorktree> {
            self.add_worktree_at(&self.here()?, parent, name, reserved)
        }

        /// Pushes to where the current branch belongs.
        fn publish(&self) -> io::Result<()> {
            let branch = self.current_branch()?;
            match self.destination(&branch) {
                Destination::To {
                    remote,
                    branch: name,
                } => self.push(&branch, &remote, &name),
                other => Err(io::Error::other(format!("{other:?}"))),
            }
        }
    }

    impl Fixture {
        /// A bare repository beside this one.
        pub(crate) fn bare(&self, name: &str) -> String {
            let path = self.parent.with_file_name(name);
            let path = path.to_str().unwrap().to_owned();
            self.repository
                .run(&["init", "-q", "--bare", &path])
                .unwrap();
            path
        }

        pub(crate) fn with_origin() -> (Self, String) {
            let fixture = fixture();
            let origin = fixture.bare("o/shop.git");
            fixture
                .repository
                .run(&["remote", "add", "origin", &origin])
                .unwrap();
            fixture.repository.publish().unwrap();
            (fixture, origin)
        }
    }

    #[test]
    fn each_remote_has_its_address() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        let other = "git@github.com:o/r.git";
        repository.run(&["remote", "add", "other", other]).unwrap();
        assert_eq!(repository.addresses().unwrap(), [&*origin, other]);
    }

    #[test]
    fn a_branch_is_pushed_under_its_own_name() {
        let none = fixture().repository.publication(&Known::default()).unwrap();
        assert!(none.is_main && none.destination == Destination::Nowhere);

        let (fixture, _) = Fixture::with_origin();
        let made = fixture
            .repository
            .add_worktree(&fixture.parent, "work", &[])
            .unwrap();
        let there = fixture.repository.at(&made.folder);
        std::fs::write(made.folder.join("new.txt"), "x").unwrap();
        let state = || there.publication(&only_made(&made)).unwrap();
        assert_eq!((state().uncommitted, state().unpushed), (1, 0));
        there.runs(&[&["add", "."], &["commit", "-q", "-m", "second"]]);
        assert_eq!((state().uncommitted, state().unpushed), (0, 1));
        there.publish().unwrap();
        assert_eq!((state().ahead, state().unpushed), (1, 0));
        assert!(!state().is_main);
        let pushed = there.run(&["rev-parse", "origin/work", "HEAD"]).unwrap();
        let (remote, local) = pushed.split_once('\n').unwrap();
        assert_eq!(remote, local);
        assert_eq!(state().behind, 0);
        there.runs(&[
            &["reset", "-q", "--hard", "HEAD~"],
            &["commit", "-q", "--allow-empty", "-m", "other"],
        ]);
        assert_eq!((state().unpushed, state().behind), (1, 1));

        there
            .run(&["switch", "-q", "-c", "next", "origin/main"])
            .unwrap();
        assert_eq!(there.destination("next"), to("origin", "next"), "not main");
        there.run(&["switch", "-q", "--detach"]).unwrap();
        assert!(there.publication(&only_made(&made)).is_err(), "no branch");
    }

    #[test]
    fn a_commit_is_pushed_without_what_came_after_it() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        let begun = repository.head().unwrap();
        assert_eq!(repository.remote_head("origin", "main").unwrap(), begun);
        assert!(repository.remote_head("origin", "mai").is_err());
        let commit = |message: &str| {
            repository.runs(&[&["commit", "-q", "--allow-empty", "-m", message]]);
            repository.head().unwrap()
        };
        let (fix, later) = (commit("fix"), commit("later"));
        assert!(repository.is_after(&fix, &begun) && !repository.is_after(&fix, &later));
        assert!(!repository.is_after(&fix, &"0".repeat(40)), "not here");
        repository.push_commit(&fix, "origin", "main").unwrap();
        assert_eq!(repository.remote_head(&origin, "main").unwrap(), fix);
        assert!(repository.push_commit(&begun, "origin", "main").is_err());
        assert_eq!(repository.remote_head(&origin, "main").unwrap(), fix);
    }

    /// The settings are those that `gh pr checkout` leaves for a branch of a fork.
    #[test]
    fn a_pull_request_of_a_fork_is_pushed_to_the_fork() {
        let (fixture, origin) = Fixture::with_origin();
        let fork = fixture.bare("alice/shop.git");
        let made = fixture
            .repository
            .add_worktree(&fixture.parent, "work", &[])
            .unwrap();
        let there = fixture.repository.at(&made.folder);
        there.runs(&[
            &["switch", "-q", "-c", "alice/main"],
            &["commit", "-q", "--allow-empty", "-m", "theirs"],
            &["push", "-q", &fork, "HEAD:refs/heads/main"],
            &["config", "branch.alice/main.remote", &fork],
            &["config", "branch.alice/main.pushRemote", &fork],
            &["config", "branch.alice/main.merge", "refs/heads/main"],
        ]);
        let head = there.commit("HEAD").unwrap();
        there
            .run(&["commit", "-q", "--allow-empty", "-m", "mine"])
            .unwrap();
        let known = Known {
            pull: Some(PullBranch {
                branch: "alice/main".into(),
                base: "main".into(),
                head,
                repository: "O/shop".into(),
            }),
            ..only_made(&made)
        };
        let state = there.publication(&known).unwrap();
        assert_eq!(state.destination, to(&fork, "main"));
        assert_eq!((state.ahead, state.unpushed), (2, 1));
        assert!(!state.is_main);
        there.publish().unwrap();
        let heads = |remote: &str| there.run(&["ls-remote", "--heads", remote]).unwrap();
        assert!(
            heads(&fork).starts_with(&there.commit("HEAD").unwrap()),
            "the fork has it"
        );
        assert!(!heads(&origin).contains("alice"), "and only the fork");

        // Without the right to push, it follows the pull request itself.
        there.runs(&[
            &["config", "branch.alice/main.remote", "origin"],
            &["config", "branch.alice/main.pushRemote", "origin"],
            &["config", "branch.alice/main.merge", "refs/pull/7/head"],
        ]);
        assert!(there.publish().is_err(), "nowhere to push to");
        assert!(!heads(&origin).contains("alice"));
    }

    #[test]
    fn a_branch_that_follows_another_one_is_not_pushed() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        repository.runs(&[
            &["push", "-q", "origin", "main:fix", "main:alice"],
            &["remote", "add", "alice", &origin],
            &["fetch", "-q", "alice"],
            &["switch", "-q", "-c", "mine", "origin/fix"],
        ]);
        let unclear = |remote: &str, upstream: &str| Destination::Unclear {
            remote: remote.to_owned(),
            upstream: upstream.to_owned(),
        };
        assert_eq!(repository.destination("mine"), unclear("origin", "fix"));
        repository
            .run(&["switch", "-q", "-c", "alice/main", "alice/main"])
            .unwrap();
        assert_eq!(
            repository.destination("alice/main"),
            unclear("alice", "main")
        );
        repository
            .run(&["config", "branch.mine.pushRemote", "alice"])
            .unwrap();
        assert_eq!(
            repository.destination("mine"),
            to("alice", "mine"),
            "it only gets changes from the other one"
        );
    }

    #[test]
    fn a_branch_switched_to_is_judged_by_itself() {
        let (fixture, _) = Fixture::with_origin();
        let repository = &fixture.repository;
        // A pull request to `next`, which is ahead of `main`.
        repository.run(&["switch", "-q", "-c", "next"]).unwrap();
        std::fs::write(repository.folder.join("next.txt"), "n\n").unwrap();
        repository.runs(&[
            &["add", "."],
            &["commit", "-q", "-m", "next"],
            &["push", "-q", "origin", "next"],
            &["switch", "-q", "-c", "fix"],
        ]);
        std::fs::write(repository.folder.join("fix.txt"), "f\n").unwrap();
        repository.runs(&[
            &["add", "."],
            &["commit", "-q", "-m", "fix"],
            &["push", "-q", "-u", "origin", "fix"],
            &["switch", "-q", "main"],
            &["branch", "-q", "-D", "fix", "next"],
        ]);

        let worktree = repository
            .add_worktree(&fixture.parent, "work", &[])
            .unwrap();
        let there = repository.at(&worktree.folder);
        there
            .run(&["switch", "-q", "-c", "fix", "--track", "origin/fix"])
            .unwrap();
        let mut known = only_made(&worktree);
        let paths = |known: &Known| -> Vec<String> {
            let from = there.fork_tree(&there.start(known).unwrap()).unwrap();
            let files = there.diff(&from, &there.snapshot().unwrap()).unwrap();
            files.into_iter().map(|file| file.path).collect()
        };
        assert_eq!(paths(&known), ["sub/fix.txt", "sub/next.txt"], "since main");
        known.pull = Some(PullBranch {
            branch: "fix".into(),
            base: "next".into(),
            head: there.commit("HEAD").unwrap(),
            repository: "o/shop".into(),
        });
        assert_eq!(paths(&known), ["sub/fix.txt"], "only the pull request");
        let state = there.publication(&known).unwrap();
        assert_eq!((state.ahead, state.unpushed), (1, 0));

        let left = there.left(&made(&worktree)).unwrap();
        assert_eq!(left.branch.as_deref(), Some("fix"));
        repository
            .remove_worktree(&worktree.root, "work", &worktree.base, false)
            .unwrap();
        assert!(repository.commit("refs/heads/fix").is_ok(), "it stays");
        assert!(repository.commit("refs/heads/work").is_err(), "unused");
    }

    #[test]
    fn a_detached_worktree_takes_a_folder_and_no_branch() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let add = |reserved: &[PathBuf]| {
            let made = repository.add_detached_worktree(parent, "fix/keys", reserved);
            made.unwrap()
        };
        let first = add(&[]);
        assert_eq!(first.root, parent.join("fix-keys"));
        assert_eq!(first.folder, parent.join("fix-keys/sub"));
        assert!(first.folder.join("a.txt").is_file(), "checked out");
        assert_eq!(repository.at(&first.folder).branch(), None);
        assert_eq!(
            add(&[parent.join("fix-keys-2")]).root,
            parent.join("fix-keys-3")
        );
        assert_eq!(repository.branches().unwrap().local, ["main"]);
    }

    #[test]
    fn the_worktree_that_uses_a_branch_is_found() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "fix", &[]).unwrap();
        repository.run(&["branch", "free"]).unwrap();
        let on = |branch: &str| repository.worktree_on(branch).unwrap();
        let project = repository.folder.parent().unwrap().to_path_buf();
        assert_eq!(on("fix"), Some(made.root));
        assert_eq!(on("main"), Some(project));
        assert_eq!((on("free"), on("fi")), (None, None));
    }

    #[test]
    fn a_worktree_with_work_in_it_is_used() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let worktree = repository.add_worktree(parent, "work", &[]).unwrap();
        let there = repository.at(&worktree.folder);
        let is_unused = || there.is_unused(&made(&worktree)).unwrap();
        assert!(is_unused());
        std::fs::write(worktree.folder.join("new.txt"), "mine\n").unwrap();
        assert!(!is_unused(), "a new file");
        there.runs(&[&["add", "-A"], &["commit", "-q", "-m", "mine"]]);
        assert!(!is_unused(), "a commit on the branch");
        there.runs(&[&["switch", "-q", "--detach", &worktree.base]]);
        assert!(!is_unused(), "the commit is on the branch it left");
    }

    #[test]
    fn a_worktree_is_made_again_as_it_was() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "work", &[]).unwrap();
        let there = repository.at(&made.folder);
        let new = made.folder.join("new.txt");
        std::fs::write(&new, "mine\n").unwrap();
        there.runs(&[&["config", "status.showUntrackedFiles", "no"]]);
        assert!(repository.clear_worktree(&made.root, false).is_err());
        assert!(new.exists(), "a new file keeps it");
        there.runs(&[&["add", "-A"], &["commit", "-q", "-m", "mine"]]);
        let head = there.commit("HEAD").unwrap();
        let again = || {
            let branch = Gone {
                name: "work",
                head: None,
                is_deleted: false,
            };
            repository.restore_worktree(&made.root, &branch)
        };
        for _ in 0..2 {
            repository.clear_worktree(&made.root, false).unwrap();
            assert!(!made.root.exists());
            assert_eq!(repository.commit("refs/heads/work").unwrap(), head);
            assert_eq!(again().unwrap(), head);
            assert_eq!(std::fs::read_to_string(&new).unwrap(), "mine\n");
        }
        assert_eq!(there.branch().as_deref(), Some("work"));
    }

    #[test]
    fn changes_that_git_overlooks_keep_a_worktree() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "work", &[]).unwrap();
        let there = repository.at(&made.folder);
        let file = made.folder.join("a.txt");
        let known = Made {
            branch: made.branch.clone(),
            base: made.base.clone(),
            base_branch: None,
        };
        let count = || there.left(&known).unwrap().files;
        let clear = || repository.clear_worktree(&made.root, false);
        for (flag, back) in [
            ("--assume-unchanged", "--no-assume-unchanged"),
            ("--skip-worktree", "--no-skip-worktree"),
        ] {
            there.runs(&[&["update-index", flag, "a.txt"]]);
            assert_eq!(count(), 0, "{flag} alone is no change");
            std::fs::write(&file, "mine\n").unwrap();
            assert_eq!(there.uncommitted().unwrap(), 0, "{flag}: Git is silent");
            assert_eq!(count(), 1, "{flag}");
            assert!(!there.is_unused(&known).unwrap(), "{flag}");
            assert!(clear().is_err(), "{flag}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine\n");
            assert_eq!(there.uncommitted().unwrap(), 0, "{flag}: the index stays");
            there.runs(&[
                &["update-index", back, "a.txt"],
                &["checkout", "--", "a.txt"],
            ]);
        }
        there.runs(&[&["update-index", "--assume-unchanged", "a.txt"]]);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(count(), 1, "it was deleted");
        there.runs(&[
            &["update-index", "--no-assume-unchanged", "a.txt"],
            &["update-index", "--skip-worktree", "a.txt"],
        ]);
        assert_eq!(count(), 0, "a sparse checkout leaves it out");
        clear().unwrap();
        assert!(!made.root.exists());
    }

    #[test]
    fn a_removal_that_was_cut_off_is_put_right() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "work", &[]).unwrap();
        let there = repository.at(&made.folder);
        for name in ["one.txt", "two.txt"] {
            std::fs::write(made.folder.join(name), "mine\n").unwrap();
        }
        there.runs(&[&["add", "-A"], &["commit", "-q", "-m", "mine"]]);
        let again = || {
            let branch = Gone {
                name: "work",
                head: None,
                is_deleted: false,
            };
            repository.restore_worktree(&made.root, &branch)
        };
        std::fs::remove_file(made.folder.join("one.txt")).unwrap();
        std::fs::remove_file(made.root.join(".git")).unwrap();
        std::fs::write(made.folder.join("two.txt"), "later\n").unwrap();
        again().unwrap();
        let text = |name| std::fs::read_to_string(made.folder.join(name)).unwrap();
        assert_eq!(
            (&*text("one.txt"), &*text("two.txt")),
            ("mine\n", "later\n")
        );
        std::fs::remove_dir_all(&made.root).unwrap();
        again().unwrap();
        assert_eq!(text("two.txt"), "mine\n", "only Git still knew of it");
    }

    #[test]
    fn a_worktree_that_cannot_be_made_again_is_not() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "work", &[]).unwrap();
        let again = || {
            let branch = Gone {
                name: "work",
                head: None,
                is_deleted: false,
            };
            repository.restore_worktree(&made.root, &branch)
        };
        repository.clear_worktree(&made.root, false).unwrap();
        std::fs::create_dir_all(&made.root).unwrap();
        assert!(matches!(again(), Err(Unrestored::FolderTaken)));
        std::fs::remove_dir(&made.root).unwrap();
        let elsewhere = parent.join("elsewhere");
        let path = elsewhere.to_str().unwrap();
        repository.runs(&[&["worktree", "add", "-q", "--", path, "work"]]);
        assert!(matches!(again(), Err(Unrestored::Git(_))), "elsewhere");
        repository.clear_worktree(&elsewhere, false).unwrap();
        repository.runs(&[&["branch", "-D", "work"]]);
        assert!(matches!(again(), Err(Unrestored::NoBranch)));
        assert!(!made.root.exists());
    }

    #[test]
    fn a_branch_that_nothing_came_of_goes_and_is_made_again() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "work", &[]).unwrap();
        let there = repository.at(&made.folder);
        let unused = || repository.delete_unused_branch("work", &made.base).unwrap();
        let again = || {
            let branch = Gone {
                name: "work",
                head: Some(&made.base),
                is_deleted: true,
            };
            repository.restore_worktree(&made.root, &branch)
        };
        assert!(!unused(), "it is checked out");
        repository.clear_worktree(&made.root, false).unwrap();
        repository.runs(&[&["update-ref", "refs/remotes/fork/work", &made.base]]);
        assert!(!unused(), "it was pushed");
        repository.runs(&[&["update-ref", "-d", "refs/remotes/fork/work"]]);
        assert!(unused());
        let reserved = [made.root.clone()];
        let other = repository.add_worktree(parent, "work", &reserved).unwrap();
        assert_eq!(other.branch, "work-2", "the name is still its own");
        assert_eq!(again().unwrap(), made.base);
        assert_eq!(there.branch().as_deref(), Some("work"));
        there.runs(&[&["commit", "-q", "--allow-empty", "-m", "mine"]]);
        repository.clear_worktree(&made.root, false).unwrap();
        assert!(!unused(), "it has a commit");
        assert!(matches!(again(), Err(Unrestored::OtherBranch)));
        repository.runs(&[&["branch", "-q", "-D", "work"]]);
        let lost = Gone {
            name: "work",
            head: Some("0123456789012345678901234567890123456789"),
            is_deleted: true,
        };
        let lost = repository.restore_worktree(&made.root, &lost);
        assert!(matches!(lost, Err(Unrestored::NoBranch)));
        assert!(!made.root.exists());
    }

    #[test]
    fn commits_on_no_branch_are_told() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let worktree = repository.add_worktree(parent, "work", &[]).unwrap();
        let there = repository.at(&worktree.folder);
        there.runs(&[
            &["switch", "-q", "--detach"],
            &["commit", "-q", "--allow-empty", "-m", "loose"],
        ]);
        let left = there.left(&made(&worktree)).unwrap();
        assert_eq!((left.branch, left.loose), (None, 1));
    }

    #[test]
    fn commits_on_no_branch_keep_a_worktree_unless_discarded() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "work", &[]).unwrap();
        let there = repository.at(&made.folder);
        let remove =
            |discard| repository.remove_worktree(&made.root, &made.branch, &made.base, discard);
        there.runs(&[
            &["switch", "-q", "--detach"],
            &["commit", "-q", "--allow-empty", "-m", "loose"],
        ]);
        assert!(matches!(remove(false), Err(Unremoved::Loses)));
        assert!(matches!(
            repository.clear_worktree(&made.root, false),
            Err(Unremoved::Loses)
        ));
        assert!(made.root.exists());
        there.runs(&[&["branch", "-q", "saved"]]);
        remove(false).unwrap();
        assert!(!made.root.exists(), "the commit is on a branch by now");
        assert!(repository.commit("refs/heads/saved").is_ok());
    }

    #[test]
    fn uncommitted_changes_are_kept_unless_discarded() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "work", &[]).unwrap();
        let there = repository.at(&made.folder);
        let left = || there.left(&self::made(&made)).unwrap();
        assert_eq!(left(), Left::default());
        std::fs::write(made.folder.join("new.txt"), "x").unwrap();
        assert_eq!(left().files, 1);
        let remove =
            |discard| repository.remove_worktree(&made.root, &made.branch, &made.base, discard);
        assert!(remove(false).is_err(), "would lose new.txt");
        assert!(made.folder.join("new.txt").is_file(), "still there");
        remove(true).unwrap();
        assert!(!made.root.exists(), "gone");
        assert!(
            repository.commit("refs/heads/work").is_err(),
            "an unused branch goes too"
        );
    }

    #[test]
    fn a_branch_with_commits_stays() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "work", &[]).unwrap();
        let there = repository.at(&made.folder);
        std::fs::write(made.folder.join("a.txt"), "changed").unwrap();
        there.run(&["commit", "-q", "-a", "-m", "second"]).unwrap();
        let left = there.left(&self::made(&made)).unwrap();
        assert_eq!(left.branch.as_deref(), Some("work"), "one commit");
        repository
            .remove_worktree(&made.root, &made.branch, &made.base, false)
            .unwrap();
        assert!(repository.commit("refs/heads/work").is_ok(), "kept");
    }

    #[test]
    fn snapshots_see_new_files_and_leave_the_index_alone() {
        let Fixture { repository, .. } = &fixture();
        let before = repository.snapshot().unwrap();
        assert_eq!(before, repository.head_tree().unwrap());
        std::fs::write(repository.folder.join("a.txt"), "one\n2\n").unwrap();
        std::fs::write(repository.folder.join("b.txt"), "new\n").unwrap();
        std::fs::write(repository.folder.join("ignored"), "secret\n").unwrap();
        let after = repository.snapshot().unwrap();
        let files = repository.diff(&before, &after).unwrap();
        let seen: Vec<_> = files
            .iter()
            .map(|file| (file.path.as_str(), file.change, file.added, file.removed))
            .collect();
        assert_eq!(
            seen,
            [
                ("sub/a.txt", Change::Modified, 1, 1),
                ("sub/b.txt", Change::Added, 1, 0)
            ]
        );
        assert_eq!(
            repository.stats(&before, &after).unwrap(),
            Stats {
                files: 2,
                added: 2,
                removed: 1
            }
        );
        assert_eq!(
            repository
                .run(&["diff", "--cached", "--name-only"])
                .unwrap(),
            "",
            "nothing staged"
        );
    }

    #[test]
    fn a_branch_is_compared_with_where_it_left() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "work", &[]).unwrap();
        let there = repository.at(&made.folder);
        std::fs::write(repository.folder.join("main.txt"), "m").unwrap();
        repository.run(&["add", "--all"]).unwrap();
        repository.run(&["commit", "-q", "-m", "on main"]).unwrap();
        there.run(&["merge", "-q", "--ff-only", "main"]).unwrap();
        std::fs::write(made.folder.join("mine.txt"), "x").unwrap();
        let start = there.start(&only_made(&made)).unwrap();
        assert_eq!(start.name.as_deref(), Some("main"));
        let from = there.fork_tree(&start).unwrap();
        let files = there.diff(&from, &there.snapshot().unwrap()).unwrap();
        let paths: Vec<_> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["sub/mine.txt"], "not what came from main");
        assert_eq!(repository.start(&Known::default()), None, "is it itself");
    }

    #[test]
    fn a_folder_without_commits_still_has_changes() {
        let folder = Scratch::new().unwrap();
        let repository = Repository::new("git".into(), None, folder.0.clone());
        assert!(!repository.is_repository(), "only a folder");
        repository.run(&["init", "-q"]).unwrap();
        assert!(
            repository.is_repository() && !repository.has_commit(),
            "no commit"
        );
        std::fs::write(folder.0.join("a"), "x\n").unwrap();
        let from = repository.head_tree().unwrap();
        let files = repository.diff(&from, &repository.snapshot().unwrap());
        assert_eq!(files.unwrap().len(), 1);
    }
}
