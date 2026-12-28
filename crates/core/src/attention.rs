// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which sessions the user has something to do about, and which are put away: archived, or snoozed
//! until a time.

use std::cmp::Reverse;

use crate::workspace::{Activity, Outcome, Session, Status, Workspace};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// When a snooze until another day ends, in seconds from the start of that day.
const MORNING: i64 = 9 * HOUR;

/// What the user is notified of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alert {
    Approval,
    Question,
    Done,
    Failed,
    /// What was done for the watch waits for the user to push it.
    Push,
    /// The watch could not solve a problem.
    Stuck,
    Operation,
    /// The agent reached its usage limit.
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snooze {
    Hour,
    /// Until 9:00 on the next day.
    Tomorrow,
    /// Until 9:00 on the next Monday.
    NextWeek,
}

impl Snooze {
    /// When a snooze that begins at `now` ends, in seconds since 1970. `offset_at` tells how many
    /// seconds local time is ahead of UTC at a time.
    pub fn until(self, now: i64, offset_at: impl Fn(i64) -> i64) -> i64 {
        let today = (now + offset_at(now)).div_euclid(DAY);
        let day = match self {
            Self::Hour => return now + HOUR,
            Self::Tomorrow => today + 1,
            // 1970 began on a Thursday.
            Self::NextWeek => today + 7 - (today + 3).rem_euclid(7),
        };
        let local = day * DAY + MORNING;
        // The offset may be another one by then.
        local - offset_at(local - offset_at(now))
    }
}

impl Session {
    /// Not while its agent works or waits, or is about to go on with the queue.
    pub fn can_be_archived(&self, activity: Activity) -> bool {
        !self.archived
            && !self.title.is_empty()
            && activity == Activity::Idle
            && !self.queue.goes_on()
            && self.halfway.is_none()
    }

    /// Not while its agent waits for the user, which would end the snooze.
    pub fn can_be_snoozed(&self, activity: Activity) -> bool {
        !self.archived
            && !self.title.is_empty()
            && activity != Activity::NeedsApproval
            && self.halfway.is_none()
    }

    pub fn archive(&mut self, now: i64) {
        self.archived = true;
        self.archived_at = Some(now);
        self.limit = None;
        self.snoozed_until = None;
        self.settle();
    }

    pub fn unarchive(&mut self) {
        self.unarchived |= self.archived;
        self.archived = false;
        self.archived_at = None;
        self.hindered = None;
    }

    /// Takes it out of the archive and ends its snooze.
    pub fn bring_back(&mut self) {
        self.unarchive();
        self.snoozed_until = None;
    }

    /// The user saw it, so nothing in it is new.
    pub fn settle(&mut self) {
        self.unseen = None;
        self.cut_off = false;
        self.returned = false;
        self.operation_failed = false;
        if let Some(watch) = &mut self.watch {
            watch.news = None;
        }
    }

    /// Records how a turn ended; `None` if the user stopped it. Returns what to notify the user of.
    pub fn end_turn(&mut self, outcome: Option<Outcome>, seen: bool) -> Option<Alert> {
        if outcome != Some(Outcome::Done) {
            self.queue.hold();
        }
        self.unseen = outcome.filter(|_| !seen && !self.queue.goes_on());
        let alert = match self.unseen? {
            Outcome::Done => Alert::Done,
            Outcome::Failed if self.limit.is_some() => Alert::Limit,
            Outcome::Failed => Alert::Failed,
        };
        self.snoozed_until.is_none().then_some(alert)
    }
}

impl Session {
    /// Records that an operation failed. Returns whether to notify the user of it.
    pub fn note_failed_operation(&mut self, seen: bool) -> bool {
        self.operation_failed = !seen;
        self.operation_failed && !self.archived && self.snoozed_until.is_none()
    }
}

impl Workspace {
    /// The sessions the user has something to do about, the most urgent first and of those the
    /// latest.
    pub fn attention(&self, activity: impl Fn(&str) -> Activity) -> Vec<&Session> {
        let mut found: Vec<(u8, &Session)> = self
            .sessions
            .iter()
            .filter_map(|session| {
                let rank = match session.status(activity(&session.id)) {
                    Status::NeedsApproval => 0,
                    // Nothing goes on there before it is decided.
                    Status::Halfway => 1,
                    Status::Failed => 2,
                    Status::Stuck | Status::AsksToResume => 3,
                    Status::AwaitsPush | Status::Rewound => 4,
                    Status::Done => 5,
                    Status::Returned => 6,
                    Status::PullEnded => 7,
                    Status::Working | Status::Booked | Status::Idle
                        if session.operation_failed && !session.archived =>
                    {
                        5
                    }
                    Status::Working | Status::Snoozed | Status::Booked | Status::Idle => {
                        return None;
                    }
                };
                Some((rank, session))
            })
            .collect();
        found.sort_by_key(|(rank, session)| (*rank, Reverse(session.updated_at)));
        found.into_iter().map(|(_, session)| session).collect()
    }

