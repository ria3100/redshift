// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Bots that begin to work at times the user chose: looks at the clock, finds out whether a bot can
//! work, begins its session and keeps what came of it. Nothing here selects a session or takes the
//! focus.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use redshift_agent::Standing;
use redshift_core::agent::AgentId;
use redshift_core::clearing::is_time;
use redshift_core::id::new_id;
use redshift_core::limit::{Limit, Stage};
use redshift_core::log;
use redshift_core::rewind::overlap;
use redshift_core::saving::Failing;
use redshift_core::schedule::{
    Beginning, BotRef, Cause, Ending, MOST_WORKTREES, Plan, Run, RunPlace, RunState, Schedule,
    Schedules, Skipped, Why, is_only_a_run,
};
use redshift_core::store::{Saved, Store, Whose};
use redshift_core::text::visible;
use redshift_core::timeline::{Item, Reason, Timeline};
use redshift_core::trigger::{Flaw, LEAST_APART, MOST_APART, Trigger};
use redshift_core::workspace::{
    Activity, Mode, Outcome, Place, Project, Session, Workspace, Worktree, title_of,
};
use redshift_os::{after, on_main, time_offset, time_offset_in, time_zone};

use super::agents::{Found as FoundAgent, can_be_bot};
use super::bots::{copy_of, look_of, own_look, real, refuses};
use super::clearing::{count_there, make_room_soon};
use super::looking::Group;
use super::notices::Notice;
use super::question::{About, is_with};
use super::screen::{Screen, ScreenId};
use super::{From, Live, Message, State, now, refresh_soon, report_error, with, worktree_of};
use crate::bots::{self, Found, Home, Read};
use crate::leftovers;
use crate::profile;
use crate::snapshot::{self, activity_of, agent_mode, agent_name, seconds};
use crate::work::{self, spawn};
use redshift_i18n as i18n;
use redshift_protocol::contract::Action;
use redshift_protocol::contract::{
    BotChoice, BotItem, BotSheetPurpose, FolderHolder, HolderState, ModelItem, RefusedMode,
    RunResult, ScheduleAgent, ScheduleBot, ScheduleDraft, ScheduleEfforts, ScheduleHistory,
    ScheduleItem, ScheduleList, ScheduleMeans, SchedulePart, SchedulePlace, ScheduleProject,
    ScheduleRefused, ScheduleRun, ScheduleSheet, ScheduleTrigger, SidebarPlace, SkipReason,
    SkippedTimes,
};
use redshift_protocol::message::ToScreen;
use serde::{Deserialize, Serialize};

/// Seconds between looks at the clock. It may be set, and the Mac may sleep.
const TICK: f64 = 30.0;
/// The clock was not looked at for so long only if the Mac slept.
const SLEPT: i64 = 90;
/// Seconds after sleep until something begins; the network takes a moment.
const WAKING: i64 = 15;
/// Runs that work at the same time. Those that wait for the user do not count, or one that nobody
/// answers would hold up all others.
const MOST_AT_ONCE: usize = 2;
/// What tells a notification about a schedule from one about a session.
const NOTIFICATION: &str = "schedule:";

/// Why a schedule cannot run now.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Obstacle {
    NoProject,
    NoFolder(PathBuf),
    NoRepository,
    /// In the words of what reads bots.
    Bot(String),
    /// The user has not agreed to the files of the project's bot, or not to these.
    NotAgreed {
        again: bool,
    },
    UnknownAgent(String),
    /// The agent needs the user before it can be used.
    Agent(String),
    /// The bot's files would not be safe from the agent in this mode.
    ModeWithBot(AgentId, Mode),
    /// The kind of trigger is of a later version.
    UnknownTrigger,
    FullAccess,
    TooManyWorktrees,
    Unsaved(String),
}

impl Obstacle {
    fn text(&self) -> String {
        match self {
            Self::NoProject => tr!("schedules-no-project"),
            Self::NoFolder(folder) => {
                tr!("agent-no-folder", folder = snapshot::with_tilde(folder))
            }
            Self::NoRepository => tr!("schedules-no-repository"),
            Self::Bot(reason) => tr!("schedules-no-bot", reason = reason.clone()),
            Self::NotAgreed { again: false } => tr!("schedules-not-agreed"),
            Self::NotAgreed { again: true } => tr!("schedules-bot-changed"),
            Self::UnknownAgent(name) => tr!("schedules-unknown-agent", agent = name.clone()),
            Self::Agent(state) => state.clone(),
            Self::ModeWithBot(agent, mode) => tr!(
                "schedules-mode-with-bot",
                agent = agent_name(agent),
                mode = snapshot::mode_name(*mode)
            ),
            Self::UnknownTrigger => tr!("schedules-unknown-trigger"),
            Self::FullAccess => tr!("schedules-no-full"),
            Self::TooManyWorktrees => tr!("schedules-too-many", count = MOST_WORKTREES),
            Self::Unsaved(reason) => tr!("schedules-unsaved", reason = reason.clone()),
        }
    }
}

/// Why a draft is not saved, and where the user can change that.
type Refusal = (Option<SchedulePart>, String);

/// What was found where a schedule is to work.
struct Examined {
    has_folder: bool,
    has_commit: bool,
    /// `None` if it needs none.
    bot: Option<Result<Read, String>>,
    /// How many worktrees of the schedule are there.
    worktrees: usize,
}

/// What can be chosen in a project.
#[derive(Default)]
struct Ground {
    problem: Option<Obstacle>,
    has_commit: bool,
    bots: Vec<Found>,
}

/// A bot of the project, or one of the user's own.
pub(super) type OnlyBot = (Option<String>, String);

/// A schedule while the user edits it, or a new one.
pub(super) struct Sheet {
    id: String,
    schedule: Option<String>,
    /// As it was when the sheet was opened.
    shown: Option<Plan>,
    refused: Option<ScheduleRefused>,
    /// It closes once the draft is saved.
    is_saving: bool,
}

/// A sheet for the next host.
#[derive(Serialize, Deserialize)]
pub(super) struct Kept {
    id: String,
    schedule: Option<String>,
    shown: Option<Plan>,
}

impl Sheet {
    pub(super) fn kept(&self) -> Kept {
        Kept {
            id: self.id.clone(),
            schedule: self.schedule.clone(),
            shown: self.shown.clone(),
        }
    }
}

impl std::convert::From<Kept> for Sheet {
    fn from(kept: Kept) -> Self {
        Self {
            id: kept.id,
            schedule: kept.schedule,
            shown: kept.shown,
            refused: None,
            is_saving: false,
        }
    }
}

/// The runs of a schedule while the user looks at them.
pub(super) struct History {
    id: String,
    schedule: String,
}

#[derive(Default)]
pub(super) struct Scheduling {
    pub(super) kept: Schedules,
    /// What was saved could not be read.
    is_lost: bool,
    /// Those that are looked at before they begin.
    begins: HashSet<String>,
    obstacles: HashMap<String, Obstacle>,
    /// Those with too many worktrees, and what is to begin once some of them are gone.
    needs_room: BTreeMap<String, Option<Cause>>,
    /// Those that the user began while something else went on in the folder they work in.
    by_hand: HashSet<String>,
    /// When making room was last tried without knowing that it helped, in seconds since 1970.
    tried_room: HashMap<String, i64>,
    notified: HashSet<String>,
    /// As last read, by project.
    grounds: HashMap<String, Ground>,
    looked_at: i64,
    not_before: i64,
}

impl Scheduling {
    /// Folders are looked at for a run that is about to begin.
    pub(super) fn is_beginning(&self) -> bool {
        !self.begins.is_empty()
    }

    pub(super) fn load(store: &Store, workspace: &Workspace) -> Self {
        let read = store.load_schedules();
        let is_lost = read.is_err();
        let mut kept = report_error("read the schedules", read)
            .flatten()
            .unwrap_or_default();
        if kept.restore(|session| workspace.session(session)?.limit) {
            report_error("save the schedules", store.save_schedules(&kept));
        }
        // An app that was there before the host may still show them.
        let told = kept.all.iter().filter(|it| it.told || it.gave_up());
        Self {
            notified: told.map(|it| notification_of(&it.id)).collect(),
            kept,
            is_lost,
            ..Self::default()
        }
    }
}

/// Looks at the clock as long as the app runs.
pub(super) fn start() {
    with(|state| {
        state.look_at_clock();
        // Sessions become inactive as time passes.
        state.refresh_sidebars();
    });
    after(TICK, start);
}

/// Whether a notification is about a schedule, and not a session.
pub(super) fn is_notification(id: &str) -> bool {
    id.starts_with(NOTIFICATION)
}

/// The ID of the notification about a schedule.
pub(super) fn notification_of(schedule: &str) -> String {
    format!("{NOTIFICATION}{schedule}")
}

/// The only place that tells how a run ended from how its turn did.
fn ending_of(outcome: Option<Outcome>) -> Ending {
    match outcome {
        Some(Outcome::Done) => Ending::Done,
        Some(Outcome::Failed) => Ending::Failed,
        None => Ending::Stopped,
    }
}

/// The session goes on by itself when its limit is reset, and so does its run.
pub(super) fn is_booked(session: &Session) -> bool {
    let stage = session.limit.map(|limit| limit.stage);
    matches!(stage, Some(Stage::Booked { .. }))
}

/// Whether what is saved of a session is only a schedule's run. Not if that cannot be told.
fn is_untouched(store: &Store, session: &str) -> bool {
    let is_known = matches!(store.load_rewind(session), Ok(None));
    let items = store.load_items(session).ok().flatten();
    is_known && items.is_some_and(|items| is_only_a_run(Timeline::restore(items).items()))
}

impl State {
    /// Shows the sidebar if it is hidden.
    pub(super) fn reveal_sidebar(&mut self, at: ScreenId) {
        if (self.screens.get(at)).is_some_and(|screen| !screen.sidebar_shown) {
            self.send_to(at, ToScreen::ShowSidebar);
        }
    }

    /// For the sheets that do not show at the chat.
    pub(super) fn reveal_sheets(&mut self, at: ScreenId) {
        if (self.screens.get(at)).is_some_and(|screen| !screen.has_sheets_at_chat()) {
            self.reveal_sidebar(at);
        }
    }

