// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which sessions the user has something to do about, which are put away: archived, or snoozed
//! until a time, and where nothing happens any more.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::watch::{News, Watch};
use crate::workspace::{Activity, Outcome, Session, Status, Workspace};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// When a snooze until another day ends, in seconds from the start of that day.
const MORNING: i64 = 9 * HOUR;
/// Seconds without news after which a session is inactive.
const LULL: i64 = DAY;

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

/// What the user can turn the notifications of on and off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Something waits for the user.
    Answer,
    Done,
    Failure,
}

impl Alert {
    pub fn kind(self) -> Kind {
        match self {
            Self::Approval | Self::Question | Self::Push => Kind::Answer,
            Self::Done => Kind::Done,
            Self::Failed | Self::Limit | Self::Stuck | Self::Operation => Kind::Failure,
        }
    }
}

/// Why a session calls the user, the most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Call {
    Approval,
    /// Nothing goes on there before it is decided.
    Halfway,
    Failed,
    /// It stands still until the user says how it goes on.
    Stuck,
    Push,
    Operation,
    /// A snooze is over.
    Returned,
    Done,
    PullEnded,
}

impl Call {
    /// The user only has to look, as it went well.
    pub fn is_news(self) -> bool {
        matches!(self, Self::Done | Self::PullEnded)
    }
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

    /// Only where its last request ended by itself and its row says nothing else.
    pub fn can_be_marked_unread(&self, activity: Activity) -> bool {
        !self.archived
            && self.ended.is_some()
            && !self.queue.goes_on()
            && self.status(activity) == Status::Idle
    }

    pub fn mark_unread(&mut self) {
        self.unseen = self.ended;
        self.marked_unread = self.unseen.is_some();
    }

    /// Why the user has something to do about it, if they have.
    pub fn call(&self, activity: Activity) -> Option<Call> {
        Some(match self.status(activity) {
            Status::NeedsApproval => Call::Approval,
            Status::Halfway => Call::Halfway,
            Status::Failed | Status::CutOff => Call::Failed,
            Status::Stuck | Status::AsksToResume => Call::Stuck,
            Status::AwaitsPush | Status::Rewound => Call::Push,
            Status::Returned => Call::Returned,
            Status::Done | Status::PullEnded | Status::Working | Status::Booked | Status::Idle
                if self.operation_failed && !self.archived =>
            {
                Call::Operation
            }
            Status::Done => Call::Done,
            Status::PullEnded => Call::PullEnded,
            Status::Working | Status::Snoozed | Status::Booked | Status::Idle => return None,
        })
    }

    /// Nothing happened there for a day, and nothing goes on, waits or is new, as far as it itself
    /// tells.
    pub(crate) fn is_inactive(&self, activity: Activity, now: i64) -> bool {
        !self.archived
            && now - self.updated_at >= LULL
            && self.status(activity) == Status::Idle
            && !self.operation_failed
            && !self.cut_off
            && self.queue.is_empty()
            && !self.adds_to_message()
            && !self.watch.as_ref().is_some_and(Watch::is_on)
    }

    pub fn archive(&mut self, now: i64) {
        self.archived = true;
        self.archived_at = Some(now);
        self.limit = None;
        self.snoozed_until = None;
        self.settle();
    }

