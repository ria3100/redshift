// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! When a schedule repeats. It is given the time and how far local time is ahead of UTC.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::schedule::DAY_MINUTES;

pub(crate) const MINUTE: i64 = 60;
pub(crate) const HOUR: i64 = 3600;
pub(crate) const DAY: i64 = 24 * HOUR;
/// Runs are at least this many minutes apart.
pub const LEAST_APART: u32 = 30;
/// And at most this many. What is rarer goes by days.
pub const MOST_APART: u32 = DAY_MINUTES;
/// The time of day that a new schedule begins with.
const FIRST_AT: u32 = 9 * 60;
/// From Monday to Friday.
const FIRST_DAYS: std::ops::Range<u32> = 0..5;
const FIRST_APART: u32 = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Trigger {
    /// So many minutes apart, whatever the clock on the wall shows.
    Every { minutes: u32 },
    /// By the clock on the wall, wherever the Mac is.
    Days {
        /// From Monday, which is 0.
        days: BTreeSet<u32>,
        /// Minutes since midnight.
        at: u32,
    },
    /// At one moment, in seconds since 1970, wherever the Mac is.
    Once { at: i64 },
    /// Of a later version, as it was saved.
    #[serde(untagged)]
    Unknown(serde_json::Value),
}

/// Why nothing can go by a trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flaw {
    /// Runs would be less than [`LEAST_APART`] apart.
    TooOften,
    /// Runs would be more than [`MOST_APART`] apart.
    TooRare,
    /// It names no time, or none that is known here.
    NoTime,
}

impl Trigger {
    /// What each way to repeat begins with in a new schedule, the one that it has first. A single
    /// moment is tomorrow.
    pub fn first(now: i64, offset_at: impl Fn(i64) -> i64) -> [Self; 3] {
        let every_day = |at| Self::Days {
            days: (0..7).collect(),
            at,
        };
        let next = |at, from| every_day(at).next(from, from, &offset_at);
        let tomorrow = next(0, now).and_then(|midnight| next(FIRST_AT, midnight));
        [
            Self::Days {
                days: FIRST_DAYS.collect(),
                at: FIRST_AT,
            },
            Self::Every {
                minutes: FIRST_APART,
            },
            Self::Once {
                at: tomorrow.unwrap_or(now + DAY),
            },
        ]
    }

    pub fn flaw(&self) -> Option<Flaw> {
        match self {
            Self::Every { minutes } if *minutes < LEAST_APART => Some(Flaw::TooOften),
            Self::Every { minutes } if *minutes > MOST_APART => Some(Flaw::TooRare),
            Self::Days { days, at } => {
                let makes_sense =
                    !days.is_empty() && days.iter().all(|day| *day < 7) && *at < DAY_MINUTES;
                (!makes_sense).then_some(Flaw::NoTime)
            }
            Self::Every { .. } | Self::Once { .. } => None,
            Self::Unknown(_) => Some(Flaw::NoTime),
        }
    }

    /// The first time after `from`, where `Every` is counted from `start`; `None` if none comes. A
    /// time of day that the clock skips is when it goes on, and one that it shows twice is the first
    /// of them.
    pub fn next(&self, from: i64, start: i64, offset_at: impl Fn(i64) -> i64) -> Option<i64> {
        if self.flaw().is_some() {
            return None;
        }
        match self {
            Self::Every { minutes } => {
                let apart = i64::from(*minutes) * MINUTE;
                Some(from + apart - (from - start).rem_euclid(apart))
            }
            Self::Days { days, at } => {
                let today = (from + offset_at(from)).div_euclid(DAY);
                // A week, and a day at each end for where the clock is set.
                (today - 1..=today + 8)
                    .filter(|day| {
                        days.iter()
                            .any(|chosen| i64::from(*chosen) == weekday(*day))
                    })
                    .map(|day| instant(day * DAY + i64::from(*at) * MINUTE, &offset_at))
                    .find(|time| *time > from)
            }
            Self::Once { at } => (*at > from).then_some(*at),
            Self::Unknown(_) => None,
        }
    }

    /// The last time after `from` and until `now`, counted as in [`Self::next`].
    pub fn last(
        &self,
        from: i64,
        now: i64,
        start: i64,
        offset_at: impl Fn(i64) -> i64,
    ) -> Option<i64> {
        // Within so long one comes at least, if more than one can.
        let since = match self {
            Self::Every { minutes } => now - i64::from(*minutes) * MINUTE,
            Self::Days { .. } => now - 9 * DAY,
            Self::Once { .. } | Self::Unknown(_) => from,
        };
        let next = |time: &i64| self.next(*time, start, &offset_at);
        std::iter::successors(next(&from.max(since)), next)
            .take_while(|time| *time <= now)
            .last()
    }
}

