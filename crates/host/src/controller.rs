// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The app's state and what happens to it: actions from the screens and menus, and reports from
//! the agents' processes. Everything runs on the main thread.
//!
//! State is borrowed only inside [`with`]; nothing in there opens a nested event loop. What is for
//! a screen, also what it shows, is carried out after it ([`to_screen`]).

pub(crate) mod agents;
pub mod attention;
mod awake;
pub(crate) mod bots;
mod branches;
pub mod bring;
mod clearing;
mod cut_off;
pub(crate) mod delegation;
mod departure;
mod draft;
pub(crate) mod errand;
mod find;
pub(crate) mod github;
mod icons;
pub(crate) mod limit;
mod looking;
pub(crate) mod lost;
mod mention;
pub mod menus;
mod merge;
mod moved;
mod notices;
pub(crate) mod operation;
mod picture;
mod pull;
mod pulls;
mod put_away;
pub mod question;
mod quote;
mod refusal;
mod removal;
mod reply;
mod rerun;
pub(crate) mod rewind;
mod saving;
pub(crate) mod schedule;
pub mod screen;
mod sheets;
mod show;
mod start;
mod stop;
mod terminal;
#[cfg(test)]
mod testing;
pub mod to_screen;
mod usage;
mod viewing;
pub(crate) mod watch;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use redshift_agent::{
    Agent, Answer, Call, Command, Edits, Event, Image, Last, Launch, Onward, Question, Reply, Role,
    Trouble, TurnEnd, Wanted,
};
use redshift_core::agent::AgentId;
use redshift_core::bot::Soul;
use redshift_core::delegation::{Next, Request};
use redshift_core::draft::{Drafts, Waiting};
use redshift_core::errand::{Said, State as ErrandState};
use redshift_core::git;
use redshift_core::limit::Limit;
use redshift_core::log;
use redshift_core::queue::{Asks, Goal, Queued, Saying};
use redshift_core::quote::{Sent, split_message};
use redshift_core::rewind::{Halfway, Moment, Origin, Rewind};
use redshift_core::saving::Failing;
use redshift_core::spent::Tally;
use redshift_core::store::{Saved, Store, Whose};
use redshift_core::text::visible;
use redshift_core::timeline::{AppEnd, Attachment, Item, Notice};
use redshift_core::watch::Turn;
use redshift_core::workspace::{
    Activity, AtWork, Comment, Look, Mode, Outcome, Place, Project, Reuse, Session, Symbol, Worker,
    Workspace, Worktree, message_with, title_of,
};
use redshift_git::{Destination, Known};
use redshift_os::lock::SharedLock;
use redshift_os::{after, on_main};

use self::agents::{Agents, can_be_bot};
use self::awake::Awake;
use self::bots::Bots;
use self::bring::Coming;
use self::delegation::{Ended, delegation_of};
pub use self::departure::{depart, in_use, user_acted, work};
use self::draft::Drafting;
pub use self::draft::{once_drafts_saved, write};
use self::errand::Errands;
use self::github::Github;
use self::icons::Pictures;
use self::mention::Held;
use self::notices::Notices;
use self::operation::Operations;
pub use self::picture::ask_picture;
use self::pulls::Marks;
use self::question::About;
pub use self::refusal::{act, take_back};
use self::removal::Removal;
use self::rewind::{Redo, sent_files};
use self::saving::Saving;
use self::schedule::Scheduling;
use self::screen::{Earlier, Row, Screen, ScreenId, Screens};
pub use self::show::{add_screen, close_screen, lost, open_screen, part_screen, set_front, shown};
use self::terminal::Shells;
use self::to_screen::CarryOut;
use self::usage::Allowances;
use self::watch::Watching;
use crate::agent::{Heard, Prompt, Running, Site, explain};
use crate::attach::{self, Attached, MAX_ATTACHMENTS, Source};
use crate::bots::{Home, read_all};
use crate::changes::{Compare, Loaded};
use crate::context;
use crate::exchange::{Done, Exchange, Taken};
use crate::leftovers;
use crate::operation::Run;
use crate::process::{Report, tail_of};
use crate::publish::{self, Lookup, Publish, Reading};
use crate::pull::Views;
use crate::snapshot::{self, Branches};
use crate::work::{self, Preparation, Prepared, Preparing};
use redshift_protocol::contract::{
    Action, ChangesScope, ChangesSnapshot, ChangesState, ChatRow, ChatSnapshot, Completing,
    ComposePlace, Decision, OnSessions, QuestionAnswer, SessionProgress, SettingsSnapshot,
    SidePanel, SidebarPlace,
};
use redshift_protocol::message::{self, SessionEntry, SidebarEntries, ToScreen};

/// Seconds that changes from an agent are gathered before the screens get them.
const REFRESH_INTERVAL: f64 = 0.05;
/// Seconds that what is said is gathered before it is saved.
const SAVE_INTERVAL: f64 = 1.0;

/// Seconds between looks at a pull request that is open.
const PULL_INTERVAL: f64 = 30.0;
/// Failed checks that a message to the agent lists.
const MAX_CHECKS: usize = 20;

/// What a session has while the app runs.
#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is about something else"
)]
pub(crate) struct Live {
    pub(crate) exchange: Exchange,
    /// Seconds since 1970.
    pub(crate) working_since: Option<i64>,
    /// What goes on for the last thing that was asked for.
    request: Request,
    /// When the first turn for it began, in seconds since 1970; from the end of that turn on.
    began: Option<i64>,
    /// The last turn for it that ended.
    ended: Option<Ended>,
    /// What it took until now, with its workers and bots.
    spent: Tally,
    /// A turn for it reached the usage limit, and the session can go on after that.
    met_limit: bool,
    /// The user had the agent do something for it although the usage limit may not be over.
    asked_at_limit: bool,
    stopping: Option<stop::Stopping>,
    /// Goes on before the agent hears the first message of a turn.
    preparing: Option<Preparing>,
    /// A worker goes on once that is done, rather than the agent.
    resumes_worker: bool,
    /// Messages for the agent once that is done.
    waiting: Vec<Message>,
    /// The folder is ready. The agent hears them once it is on record that it did.
    begins: bool,
    /// What it hears of its errands with them.
    reports: errand::Reports,
    /// Said while the agent works, together with such reports, once those are on record.
    telling: Option<Vec<Message>>,
    /// What went on, and what was said from the queue, when that was last so. A conversation that
    /// cannot be saved still lacks it.
    noted: Option<AtWork>,
    said_last: Option<Saying>,
    /// Messages of a turn that ended before the agent heard them; they go with the next one.
    unheard: Vec<Message>,
    /// The position of the first thing that the agent was told in the turn.
    said_from: usize,
    /// What is on its way to go with a message.
    attaching: Vec<Coming>,
    /// Said by the user while something was; sent with it.
    held: Vec<Held>,
    /// The tree of the session's folder before the request.
    before: Option<String>,
    pub(crate) publish: Publish,
    /// The queue goes on once it is known how the branch is.
    queue_waits: bool,
    /// The turn that runs was begun by the watch.
    watch_turn: Option<Turn>,
    /// When that began.
    watch_began: Option<Instant>,
    /// What such a turn left is being looked at.
    judges: bool,
    /// Counts what changes the session, to tell whether something read is still so.
    stirs: u64,
    /// Counts how often the conversation was cut, as positions in it then mean something else.
    epoch: u64,
    /// The message that begins the turn, and what it comes after, until the folder is ready.
    asked: Option<(usize, Origin)>,
    /// Where the conversation was when the agent was asked to begin the turn.
    left: Option<String>,
    /// What the user prepares: to start over from a message, or to undo that.
    pub(crate) redo: Option<Redo>,
    /// Undoes the last time the session started over.
    pub(crate) rewind: Option<Rewind>,
    /// Why what was not finished cannot be left as it is.
    pub(crate) keep_problem: Option<String>,
    /// What is different in the worktree that was made again.
    pub(crate) note: Option<String>,
    /// The model that the agent says it works with.
    pub(crate) using: Option<String>,
    /// What bots do for the agent.
    pub(crate) errands: Errands,
}

/// When the agent hears a message.
#[derive(Debug, Clone, PartialEq, Eq)]
enum When {
    /// It takes the place of an answer to these approvals and questions.
    Now(Vec<String>),
    /// After what it does, and after the messages queued before.
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    User,
    App,
    /// The app, so that the agent goes on with what it did for the user.
    Resume,
    /// The app, with what workers reported.
    Workers,
}

/// What the agent is told at once.
#[derive(Clone)]
struct Message {
    text: String,
    from: From,
    /// Goes before the text, for the agent alone.
    material: Option<String>,
    images: Vec<PathBuf>,
}

impl Message {
    /// Files other than images that the agent sees are named in the text.
    fn new(from: From, agent: &dyn Agent, text: &str, attachments: &[Attachment]) -> Self {
        let mut parts = vec![text.to_owned()];
        parts.retain(|text| !text.is_empty());
        let sees = agent.abilities().images;
        let (images, files): (Vec<_>, Vec<_>) =
            attachments.iter().partition(|file| file.is_image && sees);
        if !files.is_empty() {
            let names: Vec<String> = files
                .iter()
                .map(|file| agent.mention(&file.path.to_string_lossy()))
                .collect();
            parts.push(names.join("\n"));
        }
        Self {
            from,
            material: None,
            text: parts.join("\n\n"),
            images: images.into_iter().map(|image| image.path.clone()).collect(),
        }
    }

    /// Whether what the agent does not know of its errands goes with it.
    fn takes_reports(&self) -> bool {
        matches!(self.from, From::User | From::Resume)
    }

