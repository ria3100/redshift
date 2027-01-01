// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The pull request that a session begins with, which the user can choose until then. Nothing is
//! fetched or run before the first message.

use std::path::PathBuf;

use redshift_core::id::new_id;
use redshift_core::start::{Home, PullStart};
use redshift_core::text::visible;
use redshift_core::watch::Ended;
use redshift_core::workspace::{Place, Session, StartPoint};

use super::question::About;
use super::screen::{Screen, ScreenId};
use super::{State, after, refresh_soon, with};
use crate::github::Trouble;
use crate::snapshot::{trouble_item, with_tilde};
use crate::start::{Found, Heard, find};
use crate::work;
use redshift_protocol::contract::{PickItem, PickMiss, PullPick, PullState};
use redshift_protocol::message::Question;

/// Seconds without typing before GitHub is asked.
const REST: f64 = 0.4;

/// The pull requests that a screen lists.
#[derive(Debug)]
pub(super) struct Pick {
    id: String,
    query: String,
    /// What GitHub is being asked. It is asked one thing at a time.
    asked: Option<String>,
    /// What `heard` is the answer to.
    answered: Option<String>,
    home: Option<Home>,
    heard: Option<Result<Heard, Trouble>>,
}

impl State {
    /// Lists those that `query` finds; without it, ends that.
    pub(super) fn pick_pull(&mut self, at: ScreenId, session: &str, query: Option<String>) {
        let can_choose = self.unsettled(session).is_some();
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let pick = &mut screen.visit_mut(session).pick;
        let Some(query) = query.filter(|_| can_choose) else {
            *pick = None;
            return;
        };
        if let Some(pick) = pick {
            pick.query.clone_from(&query);
            let (owner, id) = (session.to_owned(), pick.id.clone());
            after(REST, move || {
                with(|state| {
                    let pick = state.pick_mut(at, &owner, &id);
                    if pick.is_some_and(|pick| pick.query == query) {
                        state.ask_for_pulls(at, &owner);
                    }
                });
            });
            return;
        }
        *pick = Some(Pick {
            id: new_id(),
            query,
            asked: None,
            answered: None,
            home: None,
            heard: None,
        });
        self.ask_for_pulls(at, session);
    }

    /// In a new session of the project that the screen shows.
    pub(super) fn begin_from_pull(&mut self, at: ScreenId) {
        if let Some(session) = self.new_session(at, None, None, None) {
            self.pick_pull(at, &session, Some(String::new()));
        }
    }

    fn pick_mut(&mut self, at: ScreenId, session: &str, id: &str) -> Option<&mut Pick> {
        let pick = self.screens.get_mut(at)?.visit_mut(session).pick.as_mut()?;
        (pick.id == id).then_some(pick)
    }

    fn ask_for_pulls(&mut self, at: ScreenId, session: &str) {
        let Some((_, project)) = self.unsettled(session) else {
            return;
        };
        let Some(pick) =
            (self.screens.get_mut(at)).and_then(|screen| screen.visit_mut(session).pick.as_mut())
        else {
            return;
        };
        if pick.asked.is_some() || pick.answered.as_ref() == Some(&pick.query) {
            return;
        }
        let query = pick.query.clone();
        pick.asked = Some(query.clone());
        let (id, home, owner) = (pick.id.clone(), pick.home.clone(), session.to_owned());
        let roots = self.workspace.sessions.iter().filter_map(root_of);
        let roots: Vec<PathBuf> = roots.cloned().collect();
        work::away(
            move || find(&project, home, &query, &roots),
            move |found| {
                with(|state| state.pulls_heard(at, &owner, &id, found));
                refresh_soon();
            },
        );
    }

    fn pulls_heard(
        &mut self,
        at: ScreenId,
        session: &str,
        id: &str,
        found: Result<(Home, Heard), Trouble>,
    ) {
        let Some(pick) = self.pick_mut(at, session, id) else {
            return;
        };
        pick.answered = pick.asked.take();
        pick.heard = Some(found.map(|(home, heard)| {
            pick.home = Some(home);
            heard
        }));
        // The user typed on meanwhile.
        self.ask_for_pulls(at, session);
    }

