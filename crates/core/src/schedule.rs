// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Agents and bots that begin to work by themselves: at which times, what came of it, and when to stop. Times
//! are those of the clock on the wall, wherever the Mac is; what decides about them is given the
//! time and how far local time is ahead of UTC.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};

use crate::agent::AgentId;
use crate::errand;
use crate::id::new_id;
use crate::limit::{Limit, Stage, can_go_on_at};
use crate::timeline::Item;
use crate::trigger::{HOUR, MINUTE, Trigger};
use crate::watch::Watch;
use crate::workspace::{Activity, Bot, Mode, Place, Session, Status, Worker, Workspace};

/// Minutes of a day.
pub const DAY_MINUTES: u32 = 24 * 60;
/// Runs that are remembered.
const MOST_RUNS: usize = 20;
/// Failures in a row after which a schedule is turned off, if the first is [`FAILING`] ago.
const MOST_FAILURES: u32 = 3;
/// Seconds. The network or an agent's servers may be gone for some of them.
const FAILING: i64 = 6 * HOUR;
/// Seconds after its time from which on it is told which time a run was for.
const LATE: i64 = 10 * MINUTE;
/// Worktrees of its sessions with which a schedule begins no more, unless some of them can go.
pub const MOST_WORKTREES: usize = 30;
/// The clock may go back this far without anything running twice.
const SET_BACK: i64 = HOUR;

/// The bot of a schedule, by its folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "folder", rename_all = "camelCase")]
pub enum BotRef {
    /// One of the user's own.
    Own(String),
    /// One of the schedule's project.
    Project(String),
}

impl BotRef {
    pub fn folder(&self) -> &str {
        match self {
            Self::Own(folder) | Self::Project(folder) => folder,
        }
    }
}

/// Where the sessions of a schedule work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunPlace {
    /// Each in a worktree of its own.
    #[default]
    Worktree,
    /// All in the project's own folder, one at a time.
    Folder,
}

/// Why a run began.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Cause {
    Time,
    /// The user began it.
    Hand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    Running,
    Done,
    Failed,
    /// By the user.
    Stopped,
    /// The app ended meanwhile.
    Interrupted,
    /// At the usage limit, and it does not go on by itself.
    Limited,
}

/// Why a time passed without a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// The run before still went on.
    Running,
    /// The run before waited for the user.
    Waiting,
    /// The user went on in the last session.
    InUse,
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Done,
    Failed,
    Stopped,
    Interrupted,
    Limited,
}

/// Times that passed because of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub why: Why,
    pub times: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    /// Seconds since 1970.
    pub at: i64,
    /// The time that it was for, unless the user began it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<i64>,
    pub cause: Cause,
    pub state: RunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// By reason, the first one first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skipped>,
}

impl Run {
    /// The time that it was for, if it began long after that.
    pub fn late_for(&self) -> Option<i64> {
        self.due.filter(|due| self.at - due >= LATE)
    }
}

/// Leaves out those of a later version, which are only history.
fn known_runs<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<Run>, D::Error> {
    let runs = Vec::<serde_json::Value>::deserialize(input)?;
    let known = runs.into_iter();
    Ok(known
        .filter_map(|run| serde_json::from_value(run).ok())
        .collect())
}

/// What the user decides about a schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Who works; without one it is the agent alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<BotRef>,
    pub project: String,
    pub instruction: String,
    pub place: RunPlace,
    pub trigger: Trigger,
    pub agent: AgentId,
    /// `None` is the agent's default.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Mode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    #[serde(flatten)]
    pub plan: Plan,
    pub on: bool,
    /// What `Trigger::Every` counts from, in seconds since 1970.
    pub start: i64,
    /// The times until here were looked at, in seconds since 1970.
    pub checked_through: i64,
    /// A time has come, and nothing was begun for it yet. Several count as one.
    pub owed: bool,
    /// The last of those times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<i64>,
    /// In a row.
    pub failures: u32,
    /// When the first of them ended, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failing_since: Option<i64>,
    /// The user was told that something is in its way.
    pub told: bool,
    /// Newest first.
    #[serde(deserialize_with = "known_runs")]
    pub runs: Vec<Run>,
}

impl Schedule {
    pub fn new(plan: Plan, now: i64) -> Self {
        Self {
            id: new_id(),
            plan,
            on: true,
            start: now,
            checked_through: now,
            owed: false,
            due: None,
            failures: 0,
            failing_since: None,
            told: false,
            runs: Vec::new(),
        }
    }

    /// It was turned off because it kept failing.
    pub fn gave_up(&self) -> bool {
        !self.on && self.failures >= MOST_FAILURES
    }

    /// It was for one moment only, which is over.
    pub fn has_passed(&self, now: i64) -> bool {
        matches!(self.plan.trigger, Trigger::Once { at } if at <= now)
    }

    /// It was for one moment only, and what was to be done then is done.
    pub fn is_over(&self) -> bool {
        let last = self.runs.iter().find(|run| run.cause == Cause::Time);
        self.on
            && !self.owed
            && self.running().is_none()
            && self.has_passed(self.checked_through)
            && last.is_some_and(|run| run.state == RunState::Done)
    }

    /// Times that passed while it was off do not count, nor does what failed before. One without a
    /// time to come stays off.
    pub fn turn(&mut self, on: bool, now: i64) {
        if on == self.on || (on && self.has_passed(now)) {
            return;
        }
        if on {
            self.begin_anew(now);
        }
        self.forget_failures();
        self.on = on;
    }