/// From Monday. 1970 began on a Thursday.
fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// When the clock on the wall shows `local`, in seconds since 1970.
fn instant(local: i64, offset_at: &impl Fn(i64) -> i64) -> i64 {
    // The clock is not set twice within two days.
    let (before, after) = (offset_at(local - DAY), offset_at(local + DAY));
    let (first, second) = (local - before, local - after);
    if offset_at(first) == before {
        first
    } else if offset_at(second) == after {
        second
    } else {
        change(second, first, offset_at)
    }
}

/// When the clock is set between two times with different offsets.
fn change(mut before: i64, mut after: i64, offset_at: &impl Fn(i64) -> i64) -> i64 {
    let old = offset_at(before);
    while after - before > 1 {
        let middle = before + (after - before) / 2;
        if offset_at(middle) == old {
            before = middle;
        } else {
            after = middle;
        }
    }
    after
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Monday, 2027-03-01 00:00 UTC.
    const MONDAY: i64 = 20_878 * DAY;
    /// New York goes from UTC-5 to UTC-4 on Sunday, 2027-03-14 at 07:00 UTC.
    const SPRING: i64 = MONDAY + 13 * DAY + 7 * HOUR;
    /// And back on Sunday, 2027-11-07 at 06:00 UTC.
    const AUTUMN: i64 = MONDAY + 251 * DAY + 6 * HOUR;

    fn new_york(at: i64) -> i64 {
        if (SPRING..AUTUMN).contains(&at) {
            -4 * HOUR
        } else {
            -5 * HOUR
        }
    }

    fn utc(_: i64) -> i64 {
        0
    }

    fn days(days: &[u32], hour: u32, minute: u32) -> Trigger {
        Trigger::Days {
            days: days.iter().copied().collect(),
            at: hour * 60 + minute,
        }
    }

    fn times(trigger: &Trigger, from: i64, offset: fn(i64) -> i64, count: usize) -> Vec<i64> {
        let next = |time: &i64| trigger.next(*time, from, offset);
        std::iter::successors(next(&from), next)
            .take(count)
            .collect()
    }

    #[test]
    fn a_new_schedule_begins_on_workdays_and_a_single_moment_is_tomorrow() {
        const NINE: i64 = 9 * HOUR;
        let ahead = |_| 9 * HOUR;
        // Early and late on a day that is 1 January 1970 by the clock on the wall.
        for now in [-8 * HOUR, 14 * HOUR] {
            let [days, every, once] = Trigger::first(now, ahead);
            let workdays = (0..5).collect();
            assert_eq!(
                days,
                Trigger::Days {
                    days: workdays,
                    at: 540
                }
            );
            assert_eq!(every, Trigger::Every { minutes: 60 });
            assert_eq!(
                once,
                Trigger::Once {
                    at: DAY + NINE - 9 * HOUR
                }
            );
        }
    }

    #[test]
    fn chosen_days_come_each_week() {
        let chosen = days(&[0, 2, 6], 9, 0);
        let on: Vec<i64> = times(&chosen, MONDAY, utc, 5)
            .into_iter()
            .map(|time| (time - MONDAY - 9 * HOUR) / DAY)
            .collect();
        assert_eq!(on, [0, 2, 6, 7, 9]);
        let nine = MONDAY + 9 * HOUR;
        assert_eq!(chosen.next(nine - 1, 0, utc), Some(nine));
        assert_eq!(chosen.next(nine, 0, utc), Some(nine + 2 * DAY));
        let monday = days(&[0], 9, 0);
        assert_eq!(monday.next(nine, 0, utc), Some(nine + 7 * DAY));
        let tokyo = |_| 9 * HOUR;
        assert_eq!(monday.next(MONDAY - 1, 0, tokyo), Some(MONDAY));
        assert_eq!(monday.next(MONDAY, 0, tokyo), Some(MONDAY + 7 * DAY));
    }

    #[test]
    fn a_time_of_day_comes_once_where_the_clock_is_set() {
        let every = [0, 1, 2, 3, 4, 5, 6];
        let before = SPRING - DAY + 30 * MINUTE;
        assert_eq!(
            times(&days(&every, 2, 30), SPRING - DAY, new_york, 3),
            [before, SPRING, before + 2 * DAY - HOUR],
            "it is skipped"
        );
        let first = AUTUMN - 30 * MINUTE;
        assert_eq!(
            times(&days(&every, 1, 30), AUTUMN - 2 * HOUR, new_york, 2),
            [first, first + DAY + HOUR],
            "it is shown twice"
        );
    }

    #[test]
    fn runs_are_as_far_apart_as_they_say() {
        let start = SPRING - 7 * HOUR + 15 * MINUTE;
        let five = Trigger::Every { minutes: 300 };
        assert_eq!(
            times(&five, start, new_york, 3),
            [start + 5 * HOUR, start + 10 * HOUR, start + 15 * HOUR],
            "also where the clock is set"
        );
        let next = |from| five.next(from, start, utc);
        assert_eq!(next(start + 23 * HOUR), Some(start + 25 * HOUR), "missed");
        assert_eq!(next(start - HOUR), Some(start), "the clock went back");
    }

    #[test]
    fn runs_are_half_an_hour_to_a_day_apart_by_the_minute() {
        for (minutes, flaw) in [
            (0, Flaw::TooOften),
            (29, Flaw::TooOften),
            (1441, Flaw::TooRare),
            (u32::MAX, Flaw::TooRare),
        ] {
            let trigger = Trigger::Every { minutes };
            assert_eq!(trigger.flaw(), Some(flaw), "{minutes}");
            assert_eq!(trigger.next(MONDAY, MONDAY, utc), None, "{minutes}");
        }
        for minutes in [30, 31, 90, 1440] {
            let trigger = Trigger::Every { minutes };
            assert_eq!(trigger.flaw(), None, "{minutes}");
            let apart = i64::from(minutes) * MINUTE;
            for change in [SPRING, AUTUMN] {
                let start = change - HOUR + 7;
                let expected = [1, 2, 3, 4].map(|count| start + count * apart);
                assert_eq!(times(&trigger, start, new_york, 4), expected, "{minutes}");
            }
        }
    }

    #[test]
    fn what_passed_in_sleep_comes_once() {
        for minutes in [30, 31, 90] {
            let trigger = Trigger::Every { minutes };
            let apart = i64::from(minutes) * MINUTE;
            let start = SPRING - 2 * HOUR;
            let woke = start + 7 * apart + MINUTE;
            let passed = trigger.next(start, start, new_york).unwrap();
            assert!(passed < woke);
            // What has come counts as one, and the times go on from when that was noted.
            let next = trigger.next(woke, start, new_york);
            assert_eq!(next, Some(start + 8 * apart), "{minutes}");
            let last = trigger.last(start, woke, start, new_york);
            assert_eq!(last, Some(start + 7 * apart), "{minutes}");
        }
    }

    #[test]
    fn the_last_time_that_came_is_after_what_was_looked_at() {
        let monday = days(&[0], 9, 0);
        let nine = MONDAY + 9 * HOUR;
        let last = |from, now| monday.last(from, now, 0, utc);
        assert_eq!(last(MONDAY, nine - 1), None);
        assert_eq!(last(MONDAY, nine), Some(nine));
        assert_eq!(last(nine, nine + DAY), None);
        let later = nine + 700 * DAY + HOUR;
        assert_eq!(last(nine, later), Some(later - HOUR));
        let once = Trigger::Once { at: nine };
        assert_eq!(once.last(MONDAY, later, 0, utc), Some(nine));
        assert_eq!(once.last(nine, later, 0, utc), None);
    }

    #[test]
    fn once_comes_at_that_moment_and_never_again() {
        let once = Trigger::Once { at: MONDAY };
        assert_eq!(once.next(MONDAY - DAY, 0, new_york), Some(MONDAY));
        assert_eq!(once.next(MONDAY - 1, 0, utc), Some(MONDAY));
        assert_eq!(once.next(MONDAY, 0, utc), None);
    }

    #[test]
    fn what_makes_no_sense_never_comes() {
        for trigger in [
            days(&[], 9, 0),
            days(&[0, 7], 9, 0),
            days(&[0], 24, 0),
            Trigger::Unknown(json!({"type": "webhook"})),
        ] {
            assert_eq!(trigger.flaw(), Some(Flaw::NoTime), "{trigger:?}");
            assert_eq!(trigger.next(MONDAY, MONDAY, utc), None, "{trigger:?}");
        }
    }

    #[test]
    fn it_is_saved_and_one_of_a_later_version_stays_as_it_was() {
        for (trigger, saved) in [
            (
                Trigger::Every { minutes: 90 },
                json!({"type": "every", "minutes": 90}),
            ),
            (
                days(&[4, 0], 9, 0),
                json!({"type": "days", "days": [0, 4], "at": 540}),
            ),
            (Trigger::Once { at: 7 }, json!({"type": "once", "at": 7})),
            (
                Trigger::Unknown(json!({"type": "moon", "phase": 3})),
                json!({"type": "moon", "phase": 3}),
            ),
        ] {
            assert_eq!(serde_json::to_value(&trigger).unwrap(), saved);
            assert_eq!(serde_json::from_value::<Trigger>(saved).unwrap(), trigger);
        }
    }
}
