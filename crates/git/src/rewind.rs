// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Taking a folder back to an earlier moment: its files, its index and its branch.
//!
//! What has to outlive `git gc` is kept by references below `refs/redshift/<owner>/`, which no
//! list of branches shows and no ordinary push or fetch takes along.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::Output;

use redshift_os::files::{bytes_of, into_path, path_of};

use crate::Change;
use crate::repository::{Destination, Repository, Scratch, feed, outcome};

/// Has the files that say what Git ignores in a folder.
const IGNORE_FILE: &str = ".gitignore";
/// Where a tree of rules has those files, and what else is ignored.
const RULE_FILES: &str = "files";
const RULE_EXCLUDES: &str = "exclude";
/// Where it has files that are to be left alone whatever the rules say.
const RULE_LEFT: &str = "left";
const REFERENCES: &str = "refs/redshift";
/// Times that another writer may come first.
const MAX_ATTEMPTS: usize = 5;
/// What Git is told for every command that changes something: no hooks of the user's, and no
/// submodules.
const ALONE: [&str; 4] = [
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "submodule.recurse=false",
];
/// The mode of a submodule, or of a repository in the repository.
const LINK: &[u8] = b"160000";
/// In a worktree's own Git folder while something waits to be finished.
const ONGOING: [&str; 7] = [
    "MERGE_HEAD",
    "rebase-merge",
    "rebase-apply",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "BISECT_LOG",
    "sequencer",
];

/// All that Git knows of a folder at one time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moment {
    /// The commit that is checked out.
    pub head: String,
    pub branch: Option<String>,
    /// The tree of the index.
    pub index: String,
    /// The tree of the files, with new ones and without ignored ones.
    pub tree: String,
    /// A tree with all that said what Git ignores, also what is not in the repository.
    pub rules: String,
}

/// A file that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Altered {
    /// From the repository's top folder.
    pub path: PathBuf,
    pub change: Change,
}

/// Whether others may have the commits that would go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pushed {
    No,
    Yes,
    /// The remote did not answer, or it is not clear which branch there is meant.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    /// Commits that the earlier moment does not have.
    pub commits: usize,
    pub pushed: Pushed,
}

/// What going to a moment would mean.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    /// `None` when that cannot be recorded, as while files have conflicts.
    pub now: Option<Moment>,
    /// A merge, a rebase or the like waits to be finished.
    pub ongoing: bool,
    /// Not all files of the repository are in the folder.
    pub sparse: bool,
    /// What the files become, compared with now.
    pub changed: Vec<Altered>,
    /// Files that Git ignored then and does not ignore now. They are left alone.
    pub kept: Vec<PathBuf>,
    /// `now` without those, so that coming back leaves them alone too.
    pub saved: Option<Moment>,
    /// A submodule that differs.
    pub submodule: Option<PathBuf>,
    /// A file that Git ignores where one would be written.
    pub in_the_way: Option<PathBuf>,
    /// The branch is at another commit.
    pub moved: Option<Moved>,
}

/// How far a folder is taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// With the branch and the index.
    Branch,
    /// The branch stays, so the difference is there as changes that are not committed.
    Files,
}

#[derive(Debug)]
pub struct Failure {
    pub error: io::Error,
    /// All is as it was before.
    pub restored: bool,
}

struct Entry {
    path: PathBuf,
    change: Change,
    is_link: bool,
}

impl Repository {
    /// Records the folder as it is. Nothing of the user's is touched.
    pub fn moment(&self) -> io::Result<Moment> {
        let scratch = Scratch::new()?;
        let copy = scratch.0.join("index");
        self.copy_index(&copy)?;
        let root = self.root()?;
        let (staged, tree) = (root.written(&copy)?, root.record(&copy)?);
        Ok(Moment {
            head: self.commit("HEAD")?,
            branch: self.branch(),
            index: staged,
            rules: root.rules(&tree, &copy, &scratch.0)?,
            tree,
        })
    }

    /// Records what says what Git ignores. `self` is at the top folder, whose files are `tree` and
    /// in `index`.
    fn rules(&self, tree: &str, index: &Path, scratch: &Path) -> io::Result<String> {
        let mut files = self.names(tree)?;
        // One that is ignored itself, as in a folder that a tool made. A folder that is ignored
        // as a whole is listed without what is in it, which has no say.
        let args = [
            "status",
            "--porcelain",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--ignored=matching",
            "--ignore-submodules=all",
        ];
        for line in self.bytes(&args, Some(index))?.split(|byte| *byte == 0) {
            if let Some(name) = line.strip_prefix(b"!! ") {
                files.insert(name.to_vec());
            }
        }
        let rules = scratch.join("rules");
        std::fs::create_dir(&rules)?;
        for name in files {
            let name = path_of(&name);
            let from = self.folder.join(name);
            // Git does not follow a link either.
            if name.file_name() == Some(OsStr::new(IGNORE_FILE))
                && from.symlink_metadata().is_ok_and(|kind| kind.is_file())
            {
                let to = rules.join(RULE_FILES).join(name);
                std::fs::create_dir_all(to.parent().unwrap_or(&rules))?;
                std::fs::write(to, std::fs::read(from)?)?;
            }
        }
        std::fs::write(rules.join(RULE_EXCLUDES), self.excludes())?;
        let index = scratch.join("rules index");
        let mut add = self.command();
        add.current_dir(&rules)
            .env("GIT_DIR", self.own_dir()?)
            .env("GIT_WORK_TREE", &rules)
            .env("GIT_INDEX_FILE", &index)
            .args(ALONE)
            .args(["-c", "core.autocrlf=false", "add", "--force", "--all", "."]);
        outcome(add.output()?)?;
        self.written(&index)
    }

    /// What is ignored besides what the repository says, that of the user first: the last rule
    /// decides. Git passes over a file that it cannot read.
    fn excludes(&self) -> Vec<u8> {
        let users = match self.run(&["config", "--type=path", "core.excludesFile"]) {
            Ok(path) => Some(PathBuf::from(path)),
            Err(_) => std::env::var_os("XDG_CONFIG_HOME")
                .filter(|folder| !folder.is_empty())
                .map(PathBuf::from)
                .or_else(|| Some(std::env::home_dir()?.join(".config")))
                .map(|folder| folder.join("git/ignore")),
        };
        let own = self.run(&["rev-parse", "--git-path", "info/exclude"]);
        let mut all = Vec::new();
        for path in users.into_iter().chain(own.ok().map(PathBuf::from)) {
            all.extend(std::fs::read(self.folder.join(path)).unwrap_or_default());
            all.push(b'\n');
        }
        all
    }