    /// Takes in what the user changed. With another trigger or project it begins anew; a run that
    /// goes on is as it was. One whose only time is over is off until it gets another.
    pub fn change(&mut self, plan: Plan, now: i64) {
        let was_over = self.has_passed(now);
        let is_once = matches!(plan.trigger, Trigger::Once { .. });
        if plan.trigger != self.plan.trigger || (plan.project != self.plan.project && !is_once) {
            self.begin_anew(now);
        }
        self.forget_failures();
        self.plan = plan;
        if !self.has_passed(now) {
            self.on |= was_over;
        } else if !self.owed && !self.is_running_for_its_time() {
            self.on = false;
        }
    }

    fn is_running_for_its_time(&self) -> bool {
        self.running().is_some_and(|run| run.cause == Cause::Time)
    }

    fn begin_anew(&mut self, now: i64) {
        self.start = now;
        self.checked_through = now;
        self.owed = false;
        self.due = None;
    }

    fn forget_failures(&mut self) {
        self.failures = 0;
        self.failing_since = None;
    }

    /// Notes whether a time has come. Returns whether there is something to save.
    pub fn look(&mut self, now: i64, offset_at: impl Fn(i64) -> i64) -> bool {
        if !self.on {
            return false;
        }
        if self.checked_through - now > SET_BACK {
            self.checked_through = now;
            return true;
        }
        let last = (self.plan.trigger).last(self.checked_through, now, self.start, offset_at);
        if last.is_some() {
            self.owed = true;
            self.due = last;
            self.checked_through = now;
        }
        last.is_some()
    }

    /// When it runs next by the clock.
    pub fn next(&self, now: i64, offset_at: impl Fn(i64) -> i64) -> Option<i64> {
        let from = self.checked_through.max(now);
        self.on
            .then(|| self.plan.trigger.next(from, self.start, offset_at))
            .flatten()
    }

    pub fn running(&self) -> Option<&Run> {
        self.runs.iter().find(|run| run.state == RunState::Running)
    }

    pub fn begin(&mut self, cause: Cause, session: &str, now: i64) {
        let is_its_time = cause == Cause::Time;
        if is_its_time {
            self.owed = false;
        }
        let run = Run {
            at: now,
            due: self.due.take_if(|_| is_its_time),
            cause,
            state: RunState::Running,
            session: Some(session.to_owned()),
            skipped: Vec::new(),
        };
        self.runs.insert(0, run);
        self.runs.truncate(MOST_RUNS);
    }

    /// The run in `session` did not begin after all.
    pub fn take_back(&mut self, cause: Cause, session: &str) {
        let is_it = |run: &mut Run| run.session.as_deref() == Some(session);
        let due = self.runs.extract_if(.., is_it).find_map(|run| run.due);
        self.owed |= cause == Cause::Time;
        // Another time may have come meanwhile.
        self.due = self.due.or(due);
    }

    /// The time passes without a run, because of the last one. There is no other to come for one
    /// that is for one moment only, so that waits. Returns whether the time passed.
    pub fn skip(&mut self, why: Why) -> bool {
        if matches!(self.plan.trigger, Trigger::Once { .. }) {
            return false;
        }
        self.owed = false;
        self.due = None;
        if let Some(run) = self.runs.first_mut() {
            if let Some(skipped) = run.skipped.iter_mut().find(|skipped| skipped.why == why) {
                skipped.times = skipped.times.saturating_add(1);
            } else {
                run.skipped.push(Skipped { why, times: 1 });
            }
        }
        true
    }

    fn end_with_app(&mut self, is_limited: bool) {
        let is_its_time = self.is_running_for_its_time();
        let running = |run: &&mut Run| run.state == RunState::Running;
        if let Some(run) = self.runs.iter_mut().find(running) {
            run.state = if is_limited {
                RunState::Limited
            } else {
                RunState::Interrupted
            };
        }
        if is_its_time && self.has_passed(self.checked_through) && !self.owed {
            self.on = false;
        }
    }

    /// The run in `session` ended. Returns whether the schedule was turned off because of it.
    pub fn finish(&mut self, session: &str, ending: Ending, now: i64) -> bool {
        let Some(run) = self
            .runs
            .iter_mut()
            .find(|run| run.state == RunState::Running && run.session.as_deref() == Some(session))
        else {
            return false;
        };
        run.state = match ending {
            Ending::Done => RunState::Done,
            Ending::Failed => RunState::Failed,
            Ending::Stopped => RunState::Stopped,
            Ending::Interrupted => RunState::Interrupted,
            Ending::Limited => RunState::Limited,
        };
        let is_by_hand = run.cause == Cause::Hand;
        if !is_by_hand && ending != Ending::Done && !self.owed && self.has_passed(now) {
            self.on = false;
        }
        match ending {
            Ending::Done => self.forget_failures(),
            // The user sees what comes of what they begin.
            Ending::Failed if !is_by_hand => {
                self.failures = self.failures.saturating_add(1);
                self.failing_since.get_or_insert(now);
            }
            Ending::Failed | Ending::Stopped | Ending::Interrupted | Ending::Limited => {}
        }
        let is_long = self
            .failing_since
            .is_some_and(|since| now - since >= FAILING);
        let gives_up = self.on && self.failures >= MOST_FAILURES && is_long;
        if gives_up {
            self.on = false;
            self.owed = false;
            self.due = None;
        }
        gives_up
    }
}