    pub(super) fn perform_schedule(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::ShowPlace { place } => {
                match place {
                    SidebarPlace::Sessions => self.show_sessions(at),
                    SidebarPlace::Schedules => self.show_schedules(at, None),
                }
                self.reveal_sidebar(at);
            }
            Action::ShowSchedules { project, bot } => {
                self.show_schedules(at, bot.map(|bot| (project, bot)));
                self.reveal_sidebar(at);
            }
            Action::EditSchedule { schedule } => {
                self.edit_schedule(at, schedule);
                self.reveal_sidebar(at);
            }
            Action::DeleteSchedule { schedule } => {
                self.ask_user(at, About::DeleteSchedule { schedule });
            }
            Action::ReviewScheduledBot { schedule } => {
                self.review_bot(at, &schedule);
                self.reveal_sidebar(at);
            }
            Action::ReviewChosenBot { project, bot } => {
                let has_sheet = |screen: &Screen| screen.schedule_sheet.is_some();
                if self.screens.get(at).is_some_and(has_sheet) {
                    self.review(at, project, bot, BotSheetPurpose::AgreeForSchedule);
                }
            }
            Action::CloseSchedule { sheet } => {
                if let Some(screen) = self.screens.get_mut(at) {
                    screen.schedule_sheet.take_if(|shown| shown.id == sheet);
                    screen.schedule_history.take_if(|shown| shown.id == sheet);
                }
                self.drop_what_is_over();
            }
            Action::ShowScheduleHistory { schedule } => self.show_history(at, schedule),
            Action::SaveSchedule { draft } => self.save_schedule(at, draft),
            Action::SetScheduleOn { schedule, on } => {
                if let Some(entry) = self.scheduling.kept.get_mut(&schedule) {
                    entry.turn(on, now());
                    if !on {
                        self.scheduling.by_hand.remove(&schedule);
                    }
                    let _ = self.save_schedules();
                    self.examine(&schedule, None);
                    if !on {
                        self.show_once_saved();
                    }
                }
            }
            Action::RunSchedule { schedule } if self.can_run(&schedule) => {
                self.scheduling.tried_room.remove(&schedule);
                self.examine(&schedule, Some(Cause::Hand));
            }
            _ => {}
        }
    }

    fn save_schedules(&self) -> std::io::Result<()> {
        self.store
            .save_schedules(&self.scheduling.kept)
            .inspect_err(|error| log::could_not("save the schedules", error))
    }

    /// Finds out which times have come, and begins what is to be done.
    pub(super) fn look_at_clock(&mut self) {
        let now = now();
        let scheduling = &mut self.scheduling;
        if scheduling.looked_at != 0 && now - scheduling.looked_at > SLEPT {
            scheduling.not_before = now + WAKING;
        }
        scheduling.looked_at = now;
        if scheduling.kept.all.is_empty() {
            return;
        }
        let zone = time_zone();
        let old = scheduling.kept.zone.clone();
        let mut differs = old != zone;
        scheduling
            .kept
            .move_to(&zone, now, |at| time_offset_in(&old, at));
        for schedule in &mut scheduling.kept.all {
            differs |= schedule.look(now, time_offset);
        }
        differs |= self.end_left_runs();
        self.drop_what_is_over();
        differs |= self.begin_what_is_owed(now);
        if differs {
            let _ = self.save_schedules();
            refresh_soon();
        }
    }

    /// Ends the runs that no turn will end: the user deleted the session, or does not want it to go
    /// on after a limit any more. Returns whether there was one.
    pub(super) fn end_left_runs(&mut self) -> bool {
        let mut found = false;
        for schedule in &mut self.scheduling.kept.all {
            if self.scheduling.begins.contains(&schedule.id) {
                continue;
            }
            let Some(id) = schedule.running().and_then(|run| run.session.clone()) else {
                continue;
            };
            let ending = match self.workspace.session(&id) {
                Some(session)
                    if is_booked(session) || activity_of(&self.lives, &id) != Activity::Idle =>
                {
                    continue;
                }
                Some(session) if session.limit.is_some() => Ending::Limited,
                _ => Ending::Stopped,
            };
            schedule.finish(&id, ending, now());
            found = true;
        }
        if found {
            let _ = self.save_schedules();
        }
        found
    }

    /// Returns whether a time passed without a run.
    fn begin_what_is_owed(&mut self, now: i64) -> bool {
        // What is owed stays so, also until the next launch.
        if now < self.scheduling.not_before || self.is_departing() {
            return false;
        }
        let by_hand = self.scheduling.by_hand.iter();
        let ready: Vec<String> = by_hand
            .filter(|id| !self.is_busy(id) && !self.waits_for_folder(id))
            .cloned()
            .collect();
        for id in ready {
            self.scheduling.by_hand.remove(&id);
            self.examine(&id, Some(Cause::Hand));
        }
        let owed = self.scheduling.kept.all.iter().filter(|s| s.on && s.owed);
        let owed: Vec<String> = owed.map(|schedule| schedule.id.clone()).collect();
        let mut skipped = false;
        for id in owed {
            if self.scheduling.begins.contains(&id) {
                continue;
            }
            if let Some(why) = self.busy(&id) {
                if let Some(schedule) = self.scheduling.kept.get_mut(&id) {
                    skipped |= schedule.skip(why);
                }
            } else if !self.is_held(&id, now)
                && !self.waits_for_folder(&id)
                && self.working_runs() < MOST_AT_ONCE
            {
                self.examine(&id, Some(Cause::Time));
            }
        }
        skipped
    }

    fn is_busy(&self, id: &str) -> bool {
        self.busy(id).is_some()
    }

    /// Why no run of it can begin beside what goes on.
    fn busy(&self, id: &str) -> Option<Why> {
        let schedule = self.scheduling.kept.get(id)?;
        let activity = |run: &Run| {
            let session = run.session.as_ref();
            session.map(|session| activity_of(&self.lives, session))
        };
        if let Some(run) = schedule.running() {
            let waits = activity(run) == Some(Activity::NeedsApproval);
            return Some(if waits { Why::Waiting } else { Why::Running });
        }
        if self.scheduling.begins.contains(id) {
            return Some(Why::Running);
        }
        let last = schedule.runs.iter().find_map(activity);
        last.is_some_and(|last| last != Activity::Idle)
            .then_some(Why::InUse)
    }

    fn waits_for_folder(&self, id: &str) -> bool {
        self.holder_for(id).is_some()
    }

    /// The first session that goes on in the project's folder if the schedule works there too.
    fn holder_for(&self, id: &str) -> Option<FolderHolder> {
        let plan = &self.scheduling.kept.get(id)?.plan;
        let folder = &self.workspace.project(&plan.project)?.path;
        if plan.place != RunPlace::Folder {
            return None;
        }
        self.workspace.sessions.iter().find_map(|session| {
            if !matches!(session.place, Place::Folder) {
                return None;
            }
            let why = self.holds_by(&session.id)?;
            let there = &self.workspace.project(&session.project)?.path;
            overlap(there, folder).then(|| FolderHolder {
                why,
                session: session.id.clone(),
                title: visible(session.name()).into_owned(),
            })
        })
    }

    /// An agent, or what it left in the background, works there or waits for the user.
    fn holds_by(&self, session: &str) -> Option<HolderState> {
        if self.is_about_to_run(session) {
            return Some(HolderState::Working);
        }
        let live = self.lives.get(session)?;
        match live.activity() {
            Activity::NeedsApproval => Some(HolderState::Waiting),
            Activity::Working => Some(HolderState::Working),
            Activity::Idle => {
                let mut talks = live.errands.talks.values();
                let leaves_work =
                    live.exchange.leaves_work() || talks.any(|talk| talk.exchange.leaves_work());
                leaves_work.then_some(HolderState::LeftRunning)
            }
        }
    }

    /// Its run is being saved before the agent hears of it.
    fn is_about_to_run(&self, session: &str) -> bool {
        self.scheduling.begins.iter().any(|id| {
            let schedule = self.scheduling.kept.get(id);
            let run = schedule.and_then(Schedule::running);
            run.is_some_and(|run| run.session.as_deref() == Some(session))
        })
    }

    /// Its agent reached the usage limit. The time that has come waits for the reset.
    fn is_held(&self, id: &str, now: i64) -> bool {
        let kept = &self.scheduling.kept;
        let agent = kept.get(id).map(|schedule| &schedule.plan.agent);
        agent.is_some_and(|agent| kept.held_until(agent, now).is_some())
    }

    /// Those that are about to go on after a limit count too, so that they come first.
    fn working_runs(&self) -> usize {
        let now = now();
        let is_due = |id: &str| {
            let limit = self.workspace.session(id).and_then(|entry| entry.limit);
            limit.is_some_and(|limit: Limit| limit.is_due(now))
        };
        let runs = self
            .scheduling
            .kept
            .all
            .iter()
            .filter_map(Schedule::running);
        let sessions = runs.filter_map(|run| run.session.as_ref());
        sessions
            .filter(|id| activity_of(&self.lives, id) == Activity::Working || is_due(id))
            .count()
    }

    /// Looks at the folders of the schedule, then notes what is in its way, or begins a run.
    fn examine(&mut self, id: &str, cause: Option<Cause>) {
        let Some(schedule) = self.scheduling.kept.get(id) else {
            return;
        };
        let plan = &schedule.plan;
        if matches!(plan.trigger, Trigger::Unknown(_)) {
            self.note(id, Some(Obstacle::UnknownTrigger), None);
            return;
        }
        // The answer is not long in coming.
        if cause == Some(Cause::Time)
            && plan.agent.is_known()
            && self.agents.found(&plan.agent).is_none()
        {
            return;
        }
        let folder = self
            .workspace
            .project(&plan.project)
            .map(|project| project.path.clone());
        let Some(folder) = folder else {
            self.note(id, Some(Obstacle::NoProject), cause);
            return;
        };
        let bot = plan.bot.as_ref().map(|bot| match bot {
            BotRef::Own(name) => (Home::Own(profile::bots()), name.clone()),
            BotRef::Project(name) => (Home::Project(folder.clone()), name.clone()),
        });
        if cause.is_some() {
            self.scheduling.begins.insert(id.to_owned());
        }
        let worktrees = self.worktrees_of(id);
        let id = id.to_owned();
        let look = move || {
            let worktrees = count_there(&worktrees);
            if worktrees >= MOST_WORKTREES {
                // Until then none of them can go.
                // If the host ends, nobody hears what is found.
                let _ = leftovers::wait();
            }
            Examined {
                worktrees,
                has_folder: folder.is_dir(),
                has_commit: work::repository(&folder)
                    .is_some_and(|repository| repository.has_commit()),
                bot: bot.map(|(home, name)| {
                    bots::read(&home, &name).map_err(|problem| {
                        if problem.is_missing() {
                            tr!("schedules-bot-gone")
                        } else {
                            problem.text()
                        }
                    })
                }),
            }
        };
        work::away(look, move |examined| {
            with(|state| state.examined(&id, cause, examined));
            refresh_soon();
        });
    }

    fn examined(&mut self, id: &str, cause: Option<Cause>, examined: Examined) {
        if cause.is_some() {
            self.scheduling.begins.remove(id);
        }
        let Some(schedule) = self.scheduling.kept.get(id) else {
            return;
        };
        // Turned off meanwhile, or nothing is to begin by itself any more.
        let may_begin = schedule.on && schedule.owed && !self.is_departing();
        let cause = cause.filter(|cause| *cause == Cause::Hand || may_begin);
        let obstacle = self.obstacle(schedule, &examined);
        if examined.worktrees < MOST_WORKTREES {
            self.scheduling.tried_room.remove(id);
        } else if obstacle == Some(Obstacle::TooManyWorktrees) && self.waits_for_room(id, cause) {
            return;
        }
        let Some(cause) = cause else {
            self.note(id, obstacle, None);
            return;
        };
        if obstacle.is_none() && self.waits_for_folder(id) {
            let is_owed = self
                .scheduling
                .kept
                .get(id)
                .is_some_and(|it| it.on && it.owed);
            if cause == Cause::Hand && !is_owed {
                self.scheduling.by_hand.insert(id.to_owned());
            }
            return self.note(id, None, None);
        }
        // Only now, so that one with something in its way does not hold up the others.
        if obstacle.is_none()
            && cause == Cause::Time
            && (self.is_held(id, now()) || self.working_runs() >= MOST_AT_ONCE)
        {
            return;
        }
        let obstacle = match (obstacle, examined.bot.transpose()) {
            (None, Ok(read)) => match self.begin_run(id, cause, read.as_ref()) {
                Ok(()) => return,
                Err(obstacle) => Some(obstacle),
            },
            (obstacle, _) => obstacle,
        };
        self.note(id, obstacle, Some(cause));
    }

    fn obstacle(&self, schedule: &Schedule, examined: &Examined) -> Option<Obstacle> {
        let plan = &schedule.plan;
        let Some(project) = self.workspace.project(&plan.project) else {
            return Some(Obstacle::NoProject);
        };
        if !examined.has_folder {
            return Some(Obstacle::NoFolder(project.path.clone()));
        }
        let has_worktrees = plan.place == RunPlace::Worktree;
        if has_worktrees && !examined.has_commit {
            return Some(Obstacle::NoRepository);
        }
        if let Some(Err(reason)) = &examined.bot {
            return Some(Obstacle::Bot(reason.clone()));
        }
        if let (Some(BotRef::Project(folder)), Some(Ok(read))) = (&plan.bot, &examined.bot) {
            let agreed = project.bots.get(folder).and_then(|bot| bot.agreed.as_ref());
            if agreed != Some(&read.mark) {
                let again = agreed.is_some();
                return Some(Obstacle::NotAgreed { again });
            }
        }
        if !plan.agent.is_known() {
            return Some(Obstacle::UnknownAgent(agent_name(&plan.agent)));
        }
        let barred = plan.bot.as_ref().and_then(|_| bot_problem(&plan.agent));
        if let Some(state) = barred.or_else(|| self.agent_problem(&plan.agent)) {
            return Some(Obstacle::Agent(state));
        }
        if plan.mode == Mode::Full {
            return Some(Obstacle::FullAccess);
        }
        let folder = folder_of_runs(project, plan.place);
        if is_refused(&plan.agent, plan.mode, plan.bot.is_some(), &folder) {
            return Some(Obstacle::ModeWithBot(plan.agent.clone(), plan.mode));
        }
        (has_worktrees && examined.worktrees >= MOST_WORKTREES)
            .then_some(Obstacle::TooManyWorktrees)
    }

    pub(super) fn worktrees_of(&self, schedule: &str) -> Vec<Worktree> {
        let sessions = self.workspace.begun_by(schedule);
        sessions
            .filter_map(|session| worktree_of(&session.place))
            .collect()
    }

    /// The schedule has too many worktrees. Returns whether it is still to be seen if some of them
    /// can go, so that the user is not told yet.
    fn waits_for_room(&mut self, id: &str, cause: Option<Cause>) -> bool {
        let is_by_hand = cause == Some(Cause::Hand);
        let is_on = self.scheduling.kept.get(id).is_some_and(|it| it.on);
        let last = self.scheduling.tried_room.get(id).copied();
        if self.agents.settings.keep_worktrees || !(is_on || is_by_hand) || !is_time(last, now()) {
            return false;
        }
        if is_by_hand || !self.is_departing() {
            let waits = self.scheduling.needs_room.entry(id.to_owned()).or_default();
            if is_by_hand || waits.is_none() {
                *waits = cause;
            }
            make_room_soon();
        }
        true
    }

    pub(super) fn needs_room(&self) -> Option<String> {
        self.scheduling.needs_room.keys().next().cloned()
    }

    pub(super) fn needs_room_by_hand(&self, id: &str) -> bool {
        self.scheduling.needs_room.get(id) == Some(&Some(Cause::Hand))
    }

    /// All that could go is gone, or as much as it took. Unless that was put off, the schedule goes
    /// on, or the user is told.
    pub(super) fn room_was_made(&mut self, id: &str, was_put_off: bool) {
        let cause = self.scheduling.needs_room.remove(id).flatten();
        if !was_put_off {
            self.scheduling.tried_room.insert(id.to_owned(), now());
            self.examine(id, cause);
        }
    }

    /// What the user has to do before the agent can be used.
    pub(super) fn agent_problem(&self, id: &AgentId) -> Option<String> {
        let agent = agent_name(id);
        let state = match self.agents.found(id).map(FoundAgent::standing)? {
            None => tr!("agent-state-missing"),
            Some(Standing::SignedOut) => tr!("agent-state-signed-out"),
            Some(Standing::TooOld { needed }) => tr!("agent-state-too-old", needed = needed),
            Some(Standing::Usable | Standing::Unclear) => return None,
        };
        Some(tr!("agent-state-named", agent = agent, state = state))
    }

    /// Keeps what is in the way. The user is told once if a run did not begin because of it, which
    /// is noted only once a screen was sent it, so that it is not lost with the host.
    fn note(&mut self, id: &str, obstacle: Option<Obstacle>, cause: Option<Cause>) {
        let Some(schedule) = self.scheduling.kept.get_mut(id) else {
            return;
        };
        if let Some(obstacle) = obstacle {
            let is_new = !schedule.told && cause == Some(Cause::Time);
            self.scheduling.obstacles.insert(id.to_owned(), obstacle);
            if is_new {
                self.give_notice(Notice::Blocked(id.to_owned()));
            }
        } else {
            let was_told = std::mem::take(&mut schedule.told);
            self.scheduling.obstacles.remove(id);
            let old = notification_of(id);
            if self.scheduling.notified.remove(&old) {
                self.send_to_all(|| ToScreen::Withdraw {
                    ids: vec![old.clone()],
                });
            }
            if was_told {
                let _ = self.save_schedules();
            }
        }
    }

    /// Begins a session for the schedule once it is saved that it runs: after a crash it is not begun
    /// again.
    fn begin_run(&mut self, id: &str, cause: Cause, read: Option<&Read>) -> Result<(), Obstacle> {
        let now = now();
        let schedule = self.scheduling.kept.get(id).ok_or(Obstacle::NoProject)?;
        let project = self
            .workspace
            .project(&schedule.plan.project)
            .ok_or(Obstacle::NoProject)?;
        let title = schedule_name(schedule);
        let (beginning, copied) = match (&schedule.plan.bot, read) {
            (Some(BotRef::Project(folder)), Some(read)) => {
                let copy = copy_of(folder, read, &look_of(project, folder));
                (Beginning::project(copy, title), Some(read))
            }
            (Some(bot), _) => (Beginning::own(bot.folder(), title), None),
            (None, _) => (Beginning::alone(title), None),
        };
        let text = schedule.plan.instruction.clone();
        let session = self
            .workspace
            .add_scheduled(schedule, beginning, now)
            .ok_or(Obstacle::NoProject)?;
        if let Some(schedule) = self.scheduling.kept.get_mut(id) {
            schedule.begin(cause, &session, now);
        }
        self.scheduling.begins.insert(id.to_owned());
        let copied = copied.map_or(Ok(()), |read| {
            self.store
                .save_bot_files(Whose::Session(&session), read.skill_files())
        });
        let saved = copied.and_then(|()| self.save_schedules());
        let id = id.to_owned();
        self.once_saved(
            saved,
            &[Saved::Schedules],
            Failing::Drop,
            move |state, saved| {
                state.scheduling.begins.remove(&id);
                let obstacle = match saved {
                    Ok(()) => {
                        state.save_workspace();
                        state.say_for_schedule(&session, text);
                        state.put_away_read(&id);
                        None
                    }
                    Err(error) => {
                        state.take_run_back(&id, cause, &session);
                        Some(Obstacle::Unsaved(error.to_string()))
                    }
                };
                state.note(&id, obstacle, Some(cause));
            },
        );
        Ok(())
    }

    fn take_run_back(&mut self, id: &str, cause: Cause, session: &str) {
        if let Some(schedule) = self.scheduling.kept.get_mut(id) {
            schedule.take_back(cause, session);
        }
        self.remove_session(session);
        let _ = self.save_schedules();
        self.save_workspace();
        self.forget(session);
    }

    /// The host ends, and runs whose time had come still waited for what an earlier launch left: with
    /// `all_wait` any that did not begin, or else those whose folder was not free. Their
    /// time is to come again. One that the user began stays, so that they see that it was cut off.
    pub(super) fn take_unbegun_runs_back(&mut self, all_wait: bool) {
        let is_unbegun = |live: &Live| {
            let preparing = live.preparing.as_ref();
            preparing.is_some_and(|it| all_wait || it.waits)
                && !live.begins
                && live.waiting.iter().all(|message| message.from == From::App)
        };
        let all = self.scheduling.kept.all.iter();
        let unbegun: Vec<(String, String)> = all
            .filter_map(|schedule| {
                let run = schedule.running().filter(|run| run.cause == Cause::Time)?;
                let session = run.session.clone()?;
                let live = self.lives.get(&session)?;
                is_unbegun(live).then(|| (schedule.id.clone(), session))
            })
            .collect();
        for (schedule, session) in unbegun {
            self.take_run_back(&schedule, Cause::Time, &session);
        }
    }

    /// Archives the sessions of earlier runs that the user has read and that left nothing to do.
    fn put_away_read(&self, schedule: &str) {
        let found: Vec<_> = (self.workspace.begun_by(schedule))
            .filter(|session| self.can_put_away(session))
            .map(|session| (session.id.clone(), worktree_of(&session.place)))
            .collect();
        if found.is_empty() {
            return;
        }
        let store = self.store.clone();
        spawn(move || {
            let goes: Vec<String> = found
                .into_iter()
                .filter(|(session, worktree)| {
                    is_untouched(&store, session) && worktree.clone().is_none_or(work::is_unused)
                })
                .map(|(session, _)| session)
                .collect();
            on_main(move || {
                with(|state| state.put_away_looked_at(&goes));
                refresh_soon();
            });
        });
    }

    /// They may have changed since they were looked at.
    fn put_away_looked_at(&mut self, sessions: &[String]) {
        for id in sessions {
            let session = self.workspace.session(id);
            if session.is_some_and(|session| self.can_put_away(session))
                && let Some(session) = self.workspace.session_mut(id)
            {
                session.archive(now());
            }
        }
        self.save_workspace();
    }

    fn can_put_away(&self, session: &Session) -> bool {
        self.workspace
            .can_be_put_away(session, activity_of(&self.lives, &session.id))
            && !self.screens.is_shown(&session.id)
            && self.is_at_rest(&session.id)
            && self.lives.get(&session.id).is_none_or(|live| {
                live.rewind.is_none() && is_only_a_run(live.exchange.timeline.items())
            })
    }

    /// Asks the agent of a new session to begin. It is shown as the app's request.
    fn say_for_schedule(&mut self, session: &str, text: String) {
        self.open(session);
        let material = self.renew_request(session);
        let (Some(agent), Some(live)) = (self.agent_of(session), self.lives.get_mut(session))
        else {
            return;
        };
        live.stirs += 1;
        live.working_since = Some(now());
        live.waiting = vec![Message {
            material,
            ..Message::new(From::App, agent, &text, &[])
        }];
        live.exchange.timeline.push(Item::App {
            text,
            reason: Reason::Schedule,
        });
        self.prepare(session);
        self.save_items(session);
    }

    /// A turn is about to end at the usage limit, and what that means for the session is decided.
    /// Its run goes on only if the session does so by itself.
    pub(super) fn limit_run(&mut self, session: &str, resets_at: i64) {
        let Some(entry) = self.workspace.session(session) else {
            return;
        };
        let kept = &mut self.scheduling.kept;
        kept.hold(&entry.agent, resets_at, now());
        if !is_booked(entry)
            && let Some(schedule) = kept.of_session(session)
        {
            schedule.finish(session, Ending::Limited, now());
        }
        if !kept.all.is_empty() {
            let _ = self.save_schedules();
        }
    }

    /// The turn of a session that began at `since` ended, which ends the run it was for.
    pub(super) fn end_run(&mut self, session: &str, outcome: Option<Outcome>, since: i64) {
        let Some(entry) = self.workspace.session(session) else {
            return;
        };
        if outcome == Some(Outcome::Done)
            && self.scheduling.kept.release(&entry.agent, since)
            && !self.scheduling.kept.all.is_empty()
        {
            let _ = self.save_schedules();
        }
        if is_booked(entry) {
            return;
        }
        let Some(schedule) = self.scheduling.kept.of_session(session) else {
            return;
        };
        let id = schedule.id.clone();
        if schedule.finish(session, ending_of(outcome), now()) {
            self.give_notice(Notice::GaveUp(id));
        }
        let _ = self.save_schedules();
        self.drop_what_is_over();
    }

    /// Removes the schedules for a single moment that did what they were for, unless one is open on
    /// a screen. Their sessions stay.
    fn drop_what_is_over(&mut self) {
        let shown = self.screens.iter().flat_map(|screen| {
            let sheet = screen.schedule_sheet.as_ref();
            let history = screen.schedule_history.as_ref();
            let edited = sheet.and_then(|sheet| sheet.schedule.clone());
            edited
                .into_iter()
                .chain(history.map(|history| history.schedule.clone()))
        });
        let shown: HashSet<String> = shown.collect();
        let is_over = |schedule: &Schedule| schedule.is_over() && !shown.contains(&schedule.id);
        if self.scheduling.kept.all.iter().any(is_over) {
            self.drop_schedules(is_over);
        }
    }

    /// The app ends. What runs is not begun again, and it was not the user who stopped it.
    pub(super) fn interrupt_runs(&mut self) {
        let workspace = &self.workspace;
        let limit = |session: &str| workspace.session(session)?.limit;
        self.scheduling.kept.restore(limit);
        let _ = self.save_schedules();
    }

    pub(super) fn is_blocked(&self, id: &str) -> bool {
        self.scheduling.obstacles.contains_key(id)
            && self.scheduling.kept.get(id).is_some_and(|it| it.on)
    }

    /// The user was told about the schedule, on a screen that is there.
    pub(super) fn note_told(&mut self, id: &str, notice: &Notice) {
        self.scheduling.notified.insert(notification_of(id));
        if matches!(notice, Notice::Blocked(_))
            && let Some(schedule) = self.scheduling.kept.get_mut(id)
        {
            schedule.told = true;
            let _ = self.save_schedules();
        }
    }

    /// Nobody may have been told that something keeps it from running.
    pub(super) fn note_untold(&mut self, id: &str) {
        if let Some(schedule) = self.scheduling.kept.get_mut(id) {
            schedule.told = false;
            let _ = self.save_schedules();
        }
    }

    /// The IDs of notifications about schedules that macOS may still show.
    pub(super) fn told_schedules(&self) -> impl Iterator<Item = &String> {
        self.scheduling.notified.iter()
    }

    /// Removes schedules that the user deleted, or whose bot or project they did.
    pub(super) fn drop_schedules(&mut self, goes: impl Fn(&Schedule) -> bool) {
        if self.scheduling.kept.remove(goes) > 0 {
            let _ = self.save_schedules();
            self.show_once_saved();
        }
        let kept = &self.scheduling.kept;
        self.scheduling.by_hand.retain(|id| kept.get(id).is_some());
        for screen in self.screens.iter_mut() {
            screen.schedule_sheet.take_if(|sheet| {
                let edited = sheet.schedule.as_deref();
                edited.is_some_and(|id| kept.get(id).is_none())
            });
            let is_gone = |shown: &mut History| kept.get(&shown.schedule).is_none();
            screen.schedule_history.take_if(is_gone);
        }
    }

    pub(super) fn count_schedules(&self, is: impl Fn(&Schedule) -> bool) -> usize {
        let all = self.scheduling.kept.all.iter();
        all.filter(|schedule| is(schedule)).count()
    }

    fn save_schedule(&mut self, at: ScreenId, draft: ScheduleDraft) {
        let Some(screen) = self.screens.get(at) else {
            return;
        };
        if screen
            .schedule_sheet
            .as_ref()
            .is_some_and(|sheet| sheet.is_saving)
        {
            return;
        }
        let language = screen.language;
        let kept = i18n::within(language, || {
            if self.is_schedule_as_shown(at) {
                self.keep_schedule(&draft)
            } else {
                Err((None, tr!("schedules-changed")))
            }
        });
        let (id, before) = match kept {
            Ok(kept) => kept,
            Err(refusal) => return self.refuse_schedule(at, &draft.id, refusal),
        };
        let sheet = self.screens.get_mut(at);
        let sheet = sheet.and_then(|screen| screen.schedule_sheet.as_mut());
        let shown = sheet.map(|sheet| {
            sheet.is_saving = true;
            sheet.id.clone()
        });
        let saved = self.save_schedules();
        self.once_saved(
            saved,
            &[Saved::Schedules],
            Failing::Drop,
            move |state, saved| {
                let screen = state.screens.get_mut(at);
                let sheet = screen.map(|screen| &mut screen.schedule_sheet);
                // Another one may be open by now.
                let sheet =
                    sheet.filter(|sheet| sheet.as_ref().map(|sheet| &sheet.id) == shown.as_ref());
                match saved {
                    Ok(()) => {
                        if let Some(sheet) = sheet {
                            *sheet = None;
                        }
                        state.examine(&id, None);
                    }
                    Err(error) => {
                        if let Some(Some(sheet)) = sheet {
                            sheet.is_saving = false;
                            state.refuse_schedule(at, &draft.id, (None, error.to_string()));
                        }
                        state.scheduling.kept.put_back(&id, before);
                        let _ = state.save_schedules();
                    }
                }
            },
        );
    }

    fn refuse_schedule(&mut self, at: ScreenId, draft: &str, (part, problem): Refusal) {
        let screen = self.screens.get_mut(at);
        if let Some(sheet) = screen.and_then(|screen| screen.schedule_sheet.as_mut()) {
            sheet.refused = Some(ScheduleRefused {
                draft: draft.to_owned(),
                part,
                problem,
            });
        }
    }

    /// Whether nobody changed the schedule since it was opened on the screen.
    fn is_schedule_as_shown(&self, at: ScreenId) -> bool {
        let sheet = self.screens.get(at).and_then(|s| s.schedule_sheet.as_ref());
        sheet.is_none_or(|sheet| {
            let schedule = sheet.schedule.as_deref();
            let schedule = schedule.and_then(|id| self.scheduling.kept.get(id));
            schedule.is_none_or(|schedule| Some(&schedule.plan) == sheet.shown.as_ref())
        })
    }

    /// Returns which schedule it is, and what it was before.
    fn keep_schedule(
        &mut self,
        draft: &ScheduleDraft,
    ) -> Result<(String, Option<Schedule>), Refusal> {
        let refusal = |part, problem| Err((Some(part), problem));
        if draft.instruction.trim().is_empty() {
            return refusal(SchedulePart::Instruction, tr!("schedules-incomplete"));
        }
        let Some(project) = self.workspace.project(&draft.project) else {
            return refusal(SchedulePart::Project, tr!("schedules-incomplete"));
        };
        let place = match draft.place {
            SchedulePlace::Worktree => RunPlace::Worktree,
            SchedulePlace::Folder => RunPlace::Folder,
        };
        if place == RunPlace::Worktree && self.has_no_commit(&project.id) {
            return refusal(SchedulePart::Place, tr!("schedules-place-needed"));
        }
        let before = draft.schedule.as_ref();
        let before = before.and_then(|id| Some(&self.scheduling.kept.get(id)?.plan.trigger));
        let trigger = match chosen_trigger(&draft.trigger, before, now()) {
            Ok(trigger) => trigger,
            Err(problem) => return refusal(SchedulePart::Time, problem),
        };
        let agent = AgentId::from(draft.agent.clone());
        let Some(known) = redshift_agent::agent(&agent) else {
            let name = agent_name(&agent);
            let problem = Obstacle::UnknownAgent(name).text();
            return refusal(SchedulePart::Agent, problem);
        };
        let mode = Mode::from(draft.mode.clone());
        if mode == Mode::Full {
            return refusal(SchedulePart::Mode, Obstacle::FullAccess.text());
        }
        if draft.bot.is_some() && !can_be_bot(&agent) {
            return refusal(
                SchedulePart::Agent,
                tr!("agent-no-bots", agent = known.name()),
            );
        }
        if !known.abilities().modes.contains(&mode) {
            return refusal(SchedulePart::Mode, tr!("schedules-incomplete"));
        }
        if is_refused(
            &agent,
            mode,
            draft.bot.is_some(),
            &folder_of_runs(project, place),
        ) {
            let problem = Obstacle::ModeWithBot(agent, mode).text();
            return refusal(SchedulePart::Mode, problem);
        }
        let plan = Plan {
            bot: draft.bot.as_ref().map(|bot| {
                if bot.is_of_project {
                    BotRef::Project(bot.folder.clone())
                } else {
                    BotRef::Own(bot.folder.clone())
                }
            }),
            project: draft.project.clone(),
            instruction: draft.instruction.trim().to_owned(),
            place,
            trigger,
            agent,
            model: draft.model.clone(),
            effort: draft.effort.clone(),
            mode,
        };
        if let Some(id) = &draft.schedule {
            let gone = || (None, tr!("schedules-gone"));
            let schedule = self.scheduling.kept.get_mut(id).ok_or_else(gone)?;
            let before = schedule.clone();
            schedule.change(plan, now());
            Ok((id.clone(), Some(before)))
        } else {
            let schedule = Schedule::new(plan, now());
            let id = schedule.id.clone();
            self.scheduling.kept.all.push(schedule);
            Ok((id, None))
        }
    }

    /// The user agreed to the files of a bot, in the list or above the editor, which stays.
    pub(super) fn agreed_for_schedule(&mut self, at: ScreenId) {
        let screen = self.screens.get(at);
        if screen.is_some_and(|screen| screen.schedule_sheet.is_some()) {
            self.look_at_schedules();
        } else {
            self.show_schedules(at, None);
        }
    }

    /// Shows all schedules in the sidebar, or those of a bot.
    pub(super) fn show_schedules(&mut self, at: ScreenId, only: Option<OnlyBot>) {
        if let Some(screen) = self.screens.get_mut(at) {
            screen.place = SidebarPlace::Schedules;
            screen.only = only;
        }
        let old: Vec<String> = self.scheduling.notified.drain().collect();
        if !old.is_empty() {
            self.send_to_all(|| ToScreen::Withdraw { ids: old.clone() });
        }
        self.saw_schedules();
        self.look_at_schedules();
    }

    pub(super) fn show_sessions(&mut self, at: ScreenId) {
        if let Some(screen) = self.screens.get_mut(at)
            && screen.place == SidebarPlace::Schedules
        {
            screen.place = SidebarPlace::Sessions;
            self.scheduling.is_lost = false;
        }
    }

    fn edit_schedule(&mut self, at: ScreenId, schedule: Option<String>) {
        let is_refused = |id: &String| !self.scheduling.kept.get(id).is_some_and(can_edit);
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        if screen.schedule_sheet.is_some() || schedule.as_ref().is_some_and(is_refused) {
            return;
        }
        screen.schedule_history = None;
        screen.schedule_sheet = Some(Sheet {
            id: new_id(),
            shown: (schedule.as_ref())
                .and_then(|id| Some(self.scheduling.kept.get(id)?.plan.clone())),
            schedule,
            refused: None,
            is_saving: false,
        });
        if screen.place != SidebarPlace::Schedules {
            self.show_schedules(at, None);
        }
    }

    fn show_history(&mut self, at: ScreenId, schedule: String) {
        let is_there = self.scheduling.kept.get(&schedule).is_some();
        let screen = self.screens.get_mut(at);
        if let Some(screen) = screen.filter(|screen| is_there && screen.schedule_sheet.is_none()) {
            screen.schedule_history = Some(History {
                id: new_id(),
                schedule,
            });
        }
    }

    /// Finds out what can run, and what can be chosen if the user looks at it.
    pub(super) fn look_at_schedules(&mut self) {
        self.examine_schedules();
        let is_looked_at = |screen: &Screen| {
            screen.place == SidebarPlace::Schedules || screen.schedule_sheet.is_some()
        };
        if !self.screens.iter().any(is_looked_at) {
            return;
        }
        let projects = self.workspace.projects.iter();
        let folders: Vec<(String, PathBuf)> = projects
            .map(|project| (project.id.clone(), project.path.clone()))
            .collect();
        spawn(move || {
            let grounds = folders
                .into_iter()
                .map(|(project, folder)| (project, ground(folder)))
                .collect();
            on_main(move || {
                with(|state| state.scheduling.grounds = grounds);
                refresh_soon();
            });
        });
    }

    /// Finds out whether those that are on can run.
    pub(super) fn examine_schedules(&mut self) {
        let all = self.scheduling.kept.all.iter();
        let on: Vec<String> = all.filter(|s| s.on).map(|s| s.id.clone()).collect();
        for id in on {
            if !self.scheduling.begins.contains(&id) {
                self.examine(&id, None);
            }
        }
    }

    /// Shows the files of the project's bot, for the user to agree to them.
    fn review_bot(&mut self, at: ScreenId, id: &str) {
        let Some(schedule) = self.scheduling.kept.get(id) else {
            return;
        };
        if let Some(BotRef::Project(folder)) = &schedule.plan.bot {
            let (project, folder) = (schedule.plan.project.clone(), folder.clone());
            self.review(at, project, folder, BotSheetPurpose::AgreeForSchedule);
        }
    }

    /// A bot of the project, or one of the user's own.
    fn schedule_bot(
        &self,
        project: Option<&Project>,
        bot: BotItem,
        others: &[Found],
    ) -> ScheduleBot {
        let is_agreed = project.is_none_or(|project| {
            let entry = project.bots.get(&bot.id);
            entry.is_some_and(|entry| entry.agreed.is_some())
        });
        let chosen = self.chosen_for(project.map(|project| project.id.as_str()), &bot.id);
        let with = chosen.map(|with| {
            let defaults = self.agents.defaults_of_bot(with);
            ScheduleMeans {
                agent: defaults.agent.into(),
                model: defaults.model,
                effort: defaults.effort,
            }
        });
        ScheduleBot {
            is_of_project: project.is_some(),
            is_agreed,
            origin: snapshot::origin(&bot.name, project, others),
            bot,
            with,
        }
    }

    pub(super) fn bot_item(&self, project: &str, bot: &BotRef) -> ScheduleBot {
        let project = self.workspace.project(project);
        let folder = bot.folder();
        let theirs = project.and_then(|project| self.scheduling.grounds.get(&project.id));
        let theirs = theirs.map_or_else(|| self.bots.of(project), |ground| &ground.bots);
        let name = |found: Option<&Found>| {
            let head = found.and_then(|found| found.bot.as_ref().ok());
            head.map_or_else(|| visible(folder).into_owned(), |bot| bot.name.clone())
        };
        match bot {
            BotRef::Own(_) => {
                let look = own_look(&self.workspace, folder);
                self.schedule_bot(
                    None,
                    snapshot::bot(folder, &name(self.bots.own(folder)), &look),
                    theirs,
                )
            }
            BotRef::Project(_) => {
                let look = project.map_or_default(|project| look_of(project, folder));
                let found = theirs.iter().find(|bot| bot.folder == folder);
                let bot = snapshot::bot(folder, &name(found), &look);
                self.schedule_bot(project, bot, &self.bots.own)
            }
        }
    }

    /// Something keeps a schedule from running.
    pub(super) fn has_schedule_trouble(&self) -> bool {
        let scheduling = &self.scheduling;
        scheduling.is_lost
            || scheduling.kept.all.iter().any(|schedule| {
                schedule.gave_up()
                    || (schedule.on && scheduling.obstacles.contains_key(&schedule.id))
            })
    }

    pub(super) fn schedule_list(&self, screen: &Screen) -> Option<ScheduleList> {
        if screen.place != SidebarPlace::Schedules {
            return None;
        }
        let only = screen.only.as_ref();
        let is_shown = |schedule: &&Schedule| {
            only.is_none_or(|(project, bot)| is_with(schedule, project.as_deref(), bot))
        };
        let all = self.scheduling.kept.all.iter().filter(is_shown);
        Some(ScheduleList {
            only_bot: only.map(|only| self.name_of(only)),
            items: all.map(|schedule| self.schedule_item(schedule)).collect(),
            is_lost: self.scheduling.is_lost,
        })
    }

    fn name_of(&self, (project, folder): &OnlyBot) -> String {
        let found = match project {
            None => self.bots.own(folder),
            Some(project) => {
                let ground = self.scheduling.grounds.get(project);
                let bots = ground.map_or_else(
                    || self.bots.of(self.workspace.project(project)),
                    |ground| &ground.bots,
                );
                bots.iter().find(|bot| bot.folder == *folder)
            }
        };
        let bot = found.and_then(|found| found.bot.as_ref().ok());
        bot.map_or_else(|| visible(folder).into_owned(), |bot| bot.name.clone())
    }

    pub(super) fn schedule_sheet(&self, screen: &Screen) -> Option<ScheduleSheet> {
        let sheet = screen.schedule_sheet.as_ref()?;
        let edited = sheet.schedule.as_deref();
        let edited = edited.and_then(|id| self.scheduling.kept.get(id));
        let only = screen.only.as_ref();
        let selected = screen.selected.as_deref();
        let current = || Some(self.workspace.current_project(selected)?.id.clone());
        let of_project = only.and_then(|(project, _)| project.clone());
        Some(ScheduleSheet {
            id: sheet.id.clone(),
            item: edited.map(|schedule| self.schedule_item(schedule)),
            bot: only.map(|(project, bot)| BotChoice {
                folder: bot.clone(),
                is_of_project: project.is_some(),
            }),
            project: of_project.or_else(current),
            projects: self.schedule_projects(),
            agents: self.schedule_agents(),
            default_agent: if only.is_some() {
                self.agents.first_bot().into()
            } else {
                self.agents.first().into()
            },
            first_times: Trigger::first(now(), time_offset)
                .iter()
                .map(trigger_item)
                .collect(),
            least_apart: LEAST_APART,
            most_apart: MOST_APART,
            refused: sheet.refused.clone(),
        })
    }

    pub(super) fn schedule_history(&self, screen: &Screen) -> Option<ScheduleHistory> {
        let shown = screen.schedule_history.as_ref()?;
        let schedule = self.scheduling.kept.get(&shown.schedule)?;
        Some(ScheduleHistory {
            id: shown.id.clone(),
            item: self.schedule_item(schedule),
            runs: schedule.runs.iter().map(|run| self.run_of(run)).collect(),
        })
    }

    fn schedule_item(&self, schedule: &Schedule) -> ScheduleItem {
        let plan = &schedule.plan;
        let project = self.workspace.project(&plan.project);
        let obstacle = self.scheduling.obstacles.get(&schedule.id);
        let is_past = schedule.has_passed(now());
        let sessions = snapshot::count(self.workspace.begun_by(&schedule.id).count());
        let checks_worktrees = self.looking.is_told(&Group::Schedule(schedule.id.clone()));
        ScheduleItem {
            id: schedule.id.clone(),
            name: schedule_name(schedule),
            bot: (plan.bot.as_ref()).map(|bot| self.bot_item(&plan.project, bot)),
            project: plan.project.clone(),
            project_name: project.map(|project| project.name.clone()),
            instruction: plan.instruction.clone(),
            place: match plan.place {
                RunPlace::Worktree => SchedulePlace::Worktree,
                RunPlace::Folder => SchedulePlace::Folder,
            },
            trigger: trigger_item(&plan.trigger),
            agent: plan.agent.clone().into(),
            agent_name: agent_name(&plan.agent),
            model: plan.model.clone(),
            effort: plan.effort.clone(),
            mode: agent_mode(plan.mode),
            on: schedule.on,
            can_switch: schedule.on || !is_past,
            is_past,
            can_edit: can_edit(schedule),
            can_run: self.can_run(&schedule.id),
            next: schedule.next(now(), time_offset).map(seconds),
            is_owed: schedule.on && schedule.owed,
            waits_for: self.waits_for(schedule),
            problem: if schedule.gave_up() {
                Some(tr!("schedules-gave-up"))
            } else {
                obstacle.map(Obstacle::text)
            },
            limit_resets_at: (schedule.on && schedule.owed)
                .then(|| self.scheduling.kept.held_until(&plan.agent, now()))
                .flatten()
                .map(seconds),
            can_review: matches!(obstacle, Some(Obstacle::NotAgreed { .. })),
            sessions,
            can_delete_sessions: sessions > 0 && !checks_worktrees,
            can_tidy: obstacle == Some(&Obstacle::TooManyWorktrees),
            checks_worktrees,
            is_busy: self.is_busy(&schedule.id),
            last: schedule.runs.first().map(|run| self.run_of(run)),
        }
    }

    /// Whom it waits for, once it is to begin.
    fn waits_for(&self, schedule: &Schedule) -> Option<FolderHolder> {
        let is_due =
            (schedule.on && schedule.owed) || self.scheduling.by_hand.contains(&schedule.id);
        is_due.then(|| self.holder_for(&schedule.id)).flatten()
    }

    /// Whether the user can begin a run now.
    fn can_run(&self, id: &str) -> bool {
        self.scheduling.kept.get(id).is_some_and(|schedule| {
            can_edit(schedule) && !self.is_busy(id) && self.waits_for(schedule).is_none()
        })
    }

    fn run_of(&self, run: &Run) -> ScheduleRun {
        let session = run.session.clone();
        let session = session.filter(|session| self.workspace.session(session).is_some());
        let waits = session
            .as_ref()
            .is_some_and(|id| activity_of(&self.lives, id) == Activity::NeedsApproval);
        let entry = session.as_ref().and_then(|id| self.workspace.session(id));
        let is_booked = entry.is_some_and(is_booked);
        let result = match run.state {
            RunState::Running if waits => RunResult::Waits,
            RunState::Running if is_booked => RunResult::Booked,
            RunState::Running => RunResult::Running,
            RunState::Done => RunResult::Done,
            RunState::Failed => RunResult::Failed,
            RunState::Stopped => RunResult::Stopped,
            RunState::Interrupted => RunResult::Interrupted,
            RunState::Limited => RunResult::Limited,
        };
        ScheduleRun {
            at: seconds(run.at),
            due: run.late_for().map(seconds),
            by_hand: run.cause == Cause::Hand,
            session,
            meaning: snapshot::run_meaning(&result),
            result,
            skipped: run.skipped.iter().copied().map(skipped_item).collect(),
        }
    }

    fn schedule_projects(&self) -> Vec<ScheduleProject> {
        let entry = |found: &Found, project: Option<&Project>, look, others| {
            let bot = found.bot.as_ref().ok()?;
            let item = snapshot::bot(&found.folder, &bot.name, &look);
            Some(self.schedule_bot(project, item, others))
        };
        let of = |project: &Project| {
            let ground = self.scheduling.grounds.get(&project.id);
            let of_project = ground.map_or(&[][..], |ground| &ground.bots);
            let theirs = of_project.iter().filter_map(|bot| {
                let look = look_of(project, &bot.folder);
                entry(bot, Some(project), look, &self.bots.own)
            });
            let own = self.bots.own.iter();
            let own = own.filter_map(|bot| {
                let look = own_look(&self.workspace, &bot.folder);
                entry(bot, None, look, of_project)
            });
            ScheduleProject {
                id: project.id.clone(),
                name: project.name.clone(),
                problem: ground
                    .and_then(|ground| ground.problem.as_ref())
                    .map(Obstacle::text),
                needs_folder: self.has_no_commit(&project.id),
                bots: theirs.chain(own).collect(),
                refused_modes: refused_modes(&folder_of_runs(project, RunPlace::Worktree)),
                refused_modes_in_folder: refused_modes(&folder_of_runs(project, RunPlace::Folder)),
            }
        };
        self.workspace.projects.iter().map(of).collect()
    }

    /// As last read, so there are no worktrees of it.
    fn has_no_commit(&self, project: &str) -> bool {
        let ground = self.scheduling.grounds.get(project);
        ground.is_some_and(|ground| !ground.has_commit && ground.problem.is_none())
    }

    pub(super) fn schedule_agents(&self) -> Vec<ScheduleAgent> {
        let known = AgentId::known();
        known
            .filter_map(|id| {
                let agent = redshift_agent::agent(&id)?;
                let offers = self.agents.offers.get(&id);
                let models = agent
                    .models()
                    .or_else(|| offers.map(|offers| offers.models.clone()))
                    .unwrap_or_default();
                let efforts = offers.into_iter().flat_map(|offers| &offers.efforts);
                let defaults = self.agents.defaults(id.clone());
                Some(ScheduleAgent {
                    name: agent.name().to_owned(),
                    problem: self.agent_problem(&id),
                    bot_problem: bot_problem(&id),
                    modes: agent
                        .abilities()
                        .modes
                        .iter()
                        .copied()
                        .filter(|mode| *mode != Mode::Full)
                        .map(agent_mode)
                        .collect(),
                    models: models
                        .into_iter()
                        .map(|model| ModelItem {
                            id: model.id,
                            name: visible(&model.name).into_owned(),
                        })
                        .collect(),
                    efforts: efforts
                        .map(|(model, efforts)| ScheduleEfforts {
                            model: model.clone(),
                            efforts: snapshot::effort_items(efforts),
                        })
                        .collect(),
                    id: id.into(),
                    model: defaults.model,
                    effort: defaults.effort,
                    mode: agent_mode(mode_by_itself(defaults.mode, agent.abilities().modes)),
                })
            })
            .collect()
    }
}