    fn names(&self, tree: &str) -> io::Result<HashSet<Vec<u8>>> {
        let names = self.bytes(
            &["ls-tree", "-r", "-z", "--full-tree", "--name-only", tree],
            None,
        )?;
        let names = names.split(|byte| *byte == 0);
        Ok(names
            .filter(|name| !name.is_empty())
            .map(<[u8]>::to_vec)
            .collect())
    }

    /// Those of `entries` that would be removed although Git ignored them at `to`, or they were
    /// left alone when it was saved. What was tracked at `to` is not among the ignored ones.
    fn kept(&self, entries: &[Entry], to: &Moment) -> io::Result<HashSet<PathBuf>> {
        let gone = entries
            .iter()
            .filter(|entry| entry.change == Change::Deleted);
        let gone_paths: HashSet<&Path> = gone.map(|entry| entry.path.as_path()).collect();
        if gone_paths.is_empty() {
            return Ok(HashSet::new());
        }
        // A name that begins with a colon would mean something else.
        let gone: Vec<PathBuf> = gone_paths
            .iter()
            .map(|name| Path::new(".").join(name))
            .collect();
        let gone = listed(gone.iter().map(PathBuf::as_path));
        // A repository that has the rules and nothing else.
        let scratch = Scratch::new()?;
        let index = scratch.0.join("index");
        let root = self.root()?;
        let (left, rules): (Vec<_>, Vec<_>) = root
            .names(&to.rules)?
            .into_iter()
            .map(into_path)
            .partition(|name| name.starts_with(RULE_LEFT));
        let mut kept: HashSet<PathBuf> = left
            .iter()
            .filter_map(|name| name.strip_prefix(RULE_LEFT).ok())
            .filter(|name| gone_paths.contains(name))
            .map(Path::to_path_buf)
            .collect();
        root.bytes(&["read-tree", &to.rules], Some(&index))?;
        let mut prefix = OsString::from("--prefix=");
        prefix.push(&scratch.0);
        prefix.push("/");
        let write = ["-c", "core.autocrlf=false", "checkout-index", "-z"];
        let write = write.map(OsStr::new).into_iter();
        let write: Vec<&OsStr> = write.chain(["--stdin".as_ref(), &*prefix]).collect();
        let rules = listed(rules.iter().map(PathBuf::as_path));
        outcome(root.given(&write, &rules, Some(&index))?)?;
        let rules = root.at(&scratch.0.join(RULE_FILES));
        std::fs::create_dir_all(rules.folder.join(".git"))?;
        rules.run(&["init", "-q", "--template="])?;
        std::fs::create_dir_all(rules.folder.join(".git/info"))?;
        std::fs::rename(
            scratch.0.join(RULE_EXCLUDES),
            rules.folder.join(".git/info/exclude"),
        )?;
        let case = root.config("core.ignoreCase").unwrap_or_default();
        let case = format!("core.ignoreCase={}", case == "true");
        let args = [
            "-c",
            "core.excludesFile=",
            "-c",
            &case,
            "check-ignore",
            "--no-index",
            "-z",
            "--stdin",
        ];
        let output = rules.given(&args, &gone, None)?;
        if output.status.code() == Some(1) {
            // None of them.
            return Ok(kept);
        }
        let ignored = outcome(output)?;
        let mut tracked = self.names(&to.index)?;
        tracked.extend(self.names(&to.head)?);
        let ignored = ignored
            .split(|byte| *byte == 0)
            .filter_map(|name| name.strip_prefix(b"./"))
            .filter(|name| !tracked.contains(*name));
        kept.extend(ignored.map(|name| path_of(name).to_owned()));
        Ok(kept)
    }

    /// The moment to come back to from one where the files in `kept` were left alone. It leaves
    /// them alone too, whatever becomes of them.
    fn saved(&self, now: &Moment, kept: &HashSet<PathBuf>) -> io::Result<Moment> {
        if kept.is_empty() {
            return Ok(now.clone());
        }
        let names = self.names(&now.tree)?.into_iter();
        let others = names
            .map(into_path)
            .filter(|name| !kept.contains(name))
            .collect();
        let left = self.without(&now.tree, &others)?;
        let rules = self.run(&["ls-tree", "--full-tree", &now.rules])?;
        let rules = format!("{rules}\n040000 tree {left}\t{RULE_LEFT}\n");
        Ok(Moment {
            tree: self.without(&now.tree, kept)?,
            rules: self.fed(&["mktree"], &rules)?,
            ..now.clone()
        })
    }

    /// Takes files out of an index and returns its tree.
    fn leave_out(&self, files: &HashSet<PathBuf>, index: &Path) -> io::Result<String> {
        if !files.is_empty() {
            let names = listed(files.iter().map(PathBuf::as_path));
            let args = ["update-index", "-z", "--force-remove", "--stdin"];
            outcome(self.root()?.given(&args, &names, Some(index))?)?;
        }
        self.written(index)
    }

    /// The tree without some of its files.
    fn without(&self, tree: &str, files: &HashSet<PathBuf>) -> io::Result<String> {
        let scratch = Scratch::new()?;
        let index = scratch.0.join("index");
        self.bytes(&["read-tree", tree], Some(&index))?;
        self.leave_out(files, &index)
    }

    /// Runs Git with something to read, which may be more than a pipe holds.
    fn given(
        &self,
        args: &[impl AsRef<OsStr>],
        input: &[u8],
        index: Option<&Path>,
    ) -> io::Result<Output> {
        let scratch = Scratch::new()?;
        let path = scratch.0.join("input");
        std::fs::write(&path, input)?;
        let mut command = self.command();
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        command
            .args(args)
            .stdin(std::fs::File::open(path)?)
            .output()
    }

