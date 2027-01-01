// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Branches of a remote that new work begins at. What asks the remote is given out as a command, so
//! that the caller can give it up.

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::Command;

use crate::repository::Repository;

/// A branch at a remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteBranch {
    pub remote: String,
    pub name: String,
}

impl RemoteBranch {
    /// What is known of it here.
    fn reference(&self) -> String {
        format!("refs/remotes/{}/{}", self.remote, self.name)
    }
}

impl fmt::Display for RemoteBranch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.remote, self.name)
    }
}

/// What a new branch begins at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base {
    pub commit: String,
    /// The name of the branch whose commit it is.
    pub branch: Option<String>,
}

/// The branches that can be chosen, those with the newest commits first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Branches {
    pub local: Vec<String>,
    /// As they are known here, without those that are here under the same name.
    pub remote: Vec<RemoteBranch>,
}

impl Repository {
    pub fn branches(&self) -> io::Result<Branches> {
        let remotes = self.run(&["remote"])?;
        let all = self.run(&[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname) %(symref)",
            "refs/heads",
            "refs/remotes",
        ])?;
        let mut found = Branches::default();
        // A ref that names another one is no branch of its own, as `origin/HEAD`.
        for name in all.lines().filter_map(|line| line.strip_suffix(' ')) {
            if let Some(name) = name.strip_prefix("refs/heads/") {
                found.local.push(name.to_owned());
            } else if let Some(name) = name.strip_prefix("refs/remotes/") {
                let branch = remotes.lines().find_map(|remote| {
                    Some(RemoteBranch {
                        remote: remote.to_owned(),
                        name: name.strip_prefix(remote)?.strip_prefix('/')?.to_owned(),
                    })
                });
                found.remote.extend(branch);
            }
        }
        let local: HashSet<&String> = found.local.iter().collect();
        found.remote.retain(|branch| !local.contains(&branch.name));
        Ok(found)
    }

    /// The remote that work is merged into: the one `gh` was told of, as for a clone of a fork, or
    /// else the usual one.
    pub fn base_remote(&self) -> Option<String> {
        self.run(&["config", "--get-regexp", r"^remote\..*\.gh-resolved$"])
            .ok()
            .and_then(|lines| {
                lines.lines().find_map(|line| {
                    let (key, told) = line.rsplit_once(' ')?;
                    match told {
                        "base" => {
                            let name = key.strip_prefix("remote.")?.strip_suffix(".gh-resolved")?;
                            Some(name.to_owned())
                        }
                        repository => self.remote_of(repository),
                    }
                })
            })
            .or_else(|| self.usual_remote())
    }

    /// The main branch of `remote`, if Git was told of it, as by a clone.
    pub fn told_main(&self, remote: &str) -> Option<RemoteBranch> {
        let head = format!("refs/remotes/{remote}/HEAD");
        let reference = self.run(&["symbolic-ref", "--quiet", &head]).ok()?;
        let name = reference.strip_prefix(&format!("refs/remotes/{remote}/"))?;
        Some(RemoteBranch {
            remote: remote.to_owned(),
            name: name.to_owned(),
        })
    }

    /// The main branch of `remote`, as far as it is known here.
    pub fn known_main(&self, remote: &str) -> Option<RemoteBranch> {
        self.told_main(remote).or_else(|| self.likely_main(remote))
    }

    /// A branch of `remote` known here that has the name of a main branch.
    fn likely_main(&self, remote: &str) -> Option<RemoteBranch> {
        ["main", "master"]
            .map(|name| RemoteBranch {
                remote: remote.to_owned(),
                name: name.to_owned(),
            })
            .into_iter()
            .find(|branch| self.commit(&branch.reference()).is_ok())
    }

    /// Asks `remote` which its main branch is; [`main_in`] reads the answer.
    pub fn ask_main(&self, remote: &str) -> Command {
        let mut command = self.unattended();
        command.args(["ls-remote", "--symref", "--", remote, "HEAD"]);
        command
    }

    /// Brings what is known here of `branch` up to date, and nothing else.
    pub fn fetch(&self, branch: &RemoteBranch) -> Command {
        let mut command = self.unattended();
        command.args([
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-prune",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            "--no-auto-maintenance",
            "--",
            &branch.remote,
            &format!("+refs/heads/{}:{}", branch.name, branch.reference()),
        ]);
        command
    }

    /// Brings the files here that `base` has and the current commit has not, for a clone that gets
    /// files only when they are needed. `None` for any other one.
    pub fn fetch_files(&self, base: &Base) -> Option<Command> {
        self.run(&["config", "--get-regexp", r"^remote\..*\.promisor$"])
            .ok()?;
        let mut command = self.unattended();
        // To count lines, Git gets all the files that it lacks at once.
        command.args([
            "diff",
            "--shortstat",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "HEAD",
            &base.commit,
            "--",
        ]);
        Some(command)
    }

    /// The commit that `branch` had when it was last heard of.
    pub fn base_at(&self, branch: &RemoteBranch) -> io::Result<Base> {
        Ok(Base {
            commit: self.commit(&branch.reference())?,
            branch: Some(branch.name.clone()),
        })
    }

    /// The commit that the branch `name` of this repository has.
    pub fn base_here(&self, name: &str) -> io::Result<Base> {
        Ok(Base {
            commit: self.commit(&format!("refs/heads/{name}"))?,
            branch: Some(name.to_owned()),
        })
    }

    /// The commit that is checked out.
    pub fn here(&self) -> io::Result<Base> {
        Ok(Base {
            commit: self.commit("HEAD")?,
            branch: self.branch(),
        })
    }

    /// The folder that all worktrees of the repository keep their branches in.
    pub fn shared_dir(&self) -> io::Result<PathBuf> {
        self.run(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .map(PathBuf::from)
    }

    /// Whether the folder this was opened at is in `base` too.
    pub fn has_folder(&self, base: &Base) -> io::Result<bool> {
        let folder = self.run(&["rev-parse", "--show-prefix"])?;
        let folder = folder.trim_end_matches('/');
        Ok(folder.is_empty()
            || self
                .run(&["cat-file", "-e", &format!("{}:{folder}", base.commit)])
                .is_ok())
    }

    /// Commits that the branch here with the name of `base` has and `base` has not.
    pub fn count_left_out(&self, base: &Base) -> usize {
        let Some(name) = &base.branch else {
            return 0;
        };
        self.count(&[&format!("refs/heads/{name}"), "--not", &base.commit])
            .unwrap_or_default()
    }

    /// Git for what may need an account. It fails where it would ask the user.
    fn unattended(&self) -> Command {
        let mut command = self.command();
        command
            .env("GIT_ASKPASS", "false")
            .env("GCM_INTERACTIVE", "never")
            // SSH asks this instead of the terminal.
            .env("SSH_ASKPASS", "false")
            .env("SSH_ASKPASS_REQUIRE", "force");
        command
    }
}

