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
    /// How many could not be put away with the last of them.
    kept: usize,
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
            kept: 0,
            told: None,
            ends: now + STAYS,
        });
        await_end(at);
    }

    /// So many were to be put away with what was just offered to undo, and are still there.
    pub(super) fn count_kept(&mut self, at: ScreenId, kept: usize) {
        let undoable = self.screens.get_mut(at).and_then(|it| it.put_away.as_mut());
        if let Some(undoable) = undoable {
            undoable.kept = kept;
        }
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
                kept: 0,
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
            kept: count(undoable.kept),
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
    use redshift_core::sidebar::Heading;
    use redshift_core::store::Saved;
    use redshift_core::workspace::{Outcome, Session};
    use redshift_os::time_offset;
    use redshift_protocol::contract::{Action, OnSessions, SnoozeUntil};
    use redshift_protocol::message::Refusal;

    use super::*;
    use crate::controller::now;
    use crate::controller::testing::{lists, open, with_sessions};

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

    #[test]
    fn rows_go_back_under_the_headings_they_were_under() {
        let (mut state, data) = with_sessions();
        state.workspace.session_mut("b").unwrap().unseen = Some(Outcome::Done);
        let before = lists(&state, AT);
        assert_eq!(before[0], (Heading::Done, vec!["b".to_owned()]));
        for (session, next) in [("a", Some("c")), ("b", None), ("c", None)] {
            archive(&mut state, session);
            state.go_on_to(AT, next);
        }
        assert_ne!(lists(&state, AT), before);
        undo(&mut state);
        assert_eq!(state.screens.selected(AT), Some("a"));
        assert_eq!(lists(&state, AT), before);
        clean(data);
    }

    #[test]
    fn the_screen_goes_back_to_what_it_showed_first() {
        let (mut state, data) = with_sessions();
        archive(&mut state, "a");
        state.go_on_to(AT, Some("b"));
        archive(&mut state, "b");
        undo(&mut state);
        assert_eq!(state.screens.selected(AT), Some("a"));
        assert_eq!(state.workspace.selected.as_deref(), Some("a"));
        assert!(!session(&state, "b").archived);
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

    fn do_to(state: &mut State, sessions: &[&str], what: OnSessions) {
        let sessions = sessions.iter().map(|&id| id.to_owned()).collect();
        state.perform(AT, Action::DoToSessions { sessions, what });
    }

    #[test]
    fn several_are_put_away_and_come_back_at_once() {
        let (mut state, data) = with_sessions();
        // It was never begun.
        state.workspace.session_mut("b").unwrap().title.clear();
        let before = lists(&state, AT);
        do_to(&mut state, &["a", "b", "c", "gone"], OnSessions::Archive {});
        assert_eq!(state.screens.selected(AT), None, "nor is another shown");
        let shown = notice(&state).unwrap();
        assert_eq!((shown.count, shown.kept), (2, 2), "the rest went on");
        assert!(!session(&state, "b").archived);
        undo(&mut state);
        assert_eq!(state.screens.selected(AT), Some("a"));
        assert_eq!(lists(&state, AT), before);

        let until = SnoozeUntil::Hour;
        do_to(&mut state, &["b", "c"], OnSessions::Snooze { until });
        let shown = notice(&state).unwrap();
        let told = (shown.kind, shown.count, shown.kept);
        assert_eq!(told, (PutAwayKind::Snoozed, 1, 1));
        do_to(&mut state, &["a", "c"], OnSessions::EndSnooze {});
        assert_eq!(session(&state, "c").snoozed_until, None);
        clean(data);
    }

    #[test]
    fn only_those_put_away_are_brought_back() {
        let (mut state, data) = with_sessions();
        let until = Some(now() + 900);
        state.workspace.session_mut("b").unwrap().snoozed_until = until;
        archive(&mut state, "c");
        do_to(&mut state, &["b", "c"], OnSessions::Unarchive {});
        assert!(!session(&state, "c").archived);
        assert_eq!(session(&state, "b").snoozed_until, until);
        // What is archived already is not told of as left.
        archive(&mut state, "c");
        do_to(&mut state, &["b", "c"], OnSessions::Archive {});
        assert_eq!(notice(&state).unwrap().kept, 0);
        clean(data);
    }

    #[test]
    fn what_can_be_done_to_none_is_refused() {
        let (mut state, data) = with_sessions();
        state.workspace.session_mut("b").unwrap().title.clear();
        let refusal = |state: &State, session: &str| {
            let (sessions, what) = (vec![session.to_owned()], OnSessions::Archive {});
            state.refusal(AT, &Action::DoToSessions { sessions, what })
        };
        assert_eq!(refusal(&state, "a"), None);
        assert_eq!(refusal(&state, "b"), Some(Refusal::Busy));
        assert_eq!(refusal(&state, "gone"), Some(Refusal::Gone));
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
