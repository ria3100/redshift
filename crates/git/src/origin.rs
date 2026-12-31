// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Telling a repository from others wherever its folder is, and having its worktrees find it again
//! after that was moved.

use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write as _};
use std::path::{Component, Path, PathBuf};

use crate::Repository;

/// Begins what the file `.git` of a worktree says.
const LINK: &str = "gitdir: ";

/// How a worktree and its repository find each other: the file `.git` of the worktree, and the file
/// `gitdir` of its entry in the repository.
struct Joint {
    link: PathBuf,
    old_link: String,
    new_link: String,
    back: PathBuf,
    old_back: String,
    new_back: String,
    entry: PathBuf,
}

/// Why a worktree cannot be connected.
struct Apart {
    why: io::Error,
    /// It was connected as far as can be told, until the project goes elsewhere.
    is_new: bool,
}

impl Repository {
    /// The commits without a parent that the one checked out goes back to. Git reads all of them for
    /// that, so it can take long.
    pub fn first_commits(&self) -> io::Result<Vec<String>> {
        let commits = self.run(&["rev-list", "--max-parents=0", "HEAD"])?;
        Ok(commits.lines().map(str::to_owned).collect())
    }

    /// Whether the repository itself has the commit; no remote is asked for it.
    pub fn knows(&self, commit: &str) -> bool {
        let mut command = self.command();
        command.env("GIT_NO_LAZY_FETCH", "1");
        command.args(["cat-file", "-e", &format!("{commit}^{{commit}}")]);
        command.output().is_ok_and(|output| output.status.success())
    }

    /// Has the worktree at `root` lead to this repository, which was moved from around `before`, the
    /// folder that a project had in it. Nothing changes unless that repository had the worktree and
    /// this one has it. `git worktree repair` would also change all others.
    pub fn rejoin(&self, root: &Path, before: &Path) -> io::Result<()> {
        let joint = self.joint(root, before).map_err(|apart| apart.why)?;
        let Joint {
            link, back, entry, ..
        } = &joint;
        let joined = replace(back, &joint.old_back, &joint.new_back)
            .and_then(|()| replace(link, &joint.old_link, &joint.new_link))
            .and_then(|()| self.at(root).is_at(entry));
        if joined.is_err() {
            replace(link, &joint.new_link, &joint.old_link)?;
            replace(back, &joint.new_back, &joint.old_back)?;
        }
        joined
    }

    /// Whether the worktree at `root` led to the repository around `before`, and [`Self::rejoin`]
    /// would refuse it. Changes nothing.
    pub fn cuts_off(&self, root: &Path, before: &Path) -> bool {
        self.joint(root, before).is_err_and(|apart| apart.is_new)
    }

    /// What has to be written to have the worktree lead here.
    fn joint(&self, root: &Path, before: &Path) -> Result<Joint, Apart> {
        let old = |why| Apart { why, is_new: false };
        let root = root.canonicalize().map_err(old)?;
        let link = root.join(".git");
        let old_link = read(&link).map_err(old)?;
        let to = old_link.strip_prefix(LINK).map(line);
        let to = to.ok_or_else(|| old(refused("its .git does not lead to a repository")))?;
        let from = plain(&root.join(to));
        let entry = self.entry_named(&from);
        let is_done = entry.as_ref().is_ok_and(|entry| *entry == from);
        if !is_done && !was_around(&from, before) {
            return Err(old(refused("it was in another repository")));
        }
        let new = |why| Apart {
            why,
            is_new: !is_done,
        };
        let entry = entry.map_err(new)?;
        let back = entry.join("gitdir");
        for file in [&link, &back] {
            if !file.symlink_metadata().map_err(new)?.is_file() {
                let why = format!("{} is no plain file", file.display());
                return Err(new(refused(&why)));
            }
        }
        let old_back = read(&back).map_err(new)?;
        // From where the repository was, or from here if this was cut off before.
        let leads = |from: &Path| {
            let to = plain(&from.join(line(&old_back))).canonicalize();
            to.is_ok_and(|to| to == link)
        };
        if !leads(&from) && !leads(&entry) {
            return Err(new(refused("the repository has another worktree there")));
        }
        let new_back = if Path::new(line(&old_back)).is_relative() {
            format!("{}\n", text(&relative(&entry, &link)).map_err(new)?)
        } else {
            old_back.clone()
        };
        let new_link = if Path::new(to).is_relative() {
            relative(&root, &entry)
        } else {
            entry.clone()
        };
        let new_link = format!("{LINK}{}\n", text(&new_link).map_err(new)?);
        Ok(Joint {
            link,
            old_link,
            new_link,
            back,
            old_back,
            new_back,
            entry,
        })
    }

    /// What this repository has under the name that a worktree had in another place.
    fn entry_named(&self, from: &Path) -> io::Result<PathBuf> {
        let name = from.file_name().ok_or(ErrorKind::InvalidData)?;
        let entry = self.shared_dir()?.join("worktrees").join(name);
        entry.canonicalize()
    }