    /// When it was archived, or else when something happened there last.
    pub fn changed_at(&self) -> i64 {
        self.archived_at
            .filter(|_| self.archived)
            .unwrap_or(self.updated_at)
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

    /// It is still before the user, so nothing in it is new but what they marked as unread.
    pub fn stay_seen(&mut self) {
        let marked = self.unseen.filter(|_| self.marked_unread);
        self.settle();
        self.unseen = marked;
        self.marked_unread = marked.is_some();
    }

    /// The user came to it, or did something there, so nothing in it is new.
    pub fn settle(&mut self) {
        self.unseen = None;
        self.marked_unread = false;
        self.cut_off = false;
        self.returned = false;
        self.operation_failed = false;
        if let Some(watch) = &mut self.watch {
            watch.news = None;
        }
    }

    /// Records how a turn ended; `None` if the user stopped it or the app ended. Returns what to notify the user of.
    pub fn end_turn(&mut self, outcome: Option<Outcome>, seen: bool) -> Option<Alert> {
        if outcome != Some(Outcome::Done) {
            self.queue.hold();
        }
        self.unseen = outcome.filter(|_| !seen && !self.queue.goes_on());
        self.marked_unread = false;
        let alert = match self.unseen? {
            Outcome::Done => Alert::Done,
            Outcome::Failed if self.limit.is_some() => Alert::Limit,
            Outcome::Failed => Alert::Failed,
        };
        self.snoozed_until.is_none().then_some(alert)
    }
}

impl Session {
    /// Whether the user has to be told of `alert` still, which was some time ago.
    pub fn holds(&self, alert: Alert, activity: Activity) -> bool {
        if self.archived || self.snoozed_until.is_some() {
            return false;
        }
        let watch = self.watch.as_ref();
        let is_idle = activity == Activity::Idle && self.halfway.is_none();
        match alert {
            Alert::Approval | Alert::Question => activity == Activity::NeedsApproval,
            Alert::Done => is_idle && self.unseen == Some(Outcome::Done),
            Alert::Failed | Alert::Limit => {
                is_idle
                    && self.unseen == Some(Outcome::Failed)
                    && self.limit.is_some() == (alert == Alert::Limit)
            }
            Alert::Push => is_idle && watch.is_some_and(|watch| watch.awaits_push),
            Alert::Stuck => is_idle && watch.is_some_and(|it| it.news == Some(News::Stuck)),
            Alert::Operation => self.operation_failed,
        }
    }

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
        let sessions = self.sessions.iter();
        let mut found: Vec<(Call, &Session)> = sessions
            .filter_map(|session| Some((session.call(activity(&session.id))?, session)))
            .collect();
        found.sort_by_key(|(call, session)| (*call, Reverse(session.updated_at)));
        found.into_iter().map(|(_, session)| session).collect()
    }

    /// The runs of schedules that are only done and that a later one of the same schedule followed,
    /// which is only done too. The user is told of the last one alone.
    pub fn followed_runs(&self, activity: impl Fn(&str) -> Activity) -> HashSet<&str> {
        let mut last: HashMap<&str, &Session> = HashMap::new();
        let mut followed = HashSet::new();
        for session in &self.sessions {
            let is_only_done =
                !session.operation_failed && session.status(activity(&session.id)) == Status::Done;
            let Some(schedule) = session.schedule.as_deref().filter(|_| is_only_done) else {
                continue;
            };
            let before = last.get(schedule).copied();
            // The newest comes first.
            let (later, earlier) = match before {
                Some(before) if session.updated_at <= before.updated_at => (before, Some(session)),
                before => (session, before),
            };
            last.insert(schedule, later);
            followed.extend(earlier.map(|earlier| earlier.id.as_str()));
        }
        followed
    }

