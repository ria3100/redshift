// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Watching a session's pull request: what in it is a problem, when the agent may begin to work on
//! one, and when the app may push what came of it.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::pull::{PullRef, Pulls};
use crate::workspace::{Activity, Outcome, Session};

/// How often the agent works on the same problem.
const MOST_TRIES: u32 = 2;
/// Seconds between looks at one pull request.
const INTERVAL: i64 = 120;
/// The longest that failed looks make the interval.
const LONGEST_INTERVAL: i64 = 30 * 60;
/// Seconds without a look after GitHub said that there were too many.
const LIMIT_PAUSE: i64 = 15 * 60;
/// The clock was not looked at for so long only if the Mac slept.
const SLEPT: i64 = 60;
/// Seconds after sleep until the first look; the network takes a moment.
const WAKING: i64 = 15;
/// Seconds that running checks hold up everything else. Some never end without a person.
const LONGEST_CHECKS: i64 = 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ended {
    Merged,
    Closed,
}

/// What the user has not seen yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum News {
    /// A problem is still there after all tries.
    Stuck,
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "camelCase")]
pub enum Subject {
    /// By its name, whatever commit it ran on.
    Check(String),
    Conflict,
    /// By GitHub's ID.
    Comment(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Progress {
    /// The agent works on it.
    Trying,
    /// The agent did what it could; GitHub tells whether that was enough.
    Handled,
    /// The agent found nothing to change, as for a check that failed by chance. Only another run of
    /// the check tells whether that is so.
    Unchanged,
    /// The turn failed, so nothing is known to have been done.
    Failed,
    GivenUp,
}

/// What was done about a problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    subject: Subject,
    /// The last commit of the pull request when it was worked on.
    head: String,
    /// What makes it another problem: the base's commit for a conflict, the time of the last edit
    /// for a comment.
    version: String,
    /// The run of a check that was worked on.
    run: Option<String>,
    tries: u32,
    progress: Progress,
}

impl Record {
    /// The problem is there after the agent worked on it: `run` is the check's failed run, and `head`
    /// the last commit of the pull request.
    fn is_back(&self, head: &str, run: Option<&str>) -> bool {
        match self.progress {
            Progress::Handled => self.head != head,
            Progress::Unchanged => self.head != head || self.run.as_deref() != run,
            Progress::Trying | Progress::Failed | Progress::GivenUp => false,
        }
    }
}

/// A session's watch over one pull request.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is saved under its own name"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub pull: u32,
    pub host: String,
    /// As in `owner/name`.
    pub repository: String,
    /// The branch in the session's folder.
    pub branch: String,
    /// Its name on GitHub.
    pub remote_branch: String,
    /// The app pushes what the agent committed for the watch.
    pub auto_push: bool,
    pub records: Vec<Record>,
    /// There are commits made for the watch that the user has to push.
    pub awaits_push: bool,
    /// Why the app could not push them by itself, in Git's words.
    pub push_problem: Option<String>,
    /// The user stopped the agent while it worked for the watch.
    pub paused: bool,
    /// It is paused because the session started over, and the user has not resumed it.
    pub rewound: bool,
    pub ended: Option<Ended>,
    pub news: Option<News>,
    /// Seconds since 1970.
    pub checked_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedCheck {
    pub name: String,
    pub url: String,
    /// What sets this run of the check apart from the others.
    pub run: String,
}

/// A comment of a review that is not resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remark {
    pub id: String,
    /// When its text was last written.
    pub written: String,
    pub author: String,
    /// The file and line it is about.
    pub place: Option<String>,
    pub url: String,
    pub text: String,
    /// All who wrote the text can write to the repository.
    pub trusted: bool,
}

/// What GitHub says about a pull request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    pub ended: Option<Ended>,
    /// The last commit of its branch.
    pub head: String,
    /// The last commit of the branch it is to be merged into.
    pub base: String,
    /// The name of that branch.
    pub base_name: String,
    /// `None` while GitHub does not know.
    pub conflicts: Option<bool>,
    /// Not all checks have a result.
    pub checks_run: bool,
    /// Checks were cancelled or wait for a person, which no change of the code solves.
    pub checks_held: bool,
    pub failed: Vec<FailedCheck>,
    /// Names of checks that passed.
    pub passed: Vec<String>,
    pub remarks: Vec<Remark>,
    /// GitHub has more than was asked for.
    pub cut: bool,
}

/// What the agent is to work on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Problems {
    pub checks: Vec<FailedCheck>,
    pub conflicts: bool,
    pub remarks: Vec<Remark>,
}

impl Problems {
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty() && !self.conflicts && self.remarks.is_empty()
    }
}

/// How a turn for the watch ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnResult {
    Committed,
    NoCommit,
    Failed,
    /// By the user.
    Stopped,
    /// The agent reached its usage limit or lost the conversation, which says nothing of the
    /// problem.
    Hindered,
}

/// Why the agent does not begin although there may be something to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Paused,
    Archived,
    Snoozed,
    /// An agent of an earlier launch may still work here.
    Leftover,
    /// A session here was started over and that was not finished.
    Halfway,
    /// The agent has no record of the conversation any more.
    Lost,
    /// The agent works on something else or waits for the user.
    Busy,
    /// The agent reached its usage limit.
    Limit,
    /// The user has messages that come first.
    Queue,
    /// The user is writing.
    Draft,
    OtherBranch,
    /// GitHub does not have what is here, so its problems may be solved already.
    Unpushed,
    Checks,
}

