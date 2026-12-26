// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The app's state and what happens to it: actions from the screens and menus, and reports from
//! the agents' processes. Everything runs on the main thread.
//!
//! State is borrowed only inside [`with`]; nothing in there opens a nested event loop or calls
//! into Swift (snapshots are queued).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSModalResponseOK, NSOpenPanel, NSWorkspace};
use objc2_foundation::{NSArray, NSString, NSURL};
use redshift_agent::claude::{Claude, Launch};
use redshift_agent::{Answer, Approval, Event, TurnEnd, tool};
use redshift_core::git;
use redshift_core::id::new_id;
use redshift_core::store::Store;
use redshift_core::timeline::{Item, Notice, Timeline, Tool, ToolStatus};
use redshift_core::workspace::{Activity, Bot, Mode, Outcome, Tint, Workspace, title_of};

use crate::cocoa::{after, confirm};
use crate::process::{Process, Report, Spawn};
use crate::snapshot::{self, Branches};
use crate::swift_ui::contract::{
    AgentMode, BotTint, ChatRow, ChatSnapshot, Decision, SidebarSnapshot,
};
use crate::swift_ui::{Action, SwiftView, make_chat_view, make_sidebar_view};

/// Seconds that changes from an agent are gathered before the screens get them.
const REFRESH_INTERVAL: f64 = 0.05;

/// What a task has while the app runs.
#[derive(Default)]
pub(crate) struct Live {
    pub(crate) timeline: Timeline,
    pub(crate) approvals: Vec<Approval>,
    /// Seconds since 1970.
    pub(crate) working_since: Option<i64>,
    agent: Option<Agent>,
}

struct Agent {
    /// Tells its reports from those of an earlier process of the task.
    serial: u64,
    launch: Launch,
    claude: Claude,
    process: Process,
}

impl Live {
    pub(crate) fn activity(&self) -> Activity {
        if !self.approvals.is_empty() {
            Activity::NeedsApproval
        } else if self.working_since.is_some() {
            Activity::Working
        } else {
            Activity::Idle
        }
    }
}

struct State {
    store: Store,
    workspace: Workspace,
    /// Tasks opened or worked in since launch.
    lives: HashMap<String, Live>,
    branches: Branches,
    next_serial: u64,
    sidebar_shown: bool,
    screens: Option<Screens>,
}

struct Screens {
    sidebar: SwiftView,
    chat: SwiftView,
    sent_sidebar: SidebarSnapshot,
    /// With all rows.
    sent_chat: ChatSnapshot,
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
    let workspace = report_error("read the workspace", store.load_workspace())
        .flatten()
        .unwrap_or_else(|| Workspace {
            bots: first_bots(),
            ..Workspace::default()
        });
    let mut state = State {
        store,
        workspace,
        lives: HashMap::new(),
        branches: Branches::new(),
        next_serial: 0,
        sidebar_shown: true,
        screens: None,
    };
    if let Some(selected) = state.workspace.selected.clone() {
        state.open(&selected);
    }
    state.read_branches();
    STATE.set(Some(state));
}