    /// Compares the folder with an earlier moment. Asks the remote when the branch has moved.
    pub fn look(&self, to: &Moment) -> io::Result<Look> {
        let own = self.own_dir()?;
        let mut look = Look {
            ongoing: ONGOING.iter().any(|name| own.join(name).exists()),
            sparse: self.config("core.sparseCheckout").as_deref() == Some("true"),
            ..Look::default()
        };
        let is_unmerged = !self
            .root()?
            .bytes(&["ls-files", "--unmerged", "-z"], None)?
            .is_empty();
        if is_unmerged {
            return Ok(look);
        }
        let now = self.moment()?;
        let mut entries = self.entries(&now.tree, &to.tree)?;
        let kept = self.kept(&entries, to)?;
        entries.retain(|entry| !kept.contains(&entry.path));
        look.submodule = entries
            .iter()
            .find(|entry| entry.is_link)
            .map(|entry| entry.path.clone());
        look.in_the_way = in_the_way(&self.root()?.folder, &entries)?;
        look.changed = entries
            .into_iter()
            .map(|Entry { path, change, .. }| Altered { path, change })
            .collect();
        if now.head != to.head {
            look.moved = Some(Moved {
                commits: self.count(&[&now.head, "--not", &to.head])?,
                pushed: self.has_pushed(&now, to)?,
            });
        }
        look.saved = Some(self.saved(&now, &kept)?);
        look.kept = kept.into_iter().collect();
        look.kept.sort();
        look.now = Some(now);
        Ok(look)
    }

    /// The files that `to` has otherwise than `from`.
    fn entries(&self, from: &str, to: &str) -> io::Result<Vec<Entry>> {
        let args = ["diff-tree", "-r", "-z", "--no-renames", "--raw", from, to];
        let raw = self.bytes(&args, None)?;
        let mut parts = raw.split(|byte| *byte == 0);
        let mut entries = Vec::new();
        while let (Some(about), Some(path)) = (parts.next(), parts.next()) {
            let about: Vec<&[u8]> = about.split(|byte| *byte == b' ').collect();
            let [old, new, _, _, status] = about[..] else {
                return Err(io::Error::from(ErrorKind::InvalidData));
            };
            entries.push(Entry {
                path: path_of(path).to_owned(),
                change: match status {
                    b"A" => Change::Added,
                    b"D" => Change::Deleted,
                    _ => Change::Modified,
                },
                is_link: new == LINK || old.strip_prefix(b":") == Some(LINK),
            });
        }
        Ok(entries)
    }

    /// Whether going back from `now` to `to` would leave the branch behind what a remote has.
    fn has_pushed(&self, now: &Moment, to: &Moment) -> io::Result<Pushed> {
        let gone = format!("^{}", to.head);
        let own = self.run(&["rev-list", "--first-parent", &now.head, &gone])?;
        if let Some(first) = own.lines().last() {
            let contains = format!("--contains={first}");
            let args = ["for-each-ref", "--count=1", &contains, "refs/remotes"];
            if !self.run(&args)?.is_empty() {
                return Ok(Pushed::Yes);
            }
        }
        let Some(branch) = &now.branch else {
            return Ok(Pushed::No);
        };
        // What is known here may be old, so the remote itself is asked.
        Ok(match self.destination(branch) {
            Destination::Nowhere => Pushed::No,
            Destination::Unclear { .. } | Destination::Closed { .. } => Pushed::Unknown,
            Destination::To { remote, branch } => match self.remote_head(&remote, &branch) {
                Ok(there) if self.is_after(&to.head, &there) => Pushed::No,
                Ok(_) => Pushed::Yes,
                Err(error) if error.kind() == ErrorKind::NotFound => Pushed::No,
                Err(_) => Pushed::Unknown,
            },
        })
    }

    /// Takes the folder from `from`, which it must be at, to `to`. If that fails, it is taken back
    /// to `from`.
    pub fn go(&self, from: &Moment, to: &Moment, reach: Reach) -> Result<(), Failure> {
        let untouched = |error| Failure {
            error,
            restored: true,
        };
        let changed = || io::Error::other("the folder has changed");
        let index = self.own_dir().map_err(untouched)?.join("index");
        let before = match std::fs::read(&index) {
            Ok(bytes) => bytes,
            Err(error) => return Err(untouched(error)),
        };
        if self.moment().map_err(untouched)? != *from {
            return Err(untouched(changed()));
        }
        let kept = self
            .entries(&from.tree, &to.tree)
            .and_then(|entries| self.kept(&entries, to))
            .map_err(untouched)?;
        let went = self
            .put_files(&from.tree, &to.tree, &kept)
            .and_then(|()| match reach {
                Reach::Branch => {
                    self.put_index(&to.index)?;
                    self.put_head(&from.head, &to.head)
                }
                Reach::Files => self.put_index(&self.tree(&from.head)?),
            });
        went.map_err(|error| Failure {
            restored: self.put_back(from, kept, &index, &before).is_ok(),
            error,
        })
    }

    /// Writes the files of the tree `to` over those of `from`. Git checks each file first, does not
    /// follow links out of the folder, and leaves what it ignores. The files in `kept` are not in
    /// `to` and stay.
    fn put_files(&self, from: &str, to: &str, kept: &HashSet<PathBuf>) -> io::Result<()> {
        let root = self.root()?;
        let scratch = Scratch::new()?;
        let index = scratch.0.join("index");
        self.copy_index(&index)?;
        if root.record(&index)? != from {
            return Err(io::Error::other("the folder has changed"));
        }
        let from = &self.leave_out(kept, &index)?;
        let read = ["read-tree", "-m", "-u", "--no-recurse-submodules", from, to];
        // From the session's folder: Git does not remove the one it runs in.
        self.bytes(&[&ALONE[..], &read].concat(), Some(&index))?;
        let compare = ["diff-files", "--quiet", "--ignore-submodules=all"];
        root.bytes(&compare, Some(&index))
            .map(drop)
            .map_err(|_| io::Error::other("not all files could be written"))
    }

    fn put_index(&self, tree: &str) -> io::Result<()> {
        self.alone(&["read-tree", "--no-recurse-submodules", tree])?;
        // Fails when files differ from the index, which they may.
        let _ = self.root()?.alone(&["update-index", "-q", "--refresh"]);
        Ok(())
    }