/// The session's folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Local {
    pub branch: String,
    /// The commit that is checked out.
    pub head: String,
    pub uncommitted: usize,
    pub unpushed: usize,
    /// The remote and the name a push goes to, if that is clear.
    pub destination: Option<(String, String)>,
}

/// What else decides whether the agent may begin.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a condition of its own"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Input {
    /// The session's agent, or another one in the same folder, works or waits.
    pub busy: bool,
    /// An agent of an earlier launch may still work in the folder.
    pub leftover: bool,
    /// Starting over was not finished in the folder.
    pub halfway: bool,
    /// The session's agent reached its usage limit.
    pub limited: bool,
    pub unsent: bool,
    pub drafting: bool,
}

/// A turn that the watch began.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// The commit that was checked out when it began.
    pub from: String,
    /// The last commit of the pull request then.
    pub pull_head: String,
    /// All that was in the folder was on GitHub.
    pub clean: bool,
    /// The user or another session took part, so what came of it is not only the watch's.
    pub mixed: bool,
    /// An operation ran in the folder, so its changes may be in what was committed.
    pub operated: bool,
}

impl Turn {
    pub fn new(local: &Local, seen: &Seen) -> Self {
        Self {
            from: local.head.clone(),
            pull_head: seen.head.clone(),
            clean: local.uncommitted == 0 && local.unpushed == 0,
            mixed: false,
            operated: false,
        }
    }
}

/// Where a push would go, asked after the turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub pull_is_open: bool,
    /// The last commit of the pull request.
    pub pull_head: String,
    /// The commit that the branch has at the remote a push goes to.
    pub remote_head: String,
    /// The commit that is checked out comes after both `remote_head` and the turn's first.
    pub is_ahead: bool,
}

impl Watch {
    /// One that begins, over pull request `pull` of `repository` at `host`.
    pub fn new(
        pull: u32,
        (host, repository): (&str, &str),
        branch: &str,
        remote_branch: &str,
    ) -> Self {
        Self {
            pull,
            host: host.to_owned(),
            repository: repository.to_owned(),
            branch: branch.to_owned(),
            remote_branch: remote_branch.to_owned(),
            auto_push: false,
            records: Vec::new(),
            awaits_push: false,
            push_problem: None,
            paused: false,
            rewound: false,
            ended: None,
            news: None,
            checked_at: None,
        }
    }

    pub fn is_on(&self) -> bool {
        self.ended.is_none()
    }

    pub fn pull_ref(&self) -> PullRef {
        PullRef {
            host: self.host.clone(),
            repository: self.repository.clone(),
            number: self.pull,
            branch: self.branch.clone(),
        }
    }

    /// Nothing made for the watch has to be pushed any more.
    pub fn pushed(&mut self) {
        self.awaits_push = false;
        self.push_problem = None;
    }

    /// As it goes on after a restart: a turn that was cut off failed, and may have left commits.
    /// The next look tells whether it did.
    pub fn restore(&mut self) {
        for record in &mut self.records {
            if record.progress == Progress::Trying {
                record.progress = after_failure(record.tries);
                self.awaits_push = true;
                if record.progress == Progress::GivenUp {
                    self.news = Some(News::Stuck);
                }
            }
        }
    }

    /// The session started over, or that was undone: what is in its folder is not what the watch
    /// left there, so it waits for the user.
    pub fn rewind(&mut self) {
        if !self.is_on() {
            return;
        }
        self.auto_push = false;
        self.paused = true;
        self.rewound = true;
        if self.awaits_push
            && let Some(head) = self.records.last().map(|record| record.head.clone())
        {
            // Solved only by commits that may be gone.
            for record in &mut self.records {
                if record.head == head && record.progress == Progress::Handled {
                    record.progress = Progress::Failed;
                }
            }
        }
    }

    pub fn resume(&mut self) {
        self.paused = false;
        self.rewound = false;
    }

    /// Whether the user can have what was given up worked on again.
    pub fn can_retry(&self) -> bool {
        self.is_on() && !self.paused && self.given_up().next().is_some()
    }

    /// The agent works on what was given up as if it were new. What the user chose stays.
    pub fn retry(&mut self) {
        if self.can_retry() {
            self.records
                .retain(|record| record.progress != Progress::GivenUp);
            self.news = None;
        }
    }

    /// Takes in what GitHub says. Returns whether a problem turned out to stay.
    pub fn observe(&mut self, seen: &Seen, now: i64) -> bool {
        self.checked_at = Some(now);
        if let Some(ended) = seen.ended {
            self.ended = Some(ended);
            self.news = Some(News::Ended);
            self.pushed();
            return false;
        }
        self.records.retain(|record| match &record.subject {
            Subject::Check(name) => !seen.passed.contains(name),
            Subject::Conflict => seen.conflicts != Some(false),
            Subject::Comment(_) => true,
        });
        let mut stuck = false;
        for record in &mut self.records {
            let run = match &record.subject {
                Subject::Check(name) => seen.failed.iter().find(|check| check.name == *name),
                Subject::Conflict | Subject::Comment(_) => None,
            }
            .map(|check| check.run.as_str());
            let is_there = match &record.subject {
                Subject::Check(_) => run.is_some(),
                Subject::Conflict => seen.conflicts == Some(true) && record.version == seen.base,
                Subject::Comment(_) => false,
            };
            if is_there && record.is_back(&seen.head, run) && record.tries >= MOST_TRIES {
                record.progress = Progress::GivenUp;
                stuck = true;
            }
        }
        if stuck {
            self.news = Some(News::Stuck);
        }
        stuck
    }

