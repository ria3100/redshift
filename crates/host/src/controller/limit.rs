// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Sessions whose agent reached its usage limit: they go on after the reset if the user wants that.

use redshift_core::limit::{Hit, Limit, Offer, Stage};
use redshift_core::log;
use redshift_core::saving::Failing;
use redshift_core::store::Saved;
use redshift_core::timeline::{Item, Notice, Reason};
use redshift_core::workspace::{Activity, Outcome};
use redshift_os::after;

use super::usage::STALE;
use super::{From, Message, State, now, refresh_soon, with};
use crate::snapshot::seconds;
use redshift_protocol::contract::Action;
use redshift_protocol::contract::{LimitItem, LimitOffer, LimitState};

/// Told to the agent, in the name of the user.
pub(super) const RESUME: &str = "You were stopped by the usage limit. Continue where you left off. Files may \
                                 have changed in the meantime.";
/// Seconds between looks at the clock: it may be set, and the Mac may sleep.
const LONGEST_WAIT: i64 = 60;
/// Seconds until the next session goes on, or until one is tried again that could not begin.
const BETWEEN: i64 = 15;

/// Why the agent is told to go on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    /// The time that is booked has come.
    Due,
    /// The user does not wait for the reset. If the limit is not over, all stays as it was.
    Tries,
}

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
            Action::TryAtLimit { session } => {
                if let Some(entry) = self.workspace.session_mut(&session)
                    && (entry.limit).is_some_and(|limit| limit.can_be_tried(now()))
                {
                    entry.settle();
                    self.resume(&session, Start::Tries);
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
                    self.show_once_saved();
                }
            }
            Action::SetAutoResume { on } => {
                self.agents.settings.auto_resume = on;
                self.save_settings();
                if !on {
                    self.show_once_saved();
                }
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
            resets_at: None,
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
        let (Some(live), Some(entry)) = (
            self.lives.get_mut(session),
            self.workspace.session_mut(session),
        ) else {
            return (false, false);
        };
        let hit = Hit {
            resets_at,
            worked,
            for_watch: live.watch_turn.as_ref().is_some_and(|turn| !turn.mixed),
            frees_queue: !entry.queue.is_on_hold()
                || entry.limit.is_some_and(|limit| limit.frees_queue),
        };
        live.asked_at_limit = false;
        entry.limit = Limit::after(entry.limit.as_ref(), hit, books, now());
        let stage = entry.limit.map(|limit| limit.stage);
        self.limit_run(session, resets_at);
        (stage.is_some(), matches!(stage, Some(Stage::Booked { .. })))
    }

    /// Another turn than one at the limit ended, so what was told to go on did or never will.
    pub(super) fn settle_limit(&mut self, session: &str, outcome: Option<Outcome>) {
        let live = self.lives.get_mut(session);
        let asked = live.is_some_and(|live| std::mem::take(&mut live.asked_at_limit));
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.settle_limit(outcome, asked, now());
        }
    }

    /// The session starts over, so there is nothing to go on with.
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
        // What comes of a turn tells more.
        if (self.lives.get(session)).is_some_and(|live| live.working_since.is_some()) {
            return None;
        }
        let now = now();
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
            is_over: limit.is_over(now),
            is_due: limit.is_due(now),
            refused: limit.refused.into(),
            for_watch: limit.for_watch,
            offer: limit.offer(now).map(|offer| match offer {
                Offer::AfterReset => LimitOffer::AfterReset,
                Offer::Now => LimitOffer::Now,
                Offer::Again => LimitOffer::Again,
            }),
            can_try: limit.can_be_tried(now),
            can_cancel: limit.can_be_cancelled(),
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
            if self.resume(&session, Start::Due) {
                break;
            }
        }
    }

    /// Returns whether the agent is told to go on, as soon as that is saved.
    fn resume(&mut self, session: &str, start: Start) -> bool {
        self.open(session);
        let is_ready = self.can_resume(session);
        let agent = self.agent_of(session).filter(|_| is_ready);
        let (Some(_), Some(entry)) = (agent, self.workspace.session_mut(session)) else {
            return false;
        };
        let Some(limit) = &mut entry.limit else {
            return false;
        };
        if limit.for_watch {
            // It asks by itself again, after what the user has queued.
            let frees_queue = limit.frees_queue;
            entry.limit = None;
            if frees_queue {
                entry.queue.resume();
            }
            self.go_on(session);
            let live = self.lives.get(session);
            return live.is_some_and(|live| live.activity() != Activity::Idle);
        }
        let before = *limit;
        if start == Start::Due {
            limit.begin();
        }
        entry.updated_at = now();
        let begun = *limit;
        // Without this on record it could be said again after a crash.
        let saved = self.try_save_workspace();
        let owner = session.to_owned();
        let files = [Saved::Workspace];
        self.once_saved(saved, &files, Failing::Drop, move |state, saved| {
            state.go_on_at_limit(&owner, start, (before, begun), &saved);
        });
        true
    }

    fn can_resume(&self, session: &str) -> bool {
        let can_hear = self.can_hear(session);
        self.lives.get(session).is_some_and(|live| {
            can_hear
                && live.activity() == Activity::Idle
                && live.redo.is_none()
                && live.attaching.is_empty()
                && live.held.is_empty()
        })
    }

    fn go_on_at_limit(
        &mut self,
        session: &str,
        start: Start,
        (before, begun): (Limit, Limit),
        saved: &std::io::Result<()>,
    ) {
        let is_ready = self.can_resume(session);
        let agent = self.agent_of(session);
        let entry = self.workspace.session_mut(session);
        // The user may have changed it meanwhile.
        let entry = entry.filter(|entry| entry.limit == Some(begun));
        let (Some(agent), Some(entry)) = (agent, entry) else {
            return;
        };
        if let Err(error) = saved {
            log::could_not("go on after the limit, as that is not saved", error);
        }
        if saved.is_err() || !is_ready {
            entry.limit = Some(before);
            return self.save_workspace();
        }
        if let Some(live) = self.lives.get_mut(session) {
            live.asked_at_limit = start == Start::Tries;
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
    use redshift_core::queue::{QueueState, Queued};

    use super::super::ScreenId;
    use super::super::testing::with_sessions;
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

    fn at_limit(state: &mut State, reached: Stage) {
        state.open("a");
        state.workspace.session_mut("a").unwrap().limit = Some(Limit {
            resets_at: now() + 5000,
            stage: reached,
            refused: 0,
            for_watch: false,
            frees_queue: false,
        });
    }

    fn queued() -> Queued {
        Queued {
            id: "q".into(),
            text: "Next".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        }
    }

    #[test]
    fn nothing_of_the_queue_is_sent_before_the_reset() {
        let (mut state, data) = with_sessions();
        at_limit(&mut state, Stage::Reached);
        let entry = state.workspace.session_mut("a").unwrap();
        entry.queue.push(queued());
        entry.queue.hold();
        let session = "a".to_owned();
        let resumable = |state: &State| {
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            let menus = state.menus(screen).selected.unwrap();
            (menus.has_queue_on_hold, menus.queue_awaits_reset)
        };
        assert_eq!(resumable(&state), (true, true));
        state.perform(ScreenId::WINDOW, Action::ResumeQueue { session });
        assert_eq!(resumable(&state), (false, false), "it goes on by itself");
        let entry = state.workspace.session("a").unwrap();
        assert_eq!(entry.queue.items().len(), 1);
        assert_eq!(entry.queue_state(now()), QueueState::AfterReset);
        assert!(matches!(entry.limit.unwrap().stage, Stage::Booked { .. }));
        assert_eq!(state.lives["a"].activity(), Activity::Idle);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn only_what_is_booked_is_due_when_its_time_has_come() {
        let (mut state, data) = with_sessions();
        let now = now();
        let (past, later) = (now - 1, now + 5000);
        for (stage, resets_at, is_due) in [
            (Stage::Booked { at: later }, past - 5000, false),
            (Stage::Booked { at: past }, later, true),
            (Stage::Reached, past - 5000, false),
        ] {
            at_limit(&mut state, stage);
            let limit = &mut state.workspace.session_mut("a").unwrap().limit;
            limit.as_mut().unwrap().resets_at = resets_at;
            assert_eq!(state.limit_item("a").unwrap().is_due, is_due, "{stage:?}");
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_is_booked_stays_until_the_agent_did_what_the_user_said() {
        let (mut state, data) = with_sessions();
        let at = now() + 5000;
        at_limit(&mut state, Stage::Booked { at });
        let standing = |state: &State| {
            let limit = state.workspace.session("a").unwrap().limit;
            limit.map(|limit| limit.stage)
        };
        let ask = |state: &mut State| {
            let live = state.lives.get_mut("a").unwrap();
            live.asked_at_limit = true;
        };
        assert!(state.limit_item("a").is_some_and(|item| item.can_try));
        ask(&mut state);
        state.lives.get_mut("a").unwrap().working_since = Some(now());
        assert!(state.limit_item("a").is_none(), "the turn tells more");
        state.lives.get_mut("a").unwrap().working_since = None;
        state.settle_limit("a", None);
        assert_eq!(standing(&state), Some(Stage::Booked { at }), "stopped");

        ask(&mut state);
        state.note_limit("a", now() + 9000, false);
        let booked = standing(&state);
        assert!(matches!(booked, Some(Stage::Booked { at: later }) if later > at));
        state.settle_limit("a", Some(Outcome::Done));
        assert_eq!(standing(&state), booked, "the agent did something else");

        ask(&mut state);
        state.settle_limit("a", Some(Outcome::Done));
        assert_eq!(standing(&state), None);
        std::fs::remove_dir_all(data).unwrap();
    }
}