    /// Only one that the screen was offered counts.
    pub(super) fn start_pull(&mut self, at: ScreenId, session: &str, number: u32) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let pick = &mut screen.visit_mut(session).pick;
        let found = (pick.as_ref())
            .and_then(Pick::pulls)
            .and_then(|(pulls, _)| pulls.iter().find(|pull| pull.start.number == number));
        let Some(found) = found.cloned() else {
            return;
        };
        if let Some(other) = self.session_of_pull(session, &found) {
            let other = other.id.clone();
            self.pick_pull(at, session, None);
            self.select(at, &other);
            return;
        }
        if !can_begin(&found) {
            return;
        }
        self.pick_pull(at, session, None);
        if found.origin.needs_agreement() {
            let about = About::ForeignPull {
                session: session.to_owned(),
                pull: found.start,
                author: found.author,
            };
            self.ask_user(at, about);
        } else {
            self.begin_with_pull(session, found.start);
        }
    }

    pub(super) fn begin_with_pull(&mut self, session: &str, pull: PullStart) {
        if self.unsettled(session).is_some()
            && let Some(entry) = self.workspace.session_mut(session)
        {
            entry.place = Place::NewWorktree;
            entry.starts_at = Some(StartPoint::Pull { pull });
        }
    }

    /// `None` if the session has begun meanwhile.
    pub(super) fn question_of_foreign_pull(&self, session: &str, author: &str) -> Option<Question> {
        self.unsettled(session)?;
        Some(Question::Confirm {
            title: tr!("start-foreign-title", author = visible(author).into_owned()),
            message: tr!("start-foreign"),
            button: tr!("start-foreign-button"),
        })
    }

    /// Another session of the project that works on the pull request or is to, or whose worktree
    /// has its branch.
    fn session_of_pull(&self, session: &str, found: &Found) -> Option<&Session> {
        let pull = &found.start;
        let project = &self.workspace.session(session)?.project;
        self.workspace.sessions.iter().find(|entry| {
            entry.project == *project
                && entry.id != session
                && !self.is_removing(&entry.id)
                && (entry
                    .known_pulls()
                    .has(&pull.host, &pull.repository, pull.number)
                    || matches!(&entry.starts_at, Some(StartPoint::Pull { pull: other })
                        if other.url() == pull.url())
                    || found.open_in.is_some() && root_of(entry) == found.open_in.as_ref())
        })
    }

    pub(super) fn pull_pick(&self, screen: &Screen, session: &str) -> Option<PullPick> {
        let pick = screen.visit(session)?.pick.as_ref()?;
        self.unsettled(session)?;
        let (pulls, is_cut) = pick.pulls().unwrap_or_default();
        let items = pulls.iter().map(|found| {
            let has_session = self.session_of_pull(session, found).is_some();
            let open_in = found.open_in.as_ref().filter(|_| !has_session);
            PickItem {
                number: found.start.number,
                title: visible(&found.start.title).into_owned(),
                author: visible(&found.author).into_owned(),
                branch: visible(&found.start.head).into_owned(),
                state: match found.origin.ended {
                    Some(Ended::Merged) => PullState::Merged,
                    Some(Ended::Closed) => PullState::Closed,
                    None if found.is_draft => PullState::Draft,
                    None => PullState::Open,
                },
                is_fork: found.origin.is_fork,
                can_push: found.origin.can_push(),
                has_session,
                open_in: open_in.map(|root| visible(&with_tilde(root)).into_owned()),
                can_begin: can_begin(found),
            }
        });
        let (miss, trouble) = match &pick.heard {
            Some(Err(trouble)) => (None, Some(trouble_item(trouble))),
            Some(Ok(Heard::Pulls { pulls, .. })) if pulls.is_empty() => {
                (Some(PickMiss::Nothing {}), None)
            }
            Some(Ok(Heard::Issue(number))) => (Some(PickMiss::Issue { number: *number }), None),
            Some(Ok(Heard::NoSuch(number))) => (Some(PickMiss::NoSuch { number: *number }), None),
            Some(Ok(Heard::Elsewhere)) => (Some(PickMiss::Elsewhere {}), None),
            Some(Ok(Heard::Pulls { .. })) | None => (None, None),
        };
        Some(PullPick {
            id: pick.id.clone(),
            query: pick.query.clone(),
            items: items.collect(),
            is_loading: pick.answered.as_ref() != Some(&pick.query),
            is_cut,
            miss,
            trouble,
        })
    }
}

