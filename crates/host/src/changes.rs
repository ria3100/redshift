// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the changes panel shows: the files that differ between two states of the folder that the
//! selected session works in.

use std::path::{Path, PathBuf};

use redshift_core::detail::PatchHunk;
use redshift_core::draft::Remark;
use redshift_core::errand::{Changed, Given, Scope};
use redshift_core::text::visible;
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
    /// The comments being written that were looked at, each with whether its lines were others.
    pub(crate) begun: Vec<(Begun, bool)>,
}

/// What a comment being written is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Begun {
    path: String,
    first: u32,
    last: u32,
    /// The lines as they showed when it was begun.
    code: String,
}

impl Begun {
    /// `None` for lines that were removed, which do not change any more, and if it is not known how
    /// they were.
    pub(crate) fn of(path: &str, side: Side, remark: &Remark) -> Option<Self> {
        Some(Self {
            path: path.to_owned(),
            first: remark.first,
            last: remark.last,
            code: remark.code.clone().filter(|_| side == Side::New)?,
        })
    }

    /// Whether the lines are still there in the file.
    fn is_in(&self, file: &[String]) -> bool {
        let position = |number: u32| usize::try_from(number).ok();
        let range = position(self.first)
            .and_then(|first| first.checked_sub(1))
            .zip(position(self.last));
        let Some(lines) = range.and_then(|(from, to)| file.get(from..to)) else {
            return false;
        };
        // Those between two hunks did not show.
        let mut lines = lines.iter();
        let mut code = self.code.split('\n');
        code.all(|line| lines.any(|other| visible(other) == line))
    }
}

