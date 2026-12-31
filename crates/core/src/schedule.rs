// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Bots that begin to work by themselves: at which times, what came of it, and when to stop. Times
//! are those of the clock on the wall, wherever the Mac is; what decides about them is given the
//! time and how far local time is ahead of UTC.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};

use crate::agent::AgentId;
use crate::errand;
use crate::id::new_id;
use crate::limit::{Limit, Stage, can_go_on_at};
use crate::timeline::Item;
use crate::watch::Watch;
use crate::workspace::{Activity, Bot, Mode, Place, Session, Status, Worker, Workspace};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// Minutes of a day.
pub const DAY_MINUTES: u32 = 24 * 60;
/// Runs that are remembered.
const MOST_RUNS: usize = 20;
/// Failures in a row after which a schedule is turned off.
const MOST_FAILURES: u32 = 3;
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

/// Times of day are in minutes since midnight, days of the week count from Monday.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Trigger {
    Hourly {
        minute: u32,
    },
    Daily {
        at: u32,
    },
    Weekdays {
        at: u32,
    },
    Weekly {
        day: u32,
        at: u32,
    },
    /// Of a later version, as it was saved.
    #[serde(untagged)]
    Unknown(serde_json::Value),
}

impl Trigger {
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Hourly { minute } => *minute < 60,
            Self::Daily { at } | Self::Weekdays { at } => *at < DAY_MINUTES,
            Self::Weekly { day, at } => *day < 7 && *at < DAY_MINUTES,
            Self::Unknown(_) => false,
        }
    }

    /// The first time after `from`; `None` if it does not go by the clock. A time that the clock
    /// skips is when it goes on, and one that it shows twice is the first of them.
    pub fn next(&self, from: i64, offset_at: impl Fn(i64) -> i64) -> Option<i64> {
        let (at, days) = match self {
            Self::Hourly { minute } => return Some(next_minute(*minute, from, offset_at)),
            Self::Daily { at } => (*at, 0..=6),
            Self::Weekdays { at } => (*at, 0..=4),
            Self::Weekly { day, at } => (*at, i64::from(*day)..=i64::from(*day)),
            Self::Unknown(_) => return None,
        };
        let today = (from + offset_at(from)).div_euclid(DAY);
        // A week, and a day at each end for where the clock is set.
        (today - 1..=today + 8)
            .filter(|day| days.contains(&weekday(*day)))
            .map(|day| instant(day * DAY + i64::from(at) * MINUTE, &offset_at))
            .find(|time| *time > from)
    }
}

/// From Monday. 1970 began on a Thursday.
fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// When the clock on the wall shows `local`, in seconds since 1970.
fn instant(local: i64, offset_at: &impl Fn(i64) -> i64) -> i64 {
    // The clock is not set twice within two days.
    let (before, after) = (offset_at(local - DAY), offset_at(local + DAY));
    let (first, second) = (local - before, local - after);
    if offset_at(first) == before {
        first
    } else if offset_at(second) == after {
        second
    } else {
        change(second, first, offset_at)
    }
}

/// When the clock is set between two times with different offsets.
fn change(mut before: i64, mut after: i64, offset_at: &impl Fn(i64) -> i64) -> i64 {
    let old = offset_at(before);
    while after - before > 1 {
        let middle = before + (after - before) / 2;
        if offset_at(middle) == old {
            before = middle;
        } else {
            after = middle;
        }
    }
    after
}

fn next_minute(minute: u32, from: i64, offset_at: impl Fn(i64) -> i64) -> i64 {
    let wait = |time: i64| {
        let shown = (time + offset_at(time)).rem_euclid(HOUR);
        (i64::from(minute) * MINUTE - shown).rem_euclid(HOUR)
    };
    let next = from + 1 + wait(from + 1);
    if offset_at(next) == offset_at(from) {
        next
    } else {
        // Some clocks are set by half an hour.
        let set = change(from, next, &offset_at);
        set + wait(set)
    }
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
    /// A time passed without one.
    Skipped {
        why: Why,
    },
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    /// Seconds since 1970.
    pub at: i64,
    pub cause: Cause,
    pub state: RunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// How often in a row it was skipped for the same reason.
    pub times: u32,
}

