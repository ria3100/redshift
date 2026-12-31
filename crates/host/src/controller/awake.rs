// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Keeps the Mac awake while something works that the user need not decide about.

use redshift_os::after;
use redshift_os::power::StaysAwake;

use super::{State, with};

/// Seconds that it goes on after the work ended, as more often follows soon.
const GRACE: f64 = 60.0;

#[derive(Default)]
pub(super) struct Awake {
    course: Course,
    /// How often work ended.
    ends: u64,
}

#[derive(Default)]
enum Course {
    #[default]
    May,
    Works(StaysAwake),
    /// The work ended, as the one with this number.
    Ended(StaysAwake, u64),
}

impl Awake {
    /// Returns the number of the end if work has just ended.
    fn look(&mut self, works: bool) -> Option<u64> {
        let (course, ended) = match (std::mem::take(&mut self.course), works) {
            (Course::May, false) => (Course::May, None),
            (Course::May, true) => (Course::Works(StaysAwake::begin()), None),
            (Course::Works(held) | Course::Ended(held, _), true) => (Course::Works(held), None),
            (Course::Works(held), false) => {
                self.ends += 1;
                (Course::Ended(held, self.ends), Some(self.ends))
            }
            (ended @ Course::Ended(..), false) => (ended, None),
        };
        self.course = course;
        ended
    }

    fn let_go(&mut self) {
        self.course = Course::May;
    }

    /// The time after the end `ended` is over.
    fn rest(&mut self, ended: u64) {
        if matches!(self.course, Course::Ended(_, last) if last == ended) {
            self.let_go();
        }
    }
}

impl State {
    pub(super) fn keep_awake(&mut self) {
        if !self.agents.settings.keeps_awake {
            return self.awake.let_go();
        }
        let works = self.works_alone() || !self.operations.active_that_end().is_empty();
        if let Some(ended) = self.awake.look(works) {
            after(GRACE, move || {
                with(|state| state.awake.rest(ended));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::with_sessions;
    use super::*;
    use crate::controller::screen::ScreenId;
    use redshift_protocol::contract::Action;

    fn is_held(awake: &Awake) -> bool {
        !matches!(awake.course, Course::May)
    }

    #[test]
    fn it_goes_on_for_a_while_after_the_last_work() {
        let mut awake = Awake::default();
        assert_eq!(awake.look(false), None);
        assert!(!is_held(&awake));
        assert_eq!(awake.look(true), None);
        assert!(is_held(&awake));
        let first = awake.look(false).unwrap();
        assert_eq!(awake.look(false), None, "it waits already");
        // More work came meanwhile, and ended too.
        awake.look(true);
        awake.rest(first);
        assert!(is_held(&awake));
        let second = awake.look(false).unwrap();
        awake.rest(first);
        assert!(is_held(&awake));
        awake.rest(second);
        assert!(!is_held(&awake));
    }

    #[test]
    fn work_keeps_the_mac_awake_unless_the_user_does_not_want_it() {
        let (mut state, data) = with_sessions();
        state.refresh();
        assert!(!is_held(&state.awake));
        state.lives.get_mut("b").unwrap().working_since = Some(1);
        state.refresh();
        assert!(is_held(&state.awake), "also in a session that is not shown");
        let mut set = |on| {
            state.perform(ScreenId::WINDOW, Action::SetKeepsAwake { on });
            state.refresh();
            is_held(&state.awake)
        };
        assert!(!set(false), "at once");
        assert!(set(true));
        let saved = state.store.load_settings().unwrap().unwrap();
        assert!(saved.keeps_awake);
        let _ = std::fs::remove_dir_all(data);
    }
}
