// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The app's state and what happens to it: actions from the screens and menus, and reports from
//! the agents' processes. Everything runs on the main thread.
//!
//! State is borrowed only inside [`with`]; nothing in there opens a nested event loop or calls
//! into Swift (snapshots are queued).

pub(crate) mod agents;
pub(crate) mod attention;
pub(crate) mod bots;
mod clearing;
pub(crate) mod delegation;
pub(crate) mod errand;
pub(crate) mod limit;
pub(crate) mod lost;
mod mention;
pub(crate) mod operation;
mod removal;
pub(crate) mod rewind;
pub(crate) mod schedule;
pub(crate) mod screen;
mod usage;
pub(crate) mod watch;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplication, NSModalResponseOK, NSOpenPanel, NSView, NSWorkspace};
use objc2_foundation::{NSArray, NSString, NSURL};
use redshift_agent::{
    Agent, Answer, Call, Command, Edits, Event, Image, Launch, Onward, Question, Reply, Role,
    Trouble, TurnEnd, Wanted,
};
use redshift_core::agent::AgentId;
use redshift_core::bot::Soul;
use redshift_core::delegation::{Next, Request};
use redshift_core::errand::{Said, State as ErrandState};
use redshift_core::git;
use redshift_core::id::new_id;
use redshift_core::limit::Limit;
use redshift_core::queue::Queued;
use redshift_core::rewind::{Halfway, Origin, Rewind};
use redshift_core::spent::Tally;
use redshift_core::store::{Store, Whose};
use redshift_core::text::visible;
use redshift_core::timeline::{Attachment, Item, Notice};
use redshift_core::watch::Turn;
use redshift_core::workspace::{
    Activity, Comment, Look, Mode, Outcome, Place, Project, Session, Side, Tint, Worker, Workspace,
    Worktree, message_with, title_of,
};
use redshift_git::{Destination, Known};

use self::agents::Agents;
use self::bots::Bots;
use self::delegation::{Ended, delegation_of};
use self::errand::Errands;
use self::mention::Then;
use self::operation::Operations;
use self::removal::Removal;
use self::rewind::{Redo, sent_files};
use self::schedule::Scheduling;
use self::screen::{Screen, ScreenId, Screens};
use self::usage::Allowances;
use self::watch::Watching;
use crate::agent::{Heard, Prompt, Running, explain};
use crate::attach::{self, Attached, MAX_ATTACHMENTS, Source};
use crate::bots::{Home, read_all};
use crate::changes::{Compare, Loaded};
use crate::cocoa::{after, on_main, tell};
use crate::exchange::{Done, Exchange, Taken};
use crate::leftovers;
use crate::operation::Run;
use crate::process::{Report, tail_of};
use crate::publish::{self, Publish, Reading, Step};
use crate::snapshot::{self, Branches};
use crate::swift_ui::contract::{
    ChangesScope, ChangesSnapshot, ChangesState, ChatRow, ChatSnapshot, Completing, Decision,
    ErrandsSnapshot, LineSide, QuestionAnswer, SessionProgress, SettingsSnapshot, SidePanel,
    SidebarPlace, SidebarSnapshot, SnoozeUntil,
};
use crate::swift_ui::{
    Action, SwiftView, make_changes_view, make_chat_view, make_errands_view, make_output_view,
    make_settings_view, make_sidebar_view,
};
use crate::work::{self, Preparation, Prepared, Preparing};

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
    /// Goes on before the agent hears the first message of a turn.
    preparing: Option<Preparing>,
    /// A worker goes on once that is done, rather than the agent.
    resumes_worker: bool,
    /// Messages for the agent once that is done.
    waiting: Vec<Message>,
    /// Messages of a turn that ended before the agent heard them; they go with the next one.
    unheard: Vec<Message>,
    /// The position of the first thing that the agent was told in the turn.
    said_from: usize,
    /// Go with the next message.
    pub(crate) attachments: Vec<Attachment>,
    /// Times that files are being read to attach.
    attaching: usize,
    /// Said by the user while files were being read; sent with them.
    held: Vec<(Said, When)>,
    /// The tree of the session's folder before the request.
    before: Option<String>,
    pub(crate) publish: Publish,
    /// The turn that runs was begun by the watch.
    watch_turn: Option<Turn>,
    /// What such a turn left is being looked at.
    judges: bool,
    /// Counts what changes the session, to tell whether something read is still so.
    stirs: u64,
    /// Counts how often the conversation was cut, as positions in it then mean something else.
    epoch: u64,
    /// The message that begins the turn, and what it comes after, until the folder is ready.
    asked: Option<(usize, Origin)>,
    /// What the user prepares: to start over from a message, or to undo that.
    pub(crate) redo: Option<Redo>,
    /// Undoes the last time the session started over.
    pub(crate) rewind: Option<Rewind>,
    /// A pull request was created that could be watched.
    pub(crate) offers_watch: Option<u32>,
    /// What is different in the worktree that was made again.
    pub(crate) note: Option<String>,
    /// The model that the agent says it works with.
    using: Option<String>,
    /// What bots do for the agent.
    pub(crate) errands: Errands,
}

/// When the agent hears a message.
#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    Now,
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
    workspace: Workspace,
    /// Sessions opened or worked in since launch.
    lives: HashMap<String, Live>,
    branches: Branches,
    /// The commands of an agent in a project; empty while they are asked for.
    commands: HashMap<(AgentId, PathBuf), Vec<Command>>,
    agents: Agents,
    next_serial: u64,
    bots: Bots,
    /// Sessions with a notification that macOS may still show.
    notified: HashSet<String>,
    /// The end of the next snooze is being waited for.
    awaits_snooze: bool,
    watching: Watching,
    allowances: Allowances,
    /// Counts the waits for a limit or an allowance; the last one counts.
    clock: u64,
    operations: Operations,
    removals: Vec<Removal>,
    clearing: Option<clearing::Clearing>,
    /// When worktrees were last looked for that can be deleted, in seconds since 1970.
    cleared_at: Option<i64>,
    scheduling: Scheduling,
    screens: Screens,
}

/// The parts of a screen, and what they show.
struct Views {
    sidebar: SwiftView,
    chat: SwiftView,
    changes: SwiftView,
    output: SwiftView,
    errands: SwiftView,
    sent_sidebar: SidebarSnapshot,
    /// With all rows, as the next one.
    sent_chat: ChatSnapshot,
    sent_errands: ErrandsSnapshot,
}

