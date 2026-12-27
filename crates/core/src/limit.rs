// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A session whose agent reached its usage limit: when it goes on, and who has it go on.
//!
//! Nothing is sent from here. [`Limit::begin`] is recorded before the message is sent, so after a
//! crash it is not sent a second time.

use serde::{Deserialize, Serialize};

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
    #[serde(default)]
    pub refused: u8,
    /// The turn was the watch's, which asks again itself when the time has come.
    #[serde(default)]
    pub for_watch: bool,
    /// The queue was not on hold before, so it goes on after the turn that is resumed.
    #[serde(default)]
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

    /// Waiting for the reset is over.
    pub fn is_over(&self, now: i64) -> bool {
        self.can_go_on_at() <= now
    }

    /// When what this says is another thing than now. A time that is past if something is due.
    pub fn next(&self, now: i64) -> Option<i64> {
        match self.stage {
            Stage::Booked { at } => Some(at),
            Stage::Reached | Stage::Asks => Some(self.can_go_on_at()).filter(|at| *at > now),
            Stage::Resuming | Stage::GaveUp => None,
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

/// When an agent whose allowance is reset at `resets_at` is asked again.
pub(crate) fn can_go_on_at(resets_at: i64) -> i64 {
    resets_at.saturating_add(MARGIN)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn it_is_saved_with_its_stage() {
        let limit = Limit::after(None, hit(RESET), true, 0).unwrap();
        let json = serde_json::to_string(&limit).unwrap();
        assert!(json.contains(r#""stage":"booked","at":10060"#), "{json}");
        assert_eq!(serde_json::from_str::<Limit>(&json).unwrap(), limit);
    }
}
