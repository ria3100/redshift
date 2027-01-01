// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The way back right after the user archived or snoozed a session, on the screen where they did it.

use std::time::{Duration, Instant};

use redshift_core::id::new_id;
use redshift_core::put_away::PutAway;
use redshift_os::after;
use redshift_protocol::contract::{PutAwayKind, PutAwayNotice};

use super::screen::{Screen, ScreenId};
use super::{State, refresh_soon, with};
use crate::snapshot::count;

const STAYS: Duration = Duration::from_secs(5);

/// What can be undone together: the same was done again while the notice was there.
#[derive(Debug)]
pub(super) struct Undoable {
    id: String,
    kind: PutAwayKind,
    sessions: Vec<One>,
    /// How many came back and how many did not, once that is to be told.
    told: Option<(usize, usize)>,
    ends: Instant,
}

#[derive(Debug)]
pub(super) struct One {
    pub(super) put_away: PutAway,
    /// It was selected on the screen.
    pub(super) was_selected: bool,
    /// Commands or terminals were ended, and stay so.
    pub(super) stops: bool,
}

impl State {
    pub(super) fn offer_undo(&mut self, at: ScreenId, kind: PutAwayKind, one: One, now: Instant) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let before = screen.put_away.take();
        let before = before.filter(|it| it.kind == kind && it.told.is_none() && now < it.ends);
        let mut sessions = before.map_or_else(Vec::new, |it| it.sessions);
        sessions.retain(|other| other.put_away.session() != one.put_away.session());
        sessions.push(one);
        screen.put_away = Some(Undoable {
            id: new_id(),
            kind,
            sessions,
            told: None,
            ends: now + STAYS,
        });
        await_end(at);
    }

    /// All of them at once, but for those that changed meanwhile.
    pub(super) fn undo_put_away(&mut self, at: ScreenId, id: &str, now: Instant) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let asked = |it: &mut Undoable| it.id == id && it.told.is_none();
        let Some(undoable) = screen.put_away.take_if(asked) else {
            return;
        };
        if now >= undoable.ends {
            return;
        }
        let all = undoable.sessions.len();
        let mut sessions = undoable.sessions;
        sessions.retain(|one| self.can_come_back(one));
        let first = sessions.iter().find(|one| one.was_selected);
        if let Some(first) = first.map(|one| one.put_away.session().to_owned()) {
            // Before the rest, as nothing is new in a session that the user comes to.
            self.select(at, &first);
        }
        let mut undone = 0;
        for one in sessions {
            let session = one.put_away.session().to_owned();
            if let Some(session) = self.workspace.session_mut(&session)
                && one.put_away.undo(session)
            {
                undone += 1;
            }
        }
        self.await_snooze();
        self.await_times();
        if undone > 0
            && undone < all
            && let Some(screen) = self.screens.get_mut(at)
        {
            screen.put_away = Some(Undoable {
                id: new_id(),
                kind: undoable.kind,
                sessions: Vec::new(),
                told: Some((undone, all - undone)),
                ends: now + STAYS,
            });
            await_end(at);
        }
    }

    fn can_come_back(&self, one: &One) -> bool {
        let id = one.put_away.session();
        let session = self.workspace.session(id);
        session.is_some_and(|session| one.put_away.is_current(session))
            && !self.is_removing(id)
            && !self.is_clearing(id)
    }

    fn end_undo(&mut self, at: ScreenId, now: Instant) {
        if let Some(screen) = self.screens.get_mut(at) {
            screen.put_away.take_if(|it| it.ends <= now);
        }
    }

    pub(super) fn put_away_notice(&self, screen: &Screen) -> Option<PutAwayNotice> {
        let undoable = screen.put_away.as_ref()?;
        let current = undoable
            .sessions
            .iter()
            .filter(|one| self.can_come_back(one));
        let current: Vec<&One> = current.collect();
        let (shown, left) = undoable.told.unwrap_or((current.len(), 0));
        (shown > 0).then(|| PutAwayNotice {
            id: undoable.id.clone(),
            kind: undoable.kind,
            count: count(shown),
            stopped: current.iter().any(|one| one.stops),
            left: undoable.told.map(|_| count(left)),
        })
    }
}