/// The usage limit that an agent reached last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    /// When that was, in seconds since 1970.
    pub since: i64,
    /// Seconds since 1970, as the agent said last.
    pub resets_at: i64,
}

/// All schedules, in the order they were made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedules {
    /// The time zone that times were last looked at in, by its name.
    pub zone: String,
    pub all: Vec<Schedule>,
    /// Agents that reached their limit, whichever session it was in. Nothing begins by the clock
    /// with them before the reset.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub held: HashMap<AgentId, Held>,
}

impl Schedules {
    pub fn get(&self, id: &str) -> Option<&Schedule> {
        self.all.iter().find(|schedule| schedule.id == id)
    }

    /// Undoes what was not saved: the schedule is as `before`, or there is none.
    pub fn put_back(&mut self, id: &str, before: Option<Schedule>) {
        match (self.get_mut(id), before) {
            (Some(schedule), Some(before)) => *schedule = before,
            (_, None) => self.all.retain(|schedule| schedule.id != id),
            (None, Some(_)) => {}
        }
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Schedule> {
        self.all.iter_mut().find(|schedule| schedule.id == id)
    }

    /// Runs do not go on after the app has ended, and are not begun again. One that waited at a
    /// limit, as `limit` has it for its session, ends there: whether the session goes on is up to
    /// the user, and the next run does not wait for that. Returns whether there was a run.
    pub fn restore(&mut self, limit: impl Fn(&str) -> Option<Limit>) -> bool {
        let mut ran = false;
        for schedule in &mut self.all {
            while let Some(session) = schedule.running().map(|run| run.session.clone()) {
                let known = session.as_deref().and_then(&limit);
                let is_limited = known.is_some_and(|limit| limit.stage != Stage::Resuming);
                schedule.end_with_app(is_limited);
                ran = true;
            }
        }
        ran
    }

    /// `agent` reached its limit. What it says last counts, also if the reset is earlier than was
    /// known.
    pub fn hold(&mut self, agent: &AgentId, resets_at: i64, now: i64) {
        let held = Held {
            since: now,
            resets_at,
        };
        self.held.insert(agent.clone(), held);
    }

    /// `agent` did what it was asked at `asked`, so no limit from before holds. Returns whether
    /// there was one.
    pub fn release(&mut self, agent: &AgentId, asked: i64) -> bool {
        let is_before = self.held.get(agent).is_some_and(|held| held.since < asked);
        is_before && self.held.remove(agent).is_some()
    }

    /// When the limit is reset that keeps `agent` from beginning by the clock.
    pub fn held_until(&self, agent: &AgentId, now: i64) -> Option<i64> {
        let resets_at = self.held.get(agent)?.resets_at;
        (now < can_go_on_at(resets_at)).then_some(resets_at)
    }

    /// The Mac is in another time zone. What passed in the old one is noted by `old`, and from now
    /// on the clock of the new one counts, so no time comes twice.
    pub fn move_to(&mut self, zone: &str, now: i64, old: impl Fn(i64) -> i64) {
        if self.zone == zone {
            return;
        }
        if !self.zone.is_empty() {
            for schedule in &mut self.all {
                schedule.look(now, &old);
                schedule.checked_through = now;
            }
        }
        zone.clone_into(&mut self.zone);
    }

    /// The schedule that `session` was begun by and still runs for.
    pub fn of_session(&mut self, session: &str) -> Option<&mut Schedule> {
        self.all.iter_mut().find(|schedule| {
            let run = schedule.running();
            run.is_some_and(|run| run.session.as_deref() == Some(session))
        })
    }

    /// Removes those that `goes` says. Returns how many.
    pub fn remove(&mut self, goes: impl Fn(&Schedule) -> bool) -> usize {
        let before = self.all.len();
        self.all.retain(|schedule| !goes(schedule));
        before - self.all.len()
    }
}

/// What a run gets to work with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beginning {
    pub worker: Option<Worker>,
    pub title: String,
}

impl Beginning {
    pub fn alone(title: String) -> Self {
        Self {
            worker: None,
            title,
        }
    }

    pub fn own(folder: &str, title: String) -> Self {
        Self {
            worker: Some(Worker::Bot(folder.to_owned())),
            title,
        }
    }

    pub fn project(bot: Bot, title: String) -> Self {
        Self {
            worker: Some(Worker::ProjectBot(bot)),
            title,
        }
    }
}

/// Whether a conversation is only what a schedule asked for and what came of it: the user said
/// nothing in it, and the agent knows what its bots found.
pub fn is_only_a_run(items: &[Item]) -> bool {
    !items.is_empty()
        && items.iter().all(|item| match item {
            Item::User { .. } | Item::Unreadable { .. } => false,
            Item::Errand(errand) => !errand.is_owed && errand.state != errand::State::Running,
            Item::App { .. }
            | Item::Assistant { .. }
            | Item::Tool(_)
            | Item::Notice(_)
            | Item::TurnEnd { .. } => true,
        })
}

impl Session {
    /// Whether nothing is left to do or to answer in it. It may still be new to the user.
    pub(crate) fn is_at_an_end(&self, activity: Activity) -> bool {
        activity == Activity::Idle
            && !self.cut_off
            && !self.operation_failed
            && !self.adds_to_message()
            && self.queue.is_empty()
            && self.halfway.is_none()
            && self.limit.is_none()
            && !self.watch.as_ref().is_some_and(Watch::is_on)
    }
}

