// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the changes panel shows: the files that differ between two states of the folder that the
//! selected session works in.

use std::path::{Path, PathBuf};

use redshift_core::detail::PatchHunk;
use redshift_core::errand::{Changed, Given, Scope};
use redshift_core::workspace::Side;
use redshift_git::{FileDiff, Known, LineKind, Repository, Start};
use redshift_os::on_main;

use redshift_protocol::contract::{ChangesScope, ChangesState};

/// What to compare, independent of the app's state.
pub(crate) enum Compare {
    Uncommitted(Known),
    Branch(Known),
    Turn { before: String, after: String },
}

pub(crate) struct Loaded {
    pub(crate) state: ChangesState,
    pub(crate) base: Option<String>,
    pub(crate) files: Vec<FileDiff>,
    /// Where there are changes, if there are none here.
    pub(crate) elsewhere: Option<ChangesScope>,
}

impl Loaded {
    fn nothing(state: ChangesState) -> Self {
        Self {
            state,
            base: None,
            files: Vec::new(),
            elsewhere: None,
        }
    }
}

pub(crate) struct Changes {
    pub(crate) scope: ChangesScope,
    /// The session whose turn `scope` names, if it names one.
    turn_of: Option<String>,
    /// The session that `loaded` is of.
    pub(crate) session: Option<String>,
    pub(crate) loaded: Loaded,
    /// The session and scope being read now.
    pub(crate) reading: Option<(String, ChangesScope)>,
    /// Something changed since the reading began.
    pub(crate) stale: bool,
}

impl Default for Changes {
    fn default() -> Self {
        Self {
            scope: ChangesScope::Uncommitted,
            turn_of: None,
            session: None,
            loaded: Loaded::nothing(ChangesState::NoSession),
            reading: None,
            stale: false,
        }
    }
}

impl Changes {
    /// Shows `scope` of the session from now on.
    pub(crate) fn choose(&mut self, scope: ChangesScope, session: Option<String>) {
        let is_turn = matches!(scope, ChangesScope::Turn { .. });
        self.turn_of = session.clone().filter(|_| is_turn);
        self.scope = scope;
        self.clear(session, ChangesState::Loading);
    }

    /// The turn to show, if it is one of the session.
    pub(crate) fn turn_in(&self, session: &str) -> Option<u32> {
        match self.scope {
            ChangesScope::Turn { id } if self.turn_of.as_deref() == Some(session) => Some(id),
            _ => None,
        }
    }

    pub(crate) fn leave_turn(&mut self) {
        if matches!(self.scope, ChangesScope::Turn { .. }) {
            self.scope = ChangesScope::Uncommitted;
            self.turn_of = None;
        }
    }

    /// Forgets the files; `state` says why there are none.
    pub(crate) fn clear(&mut self, session: Option<String>, state: ChangesState) {
        self.session = session;
        self.loaded = Loaded::nothing(state);
    }

    /// The text of lines `first` to `last` of a file, as far as they are in the panel.
    pub(crate) fn excerpt(&self, path: &str, side: Side, first: u32, last: u32) -> String {
        let lines: Vec<&str> = self
            .loaded
            .files
            .iter()
            .filter(|file| file.path == path)
            .flat_map(|file| &file.hunks)
            .flat_map(|hunk| &hunk.lines)
            .filter(|line| {
                match side {
                    Side::Old => line.old,
                    Side::New => line.new,
                }
                .is_some_and(|number| (first..=last).contains(&number))
            })
            .map(|line| line.text.as_str())
            .collect();
        lines.join("\n")
    }
}

/// Reads the changes on a thread; `report` runs on the main thread.
pub(crate) fn read(
    folder: PathBuf,
    compare: Compare,
    report: impl FnOnce(Loaded) + Send + 'static,
) {
    std::thread::spawn(move || {
        let loaded = load(&folder, &compare);
        on_main(move || report(loaded));
    });
}

/// What a bot is given: what is not committed, or else what the branch has. Not on the main thread.
pub(crate) fn given(folder: &Path, known: &Known) -> Given {
    let repository = crate::work::repository(folder).filter(Repository::is_repository);
    let Some(repository) = repository else {
        return Given::default();
    };
    let start = repository.start(known);
    let base = start.as_ref().and_then(|start| start.name.clone());
    let trees = || Ok((repository.head_tree()?, repository.snapshot()?));
    let Ok((head, now)): std::io::Result<_> = trees() else {
        return Given::default();
    };
    let fork = start.and_then(|start| repository.fork_tree(&start).ok());
    let commits = fork.as_ref().is_some_and(|fork| *fork != head);
    let (scope, from) = match fork {
        _ if now != head => (Scope::Uncommitted { commits, base }, head),
        Some(fork) if commits => (Scope::Branch { base }, fork),
        _ => return Given::new(Scope::Nothing, Vec::new()),
    };
    match repository.diff(&from, &now) {
        Ok(files) => Given::new(scope, files.into_iter().map(changed).collect()),
        Err(_) => Given::default(),
    }
}