    fn prompt(&self) -> std::io::Result<Prompt> {
        let images = self
            .images
            .iter()
            .map(|path| {
                Ok(Image {
                    kind: attach::kind_of(path),
                    data: BASE64.encode(std::fs::read(path)?),
                })
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        Ok(Prompt {
            material: self.material.clone(),
            text: self.text.clone(),
            images,
        })
    }
}

impl Live {
    pub(crate) fn prepares(&self) -> bool {
        self.preparing.is_some()
    }

    /// The turn that runs was begun by the watch.
    pub(crate) fn works_for_watch(&self) -> bool {
        self.watch_turn.is_some()
    }

    pub(crate) fn activity(&self) -> Activity {
        match self.own_activity() {
            _ if self.errands.needs_user() => Activity::NeedsApproval,
            Activity::Idle => match self.next() {
                Next::Asks => Activity::NeedsApproval,
                Next::Over if !self.errands.is_running() => Activity::Idle,
                _ => Activity::Working,
            },
            own => own,
        }
    }

    /// Keeps `messages`, which the agent did not hear. Reports are kept with their errands.
    fn keep_unheard(&mut self, messages: Vec<Message>) {
        self.unheard = messages;
        self.unheard.retain(|message| message.from != From::Workers);
    }
}

fn edits(request: &Request) -> Edits {
    if request.refuses_edits() {
        Edits::Refused
    } else {
        Edits::Allowed
    }
}

struct State {
    store: Store,
    /// What writing files for starting over needs, once that was done.
    rewind_lock: Option<Arc<SharedLock>>,
    /// What an earlier host began may write files still.
    writer: Option<rewind::Writer>,
    workspace: Workspace,
    /// Sessions opened or worked in since launch.
    lives: HashMap<String, Live>,
    /// The number of the action that goes on, as its screen counts them, or else 0.
    acting: u32,
    drafts: Drafting,
    branches: Branches,
    /// The projects whose folder was not there when the branches were read.
    missing: HashSet<String>,
    /// Where new worktrees of a project begin, for those with a session whose place can be chosen.
    latest_mains: HashMap<PathBuf, String>,
    /// The commands of an agent in a project; empty while they are asked for.
    commands: HashMap<(AgentId, PathBuf), Vec<Command>>,
    agents: Agents,
    icons: Pictures,
    next_serial: u64,
    bots: Bots,
    /// Sessions with a notification that macOS may still show.
    notified: HashSet<String>,
    notices: Notices,
    /// The end of the next snooze is being waited for.
    awaits_snooze: bool,
    watching: Watching,
    pull_views: Views,
    marks: Marks,
    github: Github,
    allowances: Allowances,
    /// Counts the waits for a limit or an allowance; the last one counts.
    clock: u64,
    operations: Operations,
    shells: Shells,
    removals: Vec<Removal>,
    looking: looking::Looking,
    clearing: Option<clearing::Clearing>,
    /// When worktrees were last looked for that can be deleted, in seconds since 1970.
    cleared_at: Option<i64>,
    scheduling: Scheduling,
    awake: Awake,
    departing: Option<departure::Departing>,
    screens: Screens,
    saving: Saving,
    /// Carried out once the state is not borrowed any more.
    for_screens: VecDeque<(ScreenId, ToScreen)>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static CARRY_OUT: Cell<Option<CarryOut>> = const { Cell::new(None) };
    static REFRESH_WAITS: Cell<bool> = const { Cell::new(false) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    let result = STATE.with_borrow_mut(|state| state.as_mut().map(f));
    if let Some(carry_out) = CARRY_OUT.get() {
        let next = || STATE.with_borrow_mut(|state| state.as_mut()?.for_screens.pop_front());
        while let Some((at, what)) = next() {
            carry_out(at, what);
        }
    }
    result
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|time| i64::try_from(time.as_secs()).ok())
        .unwrap_or_default()
}

fn report_error<T>(what: &'static str, result: std::io::Result<T>) -> Option<T> {
    result.inspect_err(|error| log::could_not(what, error)).ok()
}

/// Loads what was saved. Screens get what is for them through `carry_out`, once they are open.
pub fn load(carry_out: CarryOut) {
    CARRY_OUT.set(Some(carry_out));
    let mut problem = None;
    let store = saving::store();
    leftovers::begin(store.clone(), |unclear| operation::tell_unclear(&unclear));
    let home = Home::Own(crate::profile::bots());
    let saved = report_error("read the workspace", store.load_workspace());
    let nothing_saved = matches!(saved, Some(None));
    let mut workspace = saved.flatten().unwrap_or_else(|| {
        let mut workspace = Workspace::default();
        let (found, first) = (read_all(&home), first_bots());
        if found.is_empty() || (nothing_saved && bots::has_first_only(&found, &first)) {
            match bots::make_first_bots(&mut workspace, &home, first) {
                Ok(()) => drop(report_error(
                    "save the workspace",
                    store.save_workspace(&workspace),
                )),
                Err(failed) => problem = Some(failed),
            }
        }
        workspace
    });
    for session in &mut workspace.sessions {
        let rewind = store.load_rewind(&session.id);
        if let Err(error) = &rewind {
            log::could_not("read an undo", error);
        }
        if let Some(halfway) = Halfway::found(&rewind) {
            session.stop_halfway(halfway);
        }
        if let Some(saying) = session.saying.take() {
            let items = report_error("read a conversation", store.load_items(&session.id));
            let items = items.flatten().unwrap_or_default();
            session.queue.restore(saying, &items);
        }
        if let Some(watch) = &mut session.watch {
            watch.restore();
        }
        session.limit = session.limit.and_then(Limit::restored);
    }
    let agents = Agents::load(&store);
    if workspace.date_archived(now()) {
        report_error("save the workspace", store.save_workspace(&workspace));
    }
    let scheduling = Scheduling::load(&store, &workspace);
    let bots = Bots::new(read_all(&home));
    let drafts = Drafting::load(&store, &mut workspace);
    let mut state = State::new(store, workspace, agents, bots, scheduling);
    state.drafts = drafts;
    state.find_writer();
    state.find_cut_off();
    state.end_snoozes();
    state.open_selected();
    state.read_branches();
    state.read_bots();
    state.check_agents();
    state.await_times();
    if let Some(problem) = problem {
        state.tell_user(None, || (tr!("bots-first-failed-title"), problem.text()));
    }
    state.tell_if_lost();
    state.note_origins();
    state.look_for_icons();
    STATE.set(Some(state));
    rewind::wait_for_writer();
    watch_pull();
    watch::start();
    pull::start();
    schedule::start();
    clearing::start();
}

/// Keeps looking at the pull requests of the selected sessions while they are open or GitHub does not
/// answer, and the app is in front.
fn watch_pull() {
    after(PULL_INTERVAL, || {
        with(|state| {
            if !state.screens.is_any_active() {
                return;
            }
            for selected in state.screens.all_selected() {
                let live = state.lives.get(&selected);
                if live.is_some_and(|live| live.publish.is_looked_at()) {
                    state.read_publish(&selected);
                }
            }
        });
        watch_pull();
    });
}

/// The bots of a new installation.
fn first_bots() -> Vec<(Soul, Look)> {
    let bot = |name: String, symbol: Symbol, instructions: &str| {
        let soul = Soul {
            name: Some(name),
            body: instructions.to_owned(),
        };
        (soul, Look { symbol })
    };
    vec![
        bot(
            tr!("bots-reviewer"),
            Symbol::Glasses,
            "You review code changes. Look for bugs, missing tests and unclear code in the \
             uncommitted changes or the branch you are asked about. Report problems in order of \
             severity with file and line. Do not change files unless asked.",
        ),
        bot(
            tr!("bots-on-call"),
            Symbol::Beacon,
            "You investigate failures. Reproduce the problem, find its cause from logs, tests and \
             recent commits, and explain it before proposing the smallest fix.",
        ),
        bot(
            tr!("bots-cleanup"),
            Symbol::Sparkles,
            "You tidy code without changing what it does: dead code, duplication, unclear names, \
             outdated comments. Work in small steps and run the tests after each.",
        ),
    ]
}

/// The window can be seen again, or an alert over it closed.
pub fn window_came_forward() {
    // Not within what brought it forward, which may hold the state.
    after(0.0, || {
        with(State::settle_selected);
        refresh_soon();
    });
}

/// The user came back to the app.
pub fn activated() {
    with(|state| {
        state.end_snoozes();
        state.settle_selected();
        state.read_branches();
        state.read_all_changes();
        state.read_bots();
        state.check_agents_to_set_up();
        state.check_github_to_set_up();
        state.look_at_usage(usage::STALE);
        state.look_at_schedules();
        state.look_for_icons_again();
        for screen in state.screens.iter_mut() {
            screen.publish_of.clone_from(&screen.selected);
        }
        for selected in state.screens.all_selected() {
            state.read_latest_main(&selected);
            state.read_publish(&selected);
        }
        state.refresh();
    });
}

pub fn set_sidebar_shown(at: ScreenId, shown: bool) {
    with(|state| {
        if let Some(screen) = state.screens.get_mut(at) {
            screen.sidebar_shown = shown;
        }
        state.refresh();
    });
}

pub fn set_panel(at: ScreenId, panel: Option<SidePanel>) {
    with(|state| {
        if panel != Some(SidePanel::Pull) {
            state.leave_pull(at);
        }
        if let Some(screen) = state.screens.get_mut(at) {
            screen.panel = panel;
        }
        let shown = state
            .screens
            .get(at)
            .filter(|screen| pull::shows_pull(screen));
        if let Some(session) = shown.and_then(|screen| screen.selected.clone()) {
            state.hurry_pull(&session);
        }
        state.read_changes(at);
        state.refresh();
    });
}

pub fn set_terminal_shown(at: ScreenId, shown: bool) {
    with(|state| {
        if let Some(screen) = state.screens.get_mut(at) {
            screen.terminal_shown = shown;
            screen.send_whole_output();
        }
        state.refresh();
    });
}

/// Ends the operations and the agents, and saves everything. Nothing happens after that. Returns
/// whether all has ended: if not, a thread may be held up in the system, which the end of the process
/// waits for.
#[must_use]
pub fn shut_down() -> bool {
    with(|state| state.screens.iter_mut().for_each(Screen::hold));
    let all_wait = leftovers::let_nothing_begin();
    with(|state| state.take_unbegun_runs_back(all_wait));
    // What is waited for below may be held up, and this process be killed then.
    with(State::begin_last_save);
    let runs: Vec<Run> = with(|state| {
        let runs = state.operations.all().filter(|run| run.is_active());
        runs.cloned().collect()
    })
    .unwrap_or_default();
    runs.iter().for_each(Run::stop);
    let shells = with(|state| state.shells.close_all()).unwrap_or_default();
    // Those that do not end stay on record for the next launch.
    let mut has_ended = true;
    for run in &runs {
        has_ended &= run.wait();
    }
    for shell in &shells {
        has_ended &= shell.wait();
    }
    leftovers::close();
    crate::rewind::settle();
    crate::check::end_all();
    with(|state| {
        state.interrupt_runs();
        let ids: Vec<String> = state.lives.keys().cloned().collect();
        for id in ids {
            let work = state.lives.get(&id).and_then(Live::at_work);
            // Not stopped by the user: the watch goes on at the next start.
            if let Some(live) = state.lives.get_mut(&id) {
                live.watch_turn = None;
                if live.redo.as_ref().is_some_and(|redo| redo.runs) {
                    live.working_since = None;
                }
            }
            if let Some(live) = state.lives.get_mut(&id) {
                live.take_up();
                live.exchange.agent = None;
            }
            state.end_errands(&id, ErrandState::CutOff);
            if let Some(work) = work {
                state.cut_off(&id, AppEnd::Quit, work);
            }
            if let Some(live) = state.lives.get_mut(&id) {
                live.preparing = None;
            }
        }
        state.withdraw_notifications();
        state.save_at_last();
    });
    // Dropped while it is not borrowed. That ends the agents.
    drop(STATE.take());
    has_ended &= crate::process::settle();
    has_ended &= !leftovers::is_settling();
    // The data may go now, and the log with it.
    log::finish(log::Entry::Ended);
    redshift_protocol::place::discard_temporary();
    has_ended && !crate::lookout::hangs()
}

/// Whether the host is to go on although no screen is there: an agent works, or a program runs in a
/// shell, where the user may have something that is not saved.
pub fn goes_on_alone() -> bool {
    with(|state| state.works_alone() || !state.shells.at_work().is_empty()).unwrap_or_default()
}

/// What would be stopped with the host, for `screens` that are open.
pub fn report(screens: usize) -> message::Report {
    with(|state| message::Report {
        screens,
        work: state.work(),
        sharing: crate::sharing::item(),
    })
    .unwrap_or_default()
}

/// The settings are open on the screen.
pub fn show_settings(at: ScreenId) {
    with(|state| {
        if let Some(screen) = state.screens.get_mut(at) {
            screen.shows_settings = true;
        }
        state.refresh();
    });
    crate::sharing::settings_shown();
}

/// Shows what a notification that was clicked is about.
pub fn open_notified(at: ScreenId, id: String) {
    if notices::is_several(&id) {
        if let Some(action) = with(State::open_several).flatten() {
            perform(at, action);
        }
        return;
    }
    let action = if schedule::is_notification(&id) {
        Action::ShowPlace {
            place: SidebarPlace::Schedules,
        }
    } else {
        Action::SelectSession { session: id }
    };
    perform(at, action);
}

/// Runs an action that is not refused.
fn perform(at: ScreenId, action: Action) {
    match action {
        Action::RemoveProject { project } => removal::remove_project(at, project),
        Action::DeleteSession { session } => removal::delete_session(at, &session),
        Action::DoToSessions {
            sessions,
            what: OnSessions::Delete {},
        } => removal::delete_sessions(at, sessions),
        Action::TidySchedule { schedule } => removal::tidy(at, &schedule),
        other => {
            with(|state| state.perform(at, other));
        }
    }
    settle();
}

/// Brings all up to date with what the user did.
fn settle() {
    with(|state| {
        state.end_left_runs();
        state.read_branches();
        state.save_workspace();
        state.follow_selection();
        state.look_at_usage(usage::STALE);
        state.refresh();
    });
}

fn worktree_of(place: &Place) -> Option<Worktree> {
    match place {
        Place::Worktree(worktree) => Some(worktree.clone()),
        Place::Folder | Place::NewWorktree | Place::Cleared(_) => None,
    }
}

/// A report from process `serial` of `session`.
fn reported(session: &str, serial: u64, report: Report) {
    with(|state| state.reported(session, serial, report));
    refresh_soon();
}

pub(crate) fn refresh_soon() {
    if !REFRESH_WAITS.replace(true) {
        after(REFRESH_INTERVAL, || {
            REFRESH_WAITS.set(false);
            with(State::refresh);
        });
    }
}

/// Lets the session go on with its queue once what ended is taken in.
fn go_on_soon(session: &str) {
    let owner = session.to_owned();
    after(0.0, move || {
        with(|state| state.go_on(&owner));
        refresh_soon();
    });
}

impl State {
    fn new(
        store: Store,
        workspace: Workspace,
        agents: Agents,
        bots: Bots,
        scheduling: Scheduling,
    ) -> Self {
        Self {
            store,
            rewind_lock: None,
            writer: None,
            screens: Screens::new(workspace.selected.clone()),
            workspace,
            lives: HashMap::new(),
            acting: 0,
            drafts: Drafting::default(),
            branches: Branches::new(),
            missing: HashSet::new(),
            latest_mains: HashMap::new(),
            commands: HashMap::new(),
            agents,
            icons: Pictures::default(),
            next_serial: 0,
            bots,
            notified: HashSet::new(),
            notices: Notices::default(),
            awaits_snooze: false,
            watching: Watching::default(),
            pull_views: Views::default(),
            marks: Marks::default(),
            github: Github::default(),
            allowances: Allowances::default(),
            clock: 0,
            operations: Operations::default(),
            shells: Shells::default(),
            removals: Vec::new(),
            looking: looking::Looking::default(),
            clearing: None,
            cleared_at: None,
            scheduling,
            awake: Awake::default(),
            departing: None,
            saving: Saving::default(),
            for_screens: VecDeque::new(),
        }
    }

    fn works_alone(&self) -> bool {
        self.lives.values().any(Live::works_alone)
    }

    /// How the session's agent is to work.
    fn set_up(&mut self, action: Action) {
        match action {
            Action::SetModel { session, model } => self.set_model(&session, model),
            Action::SetEffort { session, effort } => self.set_effort(&session, effort),
            Action::SetMode { session, mode } => {
                self.set_mode(&session, mode.into());
            }
            _ => {}
        }
    }

    /// What the user looks at or answers in a conversation.
    fn attend(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::OpenWork {
                session,
                errand,
                row,
                on,
            } => {
                let row = usize::try_from(row).unwrap_or_default();
                let talk = self.talk_of(&session, errand);
                self.open_work(at, &session, talk.as_deref(), row, on);
            }
            Action::ShowEarlier {
                session,
                row,
                to_start,
            } => {
                if let Some(screen) = self.screens.get_mut(at) {
                    let row = Row { session, row };
                    screen.asks_earlier = Some(Earlier { row, to_start });
                }
            }
            Action::Find { .. } | Action::FindBeside { .. } => self.perform_find(at, action),
            action @ (Action::ShowGiven { .. } | Action::StopErrand { .. }) => {
                self.perform_errand(at, action);
            }
            Action::ShowResult {
                session,
                errand,
                tool,
                full,
            } => {
                let talk = self.talk_of(&session, errand);
                if self.exchange_mut(&session, talk.as_deref()).is_some()
                    && let Some(screen) = self.screens.get_mut(at)
                {
                    let opened = screen.visit_mut(&session).opened_mut(talk.as_deref());
                    if full {
                        opened.full.insert(tool);
                    } else {
                        opened.full.remove(&tool);
                    }
                }
            }
            Action::CopyAnswer {
                session,
                errand,
                row,
            } => {
                let row = usize::try_from(row).unwrap_or_default();
                let talk = self.talk_of(&session, errand);
                let exchange = self.exchange_mut(&session, talk.as_deref());
                if let Some(answer) = exchange.and_then(|it| it.timeline.answer(row)) {
                    self.send_to(at, ToScreen::Copy { text: answer });
                }
            }
            Action::Decide {
                session,
                errand,
                approval,
                decision,
            } => {
                let answer = match decision {
                    Decision::Allow => Answer::Allow,
                    Decision::AllowForSession => Answer::AllowForSession,
                    Decision::Deny => Answer::Deny,
                };
                let talk = self.talk_of(&session, errand);
                self.answer(&session, talk.as_deref(), &approval, &answer);
            }
            _ => {}
        }
    }

    /// `at` is the screen that the action is from.
    fn perform(&mut self, at: ScreenId, action: Action) {
        match action {
            action @ (Action::RunOperation { .. }
            | Action::RunAgain { .. }
            | Action::OpenAddress { .. }) => self.perform_operation(at, action),
            Action::SelectSession { session } => self.select(at, &session),
            Action::NewSession {
                project,
                bot,
                in_folder,
            } => self.begin_session(at, project.as_deref(), bot, in_folder),
            action @ (Action::DeleteBot { .. }
            | Action::RevealBot { .. }
            | Action::UseProjectBot { .. }
            | Action::ShowBotFile { .. }
            | Action::AgreeToBot { .. }
            | Action::CloseBotSheet { .. }
            | Action::EditBot { .. }
            | Action::SaveBot { .. }
            | Action::ShowMemory { .. }
            | Action::ShowSessionMemory { .. }
            | Action::SaveMemory { .. }
            | Action::CloseMemory { .. }) => self.perform_bot(at, action),
            Action::Stop { session } => self.stop(&session),
            Action::ForceStop { session } => self.force_stop(&session),
            action @ (Action::OpenWork { .. }
            | Action::ShowEarlier { .. }
            | Action::Find { .. }
            | Action::FindBeside { .. }
            | Action::ShowResult { .. }
            | Action::ShowGiven { .. }
            | Action::CopyAnswer { .. }
            | Action::Decide { .. }) => self.attend(at, action),
            action @ (Action::Complete { .. }
            | Action::Attach { .. }
            | Action::Bring { .. }
            | Action::StopBringing { .. }
            | Action::RemoveAttachment { .. }
            | Action::AnswerQuestions { .. }
            | Action::SendQueued { .. }
            | Action::EditQueued { .. }
            | Action::RemoveQueued { .. }
            | Action::Recall { .. }
            | Action::ResumeQueue { .. }) => self.compose(at, action),
            action @ (Action::Send { .. }
            | Action::Queue { .. }
            | Action::Redo { .. }
            | Action::SaveComment { .. }) => self.send_by_itself(at, action),
            action @ (Action::SetAgent { .. }
            | Action::CheckAgent { .. }
            | Action::SetDefaultAgent { .. }
            | Action::SetDefaultMode { .. }
            | Action::SetDefaultModel { .. }
            | Action::SetDefaultEffort { .. }
            | Action::SetDefaultDelegation { .. }
            | Action::SetWorkerModel { .. }
            | Action::SetAutoPushByDefault { .. }
            | Action::SetClearsWorktrees { .. }
            | Action::SetKeepsAwake { .. }
            | Action::SetNotifications { .. }
            | Action::SetOptionIsMeta { .. }) => self.perform_agents(at, action),
            action @ (Action::SetModel { .. }
            | Action::SetEffort { .. }
            | Action::SetMode { .. }) => self.set_up(action),
            action @ (Action::ResumeAfterLimit { .. }
            | Action::TryAtLimit { .. }
            | Action::CancelResume { .. }
            | Action::SetAutoResume { .. }
            | Action::ReadUsage) => self.perform_limit(action),
            Action::RenewConversation { session } => self.renew_talk(&session),
            Action::AskToRename { session } => self.ask_user(at, About::Rename { session }),
            action @ (Action::SetDelegation { .. } | Action::ContinueRequest { .. }) => {
                self.perform_delegation(action);
            }
            Action::SetSharing { on } => crate::sharing::set(on),
            Action::NextAsking => self.go_to(at, self.next_asking(at)),
            action @ (Action::SetWatch { .. }
            | Action::ResumeWatch { .. }
            | Action::RetryWatch { .. }
            | Action::SetAutoPush { .. }
            | Action::DeclineWatch { .. }) => self.perform_watch(action),
            action @ (Action::ShowPlace { .. }
            | Action::ShowSchedules { .. }
            | Action::EditSchedule { .. }
            | Action::DeleteSchedule { .. }
            | Action::ReviewScheduledBot { .. }
            | Action::CloseSchedule { .. }
            | Action::SaveSchedule { .. }
            | Action::SetScheduleOn { .. }
            | Action::ReviewChosenBot { .. }
            | Action::ShowScheduleHistory { .. }
            | Action::RunSchedule { .. }) => self.perform_schedule(at, action),
            action @ (Action::BeginRedo { .. }
            | Action::SetRedoFiles { .. }
            | Action::CancelRedo { .. }
            | Action::BeginUndo { .. }
            | Action::Undo { .. }
            | Action::KeepUnfinished { .. }) => self.perform_rewind(action),
            other => self.edit(at, other),
        }
    }

    fn begin_session(
        &mut self,
        at: ScreenId,
        project: Option<&str>,
        bot: Option<String>,
        in_folder: bool,
    ) {
        let bot = bot.filter(|bot| self.bots.own(bot).is_some());
        self.new_session(
            at,
            project,
            bot.map(Worker::Bot),
            in_folder.then_some(Place::Folder),
        );
    }

    /// Shows something on the screen, or outside of the app; for some of it the user is asked first.
    fn show(&mut self, at: ScreenId, action: Action) {
        let what = match action {
            Action::AddProject => {
                let number = self.acting;
                return self.ask_user(at, About::AddProject { number });
            }
            Action::ChooseProjectFolder { project } => return self.choose_moved(at, project),
            Action::ChooseFiles { session } => {
                return self.ask_user(at, About::Attach { session });
            }
            Action::ToggleSidebar => ToScreen::ToggleSidebar,
            Action::ToggleChanges => ToScreen::TogglePanel {
                panel: SidePanel::Changes,
            },
            Action::TogglePull => ToScreen::TogglePanel {
                panel: SidePanel::Pull,
            },
            Action::ToggleTerminal => ToScreen::ToggleTerminal,
            Action::ShowChanges { scope } => {
                if let Some(screen) = self.screens.get_mut(at) {
                    screen.changes.choose(scope, screen.selected.clone());
                    screen.changes_differ = true;
                }
                ToScreen::ShowPanel {
                    panel: SidePanel::Changes,
                }
            }
            action @ Action::ShowErrand { .. } => {
                self.perform_errand(at, action);
                ToScreen::ShowPanel {
                    panel: SidePanel::Errand,
                }
            }
            Action::CloseErrand => ToScreen::ClosePanel {
                panel: SidePanel::Errand,
            },
            Action::OpenSettings { agent } => {
                if let Some(screen) = self.screens.get_mut(at) {
                    screen.guides = agent.map(AgentId::from);
                    screen.shows_settings = true;
                }
                self.check_agents();
                self.check_github();
                ToScreen::ShowSettings
            }
            Action::OpenLoginItems => ToScreen::OpenLoginItems,
            Action::RevealProject { project } => match self.workspace.project(&project) {
                Some(entry) if entry.path.is_dir() => ToScreen::Reveal {
                    path: entry.path.to_string_lossy().into_owned(),
                },
                Some(_) => return self.ask_user(at, About::NoFolder { project }),
                None => return,
            },
            Action::RevealSession { session } => match self.folder_shown(at, &session) {
                Some(folder) => ToScreen::Reveal { path: folder },
                None => return,
            },
            Action::CopyFolder { session } => match self.folder_shown(at, &session) {
                Some(folder) => ToScreen::Copy { text: folder },
                None => return,
            },
            action @ (Action::ShowAttachment { .. } | Action::ShowFile { .. }) => {
                match self.file_to_show(&action) {
                    Some(Ok(file)) => ToScreen::ShowFile {
                        path: file.path.to_string_lossy().into_owned(),
                        title: file.title,
                        how: file.how,
                    },
                    _ => return,
                }
            }
            Action::OpenPull { session } => {
                let live = self.lives.get(&session);
                match live.and_then(|live| live.publish.pull.as_ref()) {
                    Some(pull) => ToScreen::OpenUrl {
                        url: pull.url.clone(),
                    },
                    None => return,
                }
            }
            Action::OpenCheck { .. } | Action::OpenPullComment { .. } => {
                return self.open_pull_part(at, &action);
            }
            Action::OpenRemark { session, remark } => {
                return self.open_remark(at, &session, &remark);
            }
            _ => return,
        };
        self.send_to(at, what);
    }

    /// The path of the session's folder. If the folder is gone, the user is told.
    fn folder_shown(&mut self, at: ScreenId, session: &str) -> Option<String> {
        let session = self.workspace.session(session)?;
        let folder = self.workspace.folder_to_show(session)?;
        let path = folder.to_string_lossy().into_owned();
        if folder.is_dir() {
            return Some(path);
        }
        let project = session.project.clone();
        // Another Mac chooses no folder here.
        if !at.is_far() && self.workspace.project(&project)?.path == folder {
            self.ask_user(at, About::NoFolder { project });
            return None;
        }
        let path = visible(&path).into_owned();
        self.tell_user(Some(at), || {
            (
                tr!("dialog-no-folder-title"),
                tr!("dialog-no-folder-message", path = path.clone()),
            )
        });
        None
    }

    fn add_project(&mut self, at: ScreenId, folder: &Path) {
        let project = self.workspace.add_project(folder);
        self.note_origins();
        self.look_for_icons();
        self.new_session(at, Some(&project), None, None);
    }

    /// Changes what a project or a session keeps for later.
    fn edit(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::ContinueCutOff { session } => self.continue_cut_off(&session),
            Action::TakeStep { session, step } => self.take_step(at, &session, step),
            Action::CheckGithub => {
                self.check_github();
                for selected in self.screens.all_selected() {
                    self.read_publish(&selected);
                    self.hurry_pull(&selected);
                }
            }
            action @ (Action::SetArchived { .. }
            | Action::MarkUnread { .. }
            | Action::KeepSession { .. }
            | Action::Snooze { .. }
            | Action::EndSnooze { .. }
            | Action::DoToSessions { .. }
            | Action::UndoPutAway { .. }) => self.put_away(at, action),
            Action::SetPlace { session, in_folder } => self.set_place(&session, in_folder),
            Action::ToggleCheckLog { session, page } => self.toggle_check_log(session, page),
            Action::RerunCheck {
                session,
                number,
                page,
            } => self.begin_rerun(session, number, page),
            Action::ChoosePull {
                session,
                repository,
                number,
            } => self.choose_pull(&session, &repository, number),
            Action::MergePull {
                session,
                number,
                method,
            } => self.begin_merge(at, session, number, merge::method_of(method)),
            Action::EndDraft { session, number } => self.begin_end_draft(session, number),
            Action::PostToPull {
                session,
                number,
                to,
                text,
            } => self.begin_post(at, session, number, reply::place_of(to), text),
            Action::SettleTalk {
                session,
                number,
                talk,
                resolved,
            } => self.begin_settling(session, number, talk, resolved),
            Action::QuoteTalk { session, talk } => self.quote_talk(session, talk),
            Action::RemoveQuote { session, quote } => self.remove_quote(&session, &quote),
            Action::ListBranches { session, query } => self.list_branches(at, &session, query),
            Action::SetStart { session, start } => self.set_start(at, &session, &start),
            Action::PickStart {
                session,
                kind,
                query,
            } => self.pick_start(at, &session, query.map(|query| (kind, query))),
            Action::StartWith { session, number } => self.start_with(at, &session, number),
            Action::BeginFromGithub {} => self.begin_from_github(at),
            Action::DeleteComment { session, id } => {
                if let Some(session) = self.workspace.session_mut(&session) {
                    session.comments.retain(|comment| comment.id != id);
                }
                self.screens.mark_changes(&session);
            }
            Action::DeleteComments { session } => {
                if let Some(session) = self.workspace.session_mut(&session) {
                    session.comments.clear();
                }
                self.screens.mark_changes(&session);
            }
            action @ (Action::AddProject
            | Action::ChooseProjectFolder { .. }
            | Action::ChooseFiles { .. }
            | Action::ToggleSidebar
            | Action::ToggleChanges
            | Action::ToggleTerminal
            | Action::ShowChanges { .. }
            | Action::ShowErrand { .. }
            | Action::CloseErrand
            | Action::OpenSettings { .. }
            | Action::OpenLoginItems
            | Action::RevealProject { .. }
            | Action::RevealSession { .. }
            | Action::CopyFolder { .. }
            | Action::ShowAttachment { .. }
            | Action::ShowFile { .. }
            | Action::OpenPull { .. }
            | Action::OpenCheck { .. }
            | Action::OpenPullComment { .. }
            | Action::TogglePull
            | Action::OpenRemark { .. }) => self.show(at, action),
            // Refused before.
            Action::Unknown => {}
            other => self.perform_operation(at, other),
        }
    }

