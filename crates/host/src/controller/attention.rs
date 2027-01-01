// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user has something to do about, notifications of it, and putting sessions away.

use std::collections::HashSet;
use std::time::Instant;

use redshift_core::attention::{Alert, Kind, Snooze};
use redshift_core::put_away::PutAway;
use redshift_core::sidebar::{Entry, Held};
use redshift_core::workspace::Session;
use redshift_os::{after, time_offset};

use super::notices::Notice;
use super::put_away::One;
use super::question::About;
use super::screen::{Screen, ScreenId};
use super::{State, now, refresh_soon, with};
use crate::snapshot::activity_of;
use redshift_protocol::contract::{Action, OnSessions, PutAwayKind, SnoozeUntil};
use redshift_protocol::message::{Listed, Question, Sight, ToScreen};

/// Seconds between looks at the clock while a session is snoozed: it may be set, and the Mac may
/// sleep.
const LONGEST_WAIT: f64 = 60.0;

/// Seconds from now to the first time that a snooze can end.
pub(super) const SOONEST: i64 = 60;

/// How the user has the screen before them changed.
pub fn seen(at: ScreenId, sight: Sight) {
    with(|state| {
        if let Some(screen) = state.screens.get_mut(at) {
            screen.sight = sight;
        }
        state.tell_what_was_missed(at);
    });
}

/// Which projects the screen lists what is put away of.
pub fn opened(at: ScreenId, inactive: Listed, archived: Listed) {
    with(|state| {
        if let Some(screen) = state.screens.get_mut(at) {
            (screen.inactive, screen.archived) = (inactive, archived);
        }
    });
    refresh_soon();
}

/// The user of a screen without a session goes on to this one, or stays without.
pub fn go_on_to(at: ScreenId, session: Option<&str>) {
    with(|state| state.go_on_to(at, session));
    refresh_soon();
}