fn await_end(at: ScreenId) {
    // A timer may be a little early.
    let wait = STAYS + Duration::from_millis(50);
    after(wait.as_secs_f64(), move || {
        with(|state| state.end_undo(at, Instant::now()));
        refresh_soon();
    });
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_core::attention::Snooze;
    use redshift_core::saving::Failing;
    use redshift_core::store::Saved;
    use redshift_core::workspace::{Outcome, Session};
    use redshift_os::time_offset;
    use redshift_protocol::contract::{Action, SessionItem, SidebarTab, SnoozeUntil};

    use super::*;
    use crate::controller::now;
    use crate::controller::testing::{open, with_sessions};

    const AT: ScreenId = ScreenId::WINDOW;

    fn archive(state: &mut State, session: &str) {
        let session = session.to_owned();
        state.perform(AT, Action::SetArchived { session, on: true });
    }

    fn notice_on(state: &State, at: ScreenId) -> Option<PutAwayNotice> {
        state.menus(state.screens.get(at).unwrap()).put_away
    }

    fn notice(state: &State) -> Option<PutAwayNotice> {
        notice_on(state, AT)
    }

    fn undo(state: &mut State) {
        let id = notice(state).unwrap().id;
        state.perform(AT, Action::UndoPutAway { id });
    }

    fn session<'a>(state: &'a State, id: &str) -> &'a Session {
        state.workspace.session(id).unwrap()
    }

    fn clean(data: PathBuf) {
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn archived_sessions_come_back_together_as_they_were() {
        let (mut state, data) = with_sessions();
        state.workspace.session_mut("b").unwrap().snoozed_until = Some(now() + 900);
        let marked = state.workspace.session_mut("c").unwrap();
        (marked.unseen, marked.marked_unread) = (Some(Outcome::Done), true);
        let before = ["b", "c"].map(|id| session(&state, id).clone());
        for (id, count) in [("c", 1), ("b", 2)] {
            archive(&mut state, id);
            let now = notice(&state).unwrap();
            assert_eq!((now.kind, now.count), (PutAwayKind::Archived, count));
            assert!(!now.stopped && now.left.is_none());
        }
        undo(&mut state);
        assert_eq!(["b", "c"].map(|id| session(&state, id).clone()), before);
        assert!(notice(&state).is_none());
        assert_eq!(state.screens.selected(AT), Some("a"), "it was there");
        clean(data);
    }

    /// Each heading that is open, with the sessions under it.
    fn headings(state: &State) -> Vec<(String, Vec<String>)> {
        let sidebar = state.sidebar(state.screens.get(AT).unwrap());
        let inbox = sidebar.inbox.into_iter();
        let mut lists: Vec<_> = inbox
            .map(|it| (format!("{:?}", it.group), it.list))
            .collect();
        for project in sidebar.projects {
            lists.push(("project".into(), project.sessions));
            lists.push(("inactive".into(), project.inactive));
            lists.push(("archived".into(), project.archived));
        }
        let ids = |rows: Vec<SessionItem>| rows.into_iter().map(|row| row.id).collect();
        let lists = lists.into_iter();
        lists.map(|(name, list)| (name, ids(list.rows))).collect()
    }

    #[test]
    fn rows_go_back_under_the_headings_they_were_under() {
        for tab in [SidebarTab::Inbox, SidebarTab::Projects] {
            let (mut state, data) = with_sessions();
            state.perform(AT, Action::ArrangeSidebar { tab: tab.clone() });
            state.workspace.session_mut("b").unwrap().unseen = Some(Outcome::Done);
            let before = headings(&state);
            if tab == SidebarTab::Inbox {
                let done = before.iter().find(|(name, _)| name == "Done").unwrap();
                assert_eq!(done.1, ["b"]);
            }
            archive(&mut state, "a");
            let next = state.screens.selected(AT).unwrap().to_owned();
            assert_ne!(next, "a");
            if next != "b" {
                archive(&mut state, "b");
            }
            archive(&mut state, &next);
            assert_ne!(headings(&state), before);
            undo(&mut state);
            assert_eq!(state.screens.selected(AT), Some("a"), "{tab:?}");
            assert_eq!(headings(&state), before, "{tab:?}");
            clean(data);
        }
    }

    #[test]
    fn the_screen_goes_back_to_what_it_showed_first() {
        let (mut state, data) = with_sessions();
        archive(&mut state, "a");
        let next = state.screens.selected(AT).unwrap().to_owned();
        archive(&mut state, &next);
        undo(&mut state);
        assert_eq!(state.screens.selected(AT), Some("a"));
        assert_eq!(state.workspace.selected.as_deref(), Some("a"));
        assert!(!session(&state, &next).archived);
        clean(data);
    }

    #[test]
    fn a_snooze_goes_back_to_the_time_before() {
        let (mut state, data) = with_sessions();
        let before = Some(now() + 90);
        state.workspace.session_mut("b").unwrap().snoozed_until = before;
        let snooze = |until| Action::Snooze {
            session: "b".into(),
            until,
        };
        state.perform(AT, snooze(SnoozeUntil::Tomorrow));
        let tomorrow = Snooze::Tomorrow.until(now(), time_offset);
        assert_eq!(session(&state, "b").snoozed_until, Some(tomorrow));
        let shown = notice(&state).unwrap();
        assert_eq!((shown.kind, shown.count), (PutAwayKind::Snoozed, 1));
        undo(&mut state);
        assert_eq!(session(&state, "b").snoozed_until, before);

        // The other kind takes the place of the first.
        state.perform(AT, snooze(SnoozeUntil::Tomorrow));
        archive(&mut state, "c");
        undo(&mut state);
        assert!(!session(&state, "c").archived);
        assert_eq!(session(&state, "b").snoozed_until, Some(tomorrow));
        clean(data);
    }

    #[test]
    fn what_changed_meanwhile_stays_and_is_counted() {
        let (mut state, data) = with_sessions();
        archive(&mut state, "b");
        archive(&mut state, "c");
        let id = notice(&state).unwrap().id;
        state.workspace.session_mut("b").unwrap().unarchive();
        let brought_back = session(&state, "b").clone();
        assert_eq!(notice(&state).unwrap().count, 1);
        state.perform(AT, Action::UndoPutAway { id });
        assert_eq!(*session(&state, "b"), brought_back);
        assert!(!session(&state, "c").archived);
        let told = notice(&state).unwrap();
        assert_eq!((told.count, told.left), (1, Some(1)));
        // There is nothing to undo about that.
        state.perform(AT, Action::UndoPutAway { id: told.id });
        assert!(notice(&state).is_some());

        archive(&mut state, "c");
        let id = notice(&state).unwrap().id;
        state.remove_session("c");
        assert!(notice(&state).is_none());
        state.perform(AT, Action::UndoPutAway { id });
        assert!(notice(&state).is_none(), "none came back");
        clean(data);
    }

    #[test]
    fn it_is_offered_for_five_seconds_from_the_last() {
        let (mut state, data) = with_sessions();
        archive(&mut state, "b");
        let first = state.screens.get(AT).unwrap().put_away.as_ref().unwrap();
        let (begun, id) = (first.ends.checked_sub(STAYS).unwrap(), first.id.clone());
        let one = One {
            put_away: PutAway::snoozes(session(&state, "c"), 9),
            was_selected: false,
            stops: false,
        };
        state.end_undo(AT, begun + STAYS.mul_f64(0.9));
        assert!(notice(&state).is_some());
        state.undo_put_away(AT, &id, begun + STAYS);
        assert!(session(&state, "b").archived, "too late");

        state.workspace.session_mut("c").unwrap().snoozed_until = Some(9);
        state.offer_undo(AT, PutAwayKind::Snoozed, one, begun + STAYS);
        state.end_undo(AT, begun + STAYS);
        assert!(notice(&state).is_some(), "that of the first is over");
        state.end_undo(AT, begun + STAYS * 2);
        assert!(notice(&state).is_none());
        clean(data);
    }

    #[test]
    fn only_the_screen_where_it_was_done_offers_it() {
        let (mut state, data) = with_sessions();
        let other = state.screens.add(Some("a".into()));
        open(&mut state, other);
        archive(&mut state, "b");
        assert!(notice(&state).is_some() && notice_on(&state, other).is_none());
        let id = notice(&state).unwrap().id;
        state.perform(other, Action::UndoPutAway { id });
        assert!(session(&state, "b").archived);
        clean(data);
    }

    /// A host that ends in between finds either all of it or nothing.
    #[test]
    fn it_is_saved_at_once() {
        let (mut state, data) = with_sessions();
        archive(&mut state, "b");
        archive(&mut state, "c");
        state.save_workspace();
        let archived = |state: &State| {
            let store = &state.store;
            store.wait_for(Saved::Workspace, Failing::Tell).unwrap();
            let saved = store.load_workspace().unwrap().unwrap();
            ["b", "c"].map(|id| saved.session(id).unwrap().archived)
        };
        assert_eq!(archived(&state), [true, true]);
        undo(&mut state);
        assert_eq!(archived(&state), [true, true], "nothing in between");
        state.save_workspace();
        assert_eq!(archived(&state), [false, false]);
        clean(data);
    }
}