    /// Only before the session has begun.
    fn set_place(&mut self, session: &str, in_folder: bool) {
        if let Some(entry) = self.workspace.session_mut(session)
            && !entry.has_begun()
            && entry.place.is_open()
        {
            entry.place = place(in_folder);
        }
        self.read_publish(session);
    }

    /// Adds a comment, or gives the one with its ID another text.
    fn save_comment(&mut self, session: &str, comment: Comment) {
        let Some(entry) = self.workspace.session_mut(session) else {
            return;
        };
        if comment.text.is_empty() {
            return;
        }
        match entry
            .comments
            .iter_mut()
            .find(|other| other.id == comment.id)
        {
            Some(other) => {
                other.text = comment.text;
                other.mentions = comment.mentions;
                other.is_outdated = comment.is_outdated;
            }
            None => entry.comments.push(comment),
        }
        self.screens.mark_changes(session);
    }

    /// Only one that the agent offers.
    fn set_model(&mut self, session: &str, model: Option<String>) {
        let Some(entry) = self.workspace.session_mut(session) else {
            return;
        };
        let offers = self.agents.offers_of(&entry.agent);
        if entry.model == model || !offers.has_model(model.as_deref()) {
            return;
        }
        entry.model = model;
        entry.effort = (entry.effort.take())
            .filter(|effort| !offers.lacks_effort(entry.model.as_deref(), effort));
        if let Some(live) = self.lives.get_mut(session) {
            live.using = None;
            live.exchange.context = None;
        }
    }

