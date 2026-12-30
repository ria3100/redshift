// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Sessions whose agent reached its usage limit: they go on after the reset if the user wants that.

use redshift_core::limit::{Hit, Limit, Stage};
use redshift_core::timeline::{Item, Notice, Reason};
use redshift_core::workspace::{Activity, Outcome};

use super::usage::STALE;
use super::{From, Message, State, now, refresh_soon, with};
use crate::cocoa::after;
use crate::snapshot::seconds;
use crate::swift_ui::Action;
use crate::swift_ui::contract::{LimitItem, LimitState};

/// Told to the agent, in the name of the user.
pub(super) const RESUME: &str = "The usage limit has been reset. Continue where you left off. Files may have \
                      changed in the meantime.";
/// Seconds between looks at the clock: it may be set, and the Mac may sleep.
const LONGEST_WAIT: i64 = 60;
/// Seconds until the next session goes on, or until one is tried again that could not begin.
const BETWEEN: i64 = 15;

/// The agent did something since it was told to go on.
fn worked(items: &[Item]) -> bool {
    items
        .iter()
        .rev()
        .take_while(|item| {
            !matches!(
                item,
                Item::App {
                    reason: Reason::Limit,
                    ..
                }
            )
        })
        .any(|item| matches!(item, Item::Assistant { .. } | Item::Tool(_)))
}

/// Whether the session waits to go on by itself, for the menu. `None` if it is at no limit that the
/// user decides about.
pub(crate) fn is_booked(session: &str) -> Option<bool> {
    with(|state| state.limit_item(session))
        .flatten()
        .filter(|item| !item.for_watch)
        .map(|item| item.state == LimitState::Booked)
}

impl State {
    pub(super) fn perform_limit(&mut self, action: Action) {
        match action {
            Action::ResumeAfterLimit { session } => {
                if let Some(entry) = self.workspace.session_mut(&session)
                    && let Some(limit) = &mut entry.limit
                {
                    limit.book(now());
                    entry.settle();
                    self.go_on_after_limits();
                    self.await_times();
                }
            }
            Action::CancelResume { session } => {
                if let Some(entry) = self.workspace.session_mut(&session)
                    && let Some(limit) = &mut entry.limit
                {
                    if limit.stage == Stage::Asks {
                        entry.limit = None;
                    } else {
                        limit.cancel();
                    }
                }
            }
            Action::SetAutoResume { on } => {
                self.agents.settings.auto_resume = on;
                self.save_settings();
            }
            Action::ReadUsage => self.look_at_usage(super::usage::RECENT),
            _ => {}
        }
    }

    /// Ends the turn that a limit stopped.
    pub(super) fn reached_limit(&mut self, session: &str, resets_at: i64, text: String) {
        let Some(live) = self.lives.get(session) else {
            return;
        };
        let worked = worked(live.exchange.timeline.items());
        let (at_limit, goes_on) = self.note_limit(session, resets_at, worked);
        let notice = Notice::Failed {
            text,
            needs_setup: false,
            at_limit,
        };
        // One that goes on by itself needs nobody.
        let outcome = (!goes_on).then_some(Outcome::Failed);
        if let Some(live) = self.lives.get_mut(session) {
            live.met_limit = at_limit;
        }
        self.end_turn(session, Some(notice), outcome);
        self.await_times();
    }

    /// A worker reached the limit. Returns whether it can go on after it.
    pub(super) fn worker_at_limit(&mut self, session: &str, talk: &str, resets_at: i64) -> bool {
        let live = self.lives.get(session);
        let Some(talk) = live.and_then(|live| live.errands.talks.get(talk)) else {
            return false;
        };
        let worked = worked(talk.exchange.timeline.items());
        let (at_limit, _) = self.note_limit(session, resets_at, worked);
        self.await_times();
        at_limit
    }

    /// Returns whether something can go on after the limit, and whether it does so by itself.
    fn note_limit(&mut self, session: &str, resets_at: i64, worked: bool) -> (bool, bool) {
        let books = self.agents.settings.auto_resume;
        let (Some(live), Some(entry)) =
            (self.lives.get(session), self.workspace.session_mut(session))
        else {
            return (false, false);
        };
        let hit = Hit {
            resets_at,
            worked,
            for_watch: live.watch_turn.as_ref().is_some_and(|turn| !turn.mixed),
            frees_queue: !entry.queue.is_on_hold(),
        };
        entry.limit = Limit::after(entry.limit.as_ref(), hit, books, now());
        let stage = entry.limit.map(|limit| limit.stage);
        self.limit_run(session, resets_at);
        (stage.is_some(), matches!(stage, Some(Stage::Booked { .. })))
    }

    /// Another turn than one at the limit ended, so what was told to go on did or never will.
    pub(super) fn settle_limit(&mut self, session: &str, outcome: Option<Outcome>) {
        let Some(entry) = self.workspace.session_mut(session) else {
            return;
        };
        if let Some(limit) = entry.limit.take_if(|limit| limit.stage == Stage::Resuming)
            && limit.frees_queue
            && outcome == Some(Outcome::Done)
        {
            entry.queue.resume();
        }
    }