/// Leaves out those of a later version, which are only history. Of one that was skipped without a
/// reason, the run before is taken to have gone on.
fn known_runs<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<Run>, D::Error> {
    let runs = Vec::<serde_json::Value>::deserialize(input)?;
    let known = runs.into_iter().filter_map(|mut run| {
        if run.get("state").is_some_and(|state| state == "skipped") {
            run["state"] = serde_json::to_value(RunState::Skipped { why: Why::Running }).ok()?;
        }
        serde_json::from_value(run).ok()
    });
    Ok(known.collect())
}

/// What the user decides about a schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub bot: BotRef,
    pub project: String,
    pub instruction: String,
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
    /// The times until here were looked at, in seconds since 1970.
    pub checked_through: i64,
    /// A time has come, and nothing was begun for it yet. Several count as one.
    pub owed: bool,
    /// In a row.
    pub failures: u32,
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
            checked_through: now,
            owed: false,
            failures: 0,
            told: false,
            runs: Vec::new(),
        }
    }

    /// It was turned off because it kept failing.
    pub fn gave_up(&self) -> bool {
        !self.on && self.failures >= MOST_FAILURES
    }

    /// Times that passed while it was off do not count.
    pub fn turn(&mut self, on: bool, now: i64) {
        if on && !self.on {
            self.begin_anew(now);
        }
        self.on = on;
    }

    /// Takes in what the user changed. With another trigger or project it begins anew; a run that
    /// goes on is as it was.
    pub fn change(&mut self, plan: Plan, now: i64) {
        if plan.trigger != self.plan.trigger || plan.project != self.plan.project {
            self.begin_anew(now);
        }
        self.failures = 0;
        self.plan = plan;
    }

    fn begin_anew(&mut self, now: i64) {
        self.checked_through = now;
        self.owed = false;
        self.failures = 0;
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
        let next = self.plan.trigger.next(self.checked_through, offset_at);
        let has_come = next.is_some_and(|next| next <= now);
        if has_come {
            self.owed = true;
            self.checked_through = now;
        }
        has_come
    }

    /// When it runs next by the clock.
    pub fn next(&self, now: i64, offset_at: impl Fn(i64) -> i64) -> Option<i64> {
        let from = self.checked_through.max(now);
        self.on
            .then(|| self.plan.trigger.next(from, offset_at))
            .flatten()
    }

    pub fn running(&self) -> Option<&Run> {
        self.runs.iter().find(|run| run.state == RunState::Running)
    }

    pub fn begin(&mut self, cause: Cause, session: &str, now: i64) {
        if cause == Cause::Time {
            self.owed = false;
        }
        self.add(Run {
            at: now,
            cause,
            state: RunState::Running,
            session: Some(session.to_owned()),
            times: 1,
        });
    }

    /// The run in `session` did not begin after all.
    pub fn take_back(&mut self, cause: Cause, session: &str) {
        self.owed |= cause == Cause::Time;
        self.runs
            .retain(|run| run.session.as_deref() != Some(session));
    }

    /// The time passes without a run.
    pub fn skip(&mut self, why: Why, now: i64) {
        self.owed = false;
        let state = RunState::Skipped { why };
        if let Some(run) = self.runs.first_mut()
            && run.state == state
        {
            run.at = now;
            run.times = run.times.saturating_add(1);
            return;
        }
        self.add(Run {
            at: now,
            cause: Cause::Time,
            state,
            session: None,
            times: 1,
        });
    }

    fn add(&mut self, run: Run) {
        self.runs.insert(0, run);
        self.runs.truncate(MOST_RUNS);
    }

    /// The run in `session` ended. Returns whether the schedule was turned off because of it.
    pub fn finish(&mut self, session: &str, ending: Ending) -> bool {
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
        match ending {
            Ending::Done => self.failures = 0,
            // The user sees what comes of what they begin.
            Ending::Failed if !is_by_hand => self.failures += 1,
            Ending::Failed | Ending::Stopped | Ending::Interrupted | Ending::Limited => {}
        }
        let gives_up = self.on && self.failures >= MOST_FAILURES;
        if gives_up {
            self.on = false;
            self.owed = false;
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
        let runs = self.all.iter_mut().flat_map(|schedule| &mut schedule.runs);
        let mut ran = false;
        for run in runs.filter(|run| run.state == RunState::Running) {
            let known = run.session.as_deref().and_then(&limit);
            run.state = if known.is_some_and(|limit| limit.stage != Stage::Resuming) {
                RunState::Limited
            } else {
                RunState::Interrupted
            };
            ran = true;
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
    pub worker: Worker,
    pub title: String,
}

impl Beginning {
    pub fn own(folder: &str, title: String) -> Self {
        Self {
            worker: Worker::Bot(folder.to_owned()),
            title,
        }
    }

    pub fn project(bot: Bot, title: String) -> Self {
        Self {
            worker: Worker::ProjectBot(bot),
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
            && self.comments.is_empty()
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

    /// Adds a session for a run of `schedule`, in a worktree of its own. What is selected stays, and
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
            Worker::Bot(folder) => (Some(folder), None),
            Worker::ProjectBot(bot) => (None, Some(bot)),
        };
        let session = Session {
            title: beginning.title,
            bot,
            project_bot,
            model: plan.model.clone(),
            effort: plan.effort.clone(),
            mode: plan.mode,
            place: Place::NewWorktree,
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
    use crate::workspace::{Look, Outcome, Worktree};

    /// Monday, 2027-03-01 00:00 UTC.
    const MONDAY: i64 = 20_878 * DAY;
    /// New York goes from UTC-5 to UTC-4 on Sunday, 2027-03-14 at 07:00 UTC.
    const SPRING: i64 = MONDAY + 13 * DAY + 7 * HOUR;
    /// And back on Sunday, 2027-11-07 at 06:00 UTC.
    const AUTUMN: i64 = MONDAY + 251 * DAY + 6 * HOUR;

    fn new_york(at: i64) -> i64 {
        if (SPRING..AUTUMN).contains(&at) {
            -4 * HOUR
        } else {
            -5 * HOUR
        }
    }

    fn tokyo(_: i64) -> i64 {
        9 * HOUR
    }

    fn utc(_: i64) -> i64 {
        0
    }

    fn at(hour: u32, minute: u32) -> u32 {
        hour * 60 + minute
    }

    fn times(trigger: &Trigger, from: i64, offset: fn(i64) -> i64, count: usize) -> Vec<i64> {
        let next = |time: &i64| trigger.next(*time, offset);
        std::iter::successors(next(&from), next)
            .take(count)
            .collect()
    }

    fn schedule(trigger: Trigger, now: i64) -> Schedule {
        let plan = Plan {
            bot: BotRef::Own("review".into()),
            project: "p".into(),
            instruction: "Look".into(),
            trigger,
            agent: AgentId::ClaudeCode,
            model: None,
            effort: None,
            mode: Mode::Auto,
        };
        Schedule::new(plan, now)
    }

    fn daily(now: i64) -> Schedule {
        schedule(Trigger::Daily { at: at(9, 0) }, now)
    }

    #[test]
    fn times_are_those_on_the_wall() {
        let nine = Trigger::Daily { at: at(9, 0) };
        assert_eq!(
            times(&nine, MONDAY, tokyo, 2),
            [MONDAY + DAY, MONDAY + 2 * DAY]
        );
        assert_eq!(nine.next(MONDAY - 1, tokyo), Some(MONDAY));
        let weekdays = Trigger::Weekdays { at: at(9, 0) };
        let days: Vec<i64> = times(&weekdays, MONDAY, utc, 6)
            .into_iter()
            .map(|time| (time - MONDAY) / DAY)
            .collect();
        assert_eq!(days, [0, 1, 2, 3, 4, 7]);
        let sunday = Trigger::Weekly { day: 6, at: 0 };
        let first = MONDAY + 6 * DAY;
        assert_eq!(times(&sunday, MONDAY, utc, 2), [first, first + 7 * DAY]);
        assert_eq!(sunday.next(first - 1, utc), Some(first));
        let hourly = Trigger::Hourly { minute: 15 };
        let quarter = MONDAY + 15 * MINUTE;
        assert_eq!(times(&hourly, MONDAY, utc, 2), [quarter, quarter + HOUR]);
        let india = |_| 5 * HOUR + 30 * MINUTE;
        assert_eq!(hourly.next(MONDAY, india), Some(MONDAY + 45 * MINUTE));
    }

    #[test]
    fn a_time_that_the_clock_skips_is_when_it_goes_on() {
        let half_past_two = Trigger::Daily { at: at(2, 30) };
        let around = times(&half_past_two, SPRING - DAY, new_york, 3);
        let before = SPRING - DAY + 30 * MINUTE;
        assert_eq!(around, [before, SPRING, before + 2 * DAY - HOUR]);
        let hourly = Trigger::Hourly { minute: 0 };
        let hours = times(&hourly, SPRING - 1, new_york, 2);
        assert_eq!(hours, [SPRING, SPRING + HOUR]);
    }

    #[test]
    fn a_time_that_the_clock_shows_twice_comes_once() {
        let half_past_one = Trigger::Daily { at: at(1, 30) };
        let first = AUTUMN - 30 * MINUTE;
        let around = times(&half_past_one, AUTUMN - 2 * HOUR, new_york, 2);
        assert_eq!(around, [first, first + DAY + HOUR]);
        let hourly = Trigger::Hourly { minute: 30 };
        let hours = times(&hourly, AUTUMN - HOUR, new_york, 2);
        assert_eq!(hours, [first, first + HOUR], "an hour is an hour");
    }

    #[test]
    fn hours_follow_a_clock_that_is_set_by_half_an_hour() {
        let set = MONDAY + 15 * HOUR;
        let lord_howe = |at| {
            if at < set {
                11 * HOUR
            } else {
                10 * HOUR + HOUR / 2
            }
        };
        let hourly = Trigger::Hourly { minute: 0 };
        assert_eq!(hourly.next(set - HOUR, lord_howe), Some(set + HOUR / 2));
    }

    #[test]
    fn what_was_missed_counts_once() {
        let mut schedule = daily(MONDAY);
        let nine = MONDAY + 9 * HOUR;
        assert!(!schedule.look(nine - 1, utc));
        assert!(schedule.look(nine + 5 * DAY, utc), "the Mac slept");
        assert!(schedule.owed);
        schedule.begin(Cause::Time, "s", nine + 5 * DAY);
        assert!(!schedule.owed);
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
        plan.trigger = Trigger::Daily { at: at(8, 0) };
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
    fn a_run_that_goes_on_makes_the_next_one_pass() {
        let mut schedule = daily(MONDAY);
        schedule.begin(Cause::Time, "s", 1);
        for time in 2..60 {
            schedule.owed = true;
            schedule.skip(Why::Running, time);
            assert!(!schedule.owed);
        }
        assert_eq!(schedule.runs.len(), 2);
        assert_eq!((schedule.runs[0].times, schedule.runs[0].at), (58, 59));
        assert!(schedule.running().is_some());
        assert!(!schedule.finish("s", Ending::Done));
        assert!(schedule.running().is_none());
    }

    #[test]
    fn times_that_pass_are_counted_as_long_as_the_reason_is_the_same() {
        let mut schedule = daily(MONDAY);
        schedule.begin(Cause::Time, "s", 1);
        let reasons = [
            Why::Running,
            Why::Waiting,
            Why::Waiting,
            Why::InUse,
            Why::Running,
        ];
        for (why, time) in reasons.into_iter().zip(2..) {
            schedule.skip(why, time);
        }
        let skipped = |run: &Run| match run.state {
            RunState::Skipped { why } => Some((why, run.times, run.at)),
            _ => None,
        };
        let expected = [
            (Why::Running, 1, 6),
            (Why::InUse, 1, 5),
            (Why::Waiting, 2, 4),
            (Why::Running, 1, 2),
        ];
        let found: Vec<_> = schedule.runs.iter().map_while(skipped).collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn one_that_was_skipped_without_a_reason_is_read_and_counted_on() {
        let mut schedule = daily(MONDAY);
        schedule.begin(Cause::Time, "s", 1);
        schedule.skip(Why::Waiting, 2);
        let mut saved = serde_json::to_value(&schedule).unwrap();
        let read = |saved: &serde_json::Value| -> Schedule {
            serde_json::from_value(saved.clone()).unwrap()
        };
        assert_eq!(read(&saved), schedule);
        saved["runs"][0]["state"] = "skipped".into();
        let mut old = read(&saved);
        assert_eq!(old.runs[0].state, RunState::Skipped { why: Why::Running });
        assert_eq!(old.runs[1..], schedule.runs[1..]);
        old.skip(Why::Running, 3);
        assert_eq!((old.runs.len(), old.runs[0].times), (2, 2));
        assert_eq!(read(&serde_json::to_value(&old).unwrap()), old);
        saved["runs"][0]["state"] = "of a later version".into();
        assert_eq!(read(&saved).runs, schedule.runs[1..]);
    }

    #[test]
    fn what_keeps_failing_is_turned_off() {
        let mut schedule = daily(MONDAY);
        let run = |schedule: &mut Schedule, cause, ending| {
            schedule.begin(cause, "s", 1);
            schedule.finish("s", ending)
        };
        for ending in [
            Ending::Failed,
            Ending::Failed,
            Ending::Done,
            Ending::Failed,
            Ending::Stopped,
            Ending::Interrupted,
            Ending::Limited,
            Ending::Failed,
        ] {
            assert!(!run(&mut schedule, Cause::Time, ending), "{ending:?}");
        }
        assert!(!run(&mut schedule, Cause::Hand, Ending::Failed));
        schedule.owed = true;
        assert!(run(&mut schedule, Cause::Time, Ending::Failed));
        assert!(!schedule.on && schedule.gave_up() && !schedule.owed);
        assert!(!schedule.finish("s", Ending::Failed), "it has ended");
        schedule.turn(true, 9);
        assert!(!schedule.gave_up());
        assert_eq!(schedule.failures, 0);
    }

    #[test]
    fn a_few_runs_are_remembered() {
        let mut schedule = daily(MONDAY);
        for time in 0..50 {
            schedule.begin(Cause::Hand, "s", time);
            schedule.finish("s", Ending::Done);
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
            assert!(!schedule.finish("s", Ending::Done), "it counts once");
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
        assert!(!unknown.plan.trigger.is_valid());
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
            point: None,
        };
        let errand = |state, is_owed| {
            Item::Errand(Errand {
                id: "e".into(),
                worker: None,
                is_sent: false,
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
    fn times_that_no_clock_shows_are_refused() {
        for trigger in [
            Trigger::Hourly { minute: 60 },
            Trigger::Daily { at: DAY_MINUTES },
            Trigger::Weekly { day: 7, at: 0 },
        ] {
            assert!(!trigger.is_valid(), "{trigger:?}");
        }
        assert!(Trigger::Weekly { day: 6, at: 1439 }.is_valid());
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