impl State {
    pub(super) fn put_away(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::DoToSessions { sessions, what } => self.do_to(at, sessions, what),
            Action::SetArchived { session, on } => {
                if on {
                    self.do_to(at, vec![session], OnSessions::Archive {});
                } else if let Some(session) = self.workspace.session_mut(&session) {
                    session.bring_back();
                }
            }
            Action::MarkUnread { session } => {
                self.do_to(at, vec![session], OnSessions::MarkUnread {});
            }
            Action::KeepSession { session, pull } => {
                if let Some(session) = self.workspace.session_mut(&session) {
                    session.keep_after(pull);
                }
            }
            Action::Snooze { session, until } => {
                self.do_to(at, vec![session], OnSessions::Snooze { until });
            }
            Action::EndSnooze { session } => {
                self.do_to(at, vec![session], OnSessions::EndSnooze {});
            }
            Action::UndoPutAway { id } => self.undo_put_away(at, &id, Instant::now()),
            _ => {}
        }
    }

    fn do_to(&mut self, at: ScreenId, sessions: Vec<String>, what: OnSessions) {
        match what {
            OnSessions::MarkUnread {} => {
                for session in &sessions {
                    if self.can(session, &what)
                        && let Some(session) = self.workspace.session_mut(session)
                    {
                        session.mark_unread();
                    }
                }
            }
            OnSessions::Archive {} => {
                if self.programs_to_end(&sessions).is_empty() {
                    self.archive_all(at, &sessions);
                } else {
                    self.ask_user(at, About::Archive { sessions });
                }
            }
            OnSessions::Unarchive {} => {
                for session in &sessions {
                    let session = self.workspace.session_mut(session);
                    if let Some(session) = session.filter(|it| it.archived) {
                        session.bring_back();
                    }
                }
            }
            OnSessions::Snooze { until } => {
                let until = match until {
                    SnoozeUntil::Hour => Snooze::Hour,
                    SnoozeUntil::Tomorrow => Snooze::Tomorrow,
                    SnoozeUntil::NextWeek => Snooze::NextWeek,
                    SnoozeUntil::Choose => return self.ask_user(at, About::Snooze { sessions }),
                };
                self.snooze_all(at, &sessions, until.until(now(), time_offset));
            }
            // Is done in `removal.rs`.
            OnSessions::Delete {} => {}
            OnSessions::EndSnooze {} => {
                for session in &sessions {
                    if let Some(session) = self.workspace.session_mut(session) {
                        session.snoozed_until = None;
                    }
                }
            }
        }
    }

    /// Whether this can be done to the session now.
    pub(super) fn can(&self, session: &str, what: &OnSessions) -> bool {
        let Some(entry) = self.workspace.session(session) else {
            return false;
        };
        let activity = activity_of(&self.lives, session);
        match what {
            OnSessions::MarkUnread {} => entry.can_be_marked_unread(activity),
            OnSessions::Archive {} => entry.can_be_archived(activity),
            OnSessions::Unarchive {} => entry.archived,
            OnSessions::Snooze { .. } => entry.can_be_snoozed(activity),
            OnSessions::EndSnooze {} => entry.snoozed_until.is_some(),
            OnSessions::Delete {} => self.can_delete(session),
        }
    }

    /// What runs in the terminals of those that can be archived.
    fn programs_to_end(&self, sessions: &[String]) -> Vec<String> {
        let archive = OnSessions::Archive {};
        let goes = sessions.iter().filter(|it| self.can(it, &archive));
        goes.flat_map(|it| self.shells.programs(it)).collect()
    }

    /// Those that can be. The user agreed to what that ends.
    pub(super) fn archive_all(&mut self, at: ScreenId, sessions: &[String]) {
        let (mut done, mut kept) = (0, 0);
        for session in sessions {
            if self.can(session, &OnSessions::Archive {}) {
                self.archive(at, session);
                done += 1;
            } else if !self.can(session, &OnSessions::Unarchive {}) {
                kept += 1;
            }
        }
        if done > 0 {
            self.count_kept(at, kept);
        }
    }

    /// The screens that show the session go on from it, as when it is deleted.
    fn archive(&mut self, at: ScreenId, session: &str) {
        let Some(entry) = self.workspace.session(session) else {
            return;
        };
        let now = now();
        let put_away = PutAway::archives(entry, now);
        let was_selected = self.screens.selected(at) == Some(session);
        self.workspace.archive(session, now);
        self.leave(session);
        let runs = self.stop_operations(session);
        let shells = self.close_shells(session);
        let one = One {
            put_away,
            was_selected,
            stops: !runs.is_empty() || !shells.is_empty(),
        };
        self.offer_undo(at, PutAwayKind::Archived, one, Instant::now());
    }

    /// `None` if nothing runs in the terminals of those that can be archived now.
    pub(super) fn question_of_archive(&self, sessions: &[String]) -> Option<Question> {
        let goes = sessions.iter();
        let goes = goes
            .filter(|it| self.can(it, &OnSessions::Archive {}))
            .count();
        let programs = self.programs_to_end(sessions);
        let names = programs.join(", ");
        (!programs.is_empty()).then(|| Question::Confirm {
            title: tr!("attention-archive-title", names = names, sessions = goes),
            message: tr!("attention-archive-message", count = programs.len()),
            button: tr!("attention-archive-button"),
        })
    }

    /// Whether commands run in the session, which archiving it stops.
    pub(super) fn archive_stops(&self, session: &str) -> bool {
        !self.active_runs(session).is_empty()
    }

    /// The time does not matter.
    pub(super) fn can_snooze(&self, session: &str) -> bool {
        let until = SnoozeUntil::Hour;
        self.can(session, &OnSessions::Snooze { until })
    }

    /// Those that can be.
    pub(super) fn snooze_all(&mut self, at: ScreenId, sessions: &[String], until: i64) {
        let (mut done, mut kept) = (0, 0);
        for session in sessions {
            if self.can_snooze(session) {
                self.snooze(at, session, until);
                done += 1;
            } else {
                kept += 1;
            }
        }
        if done > 0 {
            self.count_kept(at, kept);
        }
        self.await_snooze();
    }

    fn snooze(&mut self, at: ScreenId, session: &str, until: i64) {
        if let Some(session) = self.workspace.session_mut(session) {
            let one = One {
                put_away: PutAway::snoozes(session, until),
                was_selected: false,
                stops: false,
            };
            session.snoozed_until = Some(until);
            self.offer_undo(at, PutAwayKind::Snoozed, one, Instant::now());
        }
    }

    /// Ends the snoozes that are over, and waits for the next.
    pub(super) fn end_snoozes(&mut self) {
        let mut seen = self.screens.all_selected();
        seen.retain(|session| self.sees(session));
        if self.workspace.wake(now(), &seen) {
            self.save_workspace();
        }
        self.await_snooze();
    }

    pub(super) fn await_snooze(&mut self) {
        if self.awaits_snooze {
            return;
        }
        let Some(next) = self.workspace.next_wake() else {
            return;
        };
        self.awaits_snooze = true;
        let wait = i32::try_from(next - now()).map_or(LONGEST_WAIT, f64::from);
        after(wait.clamp(1.0, LONGEST_WAIT), || {
            with(|state| {
                state.awaits_snooze = false;
                state.end_snoozes();
            });
            refresh_soon();
        });
    }

    /// The user has the session before their eyes, on whichever screen.
    pub(super) fn sees(&self, session: &str) -> bool {
        self.screens.iter().any(|screen| screen.sees(session))
    }

    /// Nothing in a selected session is new once the user sees it, but for what they marked as unread.
    pub(super) fn settle_selected(&mut self) {
        self.hold_selected();
        for selected in self.screens.all_selected() {
            if self.sees(&selected)
                && let Some(session) = self.workspace.session_mut(&selected)
            {
                session.stay_seen();
            }
        }
    }

    /// The first of `found` after the session selected on the screen, and never that one.
    pub(super) fn after_selected(&self, at: ScreenId, found: &[&Session]) -> Option<String> {
        let selected = self.screens.selected(at);
        let is_selected = |session: &&Session| Some(session.id.as_str()) == selected;
        let start = found.iter().position(is_selected).map_or(0, |at| at + 1);
        let (before, after) = found.split_at(start);
        after
            .iter()
            .chain(before)
            .find(|session| !is_selected(session))
            .map(|session| session.id.clone())
    }

    /// All sessions, with what the sidebar of the screen lists them by.
    pub(super) fn entries(&self, screen: &Screen) -> Vec<Entry<'_>> {
        self.workspace.entries(
            screen.view(),
            |session| activity_of(&self.lives, session),
            |session| self.is_at_rest(session),
        )
    }

    /// Where the sidebar lists the session now.
    pub(super) fn hold(&self, session: &str) -> Option<Held> {
        let entry = self.workspace.session(session)?;
        let activity = activity_of(&self.lives, session);
        Some(Held::new(entry, now(), activity, || {
            self.is_at_rest(session)
        }))
    }

    /// Has each screen keep the selected session where it is now, unless it does already.
    pub(super) fn hold_selected(&mut self) {
        for at in self.screens.ids() {
            let held = self.screens.get(at).and_then(|screen| {
                let session = self.workspace.session(screen.selected.as_deref()?)?;
                let held = screen.held.as_ref().filter(|held| held.holds(session));
                held.cloned().or_else(|| self.hold(&session.id))
            });
            if let Some(screen) = self.screens.get_mut(at) {
                screen.held = held;
            }
        }
    }

    /// The screens that show the session show none until their apps say where they go on to.
    pub(super) fn leave(&mut self, session: &str) {
        for screen in self.screens.iter_mut().filter(|it| it.shows(session)) {
            (screen.selected, screen.held) = (None, None);
            screen.is_between = true;
        }
    }

    pub(super) fn go_on_to(&mut self, at: ScreenId, session: Option<&str>) {
        let held = session.map(|session| self.hold(session));
        // It is gone too. The sidebar tells the app, which answers that.
        if matches!(held, Some(None)) {
            return;
        }
        let Some(screen) = self.screens.get_mut(at).filter(|it| it.selected.is_none()) else {
            return;
        };
        screen.is_between = false;
        let Some(session) = session else {
            return;
        };
        screen.selected = Some(session.to_owned());
        screen.held = held.flatten();
        if self.workspace.selected.is_none() || !at.is_far() {
            self.workspace.select(session);
        } else if let Some(session) = self.workspace.session_mut(session) {
            session.settle();
        }
        self.open_selected();
    }

    /// The agent waits for the user. `alert` is `None` if it did already.
    pub(super) fn call_user(&mut self, session: &str, alert: Option<Alert>) {
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.bring_back();
        }
        self.save_workspace();
        if self.sees(session) {
            return;
        }
        for at in self.screens.ids() {
            if self.wants(at, Kind::Answer) {
                self.send_to(at, ToScreen::CallUser);
            }
        }
        if let Some(alert) = alert {
            self.notify(session, alert);
        }
    }

    pub(super) fn notify(&mut self, session: &str, alert: Alert) {
        self.give_notice(Notice::Session(session.to_owned(), alert));
    }

    /// The sessions whose notifications may stand.
    pub(super) fn worth_telling(&self) -> HashSet<String> {
        let activity = |session: &str| activity_of(&self.lives, session);
        let followed = self.workspace.followed_runs(activity);
        let wanted = self.workspace.attention(activity).into_iter();
        wanted
            .map(|session| session.id.clone())
            .filter(|id| !followed.contains(id.as_str()))
            .collect()
    }

    /// Takes back the notifications of sessions that want no attention any more, and of runs that a
    /// later one followed.
    pub(super) fn withdraw_notifications(&mut self) {
        self.withdraw_several();
        if self.notified.is_empty() {
            return;
        }
        let wanted = self.worth_telling();
        let old: Vec<String> = self
            .notified
            .extract_if(|id| !wanted.contains(id))
            .collect();
        if !old.is_empty() {
            self.send_to_all(|| ToScreen::Withdraw { ids: old.clone() });
        }
    }
}