impl State {
    /// Tells the user, at launch, that their schedules could not be read.
    pub(super) fn tell_if_lost(&mut self) {
        if self.scheduling.is_lost {
            self.tell_user(None, || {
                (tr!("schedules-lost-title"), tr!("schedules-lost"))
            });
        }
    }
}

/// How the user finds it again: the first line of what it says.
pub(super) fn schedule_name(schedule: &Schedule) -> String {
    title_of(&visible(&schedule.plan.instruction))
}

fn ground(folder: PathBuf) -> Ground {
    let has_folder = folder.is_dir();
    Ground {
        problem: (!has_folder).then(|| Obstacle::NoFolder(folder.clone())),
        has_commit: work::repository(&folder).is_some_and(|repository| repository.has_commit()),
        bots: bots::read_all(&Home::Project(folder)),
    }
}

/// Why no bot can work with the agent.
pub(super) fn bot_problem(id: &AgentId) -> Option<String> {
    let state = || tr!("agent-state-no-bots");
    (!can_be_bot(id)).then(|| tr!("agent-state-named", agent = agent_name(id), state = state()))
}

/// What works by itself in place of `mode`: never full access, nor what the agent is not able to.
pub(super) fn mode_by_itself(mode: Mode, able: &[Mode]) -> Mode {
    let mode = mode.min(Mode::Auto);
    if able.contains(&mode) {
        mode
    } else {
        Mode::Ask
    }
}

