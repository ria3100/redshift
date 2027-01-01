// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The times of another machine, whose clock can be wrong, as the clock of this one would have them.

use redshift_protocol::contract::ScheduleItem;
use redshift_protocol::message::SidebarEntries;

/// Seconds that the way from there can take.
const WAY: u64 = 2;

/// Seconds that the clock there is ahead.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Clock(i64);

impl Clock {
    /// `theirs` is what it showed when this one showed `ours`.
    pub(crate) fn new(theirs: Option<i64>, ours: i64) -> Self {
        let ahead = theirs.map_or(0, |theirs| theirs.saturating_sub(ours));
        Self(if ahead.unsigned_abs() > WAY { ahead } else { 0 })
    }

    fn here(self, at: i64) -> i64 {
        at.saturating_sub(self.0)
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "seconds are far from that large"
    )]
    fn shift(self, at: &mut f64) {
        *at -= self.0 as f64;
    }

    /// What came at `now`. Nothing happened later than that, even if the clock there was set since.
    pub(crate) fn correct(self, of: &mut SidebarEntries, now: i64) {
        let past = |at: &mut Option<i64>| *at = at.map(|at| self.here(at).min(now));
        for entry in &mut of.sessions {
            past(&mut entry.at);
            past(&mut entry.used_at);
            self.happened(&mut entry.item.changed_at, now);
            if let Some(until) = &mut entry.item.snoozed_until {
                self.shift(until);
            }
        }
        for project in &mut of.projects {
            past(&mut project.used_at);
        }
        for schedule in of.schedules.iter_mut().flat_map(|list| &mut list.items) {
            self.correct_schedule(schedule, now);
        }
    }

    fn correct_schedule(self, of: &mut ScheduleItem, now: i64) {
        let to_come = [&mut of.next, &mut of.limit_resets_at];
        to_come.into_iter().flatten().for_each(|at| self.shift(at));
        if let Some(run) = &mut of.last {
            self.happened(&mut run.at, now);
        }
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "seconds are far from that large"
    )]
    fn happened(self, at: &mut f64, now: i64) {
        self.shift(at);
        *at = at.min(now as f64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_that_is_only_late_by_the_way_is_right() {
        for theirs in [None, Some(98), Some(100), Some(102)] {
            assert_eq!(Clock::new(theirs, 100), Clock::default());
        }
        assert_eq!(Clock::new(Some(3700), 100), Clock(3600));
        assert_eq!(Clock::new(Some(97), 100), Clock(-3));
        assert_eq!(Clock::new(Some(i64::MIN), 100), Clock(i64::MIN));
    }

    #[test]
    fn times_of_there_are_those_of_here_and_none_is_still_to_come() {
        let mut of = crate::sidebar::tests::entries();
        of.sessions.truncate(3);
        let times = [Some(3700), None, Some(9000)];
        for (entry, at) in of.sessions.iter_mut().zip(times) {
            (entry.at, entry.used_at) = (at, at);
            entry.item.changed_at = 9000.0;
            entry.item.snoozed_until = Some(9000.0);
        }
        of.projects[0].used_at = Some(3650);
        Clock(3600).correct(&mut of, 120);
        let at: Vec<_> = of.sessions.iter().map(|it| (it.at, it.used_at)).collect();
        let expected = [Some(100), None, Some(120)].map(|at| (at, at));
        assert_eq!(at, expected);
        assert!(of.sessions.iter().all(|it| {
            let item = &it.item;
            (item.changed_at - 120.0).abs() < 0.1
                && item
                    .snoozed_until
                    .is_some_and(|at| (at - 5400.0).abs() < 0.1)
        }));
        assert_eq!(of.projects[0].used_at, Some(50));
    }
}
