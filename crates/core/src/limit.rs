// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A session whose agent reached its usage limit: when it goes on, and who has it go on.
//!
//! Nothing is sent from here. [`Limit::begin`] is recorded before the message is sent, so after a
//! crash it is not sent a second time.

use serde::{Deserialize, Serialize};

use crate::queue::QueueState;
use crate::workspace::{Outcome, Session};

/// Seconds after the reset at which the agent goes on: its clock and this one can differ.
const MARGIN: i64 = 60;
/// Seconds between tries when the agent still cannot go on and names no later reset.
const WAITS: [i64; 2] = [5 * 60, 15 * 60];
/// Tries without success after which the user has to decide.
pub const MOST_TRIES: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum Stage {
    /// The user decides whether it goes on by itself.
    Reached,
    /// It goes on by itself at this time, in seconds since 1970.
    Booked { at: i64 },
    /// It was told to go on, and the turn has not ended.
    Resuming,
    /// The app quit while it was booked, so the user is asked again.
    Asks,
    /// It could not go on after all tries.
    GaveUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    /// Seconds since 1970.
    pub resets_at: i64,
    #[serde(flatten)]
    pub stage: Stage,
    /// How often it was told to go on and could not.
    pub refused: u8,
    /// The turn was the watch's, which asks again itself when the time has come.
    pub for_watch: bool,
    /// The queue is on hold only for the limit, or the user wants it to go on, so it does once the
    /// agent works again.
    pub frees_queue: bool,
}

/// A turn that ended at the limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    /// Seconds since 1970, as the agent said last.
    pub resets_at: i64,
    /// The agent did something in the turn before.
    pub worked: bool,
    pub for_watch: bool,
    pub frees_queue: bool,
}

/// How the user can have it go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    AfterReset,
    /// The reset is past.
    Now,
    /// It was past at the last try too.
    Again,
}

impl Limit {
    /// What follows from `hit`, after what was known `before`. `books` is whether a session goes on
    /// by itself without being asked. `None` if it is not known when the limit is over; the turn
    /// failed like any other then.
    pub fn after(before: Option<&Self>, hit: Hit, books: bool, now: i64) -> Option<Self> {
        let is_ahead = hit.resets_at > now;
        let new = |stage| Self {
            resets_at: hit.resets_at,
            stage,
            refused: 0,
            for_watch: hit.for_watch,
            frees_queue: hit.frees_queue,
        };
        let booked = Stage::Booked {
            at: hit.resets_at.saturating_add(MARGIN),
        };
        match before {
            Some(before) if before.stage == Stage::Resuming && !hit.worked => {
                let refused = before.refused.saturating_add(1);
                let wait = WAITS.get(usize::from(refused) - 1);
                let stage = match wait {
                    _ if refused >= MOST_TRIES => Stage::GaveUp,
                    _ if is_ahead => booked,
                    Some(wait) => Stage::Booked {
                        at: now.saturating_add(*wait),
                    },
                    None => Stage::GaveUp,
                };
                Some(Self {
                    resets_at: if is_ahead {
                        hit.resets_at
                    } else {
                        before.resets_at
                    },
                    stage,
                    refused,
                    ..*before
                })
            }
            // The agent began by itself meanwhile, as when a command of its own ended.
            Some(before) if matches!(before.stage, Stage::Booked { .. }) => Some(if is_ahead {
                Self {
                    resets_at: hit.resets_at,
                    stage: booked,
                    ..*before
                }
            } else {
                *before
            }),
            _ if !is_ahead => None,
            _ if books || hit.for_watch => Some(new(booked)),
            _ => Some(new(Stage::Reached)),
        }
    }

    /// The user wants it to go on once it can, which may be now.
    pub fn book(&mut self, now: i64) {
        if matches!(self.stage, Stage::Reached | Stage::Asks | Stage::GaveUp) {
            self.refused = 0;
            self.stage = Stage::Booked {
                at: self.can_go_on_at().max(now),
            };
        }
    }