/// What the folders are in that the runs work in, or the folder itself.
fn folder_of_runs(project: &Project, place: RunPlace) -> PathBuf {
    match place {
        RunPlace::Worktree => {
            real(profile::worktrees()).join(redshift_git::folder_name(&project.name))
        }
        RunPlace::Folder => real(project.path.clone()),
    }
}

/// Whether a schedule cannot have this mode, since the files of bots are in `folder`. The automatic
/// one is refused without a bot too.
fn is_refused(agent: &AgentId, mode: Mode, has_bot: bool, folder: &Path) -> bool {
    (has_bot || mode == Mode::Auto)
        && redshift_agent::agent(agent).is_some_and(|agent| refuses(agent, mode, folder))
}

fn refused_modes(folder: &Path) -> Vec<RefusedMode> {
    let all = AgentId::known().flat_map(|agent| Mode::ALL.map(|mode| (agent.clone(), mode)));
    all.filter(|(agent, mode)| is_refused(agent, *mode, true, folder))
        .map(|(agent, mode)| RefusedMode {
            without_bot: is_refused(&agent, mode, false, folder),
            agent: agent.into(),
            mode: agent_mode(mode),
        })
        .collect()
}

/// The time that the user chose, or what is wrong with it. One that has passed can stay as it was
/// `before`.
fn chosen_trigger(
    chosen: &ScheduleTrigger,
    before: Option<&Trigger>,
    now: i64,
) -> Result<Trigger, String> {
    let trigger = match chosen {
        ScheduleTrigger::Every { minutes } => Trigger::Every { minutes: *minutes },
        ScheduleTrigger::Days { days, .. } if days.is_empty() => {
            return Err(tr!("schedules-days-none"));
        }
        ScheduleTrigger::Days { days, at } => Trigger::Days {
            days: days.iter().copied().collect(),
            at: *at,
        },
        ScheduleTrigger::Once { at } => Trigger::Once { at: *at },
        ScheduleTrigger::Unknown {} => return Err(tr!("schedules-incomplete")),
    };
    match (trigger.flaw(), &trigger) {
        (Some(Flaw::TooOften), _) => Err(tr!("schedules-too-often", minutes = LEAST_APART)),
        (Some(Flaw::TooRare), _) => Err(tr!("schedules-too-rare", hours = MOST_APART / 60)),
        (Some(Flaw::NoTime), _) => Err(tr!("schedules-incomplete")),
        (None, Trigger::Once { at }) if *at <= now && before != Some(&trigger) => {
            Err(tr!("schedules-once-past"))
        }
        (None, _) => Ok(trigger),
    }
}

