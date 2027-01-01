// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Branches of pull requests: which are here, where they come from and where a push of one goes.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

use crate::Repository;

/// A branch that is checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub root: PathBuf,
    pub branch: String,
    pub source: Option<Source>,
}

/// What a branch gets new commits from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub address: String,
    /// As in `refs/heads/main`.
    pub reference: String,
}

/// The number in `refs/pull/12/head`, which GitHub has for each pull request and takes no push to.
pub(crate) fn number_in(reference: &str) -> Option<u32> {
    let number = reference.strip_prefix("refs/pull/")?;
    number.strip_suffix("/head")?.parse().ok()
}

impl Repository {
    /// The branches that are checked out in the folder of the repository and its worktrees.
    pub fn open_branches(&self) -> io::Result<Vec<Open>> {
        let sources = self.sources();
        let mut root = None;
        let mut open = Vec::new();
        for line in self.worktrees()? {
            if let Some(path) = line.strip_prefix("worktree ") {
                root = Some(PathBuf::from(path));
            } else if let Some(branch) = line.strip_prefix("branch refs/heads/")
                && let Some(root) = root.take()
            {
                open.push(Open {
                    root,
                    branch: branch.to_owned(),
                    source: sources.get(branch).cloned(),
                });
            }
        }
        Ok(open)
    }

    /// The first of `names` that a branch can be made with, or whose branch here has a source that
    /// `is_same` accepts, and whether that branch is here.
    pub fn branch_for(
        &self,
        names: impl IntoIterator<Item = String>,
        is_same: impl Fn(&Source) -> bool,
    ) -> io::Result<Option<(String, bool)>> {
        let here = self.run(&["for-each-ref", "--format=%(refname:lstrip=2)", "refs/heads"])?;
        let here: Vec<&str> = here.lines().collect();
        let sources = self.sources();
        Ok(names.into_iter().find_map(|name| {
            if here.contains(&&*name) {
                let is_it = sources.get(&name).is_some_and(&is_same);
                return is_it.then_some((name, true));
            }
            let is_free = !here.iter().any(|other| is_in_way(other, &name));
            is_free.then_some((name, false))
        }))
    }

    fn sources(&self) -> HashMap<String, Source> {
        let wanted = r"^(branch|remote)\..*\.(remote|merge|url)$";
        let told = self
            .run(&["config", "--null", "--get-regexp", wanted])
            .unwrap_or_default();
        let told: HashMap<&str, &str> = (told.split('\0'))
            .filter_map(|entry| entry.split_once('\n'))
            .collect();
        let branches = told.iter().filter_map(|(key, remote)| {
            let name = key.strip_prefix("branch.")?.strip_suffix(".remote")?;
            let reference = *told.get(&*format!("branch.{name}.merge"))?;
            let address = told.get(&*format!("remote.{remote}.url")).unwrap_or(remote);
            let source = Source {
                address: (*address).to_owned(),
                reference: reference.to_owned(),
            };
            Some((name.to_owned(), source))
        });
        branches.collect()
    }

    /// Sets where `branch` gets new commits from, and that a push goes nowhere else.
    pub fn set_source(&self, branch: &str, source: &Source) -> io::Result<()> {
        for (name, value) in [
            ("remote", &source.address),
            ("pushRemote", &source.address),
            ("merge", &source.reference),
        ] {
            let key = format!("branch.{branch}.{name}");
            self.run(&["config", "--replace-all", &key, value])?;
        }
        Ok(())
    }

    /// The address of `wanted` (`owner/name`): that of its remote, or else one like that of
    /// `known`, another repository at the same place, without a name and password for that.
    pub fn address_of(&self, wanted: &str, known: &str) -> Option<String> {
        let address = |repository: &str| {
            let remote = self.remote_of(repository)?;
            self.config(&format!("remote.{remote}.url"))
        };
        address(wanted).or_else(|| {
            let like = address(known)?;
            let like = like.trim_end_matches('/');
            let (before, end) = match like.strip_suffix(".git") {
                Some(before) => (before, ".git"),
                None => (like, ""),
            };
            let before = without_password(before.get(..before.len().checked_sub(known.len())?)?);
            Some(format!("{before}{wanted}{end}"))
        })
    }

    /// Removes a branch that is checked out nowhere.
    pub fn drop_branch(&self, name: &str) -> io::Result<()> {
        self.run(&["branch", "--quiet", "-D", "--", name]).map(drop)
    }