    /// Whether Git finds the entry of a worktree from its folder, with its commit and its branch.
    fn is_at(&self, entry: &Path) -> io::Result<()> {
        let own = self.run(&["rev-parse", "--absolute-git-dir"])?;
        if Path::new(&own).canonicalize()? != entry {
            return Err(refused("Git finds another repository there"));
        }
        self.head()?;
        let head = read(&entry.join("HEAD"))?;
        let branch = line(&head).strip_prefix("ref: refs/heads/");
        if self.branch().as_deref() == branch {
            Ok(())
        } else {
            Err(refused("Git finds another branch there"))
        }
    }
}

fn refused(why: &str) -> io::Error {
    io::Error::other(why)
}

/// Whether the entry of a worktree was in a repository that `folder` was in.
fn was_around(entry: &Path, folder: &Path) -> bool {
    let mut above = entry.ancestors();
    let git = above.find(|path| path.file_name().is_some_and(|name| name == ".git"));
    let root = git.and_then(Path::parent);
    root.is_some_and(|root| real(folder).starts_with(root) || folder.starts_with(root))
}

/// Without links, as far as it is still there.
fn real(path: &Path) -> PathBuf {
    let there = path
        .ancestors()
        .find_map(|above| Some((above, above.canonicalize().ok()?)));
    there.map_or_else(
        || path.to_path_buf(),
        |(above, real)| real.join(path.strip_prefix(above).unwrap_or(Path::new(""))),
    )
}

/// The way from the folder `from` to `to`, neither of which has a link or `..` in it.
fn relative(from: &Path, to: &Path) -> PathBuf {
    let shared = from.components().zip(to.components());
    let shared = shared.take_while(|(one, other)| one == other).count();
    let up = from.components().skip(shared).map(|_| Component::ParentDir);
    up.chain(to.components().skip(shared)).collect()
}

fn line(text: &str) -> &str {
    text.trim_end_matches('\n')
}

fn text(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| ErrorKind::InvalidFilename.into())
}

fn read(file: &Path) -> io::Result<String> {
    std::fs::read_to_string(file)
}