    /// The user said something, so nothing is said for them.
    pub(super) fn drop_limit(&mut self, session: &str) {
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.limit.take_if(|limit| limit.stage != Stage::Resuming);
        }
    }

    pub(super) fn is_limited(&self, session: &str) -> bool {
        let entry = self.workspace.session(session);
        entry
            .and_then(|entry| entry.limit)
            .is_some_and(|limit| limit.holds(now()))
    }

    pub(super) fn limit_item(&self, session: &str) -> Option<LimitItem> {
        let limit = self.workspace.session(session)?.limit?;
        let state = match limit.stage {
            Stage::Reached => LimitState::Reached,
            Stage::Booked { .. } => LimitState::Booked,
            Stage::Resuming => return None,
            Stage::Asks => LimitState::Asks,
            Stage::GaveUp => LimitState::GaveUp,
        };
        Some(LimitItem {
            state,
            at: seconds(match limit.stage {
                Stage::Booked { at } => at,
                _ => limit.resets_at,
            }),
            is_over: limit.is_over(now()),
            refused: limit.refused.into(),
            for_watch: limit.for_watch,
        })
    }

    /// Lets the first session go on whose time has come. The others follow one by one.
    fn go_on_after_limits(&mut self) {
        let is_due = |limit: Option<Limit>| limit.is_some_and(|limit| limit.is_due(now()));
        let sessions = self.workspace.sessions.iter();
        let due: Vec<String> = sessions
            .filter(|entry| is_due(entry.limit))
            .map(|entry| entry.id.clone())
            .collect();
        for session in due {
            if self.resume(&session) {
                break;
            }
        }
    }

    /// Returns whether the agent is told to go on.
    fn resume(&mut self, session: &str) -> bool {
        self.open(session);
        let can_hear = self.can_hear(session);
        let is_ready = self.lives.get(session).is_some_and(|live| {
            can_hear
                && live.activity() == Activity::Idle
                && live.redo.is_none()
                && live.attaching == 0
                && live.held.is_empty()
        });
        let agent = self.agent_of(session).filter(|_| is_ready);
        let (Some(agent), Some(entry)) = (agent, self.workspace.session_mut(session)) else {
            return false;
        };
        let Some(limit) = &mut entry.limit else {
            return false;
        };
        if limit.for_watch {
            // It asks by itself again.
            entry.limit = None;
            return false;
        }
        let before = *limit;
        limit.begin();
        entry.updated_at = now();
        // Without this on record it could be said again after a crash.
        if let Err(error) = self.store.save_workspace(&self.workspace) {
            eprintln!("redshift: a session does not go on, as that could not be saved: {error}");
            if let Some(entry) = self.workspace.session_mut(session) {
                entry.limit = Some(before);
            }
            return false;
        }
        self.mix(session);
        let resumes_worker = self.has_limited_worker(session);
        if let Some(live) = self.lives.get_mut(session)
            && resumes_worker
        {
            live.resumes_worker = true;
            live.working_since = Some(now());
        } else if let Some(live) = self.lives.get_mut(session) {
            live.request.resume();
            // The part before the limit is not known any more.
            live.spent.add(None);
            live.working_since = Some(now());
            live.waiting = std::mem::take(&mut live.unheard);
            live.waiting
                .push(Message::new(From::Resume, agent, RESUME, &[]));
            live.exchange.timeline.push(Item::App {
                text: RESUME.to_owned(),
                reason: Reason::Limit,
            });
        }
        self.prepare(session);
        self.save_items(session);
        true
    }

    /// Waits until a limit or a value of an allowance is over.
    pub(super) fn await_times(&mut self) {
        let now = now();
        let limits = self.workspace.sessions.iter();
        let limits = limits.filter_map(|entry| entry.limit?.next(now));
        let Some(next) = limits.chain(self.allowances.next(now)).min() else {
            return;
        };
        let wait = if next <= now {
            BETWEEN
        } else {
            (next - now).min(LONGEST_WAIT)
        };
        self.clock += 1;
        let clock = self.clock;
        after(i32::try_from(wait).map_or(1.0, f64::from), move || {
            with(|state| {
                // Otherwise another wait took the place of this one.
                if state.clock == clock {
                    state.go_on_after_limits();
                    state.look_at_usage(STALE);
                    state.save_workspace();
                    state.await_times();
                }
            });
            refresh_soon();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_came_after_the_request_counts_as_work() {
        let said = || Item::Assistant { text: "a".into() };
        let resumes = || Item::App {
            text: RESUME.into(),
            reason: Reason::Limit,
        };
        assert!(worked(&[said()]));
        assert!(!worked(&[said(), resumes()]));
        assert!(worked(&[resumes(), said()]));
        assert!(!worked(&[
            said(),
            resumes(),
            Item::Notice(Notice::Interrupted)
        ]));
    }
}