    /// The user does not want that any more.
    pub fn cancel(&mut self) {
        if matches!(self.stage, Stage::Booked { .. }) {
            self.stage = Stage::Reached;
        }
    }

    /// The time has come. That is asked of the clock each time, which may be set and goes on while
    /// the Mac sleeps.
    pub fn is_due(&self, now: i64) -> bool {
        matches!(self.stage, Stage::Booked { at } if at <= now)
    }

    /// Nothing may begin in the session by itself, except what is booked when it is due.
    pub fn holds(&self, now: i64) -> bool {
        match self.stage {
            Stage::Reached => now < self.can_go_on_at(),
            Stage::Booked { .. } => !(self.for_watch && self.is_due(now)),
            Stage::Resuming | Stage::Asks | Stage::GaveUp => true,
        }
    }

    /// The limit is not over, as far as is known.
    pub fn waits(&self, now: i64) -> bool {
        match self.stage {
            Stage::Booked { at } => now < at,
            Stage::Resuming => false,
            Stage::Reached | Stage::Asks | Stage::GaveUp => !self.is_over(now),
        }
    }

    pub fn offer(&self, now: i64) -> Option<Offer> {
        match self.stage {
            _ if self.for_watch => None,
            Stage::Booked { .. } | Stage::Resuming => None,
            _ if self.waits(now) => Some(Offer::AfterReset),
            Stage::GaveUp => Some(Offer::Again),
            Stage::Reached | Stage::Asks => Some(Offer::Now),
        }
    }

    pub fn can_be_cancelled(&self) -> bool {
        !self.for_watch && matches!(self.stage, Stage::Booked { .. } | Stage::Asks)
    }

    /// The user can have it go on before the reset, whose time may be wrong.
    pub fn can_be_tried(&self, now: i64) -> bool {
        !self.for_watch && self.waits(now)
    }

    /// Waiting for the reset is over.
    pub fn is_over(&self, now: i64) -> bool {
        self.can_go_on_at() <= now
    }

    /// When what this says is another thing than now. A time that is past if something is due.
    pub fn next(&self, now: i64) -> Option<i64> {
        match self.stage {
            Stage::Booked { at } => Some(at),
            Stage::Reached | Stage::Asks | Stage::GaveUp => {
                Some(self.can_go_on_at()).filter(|at| *at > now)
            }
            Stage::Resuming => None,
        }
    }

    pub fn begin(&mut self) {
        self.stage = Stage::Resuming;
    }

    /// After a restart nothing goes on unasked. `None` if it is not known what became of it.
    #[must_use]
    pub fn restored(self) -> Option<Self> {
        let stage = match self.stage {
            // The watch goes on after a restart as it does without a limit.
            Stage::Booked { .. } if self.for_watch => self.stage,
            Stage::Booked { .. } => Stage::Asks,
            Stage::Resuming => return None,
            other => other,
        };
        Some(Self {
            stage,
            frees_queue: false,
            ..self
        })
    }

    fn can_go_on_at(&self) -> i64 {
        can_go_on_at(self.resets_at)
    }
}

impl Session {
    /// The user wants the queue to go on. While the limit is not over, that is after the reset.
    pub fn resume_queue(&mut self, now: i64) {
        match self.limit.as_mut().filter(|limit| limit.waits(now)) {
            Some(limit) => {
                limit.book(now);
                limit.frees_queue = true;
            }
            None => self.queue.resume(),
        }
    }

    /// Whether the limit keeps the queue from going on, which then is on hold for it.
    pub fn holds_queue_at_limit(&mut self, now: i64) -> bool {
        let Some(limit) = self.limit.as_mut().filter(|limit| limit.waits(now)) else {
            return false;
        };
        if self.queue.goes_on() {
            limit.frees_queue = true;
            self.queue.hold();
        }
        true
    }

    pub fn queue_state(&self, now: i64) -> QueueState {
        let frees = self.limit.filter(|limit| limit.frees_queue);
        match frees.map(|limit| limit.stage) {
            _ if self.is_lost() => QueueState::Lost,
            _ if !self.queue.is_on_hold() => QueueState::Goes,
            Some(Stage::Resuming) => QueueState::Goes,
            Some(Stage::Booked { .. }) => QueueState::AfterReset,
            _ if self.limit.is_some_and(|limit| limit.waits(now)) => QueueState::AtLimit,
            _ => QueueState::OnHold,
        }
    }

