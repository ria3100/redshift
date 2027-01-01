// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which sessions the user has something to do about, which are put away: archived, or snoozed
//! until a time, and which are listed apart because nothing happens there.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::watch::{News, Watch};
use crate::workspace::{Activity, Outcome, Project, Session, Status, Workspace};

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

    /// Nothing happened there for a day, and nothing goes on, waits or is new, as far as it itself
    /// tells.
    fn is_inactive(&self, activity: Activity, now: i64) -> bool {
        !self.archived
            && now - self.updated_at >= LULL
            && self.status(activity) == Status::Idle
            && !self.operation_failed
            && !self.cut_off
            && self.queue.is_empty()
            && self.comments.is_empty()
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

/// The sessions of a project as they are listed. The active ones keep the places they were given when
/// they began; of the others, the last that changed comes first.
#[derive(Debug, Default)]
pub struct Listed<'a> {
    pub active: Vec<&'a Session>,
    pub inactive: Vec<&'a Session>,
    pub archived: Vec<&'a Session>,
}

impl Workspace {
    /// `is_at_rest` tells whether nothing goes on or is prepared in a session besides its agent. The
    /// selected session is never hidden: it is among the inactive or the archived only while their
    /// list is open.
    pub fn listed(
        &self,
        project: &Project,
        selected: Option<&str>,
        now: i64,
        activity: impl Fn(&str) -> Activity,
        is_at_rest: impl Fn(&str) -> bool,
    ) -> Listed<'_> {
        let mut listed = Listed::default();
        for session in self
            .sessions
            .iter()
            .filter(|session| session.project == project.id)
        {
            let id = session.id.as_str();
            let is_selected = selected == Some(id);
            let list = if session.archived && (project.archive_expanded || !is_selected) {
                &mut listed.archived
            } else if (project.inactive_expanded || !is_selected)
                && session.is_inactive(activity(id), now)
                && is_at_rest(id)
            {
                &mut listed.inactive
            } else {
                &mut listed.active
            };
            list.push(session);
        }
        for list in [&mut listed.inactive, &mut listed.archived] {
            list.sort_by_key(|session| Reverse(session.changed_at()));
        }
        listed
    }

    /// The session after the selected one, or before it, of those that the sidebar shows, from top to
    /// bottom and round again. `None` if it shows no other.
    pub fn beside(
        &self,
        selected: Option<&str>,
        forward: bool,
        now: i64,
        activity: impl Fn(&str) -> Activity,
        is_at_rest: impl Fn(&str) -> bool,
    ) -> Option<&Session> {
        let shown = self.shown_after(selected, now, activity, is_at_rest);
        if forward { shown.first() } else { shown.last() }.copied()
    }

    /// The session that a screen goes on to when `left` is archived or deleted: the next one that the
    /// sidebar shows, round again, which is neither archived nor snoozed.
    pub fn next_without(
        &self,
        left: &str,
        now: i64,
        activity: impl Fn(&str) -> Activity,
        is_at_rest: impl Fn(&str) -> bool,
    ) -> Option<&Session> {
        self.shown_after(Some(left), now, activity, is_at_rest)
            .into_iter()
            .find(|session| !session.archived && session.snoozed_until.is_none())
    }

    /// The other sessions that the sidebar shows, in its order: those below the selected one, then
    /// those from the top down to it.
    fn shown_after(
        &self,
        selected: Option<&str>,
        now: i64,
        activity: impl Fn(&str) -> Activity,
        is_at_rest: impl Fn(&str) -> bool,
    ) -> Vec<&Session> {
        let mut all = Vec::new();
        for project in &self.projects {
            let listed = self.listed(project, selected, now, &activity, &is_at_rest);
            for (list, is_open) in [
                (listed.active, true),
                (listed.inactive, project.inactive_expanded),
                (listed.archived, project.archive_expanded),
            ] {
                let is_shown = project.expanded && is_open;
                all.extend(list.into_iter().map(|session| (session, is_shown)));
            }
        }
        let is_selected = |session: &Session| selected == Some(&*session.id);
        // One in a closed list still has its place.
        let start = all.iter().position(|(session, _)| is_selected(session));
        all.rotate_left(start.unwrap_or(0));
        all.into_iter()
            .filter(|(session, is_shown)| *is_shown && !is_selected(session))
            .map(|(session, _)| session)
            .collect()
    }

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
                    Status::Failed | Status::CutOff => 2,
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

    /// The IDs of the sessions of the only project that are listed as active and as inactive.
    fn listed(
        workspace: &Workspace,
        now: i64,
        activity: Activity,
        is_at_rest: bool,
    ) -> [Vec<&str>; 2] {
        let project = &workspace.projects[0];
        let listed = workspace.listed(
            project,
            workspace.selected.as_deref(),
            now,
            |_| activity,
            |_| is_at_rest,
        );
        [listed.active, listed.inactive]
            .map(|list| list.iter().map(|session| session.id.as_str()).collect())
    }

    #[test]
    fn sessions_are_inactive_after_a_day_the_latest_first() {
        let mut workspace = workspace(&["c", "b", "a"]);
        workspace.session_mut("b").unwrap().updated_at = 5;
        let at = |now| listed(&workspace, now, Activity::Idle, true);
        let none: [&str; 0] = [];
        assert_eq!(at(DAY - 1), [vec!["c", "b", "a"], none.to_vec()]);
        assert_eq!(at(DAY), [vec!["c", "b"], vec!["a"]]);
        assert_eq!(at(DAY + 4), [vec!["b"], vec!["c", "a"]]);
        assert_eq!(at(DAY + 5), [none.to_vec(), vec!["b", "c", "a"]]);
        workspace.session_mut("b").unwrap().archive(0);
        let project = &workspace.projects[0];
        let all = workspace.listed(project, None, 2 * DAY, |_| Activity::Idle, |_| true);
        assert_eq!((all.inactive.len(), all.archived.len()), (2, 1));
    }

    #[test]
    fn only_what_is_put_away_goes_by_its_time() {
        let mut workspace = workspace(&["d", "c", "b", "a", "z", "y", "x"]);
        for (id, at) in [("d", 1), ("c", 3), ("b", 3), ("a", 4)] {
            workspace.session_mut(id).unwrap().updated_at = at;
        }
        for (id, updated, archived) in [("z", 9, 10), ("y", 1, 12), ("x", 5, 11)] {
            let session = workspace.session_mut(id).unwrap();
            session.updated_at = updated;
            session.archive(archived);
        }
        let project = &mut workspace.projects[0];
        (project.inactive_expanded, project.archive_expanded) = (true, true);
        let lists = |workspace: &Workspace, now, works: &[&str]| {
            let activity = |id: &str| {
                if works.contains(&id) {
                    Activity::Working
                } else {
                    Activity::Idle
                }
            };
            let all = workspace.listed(&workspace.projects[0], None, now, activity, |_| true);
            let lists = [all.active, all.inactive, all.archived]
                .map(|list| list.iter().map(|it| &*it.id).collect::<Vec<_>>().join(" "));
            let shown = lists.join(" ");
            let shown: Vec<_> = shown.split_whitespace().collect();
            for (index, id) in shown.iter().enumerate() {
                let next = shown[(index + 1) % shown.len()];
                let beside = |from, forward| {
                    let found = workspace.beside(Some(from), forward, now, activity, |_| true);
                    found.unwrap().id.clone()
                };
                assert_eq!(beside(id, true), next, "as it looks");
                assert_eq!(beside(next, false), *id);
            }
            lists
        };
        assert_eq!(lists(&workspace, 20, &[]), ["d c b a", "", "y x z"]);
        let later = 2 * DAY;
        assert_eq!(lists(&workspace, later, &[]), ["", "a c b d", "y x z"]);
        assert_eq!(
            lists(&workspace, later, &["d", "b"]),
            ["d b", "a c", "y x z"],
            "what goes on keeps its place"
        );
        workspace.session_mut("b").unwrap().updated_at = later;
        assert_eq!(lists(&workspace, later, &["d"]), ["d b", "a c", "y x z"]);
        workspace.session_mut("x").unwrap().bring_back();
        assert_eq!(lists(&workspace, later, &["x"]), ["b x", "a c d", "y z"]);
    }

    #[test]
    fn the_one_beside_goes_by_what_the_sidebar_shows() {
        let mut workspace = workspace(&["a", "b", "old", "gone"]);
        for id in ["a", "b"] {
            workspace.session_mut(id).unwrap().updated_at = 2 * DAY;
        }
        workspace.session_mut("gone").unwrap().archive(0);
        let first = workspace.projects[0].id.clone();
        let second = workspace.add_project(std::path::Path::new("/second"));
        let mut other = workspace.sessions[0].clone();
        other.id = "c".into();
        other.project.clone_from(&second);
        workspace.sessions.insert(0, other);
        let beside = |workspace: &Workspace, from: Option<&str>| {
            [true, false].map(|forward| {
                workspace
                    .beside(from, forward, 2 * DAY, |_| Activity::Idle, |_| true)
                    .map_or_default(|session| session.id.clone())
            })
        };
        assert_eq!(beside(&workspace, None), ["a", "c"]);
        assert_eq!(beside(&workspace, Some("a")), ["b", "c"]);
        assert_eq!(beside(&workspace, Some("b")), ["c", "a"], "closed lists");
        assert_eq!(beside(&workspace, Some("c")), ["a", "b"]);
        assert_eq!(beside(&workspace, Some("old")), ["c", "b"]);

        let project = workspace.project_mut(&first).unwrap();
        (project.inactive_expanded, project.archive_expanded) = (true, true);
        assert_eq!(beside(&workspace, Some("b")), ["old", "a"]);
        assert_eq!(beside(&workspace, Some("old")), ["gone", "b"]);
        assert_eq!(beside(&workspace, Some("gone")), ["c", "old"]);

        workspace.project_mut(&first).unwrap().expanded = false;
        assert_eq!(
            beside(&workspace, Some("b")),
            ["c", "c"],
            "a closed project"
        );
        assert_eq!(beside(&workspace, Some("c")), ["", ""]);
    }

    #[test]
    fn what_is_left_leads_to_the_next_that_the_sidebar_shows() {
        let mut workspace = workspace(&["c", "b", "old", "a", "older", "gone"]);
        for id in ["a", "b", "c"] {
            workspace.session_mut(id).unwrap().updated_at = 2 * DAY;
        }
        workspace.session_mut("old").unwrap().updated_at = 1;
        workspace.session_mut("gone").unwrap().archive(0);
        let next = |workspace: &Workspace, left: &str| {
            workspace
                .next_without(left, 2 * DAY, |_| Activity::Idle, |_| true)
                .map_or_default(|session| session.id.clone())
        };
        assert_eq!(next(&workspace, "c"), "b");
        assert_eq!(next(&workspace, "b"), "a", "not into a closed list");
        assert_eq!(next(&workspace, "a"), "c", "round again");
        assert_eq!(next(&workspace, "old"), "a", "from its usual place");

        let project = &mut workspace.projects[0];
        (project.inactive_expanded, project.archive_expanded) = (true, true);
        assert_eq!(next(&workspace, "a"), "old", "an open list counts");
        assert_eq!(next(&workspace, "older"), "c", "never an archived one");
        workspace.session_mut("b").unwrap().snoozed_until = Some(9 * DAY);
        assert_eq!(next(&workspace, "c"), "a", "nor a snoozed one");

        let second = workspace.add_project(std::path::Path::new("/second"));
        let mut other = workspace.session("a").unwrap().clone();
        other.id = "d".into();
        other.project.clone_from(&second);
        workspace.sessions.insert(0, other);
        assert_eq!(next(&workspace, "older"), "d", "as it is shown");
        workspace.projects[0].expanded = false;
        assert_eq!(next(&workspace, "c"), "d");
        workspace.projects[1].expanded = false;
        assert_eq!(next(&workspace, "c"), "", "none is shown");
    }

    #[test]
    fn a_session_where_something_waits_or_goes_on_is_not_inactive() {
        let is_inactive = |change: Change<'_>| {
            let mut workspace = workspace(&["a"]);
            change(workspace.session_mut("a").unwrap());
            !listed(&workspace, 2 * DAY, Activity::Idle, true)[1].is_empty()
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
                    text: "why".into(),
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
        for (activity, is_at_rest) in [
            (Activity::Working, true),
            (Activity::NeedsApproval, true),
            (Activity::Idle, false),
        ] {
            let [active, _] = listed(&workspace, 2 * DAY, activity, is_at_rest);
            assert_eq!(active, ["a"], "{activity:?}, at rest: {is_at_rest}");
        }
    }

    #[test]
    fn the_selected_session_is_among_the_inactive_only_while_they_are_shown() {
        let mut workspace = workspace(&["b", "a"]);
        let at = |workspace: &Workspace| {
            listed(workspace, 2 * DAY, Activity::Idle, true).map(|list| list.join(" "))
        };
        workspace.select("a");
        assert_eq!(at(&workspace), ["a", "b"]);
        workspace.select("b");
        assert_eq!(at(&workspace), ["b", "a"], "the other is left");
        workspace.projects[0].inactive_expanded = true;
        assert_eq!(at(&workspace), ["", "b a"]);
        workspace.projects[0].inactive_expanded = false;
        assert_eq!(at(&workspace), ["b", "a"]);
    }

    #[test]
    fn the_selected_session_is_among_the_archived_only_while_they_are_shown() {
        let mut workspace = workspace(&["b", "a"]);
        workspace.session_mut("a").unwrap().archive(0);
        workspace.select("a");
        let archived = |workspace: &Workspace| {
            let (project, selected) = (&workspace.projects[0], workspace.selected.as_deref());
            let all = workspace.listed(project, selected, 1, |_| Activity::Idle, |_| true);
            (all.active.len(), all.archived.len())
        };
        assert_eq!(archived(&workspace), (2, 0), "it stands in its place");
        workspace.projects[0].archive_expanded = true;
        assert_eq!(archived(&workspace), (1, 1));
        workspace.projects[0].archive_expanded = false;
        workspace.select("b");
        assert_eq!(archived(&workspace), (1, 1), "the other is left");
    }
}