fn changed(file: FileDiff) -> Changed {
    let hunks = file.hunks.into_iter().map(|hunk| {
        let first = |number: fn(&redshift_git::DiffLine) -> Option<u32>| {
            hunk.lines.iter().find_map(number).unwrap_or_default()
        };
        let lines = hunk.lines.iter().map(|line| {
            let sign = match line.kind {
                LineKind::Same => ' ',
                LineKind::Added => '+',
                LineKind::Removed => '-',
            };
            format!("{sign}{}", line.text)
        });
        PatchHunk {
            old: first(|line| line.old),
            new: first(|line| line.new),
            lines: lines.collect(),
        }
    });
    Changed {
        hunks: hunks.collect(),
        path: file.path,
        added: file.added,
        removed: file.removed,
        cut: file.cut,
    }
}

/// Whether what is committed differs from what the branch began from.
fn has_commits(repository: &Repository, start: &Start) -> bool {
    let trees = repository
        .fork_tree(start)
        .and_then(|fork| Ok((fork, repository.head_tree()?)));
    trees.is_ok_and(|(fork, head)| fork != head)
}

fn load(folder: &Path, compare: &Compare) -> Loaded {
    let Some(repository) = crate::work::repository(folder).filter(Repository::is_repository) else {
        return Loaded::nothing(ChangesState::NoRepository);
    };
    let nothing_known = Known::default();
    let start = repository.start(match compare {
        Compare::Uncommitted(known) | Compare::Branch(known) => known,
        Compare::Turn { .. } => &nothing_known,
    });
    let base = start.as_ref().and_then(|start| start.name.clone());
    let result = match compare {
        Compare::Uncommitted(_) => repository
            .head_tree()
            .and_then(|from| Ok((from, repository.snapshot()?))),
        Compare::Turn { before, after } => Ok((before.clone(), after.clone())),
        Compare::Branch(_) => {
            let Some(start) = &start else {
                return Loaded::nothing(ChangesState::NoBase);
            };
            repository
                .fork_tree(start)
                .and_then(|from| Ok((from, repository.snapshot()?)))
        }
    }
    .and_then(|(from, to)| repository.diff(&from, &to));
    match result {
        Ok(files) => Loaded {
            state: ChangesState::Ready,
            base,
            elsewhere: start
                .filter(|_| files.is_empty() && matches!(compare, Compare::Uncommitted(_)))
                .filter(|start| has_commits(&repository, start))
                .map(|_| ChangesScope::Branch),
            files,
        },
        Err(error) => Loaded {
            base,
            ..Loaded::nothing(ChangesState::Failed {
                text: error.to_string(),
            })
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::tests::{Fixture, git};

    const ELSEWHERE: Option<ChangesScope> = Some(ChangesScope::Branch);

    fn uncommitted(folder: &Path) -> Loaded {
        load(folder, &Compare::Uncommitted(Known::default()))
    }

    #[test]
    fn what_was_committed_to_the_branch_is_offered_once_nothing_else_is_left() {
        let fixture = Fixture::new();
        let folder = fixture.folder.join("shop");
        git(&folder, &["switch", "-q", "-c", "work"]);
        assert_eq!(uncommitted(&folder).elsewhere, None, "nothing was done");

        std::fs::write(folder.join("a.rs"), "a\n").unwrap();
        let loaded = uncommitted(&folder);
        assert_eq!((loaded.files.len(), loaded.elsewhere), (1, None));

        git(&folder, &["add", "a.rs"]);
        git(&folder, &["commit", "-q", "-m", "two"]);
        let loaded = uncommitted(&folder);
        assert_eq!((loaded.files.len(), loaded.elsewhere), (0, ELSEWHERE));
        let branch = load(&folder, &Compare::Branch(Known::default()));
        assert_eq!((branch.files.len(), branch.elsewhere), (1, None));

        std::fs::write(folder.join("b.rs"), "b\n").unwrap();
        assert_eq!(uncommitted(&folder).elsewhere, None, "there is more here");
    }

    #[test]
    fn a_branch_without_changes_of_its_own_is_not_offered() {
        let fixture = Fixture::new();
        let folder = fixture.folder.join("shop");
        std::fs::write(folder.join("a.rs"), "a\n").unwrap();
        git(&folder, &["add", "a.rs"]);
        git(&folder, &["commit", "-q", "-m", "two"]);
        let loaded = uncommitted(&folder);
        assert!(loaded.files.is_empty(), "on the main branch");
        assert_eq!(loaded.elsewhere, None);

        git(&folder, &["switch", "-q", "-c", "work"]);
        git(&folder, &["commit", "-q", "--allow-empty", "-m", "three"]);
        assert_eq!(uncommitted(&folder).elsewhere, None, "no file differs");
    }

    #[test]
    fn what_the_branch_is_known_to_begin_from_decides() {
        let fixture = Fixture::new();
        let folder = fixture.folder.join("shop");
        for (branch, file) in [("next", "a.rs"), ("work", "b.rs")] {
            git(&folder, &["switch", "-q", "-c", branch]);
            std::fs::write(folder.join(file), "x\n").unwrap();
            git(&folder, &["add", file]);
            git(&folder, &["commit", "-q", "-m", file]);
        }
        let from = |base: &str| {
            let pull = redshift_git::PullBranch {
                branch: "work".into(),
                base: base.into(),
                head: String::new(),
                repository: "o/r".into(),
            };
            let known = Known {
                pull: Some(pull),
                made: None,
            };
            load(&folder, &Compare::Uncommitted(known))
        };
        let loaded = from("next");
        assert_eq!(
            (loaded.base.as_deref(), loaded.elsewhere),
            (Some("next"), ELSEWHERE)
        );
        assert_eq!(from("work").elsewhere, None, "nothing since there");
    }
}