    /// A turn ended, and not at the limit. `asked` is whether the user had the agent do something
    /// in it: only if that was done, or the reset is past, is the limit over.
    pub fn settle_limit(&mut self, outcome: Option<Outcome>, asked: bool, now: i64) {
        let is_done = outcome == Some(Outcome::Done);
        let settled = self.limit.take_if(|limit| {
            limit.stage == Stage::Resuming || (asked && (is_done || !limit.waits(now)))
        });
        if settled.is_some_and(|limit| limit.frees_queue) && is_done {
            self.queue.resume();
        }
    }
}

/// When an agent whose allowance is reset at `resets_at` is asked again.
pub(crate) fn can_go_on_at(resets_at: i64) -> i64 {
    resets_at.saturating_add(MARGIN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentId;
    use crate::queue::Queued;

    const RESET: i64 = 10_000;

    fn hit(resets_at: i64) -> Hit {
        Hit {
            resets_at,
            worked: false,
            for_watch: false,
            frees_queue: true,
        }
    }

    fn at(limit: &Limit) -> i64 {
        match limit.stage {
            Stage::Booked { at } => at,
            other => panic!("not booked: {other:?}"),
        }
    }

    #[test]
    fn it_goes_on_after_the_reset_only_if_that_is_wanted() {
        let mut limit = Limit::after(None, hit(RESET), false, 5000).unwrap();
        assert_eq!(limit.stage, Stage::Reached);
        assert!(!limit.is_due(RESET * 2));
        limit.book(5000);
        assert!(!limit.is_due(RESET), "not at the very second");
        assert!(limit.is_due(RESET + MARGIN));
        limit.cancel();
        assert!(!limit.is_due(RESET * 2));
        limit.book(RESET * 2);
        assert!(limit.is_due(RESET * 2), "at once when the reset is past");
        let booked = Limit::after(None, hit(RESET), true, 5000).unwrap();
        assert_eq!(at(&booked), RESET + MARGIN);
    }

    #[test]
    fn without_a_reset_ahead_it_is_a_failure_like_others() {
        assert_eq!(Limit::after(None, hit(RESET), true, RESET), None);
        let mut worked = Limit::after(None, hit(RESET), true, 0).unwrap();
        worked.begin();
        let again = Hit {
            worked: true,
            ..hit(RESET)
        };
        assert_eq!(Limit::after(Some(&worked), again, true, RESET + 100), None);
    }

    #[test]
    fn it_tries_three_times_with_growing_waits() {
        let mut limit = Limit::after(None, hit(RESET), true, 0).unwrap();
        let mut now = at(&limit);
        for wait in WAITS {
            limit.begin();
            assert!(!limit.is_due(i64::MAX), "sent once");
            limit = Limit::after(Some(&limit), hit(RESET), true, now).unwrap();
            assert_eq!(at(&limit), now + wait);
            now += wait;
        }
        limit.begin();
        limit = Limit::after(Some(&limit), hit(RESET), true, now).unwrap();
        assert_eq!((limit.stage, limit.refused), (Stage::GaveUp, MOST_TRIES));
        assert!(limit.holds(i64::MAX));
        limit.book(now);
        assert_eq!(limit.refused, 0, "the user begins anew");
        assert!(limit.is_due(now));
    }

    #[test]
    fn a_later_reset_moves_the_next_try() {
        let mut limit = Limit::after(None, hit(RESET), true, 0).unwrap();
        limit.begin();
        let later = Limit::after(Some(&limit), hit(RESET * 3), true, RESET + 100).unwrap();
        assert_eq!(at(&later), RESET * 3 + MARGIN);
        assert_eq!(later.refused, 1, "it counts all the same");
        let own = Limit::after(Some(&later), hit(RESET * 4), false, RESET * 2).unwrap();
        assert_eq!(at(&own), RESET * 4 + MARGIN, "what is booked stays so");
        assert_eq!(own.refused, 1);
        let past = Limit::after(Some(&later), hit(1), false, RESET * 2).unwrap();
        assert_eq!(past, later);
    }

    #[test]
    fn a_limit_after_new_work_is_a_new_one() {
        let mut limit = Limit::after(None, hit(RESET), true, 0).unwrap();
        limit.refused = 2;
        limit.begin();
        let next = Hit {
            worked: true,
            ..hit(RESET * 2)
        };
        let new = Limit::after(Some(&limit), next, false, RESET + 100).unwrap();
        assert_eq!((new.stage, new.refused), (Stage::Reached, 0));
    }

    #[test]
    fn a_clock_that_is_set_only_moves_the_time() {
        let limit = Limit::after(None, hit(RESET), true, 5000).unwrap();
        assert!(limit.is_due(RESET * 9), "set forward, or slept");
        assert!(!limit.is_due(-5), "set back");
        assert!(limit.is_due(RESET + MARGIN));
    }

    #[test]
    fn nothing_goes_on_unasked_after_a_restart() {
        let mut limit = Limit::after(None, hit(RESET), true, 0).unwrap();
        let asks = limit.restored().unwrap();
        assert_eq!(asks.stage, Stage::Asks);
        assert!(!asks.is_due(i64::MAX));
        assert!(!asks.frees_queue);
        limit.begin();
        assert_eq!(limit.restored(), None, "it may have been sent");
        let reached = Limit::after(None, hit(RESET), false, 0).unwrap();
        assert_eq!(reached.restored().unwrap().stage, Stage::Reached);
    }

    #[test]
    fn the_watch_begins_only_when_it_is_time() {
        let watch = Hit {
            for_watch: true,
            ..hit(RESET)
        };
        let limit = Limit::after(None, watch, false, 0).unwrap();
        assert!(limit.holds(RESET));
        assert!(!limit.holds(RESET + MARGIN));
        assert_eq!(
            limit.restored(),
            Some(Limit {
                frees_queue: false,
                ..limit
            })
        );
        let own = Limit::after(None, hit(RESET), true, 0).unwrap();
        assert!(own.holds(RESET * 2), "what is booked goes first");
        let reached = Limit::after(None, hit(RESET), false, 0).unwrap();
        assert!(reached.holds(RESET));
        assert!(!reached.holds(RESET + MARGIN));
    }

    fn limited(stage: Stage, frees_queue: bool) -> Session {
        let mut session = Session::new("p", &AgentId::ClaudeCode, 0);
        session.queue.push(Queued {
            id: "q".into(),
            text: "Next".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        });
        session.queue.hold();
        session.limit = Limit::after(None, hit(RESET), false, 0).map(|limit| Limit {
            stage,
            frees_queue,
            ..limit
        });
        session
    }

    #[test]
    fn resuming_the_queue_during_the_limit_is_resuming_after_the_reset() {
        let mut session = limited(Stage::Reached, false);
        assert_eq!(session.queue_state(5000), QueueState::AtLimit);
        assert_eq!(session.queue_state(RESET * 2), QueueState::OnHold);
        session.resume_queue(5000);
        assert!(session.queue.is_on_hold(), "nothing goes now");
        assert_eq!(at(&session.limit.unwrap()), RESET + MARGIN);
        assert_eq!(session.queue_state(5000), QueueState::AfterReset);

        let mut booked = limited(Stage::Booked { at: RESET * 3 }, false);
        assert_eq!(booked.queue_state(5000), QueueState::AtLimit, "its own");
        booked.resume_queue(RESET * 2);
        assert_eq!(
            at(&booked.limit.unwrap()),
            RESET * 3,
            "a later try stays so"
        );
        assert_eq!(booked.queue_state(RESET * 2), QueueState::AfterReset);

        let mut over = limited(Stage::Asks, false);
        over.resume_queue(RESET * 2);
        assert!(over.queue.goes_on());
        assert_eq!(over.queue_state(RESET * 2), QueueState::Goes);
    }

    #[test]
    fn a_message_queued_during_the_limit_waits_for_the_reset() {
        let mut session = limited(Stage::Booked { at: RESET }, false);
        assert!(session.holds_queue_at_limit(5000));
        assert!(!session.limit.unwrap().frees_queue, "it was on hold before");
        session.queue.resume();
        assert!(session.holds_queue_at_limit(5000));
        assert_eq!(session.queue_state(5000), QueueState::AfterReset);
        session.queue.resume();
        assert!(!session.holds_queue_at_limit(RESET));
        assert!(session.queue.goes_on());
        session.limit = None;
        assert!(!session.holds_queue_at_limit(0));
    }

    #[test]
    fn what_the_user_says_ends_the_limit_only_if_the_agent_does_it() {
        let booked = Stage::Booked { at: RESET };
        let settled = |stage, outcome, asked, now| {
            let mut session = limited(stage, true);
            session.settle_limit(outcome, asked, now);
            (session.limit.is_none(), session.queue.goes_on())
        };
        let done = Some(Outcome::Done);
        for stage in [booked, Stage::Reached, Stage::Asks, Stage::GaveUp] {
            for failed in [None, Some(Outcome::Failed)] {
                let kept = settled(stage, failed, true, 5000);
                assert_eq!(kept, (false, false), "{stage:?}, {failed:?}");
                let past = settled(stage, failed, true, RESET * 2);
                assert_eq!(past, (true, false), "{stage:?}, {failed:?}, past");
            }
            assert_eq!(settled(stage, done, true, 5000), (true, true), "{stage:?}");
            let other = settled(stage, done, false, 5000);
            assert_eq!(other, (false, false), "the agent began by itself");
        }
        assert_eq!(settled(Stage::Resuming, done, false, 0), (true, true));
        assert_eq!(settled(Stage::Resuming, None, false, 0), (true, false));
    }

    #[test]
    fn a_message_that_is_refused_keeps_what_is_booked() {
        let booked = Limit::after(None, hit(RESET), true, 0);
        for resets_at in [RESET, 1] {
            let after = Limit::after(booked.as_ref(), hit(resets_at), false, 5000);
            assert_eq!(after, booked);
        }
    }

    #[test]
    fn it_can_be_tried_before_the_reset() {
        let limit = |stage| limited(stage, false).limit.unwrap();
        let booked = Stage::Booked { at: RESET * 3 };
        for (stage, before, after) in [
            (Stage::Reached, Some(Offer::AfterReset), Some(Offer::Now)),
            (Stage::Asks, Some(Offer::AfterReset), Some(Offer::Now)),
            (Stage::GaveUp, Some(Offer::AfterReset), Some(Offer::Again)),
            (booked, None, None),
            (Stage::Resuming, None, None),
        ] {
            let limit = limit(stage);
            assert_eq!(limit.offer(0), before, "{stage:?}");
            assert_eq!(limit.offer(RESET * 4), after, "{stage:?}");
            assert_eq!(limit.can_be_tried(0), stage != Stage::Resuming);
            assert!(!limit.can_be_tried(RESET * 4), "that is resuming");
            let for_watch = Limit {
                for_watch: true,
                ..limit
            };
            assert_eq!(for_watch.offer(0), None);
            assert!(!for_watch.can_be_tried(0) && !for_watch.can_be_cancelled());
        }
        assert!(
            limit(booked).can_be_tried(RESET * 2),
            "refused at the reset"
        );
        assert!(limit(booked).can_be_cancelled() && limit(Stage::Asks).can_be_cancelled());
        assert!(!limit(Stage::Reached).can_be_cancelled());
    }

    #[test]
    fn it_is_saved_with_its_stage() {
        let limit = Limit::after(None, hit(RESET), true, 0).unwrap();
        let json = serde_json::to_string(&limit).unwrap();
        assert!(json.contains(r#""stage":"booked","at":10060"#), "{json}");
        assert_eq!(serde_json::from_str::<Limit>(&json).unwrap(), limit);
    }
}