impl Workspace {
    /// The sessions that a schedule began, with a worktree or without.
    pub fn begun_by(&self, schedule: &str) -> impl Iterator<Item = &Session> {
        let sessions = self.sessions.iter();
        sessions.filter(move |session| session.schedule.as_deref() == Some(schedule))
    }

    /// Whether a session of a schedule may be deleted with the others as far as it itself tells:
    /// the user has seen what came of it, which may be said nowhere else, and is done with it.
    pub fn can_be_tidied(&self, session: &Session, activity: Activity) -> bool {
        session.unseen.is_none() && session.is_at_an_end(activity)
    }

    /// Whether a session of a schedule may be archived when a later run begins, as far as it itself
    /// tells. Its conversation and its worktree have to be looked at too.
    pub fn can_be_put_away(&self, session: &Session, activity: Activity) -> bool {
        self.can_be_tidied(session, activity)
            && session.can_be_archived(activity)
            && session.status(activity) == Status::Idle
            && !session.unarchived
    }

    /// Adds a session for a run of `schedule`, where the user wants it. What is selected stays, and
    /// so does a session that the user has prepared. Returns its ID.
    pub fn add_scheduled(
        &mut self,
        schedule: &Schedule,
        beginning: Beginning,
        now: i64,
    ) -> Option<String> {
        let plan = &schedule.plan;
        self.project(&plan.project)?;
        let (bot, project_bot) = match beginning.worker {
            Some(Worker::Bot(folder)) => (Some(folder), None),
            Some(Worker::ProjectBot(bot)) => (None, Some(bot)),
            None => (None, None),
        };
        let session = Session {
            title: beginning.title,
            bot,
            project_bot,
            model: plan.model.clone(),
            effort: plan.effort.clone(),
            mode: plan.mode,
            place: match plan.place {
                RunPlace::Worktree => Place::NewWorktree,
                RunPlace::Folder => Place::Folder,
            },
            schedule: Some(schedule.id.clone()),
            ..Session::new(&plan.project, &plan.agent, now)
        };
        let id = session.id.clone();
        self.sessions.insert(0, session);
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::clearing::Cleared;
    use crate::errand::{Errand, Helper, State};
    use crate::timeline::Reason;
    use crate::trigger::{DAY, Flaw};
    use crate::workspace::{Look, Outcome, Worktree};

    /// Monday, 2027-03-01 00:00 UTC.
    const MONDAY: i64 = 20_878 * DAY;
    fn tokyo(_: i64) -> i64 {
        9 * HOUR
    }

    fn utc(_: i64) -> i64 {
        0
    }

    fn at(hour: u32, minute: u32) -> u32 {
        hour * 60 + minute
    }

    fn new_york(_: i64) -> i64 {
        -5 * HOUR
    }

    fn days(at: u32) -> Trigger {
        Trigger::Days {
            days: (0..7).collect(),
            at,
        }
    }

    fn schedule(trigger: Trigger, now: i64) -> Schedule {
        let plan = Plan {
            bot: Some(BotRef::Own("review".into())),
            project: "p".into(),
            instruction: "Look".into(),
            place: RunPlace::Worktree,
            trigger,
            agent: AgentId::ClaudeCode,
            model: None,
            effort: None,
            mode: Mode::Auto,
        };
        Schedule::new(plan, now)
    }

    fn daily(now: i64) -> Schedule {
        schedule(days(at(9, 0)), now)
    }

    #[test]
    fn what_was_missed_counts_once() {
        let mut schedule = daily(MONDAY);
        let nine = MONDAY + 9 * HOUR;
        assert!(!schedule.look(nine - 1, utc));
        assert!(schedule.look(nine + 5 * DAY, utc), "the Mac slept");
        assert_eq!((schedule.owed, schedule.due), (true, Some(nine + 5 * DAY)));
        schedule.begin(Cause::Time, "s", nine + 5 * DAY);
        assert_eq!((schedule.owed, schedule.due), (false, None));
        assert!(!schedule.look(nine + 5 * DAY + 60, utc));
        let next = schedule.next(nine + 5 * DAY + 60, utc);
        assert_eq!(next, Some(nine + 6 * DAY));
    }

    #[test]
    fn what_passed_while_it_was_off_does_not_count() {
        let mut schedule = daily(MONDAY);
        schedule.turn(false, MONDAY);
        assert!(!schedule.look(MONDAY + 3 * DAY, utc));
        assert_eq!(schedule.next(MONDAY, utc), None);
        schedule.turn(true, MONDAY + 3 * DAY);
        assert!(!schedule.look(MONDAY + 3 * DAY + HOUR, utc));
        assert!(schedule.look(MONDAY + 3 * DAY + 9 * HOUR, utc));
    }

    #[test]
    fn another_time_begins_anew_and_other_changes_do_not() {
        let mut schedule = daily(MONDAY);
        let now = MONDAY + 10 * HOUR;
        schedule.look(now, utc);
        let mut plan = schedule.plan.clone();
        plan.instruction = "Look again".into();
        schedule.change(plan.clone(), now);
        assert!(schedule.owed, "it is still to be done");
        plan.trigger = days(at(8, 0));
        schedule.change(plan, now);
        assert!(!schedule.owed);
        assert!(!schedule.look(now + 60, utc), "eight has passed today");
    }

    #[test]
    fn a_clock_that_is_set_back_runs_nothing_twice() {
        let mut schedule = daily(MONDAY);
        let nine = MONDAY + 9 * HOUR;
        assert!(schedule.look(nine + 60, utc));
        schedule.begin(Cause::Time, "s", nine + 60);
        assert!(!schedule.look(nine - 60, utc));
        assert!(!schedule.look(nine + 30, utc));
        assert_eq!(schedule.next(nine - 60, utc), Some(nine + DAY));
    }

    #[test]
    fn a_clock_that_was_far_ahead_does_not_stop_it() {
        let mut schedule = daily(MONDAY + 900 * DAY);
        assert!(schedule.look(MONDAY, utc), "it is to be saved");
        assert!(!schedule.owed);
        assert!(schedule.look(MONDAY + 9 * HOUR, utc));
    }

    #[test]
    fn another_time_zone_brings_no_time_twice() {
        let nine_in_new_york = MONDAY + 14 * HOUR;
        let mut schedules = Schedules {
            all: vec![daily(MONDAY)],
            ..Schedules::default()
        };
        schedules.move_to("America/New_York", MONDAY, utc);
        assert!(schedules.all[0].look(nine_in_new_york, new_york));
        schedules.all[0].begin(Cause::Time, "s", nine_in_new_york);
        // Nine in Tokyo, 24:00 UTC, passed on the plane.
        let landed = nine_in_new_york + 14 * HOUR;
        schedules.move_to("Asia/Tokyo", landed, new_york);
        let schedule = &mut schedules.all[0];
        assert!(!schedule.owed);
        assert!(!schedule.look(landed + 60, tokyo));
        assert_eq!(schedule.next(landed, tokyo), Some(MONDAY + 2 * DAY));
        // What was missed before the flight is owed once.
        schedules.move_to("America/New_York", landed + 3 * DAY, tokyo);
        assert!(schedules.all[0].owed);
    }

    #[test]
    fn a_run_says_which_time_it_was_for_if_it_began_late() {
        let nine = MONDAY + 9 * HOUR;
        for (began, late_for) in [(LATE - 1, None), (LATE, Some(nine)), (DAY - 1, Some(nine))] {
            let mut schedule = daily(MONDAY);
            assert!(schedule.look(nine + began, utc));
            schedule.begin(Cause::Hand, "hand", nine + began);
            assert_eq!(schedule.runs[0].due, None, "the user wanted it now");
            schedule.finish("hand", Ending::Done, nine + began);
            schedule.begin(Cause::Time, "s", nine + began);
            assert_eq!(schedule.runs[0].late_for(), late_for, "{began}");
            schedule.take_back(Cause::Time, "s");
            assert_eq!((schedule.owed, schedule.due), (true, Some(nine)));
            assert_eq!(schedule.runs.len(), 1);
        }
    }

    #[test]
    fn times_that_pass_belong_to_the_run_that_was_in_the_way() {
        let mut schedule = daily(MONDAY);
        schedule.begin(Cause::Time, "s", 1);
        for count in 0..60 {
            schedule.owed = true;
            assert!(schedule.skip(if count % 3 == 0 {
                Why::Waiting
            } else {
                Why::Running
            }));
            assert!(!schedule.owed);
        }
        let skipped = |why, times| Skipped { why, times };
        assert_eq!(schedule.runs.len(), 1, "it is still known that it runs");
        assert_eq!(
            schedule.runs[0].skipped,
            [skipped(Why::Waiting, 20), skipped(Why::Running, 40)]
        );
        schedule.finish("s", Ending::Done, 2);
        schedule.begin(Cause::Time, "t", 3);
        assert_eq!(schedule.runs[0].skipped, []);
        let saved = serde_json::to_value(&schedule).unwrap();
        assert_eq!(serde_json::from_value::<Schedule>(saved).unwrap(), schedule);
    }

    fn once(at: i64) -> Schedule {
        schedule(Trigger::Once { at }, MONDAY)
    }

    #[test]
    fn one_for_a_single_moment_is_over_once_that_is_done() {
        let nine = MONDAY + 9 * HOUR;
        let mut schedule = once(nine);
        assert!(!schedule.look(nine - 1, utc) && !schedule.is_over());
        // The Mac slept.
        assert!(schedule.look(nine + DAY, utc) && !schedule.is_over());
        schedule.begin(Cause::Time, "s", nine + DAY);
        assert!(!schedule.is_over());
        assert_eq!(schedule.next(nine + DAY, utc), None);
        schedule.finish("s", Ending::Done, nine + 2 * DAY);
        assert!(schedule.is_over());
        let mut plan = schedule.plan.clone();
        plan.instruction = "Look again".into();
        schedule.change(plan.clone(), nine + 2 * DAY);
        assert!(!schedule.is_over() && !schedule.on, "the user keeps it");
        plan.trigger = Trigger::Once { at: nine + 3 * DAY };
        schedule.change(plan, nine + 2 * DAY);
        assert!(schedule.on && !schedule.is_over());
        assert!(schedule.look(nine + 3 * DAY, utc));
    }

    #[test]
    fn one_for_a_single_moment_stays_and_is_off_if_that_was_not_done() {
        let nine = MONDAY + 9 * HOUR;
        for ending in [Ending::Failed, Ending::Stopped, Ending::Limited] {
            let mut schedule = once(nine);
            schedule.look(nine, utc);
            schedule.begin(Cause::Time, "s", nine);
            assert!(!schedule.finish("s", ending, nine + 1));
            assert!(!schedule.on && !schedule.is_over(), "{ending:?}");
            schedule.turn(true, nine + 2);
            assert!(!schedule.on, "no time is to come");
        }
        let mut schedule = once(nine);
        schedule.look(nine, utc);
        schedule.begin(Cause::Time, "s", nine);
        let mut schedules = Schedules {
            all: vec![schedule],
            ..Schedules::default()
        };
        assert!(schedules.restore(|_| None));
        assert!(!schedules.all[0].on && !schedules.all[0].is_over());
    }

    #[test]
    fn a_moment_is_not_used_up_by_what_the_user_begins() {
        let nine = MONDAY + 9 * HOUR;
        let mut schedule = once(nine);
        schedule.begin(Cause::Hand, "s", MONDAY);
        assert!(schedule.look(nine, utc));
        assert!(!schedule.skip(Why::Running), "there is no other");
        schedule.finish("s", Ending::Failed, nine + 1);
        assert!(schedule.on && schedule.owed);
        schedule.begin(Cause::Hand, "t", nine + 2);
        schedule.finish("t", Ending::Done, nine + 3);
        assert!(!schedule.is_over(), "that was not it");
        schedule.turn(false, nine + 4);
        assert!(!schedule.look(nine + 5, utc));
        assert!(!schedule.is_over(), "the user turned it off");
    }

    #[test]
    fn another_moment_that_is_chosen_during_the_run_still_comes() {
        let nine = MONDAY + 9 * HOUR;
        let mut schedule = once(nine);
        schedule.look(nine, utc);
        schedule.begin(Cause::Time, "s", nine);
        let mut plan = schedule.plan.clone();
        plan.trigger = Trigger::Once { at: nine + DAY };
        schedule.change(plan, nine + 1);
        schedule.finish("s", Ending::Failed, nine + 2);
        assert!(schedule.on && schedule.look(nine + DAY, utc));
    }

    #[test]
    fn a_moment_that_passes_while_it_is_off_is_gone() {
        let mut schedule = once(MONDAY + HOUR);
        schedule.turn(false, MONDAY);
        assert!(!schedule.look(MONDAY + DAY, utc));
        schedule.turn(true, MONDAY + DAY);
        assert!(!schedule.on);
        let mut plan = schedule.plan.clone();
        plan.instruction = "Look again".into();
        schedule.change(plan, MONDAY + DAY);
        assert!(!schedule.on);
    }

    #[test]
    fn what_keeps_failing_is_turned_off() {
        let mut schedule = daily(MONDAY);
        let run = |schedule: &mut Schedule, cause, ending, now| {
            schedule.begin(cause, "s", now);
            schedule.finish("s", ending, now)
        };
        for (hour, ending) in [
            Ending::Failed,
            Ending::Failed,
            Ending::Done,
            Ending::Failed,
            Ending::Stopped,
            Ending::Interrupted,
            Ending::Limited,
            Ending::Failed,
        ]
        .into_iter()
        .enumerate()
        {
            let now = i64::try_from(hour).unwrap() * FAILING;
            assert!(!run(&mut schedule, Cause::Time, ending, now), "{ending:?}");
        }
        let now = 8 * FAILING;
        assert!(!run(&mut schedule, Cause::Hand, Ending::Failed, now));
        schedule.owed = true;
        assert!(run(&mut schedule, Cause::Time, Ending::Failed, now));
        assert!(!schedule.on && schedule.gave_up() && !schedule.owed);
        assert!(!schedule.finish("s", Ending::Failed, now), "it has ended");
        schedule.turn(true, now);
        assert!(!schedule.gave_up());
        assert_eq!((schedule.failures, schedule.failing_since), (0, None));
    }

    #[test]
    fn a_few_hours_of_failures_turn_nothing_off() {
        let failing = |apart: i64| {
            let mut schedule = daily(MONDAY);
            let fails = |count: &i64| {
                let now = MONDAY + count * apart;
                schedule.begin(Cause::Time, "s", now);
                schedule.finish("s", Ending::Failed, now)
            };
            (0..100).find(fails).unwrap() + 1
        };
        assert_eq!(failing(30 * MINUTE), 13);
        assert_eq!(failing(HOUR), 7);
        assert_eq!(failing(3 * HOUR), 3);
        assert_eq!(failing(DAY), 3, "never fewer");

        let mut schedule = daily(MONDAY);
        for count in 0..5 {
            schedule.begin(Cause::Time, "s", MONDAY);
            assert!(!schedule.finish("s", Ending::Failed, MONDAY + count));
        }
        schedule.turn(false, MONDAY);
        assert!(!schedule.gave_up(), "it was the user");
    }

    #[test]
    fn a_few_runs_are_remembered() {
        let mut schedule = daily(MONDAY);
        for time in 0..50 {
            schedule.begin(Cause::Hand, "s", time);
            schedule.finish("s", Ending::Done, 1);
        }
        assert_eq!(schedule.runs.len(), MOST_RUNS);
        assert_eq!(schedule.runs[0].at, 49);
    }

    #[test]
    fn a_run_cut_off_by_the_end_of_the_app_is_not_begun_again() {
        let mut schedule = daily(MONDAY);
        schedule.look(MONDAY + 10 * HOUR, utc);
        schedule.begin(Cause::Time, "s", MONDAY + 10 * HOUR);
        let schedules = Schedules {
            zone: "UTC".into(),
            all: vec![schedule],
            ..Schedules::default()
        };
        let saved = serde_json::to_string(&schedules).unwrap();
        let mut read: Schedules = serde_json::from_str(&saved).unwrap();
        assert_eq!(read, schedules);
        assert!(read.restore(|_| None));
        assert!(!read.restore(|_| None), "once");
        let schedule = &mut read.all[0];
        assert_eq!(schedule.runs[0].state, RunState::Interrupted);
        assert_eq!(schedule.failures, 0);
        assert!(!schedule.look(MONDAY + 11 * HOUR, utc) && !schedule.owed);
    }

    #[test]
    fn a_run_at_the_limit_ends_with_the_app_without_a_failure() {
        let limit = |stage| Limit {
            resets_at: MONDAY,
            stage,
            refused: 0,
            for_watch: false,
            frees_queue: false,
        };
        for (stage, state) in [
            (Stage::Booked { at: MONDAY }, RunState::Limited),
            (Stage::Asks, RunState::Limited),
            (Stage::Resuming, RunState::Interrupted),
        ] {
            let mut schedule = daily(MONDAY);
            schedule.begin(Cause::Time, "s", MONDAY);
            let mut schedules = Schedules {
                all: vec![schedule],
                ..Schedules::default()
            };
            assert!(schedules.restore(|_| Some(limit(stage))));
            let schedule = &mut schedules.all[0];
            assert_eq!(schedule.runs[0].state, state, "{stage:?}");
            assert!(!schedule.finish("s", Ending::Done, 1), "it counts once");
            assert_eq!((schedule.failures, schedule.runs.len()), (0, 1));
        }
    }

    #[test]
    fn an_agent_is_held_until_the_reset_it_told_last() {
        let (claude, other) = (AgentId::ClaudeCode, AgentId::Antigravity);
        let mut schedules = Schedules::default();
        schedules.hold(&claude, 1000, 10);
        assert_eq!(schedules.held_until(&claude, 1000), Some(1000));
        assert_eq!(schedules.held_until(&other, 20), None);
        assert_eq!(schedules.held_until(&claude, can_go_on_at(1000)), None);
        schedules.hold(&claude, 500, 20);
        assert_eq!(schedules.held_until(&claude, 900), None, "it is earlier");
        schedules.hold(&claude, 2000, 30);
        let saved = serde_json::to_string(&schedules).unwrap();
        let mut read: Schedules = serde_json::from_str(&saved).unwrap();
        assert_eq!(read.held_until(&claude, 900), Some(2000));
        assert!(!read.release(&claude, 30), "it was asked before");
        assert!(read.release(&claude, 31));
        assert_eq!(read.held_until(&claude, 900), None);
    }

    #[test]
    fn what_a_later_version_saved_is_kept_but_does_not_run() {
        let mut schedules = Schedules {
            zone: "UTC".into(),
            all: vec![daily(MONDAY), daily(MONDAY)],
            ..Schedules::default()
        };
        schedules.all[1].begin(Cause::Time, "s", MONDAY);
        let mut saved = serde_json::to_value(&schedules).unwrap();
        let trigger = serde_json::json!({"type": "later", "of": {"a": [1]}});
        saved["all"][0]["trigger"] = trigger.clone();
        saved["all"][1]["runs"][0]["cause"] = serde_json::json!({"type": "later"});
        let mut read: Schedules = serde_json::from_value(saved).unwrap();
        assert!(read.all[1].runs.is_empty(), "only that run is left out");
        let unknown = &mut read.all[0];
        assert_eq!(unknown.plan.trigger.flaw(), Some(Flaw::NoTime));
        assert!(!unknown.look(MONDAY + 9 * DAY, utc) && !unknown.owed);
        assert_eq!(unknown.next(MONDAY, utc), None);
        let again = serde_json::to_value(&read).unwrap();
        assert_eq!(again["all"][0]["trigger"], trigger, "nothing of it is lost");
    }

    #[test]
    fn a_session_is_tidied_only_after_the_user_saw_it() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/shop"));
        let mut schedule = daily(MONDAY);
        schedule.plan.project = project;
        let beginning = Beginning::own("review", "Review".into());
        let id = workspace
            .add_scheduled(&schedule, beginning, MONDAY)
            .unwrap();
        let can = |workspace: &Workspace, activity| {
            workspace.can_be_tidied(workspace.session(&id).unwrap(), activity)
        };
        for outcome in [Outcome::Done, Outcome::Failed] {
            let session = workspace.session_mut(&id).unwrap();
            session.end_turn(Some(outcome), false);
            assert!(!can(&workspace, Activity::Idle), "{outcome:?}, not seen");
            workspace.session_mut(&id).unwrap().settle();
            assert!(can(&workspace, Activity::Idle));
        }
        workspace.session_mut(&id).unwrap().cut_off = true;
        assert!(!can(&workspace, Activity::Idle), "cut off, not seen");
        workspace.session_mut(&id).unwrap().settle();
        assert!(can(&workspace, Activity::Idle));
        for stage in [
            Stage::Reached,
            Stage::Booked { at: 0 },
            Stage::Asks,
            Stage::GaveUp,
        ] {
            workspace.session_mut(&id).unwrap().limit = Some(Limit {
                resets_at: 0,
                stage,
                refused: 0,
                for_watch: false,
                frees_queue: false,
            });
            assert!(!can(&workspace, Activity::Idle), "{stage:?}");
        }
        workspace.session_mut(&id).unwrap().limit = None;
        assert!(!can(&workspace, Activity::Working));
        assert!(!can(&workspace, Activity::NeedsApproval));
    }

