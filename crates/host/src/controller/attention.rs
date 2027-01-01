// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user has something to do about, notifications of it, and putting sessions away.

use std::collections::HashSet;
use std::time::Instant;

use redshift_core::attention::{Alert, Kind, Snooze};
use redshift_core::put_away::PutAway;
use redshift_core::sidebar::{Held, Section, View};
use redshift_core::workspace::Session;
use redshift_os::{after, time_offset};

use super::notices::Notice;
use super::put_away::One;
use super::question::About;
use super::screen::{Screen, ScreenId};
use super::{State, now, refresh_soon, with};
use crate::snapshot::activity_of;
use crate::snapshot::sidebar::{heading_of, tab_of};
use redshift_protocol::contract::{Action, PutAwayKind, SnoozeUntil};
use redshift_protocol::message::{Question, Sight, ToScreen};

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

/// What takes the place of a session that is left, each where the sidebar lists it.
pub(super) struct Onward {
    screens: Vec<(ScreenId, Option<Held>)>,
    /// For a new screen.
    last: Option<Held>,
}

impl Onward {
    pub(super) fn last(&self) -> Option<&str> {
        self.last.as_ref().map(Held::session)
    }
}

impl State {
    pub(super) fn put_away(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::SetArchived { session, on } => {
                let activity = activity_of(&self.lives, &session);
                let Some(entry) = self.workspace.session_mut(&session) else {
                    return;
                };
                if !on {
                    entry.bring_back();
                } else if entry.can_be_archived(activity) {
                    if self.shells.programs(&session).is_empty() {
                        self.archive(at, &session);
                    } else {
                        self.ask_user(at, About::Archive { session });
                    }
                }
            }
            Action::MarkUnread { session } => {
                let activity = activity_of(&self.lives, &session);
                if let Some(session) = self.workspace.session_mut(&session)
                    && session.can_be_marked_unread(activity)
                {
                    session.mark_unread();
                }
            }
            Action::SetExpanded { project, on } => {
                if let Some(project) = self.workspace.project_mut(&project) {
                    project.expanded = on;
                }
            }
            Action::SetArchiveExpanded { project, on } => {
                if let Some(project) = self.workspace.project_mut(&project) {
                    project.archive_expanded = on;
                }
            }
            Action::SetInactiveExpanded { project, on } => {
                if let Some(project) = self.workspace.project_mut(&project) {
                    project.inactive_expanded = on;
                }
            }
            Action::SetGroupExpanded { group, on } => {
                self.workspace.sidebar.open(heading_of(&group), on);
            }
            Action::ArrangeSidebar { tab } => {
                let tab = tab_of(&tab);
                if let Some(screen) = self.screens.get_mut(at) {
                    screen.tab = tab;
                }
                self.workspace.sidebar.tab = tab;
                self.show_sessions(at);
                self.reveal_sidebar(at);
            }
            Action::KeepSession { session, pull } => {
                if let Some(session) = self.workspace.session_mut(&session) {
                    session.keep_after(pull);
                }
            }
            Action::Snooze { session, until } => {
                let until = match until {
                    SnoozeUntil::Hour => Snooze::Hour,
                    SnoozeUntil::Tomorrow => Snooze::Tomorrow,
                    SnoozeUntil::NextWeek => Snooze::NextWeek,
                    SnoozeUntil::Choose => return self.ask_user(at, About::Snooze { session }),
                };
                self.snooze(at, &session, until.until(now(), time_offset));
            }
            Action::EndSnooze { session } => {
                if let Some(session) = self.workspace.session_mut(&session) {
                    session.snoozed_until = None;
                }
            }
            Action::UndoPutAway { id } => self.undo_put_away(at, &id, Instant::now()),
            _ => {}
        }
    }

    /// Screens that show the session go on to the next, as when it is deleted.
    fn archive(&mut self, at: ScreenId, session: &str) {
        let Some(entry) = self.workspace.session(session) else {
            return;
        };
        let now = now();
        let put_away = PutAway::archives(entry, now);
        let was_selected = self.screens.selected(at) == Some(session);
        let onward = self.onward_from(session);
        self.workspace.archive(session, onward.last(), now);
        self.leave(onward);
        self.open_selected();
        let runs = self.stop_operations(session);
        let shells = self.close_shells(session);
        let one = One {
            put_away,
            was_selected,
            stops: !runs.is_empty() || !shells.is_empty(),
        };
        self.offer_undo(at, PutAwayKind::Archived, one, Instant::now());
    }

    /// The user agreed to what that ends.
    pub(super) fn archive_if_possible(&mut self, at: ScreenId, session: &str) {
        let activity = activity_of(&self.lives, session);
        let entry = self.workspace.session(session);
        if entry.is_some_and(|entry| entry.can_be_archived(activity)) {
            self.archive(at, session);
        }
    }

    /// `None` if nothing runs in the terminal, or the session cannot be archived now.
    pub(super) fn question_of_archive(&self, session: &str) -> Option<Question> {
        let activity = activity_of(&self.lives, session);
        let entry = self.workspace.session(session)?;
        let programs = self.shells.programs(session);
        (entry.can_be_archived(activity) && !programs.is_empty()).then(|| Question::Confirm {
            title: tr!("attention-archive-title", names = programs.join(", ")),
            message: tr!("attention-archive-message", count = programs.len()),
            button: tr!("attention-archive-button"),
        })
    }

    /// Whether commands run in the session, which archiving it stops.
    pub(super) fn archive_stops(&self, session: &str) -> bool {
        !self.active_runs(session).is_empty()
    }

    pub(super) fn can_snooze(&self, session: &str) -> bool {
        let activity = activity_of(&self.lives, session);
        let session = self.workspace.session(session);
        session.is_some_and(|session| session.can_be_snoozed(activity))
    }

    pub(super) fn snooze(&mut self, at: ScreenId, session: &str, until: i64) {
        let activity = activity_of(&self.lives, session);
        if let Some(session) = self.workspace.session_mut(session)
            && session.can_be_snoozed(activity)
        {
            let one = One {
                put_away: PutAway::snoozes(session, until),
                was_selected: false,
                stops: false,
            };
            session.snoozed_until = Some(until);
            self.offer_undo(at, PutAwayKind::Snoozed, one, Instant::now());
        }
        self.await_snooze();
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
        self.screens
            .iter()
            .any(|screen| screen.sight.in_view && screen.shows(session))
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

    /// The next session after the one selected on the screen that wants attention.
    pub(super) fn next_waiting(&self, at: ScreenId) -> Option<String> {
        let found = (self.workspace).attention(|session| activity_of(&self.lives, session));
        self.after_selected(at, &found)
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

    /// The sessions as the screen lists them.
    pub(super) fn sections(&self, screen: &Screen) -> Vec<Section<'_>> {
        self.workspace.sections(
            screen.view(),
            |session| activity_of(&self.lives, session),
            |session| self.is_at_rest(session),
        )
    }

    /// The session after the one selected on the screen, or before it, in the sidebar's order.
    pub(super) fn beside(&self, at: ScreenId, forward: bool) -> Option<String> {
        let found = self.workspace.beside(
            self.screens.get(at)?.view(),
            forward,
            |session| activity_of(&self.lives, session),
            |session| self.is_at_rest(session),
        );
        found.map(|session| session.id.clone())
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

    /// Where those go on to that have `left` before them, which is about to be archived or deleted:
    /// each screen to the next one that its sidebar shows.
    pub(super) fn onward_from(&self, left: &str) -> Onward {
        let next = |view| {
            let next = self.workspace.next_without(
                view,
                |session| activity_of(&self.lives, session),
                |session| self.is_at_rest(session),
            );
            next.and_then(|session| self.hold(&session.id))
        };
        let screens = self.screens.iter().filter(|screen| screen.shows(left));
        let screens: Vec<_> = screens
            .map(|screen| (screen.id, next(screen.view())))
            .collect();
        let last = screens.first().map(|(_, next)| next.clone());
        let last = last.unwrap_or_else(|| {
            next(View {
                tab: self.workspace.sidebar.tab,
                selected: Some(left),
                held: None,
                now: now(),
            })
        });
        Onward { screens, last }
    }

    pub(super) fn leave(&mut self, onward: Onward) {
        for (at, next) in onward.screens {
            if let Some(next) = &next
                && let Some(next) = self.workspace.session_mut(next.session())
            {
                next.settle();
            }
            if let Some(screen) = self.screens.get_mut(at) {
                screen.selected = next.as_ref().map(|next| next.session().to_owned());
                screen.held = next;
            }
        }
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
        if self.agents.settings.notifications.wants(Kind::Answer) {
            self.send_to_all(|| ToScreen::CallUser);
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