fn root_of(session: &Session) -> Option<&PathBuf> {
    match &session.place {
        Place::Worktree(worktree) => Some(&worktree.root),
        Place::Folder | Place::NewWorktree | Place::Cleared(_) => None,
    }
}

/// Git checks a branch out only once.
fn can_begin(found: &Found) -> bool {
    found.origin.can_begin() && found.open_in.is_none()
}

impl Pick {
    fn pulls(&self) -> Option<(&[Found], bool)> {
        match &self.heard {
            Some(Ok(Heard::Pulls { pulls, is_cut })) => Some((pulls, *is_cut)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use redshift_core::pull::PullRef;
    use redshift_core::workspace::Worktree;

    use super::super::testing::with_sessions;
    use super::*;
    use crate::start::tests::{found, home};

    const AT: ScreenId = ScreenId::WINDOW;

    fn hears(state: &mut State, heard: Result<Heard, Trouble>) {
        let pick = pick(state);
        let id = pick.id.clone();
        pick.asked = Some(pick.query.clone());
        state.pulls_heard(AT, "a", &id, heard.map(|heard| (home(), heard)));
    }

    fn pick(state: &mut State) -> &mut Pick {
        let screen = state.screens.get_mut(AT).unwrap();
        screen.visit_mut("a").pick.as_mut().unwrap()
    }

    fn shown(state: &State) -> Option<PullPick> {
        state.pull_pick(state.screens.get(AT).unwrap(), "a")
    }

    fn start(state: &State) -> Option<StartPoint> {
        state.workspace.session("a").unwrap().starts_at.clone()
    }

    /// With the list open, which has `pulls`.
    fn lists(pulls: Vec<Found>) -> (State, PathBuf) {
        let (mut state, data) = with_sessions();
        state.pick_pull(AT, "a", Some(String::new()));
        let is_cut = false;
        hears(&mut state, Ok(Heard::Pulls { pulls, is_cut }));
        (state, data)
    }

    fn own(number: u32) -> Found {
        let mut found = found(number);
        found.origin.is_own = true;
        found
    }

    #[test]
    fn one_of_the_list_is_what_the_worktree_begins_with() {
        let (mut state, data) = lists(vec![own(12)]);
        state.start_pull(AT, "a", 13);
        assert_eq!(start(&state), None, "it was not offered");
        state.start_pull(AT, "a", 12);
        let pull = own(12).start;
        assert_eq!(start(&state), Some(StartPoint::Pull { pull }));
        assert_eq!(
            state.workspace.session("a").unwrap().place,
            Place::NewWorktree
        );
        assert!(shown(&state).is_none(), "it is closed");
        assert_eq!(state.start_name("a").as_deref(), Some("#12"));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn code_of_someone_else_is_asked_about_first() {
        let (mut state, data) = lists(vec![found(12)]);
        state.start_pull(AT, "a", 12);
        assert_eq!(start(&state), None, "the user has not answered");
        let screen = state.screens.get(AT).unwrap();
        assert!(screen.questions.are_open());
        state.begin_with_pull("a", found(12).start);
        assert!(start(&state).is_some());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn one_that_ended_cannot_be_begun_with() {
        let mut ended = own(12);
        ended.origin.ended = Some(Ended::Merged);
        let (mut state, data) = lists(vec![ended]);
        let item = shown(&state).unwrap().items.remove(0);
        assert_eq!((item.state, item.can_begin), (PullState::Merged, false));
        state.start_pull(AT, "a", 12);
        assert_eq!(start(&state), None);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_session_that_has_it_is_shown_instead() {
        let (mut state, data) = lists(vec![found(12)]);
        assert!(!shown(&state).unwrap().items[0].has_session);
        let entry = state.workspace.session_mut("b").unwrap();
        entry.pulls.remember(PullRef {
            host: "github.com".into(),
            repository: "o/r".into(),
            number: 12,
            branch: "keys".into(),
        });
        assert!(shown(&state).unwrap().items[0].has_session);
        state.start_pull(AT, "a", 12);
        assert_eq!(state.screens.selected(AT), Some("b"));
        assert_eq!(start(&state), None);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_branch_that_is_open_elsewhere_is_told_of_and_not_begun_with() {
        let mut open = own(12);
        open.open_in = Some("/work/shop".into());
        let (mut state, data) = lists(vec![open]);
        let item = shown(&state).unwrap().items.remove(0);
        assert_eq!(item.open_in.as_deref(), Some("/work/shop"));
        assert!(!item.can_begin && !item.has_session);
        state.start_pull(AT, "a", 12);
        assert_eq!(start(&state), None);

        let root = PathBuf::from("/work/shop");
        state.workspace.session_mut("b").unwrap().place = Place::Worktree(Worktree {
            root: root.clone(),
            folder: root,
            branch: "keys".into(),
            base: "abc".into(),
            base_branch: None,
        });
        let item = shown(&state).unwrap().items.remove(0);
        assert!(item.has_session && item.open_in.is_none());
        state.start_pull(AT, "a", 12);
        assert_eq!(state.screens.selected(AT), Some("b"));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn nothing_of_a_fork_is_here_before_the_answer() {
        let (mut state, data) = lists(vec![found(12)]);
        let project = data.join("shop");
        let before = state.workspace.session("a").unwrap().clone();
        state.start_pull(AT, "a", 12);
        let now = state.workspace.session("a").unwrap();
        assert_eq!((&now.place, &now.starts_at), (&before.place, &None));
        // The setup command, hooks, servers and bots all come from the folder of the session.
        assert_eq!(state.folder("a"), Some(project.clone()));
        let live = &state.lives["a"];
        assert!(live.preparing.is_none(), "no worktree is being made");
        assert!(live.exchange.agent.is_none(), "no agent runs");
        let left: Vec<_> = std::fs::read_dir(&project).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");

        // Only the first message after the answer makes a worktree.
        state.begin_with_pull("a", found(12).start);
        assert!(state.lives["a"].preparing.is_none());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn only_the_answer_to_what_is_typed_ends_the_loading() {
        let (mut state, data) = lists(vec![own(12)]);
        assert!(!shown(&state).unwrap().is_loading);
        pick(&mut state).query = "#9".into();
        assert!(shown(&state).unwrap().is_loading);
        hears(&mut state, Ok(Heard::Issue(9)));
        let now = shown(&state).unwrap();
        assert_eq!(
            (now.is_loading, &now.miss),
            (false, &Some(PickMiss::Issue { number: 9 }))
        );
        let id = "another".to_owned();
        state.pulls_heard(AT, "a", &id, Ok((home(), Heard::NoSuch(1))));
        assert_eq!(
            shown(&state).unwrap().miss,
            now.miss,
            "of a list that was closed"
        );
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_session_that_has_begun_lists_nothing() {
        let (mut state, data) = lists(vec![own(12)]);
        state.workspace.session_mut("a").unwrap().place = Place::Folder;
        state.workspace.session_mut("a").unwrap().started = true;
        assert!(shown(&state).is_none());
        state.begin_with_pull("a", own(12).start);
        assert_eq!(start(&state), None);
        let _ = std::fs::remove_dir_all(data);
    }
}