    /// What the agent has not worked on, or not successfully, at most `most` checks and comments
    /// at once.
    pub fn problems(&self, seen: &Seen, most: usize) -> Problems {
        let record = |subject: &Subject| self.records.iter().find(|r| r.subject == *subject);
        let again = |record: &Record, run: Option<&str>| {
            record.progress == Progress::Failed || record.is_back(&seen.head, run)
        };
        Problems {
            checks: seen
                .failed
                .iter()
                .filter(|check| {
                    record(&Subject::Check(check.name.clone()))
                        .is_none_or(|record| again(record, Some(&check.run)))
                })
                .take(most)
                .cloned()
                .collect(),
            conflicts: seen.conflicts == Some(true)
                && record(&Subject::Conflict)
                    .is_none_or(|record| record.version != seen.base || again(record, None)),
            remarks: seen
                .remarks
                .iter()
                .filter(|remark| {
                    let record = record(&Subject::Comment(remark.id.clone()));
                    remark.trusted
                        && record.is_none_or(|record| {
                            record.version != remark.written || record.progress == Progress::Failed
                        })
                })
                .take(most)
                .cloned()
                .collect(),
        }
    }

    /// The agent begins to work on `problems`.
    pub fn begin(&mut self, problems: &Problems, seen: &Seen) {
        let checks = problems.checks.iter();
        let checks = checks.map(|check| {
            let subject = Subject::Check(check.name.clone());
            (subject, String::new(), Some(check.run.clone()))
        });
        let conflict = problems
            .conflicts
            .then(|| (Subject::Conflict, seen.base.clone(), None));
        let remarks = problems.remarks.iter().map(|remark| {
            let subject = Subject::Comment(remark.id.clone());
            (subject, remark.written.clone(), None)
        });
        for (subject, version, run) in checks.chain(conflict).chain(remarks) {
            let old = self.records.iter().position(|r| r.subject == subject);
            let tries = old
                .map(|index| self.records.swap_remove(index))
                .filter(|old| old.version == version)
                .map_or(0, |old| old.tries);
            self.records.push(Record {
                subject,
                head: seen.head.clone(),
                version,
                run,
                tries: tries + 1,
                progress: Progress::Trying,
            });
        }
    }

    /// The turn for the watch ended. Returns whether a problem turned out to stay.
    pub fn finish(&mut self, result: TurnResult) -> bool {
        let mut stuck = false;
        for record in &mut self.records {
            if record.progress != Progress::Trying {
                continue;
            }
            record.progress = match result {
                TurnResult::Committed => Progress::Handled,
                // A comment may need no change; the agent has said why.
                TurnResult::NoCommit if matches!(record.subject, Subject::Comment(_)) => {
                    Progress::Handled
                }
                TurnResult::NoCommit if matches!(record.subject, Subject::Check(_)) => {
                    Progress::Unchanged
                }
                // Only a commit solves a conflict, and asking again has the same answer.
                TurnResult::NoCommit => Progress::GivenUp,
                TurnResult::Failed => after_failure(record.tries),
                TurnResult::Stopped | TurnResult::Hindered => {
                    record.tries = record.tries.saturating_sub(1);
                    Progress::Failed
                }
            };
            stuck |= record.progress == Progress::GivenUp;
        }
        if stuck {
            self.news = Some(News::Stuck);
        }
        self.paused |= result == TurnResult::Stopped;
        stuck
    }

    /// Checks have to run again to tell whether the agent was right to change nothing.
    pub fn awaits_run(&self) -> bool {
        let mut records = self.records.iter();
        records.any(|record| record.progress == Progress::Unchanged)
    }

    /// The problems that the agent does not work on any more.
    pub fn given_up(&self) -> impl Iterator<Item = &Subject> {
        self.records
            .iter()
            .filter(|record| record.progress == Progress::GivenUp)
            .map(|record| &record.subject)
    }

    /// Whether the app may push what `turn` left, unasked: only commits of that turn, and only
    /// where the pull request has them from.
    pub fn may_push(&self, turn: &Turn, local: &Local, target: &Target) -> bool {
        self.auto_push
            && self.is_on()
            && turn.clean
            && !turn.mixed
            && !turn.operated
            && local.branch == self.branch
            && local.head != turn.from
            && local.uncommitted == 0
            && local
                .destination
                .as_ref()
                .is_some_and(|(_, name)| *name == self.remote_branch)
            && target.pull_is_open
            && target.pull_head == turn.pull_head
            && target.remote_head == turn.pull_head
            && target.is_ahead
    }
}

fn after_failure(tries: u32) -> Progress {
    if tries >= MOST_TRIES {
        Progress::GivenUp
    } else {
        Progress::Failed
    }
}

impl Session {
    /// Whether to ask the user about watching the open pull request `pull`: once for each.
    pub fn offers_watch(&self, pull: u32) -> bool {
        self.watch_answered != Some(pull)
            && self
                .watch
                .as_ref()
                .is_none_or(|watch| !watch.is_on() && watch.pull != pull)
    }

    pub fn begin_watch(&mut self, watch: Watch) {
        self.watch_answered = Some(watch.pull);
        self.watch = Some(watch);
    }

    /// Ends the watch and forgets what it did.
    pub fn end_watch(&mut self) {
        if let Some(watch) = self.watch.take() {
            self.watch_answered = Some(watch.pull);
        }
    }