/// The bots of a new installation.
fn first_bots() -> Vec<Bot> {
    let bot = |name: String, symbol: &str, tint: Tint, instructions: &str| Bot {
        id: new_id(),
        name,
        instructions: instructions.to_owned(),
        symbol: symbol.to_owned(),
        tint,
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

/// Makes the two screens; the caller puts them into the window.
pub(crate) fn make_screens() -> Option<(
    objc2::rc::Retained<objc2_app_kit::NSView>,
    objc2::rc::Retained<objc2_app_kit::NSView>,
)> {
    with(|state| {
        let sent_sidebar = state.sidebar();
        let sent_chat = state.chat();
        let sidebar = make_sidebar_view(&sent_sidebar, perform)?;
        let chat = make_chat_view(&sent_chat, perform)?;
        let views = (sidebar.view.clone(), chat.view.clone());
        state.screens = Some(Screens {
            sidebar,
            chat,
            sent_sidebar,
            sent_chat,
        });
        Some(views)
    })
    .flatten()
}

/// The user came back to the app.
pub(crate) fn activated() {
    with(|state| {
        if let Some(selected) = state.workspace.selected.clone() {
            state.workspace.select(&selected);
        }
        state.read_branches();
        state.refresh();
    });
}

pub(crate) fn set_sidebar_shown(shown: bool) {
    with(|state| {
        state.sidebar_shown = shown;
        state.refresh();
    });
}

/// How many tasks an agent works in.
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

/// Ends the agents and saves everything.
pub(crate) fn shut_down() {
    with(|state| {
        let ids: Vec<String> = state.lives.keys().cloned().collect();
        for id in ids {
            state.end_turn(&id, Some(Notice::Interrupted), None);
            if let Some(live) = state.lives.get_mut(&id) {
                live.agent = None;
            }
        }
        state.save();
    });
    crate::profile::discard_temporary();
}

pub(crate) fn selected_task() -> Option<String> {
    with(|state| state.workspace.selected.clone()).flatten()
}

pub(crate) fn has_projects() -> bool {
    with(|state| !state.workspace.projects.is_empty()).unwrap_or_default()
}

pub(crate) fn is_working(task: &str) -> bool {
    with(|state| {
        state
            .lives
            .get(task)
            .is_some_and(|live| live.activity() != Activity::Idle)
    })
    .unwrap_or_default()
}

/// Whether a task other than the selected one waits for the user.
pub(crate) fn others_wait() -> bool {
    with(|state| state.next_waiting().is_some()).unwrap_or_default()
}

/// Runs an action from a screen or a menu.
pub(crate) fn perform(action: Action) {
    match action {
        Action::AddProject => {
            if let Some(folder) = choose_folder() {
                with(|state| {
                    let project = state.workspace.add_project(&folder);
                    state.new_task(Some(&project), None);
                });
            }
        }
        Action::RemoveProject { project } => remove_project(&project),
        Action::DeleteTask { task } => delete_task(&task),
        Action::DeleteBot { bot } => delete_bot(&bot),
        Action::RevealProject { project } => {
            let path = with(|state| Some(state.workspace.project(&project)?.path.clone()));
            if let Some(path) = path.flatten() {
                let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
                NSWorkspace::sharedWorkspace()
                    .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
            }
        }
        Action::ToggleSidebar => crate::app::toggle_sidebar(),
        other => {
            with(|state| state.perform(other));
        }
    }
    with(|state| {
        state.read_branches();
        state.save_workspace();
        state.refresh();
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

fn remove_project(project: &str) {
    let Some(Some((name, tasks))) = with(|state| {
        let name = state.workspace.project(project)?.name.clone();
        Some((name, state.workspace.tasks_of(project).count()))
    }) else {
        return;
    };
    let sure = tasks == 0
        || MainThreadMarker::new().is_some_and(|mtm| {
            confirm(
                mtm,
                &tr!("dialog-remove-project-title", name = name),
                &tr!("dialog-remove-project-message", count = tasks),
                &tr!("dialog-remove-project-button"),
            )
        });
    if sure {
        with(|state| {
            for task in state.workspace.remove_project(project) {
                state.forget(&task);
            }
            state.open_selected();
        });
    }
}

fn delete_task(task: &str) {
    let Some(Some(title)) = with(|state| Some(state.workspace.task(task)?.title.clone())) else {
        return;
    };
    // Nothing is lost with a task that nothing was said in.
    let sure = title.is_empty()
        || MainThreadMarker::new().is_some_and(|mtm| {
            confirm(
                mtm,
                &tr!("dialog-delete-task-title", title = title),
                &tr!("dialog-delete-task-message"),
                &tr!("dialog-delete-button"),
            )
        });
    if sure {
        with(|state| {
            state.workspace.remove_task(task);
            state.forget(task);
            state.open_selected();
        });
    }
}

fn delete_bot(bot: &str) {
    let Some(Some(name)) = with(|state| Some(state.workspace.bot(bot)?.name.clone())) else {
        return;
    };
    let sure = MainThreadMarker::new().is_some_and(|mtm| {
        confirm(
            mtm,
            &tr!("dialog-delete-bot-title", name = name),
            &tr!("dialog-delete-bot-message"),
            &tr!("dialog-delete-button"),
        )
    });
    if sure {
        with(|state| state.workspace.remove_bot(bot));
    }
}

/// A report from process `serial` of `task`.
fn reported(task: &str, serial: u64, report: Report) {
    with(|state| state.reported(task, serial, report));
    if !REFRESH_WAITS.replace(true) {
        after(REFRESH_INTERVAL, || {
            REFRESH_WAITS.set(false);
            with(State::refresh);
        });
    }
}

impl State {
    fn perform(&mut self, action: Action) {
        match action {
            Action::SetExpanded { project, on } => {
                if let Some(project) = self.workspace.project_mut(&project) {
                    project.expanded = on;
                }
            }
            Action::SelectTask { task } => self.select(&task),
            Action::NewTask { project, bot } => self.new_task(project.as_deref(), bot.as_deref()),
            Action::SaveBot {
                id,
                name,
                instructions,
                symbol,
                tint,
            } => {
                let name = name.trim();
                if !name.is_empty() {
                    self.workspace.save_bot(Bot {
                        id: id.unwrap_or_else(new_id),
                        name: name.to_owned(),
                        instructions: instructions.trim().to_owned(),
                        symbol,
                        tint: match tint {
                            BotTint::Green => Tint::Green,
                            BotTint::Orange => Tint::Orange,
                            BotTint::Yellow => Tint::Yellow,
                            BotTint::Blue => Tint::Blue,
                            BotTint::Purple => Tint::Purple,
                        },
                    });
                }
            }
            Action::Send { task, text } => self.send(&task, text.trim()),
            Action::Stop { task } => self.stop(&task),
            Action::Decide {
                task,
                approval,
                decision,
            } => {
                let answer = match decision {
                    Decision::Allow => Answer::Allow,
                    Decision::AllowForSession => Answer::AllowForSession,
                    Decision::Deny => Answer::Deny,
                };
                self.answer(&task, &approval, &answer);
            }
            Action::SetModel { task, model } => {
                if let Some(task) = self.workspace.task_mut(&task) {
                    task.model = model;
                }
            }
            Action::SetMode { task, mode } => {
                let mode = match mode {
                    AgentMode::Ask => Mode::Ask,
                    AgentMode::AcceptEdits => Mode::AcceptEdits,
                    AgentMode::Auto => Mode::Auto,
                    AgentMode::Full => Mode::Full,
                };
                self.set_mode(&task, mode);
            }
            Action::NextWaiting => {
                if let Some(next) = self.next_waiting() {
                    self.select(&next);
                }
            }
            Action::AddProject
            | Action::RemoveProject { .. }
            | Action::RevealProject { .. }
            | Action::DeleteTask { .. }
            | Action::DeleteBot { .. }
            | Action::ToggleSidebar => {}
        }
    }

    /// A stricter mode applies at once, also to a working agent.
    fn set_mode(&mut self, task: &str, mode: Mode) {
        if let Some(entry) = self.workspace.task_mut(task) {
            entry.mode = mode;
        }
        if let Some(agent) = self
            .lives
            .get_mut(task)
            .and_then(|live| live.agent.as_mut())
            && let Some(line) = agent.claude.set_mode(mode)
        {
            agent.process.write([line]);
            agent.launch.mode = mode;
        }
    }

    fn select(&mut self, task: &str) {
        self.workspace.select(task);
        self.open_selected();
    }

    fn open_selected(&mut self) {
        if let Some(selected) = self.workspace.selected.clone() {
            self.open(&selected);
        }
    }

    fn new_task(&mut self, project: Option<&str>, bot: Option<&str>) {
        let project = project
            .map(str::to_owned)
            .or_else(|| self.workspace.current_project().map(|p| p.id.clone()));
        if let Some(project) = project {
            self.workspace.new_task(&project, bot, now());
            self.open_selected();
        }
    }

    /// The next task after the selected one that waits for an answer.
    fn next_waiting(&self) -> Option<String> {
        let ids: Vec<&str> = self
            .workspace
            .projects
            .iter()
            .flat_map(|project| self.workspace.tasks_of(&project.id))
            .map(|task| task.id.as_str())
            .collect();
        let selected = self.workspace.selected.as_deref();
        let start = ids
            .iter()
            .position(|id| Some(*id) == selected)
            .map_or(0, |index| index + 1);
        ids.iter()
            .cycle()
            .skip(start)
            .take(ids.len())
            .find(|id| {
                Some(**id) != selected
                    && self
                        .lives
                        .get(**id)
                        .is_some_and(|live| !live.approvals.is_empty())
            })
            .map(|id| (*id).to_owned())
    }

    /// Reads a task's conversation, unless it is there.
    fn open(&mut self, task: &str) {
        if self.lives.contains_key(task) || self.workspace.task(task).is_none() {
            return;
        }
        let items = report_error("read a conversation", self.store.load_items(task)).flatten();
        self.lives.insert(
            task.to_owned(),
            Live {
                timeline: Timeline::restore(items.unwrap_or_default()),
                ..Live::default()
            },
        );
    }

    /// Ends a removed task's agent and removes its data.
    fn forget(&mut self, task: &str) {
        self.lives.remove(task);
        report_error("remove a conversation", self.store.remove_task(task));
    }

    /// Says it to the agent, which takes it into account at once when it works. What waits for
    /// approval is denied.
    fn send(&mut self, task: &str, text: &str) {
        self.open(task);
        let Some(live) = self.lives.get_mut(task).filter(|_| !text.is_empty()) else {
            return;
        };
        live.timeline.push(Item::User {
            text: text.to_owned(),
        });
        if let Some(entry) = self.workspace.task_mut(task) {
            if entry.title.is_empty() {
                entry.title = title_of(text);
            }
            entry.updated_at = now();
            entry.unseen = None;
        }
        let denied: Vec<String> = live
            .approvals
            .iter()
            .map(|approval| approval.id.clone())
            .collect();
        let works = live.working_since.is_some();
        live.working_since.get_or_insert_with(now);
        match self.agent_for(task, works) {
            Ok(agent) => agent.process.write([Claude::prompt(text)]),
            Err(error) => {
                let notice = Notice::Failed {
                    text: error.to_string(),
                };
                self.end_turn(task, Some(notice), Some(Outcome::Failed));
            }
        }
        for approval in denied {
            self.answer(task, &approval, &Answer::Deny);
        }
        self.save_items(task);
    }

    /// The task's agent, started if there is none or if the task's settings changed while it
    /// rests. A working agent keeps the settings it started with until its turn ends.
    fn agent_for(&mut self, task: &str, works: bool) -> std::io::Result<&mut Agent> {
        let gone = || std::io::Error::other("the task is gone");
        let entry = self.workspace.task(task).ok_or_else(gone)?;
        let project = self.workspace.project(&entry.project).ok_or_else(gone)?;
        let bot = entry.bot.as_deref().and_then(|id| self.workspace.bot(id));
        let launch = Launch {
            conversation: entry.conversation.clone(),
            resume: entry.started,
            mode: entry.mode,
            model: entry.model.clone(),
            instructions: bot
                .map(|bot| bot.instructions.clone())
                .filter(|text| !text.is_empty()),
        };
        let live = self.lives.get_mut(task).ok_or_else(gone)?;
        let keep = live.agent.as_ref().is_some_and(|agent| {
            works
                || Launch {
                    resume: launch.resume,
                    ..agent.launch.clone()
                } == launch
        });
        if !keep {
            // The old process ends before the new one resumes the conversation.
            live.agent = None;
            self.next_serial += 1;
            let serial = self.next_serial;
            let owner = task.to_owned();
            let mut process = Process::spawn(
                Spawn {
                    args: launch.arguments(),
                    folder: project.path.clone(),
                    log: self.store.log_file(task)?,
                },
                move |report| reported(&owner, serial, report),
            )?;
            let mut claude = Claude::new();
            process.write([claude.start()]);
            live.agent = Some(Agent {
                serial,
                launch,
                claude,
                process,
            });
        }
        live.agent.as_mut().ok_or_else(gone)
    }

    fn answer(&mut self, task: &str, approval: &str, answer: &Answer) {
        let Some(live) = self.lives.get_mut(task) else {
            return;
        };
        live.approvals.retain(|other| other.id != approval);
        if let Some(agent) = &mut live.agent
            && let Some(line) = agent.claude.answer(approval, answer)
        {
            agent.process.write([line]);
        }
    }

    fn stop(&mut self, task: &str) {
        let Some(live) = self.lives.get_mut(task) else {
            return;
        };
        if live.activity() == Activity::Idle {
            return;
        }
        live.approvals.clear();
        if let Some(agent) = &mut live.agent {
            let lines = agent.claude.interrupt();
            agent.process.write(lines);
        }
    }

    fn reported(&mut self, task: &str, serial: u64, report: Report) {
        let Some(live) = self.lives.get_mut(task) else {
            return;
        };
        let Some(agent) = live.agent.as_mut().filter(|agent| agent.serial == serial) else {
            return;
        };
        match report {
            Report::Started(stdin) => agent.process.started(stdin),
            Report::Line(text) => {
                let output = agent.claude.handle(&text);
                agent.process.write(output.replies);
                for event in output.events {
                    self.happened(task, event);
                }
            }
            Report::Exited(reason) => {
                live.agent = None;
                if live.activity() != Activity::Idle {
                    let notice = Notice::Failed { text: reason };
                    self.end_turn(task, Some(notice), Some(Outcome::Failed));
                }
            }
        }
    }

    fn happened(&mut self, task: &str, event: Event) {
        let Some(live) = self.lives.get_mut(task) else {
            return;
        };
        match event {
            Event::Ready => {
                if let Some(task) = self.workspace.task_mut(task) {
                    task.started = true;
                }
                self.save_workspace();
            }
            Event::TurnStarted => {
                live.working_since.get_or_insert_with(now);
            }
            Event::Text(text) => live.timeline.text(&text),
            Event::TextEnd => live.timeline.end_text(),
            Event::ToolStarted { id, name, input } => {
                let (kind, detail) = tool::describe(&name, &input);
                live.timeline.push(Item::Tool(Tool {
                    id,
                    kind,
                    name,
                    detail,
                    status: ToolStatus::Running,
                }));
            }
            Event::ToolFinished { id, failed } => {
                live.timeline.finish_tool(&id, failed);
                self.read_branches();
            }
            Event::ApprovalRequested(approval) => {
                live.approvals.push(approval);
                if self.workspace.selected.as_deref() != Some(task) || !app_is_active() {
                    ask_for_attention();
                }
            }
            Event::ApprovalWithdrawn { id } => live.approvals.retain(|other| other.id != id),
            Event::TurnEnded(end) => {
                let (notice, outcome) = match end {
                    TurnEnd::Done => (None, Some(Outcome::Done)),
                    TurnEnd::Interrupted => (Some(Notice::Interrupted), None),
                    TurnEnd::Failed(text) => (Some(Notice::Failed { text }), Some(Outcome::Failed)),
                };
                self.end_turn(task, notice, outcome);
            }
        }
    }

    /// Ends the turn, if one runs. `outcome` is what the task's row says until the user looks.
    fn end_turn(&mut self, task: &str, notice: Option<Notice>, outcome: Option<Outcome>) {
        let Some(live) = self.lives.get_mut(task) else {
            return;
        };
        live.approvals.clear();
        let Some(since) = live.working_since.take() else {
            return;
        };
        let seconds = u64::try_from(now() - since).unwrap_or_default();
        live.timeline.end_turn(seconds, notice);
        let seen = self.workspace.selected.as_deref() == Some(task) && app_is_active();
        if let Some(entry) = self.workspace.task_mut(task) {
            entry.updated_at = now();
            entry.unseen = outcome.filter(|_| !seen);
        }
        self.read_branches();
        self.save_items(task);
        self.save_workspace();
    }

    fn read_branches(&mut self) {
        self.branches = self
            .workspace
            .projects
            .iter()
            .filter_map(|project| Some((project.id.clone(), git::branch(&project.path)?)))
            .collect();
    }

    fn save_workspace(&self) {
        report_error(
            "save the workspace",
            self.store.save_workspace(&self.workspace),
        );
    }

    fn save_items(&self, task: &str) {
        if let Some(live) = self.lives.get(task) {
            report_error(
                "save a conversation",
                self.store.save_items(task, live.timeline.items()),
            );
        }
    }

    fn save(&self) {
        self.save_workspace();
        for (task, live) in &self.lives {
            if !live.timeline.is_empty() {
                self.save_items(task);
            }
        }
    }

    fn sidebar(&self) -> SidebarSnapshot {
        snapshot::sidebar(&self.workspace, &self.lives, &self.branches)
    }

    fn chat(&self) -> ChatSnapshot {
        snapshot::chat(
            &self.workspace,
            &self.lives,
            &self.branches,
            self.sidebar_shown,
        )
    }

    /// Sends the screens what changed.
    fn refresh(&mut self) {
        let (sidebar, chat) = (self.sidebar(), self.chat());
        let Some(screens) = &mut self.screens else {
            return;
        };
        if sidebar != screens.sent_sidebar {
            screens.sidebar.update(&sidebar);
            screens.sent_sidebar = sidebar;
        }
        if chat != screens.sent_chat {
            screens.chat.update(&changes(&screens.sent_chat, &chat));
            screens.sent_chat = chat;
        }
    }
}

/// `new` without the leading rows that the screen has from `old`.
fn changes(old: &ChatSnapshot, new: &ChatSnapshot) -> ChatSnapshot {
    let id = |chat: &ChatSnapshot| chat.task.as_ref().map(|task| task.id.clone());
    let keep = if id(old) == id(new) {
        same_start(&old.rows, &new.rows)
    } else {
        0
    };
    ChatSnapshot {
        keep: u32::try_from(keep).unwrap_or_default(),
        rows: new.rows[keep..].to_vec(),
        has_projects: new.has_projects,
        task: new.task.clone(),
        approvals: new.approvals.clone(),
        ..*new
    }
}

fn same_start(old: &[ChatRow], new: &[ChatRow]) -> usize {
    old.iter()
        .zip(new)
        .take_while(|(before, after)| before == after)
        .count()
}

fn app_is_active() -> bool {
    MainThreadMarker::new().is_some_and(|mtm| NSApplication::sharedApplication(mtm).isActive())
}

/// Bounces the Dock icon once, if another app is in front.
fn ask_for_attention() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm)
            .requestUserAttention(objc2_app_kit::NSRequestUserAttentionType::InformationalRequest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(rows: &[&str]) -> ChatSnapshot {
        ChatSnapshot {
            has_projects: true,
            task: None,
            keep: 0,
            rows: rows
                .iter()
                .zip(0..)
                .map(|(text, id)| ChatRow::User {
                    id,
                    text: (*text).to_owned(),
                })
                .collect(),
            approvals: Vec::new(),
            working_since: None,
            others_waiting: 0,
            sidebar_shown: true,
        }
    }

    #[test]
    fn only_changed_rows_are_sent() {
        let sent = changes(&chat(&["a", "b", "c"]), &chat(&["a", "b", "d", "e"]));
        assert_eq!((sent.keep, sent.rows.len()), (2, 2));
        let sent = changes(&chat(&["a", "b"]), &chat(&["a"]));
        assert_eq!((sent.keep, sent.rows.len()), (1, 0), "rows can go away");
    }
}
