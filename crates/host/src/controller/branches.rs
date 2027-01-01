// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The branch that the worktree of a session begins at, which the user can choose until then.

use std::path::PathBuf;

use redshift_core::text::visible;
use redshift_core::workspace::{Place, Session, StartPoint};
use redshift_git::Branches;
use redshift_os::on_main;

use super::screen::{Screen, ScreenId};
use super::{State, refresh_soon, with};
use crate::work;
use redshift_protocol::contract::{BranchItem, BranchList, BranchStart};

/// Branches that are shown at once.
const MAX_BRANCHES: usize = 200;

/// The branches that a screen lists.
#[derive(Debug, Default)]
pub(super) struct Listing {
    query: String,
    /// `None` until they were read.
    found: Option<Branches>,
}

impl State {
    /// The session, if it can still be chosen where it works, and the folder of its project.
    pub(super) fn unsettled(&self, session: &str) -> Option<(&Session, PathBuf)> {
        let entry = self.workspace.session(session)?;
        let project = self.workspace.project(&entry.project)?;
        (!entry.has_begun() && entry.place.is_open()).then(|| (entry, project.path.clone()))
    }

    pub(super) fn list_branches(&mut self, at: ScreenId, session: &str, query: Option<String>) {
        let project = self.unsettled(session).map(|(_, project)| project);
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let branches = &mut screen.visit_mut(session).branches;
        let (Some(query), Some(project)) = (query, project) else {
            *branches = None;
            return;
        };
        if let Some(listing) = branches {
            listing.query = query;
            return;
        }
        *branches = Some(Listing { query, found: None });
        let owner = session.to_owned();
        work::spawn(move || {
            let found = work::repository(&project).and_then(|git| git.branches().ok());
            on_main(move || {
                with(|state| {
                    let screen = state.screens.get_mut(at)?;
                    let listing = screen.visit_mut(&owner).branches.as_mut()?;
                    listing.found = Some(found.unwrap_or_default());
                    Some(())
                });
                refresh_soon();
            });
        });
    }