    #[test]
    fn a_session_whose_worktree_was_cleared_can_still_be_tidied() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/shop"));
        let mut schedule = daily(MONDAY);
        schedule.plan.project = project;
        let beginning = Beginning::own("review", "Review".into());
        let id = workspace
            .add_scheduled(&schedule, beginning, MONDAY)
            .unwrap();
        workspace.session_mut(&id).unwrap().place = Place::Cleared(Cleared {
            worktree: Worktree {
                root: "/w/fix".into(),
                folder: "/w/fix".into(),
                branch: "fix".into(),
                base: "b".into(),
                base_branch: None,
            },
            branch: "fix".into(),
            head: "b".into(),
            without_branch: true,
            at: MONDAY,
        });
        let [session] = workspace.begun_by(&schedule.id).collect::<Vec<_>>()[..] else {
            panic!("it is still one of the schedule");
        };
        assert!(workspace.can_be_tidied(session, Activity::Idle));
        assert_eq!(workspace.begun_by("another").count(), 0);
    }

    #[test]
    fn a_session_is_put_away_once_after_the_user_saw_it() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/shop"));
        let mut schedule = daily(MONDAY);
        schedule.plan.project = project;
        let beginning = Beginning::own("review", "Review".into());
        let id = workspace
            .add_scheduled(&schedule, beginning, MONDAY)
            .unwrap();
        let can = |workspace: &Workspace| {
            workspace.can_be_put_away(workspace.session(&id).unwrap(), Activity::Idle)
        };
        workspace.session_mut(&id).unwrap().unseen = Some(Outcome::Done);
        assert!(!can(&workspace), "not seen");
        workspace.session_mut(&id).unwrap().settle();
        assert!(can(&workspace));
        workspace.session_mut(&id).unwrap().snoozed_until = Some(MONDAY);
        assert!(!can(&workspace), "snoozed");
        workspace.wake(MONDAY, &[]);
        assert!(!can(&workspace), "back from the snooze, not seen");
        workspace.session_mut(&id).unwrap().settle();
        workspace.session_mut(&id).unwrap().archive(MONDAY);
        assert!(!can(&workspace), "it is there already");
        workspace.session_mut(&id).unwrap().bring_back();
        assert!(!can(&workspace), "taken out");
        let saved = serde_json::to_string(&workspace).unwrap();
        workspace = serde_json::from_str(&saved).unwrap();
        assert!(!can(&workspace), "taken out before a restart");
    }

    #[test]
    fn what_the_user_said_or_the_agent_was_not_told_keeps_a_session() {
        let asked = || Item::App {
            text: "Look".into(),
            reason: Reason::Schedule,
        };
        let said = Item::User {
            text: "And this?".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            point: None,
        };
        let errand = |state, is_owed| {
            Item::Errand(Errand {
                id: "e".into(),
                worker: None,
                is_sent: false,
                with: None,
                helper: Some(Helper {
                    bot: BotRef::Own("review".into()),
                    name: "Review".into(),
                    look: Look::default(),
                }),
                state,
                began: 0,
                seconds: 0,
                remembered: 0,
                is_owed,
            })
        };
        let unreadable = Item::Unreadable { json: "{}".into() };
        assert!(is_only_a_run(&[asked()]));
        assert!(is_only_a_run(&[asked(), errand(State::Done, false)]));
        assert!(!is_only_a_run(&[]), "nothing is known of it");
        for item in [
            said,
            unreadable,
            errand(State::Done, true),
            errand(State::Running, false),
        ] {
            assert!(!is_only_a_run(&[asked(), item.clone()]), "{item:?}");
        }
    }

    #[test]
    fn a_scheduled_session_leaves_the_users_alone() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/p"));
        let blank = workspace.begin(&project, None, Place::Folder, 0).unwrap();
        workspace.session_mut(&blank).unwrap().mode = Mode::Ask;
        let mut schedule = daily(MONDAY);
        schedule.plan.project.clone_from(&project);
        schedule.plan.mode = Mode::Full;
        schedule.plan.model = Some("m".into());
        let beginning = Beginning::own("review", "Review".into());
        let id = workspace.add_scheduled(&schedule, beginning, 5).unwrap();
        assert_ne!(id, blank);
        assert_eq!(workspace.selected.as_deref(), Some(&*blank));
        let session = workspace.session(&id).unwrap();
        assert_eq!(session.place, Place::NewWorktree);
        assert_eq!(session.bot.as_deref(), Some("review"));
        assert_eq!(session.mode, Mode::Full);
        workspace.session_mut(&blank).unwrap().title = "Mine".into();
        let next = workspace.begin(&project, None, Place::Folder, 9).unwrap();
        let next = workspace.session(&next).unwrap();
        assert_eq!(
            (next.mode, &next.model),
            (Mode::Auto, &None),
            "nothing is taken from another"
        );
    }
}