    /// Ends the snoozes that are over. Their sessions want attention, except those the user sees.
    /// Returns whether there were any.
    pub fn wake(&mut self, now: i64, seen: &[String]) -> bool {
        let mut woke = false;
        for session in &mut self.sessions {
            if session.snoozed_until.is_some_and(|until| until <= now) {
                session.snoozed_until = None;
                session.returned = !seen.contains(&session.id);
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
    use crate::queue::Queued;
    use crate::rewind::Halfway;
    use crate::watch::{Ended, News};
    use crate::workspace::{Comment, Place, Side};

    type Change<'a> = &'a dyn Fn(&mut Session);

    const TOKYO: i64 = 9 * HOUR;
    /// Friday, 2027-01-01 00:00 UTC.
    const FRIDAY: i64 = 20_819 * DAY;

    /// Sessions in the order of `titles`, the first the latest.
    fn workspace(titles: &[&str]) -> Workspace {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/shop"));
        for (time, title) in (0..).zip(titles.iter().rev()) {
            let id = workspace
                .begin(&project, None, Place::Folder, time)
                .unwrap();
            let session = workspace.session_mut(&id).unwrap();
            session.title = (*title).into();
            session.id = (*title).into();
        }
        workspace.selected = None;
        workspace
    }

    fn watching() -> Watch {
        Watch::new(1, ("github.com", "me/shop"), "work", "work")
    }

    fn message() -> Queued {
        Queued {
            id: "m".into(),
            text: "next".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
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
    fn only_the_last_of_the_runs_that_are_done_is_told() {
        let ids = [
            "newest", "last", "failed", "asks", "broke", "old", "other", "own",
        ];
        let mut workspace = workspace(&ids);
        for (session, updated_at) in workspace.sessions.iter_mut().zip([5, 5, 9, 9, 9, 1, 0, 0]) {
            session.updated_at = updated_at;
            session.unseen = Some(Outcome::Done);
            session.schedule = Some("s".into());
        }
        workspace.session_mut("failed").unwrap().unseen = Some(Outcome::Failed);
        workspace.session_mut("broke").unwrap().operation_failed = true;
        workspace.session_mut("other").unwrap().schedule = Some("t".into());
        workspace.session_mut("own").unwrap().schedule = None;
        let activity = |id: &str| match id {
            "asks" => Activity::NeedsApproval,
            _ => Activity::Idle,
        };
        let followed = |workspace: &Workspace| -> Vec<String> {
            let found = workspace.followed_runs(activity);
            let ids = ids.iter().filter(|id| found.contains(**id));
            ids.map(|id| (*id).to_owned()).collect()
        };
        assert_eq!(followed(&workspace), ["last", "old"]);
        assert_eq!(workspace.attention(activity).len(), 8, "all are still new");
        workspace.session_mut("old").unwrap().updated_at = 6;
        assert_eq!(followed(&workspace), ["newest", "last"], "it went on");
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
    fn an_alert_holds_as_long_as_what_it_is_about() {
        let mut workspace = workspace(&["a"]);
        let session = &mut workspace.sessions[0];
        let all = [
            Alert::Approval,
            Alert::Question,
            Alert::Done,
            Alert::Failed,
            Alert::Limit,
            Alert::Push,
            Alert::Stuck,
            Alert::Operation,
        ];
        let hold = |session: &Session, activity| -> Vec<Alert> {
            let hold = |alert: &Alert| session.holds(*alert, activity);
            all.into_iter().filter(hold).collect()
        };
        assert_eq!(hold(session, Activity::Idle), []);
        assert_eq!(
            hold(session, Activity::NeedsApproval),
            [Alert::Approval, Alert::Question]
        );
        session.unseen = Some(Outcome::Done);
        session.operation_failed = true;
        assert_eq!(
            hold(session, Activity::Idle),
            [Alert::Done, Alert::Operation]
        );
        assert_eq!(hold(session, Activity::Working), [Alert::Operation]);
        session.unseen = Some(Outcome::Failed);
        let mut watch = watching();
        watch.awaits_push = true;
        watch.news = Some(News::Stuck);
        session.watch = Some(watch);
        let expected = [Alert::Failed, Alert::Push, Alert::Stuck, Alert::Operation];
        assert_eq!(hold(session, Activity::Idle), expected);
        session.snoozed_until = Some(1);
        assert_eq!(hold(session, Activity::Idle), []);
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
        assert!(!workspace.wake(99, &[]), "not yet");
        assert_eq!(workspace.next_wake(), Some(100));
        assert!(workspace.wake(5000, &["b".into()]), "also long after");
        assert_eq!(workspace.next_wake(), None);
        let status = |id: &str| workspace.session(id).unwrap().status(Activity::Idle);
        assert_eq!(status("a"), Status::Failed);
        assert_eq!(status("b"), Status::Idle, "the user sees it");
    }

    #[test]
    fn a_session_that_did_nothing_returns_too() {
        let mut workspace = workspace(&["a"]);
        workspace.session_mut("a").unwrap().snoozed_until = Some(1);
        workspace.wake(1, &[]);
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
    fn what_the_app_cut_off_wants_attention_until_it_is_seen() {
        let mut workspace = workspace(&["a", "b"]);
        let count = |workspace: &Workspace| workspace.attention(|_| Activity::Idle).len();
        let session = workspace.session_mut("a").unwrap();
        assert_eq!(session.end_turn(None, false), None);
        session.cut_off = true;
        assert_eq!(session.status(Activity::Idle), Status::CutOff);
        assert_eq!(session.status(Activity::Working), Status::Working);
        assert_eq!(count(&workspace), 1);
        let session = workspace.session_mut("a").unwrap();
        session.snoozed_until = Some(1);
        assert_eq!(count(&workspace), 0, "snoozed");
        workspace.wake(1, &[]);
        let status = |workspace: &Workspace| workspace.session("a").unwrap().status(Activity::Idle);
        assert_eq!(status(&workspace), Status::CutOff, "listed once");
        assert_eq!(count(&workspace), 1);
        workspace.select("a");
        assert_eq!(count(&workspace), 0);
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
    fn what_was_marked_as_unread_is_so_until_the_user_comes_to_it() {
        let mut workspace = workspace(&["a"]);
        let session = workspace.session_mut("a").unwrap();
        assert!(!session.can_be_marked_unread(Activity::Idle), "nothing ran");
        for (outcome, status) in [
            (Outcome::Done, Status::Done),
            (Outcome::Failed, Status::Failed),
        ] {
            session.ended = Some(outcome);
            session.end_turn(Some(outcome), true);
            assert!(!session.can_be_marked_unread(Activity::Working));
            assert!(session.can_be_marked_unread(Activity::Idle));
            session.mark_unread();
            assert_eq!(session.status(Activity::Idle), status);
            assert!(!session.can_be_marked_unread(Activity::Idle), "it is");
            session.operation_failed = true;
            session.stay_seen();
            assert_eq!(session.status(Activity::Idle), status);
            assert!(!session.operation_failed, "that was seen");
            session.settle();
            session.stay_seen();
            assert_eq!(session.status(Activity::Idle), Status::Idle);
        }
        session.mark_unread();
        session.end_turn(Some(Outcome::Done), true);
        session.stay_seen();
        assert_eq!(session.unseen, None, "the user saw what came after");
        session.end_turn(Some(Outcome::Done), false);
        session.stay_seen();
        assert_eq!(session.unseen, None, "nobody marked it");

        let cannot: [(&str, Change<'_>); 5] = [
            ("stopped", &|session| session.ended = None),
            ("archived", &|session| session.archive(0)),
            ("snoozed", &|session| session.snoozed_until = Some(9)),
            ("queue", &|session| session.queue.push(message())),
            ("taken back", &|session| session.set_talk(session.talk())),
        ];
        for (name, change) in cannot {
            let mut session = session.clone();
            change(&mut session);
            assert!(!session.can_be_marked_unread(Activity::Idle), "{name}");
        }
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

    #[test]
    fn a_session_where_something_waits_or_goes_on_is_not_inactive() {
        let is_inactive = |change: Change<'_>| {
            let mut workspace = workspace(&["a"]);
            change(workspace.session_mut("a").unwrap());
            workspace.sessions[0].is_inactive(Activity::Idle, 2 * DAY)
        };
        let watch = |change: fn(&mut Watch)| {
            move |session: &mut Session| {
                let mut watch = watching();
                change(&mut watch);
                session.watch = Some(watch);
            }
        };
        let limit = |stage| {
            move |session: &mut Session| {
                session.limit = Some(Limit {
                    resets_at: 10,
                    stage,
                    refused: 0,
                    for_watch: false,
                    frees_queue: false,
                });
            }
        };
        let stays: [(&str, Change<'_>); 15] = [
            ("done", &|session| session.unseen = Some(Outcome::Done)),
            ("failed", &|session| session.unseen = Some(Outcome::Failed)),
            ("cut off", &|session| session.cut_off = true),
            ("operation", &|session| session.operation_failed = true),
            ("snoozed", &|session| session.snoozed_until = Some(9 * DAY)),
            ("returned", &|session| session.returned = true),
            ("queue", &|session| session.queue.push(message())),
            ("held queue", &|session| {
                session.queue.push(message());
                session.queue.hold();
            }),
            ("booked", &limit(Stage::Booked { at: 9 * DAY })),
            ("asks", &limit(Stage::Asks)),
            ("watched", &watch(|_| ())),
            ("paused watch", &watch(|watch| watch.paused = true)),
            (
                "ended watch",
                &watch(|watch| {
                    watch.ended = Some(Ended::Merged);
                    watch.news = Some(News::Ended);
                }),
            ),
            ("comment", &|session| {
                session.comments.push(Comment {
                    id: "c".into(),
                    path: "a".into(),
                    side: Side::New,
                    first: 1,
                    last: 1,
                    excerpt: String::new(),
                    is_outdated: false,
                    text: "why".into(),
                    mentions: Vec::new(),
                });
            }),
            ("halfway", &|session| {
                session.halfway = Some(Halfway::Unreadable);
            }),
        ];
        for (name, change) in stays {
            assert!(!is_inactive(change), "{name}");
        }
        let goes: [(&str, Change<'_>); 5] = [
            ("nothing", &|_| ()),
            ("blank", &|session| session.title.clear()),
            ("reached", &limit(Stage::Reached)),
            ("gave up", &limit(Stage::GaveUp)),
            (
                "seen end",
                &watch(|watch| watch.ended = Some(Ended::Merged)),
            ),
        ];
        for (name, change) in goes {
            assert!(is_inactive(change), "{name}");
        }
        let workspace = workspace(&["a"]);
        for activity in [Activity::Working, Activity::NeedsApproval] {
            assert!(!workspace.sessions[0].is_inactive(activity, 2 * DAY));
        }
    }
}
