// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which sessions of the sidebar the user picked, to do something to several at once.

use redshift_protocol::contract::{OnSessions, PickedSessions, SessionItem};

use crate::sidebar::{At, Target};

#[derive(Debug, Default)]
pub(crate) struct Picking {
    /// Those that were picked one by one.
    single: Vec<Target>,
    /// From `anchor` to `end`, as the rows were then.
    range: Vec<Target>,
    /// Where the next range begins.
    anchor: Option<Target>,
    end: Option<Target>,
}

impl Picking {
    pub(crate) fn has(&self, (host, session): At<'_>) -> bool {
        let mut all = self.single.iter().chain(&self.range);
        all.any(|it| it.host == *host && it.session == session)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.single.is_empty() && self.range.is_empty()
    }

    /// Picks it, or not any more. The `open` one is picked with the first.
    pub(crate) fn toggle(&mut self, target: Target, open: Option<Target>) {
        if self.is_empty() {
            self.single.extend(open.filter(|open| *open != target));
        }
        let was_picked = self.has((&target.host, &target.session));
        self.single.append(&mut self.range);
        self.end = None;
        if was_picked {
            self.single.retain(|it| *it != target);
            self.anchor = None;
        } else {
            self.single.push(target.clone());
            self.anchor = Some(target);
        }
    }

    /// Picks all of `rows` from the anchor to `target`, in place of the last range. The anchor is the
    /// `open` one if nothing is picked. Without one only `target` is picked.
    pub(crate) fn extend(&mut self, target: Target, rows: &[Target], open: Option<Target>) {
        if self.is_empty() {
            self.anchor = open;
        }
        let place = |target: &Target| rows.iter().position(|row| row == target);
        let from = self.anchor.as_ref().and_then(place);
        if let (Some(from), Some(to)) = (from, place(&target)) {
            self.range = rows[from.min(to)..=from.max(to)].to_vec();
        } else {
            self.single.append(&mut self.range);
            self.single.push(target.clone());
            self.anchor = Some(target.clone());
        }
        self.end = Some(target);
    }

    /// Extends to the row below the last one, or above it.
    pub(crate) fn step(&mut self, forward: bool, rows: &[Target], open: Option<Target>) {
        let last = self.end.as_ref().or(self.anchor.as_ref());
        let last = last.filter(|_| !self.is_empty()).or(open.as_ref());
        let place = last.and_then(|last| rows.iter().position(|row| row == last));
        let next = match (place, forward) {
            (Some(place), true) => rows.get(place + 1),
            (Some(place), false) => place.checked_sub(1).and_then(|place| rows.get(place)),
            (None, true) => rows.first(),
            (None, false) => rows.last(),
        };
        if let Some(next) = next {
            self.extend(next.clone(), rows, open);
        }
    }
}

/// Whether this can be done to a session, as its host said.
pub(crate) fn can(item: &SessionItem, what: &OnSessions) -> bool {
    match what {
        OnSessions::MarkUnread {} => item.can_mark_unread,
        OnSessions::Archive {} => item.can_archive,
        OnSessions::Unarchive {} => item.archived,
        OnSessions::Snooze { .. } => item.can_snooze,
        OnSessions::EndSnooze {} => item.snoozed_until.is_some(),
        OnSessions::Delete {} => item.can_delete,
    }
}

/// `items` are those of `count` that show whose host can be reached.
pub(crate) fn sum_up(count: usize, items: &[&SessionItem]) -> PickedSessions {
    let number = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
    let those = |is: fn(&SessionItem) -> bool| number(items.iter().filter(|it| is(it)).count());
    PickedSessions {
        count: number(count),
        can_mark_unread: those(|it| it.can_mark_unread),
        can_archive: those(|it| it.can_archive),
        can_unarchive: those(|it| it.archived),
        can_snooze: those(|it| it.can_snooze),
        can_end_snooze: those(|it| it.snoozed_until.is_some()),
        can_delete: those(|it| it.can_delete),
        archive_stops: items.iter().any(|it| it.can_archive && it.archive_stops),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hosts::HostId;

    fn target(session: &str) -> Target {
        let (host, session) = (HostId::Own, session.to_owned());
        Target { host, session }
    }

    fn rows() -> Vec<Target> {
        ["a", "b", "c", "d", "e"].map(target).into()
    }

    fn picked(picking: &Picking) -> String {
        let rows = rows().into_iter();
        let picked = rows.filter(|row| picking.has((&row.host, &row.session)));
        picked.map(|row| row.session).collect()
    }

    #[test]
    fn the_open_one_is_picked_with_the_first() {
        let mut picking = Picking::default();
        picking.toggle(target("c"), Some(target("a")));
        assert_eq!(picked(&picking), "ac");
        picking.toggle(target("a"), Some(target("a")));
        assert_eq!(picked(&picking), "c");
        picking.toggle(target("c"), None);
        assert!(picking.is_empty());
        picking.toggle(target("a"), Some(target("a")));
        assert_eq!(picked(&picking), "a");
    }

    #[test]
    fn a_range_takes_the_place_of_the_last_but_not_of_those_picked_one_by_one() {
        let (rows, open) = (rows(), Some(target("b")));
        let mut picking = Picking::default();
        picking.extend(target("d"), &rows, open.clone());
        assert_eq!(picked(&picking), "bcd");
        picking.extend(target("a"), &rows, open.clone());
        assert_eq!(picked(&picking), "ab");
        picking.toggle(target("e"), open.clone());
        picking.extend(target("d"), &rows, open.clone());
        assert_eq!(picked(&picking), "abde");
        // Without an anchor.
        picking.toggle(target("d"), open.clone());
        picking.extend(target("c"), &rows, open);
        assert_eq!(picked(&picking), "abce");
    }

    #[test]
    fn keys_extend_and_go_back() {
        let (rows, open) = (rows(), Some(target("b")));
        let mut picking = Picking::default();
        let mut step = |forward| {
            picking.step(forward, &rows, open.clone());
            picked(&picking)
        };
        assert_eq!([true, true, true].map(&mut step), ["bc", "bcd", "bcde"]);
        assert_eq!(step(true), "bcde", "not round again");
        assert_eq!([false; 4].map(step), ["bcd", "bc", "b", "ab"]);
    }
}