    /// Ends the snoozes that are over. Their sessions want attention, except the one the user sees.
    /// Returns whether there were any.
    pub fn wake(&mut self, now: i64, seen: Option<&str>) -> bool {
        let mut woke = false;
        for session in &mut self.sessions {
            if session.snoozed_until.is_some_and(|until| until <= now) {
                session.snoozed_until = None;
                session.returned = seen != Some(session.id.as_str());
                woke = true;
            }
        }
        woke
    }

    /// When the next snooze is over.
    pub fn next_wake(&self) -> Option<i64> {
        self.sessions
            .iter()
            .filter_map(|session| session.snoozed_until)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use crate::limit::{Limit, Stage};
    use std::path::Path;

    use super::*;
    use crate::agent::AgentId;
    use crate::delegation::Delegation;
    use crate::queue::Queued;
    use crate::workspace::Place;

    const TOKYO: i64 = 9 * HOUR;
    /// Friday, 2027-01-01 00:00 UTC.
    const FRIDAY: i64 = 20_819 * DAY;

    /// Sessions in the order of `titles`, the first the latest.
    fn workspace(titles: &[&str]) -> Workspace {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/shop"));
        for (time, title) in (0..).zip(titles.iter().rev()) {
            let id = workspace
                .new_session(
                    &project,
                    None,
                    Place::Folder,
                    &AgentId::ClaudeCode,
                    Delegation::Off,
                    time,
                )
                .unwrap();
            let session = workspace.session_mut(&id).unwrap();
            session.title = (*title).into();
            session.id = (*title).into();
        }
        workspace.selected = None;
        workspace
    }

    fn message() -> Queued {
        Queued {
            id: "m".into(),
            text: "next".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
        }
    }

    #[test]
    fn snoozes_end_in_the_morning_of_local_time() {
        let tokyo = |_| TOKYO;
        // 08:30 on Friday in Tokyo is still Thursday in UTC.
        let now = FRIDAY - TOKYO + 8 * HOUR + HOUR / 2;
        assert_eq!(Snooze::Hour.until(now, tokyo), now + HOUR);
        let nine = FRIDAY - TOKYO + MORNING;
        assert_eq!(Snooze::Tomorrow.until(now, tokyo), nine + DAY);
        assert_eq!(Snooze::NextWeek.until(now, tokyo), nine + 3 * DAY);
        let new_york = |_| -5 * HOUR;
        let late = FRIDAY + 5 * HOUR + 23 * HOUR;
        assert_eq!(
            Snooze::Tomorrow.until(late, new_york),
            FRIDAY + DAY + 5 * HOUR + MORNING
        );
    }

    #[test]
    fn next_week_is_never_today() {
        for (day, days) in [(2, 1), (3, 7), (4, 6)] {
            let now = FRIDAY + day * DAY + HOUR;
            assert_eq!(
                Snooze::NextWeek.until(now, |_| 0),
                FRIDAY + (day + days) * DAY + MORNING,
                "{day} days after Friday"
            );
        }
    }

    #[test]
    fn a_change_of_the_clocks_keeps_the_hour() {
        let change = FRIDAY + DAY + 2 * HOUR;
        let offset = |time| if time < change { HOUR } else { 2 * HOUR };
        assert_eq!(
            Snooze::Tomorrow.until(FRIDAY + 12 * HOUR, offset),
            FRIDAY + DAY + MORNING - 2 * HOUR
        );
    }

    #[test]
    fn the_most_urgent_comes_first() {
        let mut workspace = workspace(&["idle", "done", "asks", "failed", "newer", "works"]);
        for (id, outcome) in [
            ("done", Outcome::Done),
            ("failed", Outcome::Failed),
            ("works", Outcome::Done),
        ] {
            workspace.session_mut(id).unwrap().unseen = Some(outcome);
        }
        let activity = |id: &str| match id {
            "asks" | "newer" => Activity::NeedsApproval,
            "works" => Activity::Working,
            _ => Activity::Idle,
        };
        let ids = |workspace: &Workspace| -> Vec<String> {
            let found = workspace.attention(activity);
            found.iter().map(|session| session.id.clone()).collect()
        };
        assert_eq!(ids(&workspace), ["asks", "newer", "failed", "done"]);
        workspace.select("failed");
        workspace.select("asks");
        assert_eq!(ids(&workspace), ["asks", "newer", "done"], "seen or not");
    }

    #[test]
    fn a_failed_operation_counts_until_it_is_seen() {
        let mut workspace = workspace(&["idle", "works", "failed"]);
        workspace.session_mut("failed").unwrap().unseen = Some(Outcome::Failed);
        let activity = |id: &str| match id {
            "works" => Activity::Working,
            _ => Activity::Idle,
        };
        let count = |workspace: &Workspace| workspace.attention(activity).len();
        for id in ["idle", "works"] {
            let session = workspace.session_mut(id).unwrap();
            assert!(!session.note_failed_operation(true), "it is on the screen");
            assert!(session.note_failed_operation(false));
        }
        assert_eq!(
            workspace.attention(activity)[0].id,
            "failed",
            "agents first"
        );
        assert_eq!(count(&workspace), 3);
        workspace.select("works");
        workspace.session_mut("idle").unwrap().snoozed_until = Some(1);
        assert_eq!(count(&workspace), 1);
        assert!(
            !workspace
                .session_mut("idle")
                .unwrap()
                .note_failed_operation(false)
        );
    }

    #[test]
    fn a_snoozed_session_is_quiet_until_its_time() {
        let mut workspace = workspace(&["a", "b"]);
        for id in ["a", "b"] {
            workspace.session_mut(id).unwrap().snoozed_until = Some(100);
        }
        let session = workspace.session_mut("a").unwrap();
        assert_eq!(session.end_turn(Some(Outcome::Failed), false), None);
        assert_eq!(session.status(Activity::Idle), Status::Snoozed);
        assert_eq!(session.status(Activity::Working), Status::Working);
        assert!(!workspace.wake(99, None), "not yet");
        assert_eq!(workspace.next_wake(), Some(100));
        assert!(workspace.wake(5000, Some("b")), "also long after");
        assert_eq!(workspace.next_wake(), None);
        let status = |id: &str| workspace.session(id).unwrap().status(Activity::Idle);
        assert_eq!(status("a"), Status::Failed);
        assert_eq!(status("b"), Status::Idle, "the user sees it");
    }

    #[test]
    fn a_session_that_did_nothing_returns_too() {
        let mut workspace = workspace(&["a"]);
        workspace.session_mut("a").unwrap().snoozed_until = Some(1);
        workspace.wake(1, None);
        assert_eq!(workspace.attention(|_| Activity::Idle).len(), 1);
        workspace.select("a");
        assert!(workspace.attention(|_| Activity::Idle).is_empty(), "seen");
    }

    #[test]
    fn a_session_that_asks_to_resume_wants_attention_until_that_is_decided() {
        let mut workspace = workspace(&["a"]);
        let limit = |stage| Limit {
            resets_at: 10,
            stage,
            refused: 0,
            for_watch: false,
            frees_queue: false,
        };
        let session = workspace.session_mut("a").unwrap();
        session.limit = Some(limit(Stage::Booked { at: 20 }));
        assert_eq!(session.status(Activity::Idle), Status::Booked);
        assert_eq!(workspace.attention(|_| Activity::Idle).len(), 0);
        workspace.session_mut("a").unwrap().limit = Some(limit(Stage::Asks));
        workspace.select("a");
        assert_eq!(workspace.attention(|_| Activity::Idle).len(), 1);
        let session = workspace.session_mut("a").unwrap();
        let failed = session.end_turn(Some(Outcome::Failed), false);
        assert_eq!(failed, Some(Alert::Limit));
        session.archive(0);
        assert_eq!(session.limit, None, "nothing goes on in there");
    }

    #[test]
    fn only_the_end_of_all_work_is_told() {
        let mut workspace = workspace(&["a"]);
        let session = workspace.session_mut("a").unwrap();
        let done = Some(Outcome::Done);
        assert_eq!(session.end_turn(done, false), Some(Alert::Done));
        assert_eq!(session.end_turn(done, true), None, "the user sees it");
        assert_eq!(session.end_turn(None, false), None, "the user stopped it");
        session.queue.push(message());
        assert_eq!(session.end_turn(done, false), None, "it goes on");
        assert_eq!(session.unseen, None);
        let failed = session.end_turn(Some(Outcome::Failed), false);
        assert_eq!(failed, Some(Alert::Failed));
        assert!(session.queue.is_on_hold(), "nothing goes on after that");
        assert_eq!(session.end_turn(done, false), Some(Alert::Done));
    }

    #[test]
    fn only_finished_sessions_are_archived() {
        let mut workspace = workspace(&["a"]);
        let session = workspace.session_mut("a").unwrap();
        assert!(!session.can_be_archived(Activity::Working), "works");
        assert!(!session.can_be_archived(Activity::NeedsApproval), "waits");
        assert!(session.can_be_snoozed(Activity::Working), "works");
        assert!(!session.can_be_snoozed(Activity::NeedsApproval), "waits");
        session.queue.push(message());
        assert!(!session.can_be_archived(Activity::Idle), "between turns");
        session.queue.hold();
        assert!(session.can_be_archived(Activity::Idle), "on hold");
        session.unseen = Some(Outcome::Done);
        session.snoozed_until = Some(9);
        session.archive(0);
        assert_eq!(session.status(Activity::Idle), Status::Idle);
        assert_eq!(session.snoozed_until, None);
        assert!(!session.can_be_snoozed(Activity::Idle), "archived");
        assert!(!session.unarchived);
        session.bring_back();
        assert!(!session.archived && session.unarchived);
        session.title.clear();
        assert!(!session.can_be_archived(Activity::Idle), "blank");
    }
}