    /// Moves the current branch, or a `HEAD` without one, if it is still at `from`.
    fn put_head(&self, from: &str, to: &str) -> io::Result<()> {
        if from == to {
            return Ok(());
        }
        self.alone(&["update-ref", "-m", "redshift: go back", "HEAD", to, from])
    }

    /// `kept` are files of `to` that were left alone and still are.
    fn put_back(
        &self,
        to: &Moment,
        mut kept: HashSet<PathBuf>,
        index: &Path,
        before: &[u8],
    ) -> io::Result<()> {
        let now = self.snapshot()?;
        if now != to.tree {
            let tree = self.without(&to.tree, &kept)?;
            // The rules may be the earlier ones by now, which ignore less.
            kept.extend(self.kept(&self.entries(&now, &tree)?, to)?);
            self.put_files(&now, &tree, &kept)?;
        }
        if std::fs::read(index).ok().as_deref() != Some(before) {
            replace_index(index, before)?;
        }
        if self.moment()? == *to {
            Ok(())
        } else {
            Err(io::Error::other("the folder is not as it was"))
        }
    }

    fn alone(&self, args: &[&str]) -> io::Result<()> {
        self.bytes(&[&ALONE[..], args].concat(), None).map(drop)
    }

    fn fed(&self, args: &[&str], input: &str) -> io::Result<String> {
        let mut command = self.command();
        command.args(ALONE).args(args);
        let output = feed(command, input.as_bytes())?;
        Ok(String::from_utf8_lossy(&output).trim().to_owned())
    }

    /// Keeps trees and a commit from `git gc` for `owner`.
    pub fn keep(&self, owner: &str, trees: &[&str], commit: Option<&str>) -> io::Result<()> {
        if let Some(commit) = commit {
            let name = format!("{REFERENCES}/{owner}/heads/{commit}");
            self.alone(&["update-ref", &name, commit])?;
        }
        // One tree that has them all as folders.
        let name = format!("{REFERENCES}/{owner}/trees");
        for _ in 0..MAX_ATTEMPTS {
            let old = self.run(&["rev-parse", "--verify", "--quiet", &name]).ok();
            let mut all = match &old {
                Some(old) => self.run(&["ls-tree", "--full-tree", old])?,
                None => String::new(),
            };
            let mut is_new = old.is_none();
            for tree in trees {
                if !all.contains(tree) {
                    all.extend(["\n040000 tree ", tree, "\t", tree]);
                    is_new = true;
                }
            }
            if !is_new {
                return Ok(());
            }
            let new = self.fed(&["mktree"], &format!("{}\n", all.trim()))?;
            let old = old.unwrap_or_default();
            if self.alone(&["update-ref", &name, &new, &old]).is_ok() {
                return Ok(());
            }
        }
        Err(io::Error::other(format!("{name} could not be written")))
    }

    /// Keeps a moment under `name` and returns the reference it is below.
    pub fn save(&self, owner: &str, name: &str, moment: &Moment) -> io::Result<String> {
        let name = format!("{REFERENCES}/{owner}/{name}");
        let updates = format!(
            "update {name}/head {}\nupdate {name}/index {}\nupdate {name}/tree {}\nupdate {name}/rules {}\n",
            moment.head, moment.index, moment.tree, moment.rules
        );
        self.fed(&["update-ref", "--stdin"], &updates)?;
        Ok(name)
    }

    /// Lets go of what was kept for `owner`; only of the moment `name` if there is one.
    pub fn release(&self, owner: &str, name: Option<&str>) -> io::Result<()> {
        let below = match name {
            Some(name) => format!("{REFERENCES}/{owner}/{name}/"),
            None => format!("{REFERENCES}/{owner}/"),
        };
        let deletes = self.run(&["for-each-ref", "--format=delete %(refname)", &below])?;
        if deletes.is_empty() {
            return Ok(());
        }
        self.fed(&["update-ref", "--stdin"], &format!("{deletes}\n"))
            .map(drop)
    }
}

/// Paths as Git reads them.
fn listed<'a>(paths: impl Iterator<Item = &'a Path>) -> Vec<u8> {
    let mut all = Vec::new();
    for path in paths {
        all.extend(bytes_of(path));
        all.push(0);
    }
    all
}

/// Writes the index as Git does, so that no other Git writes it at the same time.
fn replace_index(index: &Path, bytes: &[u8]) -> io::Result<()> {
    let lock = index.with_extension("lock");
    let mut file = std::fs::File::create_new(&lock)?;
    file.write_all(bytes)
        .and_then(|()| std::fs::rename(&lock, index))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&lock);
        })
}