/// The main branch in the answer to [`Repository::ask_main`]. An empty repository has none.
pub fn main_in(answer: &str, remote: &str) -> Option<RemoteBranch> {
    let name = answer.lines().find_map(|line| {
        line.strip_prefix("ref: refs/heads/")?
            .strip_suffix("\tHEAD")
    })?;
    Some(RemoteBranch {
        remote: remote.to_owned(),
        name: name.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::tests::Fixture;
    use crate::repository::{Known, Made};

    fn main_of(remote: &str) -> RemoteBranch {
        RemoteBranch {
            remote: remote.to_owned(),
            name: "main".to_owned(),
        }
    }

    fn succeeds(mut command: Command) -> bool {
        command.output().unwrap().status.success()
    }

    /// Someone else's commit on the main branch at `origin`.
    fn others_commit(repository: &Repository, origin: &str) -> String {
        let commit = repository
            .run(&["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "theirs"])
            .unwrap();
        repository
            .run(&["push", "-q", origin, &format!("{commit}:refs/heads/main")])
            .unwrap();
        commit
    }

    #[test]
    fn a_fetch_changes_only_what_is_known_of_the_branch() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        repository.runs(&[
            &["push", "-q", "origin", "main:gone"],
            &["fetch", "-q", "origin"],
            &["--git-dir", &origin, "update-ref", "-d", "refs/heads/gone"],
            &["config", "fetch.prune", "true"],
        ]);
        let theirs = others_commit(repository, &origin);
        repository
            .run(&["push", "-q", &origin, &format!("{theirs}:refs/tags/v1")])
            .unwrap();
        std::fs::write(repository.folder.join("a.txt"), "mine\n").unwrap();
        let fetch_head = repository.own_dir().unwrap().join("FETCH_HEAD");
        let refs = || {
            let all = repository
                .run(&["for-each-ref", "--format=%(refname) %(objectname)"])
                .unwrap();
            let mut all: Vec<String> = all.lines().map(str::to_owned).collect();
            all.retain(|line| !line.starts_with("refs/remotes/origin/main "));
            all
        };
        let state = || {
            let status = repository.run(&["status", "--porcelain"]).unwrap();
            (refs(), std::fs::read(&fetch_head).ok(), status)
        };
        let before = state();
        assert!(before.0.iter().any(|line| line.contains("/gone ")));
        assert!(succeeds(repository.fetch(&main_of("origin"))));
        assert_eq!(state(), before);
        let base = repository.base_at(&main_of("origin")).unwrap();
        assert_eq!(base.commit, theirs);
        assert_eq!(base.branch.as_deref(), Some("main"));
        let mut missing = main_of("origin");
        missing.name = "gone".to_owned();
        assert!(!succeeds(repository.fetch(&missing)));
    }

    #[test]
    fn the_usual_address_is_that_of_origin_or_the_only_one() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        let run = |args: &[&str]| repository.run(args).unwrap();
        run(&["remote", "add", "other", "git@example.com:o/r"]);
        assert_eq!(repository.usual_address(), Some(origin));
        run(&["remote", "remove", "origin"]);
        let other = Some("git@example.com:o/r".to_owned());
        assert_eq!(repository.usual_address(), other);
        run(&["remote", "remove", "other"]);
        assert_eq!(repository.usual_address(), None);
    }

    #[test]
    fn new_work_is_compared_with_the_main_branch_at_the_remote() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        others_commit(repository, &origin);
        assert!(succeeds(repository.fetch(&main_of("origin"))));
        repository
            .run(&["commit", "-q", "--allow-empty", "-m", "not pushed"])
            .unwrap();
        let base = repository.base_at(&main_of("origin")).unwrap();
        assert_eq!(repository.count_left_out(&base), 1);
        let made = repository
            .add_worktree_at(&base, &fixture.parent, "work", &[])
            .unwrap();
        assert_eq!(made.base, base.commit);
        let there = repository.at(&made.folder);
        assert_eq!(there.head().unwrap(), base.commit);
        assert!(there.config("branch.work.merge").is_none());
        let known = Known {
            made: Some(Made {
                branch: made.branch.clone(),
                base: made.base.clone(),
                base_branch: made.base_branch.clone(),
            }),
            pull: None,
        };
        let state = || {
            let state = there.publication(&known).unwrap();
            (state.ahead, state.unpushed)
        };
        assert_eq!(state(), (0, 0));
        there
            .run(&["commit", "-q", "--allow-empty", "-m", "mine"])
            .unwrap();
        assert_eq!(state(), (1, 1));
        // The agent brings in what others did meanwhile.
        let next = there
            .run(&[
                "commit-tree",
                "HEAD^{tree}",
                "-p",
                &base.commit,
                "-m",
                "next",
            ])
            .unwrap();
        there.runs(&[
            &["push", "-q", "origin", &format!("{next}:refs/heads/main")],
            &["merge", "-q", "--no-edit", &next],
        ]);
        assert!(succeeds(repository.fetch(&main_of("origin"))));
        assert_eq!(state(), (2, 2), "the commit and the merge");
    }

    #[test]
    fn the_main_branch_is_the_one_of_the_remote() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        assert_eq!(repository.base_remote().as_deref(), Some("origin"));
        assert_eq!(repository.told_main("origin"), None);
        repository.run(&["fetch", "-q", "origin"]).unwrap();
        assert_eq!(repository.likely_main("origin"), Some(main_of("origin")));
        let answer = repository.ask_main("origin").output().unwrap().stdout;
        let answer = String::from_utf8(answer).unwrap();
        assert_eq!(main_in(&answer, "origin"), Some(main_of("origin")));
        assert_eq!(main_in("", "origin"), None, "it is empty");
        repository.runs(&[
            &["update-ref", "refs/remotes/origin/release/2", "HEAD"],
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/release/2",
            ],
            // As `gh repo clone` leaves a fork.
            &["remote", "add", "upstream", &origin],
            &["config", "remote.upstream.gh-resolved", "base"],
        ]);
        let told = repository.told_main("origin").unwrap();
        assert_eq!(told.to_string(), "origin/release/2");
        assert_eq!(repository.base_remote().as_deref(), Some("upstream"));
        let resolve = |to| {
            let key = "remote.upstream.gh-resolved";
            repository.run(&["config", key, to]).unwrap();
            repository.base_remote().unwrap()
        };
        let address = "git@github.com:Them/shop.git";
        repository.run(&["remote", "add", "them", address]).unwrap();
        assert_eq!(resolve("them/shop"), "them");
        assert_eq!(resolve("nobody/shop"), "origin", "it is no remote");
    }

    #[test]
    fn ssh_asks_nobody() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        let theirs = others_commit(repository, &origin);
        let address = format!("host:{origin}");
        repository
            .run(&["remote", "set-url", "origin", &address])
            .unwrap();
        let folder = fixture.parent.with_file_name("ssh");
        std::fs::create_dir(&folder).unwrap();
        let fetch = |name: &str, script: &str| {
            let path = folder.join(name);
            std::fs::write(&path, script).unwrap();
            let mut command = repository.fetch(&main_of("origin"));
            command
                .env("GIT_SSH_COMMAND", format!("sh '{}'", path.display()))
                .env("GIT_SSH_VARIANT", "ssh");
            succeeds(command)
        };
        // As `ssh` does for a passphrase or an unknown host.
        let asks = r#"
            test "$SSH_ASKPASS_REQUIRE" = force || exit 0
            "$SSH_ASKPASS" 'Passphrase:' && exit 0
            echo refused > "$0.log"
            exit 255
        "#;
        assert!(!fetch("asks", asks));
        assert!(folder.join("asks.log").exists(), "the answer was no");
        let known = r#"
            for command; do :; done
            eval "git ${command#git-}"
        "#;
        assert!(fetch("known", known));
        let base = repository.base_at(&main_of("origin")).unwrap();
        assert_eq!(base.commit, theirs);
    }

    #[test]
    fn a_worktree_begins_at_the_commit_that_was_read() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        repository.run(&["fetch", "-q", "origin"]).unwrap();
        let base = repository.base_at(&main_of("origin")).unwrap();
        let theirs = others_commit(repository, &origin);
        assert!(succeeds(repository.fetch(&main_of("origin"))));
        assert_ne!(base.commit, theirs);
        let made = repository
            .add_worktree_at(&base, &fixture.parent, "work", &[])
            .unwrap();
        assert_eq!(made.base, base.commit);
        assert_eq!(repository.at(&made.folder).head().unwrap(), base.commit);
    }

    #[test]
    fn a_clone_with_little_history_stays_so() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        for number in 0..5 {
            let message = number.to_string();
            repository
                .run(&["commit", "-q", "--allow-empty", "-m", &message])
                .unwrap();
        }
        repository.run(&["push", "-q", "origin", "main"]).unwrap();
        let path = fixture.parent.with_file_name("little");
        let address = format!("file://{origin}");
        repository
            .run(&["clone", "-q", "--depth=2", &address, path.to_str().unwrap()])
            .unwrap();
        let little = repository.at(&path);
        let count = || little.count(&["refs/remotes/origin/main"]).unwrap();
        assert_eq!(count(), 2);
        others_commit(repository, &origin);
        assert!(succeeds(little.fetch(&main_of("origin"))));
        assert_eq!(count(), 3);
    }

    #[test]
    fn a_partial_clone_gets_the_files_it_lacks_at_once() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        assert!(
            repository
                .fetch_files(&repository.here().unwrap())
                .is_none()
        );
        repository.runs(&[
            &[
                "--git-dir",
                &origin,
                "config",
                "uploadpack.allowFilter",
                "true",
            ],
            &[
                "--git-dir",
                &origin,
                "config",
                "uploadpack.allowAnySHA1InWant",
                "true",
            ],
        ]);
        let path = fixture.parent.with_file_name("partial");
        let (address, folder) = (format!("file://{origin}"), path.to_str().unwrap());
        repository
            .run(&["clone", "-q", "--filter=blob:none", &address, folder])
            .unwrap();
        std::fs::write(repository.folder.join("new.txt"), "new\n").unwrap();
        repository.runs(&[
            &["add", "new.txt"],
            &["commit", "-q", "-m", "a file"],
            &["push", "-q", "origin", "main"],
        ]);
        let partial = repository.at(&path);
        assert!(succeeds(partial.fetch(&main_of("origin"))));
        let base = partial.base_at(&main_of("origin")).unwrap();
        assert!(succeeds(partial.fetch_files(&base).unwrap()));
        std::fs::rename(&origin, fixture.parent.with_file_name("away")).unwrap();
        let made = partial
            .add_worktree_at(&base, &fixture.parent, "work", &[])
            .unwrap();
        assert!(made.root.join("sub/new.txt").exists());
    }

    #[test]
    fn a_folder_may_not_be_in_the_other_commit() {
        let (fixture, _) = Fixture::with_origin();
        let repository = &fixture.repository;
        let empty = repository
            .run(&["hash-object", "-w", "-t", "tree", "--stdin"])
            .unwrap();
        let base = |commit: String| Base {
            commit,
            branch: None,
        };
        let without = repository
            .run(&["commit-tree", &empty, "-m", "nothing"])
            .unwrap();
        let has = |commit| repository.has_folder(&base(commit)).unwrap();
        assert!(!has(without));
        assert!(has(repository.head().unwrap()));
    }

    #[test]
    fn branches_are_told_with_the_newest_first() {
        let (fixture, origin) = Fixture::with_origin();
        let repository = &fixture.repository;
        assert_eq!(repository.branches().unwrap().local, ["main"]);
        let commit = |day: u32, branch: &str| {
            let date = format!("2030-01-{day:02}T00:00:00Z");
            let mut command = repository.command();
            command.env("GIT_COMMITTER_DATE", date);
            command.args(["commit", "-q", "--allow-empty", "-m", branch]);
            assert!(command.status().unwrap().success());
        };
        for (day, branch) in [(3, "a/b"), (5, "both"), (4, "theirs/x")] {
            repository.run(&["switch", "-q", "-c", branch]).unwrap();
            commit(day, branch);
        }
        repository.runs(&[
            &["push", "-q", "origin", "both", "theirs/x"],
            &["switch", "-q", "main"],
            &["branch", "-q", "-D", "theirs/x"],
            &["remote", "add", "their/fork", &origin],
            &["update-ref", "refs/remotes/their/fork/y", "a/b"],
            &["remote", "set-head", "origin", "main"],
        ]);
        let found = repository.branches().unwrap();
        assert_eq!(found.local, ["both", "a/b", "main"]);
        let remote: Vec<_> = found
            .remote
            .iter()
            .map(|b| (&*b.remote, &*b.name))
            .collect();
        assert_eq!(remote, [("origin", "theirs/x"), ("their/fork", "y")]);
    }
}
