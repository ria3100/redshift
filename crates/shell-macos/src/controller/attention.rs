// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user has something to do about, notifications of it, and putting sessions away.

use redshift_core::attention::{Alert, Snooze};
use redshift_core::text::visible;
use redshift_core::workspace::{Activity, Session};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSRequestUserAttentionType};

use super::screen::ScreenId;
use super::{State, now, refresh_soon, with};
use crate::cocoa::{after, ask_time, time_offset};
use crate::snapshot::activity_of;
use crate::swift_ui::Action;
use crate::swift_ui::contract::SnoozeUntil;

/// Seconds between looks at the clock while a session is snoozed: it may be set, and the Mac may
/// sleep.
const LONGEST_WAIT: f64 = 60.0;

fn of_session(session: &str, f: impl FnOnce(&Session, Activity) -> bool) -> bool {
    with(|state| {
        let activity = activity_of(&state.lives, session);
        state
            .workspace
            .session(session)
            .is_some_and(|session| f(session, activity))
    })
    .unwrap_or_default()
}

pub(crate) fn is_archived(session: &str) -> bool {
    of_session(session, |session, _| session.archived)
}

pub(crate) fn is_snoozed(session: &str) -> bool {
    of_session(session, |session, _| session.snoozed_until.is_some())
}

pub(crate) fn can_archive(session: &str) -> bool {
    of_session(session, Session::can_be_archived)
}

pub(crate) fn can_snooze(session: &str) -> bool {
    of_session(session, Session::can_be_snoozed)
}

/// Whether what a notification says is still so.
pub(crate) fn is_notified(session: &str) -> bool {
    with(|state| state.notified.contains(session)).unwrap_or_default()
        || super::schedule::is_notified(session)
}

/// Asks the user for the time.
pub(super) fn snooze_until_chosen(session: &str) {
    let Some(mtm) = MainThreadMarker::new().filter(|_| can_snooze(session)) else {
        return;
    };
    let suggested = Snooze::Tomorrow.until(now(), time_offset);
    let chosen = ask_time(
        mtm,
        &tr!("attention-choose-title"),
        &tr!("attention-choose-button"),
        now() + 60,
        suggested,
    );
    if let Some(until) = chosen {
        with(|state| state.snooze(session, until));
    }
}

impl State {
    pub(super) fn put_away(&mut self, action: Action) {
        match action {
            Action::SetArchived { session, on } => {
                let activity = activity_of(&self.lives, &session);
                let mut stops = false;
                if let Some(session) = self.workspace.session_mut(&session) {
                    if !on {
                        session.bring_back();
                    } else if session.can_be_archived(activity) {
                        session.archive(now());
                        stops = true;
                    }
                }
                if stops {
                    self.stop_operations(&session);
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
                    // The user is asked for the time first.
                    SnoozeUntil::Choose => return,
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

    fn snooze(&mut self, session: &str, until: i64) {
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
        let seen = if crate::app::is_in_view() {
            self.screens.all_selected()
        } else {
            Vec::new()
        };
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
        self.screens.is_shown(session) && crate::app::is_in_view()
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

    /// The agent waits for the user. `alert` is `None` if it did already.
    pub(super) fn call_user(&mut self, session: &str, alert: Option<Alert>) {
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.bring_back();
        }
        self.save_workspace();
        if self.sees(session) {
            return;
        }
        ask_for_attention();
        if let Some(alert) = alert {
            self.notify(session, alert);
        }
    }

    /// Says only which session it is and what it is about: others may see the screen.
    pub(super) fn notify(&mut self, session: &str, alert: Alert) {
        let Some(entry) = self.workspace.session(session) else {
            return;
        };
        let title = if entry.title.is_empty() {
            tr!("sidebar-untitled")
        } else {
            visible(&entry.title).into_owned()
        };
        let project = self
            .workspace
            .project(&entry.project)
            .map_or_else(String::new, |project| visible(&project.name).into_owned());
        let text = match alert {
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
        crate::notify::post(session.to_owned(), title, project, text);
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
            crate::notify::withdraw(&old);
        }
    }
}

/// Bounces the Dock icon once, if another app is in front.
fn ask_for_attention() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm)
            .requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
    }
}