/// The settings, once they were opened.
struct SettingsView {
    view: SwiftView,
    sent: SettingsSnapshot,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static REFRESH_WAITS: Cell<bool> = const { Cell::new(false) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|state| state.as_mut().map(f))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|time| i64::try_from(time.as_secs()).ok())
        .unwrap_or_default()
}

fn report_error<T>(what: &str, result: std::io::Result<T>) -> Option<T> {
    result
        .inspect_err(|error| eprintln!("redshift: could not {what}: {error}"))
        .ok()
}

/// Loads what was saved.
pub(crate) fn load() {
    let store = crate::profile::store();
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
                Err(problem) => tell_later(tr!("bots-first-failed-title"), problem.text()),
            }
        }
        workspace
    });
    for session in &mut workspace.sessions {
        let rewind = store.load_rewind(&session.id);
        if let Err(error) = &rewind {
            eprintln!("redshift: could not read an undo: {error}");
        }
        if let Some(halfway) = Halfway::found(&rewind) {
            session.stop_halfway(halfway);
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
    let scheduling = Scheduling::load(&store, &mut workspace);
    let bots = Bots::new(read_all(&home));
    let mut state = State::new(store, workspace, agents, bots, scheduling);
    state.end_snoozes();
    state.open_selected();
    state.read_branches();
    state.read_bots();
    state.check_agents();
    state.await_times();
    STATE.set(Some(state));
    watch_pull();
    watch::start();
    schedule::start();
    schedule::tell_if_lost();
    clearing::start();
}

/// Keeps looking at the pull requests of the selected sessions while they are open and the app is in front.
fn watch_pull() {
    after(PULL_INTERVAL, || {
        if app_is_active() {
            with(|state| {
                for selected in state.screens.all_selected() {
                    if state.pull_of(&selected).is_some_and(publish::Pull::is_open) {
                        state.read_publish(&selected);
                    }
                }
            });
        }
        watch_pull();
    });
}

/// The bots of a new installation.
fn first_bots() -> Vec<(Soul, Look)> {
    let bot = |name: String, symbol: &str, tint: Tint, instructions: &str| {
        let soul = Soul {
            name: Some(name),
            body: instructions.to_owned(),
        };
        let look = Look {
            symbol: symbol.to_owned(),
            tint,
        };
        (soul, look)
    };
    vec![
        bot(
            tr!("bots-reviewer"),
            "eyeglasses",
            Tint::Green,
            "You review code changes. Look for bugs, missing tests and unclear code in the \
             uncommitted changes or the branch you are asked about. Report problems in order of \
             severity with file and line. Do not change files unless asked.",
        ),
        bot(
            tr!("bots-on-call"),
            "light.beacon.max",
            Tint::Orange,
            "You investigate failures. Reproduce the problem, find its cause from logs, tests and \
             recent commits, and explain it before proposing the smallest fix.",
        ),
        bot(
            tr!("bots-cleanup"),
            "sparkles",
            Tint::Yellow,
            "You tidy code without changing what it does: dead code, duplication, unclear names, \
             outdated comments. Work in small steps and run the tests after each.",
        ),
    ]
}

/// The views of the window's columns, from the left.
pub(crate) struct Columns {
    pub(crate) sidebar: Retained<NSView>,
    pub(crate) chat: Retained<NSView>,
    /// Those that share the last one.
    pub(crate) beside: Vec<(SidePanel, Retained<NSView>)>,
}

/// Makes the screens; the caller puts them into the window.
pub(crate) fn make_screens() -> Option<Columns> {
    with(|state| {
        let screen = state.screens.get(ScreenId::WINDOW)?;
        let sent_sidebar = state.sidebar(screen);
        let sent_chat = state.chat(screen);
        let sidebar = make_sidebar_view(&sent_sidebar, perform)?;
        let chat = make_chat_view(&sent_chat, perform)?;
        let changes = make_changes_view(&state.changes(screen), perform)?;
        let output = make_output_view(&state.first_output(screen), perform)?;
        let sent_errands = state.errands_shown(screen);
        let errands = make_errands_view(&sent_errands, perform)?;
        let views = Columns {
            sidebar: sidebar.view.clone(),
            chat: chat.view.clone(),
            beside: vec![
                (SidePanel::Changes, changes.view.clone()),
                (SidePanel::Output, output.view.clone()),
                (SidePanel::Errand, errands.view.clone()),
            ],
        };
        state.screens.get_mut(ScreenId::WINDOW)?.views = Some(Views {
            sidebar,
            chat,
            changes,
            output,
            errands,
            sent_sidebar,
            sent_chat,
            sent_errands,
        });
        Some(views)
    })
    .flatten()
}

/// Makes the content of the settings window.
pub(crate) fn make_settings() -> Option<Retained<NSView>> {
    with(|state| {
        let screen = state.screens.get_mut(ScreenId::WINDOW)?;
        let sent = snapshot::settings(&state.agents, screen.guides.as_ref());
        let view = make_settings_view(&sent, perform)?;
        let content = view.view.clone();
        screen.settings = Some(SettingsView { view, sent });
        Some(content)
    })
    .flatten()
}

/// The window can be seen again, or an alert over it closed.
pub(crate) fn window_came_forward() {
    // Not within what brought it forward, which may hold the state.
    after(0.0, || {
        with(State::settle_selected);
        refresh_soon();
    });
}

/// The user came back to the app.
pub(crate) fn activated() {
    with(|state| {
        state.end_snoozes();
        state.settle_selected();
        state.read_branches();
        state.read_all_changes();
        state.read_bots();
        state.check_agents_to_set_up();
        state.look_at_usage(usage::STALE);
        state.look_at_schedules();
        for screen in state.screens.iter_mut() {
            screen.publish_of.clone_from(&screen.selected);
        }
        for selected in state.screens.all_selected() {
            state.read_publish(&selected);
        }
        state.refresh();
    });
}

pub(crate) fn set_sidebar_shown(shown: bool) {
    with(|state| {
        if let Some(screen) = state.screens.get_mut(ScreenId::WINDOW) {
            screen.sidebar_shown = shown;
        }
        state.refresh();
    });
}

pub(crate) fn shows_schedules() -> bool {
    with(|state| {
        let screen = state.screens.get(ScreenId::WINDOW);
        screen.is_some_and(|screen| screen.place == SidebarPlace::Schedules)
    })
    .unwrap_or_default()
}

pub(crate) fn set_panel(panel: Option<SidePanel>) {
    with(|state| {
        if let Some(screen) = state.screens.get_mut(ScreenId::WINDOW) {
            screen.panel = panel;
            // The output is sent as if the screen had none.
            screen.sent_output = None;
        }
        state.read_changes(ScreenId::WINDOW);
        state.refresh();
    });
}

/// How many sessions an agent works in.
pub(crate) fn working_count() -> usize {
    with(|state| {
        state
            .lives
            .values()
            .filter(|live| live.activity() != Activity::Idle)
            .count()
    })
    .unwrap_or_default()
}

/// Ends the operations and the agents, and saves everything.
pub(crate) fn shut_down() {
    let runs: Vec<Run> = with(|state| {
        let runs = state.operations.all().filter(|run| run.is_active());
        runs.cloned().collect()
    })
    .unwrap_or_default();
    runs.iter().for_each(Run::stop);
    // Those that do not end stay on record for the next launch.
    for run in &runs {
        run.wait();
    }
    leftovers::close();
    crate::rewind::settle();
    crate::check::end_all();
    with(|state| {
        state.interrupt_runs();
        let ids: Vec<String> = state.lives.keys().cloned().collect();
        for id in ids {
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
            state.end_turn(&id, Some(Notice::Interrupted), None);
            if let Some(live) = state.lives.get_mut(&id) {
                live.preparing = None;
            }
        }
        state.withdraw_notifications();
        state.save();
    });
    crate::profile::discard_temporary();
}

pub(crate) fn selected_session() -> Option<String> {
    with(|state| Some(state.screens.selected(ScreenId::WINDOW)?.to_owned())).flatten()
}

pub(crate) fn has_projects() -> bool {
    with(|state| !state.workspace.projects.is_empty()).unwrap_or_default()
}

pub(crate) fn is_working(session: &str) -> bool {
    with(|state| {
        state
            .lives
            .get(session)
            .is_some_and(|live| live.activity() != Activity::Idle)
    })
    .unwrap_or_default()
}

/// Whether the session's queue waits for the user to go on.
pub(crate) fn has_queue_on_hold(session: &str) -> bool {
    with(|state| {
        let session = state.workspace.session(session);
        session.is_some_and(Session::is_queue_on_hold)
    })
    .unwrap_or_default()
}

pub(crate) fn can_take(session: &str, step: Step) -> bool {
    with(|state| {
        let has_folder = state
            .workspace
            .session(session)
            .is_some_and(|entry| !matches!(entry.place, Place::NewWorktree | Place::Cleared(_)));
        state.lives.get(session).is_some_and(|live| {
            has_folder
                && live
                    .publish
                    .can_take(step, live.activity() == Activity::Idle)
        })
    })
    .unwrap_or_default()
}

/// Whether a session other than the selected one waits for the user.
pub(crate) fn others_wait() -> bool {
    with(|state| state.next_waiting(ScreenId::WINDOW).is_some()).unwrap_or_default()
}

/// Runs an action from the window or a menu.
pub(crate) fn perform(action: Action) {
    let at = ScreenId::WINDOW;
    match action {
        action @ (Action::RunOperation { .. }
        | Action::RunAgain { .. }
        | Action::OpenAddress { .. }
        | Action::ToggleOutput) => operation::perform(at, action),
        Action::AddProject => {
            if let Some(folder) = choose_folder() {
                with(|state| {
                    let project = state.workspace.add_project(&folder);
                    state.new_session(at, Some(&project), None, Place::NewWorktree);
                });
            }
        }
        Action::ChooseFiles { session } => {
            let paths = choose_files();
            with(|state| state.perform(at, Action::Attach { session, paths }));
        }
        Action::RemoveProject { project } => removal::remove_project(&project),
        Action::DeleteSession { session } => removal::delete_session(&session),
        Action::Snooze {
            session,
            until: SnoozeUntil::Choose,
        } => attention::snooze_until_chosen(&session),
        action @ (Action::ShowPlace { .. }
        | Action::ShowSchedules { .. }
        | Action::EditSchedule { .. }
        | Action::DeleteSchedule { .. }
        | Action::TidySchedule { .. }
        | Action::ReviewScheduledBot { .. }) => {
            schedule::perform(at, action);
        }
        Action::DeleteBot { project, bot } => bots::delete(project.as_deref(), &bot),
        Action::RevealBot { project, bot } => bots::reveal(project.as_deref(), &bot),
        Action::RevealProject { project } => {
            let path = with(|state| Some(state.workspace.project(&project)?.path.clone()));
            if let Some(path) = path.flatten() {
                let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
                NSWorkspace::sharedWorkspace()
                    .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
            }
        }
        Action::OpenPull { session } => {
            let url = with(|state| {
                let live = state.lives.get(&session)?;
                Some(live.publish.pull.as_ref()?.url.clone())
            });
            if let Some(url) = url
                .flatten()
                .and_then(|url| NSURL::URLWithString(&NSString::from_str(&url)))
            {
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
        }
        Action::OpenRemark { session, remark } => watch::open_remark(&session, &remark),
        Action::ToggleSidebar => crate::app::toggle_sidebar(),
        Action::OpenSettings { agent } => {
            with(|state| {
                if let Some(screen) = state.screens.get_mut(at) {
                    screen.guides = agent.map(AgentId::from);
                }
                state.check_agents();
            });
            crate::app::show_settings();
        }
        Action::ToggleChanges => crate::app::toggle_changes(),
        action @ Action::ShowErrand { .. } => {
            with(|state| state.perform_errand(at, action));
            crate::app::show_errand();
        }
        Action::CloseErrand => crate::app::close_errand(),
        Action::ShowChanges { scope } => {
            with(|state| {
                if let Some(screen) = state.screens.get_mut(at) {
                    screen.changes.scope = scope;
                    screen.changes.clear(None, ChangesState::Loading);
                }
            });
            crate::app::show_changes();
        }
        other => {
            with(|state| state.perform(at, other));
        }
    }
    with(|state| {
        state.end_left_runs();
        state.read_branches();
        state.save_workspace();
        state.follow_selection();
        state.look_at_usage(usage::STALE);
        state.refresh();
    });
}

/// The files the user chooses to attach.
fn choose_files() -> Vec<String> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(true);
    panel.setAllowsMultipleSelection(true);
    panel.setPrompt(Some(&NSString::from_str(&tr!("attach-choose-button"))));
    if panel.runModal() != NSModalResponseOK {
        return Vec::new();
    }
    let urls = panel.URLs();
    urls.iter()
        .filter_map(|url| Some(url.path()?.to_string()))
        .collect()
}

/// In a turn of the run loop of its own: what others report still arrives while the alert is open.
fn tell_later(title: String, message: String) {
    after(0.0, move || {
        if let Some(mtm) = MainThreadMarker::new() {
            tell(mtm, &title, &message);
        }
    });
}

fn choose_folder() -> Option<PathBuf> {
    let panel = NSOpenPanel::openPanel(MainThreadMarker::new()?);
    panel.setCanChooseFiles(false);
    panel.setCanChooseDirectories(true);
    panel.setCanCreateDirectories(true);
    panel.setPrompt(Some(&NSString::from_str(&tr!("dialog-add-project-button"))));
    panel.setMessage(Some(&NSString::from_str(&tr!(
        "dialog-add-project-message"
    ))));
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    Some(PathBuf::from(panel.URL()?.path()?.to_string()))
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

fn refresh_soon() {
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
            screens: Screens::new(workspace.selected.clone()),
            workspace,
            lives: HashMap::new(),
            branches: Branches::new(),
            commands: HashMap::new(),
            agents,
            next_serial: 0,
            bots,
            notified: HashSet::new(),
            awaits_snooze: false,
            watching: Watching::default(),
            allowances: Allowances::default(),
            clock: 0,
            operations: Operations::default(),
            removals: Vec::new(),
            clearing: None,
            cleared_at: None,
            scheduling,
        }
    }

    /// How the session's agent is to work.
    fn set_up(&mut self, action: Action) {
        match action {
            Action::SetModel { session, model } => {
                if let Some(live) = self.lives.get_mut(&session) {
                    live.using = None;
                }
                if let Some(session) = self.workspace.session_mut(&session) {
                    session.model = model;
                }
            }
            Action::SetEffort { session, effort } => {
                if let Some(session) = self.workspace.session_mut(&session) {
                    session.effort = effort;
                }
            }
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
            action @ Action::ShowGiven { .. } => self.perform_errand(at, action),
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
            Action::SetExpanded { project, on } => {
                if let Some(project) = self.workspace.project_mut(&project) {
                    project.expanded = on;
                }
            }
            Action::SelectSession { session } => self.select(at, &session),
            Action::NewSession {
                project,
                bot,
                in_folder,
            } => {
                let bot = bot.filter(|bot| self.bots.own(bot).is_some());
                self.new_session(
                    at,
                    project.as_deref(),
                    bot.map(Worker::Bot),
                    place(in_folder),
                );
            }
            action @ (Action::UseProjectBot { .. }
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
            action @ (Action::OpenWork { .. }
            | Action::ShowResult { .. }
            | Action::ShowGiven { .. }
            | Action::Decide { .. }) => self.attend(at, action),
            action @ (Action::Complete { .. }
            | Action::Attach { .. }
            | Action::AttachImage { .. }
            | Action::RemoveAttachment { .. }
            | Action::AnswerQuestions { .. }
            | Action::Send { .. }
            | Action::Queue { .. }
            | Action::SendQueued { .. }
            | Action::EditQueued { .. }
            | Action::RemoveQueued { .. }
            | Action::ResumeQueue { .. }) => self.compose(at, action),
            action @ (Action::SetAgent { .. }
            | Action::CheckAgent { .. }
            | Action::SetDefaultAgent { .. }
            | Action::SetDefaultDelegation { .. }
            | Action::SetWorkerModel { .. }
            | Action::SetAutoPushByDefault { .. }
            | Action::SetClearsWorktrees { .. }) => self.perform_agents(action),
            action @ (Action::SetModel { .. }
            | Action::SetEffort { .. }
            | Action::SetMode { .. }) => self.set_up(action),
            action @ (Action::ResumeAfterLimit { .. }
            | Action::CancelResume { .. }
            | Action::SetAutoResume { .. }
            | Action::ReadUsage) => self.perform_limit(action),
            Action::RenewConversation { session } => self.renew_talk(&session),
            action @ (Action::SetDelegation { .. }
            | Action::StopWorker { .. }
            | Action::ContinueRequest { .. }) => self.perform_delegation(action),
            Action::NextWaiting => {
                if let Some(next) = self.next_waiting(at) {
                    self.select(at, &next);
                }
            }
            action @ (Action::SetWatch { .. }
            | Action::ResumeWatch { .. }
            | Action::SetAutoPush { .. }
            | Action::DeclineWatch { .. }
            | Action::SetDrafting { .. }) => self.perform_watch(at, action),
            action @ (Action::CloseSchedule { .. }
            | Action::SaveSchedule { .. }
            | Action::SetScheduleOn { .. }
            | Action::RunSchedule { .. }) => self.perform_schedule(at, action),
            action @ (Action::BeginRedo { .. }
            | Action::SetRedoFiles { .. }
            | Action::CancelRedo { .. }
            | Action::Redo { .. }
            | Action::BeginUndo { .. }
            | Action::Undo { .. }
            | Action::KeepUnfinished { .. }) => self.perform_rewind(at, action),
            other => self.edit(at, other),
        }
    }

    /// Changes what a project or a session keeps for later.
    fn edit(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::Commit { session } => self.ask(&session, &tr!("publish-ask-commit")),
            Action::CreatePull { session } => self.ask_for_pull(&session),
            Action::FixChecks { session } => self.ask_to_fix(&session),
            Action::ResolveConflicts { session } => {
                if let Some(pull) = self.pull_of(&session) {
                    let text = tr!(
                        "publish-ask-conflicts",
                        number = pull.number.to_string(),
                        base = pull.base.clone()
                    );
                    self.ask(&session, &text);
                }
            }
            action @ (Action::SetArchived { .. }
            | Action::SetArchiveExpanded { .. }
            | Action::SetInactiveExpanded { .. }
            | Action::KeepSession { .. }
            | Action::Snooze { .. }
            | Action::EndSnooze { .. }) => self.put_away(action),
            Action::Push { session } => self.push(&session),
            Action::SetPlace { session, in_folder } => {
                if let Some(session) = self.workspace.session_mut(&session)
                    && !session.has_begun()
                    && session.place.is_open()
                {
                    session.place = place(in_folder);
                }
                self.read_publish(&session);
            }
            Action::SaveComment {
                session,
                id,
                path,
                side,
                first,
                last,
                text,
            } => {
                let side = match side {
                    LineSide::Old => Side::Old,
                    LineSide::New => Side::New,
                };
                let excerpt = self.screens.get(at).map_or_else(String::new, |screen| {
                    screen.changes.excerpt(&path, side, first, last)
                });
                self.save_comment(
                    &session,
                    Comment {
                        id: id.unwrap_or_else(new_id),
                        path,
                        side,
                        first,
                        last,
                        excerpt,
                        text: text.trim().to_owned(),
                    },
                );
            }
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
            other => self.perform_operation(at, other),
        }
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
            Some(other) => other.text = comment.text,
            None => entry.comments.push(comment),
        }
        self.screens.mark_changes(session);
    }

    /// A stricter mode applies at once, also to a working agent.
    fn set_mode(&mut self, session: &str, mode: Mode) {
        let can = |agent: &dyn Agent| agent.abilities().modes.contains(&mode);
        if !self.agent_of(session).is_some_and(can) {
            return;
        }
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.mode = mode;
        }
        self.tell_agent(session, None, |agent| agent.set_mode(mode));
        self.tighten_errand(session);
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
        if self.workspace.session(session).is_some() {
            self.workspace.select(session);
            if let Some(screen) = self.screens.get_mut(at) {
                screen.selected = Some(session.to_owned());
            }
        }
        self.show_sessions(at);
        self.open_selected();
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

    /// Selects a new session on the screen, and returns its ID.
    fn new_session(
        &mut self,
        at: ScreenId,
        project: Option<&str>,
        worker: Option<Worker>,
        place: Place,
    ) -> Option<String> {
        let project = project
            .map(str::to_owned)
            .or_else(|| Some(self.current_project(at)?.id.clone()))?;
        let agent = self.agents.first();
        let delegation = self.agents.settings.delegation;
        let new = self
            .workspace
            .new_session(&project, worker, place, &agent, delegation, now())?;
        self.select(at, &new);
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
            let used = sent_files(items.iter().chain(undone))
                .chain(queued.map(|file| &file.path))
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
    }

    /// Removes the session from the list. Screens that show it go on to its neighbour.
    fn remove_session(&mut self, session: &str) {
        let is_shown = self.screens.is_shown(session);
        let next = self.workspace.remove_session(session);
        self.screens.forget(session, next.as_deref());
        if is_shown
            && let Some(next) = next
            && let Some(next) = self.workspace.session_mut(&next)
        {
            next.settle();
        }
    }

    /// Ends a removed session's agent and removes its data.
    fn forget(&mut self, session: &str) {
        self.lives.remove(session);
        self.operations.forget(session);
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
            self.say_as_user(session, Said::new(text, Vec::new()), Vec::new());
        }
    }

    fn ask_for_pull(&mut self, session: &str) {
        let known = self.known(session);
        let branch = self
            .lives
            .get(session)
            .and_then(|live| Some(&live.publish.local.as_ref()?.branch));
        let base = known
            .made
            .filter(|made| Some(&made.branch) == branch)
            .and_then(|made| made.base_branch);
        let text = match base {
            Some(base) => tr!("publish-ask-pull-from", base = base),
            None => tr!("publish-ask-pull"),
        };
        self.ask(session, &text);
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

    fn push(&mut self, session: &str) {
        if self.is_closed(session) {
            return;
        }
        let Some(folder) = self.folder(session) else {
            return;
        };
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if live.publish.pushing || !live.publish.can_push() {
            return;
        }
        let Some(local) = live.publish.local.clone() else {
            return;
        };
        let to = match local.destination {
            Destination::To { remote, branch } => (remote, branch),
            Destination::Nowhere => return,
            Destination::Unclear { remote, upstream } => {
                tell_later(
                    tr!("publish-push-failed"),
                    tr!(
                        "publish-push-unclear",
                        branch = local.branch,
                        remote = remote,
                        upstream = upstream
                    ),
                );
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
            });
            if let Err(error) = result {
                tell_later(
                    tr!("publish-push-failed"),
                    tail_of(error.to_string().as_bytes()),
                );
            }
        });
    }

    fn folder(&self, session: &str) -> Option<PathBuf> {
        let session = self.workspace.session(session)?;
        self.workspace.folder_of(session).map(Path::to_path_buf)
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
        let known = self.known(session);
        let owner = session.to_owned();
        publish::read(folder.clone(), known, move |reading| {
            with(|state| state.publish_read(&owner, &folder, reading));
            refresh_soon();
        });
    }

    fn publish_read(&mut self, session: &str, folder: &Path, reading: Reading) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let before = live.publish.pull_branch();
        let had_none = live.publish.has_no_pull();
        let again = live.publish.heard(folder, reading);
        if had_none && let Some(watch) = live.publish.watch() {
            live.offers_watch = Some(watch.pull);
        }
        // The pull request says what the branch is compared with.
        if live.publish.pull_branch() != before {
            let compares = |screen: &Screen| {
                screen.changes.scope == ChangesScope::Branch
                    && screen.changes.session.as_deref() == Some(session)
            };
            for at in self.screens.ids() {
                if self.screens.get(at).is_some_and(compares) {
                    self.read_changes(at);
                }
            }
        }
        if again {
            self.read_publish(session);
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
    fn send(&mut self, session: &str, said: Said, when: When) {
        self.open(session);
        let when = if self.can_hear(session) {
            when
        } else {
            // Kept for later rather than said to nobody.
            When::Done
        };
        let hears = self.hears(session);
        let attachments = match self.lives.get_mut(session) {
            Some(live) if live.attaching > 0 => {
                live.held.push((said, when));
                return;
            }
            Some(live) => std::mem::take(&mut live.attachments),
            None => return,
        };
        let Some(entry) = self.workspace.session_mut(session) else {
            return;
        };
        // The comments come after, so what is marked in the text stays where it is.
        let text = message_with(&said.text, &entry.comments);
        let mentions = said.mentions;
        if !entry.comments.is_empty() {
            entry.comments.clear();
            self.screens.mark_changes(session);
        }
        if text.is_empty() && attachments.is_empty() {
            return;
        }
        match when {
            When::Now if hears => self.say_as_user(session, Said { text, mentions }, attachments),
            When::Now => {
                entry.queue.push_first(Queued {
                    id: new_id(),
                    text,
                    mentions,
                    attachments,
                });
                self.turn_down(session);
                self.save_workspace();
            }
            When::Done => {
                entry.bring_back();
                entry.queue.push(Queued {
                    id: new_id(),
                    text,
                    mentions,
                    attachments,
                });
                self.go_on(session);
                self.save_workspace();
            }
        }
    }

    /// What the user says, and does to say it.
    fn compose(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::Complete { session, of } => self.complete(at, &session, of),
            Action::Attach { session, paths } => {
                let sources = paths.into_iter().map(|path| Source::File(path.into()));
                self.attach(&session, sources.collect());
            }
            Action::AttachImage { session, data } => {
                if let Ok(bytes) = BASE64.decode(data) {
                    self.attach(&session, vec![Source::Image(bytes)]);
                }
            }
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
            }
            Action::Send {
                session,
                text,
                mentions,
            } => {
                let said = self.said(&session, &text, mentions);
                self.say_if_agreed(at, &session, said, Then::Say(When::Now));
            }
            Action::Queue {
                session,
                text,
                mentions,
            } => {
                let said = self.said(&session, &text, mentions);
                self.say_if_agreed(at, &session, said, Then::Say(When::Done));
            }
            Action::SendQueued { session, id } => {
                if self.can_hear(&session)
                    && self.hears(&session)
                    && let Some(message) = self.take_queued(&session, &id)
                {
                    self.say_queued(&session, message);
                }
            }
            Action::EditQueued { session, id } => {
                self.open(&session);
                if let Some(message) = self.take_queued(&session, &id)
                    && let Some(live) = self.lives.get_mut(&session)
                {
                    live.attachments.extend(message.attachments);
                }
            }
            Action::RemoveQueued { session, id } => {
                if let Some(message) = self.take_queued(&session, &id) {
                    message.attachments.into_iter().for_each(discard);
                }
            }
            Action::ResumeQueue { session } => {
                if let Some(entry) = self.workspace.session_mut(&session) {
                    entry.queue.resume();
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
        self.open(session);
        if self
            .lives
            .get(session)
            .is_none_or(|live| live.activity() != Activity::Idle)
            || !self.can_hear(session)
        {
            return;
        }
        let next = self
            .workspace
            .session_mut(session)
            .and_then(|entry| entry.queue.take_next());
        if let Some(message) = next {
            self.say_queued(session, message);
            self.save_workspace();
        }
    }

    fn say_queued(&mut self, session: &str, message: Queued) {
        let Queued {
            text,
            mentions,
            attachments,
            ..
        } = message;
        self.say_as_user(session, Said { text, mentions }, attachments);
    }

    fn attach(&mut self, session: &str, mut sources: Vec<Source>) {
        self.open(session);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let room = MAX_ATTACHMENTS.saturating_sub(live.attachments.len());
        if sources.len() > room {
            sources.truncate(room);
            tell_later(
                tr!("attach-many-title"),
                tr!("attach-many-message", count = MAX_ATTACHMENTS),
            );
        }
        if sources.is_empty() {
            return;
        }
        let owner = session.to_owned();
        let begun = self.store.files_folder(session).and_then(|folder| {
            attach::read(sources, folder, move |attached| {
                with(|state| state.attached(&owner, attached));
                refresh_soon();
            })
        });
        if report_error("attach files", begun).is_some() {
            live.attaching += 1;
        }
    }

    fn attached(&mut self, session: &str, attached: Attached) {
        let Some(live) = self.lives.get_mut(session) else {
            // The session is gone, and the folder with it unless a copy was made since.
            if self.workspace.session(session).is_none() {
                report_error("remove images", self.store.remove_session(session));
            }
            return;
        };
        live.attaching -= 1;
        live.attachments.extend(attached.files);
        if !attached.failed.is_empty() {
            let names: Vec<_> = attached.failed.iter().map(|name| visible(name)).collect();
            tell_later(tr!("attach-failed-title"), names.join("\n"));
        }
        if live.attaching == 0 {
            for (said, when) in std::mem::take(&mut live.held) {
                self.send(session, said, when);
            }
            self.go_on_with_redo(session);
        }
    }

    fn remove_attachment(&mut self, session: &str, path: &Path) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let Some(index) = live.attachments.iter().position(|file| file.path == path) else {
            return;
        };
        let file = live.attachments.remove(index);
        if !live.has_sent(&file.path) {
            discard(file);
        }
    }

    /// Offers what fits what is typed; what it chooses from may have to be read first.
    fn complete(&mut self, at: ScreenId, session: &str, of: Option<Completing>) {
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
        let names_file = |of: &Option<Completing>| matches!(of, Some(Completing::File { .. }));
        let begins = names_file(&of) && !names_file(&visit.completing);
        visit.completing = of;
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
        if matches!(visit.completing, Some(Completing::Command { .. }))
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
        let commands = self
            .commands_key(session)
            .and_then(|key| self.commands.get(&key));
        if self.lives.contains_key(session)
            && let Some(screen) = self.screens.get_mut(at)
        {
            let visit = screen.visit_mut(session);
            visit.completion = visit.completing.clone().zip(agent).and_then(|(of, agent)| {
                let commands = commands.map_or(&[][..], Vec::as_slice);
                snapshot::completion(agent, of, &visit.files, commands, &bots)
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

    /// The agent takes it into account at once when it works. What waits for approval is denied, and
    /// questions are closed.
    fn say_as_user(&mut self, session: &str, said: Said, attachments: Vec<Attachment>) {
        let Said { text, mentions } = said;
        self.open(session);
        self.mix(session);
        self.drop_limit(session);
        let origin = self.origin(session);
        let Some(agent) = self.agent_of(session) else {
            return;
        };
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let Some(entry) = self.workspace.session_mut(session) else {
            return;
        };
        if entry.title.is_empty() {
            entry.title = title_for(&text, &attachments);
        }
        entry.updated_at = now();
        entry.settle();
        entry.bring_back();
        let mut message = Message::new(From::User, agent, &text, &attachments);
        let item = live.exchange.timeline.items().len();
        live.exchange.timeline.push(Item::User {
            text,
            mentions: mentions.clone(),
            attachments,
            point: None,
        });
        let material = [
            self.renew_request(session),
            self.introduce(session, &mentions),
        ];
        let material: Vec<String> = material.into_iter().flatten().collect();
        message.material = (!material.is_empty()).then(|| material.join("\n\n"));
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if live.preparing.is_some() {
            live.waiting.push(message);
        } else if live.working_since.is_some() {
            self.say(session, true, &[message]);
        } else {
            live.working_since = Some(now());
            live.asked = origin.map(|origin| (item, origin));
            live.waiting = std::mem::take(&mut live.unheard);
            live.waiting.push(message);
            self.prepare(session);
        }
        self.turn_down(session);
        self.save_items(session);
    }

    /// Denies what waits for approval and closes the questions.
    fn turn_down(&mut self, session: &str) {
        let Some(live) = self.lives.get(session) else {
            return;
        };
        let approvals = live
            .exchange
            .approvals
            .iter()
            .map(|approval| approval.id.clone());
        let denied: Vec<String> = approvals.collect();
        let inquiries = live
            .exchange
            .inquiries
            .iter()
            .map(|inquiry| inquiry.id.clone());
        let closed: Vec<String> = inquiries.collect();
        for approval in denied {
            self.answer(session, None, &approval, &Answer::Deny);
        }
        for inquiry in closed {
            self.answer_questions(session, None, &inquiry, None);
        }
    }

    fn say(&mut self, session: &str, works: bool, messages: &[Message]) {
        let prompts: std::io::Result<Vec<Prompt>> = messages.iter().map(Message::prompt).collect();
        let takes_reports = messages
            .iter()
            .position(|message| matches!(message.from, From::User | From::Resume));
        let said = prompts.and_then(|mut prompts| {
            self.ensure_agent(session, works)?;
            if let Some(first) = takes_reports
                && let Some(reports) = self.bring_reports(session)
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

    /// Gets the session's folder ready, then says what waits.
    fn prepare(&mut self, session: &str) {
        let preparation = self.preparation(session);
        self.next_serial += 1;
        let serial = self.next_serial;
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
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
                work::remove(project, worktree, true, |_, _| {});
            }
            return;
        };
        live.preparing = None;
        entry.setup_owed = false;
        live.note = prepared.note;
        live.before = live.before.take().or(prepared.before);
        let mut waiting = std::mem::take(&mut live.waiting);
        let resumes_worker = std::mem::take(&mut live.resumes_worker);
        if prepared.problem.is_some() {
            live.keep_unheard(waiting.clone());
        }
        // A name given meanwhile stays.
        if let Some(better) = prepared.title.filter(|_| entry.title == title) {
            entry.title = better;
        }
        if let Some(place) = prepared.place {
            entry.place = place;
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
        } else {
            // The user may have said something meanwhile, which comes first.
            if resumes_worker && waiting.is_empty() {
                return self.resume_worker(session);
            }
            self.recall(session, &mut waiting);
            self.mark(session, prepared.moment);
            self.turn_begins(session);
            self.save_items(session);
            self.say(session, false, &waiting);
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
            effort: entry.effort.clone(),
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
        // The old process ends before the new one resumes the conversation.
        live.exchange.agent = None;
        self.next_serial += 1;
        let serial = self.next_serial;
        let owner = session.to_owned();
        let (mut running, events) = Running::start(
            agent,
            serial,
            launch,
            session.to_owned(),
            folder,
            self.store.log_file(Whose::Session(session))?,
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

    fn stop(&mut self, session: &str) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if live.activity() == Activity::Idle {
            return;
        }
        if live.preparing.take().is_some() {
            let waiting = std::mem::take(&mut live.waiting);
            live.keep_unheard(waiting);
            if live.exchange.onward() != Onward::Nothing {
                self.tell_agent(session, None, Running::interrupt);
            }
            self.end_errands(session, ErrandState::Stopped);
            self.end_turn(session, Some(Notice::Interrupted), None);
            return;
        }
        live.exchange.settle();
        let goes_on = live.goes_on_since().is_some();
        live.take_up();
        // An idle agent would take the stop for one of its next turn.
        let is_working = live.own_activity() != Activity::Idle;
        if live.leaves_errand()
            && let Some(entry) = self.workspace.session_mut(session)
        {
            entry.queue.hold();
        }
        self.end_errands(session, ErrandState::Stopped);
        if is_working {
            self.tell_agent(session, None, Running::interrupt);
            if goes_on {
                // No turn runs whose end would tell.
                self.end_turn(session, Some(Notice::Interrupted), None);
            }
        } else {
            // It may have waited for the user to let it go on.
            self.settle_request(session);
        }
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
            Heard::Gone(reason) => self.lose_agent(session, Notice::failed(reason)),
            Heard::Unstarted(text) => self.lose_agent(session, Notice::Unprepared { text }),
        }
    }

    fn lose_agent(&mut self, session: &str, notice: Notice) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.take_up();
        live.exchange.agent = None;
        if live.own_activity() != Activity::Idle {
            self.end_turn(session, Some(notice), Some(Outcome::Failed));
        }
    }

    fn broke(&mut self, session: &str, trouble: &Trouble) {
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
                if let Some(entry) = self.workspace.session_mut(session) {
                    entry.last = last;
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
            Event::Text(_)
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

    /// Where the conversation is cut is not certain until the turn ends, also after a crash.
    fn turn_begins(&mut self, session: &str) {
        let entry = self.workspace.session_mut(session);
        if entry.is_some_and(|entry| entry.last.take().is_some()) {
            self.save_workspace();
        }
    }

    /// Ends the turn, if one runs. `outcome` is what the session's row says until the user looks.
    fn end_turn(&mut self, session: &str, notice: Option<Notice>, outcome: Option<Outcome>) {
        if notice == Some(Notice::Interrupted) {
            self.end_bot(session, ErrandState::Stopped, notice.clone());
        }
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let onward = live.exchange.onward();
        if onward != Onward::Subagents {
            live.exchange.settle();
        }
        live.waiting.clear();
        live.resumes_worker = false;
        live.asked = None;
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
        // A turn is of one session.
        if differs && matches!(screen.changes.scope, ChangesScope::Turn { .. }) {
            screen.changes.scope = ChangesScope::Uncommitted;
        }
        if screen.publish_of != screen.selected {
            screen.publish_of.clone_from(&screen.selected);
            if let Some(selected) = screen.selected.clone() {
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
        let is_cleared = self.is_cleared(&session) && !matches!(scope, ChangesScope::Turn { .. });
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
        let read = (session, scope);
        screen.changes.reading = Some(read.clone());
        screen.changes.stale = false;
        crate::changes::read(folder, compare, move |loaded| {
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
            ChangesScope::Uncommitted => Compare::Uncommitted,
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

    fn save_workspace(&self) {
        report_error(
            "save the workspace",
            self.store.save_workspace(&self.workspace),
        );
    }

    fn save_items(&self, session: &str) {
        if let Some(live) = self.lives.get(session) {
            report_error(
                "save a conversation",
                self.store
                    .save_items(session, live.exchange.timeline.items()),
            );
        }
    }

    fn save(&self) {
        self.save_workspace();
        for (session, live) in &self.lives {
            if !live.exchange.timeline.is_empty() {
                self.save_items(session);
            }
        }
    }

    fn sidebar(&self, screen: &Screen) -> SidebarSnapshot {
        let mut sidebar = snapshot::sidebar(
            &self.workspace,
            screen,
            &self.lives,
            &self.branches,
            &self.bots,
            now(),
            |session| self.is_at_rest(session),
        );
        // Commands run in none that is inactive.
        let projects = sidebar.projects.iter_mut();
        for item in projects.flat_map(|item| item.sessions.iter_mut().chain(&mut item.archived)) {
            item.operation = self.operation_mark(&item.id);
        }
        sidebar.place = screen.place.clone();
        sidebar.schedule_trouble = self.has_schedule_trouble();
        sidebar.schedules = self.schedule_list(screen);
        sidebar.schedule_sheet = self.schedule_sheet(screen);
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
        if let Some(session) = &mut chat.session {
            (session.operations, session.cannot_run) = self.operation_items(&session.id);
            session.stops = self.stops(&session.id);
            session.usage = self.usage_item(&session.id);
            session.limit = self.limit_item(&session.id);
            if let Some(since) = self.removing_since(&session.id) {
                chat.progress = SessionProgress::Removing;
                chat.working_since = Some(snapshot::seconds(since));
            }
        }
        chat.commands = self.commands_shown(screen);
        chat.insertion.clone_from(&screen.insertion);
        chat
    }

    fn changes(&self, screen: &Screen) -> ChangesSnapshot {
        snapshot::changes(&self.workspace, &self.lives, &screen.changes)
    }

    fn refresh_sidebars(&mut self) {
        for at in self.screens.ids() {
            self.refresh_sidebar(at);
        }
    }

    fn refresh_sidebar(&mut self, at: ScreenId) {
        let Some(screen) = self.screens.get(at) else {
            return;
        };
        let sidebar = self.sidebar(screen);
        if let Some(screen) = self.screens.get_mut(at)
            && let Some(views) = &mut screen.views
            && sidebar != views.sent_sidebar
        {
            views.sidebar.update(&sidebar);
            views.sent_sidebar = sidebar;
        }
    }

    /// Sends the screens what changed.
    fn refresh(&mut self) {
        self.withdraw_notifications();
        self.follow_errands();
        for at in self.screens.ids() {
            self.refresh_screen(at);
        }
    }

    fn refresh_screen(&mut self, at: ScreenId) {
        self.refresh_sidebar(at);
        let output = self.new_output(at);
        let Some(screen) = self.screens.get(at) else {
            return;
        };
        let chat = self.chat(screen);
        // Compared by a mark, not by value: they can be large.
        let changes = screen.changes_differ.then(|| self.changes(screen));
        let errands = (screen.panel == Some(SidePanel::Errand)).then(|| self.errands_shown(screen));
        if errands
            .as_ref()
            .is_some_and(|errands| errands.shown.is_none())
        {
            after(0.0, crate::app::close_errand);
        }
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        screen.changes_differ = false;
        let settings = (screen.settings.is_some())
            .then(|| snapshot::settings(&self.agents, screen.guides.as_ref()));
        if let (Some(settings), Some(new)) = (&mut screen.settings, settings)
            && new != settings.sent
        {
            settings.view.update(&new);
            settings.sent = new;
        }
        let Some(views) = &mut screen.views else {
            return;
        };
        if let Some(output) = output {
            views.output.update(&output);
        }
        if let Some(errands) = errands
            && errands != views.sent_errands
        {
            let keep = if errands.shown == views.sent_errands.shown {
                same_start(&views.sent_errands.rows, &errands.rows)
            } else {
                0
            };
            views.errands.update(&ErrandsSnapshot {
                keep: u32::try_from(keep).unwrap_or_default(),
                rows: errands.rows[keep..].to_vec(),
                ..errands.clone()
            });
            views.sent_errands = errands;
        }
        if chat != views.sent_chat {
            views.chat.update(&changed(&views.sent_chat, &chat));
            views.sent_chat = chat;
        }
        if let Some(changes) = changes {
            views.changes.update(&changes);
        }
    }
}

/// `new` without the leading rows that the screen has from `old`.
fn changed(old: &ChatSnapshot, new: &ChatSnapshot) -> ChatSnapshot {
    let id = |chat: &ChatSnapshot| chat.session.as_ref().map(|session| session.id.clone());
    let keep = if id(old) == id(new) {
        same_start(&old.rows, &new.rows)
    } else {
        0
    };
    ChatSnapshot {
        keep: u32::try_from(keep).unwrap_or_default(),
        rows: new.rows[keep..].to_vec(),
        redo: new.redo.clone(),
        unfinished: new.unfinished.clone(),
        has_projects: new.has_projects,
        agents: new.agents.clone(),
        session: new.session.clone(),
        queue: new.queue.clone(),
        approvals: new.approvals.clone(),
        inquiries: new.inquiries.clone(),
        attachments: new.attachments.clone(),
        completion: new.completion.clone(),
        progress: new.progress.clone(),
        panels: new.panels.clone(),
        memory: new.memory.clone(),
        commands: new.commands.clone(),
        insertion: new.insertion.clone(),
        ..*new
    }
}

fn same_start(old: &[ChatRow], new: &[ChatRow]) -> usize {
    old.iter()
        .zip(new)
        .take_while(|(before, after)| before == after)
        .count()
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

fn app_is_active() -> bool {
    MainThreadMarker::new().is_some_and(|mtm| NSApplication::sharedApplication(mtm).isActive())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(rows: &[&str]) -> ChatSnapshot {
        ChatSnapshot {
            has_projects: true,
            agents: Vec::new(),
            session: None,
            keep: 0,
            rows: rows
                .iter()
                .zip(0..)
                .map(|(text, id)| ChatRow::User {
                    id,
                    text: (*text).to_owned(),
                    mentions: Vec::new(),
                    attachments: Vec::new(),
                    can_redo: false,
                })
                .collect(),
            approvals: Vec::new(),
            inquiries: Vec::new(),
            attachments: Vec::new(),
            completion: None,
            queue: Vec::new(),
            queue_on_hold: false,
            asks_to_go_on: false,
            working_since: None,
            others_waiting: 0,
            comments: 0,
            progress: crate::swift_ui::contract::SessionProgress::Agent,
            panels: Screen::new(ScreenId::WINDOW, None).panels(),
            memory: None,
            commands: None,
            insertion: None,
            redo: None,
            unfinished: None,
        }
    }

    #[test]
    fn only_changed_rows_are_sent() {
        let sent = changed(&chat(&["a", "b", "c"]), &chat(&["a", "b", "d", "e"]));
        assert_eq!((sent.keep, sent.rows.len()), (2, 2));
        let sent = changed(&chat(&["a", "b"]), &chat(&["a"]));
        assert_eq!((sent.keep, sent.rows.len()), (1, 0), "rows can go away");
    }
}