/// A file below `root` that is not in Git's trees and would be written over.
fn in_the_way(root: &Path, entries: &[Entry]) -> io::Result<Option<PathBuf>> {
    let goes: HashSet<&Path> = entries
        .iter()
        .filter(|entry| entry.change != Change::Added)
        .map(|entry| entry.path.as_path())
        .collect();
    let mut clear: HashSet<&Path> = HashSet::new();
    for entry in entries {
        if entry.change != Change::Added {
            continue;
        }
        let mut parents: Vec<&Path> = entry.path.ancestors().skip(1).collect();
        parents.pop();
        for parent in parents.into_iter().rev() {
            if clear.contains(parent) {
                continue;
            }
            match root.join(parent).symlink_metadata() {
                Ok(kind) if kind.is_dir() => {
                    clear.insert(parent);
                }
                Ok(_) if !goes.contains(parent) => return Ok(Some(parent.to_path_buf())),
                Ok(_) => break,
                Err(error) if is_missing(&error) => break,
                Err(error) => return Err(error),
            }
        }
        if let Some(found) = left_at(root, &entry.path, &goes)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// What stays at `path` when all in `goes` is removed.
fn left_at(root: &Path, path: &Path, goes: &HashSet<&Path>) -> io::Result<Option<PathBuf>> {
    let kind = match root.join(path).symlink_metadata() {
        Ok(kind) => kind,
        Err(error) if is_missing(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    if !kind.is_dir() {
        return Ok((!goes.contains(path)).then(|| path.to_path_buf()));
    }
    for entry in std::fs::read_dir(root.join(path))? {
        if let Some(found) = left_at(root, &path.join(entry?.file_name()), goes)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn is_missing(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use redshift_os::group::{Signal, exists, tell};
    use redshift_os::lock::SharedLock;

    use crate::repository::tests::{Fixture, fixture};

    impl Repository {
        fn write(&self, name: &str, text: &str) {
            let path = self.folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.folder.join(name)).ok()
        }

        fn commit_all(&self, message: &str) -> String {
            self.run(&["add", "--all", ".."]).unwrap();
            self.run(&["commit", "-q", "-m", message]).unwrap();
            self.commit("HEAD").unwrap()
        }

        /// Goes to `to` and checks that all of it is there.
        fn went(&self, to: &Moment) {
            let from = self.moment().unwrap();
            self.go(&from, to, Reach::Branch).unwrap();
            assert_eq!(self.moment().unwrap(), *to);
        }

        fn remote(&self, parent: &Path) -> PathBuf {
            let remote = parent.with_file_name("remote.git");
            let path = remote.to_str().unwrap();
            self.run(&["init", "-q", "--bare", path]).unwrap();
            self.run(&["remote", "add", "origin", path]).unwrap();
            remote
        }
    }

    #[test]
    fn files_go_back_and_forth() {
        let Fixture { repository, .. } = &fixture();
        repository.write("kept new.txt", "mine\n");
        repository.write("moves.txt", "a\nb\nc\n");
        repository.write("staged.txt", "in the index\n");
        repository.run(&["add", "staged.txt"]).unwrap();
        repository.write("staged.txt", "in the folder\n");
        let before = repository.moment().unwrap();
        let status = repository.run(&["status", "--porcelain"]).unwrap();

        repository.write("a.txt", "changed\n");
        fs::remove_file(repository.folder.join("kept new.txt")).unwrap();
        let (old, new) = ("moves.txt", "deep/er/moved.txt");
        fs::create_dir_all(repository.folder.join("deep/er")).unwrap();
        fs::rename(repository.folder.join(old), repository.folder.join(new)).unwrap();
        repository.write("staged.txt", "other\n");
        repository.write("made.txt", "new\n");
        repository.write("ignored", "secret\n");
        repository.run(&["add", "--all"]).unwrap();
        let after = repository.moment().unwrap();

        let look = repository.look(&before).unwrap();
        let mut changed: Vec<_> = look
            .changed
            .iter()
            .map(|file| (file.path.to_str().unwrap(), file.change))
            .collect();
        changed.sort_by_key(|(path, _)| *path);
        assert_eq!(
            changed,
            [
                ("sub/a.txt", Change::Modified),
                ("sub/deep/er/moved.txt", Change::Deleted),
                ("sub/kept new.txt", Change::Added),
                ("sub/made.txt", Change::Deleted),
                ("sub/moves.txt", Change::Added),
                ("sub/staged.txt", Change::Modified),
            ]
        );
        assert_eq!(look.now.as_ref(), Some(&after));
        assert_eq!((look.moved, look.in_the_way), (None, None));

        repository.went(&before);
        assert_eq!(repository.read("a.txt").unwrap(), "one\ntwo\n");
        assert_eq!(repository.read("kept new.txt").unwrap(), "mine\n");
        assert_eq!(repository.read("moves.txt").unwrap(), "a\nb\nc\n");
        assert_eq!(repository.read("made.txt"), None);
        assert!(!repository.folder.join("deep").exists());
        assert_eq!(repository.read("ignored").unwrap(), "secret\n");
        assert_eq!(
            repository.run(&["status", "--porcelain"]).unwrap(),
            status,
            "what was staged is staged again"
        );
        repository.went(&after);
        assert_eq!(repository.read("deep/er/moved.txt").unwrap(), "a\nb\nc\n");
        assert_eq!(repository.read("kept new.txt"), None);
    }

    #[test]
    fn commits_go_back_with_the_branch() {
        let Fixture { repository, .. } = &fixture();
        repository.write("a.txt", "mine\n");
        let before = repository.moment().unwrap();
        repository.commit_all("second");
        repository.write("b.txt", "b\n");
        repository.commit_all("third");
        let after = repository.moment().unwrap();
        let moved = repository.look(&before).unwrap().moved.unwrap();
        assert_eq!((moved.commits, moved.pushed), (2, Pushed::No));
        repository.went(&before);
        assert_eq!(repository.branch().as_deref(), Some("main"));
        assert_eq!(repository.read("a.txt").unwrap(), "mine\n");
        repository.went(&after);
        assert_eq!(repository.run(&["status", "--porcelain"]).unwrap(), "");
    }

    #[test]
    fn a_head_without_a_branch_goes_back() {
        let Fixture { repository, .. } = &fixture();
        repository.run(&["checkout", "-q", "--detach"]).unwrap();
        let before = repository.moment().unwrap();
        repository.write("b.txt", "b\n");
        repository.commit_all("second");
        repository.went(&before);
        assert_eq!(repository.branch(), None);
        assert!(repository.is_after("main", &before.head));
    }

    #[test]
    fn pushed_commits_stay() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let remote = repository.remote(parent);
        repository.push("main", "origin", "main").unwrap();
        let before = repository.moment().unwrap();
        repository.write("a.txt", "second\n");
        let head = repository.commit_all("second");
        let pushed = || {
            let look = repository.look(&before).unwrap();
            look.moved.unwrap().pushed
        };
        assert_eq!(pushed(), Pushed::No, "the remote only has what stays");
        repository.push("main", "origin", "main").unwrap();
        assert_eq!(pushed(), Pushed::Yes);

        let from = repository.moment().unwrap();
        repository.go(&from, &before, Reach::Files).unwrap();
        assert_eq!(repository.commit("HEAD").unwrap(), head);
        assert_eq!(repository.read("a.txt").unwrap(), "one\ntwo\n");
        let status = repository.run(&["status", "--porcelain"]).unwrap();
        assert_eq!(status, " M sub/a.txt", "a change that is not staged");
        repository.push("main", "origin", "main").unwrap();

        // Under another name, and then known only to the remote.
        let third = repository.commit_all("third");
        let other = "HEAD:refs/heads/other";
        repository.run(&["push", "-q", "origin", other]).unwrap();
        let second = Moment {
            head,
            ..before.clone()
        };
        let look = |to: &Moment| repository.look(to).unwrap().moved.unwrap().pushed;
        assert_eq!(look(&second), Pushed::Yes);
        let update = ["update-ref", "-d", "refs/remotes/origin/other"];
        repository.run(&update).unwrap();
        assert_eq!(look(&second), Pushed::No);
        repository.push_commit(&third, "origin", "main").unwrap();
        repository
            .run(&["update-ref", "refs/remotes/origin/main", &second.head])
            .unwrap();
        assert_eq!(look(&second), Pushed::Yes, "the remote is asked");
        fs::remove_dir_all(remote).unwrap();
        repository
            .run(&["update-ref", "refs/remotes/origin/main", &second.head])
            .unwrap();
        assert_eq!(look(&second), Pushed::Unknown);
    }

    #[test]
    fn links_and_modes_go_back_and_nothing_outside_is_written() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let outside = parent.with_file_name("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("x.txt"), "not yours\n").unwrap();
        let path = |name: &str| repository.folder.join(name);
        repository.write("run.sh", "#!/bin/sh\n");
        fs::set_permissions(path("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        repository.write("d/x.txt", "inside\n");
        symlink("a.txt", path("link")).unwrap();
        symlink(outside.join("x.txt"), path("out")).unwrap();
        let before = repository.moment().unwrap();

        fs::set_permissions(path("run.sh"), fs::Permissions::from_mode(0o644)).unwrap();
        fs::remove_file(path("link")).unwrap();
        repository.write("link", "a file now\n");
        fs::remove_file(path("out")).unwrap();
        repository.write("out", "a file now\n");
        fs::remove_dir_all(path("d")).unwrap();
        symlink(&outside, path("d")).unwrap();
        let after = repository.moment().unwrap();

        repository.went(&before);
        let mode = |name: &str| path(name).metadata().unwrap().permissions().mode();
        assert_eq!(mode("run.sh") & 0o111, 0o111);
        assert_eq!(fs::read_link(path("link")).unwrap(), Path::new("a.txt"));
        assert_eq!(fs::read_link(path("out")).unwrap(), outside.join("x.txt"));
        assert!(!path("d").is_symlink());
        assert_eq!(repository.read("d/x.txt").unwrap(), "inside\n");
        repository.went(&after);
        assert_eq!(fs::read_link(path("d")).unwrap(), outside);
        assert_eq!(
            fs::read_to_string(outside.join("x.txt")).unwrap(),
            "not yours\n"
        );
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    }

    #[test]
    fn ignored_files_are_neither_removed_nor_written_over() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        repository.write("log", "of then\n");
        repository.write("build/x", "of then\n");
        let before = repository.moment().unwrap();
        fs::remove_file(repository.folder.join("log")).unwrap();
        fs::remove_dir_all(repository.folder.join("build")).unwrap();
        repository.write("../.gitignore", "ignored\nlog\nbuild\n");
        let clean = repository.look(&before).unwrap();
        assert_eq!(clean.in_the_way, None);
        repository.write("log", "ignored now\n");
        let way = |repository: &Repository| repository.look(&before).unwrap().in_the_way;
        assert_eq!(way(repository).unwrap(), Path::new("sub/log"));
        fs::remove_file(repository.folder.join("log")).unwrap();

        let outside = parent.with_file_name("outside");
        fs::create_dir(&outside).unwrap();
        symlink(&outside, repository.folder.join("build")).unwrap();
        assert_eq!(way(repository).unwrap(), Path::new("sub/build"));
        fs::remove_file(repository.folder.join("build")).unwrap();
        // A folder takes the place of a file, and has more in it than Git knows.
        repository.write("log/ignored", "kept\n");
        assert_eq!(way(repository).unwrap(), Path::new("sub/log/ignored"));
    }

    #[test]
    fn files_that_were_ignored_then_stay_as_they_are() {
        let Fixture { repository, .. } = &fixture();
        let own = repository.own_dir().unwrap();
        let excludes = |text: &str| {
            fs::create_dir_all(own.join("info")).unwrap();
            fs::write(own.join("info/exclude"), text).unwrap();
        };
        let users = own.join("users ignore");
        fs::write(&users, "*.user\n").unwrap();
        let set = ["config", "core.excludesFile", users.to_str().unwrap()];
        repository.run(&set).unwrap();
        excludes("of-clone\n!shown.user\n");
        repository.write("../.gitignore", ".env\nmodules/\n*.log\n!shown.log\n");
        repository.write("tracked.log", "then\n");
        repository.write("staged.log", "then\n");
        let force = ["add", "--force", "tracked.log", "../.gitignore"];
        repository.run(&force).unwrap();
        repository.run(&["commit", "-q", "-m", "second"]).unwrap();
        repository.run(&["add", "--force", "staged.log"]).unwrap();
        fs::remove_file(repository.folder.join("staged.log")).unwrap();
        repository.write(".env", "secret\n");
        repository.write("modules/a/b.js", "b\n");
        // A folder that says itself that it is ignored.
        repository.write("venv/.gitignore", "*\n");
        repository.write("venv/bin/python", "python\n");
        let before = repository.moment().unwrap();

        repository.write("../.gitignore", "# nothing\n");
        excludes("");
        fs::write(&users, "").unwrap();
        fs::remove_file(repository.folder.join("venv/.gitignore")).unwrap();
        repository.write(".env", "changed\n");
        repository.write("of-clone", "c\n");
        repository.write("x.user", "u\n");
        repository.write("modules/new.js", "made later\n");
        repository.write("later.log", "made later\n");
        repository.write(":(top)x.log", "made later\n");
        let stay = [
            ".env",
            ":(top)x.log",
            "later.log",
            "modules/a/b.js",
            "modules/new.js",
            "of-clone",
            "venv/bin/python",
            "x.user",
        ];
        repository.write("shown.user", "goes\n");
        repository.write("shown.log", "goes\n");
        repository.write("made.txt", "goes\n");
        repository.write("staged.log", "again\n");
        repository.write("tracked.log", "now\n");
        repository.commit_all("with all that is ignored no more");
        let after = repository.moment().unwrap();
        let look = repository.look(&before).unwrap();
        assert_eq!(look.now.as_ref(), Some(&after));
        assert_eq!(look.in_the_way, None);
        let kept: Vec<_> = look.kept.iter().map(|p| p.to_str().unwrap()).collect();
        assert_eq!(kept, stay.map(|name| format!("sub/{name}")));
        let gone: Vec<_> = look
            .changed
            .iter()
            .filter(|file| file.change == Change::Deleted)
            .map(|file| file.path.to_str().unwrap())
            .collect();
        let goes = ["made.txt", "shown.log", "shown.user", "staged.log"];
        assert_eq!(gone, goes.map(|name| format!("sub/{name}")));

        let texts = || stay.map(|name| repository.read(name));
        let there = texts();
        assert!(there.iter().all(Option::is_some));
        // A failure at the end is undone without them.
        let blocker = own.join("refs/heads/main.lock");
        fs::write(&blocker, "").unwrap();
        let failure = repository.go(&after, &before, Reach::Branch).unwrap_err();
        assert!(failure.restored, "{}", failure.error);
        assert_eq!((repository.moment().unwrap(), texts()), (after, there));
        fs::remove_file(&blocker).unwrap();

        let from = look.now.unwrap();
        let there = texts();
        repository.go(&from, &before, Reach::Branch).unwrap();
        assert_eq!(texts(), there);
        assert!(goes.iter().all(|name| repository.read(name).is_none()));
        assert_eq!(repository.read("tracked.log").unwrap(), "then\n");
        let now = repository.moment().unwrap();
        assert_eq!((&now.head, &now.index), (&before.head, &before.index));

        // What became of them since is not taken back by the undo either.
        repository.write(".env", "of the user\n");
        let there = texts();
        let saved = look.saved.unwrap();
        assert_eq!(repository.look(&saved).unwrap().in_the_way, None);
        repository.go(&now, &saved, Reach::Branch).unwrap();
        assert_eq!(texts(), there);
        assert!(goes.iter().all(|name| repository.read(name).is_some()));
        let status = repository.run(&["status", "--porcelain"]).unwrap();
        assert_eq!(status, " M sub/.env");
    }

    #[test]
    fn files_that_are_ignored_only_since_then_stay_too() {
        let Fixture { repository, .. } = &fixture();
        let before = repository.moment().unwrap();
        repository.write("../.gitignore", "ignored\nmodules\n");
        repository.write("modules/a.js", "a\n");
        repository.write("made.txt", "made\n");
        let after = repository.moment().unwrap();
        // The files are back already when this fails, and so are the rules.
        let blocker = repository.own_dir().unwrap().join("index.lock");
        fs::write(&blocker, "").unwrap();
        let failure = repository.go(&after, &before, Reach::Branch).unwrap_err();
        fs::remove_file(&blocker).unwrap();
        assert!(failure.restored, "{}", failure.error);
        assert_eq!(repository.moment().unwrap(), after);
        assert_eq!(repository.read("modules/a.js").unwrap(), "a\n");

        repository.go(&after, &before, Reach::Branch).unwrap();
        assert_eq!(repository.read("modules/a.js").unwrap(), "a\n");
        let look = repository.look(&after).unwrap();
        assert_eq!(look.kept, [Path::new("sub/modules/a.js")]);
        repository.went(&after);
        assert_eq!(repository.read("modules/a.js").unwrap(), "a\n");
        assert_eq!(repository.read("made.txt").unwrap(), "made\n");
    }

    #[test]
    fn what_cannot_be_judged_is_told() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let before = repository.moment().unwrap();
        let inner = repository.at(&repository.folder.join("inner"));
        fs::create_dir(&inner.folder).unwrap();
        inner.run(&["init", "-q"]).unwrap();
        inner.run(&["config", "user.name", "T"]).unwrap();
        inner.run(&["config", "user.email", "t@e.st"]).unwrap();
        inner
            .run(&["commit", "-q", "--allow-empty", "-m", "x"])
            .unwrap();
        let look = repository.look(&before).unwrap();
        assert_eq!(look.submodule.unwrap(), Path::new("sub/inner"));
        fs::remove_dir_all(&inner.folder).unwrap();

        repository
            .run(&["checkout", "-q", "-b", "other", "main"])
            .unwrap();
        repository.write("a.txt", "theirs\n");
        repository.commit_all("theirs");
        repository.run(&["checkout", "-q", "main"]).unwrap();
        repository.write("a.txt", "ours\n");
        repository.commit_all("ours");
        assert!(repository.run(&["merge", "-q", "other"]).is_err());
        let look = repository.look(&before).unwrap();
        assert!(look.ongoing);
        assert_eq!(look.now, None);
        assert!(repository.moment().is_err(), "conflicts cannot be recorded");
        repository.run(&["merge", "--abort"]).unwrap();
        assert!(!repository.look(&before).unwrap().ongoing);
        assert!(!parent.exists());
    }

    #[test]
    fn a_folder_that_changed_is_left_alone() {
        let Fixture { repository, .. } = &fixture();
        let before = repository.moment().unwrap();
        repository.write("a.txt", "agent\n");
        let shown = repository.moment().unwrap();
        repository.write("a.txt", "user\n");
        let failure = repository.go(&shown, &before, Reach::Branch).unwrap_err();
        assert!(failure.restored);
        assert_eq!(repository.read("a.txt").unwrap(), "user\n");
    }

    #[test]
    fn a_failure_on_the_way_is_undone() {
        let Fixture { repository, .. } = &fixture();
        repository.write("locked/x.txt", "x\n");
        let before = repository.moment().unwrap();
        repository.write("a.txt", "second\n");
        fs::remove_file(repository.folder.join("locked/x.txt")).unwrap();
        repository.commit_all("second");
        repository.write("b.txt", "b\n");
        repository.run(&["add", "b.txt"]).unwrap();
        let after = repository.moment().unwrap();
        let undone = |what: &str| {
            let failure = repository.go(&after, &before, Reach::Branch).unwrap_err();
            assert!(failure.restored, "{what}: {}", failure.error);
            assert_eq!(repository.moment().unwrap(), after, "{what}");
            assert_eq!(repository.read("a.txt").unwrap(), "second\n");
        };

        // One of the files cannot be written.
        let locked = repository.folder.join("locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        undone("a file");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

        // Another Git writes the index, when the files are written already.
        let lock = repository.own_dir().unwrap().join("index.lock");
        fs::write(&lock, "").unwrap();
        undone("the index");
        fs::remove_file(&lock).unwrap();

        // The branch is the last to be written.
        let lock = repository.own_dir().unwrap().join("refs/heads/main.lock");
        fs::write(&lock, "").unwrap();
        undone("the branch");
        fs::remove_file(&lock).unwrap();
        repository.went(&before);
    }

    #[test]
    fn a_worktree_goes_back_alone_and_what_is_kept_outlives_a_cleanup() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let made = repository.add_worktree(parent, "work", &[]).unwrap();
        let work = repository.at(&made.folder);
        work.write("b.txt", "then\n");
        let before = work.moment().unwrap();
        work.keep("s1", &[&before.tree, &before.index], Some(&before.head))
            .unwrap();
        let trees = || work.run(&["ls-tree", "--full-tree", "refs/redshift/s1/trees"]);
        let one = trees().unwrap();
        work.keep("s1", &[&before.rules], None).unwrap();
        let all = trees().unwrap();
        assert!(one.lines().all(|tree| all.contains(tree)), "{one} in {all}");
        work.write("b.txt", "now\n");
        work.commit_all("second");
        let after = work.moment().unwrap();
        let saved = work.save("s1", "saved", &after).unwrap();
        assert_eq!(saved, "refs/redshift/s1/saved");
        let main = repository.moment().unwrap();
        work.went(&before);
        assert_eq!(repository.moment().unwrap(), main);

        repository
            .run(&["reflog", "expire", "--expire=now", "--all"])
            .unwrap();
        repository.run(&["gc", "-q", "--prune=now"]).unwrap();
        work.went(&after);
        work.went(&before);

        // They are nobody else's business.
        let branches = repository.run(&["branch", "--all"]).unwrap();
        assert!(!branches.contains("redshift"), "{branches}");
        let remote = repository.remote(parent);
        repository.run(&["push", "-q", "--all", "origin"]).unwrap();
        let there = repository.at(&remote);
        assert!(!there.run(&["show-ref"]).unwrap().contains("redshift"));

        let kept = || repository.run(&["for-each-ref", "refs/redshift"]).unwrap();
        work.release("s1", Some("saved")).unwrap();
        assert!(!kept().contains("saved"));
        assert!(kept().contains("s1/trees"));
        repository
            .remove_worktree(&made.root, "work", &made.base, true)
            .unwrap();
        repository.release("s1", None).unwrap();
        repository.release("s1", None).unwrap();
        assert_eq!(kept(), "");
    }

    #[test]
    fn the_folder_of_the_session_stays() {
        let Fixture { repository, .. } = &fixture();
        fs::remove_file(repository.folder.join("a.txt")).unwrap();
        let before = repository.moment().unwrap();
        repository.write("a.txt", "again\n");
        repository.went(&before);
        assert!(repository.folder.is_dir());
    }

    /// Where the test below has what the two sides share.
    const PLACE: &str = "REDSHIFT_TEST_PLACE";

    fn until(what: &str, is_so: impl Fn() -> bool) {
        let began = Instant::now();
        while !is_so() {
            assert!(began.elapsed() < Duration::from_secs(30), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn number(path: &Path) -> Option<i32> {
        fs::read_to_string(path).ok()?.trim().parse().ok()
    }

    #[test]
    fn git_has_the_lock_when_its_starter_is_killed_and_what_it_leaves_does_not() {
        let Fixture {
            repository, parent, ..
        } = &fixture();
        let place = parent.with_file_name("place");
        fs::create_dir(&place).unwrap();
        let (slow, goes_on) = (place.join("slow"), place.join("go on"));
        let (helper, git) = (place.join("helper"), place.join("git"));
        let script = format!(
            "#!/bin/sh\n/bin/sleep 120 >/dev/null 2>&1 </dev/null &\necho $PPID > '{}'\necho $! > '{}'\n\
             while [ ! -e '{}' ]; do /bin/sleep 0.05; done\ncat\n",
            git.display(),
            helper.display(),
            goes_on.display(),
        );
        fs::write(&slow, script).unwrap();
        fs::set_permissions(&slow, fs::Permissions::from_mode(0o755)).unwrap();
        repository.write("big.txt", "old\n");
        repository.write(".gitattributes", "big.txt filter=slow\n");
        repository.commit_all("old");
        // One that stays when Git has ended.
        for (name, value) in [("core.fsmonitor", "true"), ("gc.auto", "1")] {
            repository.run(&["config", name, value]).unwrap();
        }
        let smudge = format!("'{}'", slow.display());
        repository.write("big.txt", "new\n");
        repository
            .run(&["config", "filter.slow.smudge", &smudge])
            .unwrap();

        let mut starter = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "rewind::tests::goes_back_slowly", "--ignored"])
            .env(PLACE, &place)
            .current_dir(&repository.folder)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        until("the filter does not begin", || number(&helper).is_some());
        let is_free = || {
            let taken = SharedLock::try_take(&place.join("lock")).unwrap();
            taken.is_some()
        };
        assert!(!is_free());
        starter.kill().unwrap();
        starter.wait().unwrap();
        assert!(!is_free(), "Git still writes");
        fs::write(&goes_on, "").unwrap();
        until("Git has the lock for good", is_free);
        assert_eq!(repository.read("big.txt").as_deref(), Some("old\n"));
        let helper = number(&helper).unwrap();
        assert!(exists(helper), "what the filter left runs");
        tell(helper, Signal::Kill);
        let watches = repository.run(&["fsmonitor--daemon", "status"]);
        assert!(watches.is_ok(), "{watches:?}");
        repository.run(&["fsmonitor--daemon", "stop"]).unwrap();
    }

    #[test]
    #[ignore = "the test above runs and kills it"]
    fn goes_back_slowly() {
        let Some(place) = std::env::var_os(PLACE).map(PathBuf::from) else {
            return;
        };
        let lock = SharedLock::try_take(&place.join("lock")).unwrap().unwrap();
        let folder = std::env::current_dir().unwrap();
        let repository = Repository::new("git".into(), None, folder).with_lock(Arc::new(lock));
        let now = repository.moment().unwrap();
        let tree = repository.tree(&now.head).unwrap();
        let to = Moment {
            index: tree.clone(),
            tree,
            ..now.clone()
        };
        let _ = repository.go(&now, &to, Reach::Branch);
    }
}
