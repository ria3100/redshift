// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Looking at many worktrees before the user is asked about them. That can take a while, so the
//! screens hear of it unless it is over soon.

use super::{refresh_soon, with};
use crate::macos::{after, on_main};
use crate::work;

/// Seconds until the screens hear of a look that is not over.
const SOON: f64 = 0.5;

/// The sessions whose worktrees are looked at together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Group {
    /// All of a project.
    Project(String),
    /// Those of the sessions that a schedule began.
    Schedule(String),
}

struct Look {
    id: u64,
    group: Group,
    is_told: bool,
}

#[derive(Default)]
pub(super) struct Looking {
    all: Vec<Look>,
    /// Counts them.
    last: u64,
}

impl Looking {
    /// Returns its ID, or `None` if the same goes on already.
    fn begin(&mut self, group: Group) -> Option<u64> {
        if self.all.iter().any(|look| look.group == group) {
            return None;
        }
        self.last += 1;
        self.all.push(Look {
            id: self.last,
            group,
            is_told: false,
        });
        Some(self.last)
    }

    fn tell(&mut self, id: u64) {
        if let Some(look) = self.all.iter_mut().find(|look| look.id == id) {
            look.is_told = true;
        }
    }

    fn end(&mut self, id: u64) {
        self.all.retain(|look| look.id != id);
    }

    /// Whether the user is to know that it goes on.
    pub(super) fn is_told(&self, group: &Group) -> bool {
        let mut told = self.all.iter().filter(|look| look.is_told);
        told.any(|look| look.group == *group)
    }
}

/// Does `look` on a thread and then `done` with what it found. Nothing if the same goes on already.
pub(super) fn look<T: Send + 'static>(
    group: Group,
    look: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + Send + 'static,
) {
    let Some(id) = with(|state| state.looking.begin(group)).flatten() else {
        return;
    };
    after(SOON, move || {
        with(|state| state.looking.tell(id));
        refresh_soon();
    });
    work::spawn(move || {
        let found = look();
        on_main(move || {
            with(|state| state.looking.end(id));
            refresh_soon();
            done(found);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_is_looked_at_once_and_told_after_a_while() {
        let mut looking = Looking::default();
        let [project, schedule] = [Group::Project("a".into()), Group::Schedule("a".into())];
        let first = looking.begin(project.clone()).unwrap();
        assert_eq!(looking.begin(project.clone()), None, "it goes on already");
        let other = looking.begin(schedule.clone());
        assert!(other.is_some(), "that is something else");
        assert!(!looking.is_told(&project), "it may be over soon");
        looking.tell(first);
        assert!(looking.is_told(&project) && !looking.is_told(&schedule));
        looking.end(first);
        assert!(!looking.is_told(&project));
        let again = looking.begin(project.clone()).unwrap();
        looking.tell(first);
        assert!(!looking.is_told(&project), "that was about the one before");
        looking.tell(again);
        assert!(looking.is_told(&project));
    }
}