    /// What the end of a turn for the watch that was not done says of the problem.
    pub fn undone_result(&self, outcome: Option<Outcome>) -> TurnResult {
        if self.limit.is_some() || self.is_lost() {
            TurnResult::Hindered
        } else if outcome.is_some() {
            TurnResult::Failed
        } else {
            TurnResult::Stopped
        }
    }

    /// Which pull request each branch has. A watched one comes before the one that was found.
    pub fn known_pulls(&self) -> Pulls {
        let mut pulls = self.pulls.clone();
        if let Some(watch) = self.watch.as_ref().filter(|watch| watch.is_on()) {
            pulls.remember(watch.pull_ref());
        }
        pulls
    }

    /// The pull request that was merged, if the user has not said to keep the session after it.
    /// `known` is that of the current branch, which counts before the one that was watched. Only to be
    /// asked if that branch has no open one.
    pub fn merged(&self, known: Option<u32>) -> Option<u32> {
        let watched = self.watch.as_ref();
        if watched.is_some_and(Watch::is_on) {
            return None;
        }
        let ended = watched.filter(|watch| watch.ended == Some(Ended::Merged));
        known
            .or(ended.map(|watch| watch.pull))
            .filter(|pull| !self.kept.contains(pull))
    }

    /// The session stays after `pull` was merged. Says nothing about any other.
    pub fn keep_after(&mut self, pull: u32) {
        if !self.kept.contains(&pull) {
            self.kept.push(pull);
        }
    }

    /// Why the agent may not begin to work for the watch now. `checks_run_for` is how many seconds
    /// checks have been running.
    pub fn watch_waits(
        &self,
        activity: Activity,
        input: Input,
        local: &Local,
        checks_run_for: Option<i64>,
    ) -> Option<Wait> {
        let watch = self.watch.as_ref()?;
        if watch.paused {
            Some(Wait::Paused)
        } else if self.archived {
            Some(Wait::Archived)
        } else if self.snoozed_until.is_some() {
            Some(Wait::Snoozed)
        } else if input.leftover {
            Some(Wait::Leftover)
        } else if input.halfway {
            Some(Wait::Halfway)
        } else if self.is_lost() {
            Some(Wait::Lost)
        } else if activity != Activity::Idle || input.busy {
            Some(Wait::Busy)
        } else if input.limited {
            Some(Wait::Limit)
        } else if !self.queue.is_empty() || input.unsent {
            Some(Wait::Queue)
        } else if input.drafting {
            Some(Wait::Draft)
        } else if local.branch != watch.branch {
            Some(Wait::OtherBranch)
        } else if local.unpushed > 0 {
            Some(Wait::Unpushed)
        } else if checks_run_for.is_some_and(|time| time < LONGEST_CHECKS) {
            Some(Wait::Checks)
        } else {
            None
        }
    }
}

/// What came of a look at a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Answer,
    Failure,
    /// Too much was asked of GitHub.
    Limit,
}

#[derive(Debug, Clone, Copy, Default)]
struct Turnus {
    next: i64,
    failures: u32,
}

/// Whose pull request is looked at next. One is looked at each time it is asked, so what is overdue
/// after sleep does not come all at once.
#[derive(Debug, Default)]
pub struct Rounds {
    sessions: HashMap<String, Turnus>,
    not_before: i64,
    asked_at: Option<i64>,
}

impl Rounds {
    /// The one of `watched` that has waited the longest, if any is due.
    pub fn next(&mut self, watched: &[&str], now: i64) -> Option<String> {
        if self.asked_at.is_some_and(|before| now - before > SLEPT) {
            self.not_before = self.not_before.max(now + WAKING);
        }
        self.asked_at = Some(now);
        self.sessions
            .retain(|session, _| watched.contains(&session.as_str()));
        if now < self.not_before {
            return None;
        }
        watched
            .iter()
            .map(|session| {
                let next = self.sessions.get(*session).map_or(0, |turn| turn.next);
                (next, *session)
            })
            .filter(|(next, _)| *next <= now)
            .min_by_key(|(next, _)| *next)
            .map(|(_, session)| session.to_owned())
    }

    pub fn heard(&mut self, session: &str, heard: Heard, now: i64) {
        let turn = self.sessions.entry(session.to_owned()).or_default();
        turn.failures = match heard {
            Heard::Answer => 0,
            Heard::Failure | Heard::Limit => turn.failures + 1,
        };
        let interval = INTERVAL.saturating_mul(1 << turn.failures.min(8));
        turn.next = now + interval.min(LONGEST_INTERVAL);
        if heard == Heard::Limit {
            self.pause(now);
        }
    }

    /// Asks nothing for a while, as GitHub was asked too much.
    pub fn pause(&mut self, now: i64) {
        self.not_before = now + LIMIT_PAUSE;
    }