impl Loaded {
    fn nothing(state: ChangesState) -> Self {
        Self {
            state,
            base: None,
            files: Vec::new(),
            elsewhere: None,
            begun: Vec::new(),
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

    /// Whether the lines of `begun` are others in the folder now, as far as that is known.
    pub(crate) fn is_outdated(&self, begun: &Begun) -> bool {
        if let Some((_, differs)) = self.loaded.begun.iter().find(|(other, _)| other == begun) {
            return *differs;
        }
        if matches!(self.scope, ChangesScope::Turn { .. }) {
            return false;
        }
        let now = self.excerpt(&begun.path, Side::New, begun.first, begun.last);
        !now.is_empty() && visible(&now) != begun.code
    }
}

/// Reads the changes on a thread; `report` runs on the main thread.
pub(crate) fn read(
    folder: PathBuf,
    compare: Compare,
    begun: Vec<Begun>,
    report: impl FnOnce(Loaded) + Send + 'static,
) {
    std::thread::spawn(move || {
        let loaded = load(&folder, &compare, begun);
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

fn load(folder: &Path, compare: &Compare, begun: Vec<Begun>) -> Loaded {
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
    .and_then(|(from, to)| Ok((repository.diff(&from, &to)?, to)));
    match result {
        Ok((files, to)) => Loaded {
            state: ChangesState::Ready,
            base,
            elsewhere: start
                .filter(|_| files.is_empty() && matches!(compare, Compare::Uncommitted(_)))
                .filter(|start| has_commits(&repository, start))
                .map(|_| ChangesScope::Branch),
            files,
            begun: match compare {
                Compare::Uncommitted(_) | Compare::Branch(_) => look_at(begun, &repository, &to),
                Compare::Turn { .. } if begun.is_empty() => Vec::new(),
                Compare::Turn { .. } => repository
                    .snapshot()
                    .map_or_default(|now| look_at(begun, &repository, &now)),
            },
        },
        Err(error) => Loaded {
            base,
            ..Loaded::nothing(ChangesState::Failed {
                text: error.to_string(),
            })
        },
    }
}

/// Compares the lines with those in `tree`.
fn look_at(begun: Vec<Begun>, repository: &Repository, tree: &str) -> Vec<(Begun, bool)> {
    let look = |begun: Begun| {
        let file = repository.lines(tree, &begun.path);
        let is_there = file.is_some_and(|file| begun.is_in(&file));
        (begun, !is_there)
    };
    begun.into_iter().map(look).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::tests::{Fixture, git};

    #[test]
    fn lines_that_a_comment_was_begun_at_are_compared_with_the_folder() {
        let fixture = Fixture::new();
        let folder = fixture.folder.join("shop");
        let lines: Vec<String> = (1..=30).map(|number| format!("line {number}")).collect();
        let write =
            |text: String| std::fs::write(folder.join("a.rs"), format!("{text}\n")).unwrap();
        write(lines.join("\n"));
        git(&folder, &["add", "a.rs"]);
        git(&folder, &["commit", "-qm", "a"]);

        let about = |first, last, code: &str| {
            let remark = Remark {
                first,
                last,
                code: Some(code.into()),
                text: "why".into(),
                mentions: Vec::new(),
            };
            Begun::of("a.rs", Side::New, &remark).unwrap()
        };
        let changes = |compare: &Compare, begun: &Begun| Changes {
            loaded: load(&folder, compare, vec![begun.clone()]),
            ..Changes::default()
        };
        let uncommitted = Compare::Uncommitted(Known::default());
        let differs = |begun: &Begun| changes(&uncommitted, begun).is_outdated(begun);
        assert!(!differs(&about(2, 3, "line 2\nline 3")), "nothing shows");
        assert!(!differs(&about(2, 20, "line 2\nline 20")), "two hunks");
        assert!(differs(&about(30, 31, "line 30\nline 31")), "too short");
        assert!(differs(&about(0, 0, "")));

        write(format!("line 0\n{}", lines.join("\n")));
        let moved = about(2, 2, "line 2");
        assert!(differs(&moved));
        let head = crate::work::repository(&folder)
            .unwrap()
            .head_tree()
            .unwrap();
        let turn = Compare::Turn {
            before: head.clone(),
            after: head,
        };
        assert!(changes(&turn, &moved).is_outdated(&moved));
        assert!(!changes(&turn, &about(2, 2, "line 1")).is_outdated(&about(2, 2, "line 1")));

        let hidden = about(1, 1, "a⟨U+202E⟩b");
        write("a\u{202e}b\r".into());
        assert!(!differs(&hidden), "as it shows");
        std::fs::remove_file(folder.join("a.rs")).unwrap();
        assert!(differs(&hidden));
    }

    #[test]
    fn what_was_not_compared_yet_goes_by_what_shows() {
        let fixture = Fixture::new();
        let folder = fixture.folder.join("shop");
        std::fs::write(folder.join("a.rs"), "new\n").unwrap();
        let changes = Changes {
            loaded: uncommitted(&folder),
            ..Changes::default()
        };
        let remark = |code: &str| Remark {
            first: 1,
            last: 1,
            code: Some(code.into()),
            text: String::new(),
            mentions: Vec::new(),
        };
        let about = |code| Begun::of("a.rs", Side::New, &remark(code)).unwrap();
        assert!(changes.is_outdated(&about("old")));
        assert!(!changes.is_outdated(&about("new")));
        assert_eq!(Begun::of("a.rs", Side::Old, &remark("old")), None);
    }

    const ELSEWHERE: Option<ChangesScope> = Some(ChangesScope::Branch);

    fn uncommitted(folder: &Path) -> Loaded {
        load(folder, &Compare::Uncommitted(Known::default()), Vec::new())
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
        let branch = load(&folder, &Compare::Branch(Known::default()), Vec::new());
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
            load(&folder, &Compare::Uncommitted(known), Vec::new())
        };
        let loaded = from("next");
        assert_eq!(
            (loaded.base.as_deref(), loaded.elsewhere),
            (Some("next"), ELSEWHERE)
        );
        assert_eq!(from("work").elsewhere, None, "nothing since there");
    }
}