    /// Only what the screen was offered counts.
    pub(super) fn set_start(&mut self, at: ScreenId, session: &str, start: &BranchStart) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let Some(listing) = screen.visit_mut(session).branches.take() else {
            return;
        };
        let found = listing.found.unwrap_or_default();
        let starts_at = match start {
            BranchStart::LatestMain {} => None,
            BranchStart::Current {} => Some(StartPoint::Current),
            BranchStart::Local { branch } if found.local.contains(branch) => {
                Some(StartPoint::Local {
                    branch: branch.clone(),
                })
            }
            BranchStart::Remote { remote, branch }
                if (found.remote.iter())
                    .any(|known| known.remote == *remote && known.name == *branch) =>
            {
                Some(StartPoint::Remote {
                    remote: remote.clone(),
                    branch: branch.clone(),
                })
            }
            BranchStart::Local { .. } | BranchStart::Remote { .. } => return,
        };
        if self.unsettled(session).is_some()
            && let Some(entry) = self.workspace.session_mut(session)
        {
            entry.place = Place::NewWorktree;
            entry.starts_at = starts_at;
        }
    }

    /// What the user chose for the session's worktree to begin at, if anything.
    pub(super) fn start_name(&self, session: &str) -> Option<String> {
        let (entry, project) = self.unsettled(session)?;
        let name = match entry.starts_at.as_ref()? {
            StartPoint::Current => self.branches.get(&project)?.clone(),
            StartPoint::Local { branch } => branch.clone(),
            StartPoint::Remote { remote, branch } => format!("{remote}/{branch}"),
            StartPoint::Pull { pull } => format!("#{}", pull.number),
        };
        Some(visible(&name).into_owned())
    }

    /// The latest main branch, what is checked out, the branches here and those that are only at a
    /// remote, as far as the query is in their names.
    pub(super) fn branch_list(&self, screen: &Screen, session: &str) -> Option<BranchList> {
        let listing = screen.visit(session)?.branches.as_ref()?;
        let (entry, project) = self.unsettled(session)?;
        let latest = self.latest_mains.get(&project);
        let current = self.branches.get(&project);
        let chosen = match &entry.starts_at {
            None if latest.is_some() => Some(BranchStart::LatestMain {}),
            None | Some(StartPoint::Current) => Some(BranchStart::Current {}),
            Some(StartPoint::Local { branch }) => Some(BranchStart::Local {
                branch: branch.clone(),
            }),
            Some(StartPoint::Remote { remote, branch }) => Some(BranchStart::Remote {
                remote: remote.clone(),
                branch: branch.clone(),
            }),
            Some(StartPoint::Pull { .. }) => None,
        };
        let found = listing.found.iter();
        let local = found.clone().flat_map(|found| &found.local);
        let remote = found.flat_map(|found| &found.remote);
        let all = (latest.map(|name| (BranchStart::LatestMain {}, name.clone())))
            .into_iter()
            .chain(current.map(|name| (BranchStart::Current {}, name.clone())))
            .chain(local.filter(|name| Some(*name) != current).map(|name| {
                let branch = name.clone();
                (BranchStart::Local { branch }, name.clone())
            }))
            .chain(
                remote
                    .map(|branch| {
                        let start = BranchStart::Remote {
                            remote: branch.remote.clone(),
                            branch: branch.name.clone(),
                        };
                        (start, branch.to_string())
                    })
                    .filter(|(_, name)| Some(name) != latest),
            );
        let query = listing.query.to_lowercase();
        let has_all = |name: &str| {
            let name = name.to_lowercase();
            query.split_whitespace().all(|word| name.contains(word))
        };
        let mut items: Vec<BranchItem> = all
            .filter(|(_, name)| has_all(name))
            .take(MAX_BRANCHES + 1)
            .map(|(start, name)| BranchItem {
                is_chosen: chosen.as_ref() == Some(&start),
                start,
                name: visible(&name).into_owned(),
            })
            .collect();
        let is_cut = items.len() > MAX_BRANCHES;
        items.truncate(MAX_BRANCHES);
        Some(BranchList {
            query: listing.query.clone(),
            items,
            is_loading: listing.found.is_none(),
            is_cut,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_git::RemoteBranch;
    use redshift_protocol::contract::WorktreeNote;

    use super::super::testing::with_sessions;
    use super::super::{From, Message};
    use super::*;
    use crate::work::{Prepared, Preparing};

    const AT: ScreenId = ScreenId::WINDOW;

    /// A project on `work`, whose main branch at the remote is known.
    fn state() -> (State, PathBuf, PathBuf) {
        let (mut state, data) = with_sessions();
        let project = state.workspace.projects[0].path.clone();
        state.branches.insert(project.clone(), "work".into());
        let main = "origin/main".to_owned();
        state.latest_mains.insert(project.clone(), main);
        (state, project, data)
    }

    fn lists(state: &mut State, query: &str) {
        let at_origin = |name: &str| RemoteBranch {
            remote: "origin".into(),
            name: name.into(),
        };
        let found = Branches {
            local: ["work", "main", "Fix/one"].map(str::to_owned).to_vec(),
            remote: ["main", "fix/two"].map(at_origin).to_vec(),
        };
        let screen = state.screens.get_mut(AT).unwrap();
        screen.visit_mut("a").branches = Some(Listing {
            query: query.into(),
            found: Some(found),
        });
    }

    fn list(state: &State) -> BranchList {
        state
            .branch_list(state.screens.get(AT).unwrap(), "a")
            .unwrap()
    }

    fn names(state: &State) -> Vec<String> {
        list(state)
            .items
            .into_iter()
            .map(|item| item.name)
            .collect()
    }

    fn chosen(state: &State) -> Vec<BranchStart> {
        let items = list(state).items.into_iter();
        items
            .filter(|item| item.is_chosen)
            .map(|item| item.start)
            .collect()
    }

    fn local(branch: &str) -> BranchStart {
        BranchStart::Local {
            branch: branch.into(),
        }
    }

    #[test]
    fn what_a_session_is_shown_with_hides_nothing() {
        let (mut state, project, data) = state();
        let hidden = |text: &str| format!("{text}\u{202E}");
        state.branches.insert(project.clone(), hidden("work"));
        state.latest_mains.insert(project, hidden("origin/main"));
        let entry = state.workspace.session_mut("a").unwrap();
        entry.model = Some(hidden("large"));
        state.lives.get_mut("a").unwrap().note = Some(hidden("It begins at work"));
        let screen = state.screens.get(AT).unwrap();
        let header = state.chat(screen).session.unwrap();
        assert_eq!(header.branch.unwrap(), "work⟨U+202E⟩");
        assert_eq!(header.latest_main.unwrap(), "origin/main⟨U+202E⟩");
        assert_eq!(header.model_name, "large⟨U+202E⟩");
        let text = "It begins at work⟨U+202E⟩".into();
        assert_eq!(header.worktree_note, Some(WorktreeNote::Told { text }));
        let sidebar = state.sidebar(screen);
        let mut items = sidebar.projects[0].sessions.iter();
        let item = items.find(|item| item.id == "a").unwrap();
        assert_eq!(item.branch.as_deref(), Some("work⟨U+202E⟩"));
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn the_latest_main_branch_comes_first_and_is_chosen() {
        let (mut state, project, data) = state();
        lists(&mut state, "");
        let all = ["origin/main", "work", "main", "Fix/one", "origin/fix/two"];
        assert_eq!(names(&state), all);
        assert_eq!(chosen(&state), [BranchStart::LatestMain {}]);
        lists(&mut state, "FIX o");
        assert_eq!(names(&state), ["Fix/one", "origin/fix/two"]);
        lists(&mut state, "none");
        assert_eq!(names(&state).len(), 0);
        state.latest_mains.remove(&project);
        lists(&mut state, "");
        assert_eq!(names(&state)[0], "work", "there is no remote");
        assert_eq!(chosen(&state), [BranchStart::Current {}]);
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn only_what_is_offered_can_be_chosen_before_the_session_begins() {
        let (mut state, _, data) = state();
        let start = |state: &State| state.workspace.session("a").unwrap().starts_at.clone();
        state.set_start(AT, "a", &local("main"));
        assert_eq!(start(&state), None, "nothing is offered");
        lists(&mut state, "");
        state.set_start(AT, "a", &local("gone"));
        assert_eq!(start(&state), None);
        lists(&mut state, "");
        state.set_start(AT, "a", &local("main"));
        assert_eq!(state.start_name("a").as_deref(), Some("main"));
        assert_eq!(
            state.workspace.session("a").unwrap().place,
            Place::NewWorktree
        );
        let screen = state.screens.get(AT).unwrap();
        assert!(state.branch_list(screen, "a").is_none(), "it is closed");
        lists(&mut state, "");
        assert_eq!(chosen(&state), [local("main")]);
        state.set_start(AT, "a", &BranchStart::LatestMain {});
        assert_eq!(start(&state), None);
        lists(&mut state, "");
        state.workspace.session_mut("a").unwrap().started = true;
        state.set_start(AT, "a", &local("main"));
        assert_eq!(start(&state), None, "it has begun");
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_choice_and_the_message_stay_until_the_worktree_is_made() {
        let (mut state, project, data) = state();
        let start = Some(StartPoint::Current);
        let entry = state.workspace.session_mut("a").unwrap();
        (entry.place, entry.starts_at) = (Place::NewWorktree, start.clone());
        let agent = state.agent_of("a").unwrap();
        let mut prepared = |prepared: Prepared| {
            let live = state.lives.get_mut("a").unwrap();
            let message = Message::new(From::User, agent, "do", &[]);
            live.waiting = vec![message];
            live.preparing = Some(Preparing::idle(1));
            state.prepared("a", 1, project.clone(), "a", prepared);
            let entry = state.workspace.session("a").unwrap();
            let unheard = state.lives["a"].unheard.len();
            (entry.starts_at.clone(), entry.has_begun(), unheard)
        };
        let failed = prepared(Prepared {
            problem: Some("no".into()),
            ..Prepared::default()
        });
        assert_eq!(failed, (start, false, 1));
        let made = prepared(Prepared {
            place: Some(Place::Folder),
            problem: Some("the setup failed".into()),
            ..Prepared::default()
        });
        assert_eq!(made, (None, false, 1));
        std::fs::remove_dir_all(&data).unwrap();
    }
}