    /// Looks at it as soon as possible.
    pub fn hurry(&mut self, session: &str) {
        self.sessions.remove(session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentId;
    use crate::attention::Alert;
    use crate::queue::Queued;
    use crate::workspace::{Place, Status, Workspace};

    fn watch() -> Watch {
        Watch::new(12, ("github.com", "o/r"), "work", "work")
    }

    fn seen(head: &str, failed: &[&str]) -> Seen {
        Seen {
            head: head.to_owned(),
            base: "b1".to_owned(),
            conflicts: Some(false),
            failed: failed
                .iter()
                .map(|name| FailedCheck {
                    name: (*name).to_owned(),
                    url: String::new(),
                    run: "r1".to_owned(),
                })
                .collect(),
            ..Seen::default()
        }
    }

    fn remark(id: &str, trusted: bool) -> Remark {
        Remark {
            id: id.to_owned(),
            written: "t1".to_owned(),
            author: "alice".to_owned(),
            place: None,
            url: String::new(),
            text: "Rename it".to_owned(),
            trusted,
        }
    }

    fn work(watch: &mut Watch, seen: &Seen, result: TurnResult) -> bool {
        let problems = watch.problems(seen, 10);
        assert!(!problems.is_empty(), "nothing to do about {seen:?}");
        watch.begin(&problems, seen);
        assert!(watch.problems(seen, 10).is_empty(), "it is worked on");
        watch.finish(result)
    }

    #[test]
    fn a_lost_conversation_uses_up_no_try() {
        let mut session = Session::new("p", &AgentId::ClaudeCode, 0);
        assert_eq!(session.undone_result(None), TurnResult::Stopped);
        let failed = Some(Outcome::Failed);
        assert_eq!(session.undone_result(failed), TurnResult::Failed);
        session.lose_talk(0);
        let result = session.undone_result(failed);
        let (mut watch, seen) = (watch(), seen("c1", &["test"]));
        for _ in 0..=MOST_TRIES {
            assert!(!work(&mut watch, &seen, result));
        }
        assert!(!watch.paused);
        assert_eq!(
            watch.problems(&seen, 10).checks.len(),
            1,
            "it is still to do"
        );
        session.renew_talk();
        assert_eq!(session.undone_result(failed), TurnResult::Failed);
    }

    #[test]
    fn a_check_that_fails_after_each_push_is_given_up() {
        let mut watch = watch();
        assert!(!work(
            &mut watch,
            &seen("c1", &["test"]),
            TurnResult::Committed
        ));
        assert!(
            watch.problems(&seen("c1", &["test"]), 10).is_empty(),
            "not pushed yet"
        );
        assert!(!watch.observe(&seen("c2", &["test"]), 1));
        // The count stays over a restart.
        let saved = serde_json::to_string(&watch).unwrap();
        let mut watch: Watch = serde_json::from_str(&saved).unwrap();
        assert!(!work(
            &mut watch,
            &seen("c2", &["test"]),
            TurnResult::Committed
        ));
        assert!(watch.observe(&seen("c3", &["test"]), 2), "still there");
        assert!(!watch.observe(&seen("c3", &["test"]), 3), "told once");
        assert_eq!(watch.news, Some(News::Stuck));
        assert!(watch.problems(&seen("c3", &["test"]), 10).is_empty());
        let other = watch.problems(&seen("c3", &["test", "lint"]), 10);
        assert_eq!(other.checks.len(), 1, "another problem is not given up");
        let mut passed = seen("c4", &[]);
        passed.passed.push("test".to_owned());
        watch.observe(&passed, 4);
        assert_eq!(watch.given_up().count(), 0);
        assert!(
            !watch.problems(&seen("c5", &["test"]), 10).is_empty(),
            "new"
        );
    }

    /// The same checks failed once more on the same commit.
    fn ran_again(seen: &Seen, run: &str) -> Seen {
        let mut seen = seen.clone();
        for check in &mut seen.failed {
            check.run = run.to_owned();
        }
        seen
    }

    #[test]
    fn a_check_that_failed_by_chance_does_not_end_the_watch() {
        let mut watch = watch();
        let first = seen("c1", &["test"]);
        assert!(!work(&mut watch, &first, TurnResult::NoCommit));
        assert_eq!((watch.news, watch.given_up().count()), (None, 0));
        assert!(!watch.observe(&first, 1));
        assert!(watch.problems(&first, 10).is_empty(), "the same run");
        assert!(watch.awaits_run());
        let mut passed = seen("c1", &[]);
        passed.passed.push("test".to_owned());
        watch.observe(&passed, 2);
        assert!(!watch.awaits_run(), "it was by chance");
    }

    #[test]
    fn a_check_without_a_change_is_given_up_when_it_fails_after_two_tries() {
        let mut watch = watch();
        let first = seen("c1", &["test"]);
        work(&mut watch, &first, TurnResult::NoCommit);
        let second = ran_again(&first, "r2");
        assert!(!watch.observe(&second, 1), "one try is left");
        assert!(!work(&mut watch, &second, TurnResult::NoCommit));
        assert!(!watch.observe(&second, 2), "it did not run again");
        let third = ran_again(&first, "r3");
        assert!(watch.observe(&third, 3));
        assert!(watch.problems(&third, 10).is_empty());
        assert_eq!(watch.news, Some(News::Stuck));
    }

    #[test]
    fn a_conflict_that_the_agent_did_nothing_about_is_told_at_once() {
        let mut watch = watch();
        let conflict = Seen {
            conflicts: Some(true),
            ..seen("c1", &[])
        };
        assert!(work(&mut watch, &conflict, TurnResult::NoCommit));
        assert_eq!(watch.given_up().count(), 1);
    }

    #[test]
    fn what_was_given_up_can_be_tried_again() {
        let mut watch = watch();
        watch.auto_push = true;
        assert!(!watch.can_retry());
        let seen = seen("c1", &["test"]);
        work(&mut watch, &seen, TurnResult::Failed);
        assert!(work(&mut watch, &seen, TurnResult::Failed));
        watch.paused = true;
        assert!(!watch.can_retry(), "it is to be resumed first");
        watch.paused = false;
        assert!(watch.can_retry());
        watch.retry();
        assert!(watch.auto_push && !watch.can_retry());
        assert_eq!(watch.news, None);
        assert!(!work(&mut watch, &seen, TurnResult::Failed), "the first");
        assert!(work(&mut watch, &seen, TurnResult::Failed), "the second");
    }

    #[test]
    fn a_watch_saved_before_is_read() {
        let mut watch = watch();
        let seen = seen("c1", &["test"]);
        work(&mut watch, &seen, TurnResult::Committed);
        let mut saved = serde_json::to_value(&watch).unwrap();
        saved.as_object_mut().unwrap().remove("push_problem");
        let record = saved["records"][0].as_object_mut().unwrap();
        record.remove("run");
        let read: Watch = serde_json::from_value(saved).unwrap();
        assert_eq!(read.push_problem, None);
        assert_eq!(read.problems(&seen, 10).checks.len(), 0);
        let moved = super::Seen {
            head: "c2".to_owned(),
            ..seen
        };
        assert_eq!(read.problems(&moved, 10).checks.len(), 1);
    }

    #[test]
    fn watching_is_offered_until_the_user_answers() {
        let mut session = Session::new("p", &AgentId::ClaudeCode, 0);
        assert!(session.offers_watch(12));
        session.begin_watch(watch());
        assert!(!session.offers_watch(12) && !session.offers_watch(13));
        session.watch.as_mut().unwrap().ended = Some(Ended::Closed);
        assert!(!session.offers_watch(12), "it was watched");
        assert!(session.offers_watch(13), "that is another one");
        session.end_watch();
        assert!(!session.offers_watch(12), "it was turned off");
        session.watch_answered = Some(13);
        assert!(!session.offers_watch(13), "it was declined");
        let saved = serde_json::to_string(&session).unwrap();
        let session: Session = serde_json::from_str(&saved).unwrap();
        assert!(!session.offers_watch(13), "also after a restart");
    }

    #[test]
    fn a_failed_turn_is_tried_once_more() {
        let mut watch = watch();
        let seen = seen("c1", &["test"]);
        assert!(!work(&mut watch, &seen, TurnResult::Failed));
        assert!(work(&mut watch, &seen, TurnResult::Failed));
        assert!(watch.problems(&seen, 10).is_empty());
    }

    #[test]
    fn a_stopped_turn_pauses_and_does_not_count() {
        let mut watch = watch();
        let seen = seen("c1", &["test"]);
        work(&mut watch, &seen, TurnResult::Stopped);
        assert!(watch.paused);
        assert!(!work(&mut watch, &seen, TurnResult::Failed), "the first");
        assert!(work(&mut watch, &seen, TurnResult::Failed), "the second");
    }

    #[test]
    fn a_turn_cut_off_by_the_end_of_the_app_failed() {
        let mut watch = watch();
        let seen = seen("c1", &["test"]);
        watch.begin(&watch.problems(&seen, 10), &seen);
        watch.restore();
        assert!(!watch.problems(&seen, 10).is_empty());
        assert!(watch.awaits_push, "it may have left commits");
        assert_eq!(watch.news, None);
        watch.begin(&watch.problems(&seen, 10), &seen);
        watch.restore();
        assert!(watch.problems(&seen, 10).is_empty(), "that was the second");
        assert_eq!(watch.news, Some(News::Stuck));
    }

    #[test]
    fn a_conflict_is_another_one_when_the_base_moves() {
        let mut watch = watch();
        let conflict = |head: &str, base: &str| Seen {
            base: base.to_owned(),
            conflicts: Some(true),
            ..seen(head, &[])
        };
        work(&mut watch, &conflict("c1", "b1"), TurnResult::Committed);
        work(&mut watch, &conflict("c2", "b1"), TurnResult::Committed);
        assert!(watch.observe(&conflict("c3", "b1"), 1));
        let unknown = Seen {
            conflicts: None,
            ..seen("c3", &[])
        };
        watch.observe(&unknown, 2);
        assert_eq!(watch.given_up().count(), 1, "GitHub does not know yet");
        assert!(watch.problems(&conflict("c3", "b2"), 10).conflicts);
        watch.observe(&seen("c4", &[]), 3);
        assert_eq!(watch.given_up().count(), 0, "solved");
    }

    #[test]
    fn only_comments_of_those_who_can_write_count() {
        let mut watch = watch();
        let mut seen = seen("c1", &[]);
        seen.remarks = vec![remark("a", true), remark("b", false), remark("c", true)];
        let problems = watch.problems(&seen, 10);
        let ids = |problems: &Problems| -> Vec<String> {
            problems.remarks.iter().map(|r| r.id.clone()).collect()
        };
        assert_eq!(ids(&problems), ["a", "c"]);
        assert_eq!(ids(&watch.problems(&seen, 1)), ["a"]);
        watch.begin(&watch.problems(&seen, 1), &seen);
        assert!(!watch.finish(TurnResult::NoCommit), "it was answered");
        assert_eq!(ids(&watch.problems(&seen, 10)), ["c"], "the rest later");
        seen.head = "c2".to_owned();
        assert_eq!(ids(&watch.problems(&seen, 10)), ["c"], "not asked again");
        seen.remarks[0].written = "t2".to_owned();
        assert_eq!(ids(&watch.problems(&seen, 10)), ["a", "c"], "edited");
    }

    fn local() -> Local {
        Local {
            branch: "work".to_owned(),
            head: "c2".to_owned(),
            uncommitted: 0,
            unpushed: 1,
            destination: Some(("origin".to_owned(), "work".to_owned())),
        }
    }

    /// A watch that pushes, the folder when its turn began, and where the push goes.
    fn pushing() -> (Watch, Local, Target) {
        let mut watch = watch();
        watch.auto_push = true;
        let begun = Local {
            head: "c1".to_owned(),
            unpushed: 0,
            ..local()
        };
        let target = Target {
            pull_is_open: true,
            pull_head: "c1".to_owned(),
            remote_head: "c1".to_owned(),
            is_ahead: true,
        };
        (watch, begun, target)
    }

    #[test]
    fn only_what_the_turn_committed_is_pushed_unasked() {
        let (mut watch, begun, target) = pushing();
        let turn = Turn::new(&begun, &seen("c1", &[]));
        assert!(watch.may_push(&turn, &local(), &target));
        let turns = [
            (
                "the user took part",
                Turn {
                    mixed: true,
                    ..turn.clone()
                },
            ),
            (
                "an operation ran",
                Turn {
                    operated: true,
                    ..turn.clone()
                },
            ),
            (
                "the user had changes",
                Turn::new(
                    &Local {
                        uncommitted: 1,
                        ..begun.clone()
                    },
                    &seen("c1", &[]),
                ),
            ),
            (
                "the user had commits",
                Turn::new(
                    &Local {
                        unpushed: 1,
                        ..begun.clone()
                    },
                    &seen("c1", &[]),
                ),
            ),
        ];
        for (why, turn) in turns {
            assert!(!watch.may_push(&turn, &local(), &target), "{why}");
        }
        watch.auto_push = false;
        assert!(!watch.may_push(&turn, &local(), &target), "by default");
    }

    #[test]
    fn a_push_goes_only_where_the_pull_request_is_from() {
        let (watch, begun, target) = pushing();
        let turn = Turn::new(&begun, &seen("c1", &[]));
        let elsewhere = Some(("origin".to_owned(), "main".to_owned()));
        let locals = [
            (
                "no commit",
                Local {
                    head: "c1".to_owned(),
                    ..local()
                },
            ),
            (
                "changes are left",
                Local {
                    uncommitted: 1,
                    ..local()
                },
            ),
            (
                "another branch",
                Local {
                    branch: "x".to_owned(),
                    ..local()
                },
            ),
            (
                "goes elsewhere",
                Local {
                    destination: elsewhere,
                    ..local()
                },
            ),
            (
                "goes nowhere",
                Local {
                    destination: None,
                    ..local()
                },
            ),
        ];
        for (why, local) in locals {
            assert!(!watch.may_push(&turn, &local, &target), "{why}");
        }
        let moved = "c9".to_owned();
        let targets = [
            (
                "closed",
                Target {
                    pull_is_open: false,
                    ..target.clone()
                },
            ),
            (
                "the pull request moved",
                Target {
                    pull_head: moved.clone(),
                    ..target.clone()
                },
            ),
            (
                "another repository",
                Target {
                    remote_head: moved,
                    ..target.clone()
                },
            ),
            (
                "no fast-forward",
                Target {
                    is_ahead: false,
                    ..target.clone()
                },
            ),
        ];
        for (why, target) in targets {
            assert!(!watch.may_push(&turn, &local(), &target), "{why}");
        }
    }

    fn session(workspace: &mut Workspace) -> &mut Session {
        let project = workspace.add_project(std::path::Path::new("/p"));
        let id = workspace.begin(&project, None, Place::Folder, 0).unwrap();
        let session = workspace.session_mut(&id).unwrap();
        session.title = "Work".to_owned();
        session.watch = Some(watch());
        session
    }

    #[test]
    fn the_user_comes_first() {
        let mut workspace = Workspace::default();
        let session = session(&mut workspace);
        let here = Local {
            unpushed: 0,
            ..local()
        };
        let idle = Input::default();
        let wait = |session: &Session, input, local: &Local, checks| {
            session.watch_waits(Activity::Idle, input, local, checks)
        };
        assert_eq!(wait(session, idle, &here, None), None);
        for activity in [Activity::Working, Activity::NeedsApproval] {
            assert_eq!(
                session.watch_waits(activity, idle, &here, None),
                Some(Wait::Busy)
            );
        }
        let leftover = Input {
            leftover: true,
            ..idle
        };
        assert_eq!(wait(session, leftover, &here, None), Some(Wait::Leftover));
        let busy = Input { busy: true, ..idle };
        assert_eq!(wait(session, busy, &here, None), Some(Wait::Busy));
        let unsent = Input {
            unsent: true,
            ..idle
        };
        assert_eq!(wait(session, unsent, &here, None), Some(Wait::Queue));
        let drafting = Input {
            drafting: true,
            ..idle
        };
        assert_eq!(wait(session, drafting, &here, None), Some(Wait::Draft));
        assert_eq!(wait(session, idle, &local(), None), Some(Wait::Unpushed));
        let other = Local {
            branch: "x".to_owned(),
            ..here.clone()
        };
        assert_eq!(wait(session, idle, &other, None), Some(Wait::OtherBranch));
        assert_eq!(wait(session, idle, &here, Some(60)), Some(Wait::Checks));
        assert_eq!(wait(session, idle, &here, Some(LONGEST_CHECKS)), None);
        session.queue.push(Queued {
            id: "q".to_owned(),
            text: "Next".to_owned(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        });
        session.queue.hold();
        assert_eq!(wait(session, idle, &here, None), Some(Wait::Queue));
        session.lose_talk(0);
        assert_eq!(wait(session, idle, &here, None), Some(Wait::Lost));
        let halfway = Input {
            halfway: true,
            ..idle
        };
        assert_eq!(wait(session, halfway, &here, None), Some(Wait::Halfway));
        session.snoozed_until = Some(9);
        assert_eq!(wait(session, idle, &here, None), Some(Wait::Snoozed));
        session.archive(0);
        assert_eq!(wait(session, idle, &here, None), Some(Wait::Archived));
    }

    #[test]
    fn what_waits_to_be_pushed_stays_until_it_is() {
        let mut workspace = Workspace::default();
        let session = session(&mut workspace);
        session.watch.as_mut().unwrap().awaits_push = true;
        session.settle();
        assert_eq!(session.status(Activity::Idle), Status::AwaitsPush);
        session.watch.as_mut().unwrap().news = Some(News::Stuck);
        assert_eq!(session.status(Activity::Idle), Status::Stuck);
        assert_eq!(session.status(Activity::Working), Status::Working);
        assert_eq!(
            session.end_turn(Some(Outcome::Done), false),
            Some(Alert::Done)
        );
        session.archive(0);
        assert_eq!(session.status(Activity::Idle), Status::Idle);
    }

    #[test]
    fn starting_over_leaves_the_watch_to_the_user() {
        let mut workspace = Workspace::default();
        let session = session(&mut workspace);
        let watch = session.watch.as_mut().unwrap();
        watch.auto_push = true;
        let seen = seen("c1", &["test"]);
        watch.begin(&watch.problems(&seen, 9), &seen);
        watch.finish(TurnResult::Committed);
        assert!(watch.problems(&seen, 9).is_empty());
        watch.awaits_push = true;
        watch.rewind();
        assert!(!watch.auto_push && watch.paused);
        assert!(
            !watch.problems(&seen, 9).is_empty(),
            "what solved it may be gone"
        );
        session.settle();
        assert_eq!(session.status(Activity::Idle), Status::Rewound);
        assert_eq!(workspace.attention(|_| Activity::Idle).len(), 1);
        let watch = workspace.sessions[0].watch.as_mut().unwrap();
        watch.resume();
        assert!(!watch.paused && !watch.rewound);
        watch.ended = Some(Ended::Merged);
        watch.rewind();
        assert!(!watch.rewound, "it is over");
    }

    #[test]
    fn a_merged_pull_request_ends_the_watch() {
        let mut workspace = Workspace::default();
        let session = session(&mut workspace);
        let merged = Seen {
            ended: Some(Ended::Merged),
            ..seen("c1", &["test"])
        };
        assert!(!session.watch.as_mut().unwrap().observe(&merged, 5));
        assert!(!session.watch.as_ref().unwrap().is_on());
        assert_eq!(session.status(Activity::Idle), Status::PullEnded);
        assert_eq!(session.merged(None), Some(12));
        session.watch.as_mut().unwrap().ended = None;
        assert_eq!(session.merged(Some(13)), None, "the watched one is open");
        session.watch.as_mut().unwrap().ended = Some(Ended::Merged);
        session.keep_after(12);
        assert_eq!(session.merged(None), None);
        assert_eq!(session.merged(Some(13)), Some(13), "that is another one");
        session.keep_after(13);
        assert_eq!(session.merged(Some(13)), None);
        assert_eq!(session.merged(None), None, "nor about the first again");
        session.settle();
        assert_eq!(session.status(Activity::Idle), Status::Idle);
    }

    #[test]
    fn sessions_take_turns() {
        let mut rounds = Rounds::default();
        assert_eq!(rounds.next(&["a", "b"], 100).as_deref(), Some("a"));
        rounds.heard("a", Heard::Answer, 100);
        assert_eq!(rounds.next(&["a", "b"], 110).as_deref(), Some("b"));
        rounds.heard("b", Heard::Failure, 110);
        assert_eq!(rounds.next(&["a", "b"], 120), None);
        for now in (130..220).step_by(10) {
            assert_eq!(rounds.next(&["a", "b"], now), None, "at {now}");
        }
        assert_eq!(rounds.next(&["a", "b"], 220).as_deref(), Some("a"));
        assert_eq!(rounds.next(&["b"], 230), None, "it failed");
        rounds.hurry("b");
        assert_eq!(rounds.next(&["b"], 240).as_deref(), Some("b"));
    }

    #[test]
    fn nothing_is_asked_right_after_sleep_or_too_much() {
        let mut rounds = Rounds::default();
        rounds.next(&["a"], 100);
        rounds.heard("a", Heard::Answer, 100);
        assert_eq!(rounds.next(&["a"], 9000), None, "the Mac just woke");
        assert_eq!(rounds.next(&["a"], 9000 + WAKING).as_deref(), Some("a"));
        rounds.heard("a", Heard::Limit, 9020);
        assert_eq!(rounds.next(&["b"], 9030), None, "the limit is everyone's");
    }

    #[test]
    fn failures_make_looks_rare_but_not_endlessly() {
        let mut rounds = Rounds::default();
        for _ in 0..40 {
            rounds.heard("a", Heard::Failure, 0);
        }
        assert_eq!(rounds.sessions["a"].next, LONGEST_INTERVAL);
    }
}