    /// Only one that the model has.
    fn set_effort(&mut self, session: &str, effort: Option<String>) {
        let Some(entry) = self.workspace.session_mut(session) else {
            return;
        };
        let offers = self.agents.offers_of(&entry.agent);
        if offers.has_effort(entry.model.as_deref(), effort.as_deref()) {
            entry.effort = effort;
        }
    }

    /// A stricter mode applies at once, also to a working agent.
    fn set_mode(&mut self, session: &str, mode: Mode) {
        let can = |agent: &dyn Agent| agent.abilities().modes.contains(&mode);
        if !self.agent_of(session).is_some_and(can) {
            return;
        }
        let Some(entry) = self.workspace.session_mut(session) else {
            return;
        };
        let is_narrower = mode < std::mem::replace(&mut entry.mode, mode);
        self.tell_agent(session, None, |agent| agent.set_mode(mode));
        self.tighten_errand(session);
        if is_narrower {
            self.show_once_saved();
        }
    }

    /// `None` if this version does not know it.
    fn agent_of(&self, session: &str) -> Option<&'static dyn Agent> {
        redshift_agent::agent(&self.workspace.session(session)?.agent)
    }

    /// A message reaches the agent at once, whatever it does now.
    fn hears(&self, session: &str) -> bool {
        let live = self.lives.get(session);
        // Until the bot is done, there is nothing to tell the agent of what it left to it.
        if live.is_some_and(Live::leaves_errand) {
            return false;
        }
        let activity = live.map_or_default(Live::own_activity);
        self.agent_of(session)
            .is_some_and(|agent| agent.abilities().hears(activity))
    }

    /// A message that waits can be said at once.
    fn can_send_queued(&self, session: &str) -> bool {
        self.can_hear(session) && self.hears(session)
    }

    /// Says something to the session's agent or to the bot on an errand, if it runs, and takes in
    /// what came of it.
    fn tell_agent(
        &mut self,
        session: &str,
        errand: Option<&str>,
        say: impl FnOnce(&mut Running) -> Vec<Event>,
    ) {
        if let Some(exchange) = self.exchange_mut(session, errand) {
            let events = exchange.tell(say);
            self.take_in(session, errand, events);
        }
    }

    fn take_in(&mut self, session: &str, errand: Option<&str>, events: Vec<Event>) {
        for event in events {
            match errand {
                Some(errand) => self.happened_on_errand(session, errand, event),
                None => self.happened(session, event),
            }
        }
    }

    /// Opens or closes a row of tool calls. What came of them is read on a thread.
    fn open_work(
        &mut self,
        at: ScreenId,
        session: &str,
        errand: Option<&str>,
        row: usize,
        on: bool,
    ) {
        let Some(exchange) = self.exchange_mut(session, errand) else {
            return;
        };
        let tools = exchange.tools_in(row);
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let opened = screen.visit_mut(session).opened_mut(errand);
        if !on {
            opened.close(row, &tools);
            return;
        }
        opened.open(row);
        let (store, owner) = (self.store.clone(), session.to_owned());
        let errand = errand.map(str::to_owned);
        std::thread::spawn(move || {
            let read = store.load_details(whose(&owner, errand.as_deref()), &tools);
            on_main(move || {
                with(|state| {
                    let read = report_error("read what tools did", read).unwrap_or_default();
                    if state.exchange_mut(&owner, errand.as_deref()).is_some()
                        && let Some(screen) = state.screens.get_mut(at)
                    {
                        let visit = screen.visit_mut(&owner);
                        visit.opened_mut(errand.as_deref()).show(row, read);
                    }
                });
                refresh_soon();
            });
        });
    }

    fn select(&mut self, at: ScreenId, session: &str) {
        // Before it counts as seen.
        if let Some(held) = self.hold(session) {
            if self.screens.selected(at) != Some(session) {
                self.leave_pull(at);
                if let Some(screen) = self.screens.get_mut(at) {
                    screen.is_between = false;
                    screen.selected = Some(session.to_owned());
                    screen.held = Some(held);
                }
            }
            self.workspace.select(session);
        }
        self.show_sessions(at);
        self.open_selected();
    }

    fn go_to(&mut self, at: ScreenId, session: Option<String>) {
        if let Some(session) = session {
            self.select(at, &session);
        }
    }

    fn open_selected(&mut self) {
        for selected in self.screens.all_selected() {
            self.open(&selected);
        }
    }

    /// The project of the session that is selected on the screen, or else the first.
    fn current_project(&self, at: ScreenId) -> Option<&Project> {
        self.workspace.current_project(self.screens.selected(at))
    }

    /// Does what belongs to the action of that number, also if it comes later.
    fn as_part_of<R>(&mut self, number: u32, act: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.acting, number);
        let done = act(self);
        self.acting = before;
        done
    }

    /// Selects a new session on the screen, and returns its ID. `worker` and `place` are what the
    /// user named.
    fn new_session(
        &mut self,
        at: ScreenId,
        project: Option<&str>,
        worker: Option<Worker>,
        place: Option<Place>,
    ) -> Option<String> {
        let project = project
            .map(str::to_owned)
            .or_else(|| Some(self.current_project(at)?.id.clone()))?;
        let agents = &self.agents;
        let reuse = |session: &Session| {
            if self.drafts.awaits_saying(&session.id) {
                Reuse::Never
            } else if self.screens.showing(&session.id).is_empty() {
                Reuse::Renewed
            } else {
                Reuse::AsItIs
            }
        };
        let bot = worker.as_ref().map(Worker::bot);
        let with = (bot.as_ref())
            .and_then(|bot| self.workspace.agent_of_bot(&project, bot))
            .cloned();
        if let Some(agent) = with
            .as_ref()
            .map(|with| &with.agent)
            .filter(|id| !id.is_known())
        {
            let agent = snapshot::agent_name(agent);
            let reason = || tr!("schedules-unknown-agent", agent = agent.clone());
            self.tell_user(Some(at), || (tr!("bots-read-failed-title"), reason()));
            return None;
        }
        let of_agent = |agent: Option<&AgentId>| {
            let chosen = agent.filter(|agent| bot.is_none() || can_be_bot(agent));
            match (chosen, &with) {
                (Some(agent), _) => agents.defaults(agent.clone()),
                (None, Some(with)) => agents.defaults_of_bot(with),
                (None, None) if bot.is_some() => agents.defaults(agents.first_bot()),
                (None, None) => agents.defaults(agents.first()),
            }
        };
        let before = self.workspace.bots_of_blank(&project);
        let new = self
            .workspace
            .new_session(&project, worker, place, of_agent, reuse, now())?;
        let before = before.into_iter().find(|(session, _)| *session == new);
        self.find_agent_for_bot(&new, before.and_then(|(_, bot)| bot).as_ref());
        // The commands offered may be those of another agent.
        self.screens.offer_nothing(&new);
        self.select(at, &new);
        if self.acting != 0 {
            let (number, session) = (self.acting, new.clone());
            self.send_to(at, ToScreen::Began { number, session });
        }
        Some(new)
    }

    /// Reads a session's conversation, unless it is there.
    fn open(&mut self, session: &str) {
        if self.lives.contains_key(session) || self.workspace.session(session).is_none() {
            return;
        }
        let items = report_error("read a conversation", self.store.load_items(session)).flatten();
        let rewind = self.store.load_rewind(session);
        let is_known = rewind.is_ok();
        if !is_known && let Some(entry) = self.workspace.session_mut(session) {
            entry.stop_halfway(Halfway::Unreadable);
        }
        let rewind = report_error("read an undo", rewind).flatten();
        // Without the undo it is not known what it needs.
        let cleans = is_known && items.is_some();
        if let Some(items) = items.as_ref().filter(|_| is_known) {
            let queued = self.workspace.session(session).into_iter();
            let queued = queued.flat_map(|entry| entry.queue.items());
            let queued = queued.flat_map(|message| &message.attachments);
            let undone = rewind.iter().flat_map(|rewind| &rewind.items);
            let drafted = self.drafts.get(session).into_iter();
            let drafted = drafted.flat_map(Drafts::files);
            let used = sent_files(items.iter().chain(undone))
                .chain(queued.chain(drafted).map(|file| &file.path))
                .cloned()
                .collect();
            let kept = self.store.keep_files(session, &used);
            report_error("remove images that were not sent", kept);
        }
        self.lives.insert(
            session.to_owned(),
            Live {
                exchange: Exchange::of(items.unwrap_or_default()),
                rewind,
                ..Live::default()
            },
        );
        if cleans {
            self.drop_errands(session);
        }
        self.hear_later(session);
    }

    /// Removes the session from the list. The screens that show it go on from it.
    fn remove_session(&mut self, session: &str) {
        self.workspace.remove_session(session);
        self.leave(session);
        self.screens.forget(session);
    }

    /// Ends a removed session's agent and removes its data.
    fn forget(&mut self, session: &str) {
        self.end_brings(session);
        self.lives.remove(session);
        self.drafts.forget(session);
        self.operations.forget(session);
        self.shells.forget(session);
        self.pull_views.forget(session);
        // First, so that a crash leaves no session without its data.
        self.save_workspace();
        report_error("remove a conversation", self.store.remove_session(session));
    }

    fn pull_of(&self, session: &str) -> Option<&publish::Pull> {
        self.lives.get(session)?.publish.pull.as_ref()
    }

    /// Says what a button stands for, unless the agent works: it would mix with what it does.
    fn ask(&mut self, session: &str, text: &str) {
        if self
            .lives
            .get(session)
            .is_some_and(|live| live.activity() == Activity::Idle)
            && self.can_hear(session)
        {
            self.note_said(session);
            self.say_as_user(
                session,
                Said::new(text, Vec::new()),
                Default::default(),
                &[],
            );
        }
    }

    /// Says it as `ask` does, or has it wait in the queue until the agent is done.
    fn ask_in_turn(&mut self, session: &str, goal: Goal, text: impl FnOnce(&str) -> String) {
        let local = (self.lives.get(session)).and_then(|live| live.publish.local.as_ref());
        let Some(branch) = local.map(|local| local.branch.clone()) else {
            return;
        };
        if !self.can_hear(session) {
            return;
        }
        let text = text(&branch);
        if snapshot::activity_of(&self.lives, session) == Activity::Idle {
            self.prepare_for(session, goal);
            self.ask(session, &text);
        } else if let Some(entry) = self.workspace.session_mut(session) {
            entry.bring_back();
            entry.queue.push(Queued {
                id: redshift_core::id::new_id(),
                text,
                mentions: Vec::new(),
                attachments: Vec::new(),
                quotes: None,
                asks: Some(Asks { goal, branch }),
            });
            entry.said_at = Some(now());
            self.save_workspace();
        }
    }

    /// Just before the agent hears of it.
    fn prepare_for(&mut self, session: &str, goal: Goal) {
        if matches!(goal, Goal::CommitAndCreatePull | Goal::CreatePull)
            && let Some(live) = self.lives.get_mut(session)
        {
            live.publish.expects_new = true;
        }
    }

    /// With `commits`, what is not committed yet goes with it.
    fn ask_for_pull(&mut self, session: &str, commits: bool) {
        let known = self.known(session);
        let branch = self
            .lives
            .get(session)
            .and_then(|live| Some(&live.publish.local.as_ref()?.branch));
        let is_elsewhere = (known.made.as_ref()).is_some_and(|made| Some(&made.branch) != branch);
        let issue = (self.workspace.session(session))
            .and_then(|entry| entry.issue.as_ref())
            .filter(|_| !is_elsewhere);
        let base = known
            .made
            .filter(|made| Some(&made.branch) == branch)
            .and_then(|made| made.base_branch);
        let mut text = match (commits, base) {
            (true, Some(base)) => tr!("publish-ask-pull-from", base = base),
            (true, None) => tr!("publish-ask-pull"),
            (false, Some(base)) => tr!("publish-ask-pull-only-from", base = base),
            (false, None) => tr!("publish-ask-pull-only"),
        };
        if let Some(issue) = issue {
            text.push_str(&tr!(
                "publish-ask-pull-closes",
                number = issue.number.to_string()
            ));
        }
        let goal = if commits {
            Goal::CommitAndCreatePull
        } else {
            Goal::CreatePull
        };
        self.ask_in_turn(session, goal, |_| text);
    }

    fn ask_to_fix(&mut self, session: &str) {
        let Some(pull) = self.pull_of(session) else {
            return;
        };
        let checks: Vec<String> = pull
            .failed
            .iter()
            .take(MAX_CHECKS)
            .map(|check| format!("- {} {}", check.name, check.url))
            .collect();
        let text = tr!(
            "publish-ask-fix",
            number = pull.number.to_string(),
            checks = checks.join("\n")
        );
        self.ask(session, &text);
    }

    fn ask_to_resolve(&mut self, session: &str) {
        let Some(pull) = self.pull_of(session) else {
            return;
        };
        let text = tr!(
            "publish-ask-conflicts",
            number = pull.number.to_string(),
            base = pull.base.clone()
        );
        self.ask(session, &text);
    }

    fn ask_to_update(&mut self, session: &str) {
        let Some(pull) = self.pull_of(session) else {
            return;
        };
        let text = tr!(
            "publish-ask-update",
            number = pull.number.to_string(),
            base = pull.base.clone()
        );
        self.ask(session, &text);
    }

    fn push(&mut self, at: ScreenId, session: &str) {
        let Some(folder) = self.folder(session) else {
            return;
        };
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let Some(local) = live.publish.local.clone() else {
            return;
        };
        let to = match local.destination {
            Destination::To { remote, branch } => (remote, branch),
            Destination::Nowhere | Destination::Closed { .. } => return,
            Destination::Unclear { remote, upstream } => {
                self.tell_user(Some(at), || {
                    let message = tr!(
                        "publish-push-unclear",
                        branch = local.branch.clone(),
                        remote = remote.clone(),
                        upstream = upstream.clone()
                    );
                    (tr!("publish-push-failed"), message)
                });
                return;
            }
        };
        live.publish.pushing = true;
        let owner = session.to_owned();
        publish::push(folder, local.branch, to, move |result| {
            with(|state| {
                if let Some(live) = state.lives.get_mut(&owner) {
                    live.publish.pushing = false;
                }
                state.stir(&owner);
                state.read_publish(&owner);
                state.refresh();
                if let Err(error) = result {
                    let message = tail_of(error.to_string().as_bytes());
                    state.tell_user(Some(at), || (tr!("publish-push-failed"), message.clone()));
                }
            });
        });
    }

    fn folder(&self, session: &str) -> Option<PathBuf> {
        let session = self.workspace.session(session)?;
        self.workspace.folder_of(session).map(Path::to_path_buf)
    }

    /// Finds out where a worktree for the session would begin, unless it has begun.
    fn read_latest_main(&self, session: &str) {
        let entry = self.workspace.session(session);
        let Some(project) = entry
            .filter(|entry| !entry.has_begun())
            .and_then(|entry| self.workspace.project(&entry.project))
        else {
            return;
        };
        let project = project.path.clone();
        work::spawn(move || {
            let main = work::latest::expected(&project);
            on_main(move || {
                with(|state| match main {
                    Some(main) => state.latest_mains.insert(project, main),
                    None => state.latest_mains.remove(&project),
                });
                refresh_soon();
            });
        });
    }

    /// Looks at how far the session's work has come.
    fn read_publish(&mut self, session: &str) {
        let Some(folder) = self.folder(session) else {
            return;
        };
        if self
            .workspace
            .session(session)
            .is_none_or(|entry| entry.place == Place::NewWorktree)
        {
            return;
        }
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if !live.publish.begin(&folder) {
            return;
        }
        let lookup = self.lookup(session);
        let owner = session.to_owned();
        publish::read(folder.clone(), lookup, move |reading| {
            with(|state| state.publish_read(&owner, &folder, reading));
            refresh_soon();
        });
    }

    fn lookup(&self, session: &str) -> Lookup {
        let entry = self.workspace.session(session);
        let live = self.lives.get(session);
        Lookup {
            known: self.known(session),
            pulls: entry.map_or_default(Session::known_pulls),
            // A watched one stays until its watch ends.
            expects_new: live.is_some_and(|live| live.publish.expects_new)
                && self.watch(session).is_none(),
        }
    }

    fn publish_read(&mut self, session: &str, folder: &Path, reading: Reading) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let is_answer = matches!(reading, Reading::Pull { .. });
        let before = live.publish.pull_branch();
        let again = live.publish.heard(folder, reading);
        // The pull request says what the branch is compared with, and whether it has changes.
        if live.publish.pull_branch() != before {
            let compares = |screen: &Screen| {
                !matches!(screen.changes.scope, ChangesScope::Turn { .. })
                    && screen.changes.session.as_deref() == Some(session)
            };
            for at in self.screens.ids() {
                if self.screens.get(at).is_some_and(compares) {
                    self.read_changes(at);
                }
            }
        }
        if is_answer {
            self.remember_pull(session, again);
            self.follow_pull(session);
        }
        if again {
            self.read_publish(session);
        } else if let Some(live) = self.lives.get_mut(session)
            && !live.publish.is_reading()
            && std::mem::take(&mut live.queue_waits)
        {
            self.send_next(session, true);
        }
    }

    /// Keeps which pull request was found. The one that the agent was asked for is there at the latest
    /// when it is done, unless what was read is `old`.
    fn remember_pull(&mut self, session: &str, old: bool) {
        let is_watched = self.watch(session).is_some();
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if !old && !is_watched && live.activity() == Activity::Idle {
            live.publish.expects_new = false;
        }
        // What is old may be from before the user chose another one. It is read again.
        let found = live.publish.to_remember().filter(|_| !old);
        let entry = self.workspace.session_mut(session);
        if let (Some(entry), Some((found, seen))) = (entry, found) {
            let is_new = entry.pulls.remember(found.clone());
            if entry.pulls.see(&found, &seen) || is_new {
                self.save_workspace();
            }
        }
    }

    /// Where the session's branch may have begun.
    fn known(&self, session: &str) -> Known {
        Known {
            made: self
                .workspace
                .session(session)
                .and_then(|entry| worktree_of(&entry.place))
                .map(work::made),
            pull: self
                .lives
                .get(session)
                .and_then(|live| live.publish.pull_branch()),
        }
    }

    /// Says it to the agent with the comments on the changes and the attached files.
    fn send(&mut self, session: &str, held: Held) {
        let id = held.waiting.id.clone();
        if self.send_now(session, held) {
            self.save_workspace();
            self.change_drafts(session, |drafts| drafts.end_wait(&id));
            self.save_drafts(session);
        }
    }

    /// Returns `false` if it has to wait.
    fn send_now(&mut self, session: &str, mut held: Held) -> bool {
        self.open(session);
        if !self.can_hear(session) {
            // Kept for later rather than said to nobody.
            held.when = When::Done;
        }
        let hears = self.hears(session);
        let Some(live) = self.lives.get_mut(session) else {
            return true;
        };
        if !held.has_files {
            held.awaits = live.coming_from(held.at);
            if !held.awaits.is_empty() {
                live.held.push(held);
                return false;
            }
        }
        let length = live.exchange.timeline.items().len();
        let Held { waiting, when, .. } = held;
        let Waiting { id, said, .. } = waiting;
        let attachments = self.change_drafts(session, |drafts| drafts.begin_to_say(&id, length));
        // If the app ends in between, the next one finds out whether it was said.
        self.save_drafts(session);
        let Some(entry) = self.workspace.session_mut(session) else {
            return true;
        };
        let (said, quotes) = message_with(said, &entry.comments, &entry.quotes);
        entry.quotes.clear();
        if !entry.comments.is_empty() {
            entry.comments.clear();
            self.screens.mark_changes(session);
        }
        if said.text.is_empty() && attachments.is_empty() {
            return true;
        }
        entry.said_at = Some(now());
        let queued = Queued {
            id,
            text: said.text,
            mentions: said.mentions,
            attachments,
            quotes,
            asks: None,
        };
        match when {
            When::Now(denies) if hears => self.say_message(session, queued, &denies),
            When::Now(denies) => {
                entry.queue.push_first(queued);
                self.turn_down(session, &denies);
            }
            When::Done => {
                entry.bring_back();
                entry.queue.push(queued);
                self.go_on(session);
            }
        }
        true
    }

    /// What the user says, and does to say it.
    fn compose(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::Complete { session, place, of } => self.complete(at, &session, place, of),
            Action::Attach { session, paths } => {
                self.attach_files(at, &session, paths);
            }
            Action::Bring { session, id } => self.bring(at, &session, id),
            Action::StopBringing { session, id } => self.stop_bringing(&session, &id),
            Action::RemoveAttachment { session, path } => {
                self.remove_attachment(&session, Path::new(&path));
            }
            Action::AnswerQuestions {
                session,
                errand,
                inquiry,
                answers,
            } => {
                let talk = self.talk_of(&session, errand);
                self.answer_questions(&session, talk.as_deref(), &inquiry, answers.as_deref());
                self.end_answers(&session, talk, inquiry);
            }
            Action::SendQueued {
                session,
                id,
                denies,
            } => {
                let denies = self.seen(at, &session, denies);
                if self.can_send_queued(&session)
                    && let Some(message) = self.take_queued(&session, &id)
                {
                    self.say_queued(&session, message, &denies);
                }
            }
            Action::EditQueued { session, id } => {
                self.open(&session);
                if self.take_held_back(at, &session, &id) {
                    return;
                }
                if let Some(message) = self.take_queued(&session, &id) {
                    let (own, quotes) = split_message(&message.text, message.quotes.as_deref());
                    let said = Said {
                        text: own.to_owned(),
                        mentions: message.mentions,
                    };
                    let quotes = quotes.into_iter().map(|(quote, _)| quote.clone()).collect();
                    self.change_drafts(&session, |drafts| {
                        drafts.add(&said);
                        drafts.attachments_mut().extend(message.attachments);
                    });
                    self.bring_quotes(&session, quotes);
                    self.goes_on_writing(at, &session);
                    self.save_drafts(&session);
                }
            }
            Action::RemoveQueued { session, id } => {
                if let Some(message) = self.take_queued(&session, &id) {
                    message.attachments.into_iter().for_each(discard);
                }
            }
            Action::Recall { session, earlier } => self.bring_back(at, &session, earlier),
            Action::ResumeQueue { session } => {
                if let Some(entry) = self.workspace.session_mut(&session) {
                    entry.resume_queue(now());
                    self.await_times();
                }
                self.go_on(&session);
            }
            _ => {}
        }
    }

    fn take_queued(&mut self, session: &str, id: &str) -> Option<Queued> {
        self.workspace.session_mut(session)?.queue.take(id)
    }

    /// Sends the next message of the queue, unless the agent works or the queue is on hold.
    fn go_on(&mut self, session: &str) {
        self.send_next(session, false);
    }

    /// What a button asked for is sent only if it still makes sense, which the branch tells once it
    /// `is_read` after all that was done.
    fn send_next(&mut self, session: &str, is_read: bool) {
        self.open(session);
        if self
            .lives
            .get(session)
            .is_none_or(|live| live.activity() != Activity::Idle)
            || !self.can_hear(session)
        {
            return;
        }
        let Some(entry) = self.workspace.session_mut(session) else {
            return;
        };
        if entry.holds_queue_at_limit(now()) {
            return;
        }
        let asks = entry.queue.next().and_then(|next| next.asks.clone());
        if asks.is_some() && !is_read && self.waits_for_branch(session) {
            return;
        }
        let live = self.lives.get(session);
        let needless = live
            .zip(asks)
            .and_then(|(live, asks)| live.publish.is_needless(&asks));
        let next = (self.workspace.session_mut(session)).and_then(|entry| entry.queue.take_next());
        let Some(message) = next else {
            return;
        };
        if let Some(why) = needless {
            if let Some(live) = self.lives.get_mut(session) {
                let notice = Item::Notice(Notice::NotAsked { why });
                live.exchange.timeline.push(notice);
            }
            self.save_items(session);
            self.save_workspace();
            return self.send_next(session, is_read);
        }
        self.say_queued(session, message, &[]);
        self.save_workspace();
    }

    /// Has the queue go on after the branch was read. Returns `false` if it cannot be read.
    fn waits_for_branch(&mut self, session: &str) -> bool {
        let is_reading = |state: &Self| {
            let live = state.lives.get(session);
            live.is_some_and(|live| live.publish.is_reading())
        };
        if !is_reading(self) {
            self.read_publish(session);
        }
        let waits = is_reading(self);
        if let Some(live) = self.lives.get_mut(session) {
            live.queue_waits = waits;
        }
        waits
    }

    fn say_queued(&mut self, session: &str, message: Queued, denies: &[String]) {
        self.open(session);
        if let (Some(live), Some(entry)) = (
            self.lives.get_mut(session),
            self.workspace.session_mut(session),
        ) {
            live.said_last = None;
            entry.saying = Some(Saying {
                message: message.clone(),
                at: live.exchange.timeline.items().len(),
            });
        }
        // If the host ends in between, the next one finds out whether it was said.
        self.save_workspace();
        if let Some(asks) = &message.asks {
            self.prepare_for(session, asks.goal);
        }
        self.say_message(session, message, denies);
        let entry = self.workspace.session(session);
        let said = entry.and_then(|entry| entry.saying.clone());
        if let Some(live) = self.lives.get_mut(session) {
            live.said_last = said;
        }
    }

    fn say_message(&mut self, session: &str, message: Queued, denies: &[String]) {
        let Queued {
            text,
            mentions,
            attachments,
            quotes,
            ..
        } = message;
        let said = Said { text, mentions };
        self.say_as_user(session, said, (attachments, quotes), denies);
    }

    fn attach_files(&mut self, at: ScreenId, session: &str, paths: Vec<String>) {
        let sources = paths.into_iter().map(|path| Source::File(path.into()));
        self.attach(at, session, sources.collect());
    }

    fn attach(&mut self, at: ScreenId, session: &str, mut sources: Vec<Source>) {
        self.open(session);
        if !self.lives.contains_key(session) {
            return;
        }
        sources.truncate(self.room_to_attach(at, session, sources.len()));
        if sources.is_empty() {
            return;
        }
        let id = self.begin_reading(at, session);
        let (owner, files) = (session.to_owned(), id.clone());
        let begun = self.store.files_folder(session).and_then(|folder| {
            attach::read(sources, folder, move |attached| {
                with(|state| state.attached(at, &owner, &files, attached));
                refresh_soon();
            })
        });
        if report_error("attach files", begun).is_none() {
            self.attached(at, session, &id, Attached::default());
        }
    }

    /// How many more can go with the message. The user is told if `wanted` are too many.
    fn room_to_attach(&mut self, at: ScreenId, session: &str, wanted: usize) -> usize {
        let attached = self.drafts.get(session);
        let attached = attached.map_or(0, |drafts| drafts.attachments().len());
        let coming = self.lives.get(session);
        let coming = coming.map_or(0, |live| live.attaching.len());
        let room = MAX_ATTACHMENTS.saturating_sub(attached + coming);
        if wanted > room {
            self.tell_user(Some(at), || {
                let message = tr!("attach-many-message", count = MAX_ATTACHMENTS);
                (tr!("attach-many-title"), message)
            });
        }
        room
    }

    fn tell_not_attached(&mut self, at: ScreenId, names: &[String]) {
        if !names.is_empty() {
            let names: Vec<_> = names.iter().map(|name| visible(name)).collect();
            self.tell_user(Some(at), || (tr!("attach-failed-title"), names.join("\n")));
        }
    }

    fn remove_attachment(&mut self, session: &str, path: &Path) {
        let removed = self.change_drafts(session, |drafts| {
            let files = drafts.attachments_mut();
            let index = files.iter().position(|file| file.path == path)?;
            Some(files.remove(index))
        });
        self.save_drafts(session);
        self.discard_unsent(session, removed.into_iter().collect());
    }

    /// Offers what fits what is typed; what it chooses from may have to be read first.
    fn complete(
        &mut self,
        at: ScreenId,
        session: &str,
        place: ComposePlace,
        of: Option<Completing>,
    ) {
        self.open(session);
        let Some(entry) = self.workspace.session(session) else {
            return;
        };
        let (Some(project), Some(folder)) = (
            self.workspace.project(&entry.project),
            self.workspace.folder_of(entry),
        ) else {
            return;
        };
        let agent = redshift_agent::agent(&entry.agent);
        let of_agent = (entry.agent.clone(), project.path.clone());
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let visit = screen.visit_mut(session);
        // An agent takes commands at the beginning of a message only.
        let of = of.filter(|of| {
            place == ComposePlace::Message || !matches!(of, Completing::Command { .. })
        });
        let is_elsewhere = visit
            .completing
            .as_ref()
            .is_some_and(|(at, _)| *at != place);
        if of.is_none() && is_elsewhere {
            return;
        }
        let names_file = |of: Option<&Completing>| matches!(of, Some(Completing::File { .. }));
        let before = visit.completing.as_ref().map(|(_, of)| of);
        let begins = names_file(of.as_ref()) && (is_elsewhere || !names_file(before));
        visit.completing = of.map(|of| (place, of));
        if begins {
            let owner = session.to_owned();
            work::list_files(folder.to_path_buf(), move |files| {
                with(|state| {
                    if state.lives.contains_key(&owner)
                        && let Some(screen) = state.screens.get_mut(at)
                    {
                        screen.visit_mut(&owner).files = files;
                    }
                    state.offer(at, &owner);
                });
                refresh_soon();
            });
        }
        if matches!(visit.completing, Some((_, Completing::Command { .. })))
            && let Some(agent) = agent
            && !self.commands.contains_key(&of_agent)
        {
            self.commands.insert(of_agent.clone(), Vec::new());
            let owner = session.to_owned();
            work::list_commands(agent, of_agent.1.clone(), move |commands| {
                with(|state| {
                    if commands.is_empty() {
                        // Asked again the next time.
                        state.commands.remove(&of_agent);
                    } else {
                        state.commands.insert(of_agent, commands);
                    }
                    for at in state.screens.ids() {
                        state.offer(at, &owner);
                    }
                });
                refresh_soon();
            });
        }
        self.offer(at, session);
    }

    fn offer(&mut self, at: ScreenId, session: &str) {
        let agent = self.agent_of(session);
        let bots = self.bots_to_point_at(session);
        let entry = self.workspace.session(session);
        let project = entry.and_then(|entry| self.workspace.project(&entry.project));
        let project = project.map_or("", |project| &project.name);
        let commands = self
            .commands_key(session)
            .and_then(|key| self.commands.get(&key));
        if self.lives.contains_key(session)
            && let Some(screen) = self.screens.get_mut(at)
        {
            let visit = screen.visit_mut(session);
            visit.completion =
                visit
                    .completing
                    .clone()
                    .zip(agent)
                    .and_then(|((place, of), agent)| {
                        let commands = commands.map_or(&[][..], Vec::as_slice);
                        snapshot::completion(
                            agent,
                            place,
                            of,
                            &visit.files,
                            commands,
                            &bots,
                            project,
                        )
                    });
            if visit.completing.is_none() {
                visit.files = Vec::new();
            }
        }
    }

    fn commands_key(&self, session: &str) -> Option<(AgentId, PathBuf)> {
        let entry = self.workspace.session(session)?;
        let project = self.workspace.project(&entry.project)?;
        Some((entry.agent.clone(), project.path.clone()))
    }

    /// The user sends something now, whenever the agent hears of it.
    fn note_said(&mut self, session: &str) {
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.said_at = Some(now());
        }
    }

    /// The agent takes it into account at once when it works. Afterwards denies and closes what `denies` names.
    fn say_as_user(
        &mut self,
        session: &str,
        said: Said,
        (attachments, quotes): (Vec<Attachment>, Option<Box<Sent>>),
        denies: &[String],
    ) {
        let Said { text, mentions } = said;
        self.open(session);
        self.mix(session);
        let origin = self.origin(session);
        if self.agent_of(session).is_none() {
            return;
        }
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let Some(entry) = self.workspace.session_mut(session) else {
            return;
        };
        if entry.title.is_empty() {
            entry.title = match &entry.issue {
                Some(issue) => title_of(&visible(&issue.title)),
                None => title_for(&text, &attachments),
            };
            entry.began_with = None;
        }
        entry.updated_at = now();
        entry.settle();
        entry.bring_back();
        live.asked_at_limit |= entry.limit.is_some();
        let item = live.exchange.timeline.items().len();
        live.exchange.timeline.push(Item::User {
            text,
            mentions,
            attachments,
            quotes,
            point: None,
        });
        let request = self.renew_request(session);
        let Some(mut message) = self.message_at(session, item) else {
            return;
        };
        let material = [request, message.material.take()];
        let material: Vec<String> = material.into_iter().flatten().collect();
        message.material = (!material.is_empty()).then(|| material.join("\n\n"));
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if live.preparing.is_some() {
            live.waiting.push(message);
        } else if live.working_since.is_some() {
            self.say_at_work(session, message);
        } else {
            live.working_since = Some(now());
            live.asked = origin.map(|origin| (item, origin));
            live.waiting = std::mem::take(&mut live.unheard);
            live.waiting.push(message);
            self.prepare(session);
        }
        self.turn_down(session, denies);
        self.save_items(session);
    }

    /// Denies the approvals and closes the questions of the session's agent that `ids` names.
    fn turn_down(&mut self, session: &str, ids: &[String]) {
        let Some(live) = self.lives.get(session) else {
            return;
        };
        let is_meant = |id: &&String| ids.contains(id);
        let approvals = live.exchange.approvals.iter().map(|approval| &approval.id);
        let denied: Vec<String> = approvals.filter(is_meant).cloned().collect();
        let inquiries = live.exchange.inquiries.iter().map(|inquiry| &inquiry.id);
        let closed: Vec<String> = inquiries.filter(is_meant).cloned().collect();
        for approval in denied {
            self.answer(session, None, &approval, &Answer::Deny);
        }
        for inquiry in closed {
            self.answer_questions(session, None, &inquiry, None);
        }
    }

    /// What the agent is told of its errands with it is on record first.
    fn say_at_work(&mut self, session: &str, message: Message) {
        let live = self.lives.get_mut(session);
        if let Some(telling) = live.and_then(|live| live.telling.as_mut()) {
            telling.push(message);
            return;
        }
        let reports = self.bring_reports(session);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if reports.is_empty() {
            live.keep_said(&message);
            return self.say(session, true, &[message], reports);
        }
        live.telling = Some(vec![message]);
        // A turn that ends before leaves them untold.
        live.reports.add(reports);
        let saved = self.try_save_items(session);
        let owner = session.to_owned();
        let files = [Saved::Items(session)];
        self.once_saved(saved, &files, Failing::Tell, move |state, saved| {
            state.say_with_reports(&owner, saved.is_ok());
        });
    }

    /// The turn may have ended since, and another may be prepared.
    fn say_with_reports(&mut self, session: &str, is_saved: bool) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let messages = live.telling.take().unwrap_or_default();
        if live.preparing.is_some() {
            live.waiting.extend(messages);
        } else if live.working_since.is_some() {
            for message in &messages {
                live.keep_said(message);
            }
            let mut reports = std::mem::take(&mut live.reports);
            if !is_saved {
                self.owe(session, &reports.ids);
                reports = errand::Reports::default();
            }
            self.say(session, true, &messages, reports);
        } else {
            live.working_since = Some(now());
            live.waiting = std::mem::take(&mut live.unheard);
            live.waiting.extend(messages);
            self.prepare(session);
        }
        self.save_items(session);
    }

    fn say(&mut self, session: &str, works: bool, messages: &[Message], reports: errand::Reports) {
        let prompts: std::io::Result<Vec<Prompt>> = messages.iter().map(Message::prompt).collect();
        let takes_reports = messages.iter().position(Message::takes_reports);
        if let Some(live) = self.lives.get_mut(session) {
            live.errands.brought = reports.ids;
        }
        let said = prompts.and_then(|mut prompts| {
            self.ensure_agent(session, works)?;
            if let Some(first) = takes_reports
                && let Some(reports) = reports.text
            {
                let material = &mut prompts[first].material;
                let parts = [Some(reports), material.take()];
                *material = Some(parts.into_iter().flatten().collect::<Vec<_>>().join("\n\n"));
            }
            self.tell_agent(session, None, |agent| agent.say(&prompts));
            if works {
                self.reports_arrived(session);
            }
            Ok(())
        });
        match said {
            Ok(()) => {}
            Err(error) => {
                let text = error.to_string();
                let notice = if works {
                    Notice::failed(text)
                } else {
                    Notice::Unprepared { text }
                };
                self.end_turn(session, Some(notice), Some(Outcome::Failed));
            }
        }
    }

    /// Gets the session's folder ready, then says what waits. Every turn begins here.
    fn prepare(&mut self, session: &str) {
        self.next_serial += 1;
        let serial = self.next_serial;
        if self.is_written(session) {
            if let Some(live) = self.lives.get_mut(session) {
                live.begins = false;
                live.preparing = Some(Preparing::waiting(serial));
            }
            if !self.is_work_noted(session) {
                self.save_workspace();
            }
            return;
        }
        let preparation = self.preparation(session);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.begins = false;
        match preparation {
            Ok(preparation) => {
                let owner = session.to_owned();
                let project = preparation.project.clone();
                let title = self
                    .workspace
                    .session(session)
                    .map_or_else(String::new, |entry| entry.title.clone());
                live.preparing = Some(work::prepare(serial, preparation, move |prepared| {
                    with(|state| state.prepared(&owner, serial, project, &title, prepared));
                    refresh_soon();
                }));
                if !self.is_work_noted(session) {
                    self.save_workspace();
                }
            }
            Err(error) => {
                let notice = Notice::Unprepared {
                    text: error.to_string(),
                };
                self.end_turn(session, Some(notice), Some(Outcome::Failed));
            }
        }
    }

    fn preparation(&mut self, session: &str) -> std::io::Result<Preparation> {
        let gone = || std::io::Error::other("the session is gone");
        let sets_up = |entry: &Session| {
            entry.setup_owed || matches!(entry.place, Place::NewWorktree | Place::Cleared(_))
        };
        let port = if self.workspace.session(session).is_some_and(sets_up) {
            self.port(session)
        } else {
            None
        };
        let agent = self.agent_of(session).ok_or_else(gone)?;
        let entry = self.workspace.session(session).ok_or_else(gone)?;
        let project = self.workspace.project(&entry.project).ok_or_else(gone)?;
        let first = self
            .lives
            .get(session)
            .and_then(|live| live.waiting.first())
            .map(|message| message.text.clone());
        Ok(Preparation {
            agent,
            session: session.to_owned(),
            owns_folder: matches!(entry.place, Place::Worktree(_)),
            project: project.path.clone(),
            project_name: project.name.clone(),
            folder: (self.workspace.folder_of(entry))
                .unwrap_or(&project.path)
                .to_path_buf(),
            is_scheduled: entry.schedule.is_some(),
            worktree_for: first.filter(|_| entry.place == Place::NewWorktree),
            starts_at: entry.starts_at.clone(),
            issue: entry.issue.clone(),
            setup_owed: entry.setup_owed,
            reserved: (self.workspace.cleared())
                .map(|cleared| cleared.worktree.root.clone())
                .collect(),
            again: match &entry.place {
                Place::Cleared(cleared) => Some(cleared.clone()),
                _ => None,
            },
            setup: project.setup.clone(),
            port,
            log: self.store.log_file(Whose::Session(session))?,
        })
    }

    /// `title` is what the session was called when the preparation began.
    fn prepared(
        &mut self,
        session: &str,
        serial: u64,
        project: PathBuf,
        title: &str,
        prepared: Prepared,
    ) {
        let live = self.lives.get_mut(session).filter(|live| {
            live.preparing
                .as_ref()
                .is_some_and(|preparing| preparing.serial == serial)
        });
        let (Some(live), Some(entry)) = (live, self.workspace.session_mut(session)) else {
            // Stopped or deleted meanwhile; no agent has been in the new worktree.
            if let Some(entry) = self.workspace.session_mut(session)
                && matches!(entry.place, Place::Cleared(_))
            {
                if let Some(place) = prepared.place {
                    entry.place = place;
                    self.save_workspace();
                }
            } else if let Some(worktree) = prepared.place.as_ref().and_then(worktree_of) {
                work::remove(project, worktree, work::Loss::Anything, |_, _| {});
            }
            return;
        };
        entry.setup_owed = false;
        live.note = prepared.note;
        live.before = live.before.take().or(prepared.before);
        if prepared.problem.is_some() {
            live.preparing = None;
            live.resumes_worker = false;
            let waiting = std::mem::take(&mut live.waiting);
            live.keep_unheard(waiting);
        }
        // A name given meanwhile stays.
        if let Some(better) = prepared.title.filter(|_| entry.title == title) {
            entry.title = better;
        }
        if let Some(place) = prepared.place {
            entry.place = place;
            entry.starts_at = None;
            if let Some(pull) = prepared.pull {
                entry.pulls.remember(pull);
            }
            self.read_publish(session);
            self.read_branches();
            self.save_workspace();
        }
        if let Some(text) = prepared.problem {
            self.end_turn(
                session,
                Some(Notice::Unprepared { text }),
                Some(Outcome::Failed),
            );
        } else if self.is_written(session) {
            // It got its place only now, and that is not free.
            self.prepare(session);
        } else {
            self.begin_once_saved(session, serial, prepared.moment);
        }
    }

    /// Has the agent begin once it is on record that it does.
    fn begin_once_saved(&mut self, session: &str, serial: u64, moment: Option<Moment>) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.begins = true;
        let mut waiting = std::mem::take(&mut live.waiting);
        // The user may have said something meanwhile, which comes before the worker.
        if !(live.resumes_worker && waiting.is_empty()) {
            live.resumes_worker = false;
            self.recall(session, &mut waiting);
            self.mark(session, moment);
            self.turn_asked(session);
            if waiting.iter().any(Message::takes_reports) {
                let more = self.bring_reports(session);
                if let Some(live) = self.lives.get_mut(session) {
                    live.reports.add(more);
                }
            }
            if let Some(live) = self.lives.get_mut(session) {
                live.waiting = waiting;
            }
        }
        let saved = self.try_save_items(session);
        let saved = saved.and_then(|()| self.try_save_workspace());
        let owner = session.to_owned();
        let files = [Saved::Items(session), Saved::Workspace];
        self.once_saved(saved, &files, Failing::Tell, move |state, saved| {
            state.begin(&owner, serial, &saved);
        });
    }

    fn begin(&mut self, session: &str, serial: u64, saved: &std::io::Result<()>) {
        let is_it = |preparing: &Preparing| preparing.serial == serial;
        let live = self.lives.get_mut(session);
        // Stopped meanwhile.
        let Some(live) = live.filter(|live| live.preparing.as_ref().is_some_and(is_it)) else {
            return;
        };
        live.preparing = None;
        live.begins = false;
        let mut waiting = std::mem::take(&mut live.waiting);
        let mut reports = std::mem::take(&mut live.reports);
        if std::mem::take(&mut live.resumes_worker) && waiting.is_empty() {
            return self.resume_worker(session);
        }
        if let Err(error) = saved
            && !reports.is_empty()
        {
            log::could_not("go on with what others answered, as it is not saved", error);
            self.owe(session, &reports.ids);
            self.save_items(session);
            reports = errand::Reports::default();
            waiting.retain(|message| message.from != From::Workers);
            if waiting.is_empty() {
                let notice = Notice::failed(tr!("errand-unsaved", reason = error.to_string()));
                return self.end_turn(session, Some(notice), Some(Outcome::Failed));
            }
        }
        self.say(session, false, &waiting, reports);
        if !self.is_work_noted(session) {
            self.save_workspace();
        }
    }

    /// Starts the session's agent if there is none or if the session's settings changed while it
    /// rests. A working agent keeps the settings it started with until its turn ends.
    fn ensure_agent(&mut self, session: &str, works: bool) -> std::io::Result<()> {
        let gone = || std::io::Error::other("the session is gone");
        let agent = self.agent_of(session).ok_or_else(gone)?;
        let entry = self.workspace.session(session).ok_or_else(gone)?;
        let folder = self
            .workspace
            .folder_of(entry)
            .ok_or_else(gone)?
            .to_path_buf();
        let launch = Launch {
            conversation: entry.conversation.clone(),
            resume: entry.started,
            cut: entry.cut.clone(),
            mode: entry.mode,
            model: entry.model.clone(),
            effort: self.agents.effort_for(
                &entry.agent,
                entry.model.as_deref(),
                entry.effort.as_deref(),
            ),
            bot: self.bot_launch(agent, entry)?,
            role: Role::Session(delegation_of(agent, entry)),
        };
        let live = self.lives.get_mut(session).ok_or_else(gone)?;
        // Its subagents would end with it.
        let goes_on = live.exchange.onward() != Onward::Nothing;
        let keep = live
            .exchange
            .agent
            .as_ref()
            .is_some_and(|agent| works || goes_on || agent.serves(&launch));
        if keep {
            return Ok(());
        }
        // While the old one keeps it.
        let port = self.port(session);
        let live = self.lives.get_mut(session).ok_or_else(gone)?;
        live.exchange.end_agent();
        self.next_serial += 1;
        let serial = self.next_serial;
        let owner = session.to_owned();
        let (mut running, events) = Running::start(
            agent,
            serial,
            launch,
            Site {
                session: session.to_owned(),
                folder,
                port,
                log: self.store.log_file(Whose::Session(session))?,
                // The old process ends before the new one resumes the conversation.
                after: live.exchange.take_ending(),
            },
            move |report| reported(&owner, serial, report),
        )?;
        running.set_edits(edits(&live.request));
        live.exchange.agent = Some(running);
        for event in events {
            self.happened(session, event);
        }
        Ok(())
    }

    fn answer(&mut self, session: &str, errand: Option<&str>, approval: &str, answer: &Answer) {
        if let Some(exchange) = self.exchange_mut(session, errand) {
            let events = exchange.answer(approval, answer);
            self.time_errand(session);
            self.take_in(session, errand, events);
        }
    }

    /// Without `answers`, closes the questions. Answers that do not fit them change nothing.
    fn answer_questions(
        &mut self,
        session: &str,
        errand: Option<&str>,
        inquiry: &str,
        answers: Option<&[QuestionAnswer]>,
    ) {
        let Some(exchange) = self.exchange_mut(session, errand) else {
            return;
        };
        let mut asked = exchange.inquiries.iter();
        let Some(asked) = asked.find(|asked| asked.id == inquiry) else {
            return;
        };
        let answers = match answers {
            Some(answers) => match worded(&asked.questions, answers) {
                Some(answers) => Some(answers),
                None => return,
            },
            None => None,
        };
        let answers = answers.as_ref();
        let answers = answers.map(|(replies, words)| (&**replies, &**words));
        let events = exchange.answer_questions(inquiry, answers);
        self.time_errand(session);
        self.take_in(session, errand, events);
        self.save_talk(session, errand);
    }

    fn save_talk(&self, session: &str, errand: Option<&str>) {
        match errand {
            Some(errand) => self.save_errand(session, errand),
            None => self.save_items(session),
        }
    }

    /// Keeps what a crash would lose of a long turn, without saving at every word.
    fn save_talk_soon(&mut self, session: &str, errand: Option<&str>) {
        let Some(exchange) = self.exchange_mut(session, errand) else {
            return;
        };
        if std::mem::replace(&mut exchange.is_save_due, true) {
            return;
        }
        let (session, errand) = (session.to_owned(), errand.map(str::to_owned));
        after(SAVE_INTERVAL, move || {
            with(|state| {
                if let Some(exchange) = state.exchange_mut(&session, errand.as_deref()) {
                    exchange.is_save_due = false;
                    state.save_talk(&session, errand.as_deref());
                }
            });
        });
    }

    fn reported(&mut self, session: &str, serial: u64, report: Report) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let Some(agent) = live
            .exchange
            .agent
            .as_mut()
            .filter(|agent| agent.serial == serial)
        else {
            return;
        };
        match agent.hear(report) {
            Heard::Events(events) => {
                for event in events {
                    self.happened(session, event);
                }
            }
            // That is how it answered the stop.
            Heard::Gone(_) if live.is_stopping() => self.stop_ended(session),
            Heard::Gone(reason) => self.lose_agent(session, Notice::failed(reason)),
            Heard::Unstarted(text) => self.lose_agent(session, Notice::Unprepared { text }),
        }
    }

    fn lose_agent(&mut self, session: &str, notice: Notice) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.take_up();
        live.exchange.end_agent();
        if live.own_activity() != Activity::Idle {
            self.end_turn(session, Some(notice), Some(Outcome::Failed));
        }
    }

    fn broke(&mut self, session: &str, trouble: &Trouble) {
        if let Some(live) = self.lives.get_mut(session)
            && let Some(running) = &live.exchange.agent
            && running.is_as_before(trouble)
            && let Some(left) = live.left.take()
            && let Some(entry) = self.workspace.session_mut(session)
        {
            entry.last.get_or_insert(left);
        }
        let Some(agent) = self.agent_of(session) else {
            return;
        };
        let notice = if *trouble == Trouble::NoConversation {
            self.lose_talk(session);
            Notice::Lost
        } else {
            Notice::Failed {
                text: explain(agent, trouble),
                needs_setup: matches!(
                    trouble,
                    Trouble::Missing | Trouble::TooOld { .. } | Trouble::SignedOut
                ),
                at_limit: false,
                resets_at: None,
            }
        };
        if let Notice::Failed {
            needs_setup: true, ..
        } = notice
            && let Some(id) = self.workspace.session(session).map(|e| e.agent.clone())
        {
            self.check_agent(&id);
        }
        if let Some(live) = self.lives.get_mut(session)
            && live.own_activity() == Activity::Idle
        {
            live.exchange.timeline.push(Item::Notice(notice.clone()));
            self.save_items(session);
        }
        self.lose_agent(session, notice);
    }

    /// The agent's title takes the place of the first message's, and of no other.
    fn titled(&mut self, session: &str, title: &str) {
        let title = title_of(&visible(title));
        let (Some(live), Some(entry)) =
            (self.lives.get(session), self.workspace.session_mut(session))
        else {
            return;
        };
        let first = live
            .exchange
            .timeline
            .items()
            .iter()
            .find_map(|item| match item {
                Item::User {
                    text, attachments, ..
                } => Some(title_for(text, attachments)),
                _ => None,
            });
        if !title.is_empty() && first.as_ref() == Some(&entry.title) {
            entry.title = title;
            self.save_workspace();
        }
    }

    fn happened(&mut self, session: &str, event: Event) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let event = match live.exchange.take(event) {
            Taken::Quietly => return self.save_talk_soon(session, None),
            Taken::Tool(done) => {
                self.save_talk_soon(session, None);
                return self.tool_ended(session, None, done.as_ref());
            }
            Taken::Waits(alert) => return self.call_user(session, alert),
            Taken::Not(event) => event,
        };
        match event {
            Event::Ready { conversation } => {
                if let Some(session) = self.workspace.session_mut(session) {
                    session.talk_began(conversation);
                }
                self.save_workspace();
            }
            Event::Commands(commands) => {
                if let Some(key) = self.commands_key(session) {
                    self.commands.insert(key, commands);
                }
            }
            Event::Models(models) => {
                if let Some(entry) = self.workspace.session(session) {
                    let agent = entry.agent.clone();
                    self.change_offers(agent, |offers| offers.models = models);
                }
            }
            Event::Efforts(efforts) => {
                if let Some(entry) = self.workspace.session(session) {
                    let (agent, model) = (entry.agent.clone(), entry.model.clone());
                    self.change_offers(agent, |offers| {
                        offers.set_efforts(model.as_deref(), efforts);
                    });
                }
            }
            Event::Using(model) => live.using = Some(model),
            Event::Spent(spent) => live.spent.add(spent),
            Event::Usage(usage) => self.learn_usage(session, usage),
            Event::Titled(title) => self.titled(session, &title),
            Event::Broken(trouble) => self.broke(session, &trouble),
            Event::TurnStarted => {
                live.working_since.get_or_insert_with(now);
                self.reports_arrived(session);
                if let Some(entry) = self.workspace.session_mut(session) {
                    entry.unarchive();
                }
                self.turn_begins(session);
            }
            Event::Called(Call { id, wanted }) => match wanted {
                Wanted::Remember(memo) => self.remember(session, None, id, &memo),
                Wanted::AskBot { bot, request } => self.ask_bot(session, id, &bot, request),
                Wanted::WaitForBot => self.wait_for_bot(session, id),
                wanted @ (Wanted::StartWorker { .. }
                | Wanted::TellWorker { .. }
                | Wanted::StopWorker { .. }) => self.wants_worker(session, id, wanted),
            },
            Event::Withdrawn { id } => self.withdraw_errand_call(session, &id),
            Event::TurnEnded { how, last } => {
                let left = live.left.take();
                if let Some(entry) = self.workspace.session_mut(session) {
                    match last {
                        Last::At(id) => entry.last = Some(id),
                        Last::Unknown => entry.last = None,
                        Last::AsBefore => entry.last = entry.last.take().or(left),
                    }
                }
                self.turn_ended(session, how);
            }
            Event::Settled => {
                if self
                    .lives
                    .get(session)
                    .is_some_and(|live| live.ended.is_some())
                {
                    self.settle_request(session);
                }
            }
            // Taken already.
            Event::Context(_)
            | Event::Compacted
            | Event::Retries(_)
            | Event::NoWorkers(_)
            | Event::Text(_)
            | Event::TextEnd
            | Event::ToolStarted { .. }
            | Event::ToolFinished { .. }
            | Event::ApprovalRequested(_)
            | Event::Asked(_) => {}
        }
    }

    fn tool_ended(&mut self, session: &str, errand: Option<&str>, done: Option<&Done>) {
        if let Some(done) = done {
            self.screens.tool_done(session, errand, done);
            let of = whose(session, errand);
            let kept = self.store.add_detail(of, &done.tool, &done.detail);
            report_error("keep what a tool did", kept);
        }
        self.read_branches();
        self.read_changes_of(session);
    }

    fn turn_ended(&mut self, session: &str, how: TurnEnd) {
        let (notice, outcome) = match how {
            TurnEnd::Done => (None, Some(Outcome::Done)),
            TurnEnd::Interrupted => (Some(Notice::Interrupted), None),
            TurnEnd::Failed(text) => (Some(Notice::failed(text)), Some(Outcome::Failed)),
            TurnEnd::Limited { resets_at, text } => {
                return self.reached_limit(session, resets_at, text);
            }
        };
        self.end_turn(session, notice, outcome);
    }

    /// It may be that none begins, and the conversation stays where it is.
    fn turn_asked(&mut self, session: &str) {
        let last = self.workspace.session(session).and_then(|e| e.last.clone());
        if let Some(live) = self.lives.get_mut(session) {
            live.left = last;
        }
        self.turn_begins(session);
    }

    /// Where the conversation is cut is not certain until the turn ends, also after a crash.
    fn turn_begins(&mut self, session: &str) {
        let entry = self.workspace.session_mut(session);
        let took = entry.is_some_and(|entry| entry.last.take().is_some());
        if took || !self.is_work_noted(session) {
            self.save_workspace();
        }
    }

    /// Ends the turn, if one runs. `outcome` is what the session's row says until the user looks.
    fn end_turn(&mut self, session: &str, notice: Option<Notice>, outcome: Option<Outcome>) {
        if notice == Some(Notice::Interrupted) {
            self.stop_bot(session);
        }
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let onward = live.exchange.onward();
        if onward != Onward::Subagents {
            live.exchange.settle();
        }
        live.stopping = None;
        live.waiting.clear();
        live.resumes_worker = false;
        live.asked = None;
        live.left = None;
        let Some(since) = live.working_since.take() else {
            return;
        };
        let seconds = u64::try_from(now() - since).unwrap_or_default();
        let index = live.exchange.timeline.end_turn(seconds, notice);
        live.began.get_or_insert(since);
        live.ended = Some(Ended {
            turn: index,
            at: now(),
            outcome,
        });
        if onward != Onward::Nothing {
            live.exchange.timeline.go_on(index);
        }
        if outcome != Some(Outcome::Done) {
            live.spent.add(None);
            live.request.halt();
        }
        self.end_errands_of_turn(session, outcome);
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.updated_at = now();
        }
        self.settle_request(session);
        self.read_branches();
        self.read_changes_of(session);
        self.read_bots();
        self.read_publish(session);
        self.look_back(session);
        self.look_at_usage(usage::RECENT);
        self.save_items(session);
        self.save_workspace();
    }

    /// Finds out what the request whose last turn ended at `turn` changed, and goes on after that.
    fn capture(&mut self, session: &str, turn: usize, before: String) {
        let (Some(folder), Some(live)) = (self.folder(session), self.lives.get(session)) else {
            return;
        };
        let epoch = live.epoch;
        let owner = session.to_owned();
        work::capture(owner.clone(), folder, before, move |changes| {
            with(|state| {
                if let Some(live) = state.lives.get_mut(&owner)
                    && let Some(changes) = changes
                    && live.epoch == epoch
                {
                    live.exchange.timeline.set_changes(turn, changes);
                    state.save_items(&owner);
                    state.screens.mark_changes(&owner);
                }
                // Not before: the next turn's changes would count as this one's.
                state.go_on(&owner);
            });
            refresh_soon();
        });
    }

    fn read_branches(&mut self) {
        let projects = self.workspace.projects.iter().map(|project| &*project.path);
        let sessions = self
            .workspace
            .sessions
            .iter()
            .filter_map(|session| self.workspace.folder_of(session));
        let folders: HashSet<&Path> = projects.chain(sessions).collect();
        self.branches = folders
            .into_iter()
            .filter_map(|folder| Some((folder.to_path_buf(), git::branch(folder)?)))
            .collect();
        let missing = (self.workspace.projects.iter()).filter(|project| !project.path.is_dir());
        self.missing = missing.map(|project| project.id.clone()).collect();
    }

    /// Shows on each screen the changes of the session that is selected there now, and how far they
    /// have come.
    fn follow_selection(&mut self) {
        self.follow_project();
        for at in self.screens.ids() {
            self.follow_selection_at(at);
        }
    }

    fn follow_selection_at(&mut self, at: ScreenId) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let differs =
            screen.panel == Some(SidePanel::Changes) && screen.changes.session != screen.selected;
        if screen.publish_of != screen.selected {
            let before = std::mem::replace(&mut screen.publish_of, screen.selected.clone());
            if let Some(before) = before {
                screen.visit_mut(&before).branches = None;
            }
            if let Some(selected) = screen.selected.clone() {
                self.read_latest_main(&selected);
                self.read_publish(&selected);
            }
        }
        if differs {
            self.read_changes(at);
        }
    }

    fn read_all_changes(&mut self) {
        for at in self.screens.ids() {
            self.read_changes(at);
        }
    }

    /// Where the session is selected.
    fn read_changes_of(&mut self, session: &str) {
        for at in self.screens.showing(session) {
            self.read_changes(at);
        }
    }

    /// Reads what the changes panel of the screen shows, if it is open. One reading runs at a time;
    /// what changes meanwhile is read after it.
    fn read_changes(&mut self, at: ScreenId) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        if screen.panel != Some(SidePanel::Changes) {
            // What it had is old when it opens again.
            screen.changes.clear(None, ChangesState::Loading);
            return;
        }
        let Some(session) = screen.selected.clone() else {
            screen.changes.clear(None, ChangesState::NoSession);
            screen.changes_differ = true;
            return;
        };
        let turn = screen.changes.turn_in(&session);
        let has_turn = turn.is_some_and(|turn| self.turn_trees(&session, turn).is_some());
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        if !has_turn {
            screen.changes.leave_turn();
        }
        if screen.changes.session.as_ref() != Some(&session) {
            let loading = ChangesState::Loading;
            screen.changes.clear(Some(session.clone()), loading);
            screen.changes_differ = true;
        }
        if screen.changes.reading.is_some() {
            screen.changes.stale = true;
            return;
        }
        let scope = screen.changes.scope.clone();
        let has_no_folder = self.is_cleared(&session);
        let is_cleared = has_no_folder && !matches!(scope, ChangesScope::Turn { .. });
        let found = self.compare(&session, &scope);
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        if is_cleared {
            screen.changes.clear(Some(session), ChangesState::Cleared);
            screen.changes_differ = true;
            return;
        }
        let Some((folder, compare)) = found else {
            screen.changes.clear(Some(session), ChangesState::Loading);
            return;
        };
        // Without its worktree the session has no folder to compare with.
        let begun = if has_no_folder {
            Vec::new()
        } else {
            self.drafts.begun(&session)
        };
        let read = (session, scope);
        screen.changes.reading = Some(read.clone());
        screen.changes.stale = false;
        crate::changes::read(folder, compare, begun, move |loaded| {
            with(|state| state.changes_read(at, &read, loaded));
            refresh_soon();
        });
    }

    fn turn_trees(&self, session: &str, turn: u32) -> Option<(String, String)> {
        let changes = self
            .lives
            .get(session)?
            .exchange
            .timeline
            .changes(usize::try_from(turn).ok()?)?;
        Some((changes.before.clone(), changes.after.clone()))
    }

    fn compare(&self, session: &str, scope: &ChangesScope) -> Option<(PathBuf, Compare)> {
        let entry = self.workspace.session(session)?;
        let compare = match scope {
            ChangesScope::Uncommitted => Compare::Uncommitted(self.known(session)),
            ChangesScope::Branch => Compare::Branch(self.known(session)),
            ChangesScope::Turn { id } => {
                let (before, after) = self.turn_trees(session, *id)?;
                Compare::Turn { before, after }
            }
        };
        // Git keeps what a turn changed without the worktree too.
        let folder = match entry.place {
            Place::Cleared(_) => &self.workspace.project(&entry.project)?.path,
            _ => self.workspace.folder_of(entry)?,
        };
        Some((folder.to_path_buf(), compare))
    }

    fn changes_read(&mut self, at: ScreenId, read: &(String, ChangesScope), loaded: Loaded) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let changes = &mut screen.changes;
        changes.reading = None;
        if changes.session.as_ref() == Some(&read.0) && changes.scope == read.1 {
            changes.loaded = loaded;
            screen.changes_differ = true;
        } else {
            changes.stale = true;
        }
        if screen.changes.stale {
            self.read_changes(at);
        }
    }

    fn sidebar(&self, screen: &Screen) -> SidebarEntries {
        let source = snapshot::sidebar::Source {
            workspace: &self.workspace,
            lives: &self.lives,
            branches: &self.branches,
            bots: &self.bots,
        };
        let mut sidebar = source.sidebar(screen, &self.entries(screen));
        for SessionEntry { item: row, .. } in &mut sidebar.sessions {
            row.operation = self.operation_mark(&row.id);
            row.archive_stops = self.archive_stops(&row.id);
            row.can_delete = self.can_delete(&row.id);
        }
        for item in &mut sidebar.projects {
            let group = looking::Group::Project(item.id.clone());
            item.icon = self.icons.of(&item.id);
            item.checks_worktrees = self.looking.is_told(&group);
            item.can_remove = self.can_remove(&item.id);
            item.is_missing = self.can_choose_folder(screen.id, &item.id);
        }
        sidebar.place = screen.place.clone();
        sidebar.schedule_trouble = self.has_schedule_trouble();
        sidebar.bot_agents = self.bot_agents();
        sidebar.schedules = self.schedule_list(screen);
        sidebar.schedule_sheet = self.schedule_sheet(screen);
        sidebar.schedule_history = self.schedule_history(screen);
        if !screen.has_sheets_at_chat() {
            sidebar.commands = self.commands_shown(screen);
        }
        sidebar
    }

    fn chat(&self, screen: &Screen) -> ChatSnapshot {
        let mut chat = snapshot::chat(
            &self.workspace,
            screen,
            &self.lives,
            &self.branches,
            &self.bots,
            &self.agents,
            &self.watching,
        );
        chat.unsaved = self.saving.problem();
        if let Some(session) = &mut chat.session {
            session.icon = self.icons.of(&session.project_id);
            (session.operations, session.cannot_run) = self.operation_items(&session.id);
            session.publish = self.publish_item(&session.id);
            session.stops = self.stops(&session.id);
            if session.can_choose_place {
                let project = self.workspace.project(&session.project_id);
                let main = project.and_then(|project| self.latest_mains.get(&project.path));
                session.latest_main = main.map(|main| snapshot::shown(main));
                session.starts_at = self.start_name(&session.id);
                chat.branches = self.branch_list(screen, &session.id);
                chat.pick = self.start_pick(screen, &session.id);
            }
            session.archive_stops = self.archive_stops(&session.id);
            session.usage = self.usage_item(&session.id);
            let live = self.lives.get(&session.id);
            session.context = live
                .and_then(|live| live.exchange.context)
                .and_then(context::item);
            session.limit = self.limit_item(&session.id);
            if let Some(entry) = self.workspace.session(&session.id) {
                chat.queue_state = snapshot::queue_state(entry.queue_state(now()));
            }
            if self.can_continue(&session.id) {
                let last = chat.rows.iter_mut().rev();
                let cut = last.filter_map(|row| match row {
                    ChatRow::Interrupted { can_continue, .. } => Some(can_continue),
                    _ => None,
                });
                cut.take(1).for_each(|can_continue| *can_continue = true);
            }
            let errands = chat.rows.iter_mut().filter_map(|row| match row {
                ChatRow::Errand { errand, .. } => Some(errand),
                _ => None,
            });
            self.complete_errands(&session.id, errands);
            if self.can_choose_folder(screen.id, &session.project_id) {
                moved::offer_folder(&session.project_id, &mut chat.rows);
            }
            if let Some(live) = self.lives.get(&session.id) {
                chat.coming = bring::coming_items(live, screen.id);
                chat.held = bring::held_items(live);
            }
            chat.takes_message = self.takes_message(&session.id);
            chat.is_recalled = self.recalled(&session.id).is_some();
            chat.can_send_queued = self.can_send_queued(&session.id);
            chat.stop = self.stop_item(&session.id);
            if let Some(redo) = &mut chat.redo {
                redo.can_do = self.can_redo(&session.id);
            }
            let waits = live.and_then(|live| live.preparing.as_ref());
            if waits.is_some_and(|preparing| preparing.waits) {
                let process = self
                    .writer_at(&session.id)
                    .and_then(|writer| writer.process);
                chat.progress = SessionProgress::Written { process };
            }
            if let Some(since) = self.removing_since(&session.id) {
                chat.progress = SessionProgress::Removing;
                chat.working_since = Some(snapshot::seconds(since));
            }
        }
        if screen.has_sheets_at_chat() {
            chat.commands = self.commands_shown(screen);
        }
        chat.departure = self.departure_item(screen);
        let quotes = screen
            .selected
            .as_deref()
            .and_then(|it| self.quotes_shown(it));
        chat.quotes = quotes.map_or_else(Vec::new, |all| {
            all.iter().map(snapshot::quote_item).collect()
        });
        let drafts = screen.selected.as_deref();
        if let Some(drafts) = drafts.and_then(|session| self.drafts.get(session)) {
            chat.attachments = drafts
                .attachments()
                .iter()
                .map(snapshot::attachment)
                .collect();
            chat.missing = drafts.missing.iter().map(bring::missing_item).collect();
        }
        chat
    }

    fn changes(&self, screen: &Screen) -> ChangesSnapshot {
        let outdated = self.drafts.outdated(&screen.changes);
        snapshot::changes(&self.workspace, &self.lives, &screen.changes, outdated)
    }

    fn settings(&self, screen: &Screen) -> SettingsSnapshot {
        snapshot::settings(&self.agents, &self.github, screen.guides.as_ref())
    }
}