/// Has the file say `new` instead of `old`, at once or not at all.
fn replace(file: &Path, old: &str, new: &str) -> io::Result<()> {
    let now = read(file)?;
    if now == new {
        return Ok(());
    }
    if now != old {
        return Err(refused("it was changed meanwhile"));
    }
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(format!(".redshift-{}", std::process::id()));
    let temporary = file.with_file_name(name);
    let written = (|| {
        let mut to = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        to.set_permissions(file.metadata()?.permissions())?;
        to.write_all(new.as_bytes())?;
        to.sync_all()?;
        std::fs::rename(&temporary, file)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// Without `..`, also where the folders are gone.
fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => drop(plain.pop()),
            Component::CurDir => {}
            other => plain.push(other),
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::tests::{Fixture, fixture};

    #[test]
    fn a_repository_is_known_by_its_first_commit() {
        let (one, other) = (fixture(), fixture());
        let first = one.repository.first_commits().unwrap();
        assert_eq!(first, [one.repository.head().unwrap()]);
        one.repository
            .run(&["commit", "-q", "--allow-empty", "-m", "second"])
            .unwrap();
        assert_eq!(one.repository.first_commits().unwrap(), first);
        assert!(one.repository.knows(&first[0]));
        other
            .repository
            .run(&["commit", "-q", "--amend", "-m", "another"])
            .unwrap();
        let theirs = other.repository.first_commits().unwrap();
        assert!(!one.repository.knows(&theirs[0]));
    }

    struct Moved {
        fixture: Fixture,
        /// Where the project was.
        before: PathBuf,
        /// The repository where it is now.
        repository: Repository,
        mine: PathBuf,
        theirs: PathBuf,
    }

    /// A repository with two worktrees that was moved after `prepare`.
    fn moved(is_relative: bool, prepare: impl FnOnce(&Path)) -> Moved {
        let fixture = fixture();
        let repository = &fixture.repository;
        let is_relative = is_relative.to_string();
        repository
            .run(&["config", "worktree.useRelativePaths", &is_relative])
            .unwrap();
        let add = |name| {
            let made = repository.add_worktree(&fixture.parent, name, &[]);
            made.unwrap().root
        };
        let (mine, theirs) = (add("mine"), add("theirs"));
        prepare(&mine);
        let shop = fixture.parent.with_file_name("shop");
        let now = fixture.parent.with_file_name("else/where");
        std::fs::create_dir_all(now.parent().unwrap()).unwrap();
        std::fs::rename(&shop, &now).unwrap();
        Moved {
            before: shop.join("sub"),
            repository: repository.at(&now.join("sub")),
            fixture,
            mine,
            theirs,
        }
    }

    impl Moved {
        fn entry(&self) -> PathBuf {
            let shared = self.repository.shared_dir().unwrap();
            shared.join("worktrees/mine")
        }

        /// What both sides say of the worktree.
        fn says(&self) -> [String; 2] {
            [self.mine.join(".git"), self.entry().join("gitdir")].map(|file| read(&file).unwrap())
        }

        fn rejoin(&self) -> io::Result<()> {
            self.repository.rejoin(&self.mine, &self.before)
        }

        fn cuts_off(&self) -> bool {
            self.repository.cuts_off(&self.mine, &self.before)
        }

        /// It is refused, and all is as it was.
        fn stays(&self) {
            let says = self.says();
            self.rejoin().unwrap_err();
            assert_eq!(self.says(), says);
            self.leaves_nothing();
        }

        fn leaves_nothing(&self) {
            for folder in [&self.mine, &self.entry()] {
                let names = std::fs::read_dir(folder).unwrap();
                let mut names = names.map(|entry| entry.unwrap().file_name());
                assert!(!names.any(|name| name.to_string_lossy().contains(".redshift-")));
            }
        }
    }

    #[test]
    fn a_worktree_finds_its_repository_again_and_no_other_is_touched() {
        for is_relative in [false, true] {
            let moved = moved(is_relative, |_| {});
            let theirs = || read(&moved.theirs.join(".git")).unwrap();
            let before = theirs();
            let mine = moved.repository.at(&moved.mine);
            assert!(mine.head().is_err());
            let says = moved.says();
            assert!(!moved.cuts_off());
            assert_eq!(moved.says(), says, "it only looks");
            moved.rejoin().unwrap();
            assert_eq!(mine.branch().as_deref(), Some("mine"));
            assert_eq!(theirs(), before);
            let says = moved.says();
            let paths = [says[0].strip_prefix(LINK).unwrap(), &*says[1]];
            assert_eq!(
                paths.map(|path| Path::new(path).is_relative()),
                [is_relative; 2]
            );
            moved.leaves_nothing();
            moved.rejoin().unwrap();
            assert_eq!(moved.says(), says, "it was done");
            let worktrees = ["worktree", "list", "--porcelain"];
            let listed = moved.repository.run(&worktrees).unwrap();
            assert!(listed.contains(moved.mine.to_str().unwrap()), "{listed}");
        }
    }

    #[test]
    fn what_was_cut_off_between_both_files_can_be_done_again() {
        let moved = moved(true, |_| {});
        let before = moved.says();
        moved.rejoin().unwrap();
        let after = moved.says();
        assert_ne!(before[1], after[1]);
        std::fs::write(moved.mine.join(".git"), &before[0]).unwrap();
        moved.rejoin().unwrap();
        assert_eq!(moved.says(), after);
    }

    #[test]
    fn a_worktree_that_git_cannot_read_after_all_stays_as_it_was() {
        for is_relative in [false, true] {
            let moved = moved(is_relative, |_| {});
            std::fs::write(moved.entry().join("HEAD"), "ref: refs/heads/none\n").unwrap();
            assert!(!moved.cuts_off(), "it was broken before");
            moved.stays();
        }
    }

    #[test]
    fn a_worktree_that_was_elsewhere_stays_as_it_is() {
        let one = moved(false, |_| {});
        let before = one.fixture.parent.with_file_name("other");
        let says = one.says();
        assert!(
            one.repository
                .rejoin(&one.mine, &before.join("sub"))
                .is_err()
        );
        assert_eq!(one.says(), says);
        assert!(!one.repository.cuts_off(&one.mine, &before.join("sub")));

        let broken = moved(false, |mine| {
            std::fs::write(mine.join(".git"), "nothing\n").unwrap();
        });
        assert!(!broken.cuts_off());
        broken.stays();

        let linked = moved(false, |mine| {
            std::fs::rename(mine.join(".git"), mine.join("link")).unwrap();
            std::os::unix::fs::symlink("link", mine.join(".git")).unwrap();
        });
        assert!(linked.cuts_off(), "Git read it");
        linked.stays();

        let other = moved(false, |_| {});
        std::fs::write(
            other.entry().join("gitdir"),
            format!("{}\n", other.theirs.join(".git").display()),
        )
        .unwrap();
        assert!(other.cuts_off());
        other.stays();
    }

    #[test]
    fn a_copy_of_the_repository_or_another_one_changes_nothing() {
        let moved = moved(false, |_| {});
        let at = moved.fixture.parent.with_file_name("clone");
        let from = moved.repository.folder.parent().unwrap();
        let (from, to) = (from.to_str().unwrap(), at.to_str().unwrap());
        moved.repository.run(&["clone", "-q", from, to]).unwrap();
        let copy = moved.repository.at(&at);
        let other = fixture();
        let add = |repository: &Repository, parent: &Path| {
            repository.add_worktree(parent, "mine", &[]).unwrap();
        };
        let says = moved.says();
        for has_same_name in [false, true] {
            if has_same_name {
                add(&other.repository, &other.parent);
                add(&copy, &at.with_file_name("of-clone"));
            }
            for repository in [&copy, &other.repository] {
                assert!(repository.cuts_off(&moved.mine, &moved.before));
                assert!(repository.rejoin(&moved.mine, &moved.before).is_err());
                assert_eq!(moved.says(), says);
            }
        }
    }
}
