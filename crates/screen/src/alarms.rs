// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Waits of which there is one for each purpose.

use std::collections::HashMap;
use std::hash::Hash;

/// Tells a wait from those before for the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alarm<T> {
    pub timer: T,
    number: u64,
}

pub(crate) struct Alarms<T> {
    current: HashMap<T, u64>,
    last: u64,
}

impl<T: Copy + Eq + Hash> Alarms<T> {
    pub(crate) fn new() -> Self {
        Self {
            current: HashMap::new(),
            last: 0,
        }
    }

    /// Takes the place of the last one for `timer`.
    pub(crate) fn begin(&mut self, timer: T) -> Alarm<T> {
        self.last += 1;
        let number = self.last;
        self.current.insert(timer, number);
        Alarm { timer, number }
    }

    /// The time of `alarm` has come. Returns whether it still counts.
    pub(crate) fn ends(&mut self, alarm: Alarm<T>) -> bool {
        let counts = self.current.get(&alarm.timer) == Some(&alarm.number);
        if counts {
            self.current.remove(&alarm.timer);
        }
        counts
    }

    pub(crate) fn drop_wait(&mut self, timer: T) {
        self.current.remove(&timer);
    }

    pub(crate) fn clear(&mut self) {
        self.current.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_counts_once_and_only_the_last_for_each() {
        let mut alarms = Alarms::new();
        let (first, other) = (alarms.begin(1), alarms.begin(2));
        let second = alarms.begin(1);
        assert!(!alarms.ends(first) && alarms.ends(second));
        assert!(!alarms.ends(second));
        alarms.drop_wait(2);
        assert!(!alarms.ends(other));
    }
}