    /// Settings with which Git runs nothing that could be in the files it checks out: no hooks, no
    /// watcher, no submodules and no filters. Only the filter of Git LFS stays, which is a program
    /// of the user's: without it the files would be missing.
    pub fn inert(&self) -> Vec<(String, String)> {
        let mut settings = vec![
            ("core.hooksPath".to_owned(), "/dev/null".to_owned()),
            ("core.fsmonitor".to_owned(), "false".to_owned()),
            ("submodule.recurse".to_owned(), "false".to_owned()),
        ];
        let wanted = r"^filter\..*\.(smudge|process)$";
        let told = self
            .run(&["config", "--null", "--get-regexp", wanted])
            .unwrap_or_default();
        for (key, program) in told.split('\0').filter_map(|entry| entry.split_once('\n')) {
            let Some((driver, _)) = key.rsplit_once('.') else {
                continue;
            };
            if driver == "filter.lfs" && is_lfs(program) {
                continue;
            }
            settings.push((key.to_owned(), String::new()));
            settings.push((format!("{driver}.required"), "false".to_owned()));
        }
        settings
    }
}

/// SSH needs the name, as in `git@github.com:`, and has no password in its short form.
fn without_password(address: &str) -> String {
    let Some((scheme, rest)) = address.split_once("://") else {
        return address.to_owned();
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let Some((user, host)) = host.rsplit_once('@') else {
        return address.to_owned();
    };
    let user = match user.split(':').next() {
        Some(name) if scheme == "ssh" => format!("{name}@"),
        _ => String::new(),
    };
    format!("{scheme}://{user}{host}/{path}")
}

fn is_lfs(program: &str) -> bool {
    let mut words = program.split_whitespace();
    match words.next() {
        Some("git-lfs") => true,
        Some("git") => words.next() == Some("lfs"),
        _ => false,
    }
}

/// Git keeps a branch as a file, so none can be called as the folder of another one. The disk may
/// not tell capital letters apart.
fn is_in_way(here: &str, name: &str) -> bool {
    let (here, name) = (here.to_lowercase(), name.to_lowercase());
    let is_under = |one: &str, other: &str| {
        one.strip_prefix(other)
            .is_some_and(|rest| rest.starts_with('/'))
    };
    here == name || is_under(&here, &name) || is_under(&name, &here)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Destination;
    use crate::repository::tests::{Fixture, fixture};

    fn source(address: &str, reference: &str) -> Source {
        Source {
            address: address.to_owned(),
            reference: reference.to_owned(),
        }
    }

    #[test]
    fn a_name_is_taken_unless_it_is_free_or_of_the_same_source() {
        let fixture = fixture();
        let repository = &fixture.repository;
        let pull = source("git@github.com:guest/shop.git", "refs/heads/keys");
        let choose = |names: &[&str]| {
            let names = names.iter().map(|name| (*name).to_owned());
            let found = repository.branch_for(names, |found| *found == pull);
            found.unwrap()
        };
        let free = |name: &str| Some((name.to_owned(), false));
        assert_eq!(choose(&["pr-12/keys"]), free("pr-12/keys"));
        repository.run(&["branch", "PR-12"]).unwrap();
        assert_eq!(choose(&["pr-12/keys", "pr-12-keys"]), free("pr-12-keys"));
        repository.run(&["branch", "pr-7/keys"]).unwrap();
        assert_eq!(choose(&["pr-7/keys"]), None, "it may be anything");
        assert_eq!(choose(&["pr-7"]), None, "it is a folder");
        repository.set_source("pr-7/keys", &pull).unwrap();
        assert_eq!(choose(&["pr-7/keys"]), Some(("pr-7/keys".into(), true)));
    }

    #[test]
    fn what_is_open_is_told_with_its_source() {
        let fixture = fixture();
        let repository = &fixture.repository;
        let address = "git@github.com:guest/shop.git";
        repository
            .run(&["remote", "add", "guest", address])
            .unwrap();
        let made = repository
            .add_worktree(&fixture.parent, "keys", &[])
            .unwrap();
        for (key, value) in [("remote", "guest"), ("merge", "refs/heads/keys")] {
            let key = format!("branch.keys.{key}");
            repository.run(&["config", &key, value]).unwrap();
        }
        let open = repository.open_branches().unwrap();
        let main = (&*open[0].branch, &open[0].source);
        assert_eq!(main, ("main", &None));
        assert_eq!(
            open[1],
            Open {
                root: made.root,
                branch: "keys".into(),
                source: Some(source(address, "refs/heads/keys")),
            }
        );
    }

    #[test]
    fn a_push_goes_only_to_the_source() {
        let fixture = fixture();
        let repository = &fixture.repository;
        let fork = "git@github.com:guest/shop.git";
        for args in [
            &["remote", "add", "origin", "git@github.com:o/shop.git"][..],
            &["remote", "add", "guest", fork],
            &["config", "remote.pushDefault", "origin"],
        ] {
            repository.run(args).unwrap();
        }
        let set = |address: &str, reference: &str| {
            let source = source(address, reference);
            repository.set_source("pr-12/keys", &source).unwrap();
            repository.destination("pr-12/keys")
        };
        let to = Destination::To {
            remote: fork.into(),
            branch: "keys".into(),
        };
        assert_eq!(set(fork, "refs/heads/keys"), to);
        let none = Destination::Closed {
            remote: "origin".into(),
            pull: 12,
        };
        assert_eq!(set("origin", "refs/pull/12/head"), none);
    }

    #[test]
    fn the_command_that_an_agent_is_given_pushes_only_to_the_source() {
        let (fixture, origin) = Fixture::with_origin();
        let fork = fixture.bare("guest/shop.git");
        let repository = &fixture.repository;
        let name = "refs/heads/a$(x)";
        for args in [
            &["config", "remote.pushDefault", "origin"][..],
            &["switch", "-q", "-c", "pr-12/a--x-"],
            &["commit", "-q", "--allow-empty", "-m", "more"],
        ] {
            repository.run(args).unwrap();
        }
        let heads = |at: &str| repository.run(&["ls-remote", at]).unwrap();
        let before = heads(&origin);
        repository
            .set_source("pr-12/a--x-", &source(&fork, name))
            .unwrap();
        assert!(repository.run(&["push"]).is_err(), "the names differ");
        repository
            .run(&["-c", "push.default=upstream", "push", "-q"])
            .unwrap();
        let head = repository.head().unwrap();
        assert_eq!(heads(&fork), format!("{head}\t{name}"));
        assert_eq!(heads(&origin), before);
    }

    #[test]
    fn a_fork_has_an_address_like_that_of_the_repository() {
        let fixture = fixture();
        let repository = &fixture.repository;
        let address = || repository.address_of("guest/store", "O/shop");
        assert_eq!(address(), None);
        for (known, wanted) in [
            (
                "git@github.com:o/shop.git",
                "git@github.com:guest/store.git",
            ),
            (
                "https://github.com/o/shop/",
                "https://github.com/guest/store",
            ),
            (
                "https://me:secret@github.com/o/shop.git",
                "https://github.com/guest/store.git",
            ),
            (
                "https://secret@github.com/o/shop",
                "https://github.com/guest/store",
            ),
            (
                "ssh://git:secret@ssh.github.com:443/o/shop.git",
                "ssh://git@ssh.github.com:443/guest/store.git",
            ),
        ] {
            let _ = repository.run(&["remote", "remove", "origin"]);
            repository.run(&["remote", "add", "origin", known]).unwrap();
            assert_eq!(address().as_deref(), Some(wanted));
        }
        let own = "work:guest/store.git";
        repository.run(&["remote", "add", "mine", own]).unwrap();
        assert_eq!(address().as_deref(), Some(own));
    }

    #[test]
    fn only_the_filter_of_lfs_stays() {
        let fixture = fixture();
        let repository = &fixture.repository;
        for (key, value) in [
            ("filter.lfs.smudge", "git-lfs smudge -- %f"),
            ("filter.lfs.process", "./tools/lfs"),
            ("filter.lock.smudge", "tools/unlock"),
        ] {
            repository.run(&["config", key, value]).unwrap();
        }
        let settings = repository.inert();
        let value = |key: &str| {
            let found = settings.iter().find(|(name, _)| name == key);
            found.map(|(_, value)| &**value)
        };
        assert_eq!(value("filter.lock.smudge"), Some(""));
        assert_eq!(value("filter.lock.required"), Some("false"));
        assert_eq!(value("filter.lfs.process"), Some(""));
        assert_eq!(value("filter.lfs.smudge"), None);
        assert_eq!(value("core.hooksPath"), Some("/dev/null"));
    }
}
