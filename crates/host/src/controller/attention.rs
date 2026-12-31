// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user has something to do about, notifications of it, and putting sessions away.

use redshift_core::attention::{Alert, Snooze};
use redshift_core::text::visible;
use redshift_core::workspace::Session;
use redshift_os::{after, time_offset};

use super::question::About;
use super::screen::ScreenId;
use super::{State, now, refresh_soon, with};
use crate::contract::Action;
use crate::contract::SnoozeUntil;
use crate::message::{Notification, Sight, ToScreen};
use crate::snapshot::activity_of;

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
    });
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
                    self.archive(&session);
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
            Action::KeepSession { session, pull } => {
                if let Some(session) = self.workspace.session_mut(&session) {
                    session.kept_after = Some(pull);
                }
            }
            Action::Snooze { session, until } => {
                let until = match until {
                    SnoozeUntil::Hour => Snooze::Hour,
                    SnoozeUntil::Tomorrow => Snooze::Tomorrow,
                    SnoozeUntil::NextWeek => Snooze::NextWeek,
                    SnoozeUntil::Choose => return self.ask_user(at, About::Snooze { session }),
                };
                self.snooze(&session, until.until(now(), time_offset));
            }
            Action::EndSnooze { session } => {
                if let Some(session) = self.workspace.session_mut(&session) {
                    session.snoozed_until = None;
                }
            }
            _ => {}
        }
    }

    /// Screens that show the session go on to its neighbour, as when it is deleted.
    fn archive(&mut self, session: &str) {
        let next = self.workspace.archive(session, now());
        self.leave(session, next.as_deref());
        self.open_selected();
        self.stop_operations(session);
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

    pub(super) fn snooze(&mut self, session: &str, until: i64) {
        let activity = activity_of(&self.lives, session);
        if let Some(session) = self.workspace.session_mut(session)
            && session.can_be_snoozed(activity)
        {
            session.snoozed_until = Some(until);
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

    fn await_snooze(&mut self) {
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

    /// Nothing in a selected session is new once the user sees it.
    pub(super) fn settle_selected(&mut self) {
        for selected in self.screens.all_selected() {
            if self.sees(&selected)
                && let Some(session) = self.workspace.session_mut(&selected)
            {
                session.settle();
            }
        }
    }

    /// The next session after the one selected on the screen that wants attention.
    pub(super) fn next_waiting(&self, at: ScreenId) -> Option<String> {
        let found = self
            .workspace
            .attention(|session| activity_of(&self.lives, session));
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

    /// The session after the one selected on the screen, or before it, in the sidebar's order.
    pub(super) fn beside(&self, at: ScreenId, forward: bool) -> Option<String> {
        let found = self.workspace.beside(
            self.screens.selected(at),
            forward,
            now(),
            |session| activity_of(&self.lives, session),
            |session| self.is_at_rest(session),
        );
        found.map(|session| session.id.clone())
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
        self.send_to_all(|| ToScreen::CallUser);
        if let Some(alert) = alert {
            self.notify(session, alert);
        }
    }

    /// Says only which session it is and what it is about: others may see the screen.
    pub(super) fn notify(&mut self, session: &str, alert: Alert) {
        let Some(entry) = self.workspace.session(session) else {
            return;
        };
        let title = visible(&entry.title).into_owned();
        let project = self
            .workspace
            .project(&entry.project)
            .map_or_else(String::new, |project| visible(&project.name).into_owned());
        let text = || match alert {
            Alert::Approval => tr!("attention-notify-approval"),
            Alert::Question => tr!("attention-notify-question"),
            Alert::Done => tr!("attention-notify-done"),
            Alert::Failed => tr!("attention-notify-failed"),
            Alert::Limit => tr!("limit-notify"),
            Alert::Push => tr!("watch-notify-push"),
            Alert::Stuck => tr!("watch-notify-stuck"),
            Alert::Operation => tr!("operation-notify-failed"),
        };
        self.notified.insert(session.to_owned());
        self.send_to_all(|| {
            ToScreen::Notify(Notification {
                id: session.to_owned(),
                title: if title.is_empty() {
                    tr!("sidebar-untitled")
                } else {
                    title.clone()
                },
                project: project.clone(),
                text: text(),
            })
        });
    }

    /// Takes back the notifications of sessions that want no attention any more.
    pub(super) fn withdraw_notifications(&mut self) {
        if self.notified.is_empty() {
            return;
        }
        let wanted = self
            .workspace
            .attention(|session| activity_of(&self.lives, session));
        let old: Vec<String> = self
            .notified
            .extract_if(|id| wanted.iter().all(|session| session.id != *id))
            .collect();
        if !old.is_empty() {
            self.send_to_all(|| ToScreen::Withdraw(old.clone()));
        }
    }
}