/// Saving would replace a trigger that this version does not know.
fn can_edit(schedule: &Schedule) -> bool {
    !matches!(schedule.plan.trigger, Trigger::Unknown(_))
}

fn trigger_item(trigger: &Trigger) -> ScheduleTrigger {
    match trigger {
        Trigger::Every { minutes } => ScheduleTrigger::Every { minutes: *minutes },
        Trigger::Days { days, at } => ScheduleTrigger::Days {
            days: days.iter().copied().collect(),
            at: *at,
        },
        Trigger::Once { at } => ScheduleTrigger::Once { at: *at },
        Trigger::Unknown(_) => ScheduleTrigger::Unknown {},
    }
}

fn skipped_item(skipped: Skipped) -> SkippedTimes {
    SkippedTimes {
        why: match skipped.why {
            Why::Running => SkipReason::Running,
            Why::Waiting => SkipReason::Waiting,
            Why::InUse => SkipReason::InUse,
        },
        times: skipped.times,
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    use redshift_agent::{Approval, Event};
    use redshift_core::operation::{Kind, Operation};
    use redshift_core::timeline::ToolKind;
    use redshift_core::workspace::{BotAgent, Look};

    use super::super::agents::testing::NoBot;
    use super::super::attention::seen;
    use super::super::clearing::finish;
    use super::super::testing::{take, with_sessions};
    use super::super::{
        STATE, add_screen, close_screen, open_screen, part_screen, perform, shut_down,
    };
    use super::*;
    use crate::agent::testing::leaver;
    use crate::leftovers::testing::{is_alone, run_alone};
    use crate::operation::Run;
    use crate::process::testing::idle;
    use crate::work::Preparing;
    use redshift_protocol::contract::{AgentMode, Departure};
    use redshift_protocol::message::Sight;
    use redshift_protocol::message::Wish;

    const AT: ScreenId = ScreenId::WINDOW;

    /// The sessions "a", "b" and "c", and a schedule whose run goes on in "a". No screen is there.
    struct App {
        data: PathBuf,
        schedule: String,
    }

    impl App {
        fn new() -> Self {
            let (mut state, data) = with_sessions();
            let plan = Plan {
                bot: Some(BotRef::Own("checker".into())),
                project: state.workspace.projects[0].id.clone(),
                instruction: "Look".into(),
                place: RunPlace::Worktree,
                trigger: Trigger::Every { minutes: 60 },
                agent: AgentId::ClaudeCode,
                model: None,
                effort: None,
                mode: Mode::Auto,
            };
            let mut entry = Schedule::new(plan, 0);
            entry.begin(Cause::Time, "a", 1);
            let schedule = entry.id.clone();
            state.scheduling.kept.all.push(entry);
            STATE.set(Some(state));
            part_screen(AT);
            Self { data, schedule }
        }

        fn edit<R>(&self, f: impl FnOnce(&mut Schedule) -> R) -> R {
            on(|state| f(state.scheduling.kept.get_mut(&self.schedule).unwrap()))
        }

        /// The next time comes. Returns what is said then of the times that passed.
        fn next(&self, now: i64) -> Vec<(SkipReason, u32)> {
            self.edit(|entry| entry.owed = true);
            assert!(on(|state| state.begin_what_is_owed(now)), "nothing begins");
            let run = self.edit(|entry| {
                assert!(!entry.owed);
                entry.runs[0].clone()
            });
            let skipped = on(|state| state.run_of(&run)).skipped.into_iter();
            skipped
                .map(|skipped| (skipped.why, skipped.times))
                .collect()
        }

        fn note(&self, obstacle: Option<Obstacle>, cause: Option<Cause>) {
            on(|state| state.note(&self.schedule, obstacle, cause));
        }

        /// It cannot run at its time.
        fn block(&self) {
            self.note(Some(Obstacle::NoRepository), Some(Cause::Time));
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            drop(STATE.take());
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    /// The app is there, but not in front.
    fn connect(at: ScreenId) {
        open_screen(at, "en", None);
        seen(at, Sight::default());
    }

    /// The host ends and begins again.
    fn restart() {
        on(|state| {
            let _ = state.save_schedules();
            state.scheduling = Scheduling::load(&state.store, &state.workspace);
        });
    }

    /// The texts of the notices that were sent to the screen since the last time.
    fn told(at: ScreenId) -> Vec<String> {
        let sent = on(|state| take(state, at)).into_iter();
        sent.filter_map(|what| match what {
            ToScreen::Notify {
                notification: notice,
            } => Some(notice.text),
            _ => None,
        })
        .collect()
    }

    fn approval() -> Approval {
        Approval {
            id: "x".into(),
            tool: "Bash".into(),
            kind: ToolKind::Command,
            detail: "ls".into(),
            text: "ls".into(),
            reason: None,
            session_scope: Vec::new(),
        }
    }

    fn blocked() -> Vec<String> {
        vec![tr!("schedules-notify-blocked")]
    }

    #[test]
    fn a_run_is_called_after_its_instruction() {
        let app = App::new();
        let read = Read {
            name: "Checker".into(),
            description: String::new(),
            soul: redshift_core::bot::Soul::default(),
            skills: Vec::new(),
            files: vec![("SOUL.md".into(), String::new())],
            mark: String::new(),
        };
        let long = "x".repeat(100);
        for (instruction, title) in [
            (
                "\nLook at\u{200B} it\nand more",
                "Look at⟨U+200B⟩ it".to_owned(),
            ),
            (&long, title_of(&long)),
        ] {
            app.edit(|entry| entry.plan.instruction = instruction.into());
            on(|state| {
                assert!(
                    state
                        .begin_run(&app.schedule, Cause::Hand, Some(&read))
                        .is_ok()
                );
                let session = state.workspace.begun_by(&app.schedule).next().unwrap();
                assert_eq!(session.title, title);
            });
        }
    }

    /// The agent of new sessions, which cannot work as a bot here.
    fn with_codex() -> (App, NoBot) {
        let (app, no_bot) = (App::new(), NoBot::new(AgentId::Codex));
        on(|state| {
            state.agents.settings.agent = Some(AgentId::Codex);
            assert_eq!(state.agents.first(), AgentId::Codex);
            assert_eq!(state.agents.first_bot(), AgentId::ClaudeCode);
        });
        (app, no_bot)
    }

    #[test]
    fn an_agent_that_cannot_be_a_bot_gets_no_schedule_with_one() {
        let (app, _no_bot) = with_codex();
        let mut draft = draft(&app);
        on(|state| {
            let agents = state.schedule_agents();
            assert!(agents.iter().all(|it| it.problem.is_none()));
            let barred: Vec<_> = agents
                .iter()
                .filter(|it| it.bot_problem.is_some())
                .collect();
            let [codex] = &*barred else {
                panic!("{barred:?}");
            };
            assert_eq!(codex.id, String::from(AgentId::Codex));

            let before = state.scheduling.kept.get(&app.schedule).unwrap().clone();
            draft.agent = codex.id.clone();
            let refused = tr!("agent-no-bots", agent = "Codex");
            let refused = (Some(SchedulePart::Agent), refused);
            assert_eq!(state.keep_schedule(&draft).unwrap_err(), refused);
            assert_eq!(state.scheduling.kept.get(&app.schedule), Some(&before));
            draft.agent = AgentId::ClaudeCode.into();
            assert!(state.keep_schedule(&draft).is_ok());
        });
        let entry = app.edit(|entry| {
            entry.plan.agent = AgentId::Codex;
            entry.clone()
        });
        let found = Examined {
            has_folder: true,
            has_commit: true,
            bot: None,
            worktrees: 0,
        };
        let obstacle = on(|state| state.obstacle(&entry, &found));
        assert_eq!(obstacle, bot_problem(&AgentId::Codex).map(Obstacle::Agent));
    }

    #[test]
    fn without_a_bot_any_agent_can_be_chosen() {
        let (app, _no_bot) = with_codex();
        let mut draft = draft(&app);
        draft.bot = None;
        draft.agent = AgentId::Codex.into();
        on(|state| {
            draft.mode = AgentMode::Full;
            let (part, _) = state.keep_schedule(&draft).unwrap_err();
            assert_eq!(part, Some(SchedulePart::Mode));
            draft.mode = AgentMode::Auto;
            assert!(state.keep_schedule(&draft).is_ok());

            let entry = state.scheduling.kept.get(&app.schedule).unwrap().clone();
            let found = Examined {
                has_folder: true,
                has_commit: true,
                bot: None,
                worktrees: 0,
            };
            assert_eq!(state.obstacle(&entry, &found), None);
            let alone = Beginning::alone("Look".into());
            let session = state.workspace.add_scheduled(&entry, alone, 1).unwrap();
            let session = state.workspace.session(&session).unwrap();
            assert_eq!(
                (&session.agent, session.has_bot()),
                (&AgentId::Codex, false)
            );
            assert_eq!(session.mode, Mode::Auto);
        });
    }

    #[test]
    fn a_new_schedule_begins_with_the_agent_of_new_sessions_unless_it_is_for_a_bot() {
        let _both = with_codex();
        let first = |only: Option<OnlyBot>| {
            on(|state| {
                state.screens.get_mut(AT).unwrap().schedule_sheet = None;
                state.edit_schedule(AT, None);
                state.screens.get_mut(AT).unwrap().only = only;
                let screen = state.screens.get(AT).unwrap();
                state.schedule_sheet(screen).unwrap().default_agent
            })
        };
        assert_eq!(first(None), String::from(AgentId::Codex));
        let bot = Some((None, "checker".to_owned()));
        assert_eq!(first(bot), String::from(AgentId::ClaudeCode));
    }

    #[test]
    fn a_mode_in_which_a_bot_could_change_its_files_is_refused_where_they_are() {
        let app = App::new();
        let beside = super::super::bots::testing::beside_own();
        on(|state| state.workspace.projects[0].path = beside);
        let of_folder = on(|state| state.schedule_projects().remove(0).refused_modes_in_folder);
        let mut draft = draft(&app);
        draft.place = SchedulePlace::Folder;
        let bot = draft.bot.clone();
        for (agent, mode, with_bot, without) in [
            (AgentId::Codex, Mode::Ask, false, false),
            (AgentId::Codex, Mode::AcceptEdits, true, false),
            (AgentId::Codex, Mode::Auto, true, true),
            (AgentId::Antigravity, Mode::AcceptEdits, false, false),
            (AgentId::Antigravity, Mode::Auto, true, true),
            (AgentId::ClaudeCode, Mode::Auto, false, false),
        ] {
            let name = agent_name(&agent);
            let shown = of_folder
                .iter()
                .find(|it| it.agent == String::from(agent.clone()) && it.mode == agent_mode(mode));
            assert_eq!(shown.is_some(), with_bot, "{name}, {mode:?}");
            assert_eq!(shown.is_some_and(|it| it.without_bot), without);
            for (bot, is_refused) in [(bot.clone(), with_bot), (None, without)] {
                draft.bot = bot;
                draft.agent = agent.clone().into();
                draft.mode = agent_mode(mode);
                let kept = on(|state| state.keep_schedule(&draft));
                let refused = kept.err();
                assert_eq!(refused.is_some(), is_refused, "{name}, {mode:?}");
                let obstacle = Obstacle::ModeWithBot(agent.clone(), mode);
                if let Some((part, problem)) = refused {
                    assert_eq!(part, Some(SchedulePart::Mode));
                    assert_eq!(problem, obstacle.text());
                    assert!(problem.contains(&snapshot::mode_name(mode)));
                }
                let entry = app.edit(|entry| {
                    entry.plan.bot = draft.bot.as_ref().map(|_| BotRef::Own("checker".into()));
                    entry.plan.place = RunPlace::Folder;
                    (entry.plan.agent, entry.plan.mode) = (agent.clone(), mode);
                    entry.clone()
                });
                let found = Examined {
                    has_folder: true,
                    has_commit: true,
                    bot: None,
                    worktrees: 0,
                };
                let now = on(|state| state.obstacle(&entry, &found));
                assert_eq!(now, is_refused.then_some(obstacle), "{name}, {mode:?}");
            }
        }
    }

    #[test]
    fn a_bot_says_what_a_new_schedule_begins_with_and_changes_none_that_is_saved() {
        let app = App::new();
        on(|state| {
            let head = crate::bots::Head {
                name: "Checker".into(),
                description: String::new(),
            };
            state.bots.own.push(Found {
                folder: "checker".into(),
                bot: Ok(head),
            });
        });
        let with = || {
            on(|state| {
                let projects = state.schedule_projects();
                let mut bots = projects[0].bots.iter();
                bots.find(|bot| bot.bot.id == "checker")
                    .unwrap()
                    .with
                    .clone()
            })
        };
        let saved = || app.edit(|entry| entry.plan.clone());
        assert_eq!(with(), None);
        let before = saved();
        on(|state| {
            let agent = Some(BotAgent {
                agent: AgentId::Antigravity,
                model: Some("g".into()),
            });
            let workspace = &mut state.workspace;
            workspace.keep_bot("checker", Look::default(), agent);
        });
        let expected = ScheduleMeans {
            agent: AgentId::Antigravity.into(),
            model: Some("g".into()),
            effort: None,
        };
        assert_eq!(with(), Some(expected));
        assert_eq!(saved(), before);
    }

    #[test]
    fn no_schedule_begins_with_a_mode_that_its_agent_lacks() {
        let without = [Mode::Ask, Mode::AcceptEdits, Mode::Full];
        for (settled, able, expected) in [
            (Mode::Full, &Mode::ALL[..], Mode::Auto),
            (Mode::Full, &without[..], Mode::Ask),
            (Mode::AcceptEdits, &without[..], Mode::AcceptEdits),
        ] {
            assert_eq!(mode_by_itself(settled, able), expected);
        }
    }

    #[test]
    fn a_time_that_passes_says_why() {
        let app = App::new();
        on(|state| state.lives.get_mut("a").unwrap().working_since = Some(1));
        assert_eq!(app.next(2), [(SkipReason::Running, 1)]);
        assert_eq!(app.next(3), [(SkipReason::Running, 2)]);
        on(|state| state.happened("a", Event::ApprovalRequested(approval())));
        let running = (SkipReason::Running, 2);
        assert_eq!(app.next(4), [running.clone(), (SkipReason::Waiting, 1)]);
        let waiting = (SkipReason::Waiting, 2);
        assert_eq!(app.next(5), [running.clone(), waiting.clone()]);
        app.edit(|entry| entry.finish("a", Ending::Done, 1));
        assert_eq!(
            app.next(6),
            [running.clone(), waiting.clone(), (SkipReason::InUse, 1)],
            "it asks the user"
        );
        on(|state| state.lives.get_mut("a").unwrap().exchange.approvals.clear());
        assert_eq!(
            app.next(7),
            [running, waiting, (SkipReason::InUse, 2)],
            "it works"
        );
        assert_eq!(app.edit(|entry| entry.runs.len()), 1);
        on(|state| state.lives.get_mut("a").unwrap().working_since = None);
        assert!(!on(|state| state.is_busy(&app.schedule)));
    }

    #[test]
    fn a_notice_waits_for_the_first_screen_that_comes() {
        let app = App::new();
        app.block();
        app.block();
        assert!(!app.edit(|entry| entry.told), "nobody was");
        let far = add_screen().unwrap();
        connect(far);
        connect(AT);
        assert_eq!((told(far), told(AT)), (blocked(), Vec::new()));
        assert!(app.edit(|entry| entry.told));
        app.block();
        part_screen(AT);
        connect(AT);
        assert_eq!((told(far), told(AT)), (Vec::new(), Vec::new()), "once");
        close_screen(far);
    }

    #[test]
    fn every_screen_that_is_there_is_told_at_once() {
        let app = App::new();
        let far = add_screen().unwrap();
        connect(far);
        connect(AT);
        app.block();
        assert_eq!((told(far), told(AT)), (blocked(), blocked()));
    }

    #[test]
    fn a_notice_that_is_over_is_not_sent_later() {
        let app = App::new();
        app.block();
        app.note(None, None);
        connect(AT);
        assert_eq!(told(AT), Vec::<String>::new(), "it can run again");
        part_screen(AT);
        app.block();
        let schedule = app.schedule.clone();
        on(|state| state.drop_schedules(|other| other.id == schedule));
        connect(AT);
        assert_eq!(told(AT), Vec::<String>::new(), "it was deleted");
    }

    #[test]
    fn what_was_seen_is_not_told_to_the_next_screen() {
        let app = App::new();
        app.block();
        connect(AT);
        assert_eq!(told(AT), blocked());
        on(|state| state.show_schedules(AT, None));
        let far = add_screen().unwrap();
        connect(far);
        assert_eq!(told(far), Vec::<String>::new());
    }

    #[test]
    fn a_schedule_that_gave_up_with_no_screen_there_is_told_later() {
        let app = App::new();
        app.edit(|entry| {
            entry.failures = 2;
            entry.failing_since = Some(0);
        });
        on(|state| state.end_run("a", Some(Outcome::Failed), 1));
        connect(AT);
        assert_eq!(told(AT), [tr!("schedules-notify-gave-up")]);
        assert!(!app.edit(|entry| entry.told), "nothing is in its way");
    }

    #[test]
    fn after_a_restart_only_what_nobody_was_told_is_told() {
        let app = App::new();
        app.block();
        restart();
        app.block();
        connect(AT);
        assert_eq!(told(AT), blocked());
        on(|state| state.has_notices(AT, u64::MAX));
        part_screen(AT);
        restart();
        app.block();
        connect(AT);
        assert_eq!(told(AT), Vec::<String>::new());
    }

    #[test]
    fn a_time_that_comes_before_the_app_quits_stays_owed() {
        let app = App::new();
        on(|state| state.lives.get_mut("a").unwrap().working_since = Some(1));
        app.edit(|entry| entry.owed = true);
        let runs = || app.edit(|entry| (entry.owed, entry.runs[0].skipped.len()));
        super::super::depart(
            AT,
            Some(Wish {
                purpose: Departure::Quit,
                agreed: Vec::new(),
            }),
        );
        on(State::look_at_clock);
        assert_eq!(runs(), (true, 0), "neither begun nor skipped");
        super::super::depart(AT, None);
        assert_eq!(runs(), (false, 1), "the last run still goes on");
    }

    /// The schedule is for one moment, which has come: its run goes on in "a".
    fn only_once(app: &App) {
        app.edit(|entry| {
            entry.plan.trigger = Trigger::Once { at: 1 };
            entry.checked_through = 1;
        });
    }

    fn is_there(app: &App) -> bool {
        on(|state| state.scheduling.kept.get(&app.schedule).is_some())
    }

    #[test]
    fn a_schedule_for_one_moment_goes_once_that_is_done() {
        let app = App::new();
        only_once(&app);
        on(|state| state.end_run("a", Some(Outcome::Done), 1));
        assert!(!is_there(&app));
        assert!(on(|state| state.workspace.session("a").is_some()));
        restart();
        assert!(!is_there(&app));
    }

    #[test]
    fn a_schedule_for_one_moment_stays_off_if_that_failed() {
        let app = App::new();
        only_once(&app);
        on(|state| state.end_run("a", Some(Outcome::Failed), 1));
        let schedule = app.schedule.clone();
        let turn = Action::SetScheduleOn { schedule, on: true };
        on(|state| state.perform_schedule(AT, turn));
        let item = on(|state| {
            let entry = state.scheduling.kept.get(&app.schedule).unwrap();
            state.schedule_item(entry)
        });
        assert!(!item.on && item.is_past);
    }

    #[test]
    fn what_can_be_done_with_a_schedule_is_said_with_it() {
        let app = App::new();
        let item = || {
            on(|state| {
                let entry = state.scheduling.kept.get(&app.schedule).unwrap();
                state.schedule_item(entry)
            })
        };
        let schedule = || app.schedule.clone();
        let ready = item();
        assert!(ready.can_edit && !ready.can_run && ready.can_switch);
        on(|state| state.end_run("a", Some(Outcome::Done), 1));
        assert!(item().can_run && !item().can_delete_sessions);
        on(|state| state.workspace.sessions[0].schedule = Some(schedule()));
        assert!(item().can_delete_sessions);

        on(|state| {
            let entry = state.scheduling.kept.get_mut(&schedule()).unwrap();
            entry.plan.trigger = Trigger::Unknown(serde_json::json!({"type": "webhook"}));
        });
        let unknown = item();
        assert!(!unknown.can_edit && !unknown.can_run);
        on(|state| {
            let schedule = Some(schedule());
            state.perform_schedule(AT, Action::EditSchedule { schedule });
        });
        assert!(on(|state| state
            .screens
            .get(AT)
            .unwrap()
            .schedule_sheet
            .is_none()));

        on(|state| {
            let entry = state.scheduling.kept.get_mut(&schedule()).unwrap();
            entry.plan.trigger = Trigger::Once { at: 1 };
            entry.on = false;
        });
        assert!(!item().can_switch && item().can_edit);
    }

    #[test]
    fn a_schedule_that_is_open_on_a_screen_stays_until_that_is_closed() {
        let app = App::new();
        only_once(&app);
        let schedule = Some(app.schedule.clone());
        on(|state| state.perform_schedule(AT, Action::EditSchedule { schedule }));
        on(|state| state.end_run("a", Some(Outcome::Done), 1));
        assert!(is_there(&app));
        on(|state| {
            let sheet = state.schedule_sheet(state.screens.get(AT).unwrap());
            let sheet = sheet.unwrap().id;
            state.perform_schedule(AT, Action::CloseSchedule { sheet });
        });
        assert!(!is_there(&app));
    }

    #[test]
    fn the_history_is_open_beside_no_editor_and_keeps_a_schedule_that_is_over() {
        let app = App::new();
        only_once(&app);
        let perform = |action| on(|state| state.perform_schedule(AT, action));
        let shown = || {
            on(|state| {
                let screen = state.screens.get(AT).unwrap();
                let history = state.schedule_history(screen);
                (history, state.schedule_sheet(screen).is_some())
            })
        };
        let schedule = app.schedule.clone();
        perform(Action::ShowScheduleHistory { schedule });
        let sheet = shown().0.unwrap().id;
        perform(Action::CloseSchedule { sheet });
        assert!(shown().0.is_none());
        let schedule = app.schedule.clone();
        perform(Action::ShowScheduleHistory { schedule });
        on(|state| state.end_run("a", Some(Outcome::Done), 1));
        let (history, edits) = shown();
        assert_eq!(history.unwrap().runs[0].result, RunResult::Done);
        assert!(!edits);
        let schedule = Some(app.schedule.clone());
        perform(Action::EditSchedule { schedule });
        assert!(shown().0.is_none() && shown().1 && is_there(&app));
        let schedule = app.schedule.clone();
        perform(Action::ShowScheduleHistory { schedule });
        assert!(shown().0.is_none(), "what is typed is not covered");
        let sheet = on(|state| state.schedule_sheet(state.screens.get(AT).unwrap()));
        let sheet = sheet.unwrap().id;
        perform(Action::CloseSchedule { sheet });
        assert!(!is_there(&app));
    }

    /// A draft of the schedule as it is.
    fn draft(app: &App) -> ScheduleDraft {
        let item = on(|state| {
            let entry = state.scheduling.kept.get(&app.schedule).unwrap();
            state.schedule_item(entry)
        });
        ScheduleDraft {
            id: "d".into(),
            schedule: Some(item.id),
            bot: item.bot.map(|bot| BotChoice {
                folder: bot.bot.id,
                is_of_project: bot.is_of_project,
            }),
            project: item.project,
            instruction: item.instruction,
            place: item.place,
            trigger: item.trigger,
            agent: item.agent,
            model: item.model,
            effort: item.effort,
            mode: item.mode,
        }
    }

    #[test]
    fn a_schedule_without_a_bot_begins_a_session_without_one() {
        let app = App::new();
        app.edit(|entry| entry.finish("a", Ending::Done, 1));
        let mut draft = draft(&app);
        draft.bot = None;
        assert!(on(|state| state.keep_schedule(&draft)).is_ok());
        let found = || Examined {
            has_folder: true,
            has_commit: true,
            bot: None,
            worktrees: 0,
        };
        on(|state| {
            let entry = state.scheduling.kept.get(&app.schedule).unwrap();
            assert_eq!(state.obstacle(entry, &found()), None);
            state.examined(&app.schedule, Some(Cause::Hand), found());
            let session = state.workspace.begun_by(&app.schedule).next().unwrap();
            assert_eq!((&session.bot, &session.project_bot), (&None, &None));
            state.drop_schedules(|entry| is_with(entry, None, "checker"));
        });
        assert!(is_there(&app), "the bot is none of its");
    }

    type Change = fn(&mut ScheduleDraft);

    /// The schedule works in the project's folder, and its last run is over.
    fn in_folder() -> (App, Box<dyn Fn(Cause)>) {
        let app = App::new();
        app.edit(|entry| {
            entry.finish("a", Ending::Done, 1);
            entry.plan.place = RunPlace::Folder;
            entry.plan.bot = None;
        });
        let schedule = app.schedule.clone();
        let examined = move |cause| {
            let found = Examined {
                has_folder: true,
                has_commit: false,
                bot: None,
                worktrees: MOST_WORKTREES,
            };
            on(|state| state.examined(&schedule, Some(cause), found));
        };
        (app, Box::new(examined))
    }

    fn began(app: &App) -> usize {
        on(|state| state.workspace.begun_by(&app.schedule).count())
    }

    fn waits_for(app: &App) -> Option<(String, HolderState)> {
        on(|state| {
            let entry = state.scheduling.kept.get(&app.schedule).unwrap();
            let holder = state.schedule_item(entry).waits_for;
            holder.map(|holder| (holder.session, holder.why))
        })
    }

    #[test]
    fn a_run_in_the_folder_waits_until_nothing_else_works_there() {
        let (app, examined) = in_folder();
        app.edit(|entry| entry.owed = true);
        for waits in [false, true] {
            on(|state| {
                let live = state.lives.get_mut("b").unwrap();
                live.working_since = (!waits).then_some(1);
                if waits {
                    live.exchange.approvals.push(approval());
                }
            });
            examined(Cause::Time);
            let why = if waits {
                HolderState::Waiting
            } else {
                HolderState::Working
            };
            assert_eq!(waits_for(&app), Some(("b".into(), why)));
            assert_eq!(began(&app), 0);
            assert!(!on(|state| state.begin_what_is_owed(now())));
            assert!(app.edit(|entry| entry.owed), "it is not skipped");
        }
        on(|state| {
            state.lives.get_mut("b").unwrap().exchange.approvals.clear();
            state.workspace.session_mut("b").unwrap().limit = Some(Limit {
                resets_at: 0,
                stage: Stage::Booked { at: i64::MAX },
                refused: 0,
                for_watch: false,
                frees_queue: false,
            });
        });
        assert_eq!(waits_for(&app), None, "a usage limit is no work");
        examined(Cause::Time);
        assert_eq!(began(&app), 1);
        let place = on(|state| {
            let mut sessions = state.workspace.begun_by(&app.schedule);
            sessions.next().unwrap().place.clone()
        });
        assert_eq!(place, Place::Folder);
    }

    #[test]
    fn a_command_that_was_left_running_holds_the_folder_by_its_own_name() {
        let (app, examined) = in_folder();
        let set = |agent| on(|state| state.lives.get_mut("b").unwrap().exchange.agent = agent);
        set(Some(leaver(idle())));
        examined(Cause::Hand);
        let holder = Some(("b".into(), HolderState::LeftRunning));
        assert_eq!(waits_for(&app), holder);
        assert_eq!(began(&app), 0);
        set(None);
        assert_eq!(waits_for(&app), None);
    }

    #[test]
    fn work_in_a_worktree_does_not_hold_up_the_folder() {
        let (app, examined) = in_folder();
        on(|state| {
            state.lives.get_mut("b").unwrap().working_since = Some(1);
            state.workspace.session_mut("b").unwrap().place = Place::NewWorktree;
        });
        examined(Cause::Hand);
        assert_eq!(began(&app), 1);
    }

    #[test]
    fn what_the_user_begins_waits_for_the_folder_too_and_is_forgotten_with_the_app() {
        let (app, examined) = in_folder();
        let work = |since| on(|state| state.lives.get_mut("b").unwrap().working_since = since);
        work(Some(1));
        examined(Cause::Hand);
        assert!(waits_for(&app).is_some() && began(&app) == 0);
        work(None);
        on(|state| state.begin_what_is_owed(now()));
        assert!(on(|state| state.scheduling.begins.contains(&app.schedule)));
        examined(Cause::Hand);
        assert_eq!(began(&app), 1, "once");
        assert!(on(|state| state.scheduling.by_hand.is_empty()));

        let (app, examined) = in_folder();
        work(Some(1));
        examined(Cause::Hand);
        restart();
        assert_eq!(waits_for(&app), None);
    }

    #[test]
    fn without_a_commit_the_folder_has_to_be_chosen() {
        let app = App::new();
        let mut draft = draft(&app);
        on(|state| {
            let ground = Ground::default();
            state
                .scheduling
                .grounds
                .insert(draft.project.clone(), ground);
        });
        let (part, _) = on(|state| state.keep_schedule(&draft)).unwrap_err();
        assert_eq!(part, Some(SchedulePart::Place));
        draft.place = SchedulePlace::Folder;
        assert!(on(|state| state.keep_schedule(&draft)).is_ok());
        assert_eq!(app.edit(|entry| entry.plan.place), RunPlace::Folder);
    }

    #[test]
    fn a_draft_is_refused_with_where_that_can_be_changed() {
        let app = App::new();
        let ways: [(Change, SchedulePart); 8] = [
            (
                |it| it.instruction = " \n".into(),
                SchedulePart::Instruction,
            ),
            (|it| it.project = "gone".into(), SchedulePart::Project),
            (
                |it| it.trigger = ScheduleTrigger::Every { minutes: 29 },
                SchedulePart::Time,
            ),
            (
                |it| it.trigger = ScheduleTrigger::Every { minutes: 1441 },
                SchedulePart::Time,
            ),
            (
                |it| {
                    it.trigger = ScheduleTrigger::Days {
                        days: Vec::new(),
                        at: 0,
                    };
                },
                SchedulePart::Time,
            ),
            (
                |it| it.trigger = ScheduleTrigger::Once { at: 9 },
                SchedulePart::Time,
            ),
            (|it| it.agent = "other".into(), SchedulePart::Agent),
            (
                |it| it.mode = redshift_protocol::contract::AgentMode::Full,
                SchedulePart::Mode,
            ),
        ];
        let before = app.edit(|entry| entry.clone());
        for (change, part) in ways {
            let mut draft = draft(&app);
            change(&mut draft);
            let (found, problem) = on(|state| state.keep_schedule(&draft)).unwrap_err();
            assert_eq!(found, Some(part), "{problem}");
            assert_eq!(app.edit(|entry| entry.clone()), before);
        }
    }

    #[test]
    fn a_moment_that_has_passed_is_kept_only_if_it_was_chosen_before() {
        let app = App::new();
        only_once(&app);
        on(|state| state.end_run("a", Some(Outcome::Failed), 1));
        let mut draft = draft(&app);
        draft.instruction = "Look again".into();
        assert!(on(|state| state.keep_schedule(&draft)).is_ok());
        assert!(!app.edit(|entry| entry.on));
        draft.trigger = ScheduleTrigger::Once { at: now() - 1 };
        assert!(on(|state| state.keep_schedule(&draft)).is_err());
        draft.trigger = ScheduleTrigger::Once { at: now() + 60 };
        assert!(on(|state| state.keep_schedule(&draft)).is_ok());
        assert!(app.edit(|entry| entry.on), "it has a time to come");
    }

    fn git(folder: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(folder)
            .status();
        assert!(status.unwrap().success(), "{args:?}");
    }

    /// The oldest runs, which have a worktree as it was made. The others have a folder that counts.
    const REAL: usize = 10;

    /// A schedule with runs that are over and that nobody looked at, "r0" being the oldest.
    struct Runs {
        app: App,
        count: usize,
    }

    impl Runs {
        fn new(count: usize) -> Self {
            let app = App::new();
            app.edit(|entry| {
                entry.finish("a", Ending::Done, 1);
                entry.owed = true;
            });
            let shop = app.data.join("shop");
            git(&shop, &["init", "-q", "-b", "main"]);
            std::fs::write(shop.join(".gitignore"), "build\n").unwrap();
            git(&shop, &["add", "."]);
            git(&shop, &["commit", "-q", "-m", "one"]);
            let repository = work::repository(&shop).unwrap();
            let here = repository.here().unwrap();
            for number in 0..count {
                let name = format!("r{number}");
                let folder = app.data.join("worktrees");
                let worktree = if number < REAL {
                    let made = repository.add_worktree_at(&here, &folder, &name, &[]);
                    let made = made.unwrap();
                    Worktree {
                        root: made.root,
                        folder: made.folder,
                        branch: made.branch,
                        base: made.base,
                        base_branch: made.base_branch,
                    }
                } else {
                    let root = folder.join(&name);
                    std::fs::create_dir(&root).unwrap();
                    Worktree {
                        folder: root.clone(),
                        root,
                        branch: name.clone(),
                        base: String::new(),
                        base_branch: None,
                    }
                };
                on(|state| {
                    let items = [Item::App {
                        text: "Look".into(),
                        reason: Reason::Schedule,
                    }];
                    state.store.save_items(&name, &items).unwrap();
                    let schedule = state.scheduling.kept.get(&app.schedule).unwrap();
                    let beginning = Beginning::own("checker", name.clone());
                    let at = i64::try_from(number).unwrap();
                    let id = state.workspace.add_scheduled(schedule, beginning, at);
                    let session = state.workspace.session_mut(&id.unwrap()).unwrap();
                    session.id = name;
                    session.unseen = Some(Outcome::Done);
                    session.place = Place::Worktree(worktree);
                });
            }
            Self { app, count }
        }

        fn folder(&self, run: &str) -> PathBuf {
            self.app.data.join("worktrees").join(run)
        }

        fn write(&self, run: &str, file: &str) {
            std::fs::write(self.folder(run).join(file), "mine\n").unwrap();
        }

        fn commit(&self, run: &str) {
            let args = ["commit", "-q", "--allow-empty", "-m", "mine"];
            git(&self.folder(run), &args);
        }

        fn there(&self) -> usize {
            count_there(&on(|state| state.worktrees_of(&self.app.schedule)))
        }

        fn found(&self) -> Examined {
            let bots = self.app.data.join("bots");
            let bot = bots.join("checker");
            let home = Home::Own(bots);
            std::fs::create_dir_all(&bot).unwrap();
            std::fs::write(bot.join("SOUL.md"), "# Checker").unwrap();
            Examined {
                has_folder: true,
                has_commit: true,
                bot: Some(Ok(bots::read(&home, "checker").unwrap())),
                worktrees: self.there(),
            }
        }

        /// What is in the way of the schedule was found out.
        fn examined(&self, cause: Option<Cause>) {
            let found = self.found();
            on(|state| state.examined(&self.app.schedule, cause, found));
        }

        /// Nothing is in the way of the time that has come.
        fn can_run(&self) -> bool {
            let found = self.found();
            on(|state| {
                let schedule = state.scheduling.kept.get(&self.app.schedule).unwrap();
                schedule.owed && state.obstacle(schedule, &found).is_none()
            })
        }

        /// The run that the user wants is about to begin.
        fn begins(&self) -> bool {
            on(|state| state.scheduling.begins.remove(&self.app.schedule))
        }

        /// The runs whose worktree is gone.
        fn gone(&self) -> Vec<String> {
            let names = (0..self.count).map(|number| format!("r{number}"));
            let gone: Vec<_> = names.filter(|run| !self.folder(run).exists()).collect();
            for run in &gone {
                assert!(on(|state| state.is_cleared(run)));
            }
            gone
        }

        fn is_full(&self) -> bool {
            let obstacle = on(|state| state.scheduling.obstacles.get(&self.app.schedule).cloned());
            obstacle == Some(Obstacle::TooManyWorktrees)
        }
    }

    fn change(run: &str, f: impl FnOnce(&mut Session)) {
        on(|state| f(state.workspace.session_mut(run).unwrap()));
    }

    fn waits() -> bool {
        on(|state| state.needs_room().is_some())
    }

    /// However long a test takes. It ends with the program of the tests at the latest.
    const UNTIL_STOPPED: &str = "while kill -0 $PPID; do sleep 1; done";

    #[test]
    fn the_oldest_run_that_changed_nothing_makes_room() {
        let runs = Runs::new(MOST_WORKTREES);
        connect(AT);
        runs.write("r0", "new.txt");
        runs.commit("r1");
        change("r2", |session| session.cut_off = true);
        change("r3", |session| session.snoozed_until = Some(i64::MAX));
        change("r4", |session| {
            session.limit = Some(Limit {
                resets_at: 0,
                stage: Stage::Asks,
                refused: 0,
                for_watch: false,
                frees_queue: false,
            });
        });
        on(|state| {
            state.open("r5");
            state.lives.get_mut("r5").unwrap().working_since = Some(1);
            state.screens.get_mut(AT).unwrap().selected = Some("r6".into());
        });
        git(&runs.folder("r7"), &["switch", "-q", "--detach"]);
        let command = on(|state| {
            state.workspace.projects[0].cleanup = UNTIL_STOPPED.into();
            let command = state.start_cleanup("r8").unwrap();
            state.workspace.projects[0].cleanup.clear();
            state.operations.run(&command).unwrap().clone()
        });
        // Goes with the worktree, as with one that is old.
        runs.write("r9", "build");
        runs.examined(Some(Cause::Time));
        assert!(waits() && !runs.is_full());
        finish(|_| {});
        {
            let command = command.state();
            let (course, problem) = (command.course, &command.problem);
            assert!(course.is_active(), "{course:?}, {problem:?}");
        }
        command.stop();
        command.wait();
        assert_eq!(runs.gone(), ["r9"]);
        assert!(runs.can_run(), "there is room for the next");
        let kept = on(|state| {
            let unseen = state.workspace.session("r9").unwrap().unseen;
            (unseen, state.store.load_items("r9").unwrap().unwrap().len())
        });
        assert_eq!(kept, (Some(Outcome::Done), 1));
        assert_eq!(told(AT), Vec::<String>::new());
    }

    #[test]
    fn no_more_go_than_it_takes() {
        let runs = Runs::new(MOST_WORKTREES + 2);
        runs.examined(Some(Cause::Time));
        finish(|_| {});
        assert_eq!(runs.gone(), ["r0", "r1", "r2"]);
        assert_eq!(runs.there(), MOST_WORKTREES - 1);
        runs.examined(None);
        assert!(!waits() && !runs.is_full());
    }

    #[test]
    fn none_goes_if_there_is_room_by_then() {
        let runs = Runs::new(MOST_WORKTREES);
        runs.examined(Some(Cause::Time));
        let mut looks = 0;
        finish(|_| {
            looks += 1;
            if looks == 3 {
                // The user deletes another one after the first look.
                std::fs::remove_dir_all(runs.folder("r9")).unwrap();
            }
        });
        assert!(runs.folder("r0").exists());
        assert_eq!((looks, runs.there()), (3, MOST_WORKTREES - 1));
        assert!(runs.can_run());
    }

    #[test]
    fn a_run_that_changes_while_it_is_looked_at_stays() {
        let runs = Runs::new(MOST_WORKTREES);
        runs.examined(Some(Cause::Time));
        // Before the end of its agent, the second look and the deletion.
        let ways = [
            (2, true),
            (2, false),
            (3, true),
            (3, false),
            (4, true),
            (4, false),
        ];
        let mut looks = HashMap::new();
        finish(|run| {
            let look = looks.entry(run.to_owned()).or_insert(0);
            *look += 1;
            let way = run.strip_prefix('r').unwrap().parse::<usize>().unwrap();
            match ways.get(way) {
                Some((at, true)) if at == look => runs.write(run, "new.txt"),
                Some((at, false)) if at == look => runs.commit(run),
                _ => {}
            }
        });
        for (way, (at, _)) in ways.iter().enumerate() {
            let run = format!("r{way}");
            assert!(looks[&run] >= *at, "{run}");
            assert!(!on(|state| state.is_cleared(&run)), "{run}");
        }
        assert_eq!(runs.gone(), ["r6"]);
    }

    #[test]
    fn a_run_that_is_shown_meanwhile_stays() {
        let runs = Runs::new(MOST_WORKTREES);
        runs.examined(Some(Cause::Time));
        let mut looks = 0;
        finish(|_| {
            looks += 1;
            if looks == 3 {
                on(|state| state.screens.get_mut(AT).unwrap().selected = Some("r0".into()));
            }
        });
        assert_eq!(runs.gone(), ["r1"]);
    }

    #[test]
    fn no_shell_opens_in_a_worktree_that_goes() {
        let runs = Runs::new(MOST_WORKTREES);
        connect(AT);
        runs.examined(Some(Cause::Time));
        let mut looks = 0;
        finish(|_| {
            looks += 1;
            let session = "r0".into();
            on(|state| state.perform_tab(AT, Action::NewShell { session }));
            assert!(on(|state| !state.shells.are_open("r0")), "look {looks}");
        });
        assert!(looks > 2);
        assert_eq!(runs.gone(), ["r0"]);
    }

    #[test]
    fn a_run_with_an_open_shell_stays() {
        let runs = Runs::new(MOST_WORKTREES);
        connect(AT);
        let session = "r0".into();
        on(|state| state.perform_tab(AT, Action::NewShell { session }));
        assert!(on(|state| state.shells.are_open("r0")));
        // Another screen shows something else since.
        on(|state| state.screens.get_mut(AT).unwrap().selected = None);
        runs.examined(Some(Cause::Time));
        finish(|_| {});
        assert_eq!(runs.gone(), ["r1"]);
    }

    #[test]
    fn the_user_is_told_once_if_no_worktree_can_go() {
        let runs = Runs::new(MOST_WORKTREES);
        connect(AT);
        runs.write("r0", "new.txt");
        runs.commit("r1");
        for number in 2..MOST_WORKTREES {
            change(&format!("r{number}"), |session| session.cut_off = true);
        }
        runs.examined(Some(Cause::Time));
        finish(|_| {});
        assert_eq!(told(AT), Vec::<String>::new(), "not before all was tried");
        for _ in 0..3 {
            runs.examined(Some(Cause::Time));
            assert!(runs.is_full() && !waits(), "not tried every 30 s");
        }
        assert_eq!(told(AT), blocked());
        assert!(runs.app.edit(|entry| entry.owed));
        let schedule = runs.app.schedule.clone();
        on(|state| state.perform_schedule(AT, Action::RunSchedule { schedule }));
        runs.examined(Some(Cause::Hand));
        assert!(waits(), "the user wants it now");
        finish(|_| {});
        assert_eq!(runs.gone(), Vec::<String>::new());
    }

    #[test]
    fn a_run_whose_cleanup_fails_stays_and_says_so() {
        let runs = Runs::new(MOST_WORKTREES);
        let cleanup = r#"[ "${PWD##*/}" != r0 ]"#;
        on(|state| state.workspace.projects[0].cleanup = cleanup.into());
        runs.examined(Some(Cause::Time));
        finish(|_| {});
        assert_eq!(runs.gone(), ["r1"]);
        let is_hindered = |run: &str| {
            let run = run.to_owned();
            on(|state| state.workspace.session(&run).unwrap().hindered.is_some())
        };
        assert!(is_hindered("r0") && !is_hindered("r1"));
    }

    #[test]
    fn nothing_goes_if_the_user_wants_worktrees_kept() {
        let runs = Runs::new(MOST_WORKTREES);
        connect(AT);
        on(|state| state.agents.settings.keep_worktrees = true);
        runs.examined(Some(Cause::Time));
        assert!(runs.is_full() && !waits());
        assert_eq!(told(AT), blocked());
        on(|state| state.agents.settings.keep_worktrees = false);
        runs.examined(Some(Cause::Time));
        // Turned on again while it waits.
        on(|state| state.agents.settings.keep_worktrees = true);
        finish(|_| {});
        assert_eq!(runs.gone(), Vec::<String>::new());
    }

    #[test]
    fn no_room_is_made_while_the_app_waits_to_quit() {
        let runs = Runs::new(MOST_WORKTREES);
        runs.examined(Some(Cause::Time));
        super::super::depart(
            AT,
            Some(Wish {
                purpose: Departure::Quit,
                agreed: Vec::new(),
            }),
        );
        finish(|_| {});
        runs.examined(Some(Cause::Time));
        assert!(!waits() && !runs.is_full());
        assert_eq!(runs.gone(), Vec::<String>::new());
        assert!(runs.app.edit(|entry| entry.owed), "for the next launch");
        runs.examined(Some(Cause::Hand));
        finish(|_| {});
        assert_eq!(runs.gone(), ["r0"], "the user began it");
        assert!(runs.begins());
    }

    #[test]
    fn a_run_whose_folder_is_not_free_when_the_host_ends_is_owed_again() {
        let _app = App::new();
        let is_there = |preparing| {
            on(|state| {
                state.say_for_schedule("a", "Look".into());
                state.lives.get_mut("a").unwrap().preparing = Some(preparing);
                state.take_unbegun_runs_back(false);
                state.workspace.session("a").is_some()
            })
        };
        assert!(is_there(Preparing::idle(1)), "it is being prepared");
        assert!(!is_there(Preparing::waiting(1)));
    }

    #[test]
    fn nothing_is_lost_that_waits_for_leftovers_when_the_host_ends() {
        run_alone("controller::schedule::tests::ends_while_leftovers_are_held_up");
    }

    #[test]
    #[ignore = "it is run by the test above"]
    fn ends_while_leftovers_are_held_up() {
        if !is_alone() {
            return;
        }
        let app = App::new();
        let root = app.data.join("data");
        let mark = app.data.join("mark");
        leftovers::testing::hold_up();
        on(|state| {
            state.store = Store::in_line(&root, Box::new(|_| ())).unwrap();
            state.say_for_schedule("a", "Look".into());
            // Said by the user.
            let agent = state.agent_of("b").unwrap();
            let live = state.lives.get_mut("b").unwrap();
            live.working_since = Some(now());
            live.waiting = vec![Message::new(From::User, agent, "Fix it", &[])];
            live.exchange.timeline.push(Item::user("Fix it"));
            state.prepare("b");
            state.workspace.projects[0].operations = vec![Operation {
                id: "o".into(),
                name: "Mark".into(),
                command: format!("touch '{}'", mark.display()),
                kind: Kind::Ends,
            }];
        });
        let (session, operation) = ("c".into(), "o".into());
        perform(AT, Action::RunOperation { session, operation });
        assert!(on(|state| state.operations.all().any(Run::is_active)));
        let began = Instant::now();
        assert!(!shut_down(), "what is held up did not end");
        assert!(began.elapsed() < Duration::from_secs(15));

        let store = Store::new(&root);
        let schedules = store.load_schedules().unwrap().unwrap();
        let schedule = &schedules.all[0];
        assert!(schedule.on && schedule.owed && schedule.runs.is_empty());
        assert_eq!(schedule.failures, 0);
        let workspace = store.load_workspace().unwrap().unwrap();
        assert!(workspace.session("a").is_none(), "its run did not begin");
        assert!(workspace.session("b").unwrap().cut_off);
        let said = Timeline::restore(store.load_items("b").unwrap().unwrap());
        assert_eq!(said.items()[said.unheard()][0], Item::user("Fix it"));
        assert!(!mark.exists());
    }

    #[test]
    fn all_is_saved_before_the_end_waits_for_git() {
        run_alone("controller::schedule::tests::ends_while_git_is_held_up");
    }

    #[test]
    #[ignore = "it is run by the test above"]
    fn ends_while_git_is_held_up() {
        if !is_alone() {
            return;
        }
        let app = App::new();
        let root = app.data.join("data");
        on(|state| {
            state.store = Store::in_line(&root, Box::new(|_| ())).unwrap();
            let live = state.lives.get_mut("b").unwrap();
            live.working_since = Some(now());
            live.exchange.timeline.push(Item::user("Fix it"));
        });
        let (holds, held) = channel();
        let git = std::thread::spawn({
            let root = root.clone();
            move || {
                let _writes = crate::rewind::hold_up();
                holds.send(()).unwrap();
                let store = Store::new(&root);
                let began = Instant::now();
                while began.elapsed() < Duration::from_secs(20) {
                    if let Ok(Some(items)) = store.load_items("b") {
                        return items;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Vec::new()
            }
        });
        held.recv().unwrap();
        assert!(shut_down());
        assert_eq!(git.join().unwrap(), [Item::user("Fix it")]);
        let store = Store::new(&root);
        let last = Timeline::restore(store.load_items("b").unwrap().unwrap());
        assert!(last.cut_off_at().is_some(), "what came later is saved too");
        let workspace = store.load_workspace().unwrap().unwrap();
        assert_eq!(workspace.session("b").unwrap().at_work, None);
    }
}