fn whose<'a>(session: &'a str, errand: Option<&'a str>) -> Whose<'a> {
    match errand {
        Some(id) => Whose::Errand { session, id },
        None => Whose::Session(session),
    }
}

fn place(in_folder: bool) -> Place {
    if in_folder {
        Place::Folder
    } else {
        Place::NewWorktree
    }
}

/// What a session is called after its first message.
fn title_for(text: &str, attachments: &[Attachment]) -> String {
    title_of(match attachments.first() {
        Some(file) if text.is_empty() => &file.name,
        _ => text,
    })
}

/// The answers, and what they are in words, if there is one that fits for each question.
fn worded(questions: &[Question], answers: &[QuestionAnswer]) -> Option<(Vec<Reply>, Vec<String>)> {
    if questions.len() != answers.len() {
        return None;
    }
    questions
        .iter()
        .zip(answers)
        .map(|(question, answer)| {
            let taken: Vec<usize> = answer
                .choices
                .iter()
                .filter_map(|index| usize::try_from(*index).ok())
                .collect();
            let own = answer.own.clone();
            let reply = Reply { taken, own };
            let words = question.answer(&reply)?;
            Some((reply, words))
        })
        .collect()
}

/// Removes the copy of an attachment that is not sent.
fn discard(file: Attachment) {
    if file.is_image {
        report_error("remove an image", std::fs::remove_file(file.path));
    }
}
