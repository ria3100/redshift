// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The commands of the menu bar: which can be chosen, with what title and mark, and what they do.

use std::time::Instant;

use redshift_i18n::tr;
use redshift_protocol::contract::{
    Action, AgentMode, Decision, DelegationChoice, InquiryKey, LimitOffer, OnSessions, PickKind,
    PickedSessions, PutAwayKind, PutAwayNotice, QuestionSpot, SessionPlace, SidebarPlace,
    SidebarTab, SnoozeUntil, Step,
};
use redshift_protocol::message::{
    ErrandToStop, Menus, Named, ProjectOption, RedoKind, Selected, SelectedBot, Setup,
};

use crate::guard::{Guard, Target};
use crate::hosts::HostId;
use crate::put_away::can_undo;
use crate::questions::{Asked, Current};

/// As many sessions of the sidebar have a number, at most.
pub const NUMBERED: u8 = 9;

/// One of the app. Those that macOS answers are not here, nor is that for updates, which only the app
/// itself knows of.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    OpenLicenses,
    OpenHelp,
    ReportProblem,
    ShowLogs,
    OpenSettings,
    QuitAndStop,
    NewSession,
    NewSessionInFolder,
    NewSessionFromGithub,
    AddProject,
    NewSchedule,
    FindInChat,
    FindNext,
    FindPrevious,
    ToggleSidebar,
    ShowInbox,
    ShowProjects,
    ShowSchedules,
    ToggleChanges,
    TogglePull,
    ToggleTerminal,
    GoToMessage,
    NextWaiting,
    PreviousSession,
    NextSession,
    /// The one of that number from the top of the sidebar, counted from 1 to [`NUMBERED`].
    SessionAt(u8),
    Allow,
    Deny,
    GoToWaiting,
    Stop,
    StopErrand,
    ContinueRequest,
    ResumeQueue,
    SendNextQueued,
    ContinueCutOff,
    ResumeAfterLimit,
    DeclineResume,
    TryAtLimit,
    RenewConversation,
    AttachFiles,
    ChooseEffort,
    UndoStartingOver,
    UndoPutAway,
    PickAbove,
    PickBelow,
    LeavePicked,
    Take(Step),
    OpenPull,
    WatchPull,
    ResumeWatch,
    RetryWatch,
    PushAutomatically,
    Rename,
    MarkUnread,
    /// Or brings it back.
    Archive,
    Snooze(SnoozeUntil),
    EndSnooze,
    EditBot,
    ShowMemory,
    CopyFolder,
    Reveal,
    Delete,
    RunFirstOperation,
    /// One of the list, by its ID.
    RunOperation(String),
    NewTerminal,
    StopOperations,
    EditCommands,
    /// How the session works.
    Choose(Choice),
    LeaveRedo,
    DeclineWatch,
    /// Although its pull request was merged.
    KeepInList,
    /// One of a [`List`], by its ID.
    RemoveProject(HostId, String),
    RunAgain(String),
    QuoteRun(String),
    ShowErrand(String),
    /// In the session that the menu was about when it opened.
    OnQuestion(String, OnQuestion),
}

/// What can be done about the agent's questions.
#[derive(Debug, Clone, PartialEq)]
pub enum OnQuestion {
    Previous,
    Next,
    Take { at: QuestionSpot, choice: u32 },
    Answer(InquiryKey),
    Skip(InquiryKey),
}

impl OnQuestion {
    fn item(&self, session: &str, asked: Asked<'_>) -> Item {
        let is_enabled = match self {
            Self::Previous | Self::Next => asked.has_several(session),
            Self::Take { at, choice } => {
                return Item::enabled(asked.is_there(session, &at.of))
                    .marked(asked.is_taken(session, at, *choice));
            }
            Self::Answer(of) => asked.is_complete(session, of),
            Self::Skip(of) => asked.is_there(session, of),
        };
        Item::enabled(is_enabled)
    }

    fn action(&self, session: String) -> Action {
        match self.clone() {
            Self::Previous | Self::Next => Action::TurnToQuestion {
                session,
                forward: *self == Self::Next,
            },
            Self::Take { at, choice } => Action::TakeChoice {
                session,
                at,
                choice,
            },
            Self::Answer(of) => Action::SubmitAnswers {
                session,
                of: Some(of),
            },
            Self::Skip(InquiryKey { errand, inquiry }) => Action::AnswerQuestions {
                session,
                errand,
                inquiry,
                answers: None,
            },
        }
    }
}

/// One of a [`List`]. The IDs are those of the host.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    Agent(String),
    /// `None` is the default.
    Model(Option<String>),
    /// `None` is the default.
    Effort(Option<String>),
    Mode(AgentMode),
    Delegation(DelegationChoice),
    NewWorktree,
    /// Opens the list of branches that a worktree can start from.
    StartBranch,
    /// Opens the list of pull requests that it can start with.
    StartGithub,
    ProjectFolder,
}

/// A menu whose items depend on what there is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Operations,
    Agents,
    Models,
    Efforts,
    Modes,
    Delegation,
    Places,
    Projects,
    RunsAgain,
    RunsToQuote,
    Errands,
    /// The choices of the question that the keys are about, and what else can be done about it.
    Question,
}

/// One of the menu of a [`List`].
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// Says what those below are about.
    Title(String),
    Line,
    Item(String, Command),
}

/// What a host told of for the menus.
#[derive(Clone, Copy)]
pub struct OfHost<'a> {
    pub host: &'a HostId,
    /// The name of its machine, if it is another one.
    pub machine: Option<&'a str>,
    pub menus: &'a Menus,
}

/// What the menu of `list` has now.
pub fn rows(list: List, menus: &Menus, asked: Asked<'_>) -> Vec<Row> {
    if list == List::Question {
        return asked.current().map_or_else(Vec::new, question_rows);
    }
    let listed = listed(list, menus).into_iter();
    listed
        .map(|(title, command)| Row::Item(title, command))
        .collect()
}

fn question_rows(current: Current) -> Vec<Row> {
    let Current {
        session,
        spot,
        text,
        choices,
    } = current;
    let item = |title, reply| Row::Item(title, Command::OnQuestion(session.clone(), reply));
    let mut rows = vec![Row::Title(text)];
    rows.extend(choices.into_iter().zip(0..).map(|(label, choice)| {
        let at = spot.clone();
        item(label, OnQuestion::Take { at, choice })
    }));
    rows.extend([
        Row::Line,
        item(tr!("question-previous"), OnQuestion::Previous),
        item(tr!("question-next"), OnQuestion::Next),
        Row::Line,
        item(tr!("question-answer"), OnQuestion::Answer(spot.of.clone())),
        item(tr!("question-skip"), OnQuestion::Skip(spot.of)),
    ]);
    rows
}

/// The items of `list` now, by their titles.
fn listed(list: List, menus: &Menus) -> Vec<(String, Command)> {
    let Some(selected) = &menus.selected else {
        return Vec::new();
    };
    match list {
        List::Operations => named(&selected.operations, Command::RunOperation),
        List::RunsAgain => named(&selected.runs_again, Command::RunAgain),
        List::RunsToQuote => named(&selected.runs_to_quote, Command::QuoteRun),
        List::Errands => named(&selected.errands, Command::ShowErrand),
        list => {
            let choices = selected.setup.as_ref().map(|setup| choices(list, setup));
            let choices = choices.unwrap_or_default().into_iter();
            choices
                .map(|(title, choice)| (title, Command::Choose(choice)))
                .collect()
        }
    }
}

/// What the menu of [`List::Projects`] has now: those of all machines.
pub fn project_rows(all: &[OfHost<'_>]) -> Vec<Row> {
    all.iter().flat_map(projects).collect()
}

/// Two of the same name on a machine have their folders with them, as nothing may be asked before one
/// goes.
fn projects(of: &OfHost<'_>) -> Vec<Row> {
    let projects = &of.menus.projects;
    let title = |project: &ProjectOption| {
        let (name, path) = (&*project.name, &*project.path);
        let has_twin = projects.iter().filter(|other| other.name == name).count() > 1;
        match (of.machine, has_twin) {
            (None, false) => tr!("menu-project", name = name),
            (None, true) => tr!("menu-project-at", name = name, path = path),
            (Some(machine), false) => tr!("menu-project-on", name = name, machine = machine),
            (Some(machine), true) => {
                tr!(
                    "menu-project-on-at",
                    name = name,
                    machine = machine,
                    path = path
                )
            }
        }
    };
    let removes = |project: &ProjectOption| {
        let command = Command::RemoveProject(of.host.clone(), project.id.clone());
        Row::Item(title(project), command)
    };
    projects.iter().map(removes).collect()
}

/// Those after the first one of the same name have a number.
fn named(all: &[Named], command: fn(String) -> Command) -> Vec<(String, Command)> {
    let title = |place: usize| {
        let name = &all[place].name;
        let before = all[..place].iter().filter(|other| other.name == *name);
        match before.count() {
            0 => name.clone(),
            count => tr!("menu-numbered", name = name.clone(), number = count + 1),
        }
    };
    let all = all.iter().enumerate();
    all.map(|(place, it)| (title(place), command(it.id.clone())))
        .collect()
}

fn choices(list: List, setup: &Setup) -> Vec<(String, Choice)> {
    match list {
        List::Operations
        | List::Projects
        | List::RunsAgain
        | List::RunsToQuote
        | List::Errands
        | List::Question => Vec::new(),
        List::Agents => (setup.agents.iter())
            .map(|agent| (agent.name.clone(), Choice::Agent(agent.id.clone())))
            .collect(),
        List::Models if !setup.can_go_on => Vec::new(),
        List::Models => {
            let models = (setup.models.iter())
                .map(|model| (model.name.clone(), Choice::Model(Some(model.id.clone()))));
            let default = (tr!("model-default"), Choice::Model(None));
            std::iter::once(default).chain(models).collect()
        }
        List::Efforts if setup.efforts.is_empty() => Vec::new(),
        List::Efforts => {
            let efforts = (setup.efforts.iter())
                .map(|effort| (effort.name.clone(), Choice::Effort(Some(effort.id.clone()))));
            let default = (tr!("effort-default"), Choice::Effort(None));
            std::iter::once(default).chain(efforts).collect()
        }
        List::Modes => (setup.modes.iter())
            .map(|mode| (mode_title(mode), Choice::Mode(mode.clone())))
            .collect(),
        List::Delegation if setup.delegation.is_none() => Vec::new(),
        List::Delegation => vec![
            (
                tr!("delegation-off"),
                Choice::Delegation(DelegationChoice::Off),
            ),
            (
                tr!("delegation-auto"),
                Choice::Delegation(DelegationChoice::Auto),
            ),
            (
                tr!("delegation-always"),
                Choice::Delegation(DelegationChoice::Always),
            ),
        ],
        List::Places => vec![
            (tr!("place-worktree"), Choice::NewWorktree),
            (tr!("place-branch-choose"), Choice::StartBranch),
            (tr!("start-menu"), Choice::StartGithub),
            (tr!("place-folder"), Choice::ProjectFolder),
        ],
    }
}

fn mode_title(mode: &AgentMode) -> String {
    match mode {
        AgentMode::Ask => tr!("mode-ask"),
        AgentMode::AcceptEdits => tr!("mode-edits"),
        AgentMode::Auto => tr!("mode-auto"),
        AgentMode::Full => tr!("mode-full"),
    }
}

impl Choice {
    fn item(&self, setup: &Setup) -> Item {
        let (can, is_on) = match self {
            Self::Agent(id) => {
                let mut agents = setup.agents.iter();
                let can = agents.any(|agent| agent.id == *id && agent.can_be_chosen);
                (can, setup.agent == *id)
            }
            Self::Model(id) => (setup.can_go_on, setup.model == *id),
            Self::Effort(id) => (!setup.efforts.is_empty(), setup.effort == *id),
            Self::Mode(mode) => (setup.modes.contains(mode), setup.mode == *mode),
            Self::Delegation(choice) => {
                let current = setup.delegation.as_ref();
                let can = current.is_some() && setup.can_choose_delegation;
                (can, current == Some(choice))
            }
            Self::NewWorktree => (setup.can_choose_place, setup.place != SessionPlace::Folder),
            Self::StartBranch | Self::StartGithub => return Item::enabled(setup.can_choose_place),
            Self::ProjectFolder => (setup.can_choose_place, setup.place == SessionPlace::Folder),
        };
        Item::enabled(can).marked(is_on)
    }

    fn action(&self, session: String) -> Action {
        match self.clone() {
            Self::Agent(agent) => Action::SetAgent { session, agent },
            Self::Model(model) => Action::SetModel { session, model },
            Self::Effort(effort) => Action::SetEffort { session, effort },
            Self::Mode(mode) => Action::SetMode { session, mode },
            Self::Delegation(delegation) => Action::SetDelegation {
                session,
                delegation,
            },
            Self::NewWorktree | Self::ProjectFolder => Action::SetPlace {
                session,
                in_folder: *self == Self::ProjectFolder,
            },
            Self::StartGithub => Action::PickStart {
                session,
                kind: PickKind::Pulls,
                query: Some(String::new()),
            },
            Self::StartBranch => Action::ListBranches {
                session,
                query: Some(String::new()),
            },
        }
    }
}

/// What a menu item is to be like. `None` leaves it as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Item {
    pub is_enabled: bool,
    pub is_on: Option<bool>,
    pub title: Option<String>,
}

impl Item {
    fn enabled(is_enabled: bool) -> Self {
        Self {
            is_enabled,
            ..Self::default()
        }
    }

    fn marked(self, is_on: bool) -> Self {
        Self {
            is_on: Some(is_on),
            ..self
        }
    }

    fn titled(self, title: String) -> Self {
        Self {
            title: Some(title),
            ..self
        }
    }
}

/// What the items depend on.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    /// There is a connection with the host.
    pub is_open: bool,
    pub menus: &'a Menus,
    pub guard: &'a Guard,
    pub answering: &'a Answering,
    pub asked: Asked<'a>,
    /// The user works in a shell, where a text can be looked for too.
    pub is_in_shell: bool,
    pub around: Around,
    /// What was just put away, on any machine.
    pub put_away: Option<&'a PutAwayNotice>,
}

/// What the sidebar has besides the selected session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Around {
    /// That tab is chosen, and not the inbox. The schedules may be in its place.
    pub lists_projects: bool,
    /// Another session waits for the user.
    pub others_wait: bool,
    /// It shows another session.
    pub has_beside: bool,
    /// Whether the session of each number, from 1 on, can be opened.
    pub numbered: [bool; NUMBERED as usize],
    pub picks: Picks,
}

/// What is picked in the sidebar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Picks {
    /// It shows no sessions that could be.
    #[default]
    Unavailable,
    Nothing,
    Sessions(PickedSessions),
}

impl Picks {
    pub fn sessions(self) -> Option<PickedSessions> {
        match self {
            Self::Sessions(picked) => Some(picked),
            Self::Unavailable | Self::Nothing => None,
        }
    }
}

impl Around {
    /// What a command does to the picked sessions, or about which are picked.
    pub fn does(&self, command: &Command) -> Option<Action> {
        let what = match command {
            Command::PickAbove => return Some(Action::PickBeside { forward: false }),
            Command::PickBelow => return Some(Action::PickBeside { forward: true }),
            Command::LeavePicked => return Some(Action::LeavePicked),
            Command::MarkUnread => OnSessions::MarkUnread {},
            Command::Archive if self.picks.sessions()?.can_archive > 0 => OnSessions::Archive {},
            Command::Archive => OnSessions::Unarchive {},
            Command::Snooze(until) => OnSessions::Snooze {
                until: until.clone(),
            },
            Command::EndSnooze => OnSessions::EndSnooze {},
            Command::Delete => OnSessions::Delete {},
            _ => return None,
        };
        self.picks.sessions().map(|_| Action::DoToPicked { what })
    }
}

/// The approval that the menu answers which is open: the one that waited the longest when it opened.
/// One that comes up later is not what the user read.
#[derive(Default)]
pub struct Answering {
    target: Option<Target>,
}

impl Answering {
    pub fn opened(&mut self, guard: &Guard, now: Instant) {
        self.target = guard.oldest_answerable(now);
    }

    /// Answers it once.
    pub fn decide(&mut self, decision: Decision) -> Option<Action> {
        self.target.take().map(|target| target.decide(decision))
    }
}

pub fn item(command: &Command, seen: Seen<'_>) -> Item {
    if let Some(item) = item_of_any_host(command, seen) {
        return item;
    }
    if !seen.is_open {
        return Item::enabled(command.needs_no_host());
    }
    let menus = seen.menus;
    // Without a session, its items are as for one that nothing can be done with.
    let none = Selected::default();
    let selected = menus.selected.as_ref().unwrap_or(&none);
    let is_enabled = match command {
        Command::OpenLicenses
        | Command::OpenHelp
        | Command::ReportProblem
        | Command::ShowLogs
        | Command::OpenSettings
        | Command::QuitAndStop
        | Command::AddProject
        | Command::ToggleSidebar
        | Command::ToggleChanges
        | Command::TogglePull
        | Command::ToggleTerminal => true,
        Command::NewSession
        | Command::NewSessionInFolder
        | Command::NewSessionFromGithub
        | Command::NewSchedule => !menus.projects.is_empty(),
        Command::ShowInbox | Command::ShowProjects | Command::ShowSchedules => {
            return Item::enabled(true).marked(*command == shown_in_sidebar(seen));
        }
        Command::NextWaiting
        | Command::PreviousSession
        | Command::NextSession
        | Command::SessionAt(_)
        | Command::UndoPutAway
        | Command::PickAbove
        | Command::PickBelow
        | Command::LeavePicked => return Item::default(),
        Command::Allow | Command::Deny => seen.answering.target.is_some(),
        Command::GoToWaiting => seen.guard.has_waiting(),
        Command::FindInChat | Command::FindNext | Command::FindPrevious => {
            selected.can_find || seen.is_in_shell
        }
        Command::Stop => return stop_item(selected),
        Command::StopErrand => return stop_errand_item(selected),
        Command::ContinueRequest => selected.asks_to_go_on,
        Command::ResumeQueue => {
            return Item::enabled(selected.has_queue_on_hold).titled(queue_title(selected));
        }
        Command::SendNextQueued => selected.next_queued.is_some() && !seen.guard.is_composing(),
        Command::ContinueCutOff => selected.can_continue,
        Command::ResumeAfterLimit => {
            return Item::enabled(selected.limit_offer.is_some()).titled(limit_title(selected));
        }
        Command::DeclineResume => selected.can_decline_resume,
        Command::LeaveRedo => {
            return Item::enabled(selected.redo.is_some()).titled(redo_title(selected));
        }
        Command::DeclineWatch => selected.offers_watch,
        Command::KeepInList => selected.merged.is_some(),
        Command::RemoveProject(_, id) => can_remove(menus, id),
        Command::RunAgain(id) => has(&selected.runs_again, id),
        Command::QuoteRun(id) => has(&selected.runs_to_quote, id),
        Command::ShowErrand(id) => has(&selected.errands, id),
        Command::OnQuestion(session, reply) => return reply.item(session, seen.asked),
        Command::TryAtLimit => selected.can_try,
        Command::RenewConversation => selected.is_lost,
        Command::GoToMessage | Command::AttachFiles | Command::EditCommands => {
            menus.selected.is_some()
        }
        Command::ChooseEffort => can_choose_effort(selected),
        Command::UndoStartingOver => selected.can_undo,
        Command::Take(step) => selected.steps.contains(step),
        Command::OpenPull => selected.has_pull,
        Command::WatchPull => {
            return Item::enabled(selected.is_watched || selected.can_watch)
                .marked(selected.is_watched);
        }
        Command::ResumeWatch => selected.can_resume_watch,
        Command::RetryWatch => selected.can_retry_watch,
        Command::PushAutomatically => {
            return Item::enabled(selected.is_watched).marked(selected.pushes_itself);
        }
        Command::Rename => selected.can_rename,
        Command::MarkUnread | Command::Archive | Command::Snooze(_) | Command::EndSnooze => {
            return put_away_item(command, selected);
        }
        Command::EditBot | Command::ShowMemory => selected.bot.is_some(),
        Command::CopyFolder => selected.has_folder,
        Command::Reveal => selected.can_reveal,
        Command::Delete => {
            return Item::enabled(selected.can_delete).titled(tr!("menu-delete-session"));
        }
        Command::RunFirstOperation => {
            let has_first = !selected.operations.is_empty();
            return Item::enabled(has_first && selected.can_run).titled(run_title(selected));
        }
        Command::RunOperation(_) | Command::NewTerminal => selected.can_run,
        Command::StopOperations => !selected.runs.is_empty(),
        Command::Choose(choice) => return choice_item(selected, choice),
    };
    Item::enabled(is_enabled)
}

/// Of a command that can also be for all picked sessions.
fn put_away_item(command: &Command, selected: &Selected) -> Item {
    match command {
        Command::MarkUnread => {
            Item::enabled(selected.can_mark_unread).titled(tr!("attention-mark-unread"))
        }
        Command::Archive => Item::enabled(selected.is_archived || selected.can_archive)
            .titled(archive_title(selected)),
        Command::Snooze(until) => Item::enabled(selected.can_snooze).titled(snooze_title(until)),
        Command::EndSnooze => {
            Item::enabled(selected.is_snoozed).titled(tr!("attention-snooze-end"))
        }
        _ => Item::default(),
    }
}

/// Of a command that can be about another machine than the one in front.
fn item_of_any_host(command: &Command, seen: Seen<'_>) -> Option<Item> {
    let around = seen.around;
    let is_enabled = match command {
        Command::NextWaiting => around.others_wait,
        Command::PreviousSession | Command::NextSession => around.has_beside,
        Command::SessionAt(number) => {
            let place = usize::from(*number).checked_sub(1);
            place.and_then(|place| around.numbered.get(place)) == Some(&true)
        }
        Command::UndoPutAway => return Some(undo_item(seen.put_away)),
        command => return item_of_picked(command, around),
    };
    Some(Item::enabled(is_enabled))
}

/// Of a command that is about the picked sessions, if there are any.
fn item_of_picked(command: &Command, around: Around) -> Option<Item> {
    match command {
        Command::PickAbove | Command::PickBelow => {
            return Some(Item::enabled(around.picks != Picks::Unavailable));
        }
        Command::LeavePicked => return Some(Item::enabled(around.picks.sessions().is_some())),
        _ => {}
    }
    let picked = around.picks.sessions()?;
    let (count, title) = match command {
        Command::MarkUnread => {
            let count = picked.can_mark_unread;
            (count, tr!("sidebar-picked-mark-unread", count = count))
        }
        Command::Archive => match (picked.can_archive, picked.can_unarchive) {
            (0, count) if count > 0 => (count, tr!("sidebar-picked-unarchive", count = count)),
            (count, _) if picked.archive_stops => {
                (count, tr!("sidebar-picked-archive-stops", count = count))
            }
            (count, _) => (count, tr!("sidebar-picked-archive", count = count)),
        },
        Command::Snooze(until) => {
            let (count, time) = (picked.can_snooze, snooze_title(until));
            let title = tr!("sidebar-picked-snooze-until", time = time, count = count);
            (count, title)
        }
        Command::EndSnooze => {
            let count = picked.can_end_snooze;
            (count, tr!("sidebar-picked-snooze-end", count = count))
        }
        Command::Delete => {
            let count = picked.can_delete;
            (count, tr!("sidebar-picked-delete", count = count))
        }
        _ => return None,
    };
    Some(Item::enabled(count > 0).titled(title))
}

fn snooze_title(until: &SnoozeUntil) -> String {
    match until {
        SnoozeUntil::Hour => tr!("attention-snooze-hour"),
        SnoozeUntil::Tomorrow => tr!("attention-snooze-tomorrow"),
        SnoozeUntil::NextWeek => tr!("attention-snooze-week"),
        SnoozeUntil::Choose => tr!("attention-snooze-choose"),
    }
}

fn shown_in_sidebar(seen: Seen<'_>) -> Command {
    if seen.menus.shows_schedules {
        Command::ShowSchedules
    } else if seen.around.lists_projects {
        Command::ShowProjects
    } else {
        Command::ShowInbox
    }
}

fn choice_item(selected: &Selected, choice: &Choice) -> Item {
    let setup = selected.setup.as_ref();
    setup.map_or_else(Item::default, |setup| choice.item(setup))
}

fn can_choose_effort(selected: &Selected) -> bool {
    let setup = selected.setup.as_ref();
    setup.is_some_and(|setup| setup.can_go_on && !setup.efforts.is_empty())
}

fn has(all: &[Named], id: &str) -> bool {
    all.iter().any(|it| it.id == id)
}

fn redo_title(selected: &Selected) -> String {
    match selected.redo {
        Some(RedoKind::Undo) => tr!("rewind-undo-leave-menu"),
        Some(RedoKind::Message) | None => tr!("rewind-leave-menu"),
    }
}

fn stop_item(selected: &Selected) -> Item {
    let can_stop = selected.is_working && (!selected.is_stopping || selected.can_force_stop);
    Item::enabled(can_stop).titled(if selected.can_force_stop {
        tr!("chat-force-stop")
    } else {
        tr!("menu-stop")
    })
}

fn stop_errand_item(selected: &Selected) -> Item {
    let errand = selected.errand.as_ref();
    let is_bot = errand.is_some_and(|errand| !errand.is_worker);
    Item::enabled(errand.is_some()).titled(if is_bot {
        tr!("errand-stop-menu")
    } else {
        tr!("delegation-stop-menu")
    })
}

fn queue_title(selected: &Selected) -> String {
    if selected.queue_awaits_reset {
        tr!("menu-resume-queue-later")
    } else {
        tr!("menu-resume-queue")
    }
}

fn can_remove(menus: &Menus, project: &str) -> bool {
    let mut projects = menus.projects.iter();
    projects.any(|it| it.id == *project && it.can_be_removed)
}

fn undo_item(notice: Option<&PutAwayNotice>) -> Item {
    let offered = notice.filter(|it| can_undo(it));
    offered.map_or(Item::enabled(false), |offered| {
        Item::enabled(true).titled(match offered.kind {
            PutAwayKind::Archived => tr!("put-away-undo-archive"),
            PutAwayKind::Snoozed => tr!("put-away-undo-snooze"),
        })
    })
}

fn limit_title(selected: &Selected) -> String {
    match selected.limit_offer {
        Some(LimitOffer::Now) => tr!("limit-resume"),
        Some(LimitOffer::Again) => tr!("limit-try"),
        Some(LimitOffer::AfterReset) | None => tr!("limit-book"),
    }
}

fn archive_title(selected: &Selected) -> String {
    if selected.is_archived {
        tr!("attention-unarchive")
    } else if selected.archive_stops {
        tr!("attention-archive-stops")
    } else {
        tr!("attention-archive")
    }
}

fn run_title(selected: &Selected) -> String {
    match selected.operations.first() {
        Some(first) => tr!("operation-run-named", name = first.name.clone()),
        None => tr!("operation-run"),
    }
}

fn stop_errand(selected: &Selected) -> Vec<Action> {
    let stop = |errand: &ErrandToStop| Action::StopErrand {
        session: selected.session.clone(),
        errand: errand.id.clone(),
    };
    selected.errand.iter().map(stop).collect()
}

/// Denies nothing: what the agent may have come to ask meanwhile was not read.
fn send_next_queued(selected: &Selected) -> Vec<Action> {
    let send = |id: &String| Action::SendQueued {
        session: selected.session.clone(),
        id: id.clone(),
        denies: Vec::new(),
    };
    selected.next_queued.iter().map(send).collect()
}

impl Command {
    fn needs_no_host(&self) -> bool {
        matches!(
            self,
            Self::OpenLicenses | Self::OpenHelp | Self::ReportProblem | Self::ShowLogs
        )
    }

    /// Its result is in the window, which may be closed.
    pub fn shows_window(&self) -> bool {
        matches!(
            self,
            Self::NewSession
                | Self::NewSessionInFolder
                | Self::NewSessionFromGithub
                | Self::AddProject
                | Self::NewSchedule
                | Self::FindInChat
                | Self::FindNext
                | Self::FindPrevious
                | Self::ShowInbox
                | Self::ShowProjects
                | Self::ShowSchedules
                | Self::ToggleChanges
                | Self::TogglePull
                | Self::ToggleTerminal
                | Self::GoToMessage
                | Self::NextWaiting
                | Self::PreviousSession
                | Self::NextSession
                | Self::SessionAt(_)
                | Self::GoToWaiting
                | Self::AttachFiles
                | Self::ChooseEffort
                | Self::UndoStartingOver
                | Self::UndoPutAway
                | Self::RunFirstOperation
                | Self::RunOperation(_)
                | Self::NewTerminal
                | Self::EditCommands
                | Self::EditBot
                | Self::ShowMemory
                | Self::Choose(Choice::StartBranch | Choice::StartGithub)
                | Self::RemoveProject(..)
                | Self::RunAgain(_)
                | Self::QuoteRun(_)
                | Self::ShowErrand(_)
                | Self::OnQuestion(_, OnQuestion::Previous | OnQuestion::Next)
        )
    }

    /// What the host is to do for it, in this order: nothing if the window does it itself, or if it
    /// is about a session and none is selected.
    pub fn actions(&self, menus: &Menus, answering: &mut Answering) -> Vec<Action> {
        let action = match self {
            Self::OpenSettings => Action::OpenSettings { agent: None },
            Self::NewSession | Self::NewSessionInFolder => Action::NewSession {
                project: None,
                bot: None,
                in_folder: *self == Self::NewSessionInFolder,
            },
            Self::NewSessionFromGithub => Action::BeginFromGithub {},
            Self::AddProject => Action::AddProject,
            Self::RemoveProject(_, project) => Action::RemoveProject {
                project: project.clone(),
            },
            Self::NewSchedule => Action::EditSchedule { schedule: None },
            Self::ShowInbox => Action::ArrangeSidebar {
                tab: SidebarTab::Inbox,
            },
            Self::ShowProjects => Action::ArrangeSidebar {
                tab: SidebarTab::Projects,
            },
            Self::ShowSchedules => Action::ShowPlace {
                place: SidebarPlace::Schedules,
            },
            Self::NextWaiting => Action::NextWaiting,
            Self::PreviousSession | Self::NextSession => Action::SelectBeside {
                forward: *self == Self::NextSession,
            },
            Self::Allow => return answering.decide(Decision::Allow).into_iter().collect(),
            Self::Deny => return answering.decide(Decision::Deny).into_iter().collect(),
            Self::OnQuestion(session, reply) => reply.action(session.clone()),
            command => {
                let selected = menus.selected.as_ref();
                return selected.map_or_else(Vec::new, |selected| command.on_session(selected));
            }
        };
        vec![action]
    }

    fn on_session(&self, selected: &Selected) -> Vec<Action> {
        let session = selected.session.clone();
        let action = match self {
            Self::Stop if selected.can_force_stop => Action::ForceStop { session },
            Self::Stop => Action::Stop { session },
            Self::StopErrand => return stop_errand(selected),
            Self::ContinueRequest => Action::ContinueRequest { session },
            Self::ResumeQueue => Action::ResumeQueue { session },
            Self::SendNextQueued => return send_next_queued(selected),
            Self::ContinueCutOff => Action::ContinueCutOff { session },
            Self::ResumeAfterLimit => Action::ResumeAfterLimit { session },
            Self::DeclineResume => Action::CancelResume { session },
            Self::LeaveRedo => Action::CancelRedo { session },
            Self::DeclineWatch => Action::DeclineWatch { session },
            Self::KeepInList => {
                let Some(pull) = selected.merged else {
                    return Vec::new();
                };
                Action::KeepSession { session, pull }
            }
            Self::ShowErrand(errand) => Action::ShowErrand {
                session,
                errand: errand.clone(),
            },
            Self::TryAtLimit => Action::TryAtLimit { session },
            Self::RenewConversation => Action::RenewConversation { session },
            Self::AttachFiles => Action::ChooseFiles { session },
            Self::UndoStartingOver => Action::BeginUndo { session },
            Self::Take(step) => Action::TakeStep {
                session,
                step: *step,
            },
            Self::OpenPull => Action::OpenPull { session },
            Self::WatchPull => Action::SetWatch {
                session,
                on: !selected.is_watched,
            },
            Self::ResumeWatch => Action::ResumeWatch { session },
            Self::RetryWatch => Action::RetryWatch { session },
            Self::PushAutomatically => Action::SetAutoPush {
                session,
                on: !selected.pushes_itself,
            },
            Self::Rename => Action::AskToRename { session },
            Self::MarkUnread | Self::Archive | Self::Snooze(_) | Self::EndSnooze => {
                return self.on_attention(selected);
            }
            Self::EditBot | Self::ShowMemory => return self.on_bot(selected),
            Self::CopyFolder => Action::CopyFolder { session },
            Self::Reveal => Action::RevealSession { session },
            Self::Delete => Action::DeleteSession { session },
            Self::Choose(choice) => choice.action(session),
            Self::RunFirstOperation
            | Self::RunOperation(_)
            | Self::RunAgain(_)
            | Self::QuoteRun(_)
            | Self::NewTerminal
            | Self::StopOperations
            | Self::EditCommands => return self.on_runs(selected),
            // The window does these, or `actions` or the app did.
            Self::OpenLicenses
            | Self::OpenHelp
            | Self::ReportProblem
            | Self::ShowLogs
            | Self::OpenSettings
            | Self::QuitAndStop
            | Self::NewSession
            | Self::NewSessionInFolder
            | Self::NewSessionFromGithub
            | Self::AddProject
            | Self::RemoveProject(..)
            | Self::NewSchedule
            | Self::FindInChat
            | Self::FindNext
            | Self::FindPrevious
            | Self::ToggleSidebar
            | Self::ShowInbox
            | Self::ShowProjects
            | Self::ShowSchedules
            | Self::ToggleChanges
            | Self::TogglePull
            | Self::ToggleTerminal
            | Self::GoToMessage
            | Self::NextWaiting
            | Self::UndoPutAway
            | Self::PickAbove
            | Self::PickBelow
            | Self::LeavePicked
            | Self::PreviousSession
            | Self::NextSession
            | Self::SessionAt(_)
            | Self::Allow
            | Self::Deny
            | Self::GoToWaiting
            | Self::OnQuestion(..)
            | Self::ChooseEffort => return Vec::new(),
        };
        vec![action]
    }

    fn on_attention(&self, selected: &Selected) -> Vec<Action> {
        let session = selected.session.clone();
        let action = match self {
            Self::MarkUnread => Action::MarkUnread { session },
            Self::Archive => Action::SetArchived {
                session,
                on: !selected.is_archived,
            },
            Self::Snooze(until) => Action::Snooze {
                session,
                until: until.clone(),
            },
            Self::EndSnooze => Action::EndSnooze { session },
            _ => return Vec::new(),
        };
        vec![action]
    }

    /// As its card in the sidebar does.
    fn on_bot(&self, selected: &Selected) -> Vec<Action> {
        let action = |SelectedBot { project, bot }: SelectedBot| {
            if *self == Self::EditBot {
                Action::EditBot { project, bot }
            } else {
                Action::ShowMemory { project, bot }
            }
        };
        selected.bot.clone().map(action).into_iter().collect()
    }

    /// What runs in the session.
    fn on_runs(&self, selected: &Selected) -> Vec<Action> {
        let session = selected.session.clone();
        let action = match self {
            Self::RunFirstOperation => {
                let Some(first) = selected.operations.first() else {
                    return Vec::new();
                };
                let operation = first.id.clone();
                Action::RunOperation { session, operation }
            }
            Self::RunOperation(operation) => Action::RunOperation {
                session,
                operation: operation.clone(),
            },
            Self::NewTerminal => Action::NewShell { session },
            Self::StopOperations => {
                let stop = |run: &String| Action::StopRun {
                    session: session.clone(),
                    run: run.clone(),
                };
                return selected.runs.iter().map(stop).collect();
            }
            Self::EditCommands => Action::EditCommands {
                project: selected.project.clone(),
            },
            Self::RunAgain(run) => Action::RunAgain {
                session,
                run: run.clone(),
            },
            Self::QuoteRun(run) => Action::QuoteRun {
                session,
                run: run.clone(),
            },
            _ => return Vec::new(),
        };
        vec![action]
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use redshift_protocol::contract::{ApprovalKey, ComposePlace, EffortItem, ModelItem};
    use redshift_protocol::message::AgentOption;
    use serde_json::json;

    use super::*;
    use crate::drafts::Drafts;
    use crate::questions::{Inquiry, Questions};

    fn all() -> [Command; 86] {
        [
            Command::OpenLicenses,
            Command::OpenHelp,
            Command::ReportProblem,
            Command::ShowLogs,
            Command::OpenSettings,
            Command::QuitAndStop,
            Command::NewSession,
            Command::NewSessionInFolder,
            Command::NewSessionFromGithub,
            Command::AddProject,
            Command::NewSchedule,
            Command::FindInChat,
            Command::FindNext,
            Command::FindPrevious,
            Command::ToggleSidebar,
            Command::ShowInbox,
            Command::ShowProjects,
            Command::ShowSchedules,
            Command::ToggleChanges,
            Command::TogglePull,
            Command::ToggleTerminal,
            Command::GoToMessage,
            Command::NextWaiting,
            Command::PreviousSession,
            Command::NextSession,
            Command::SessionAt(1),
            Command::SessionAt(2),
            Command::SessionAt(3),
            Command::SessionAt(4),
            Command::SessionAt(5),
            Command::SessionAt(6),
            Command::SessionAt(7),
            Command::SessionAt(8),
            Command::SessionAt(9),
            Command::Allow,
            Command::Deny,
            Command::GoToWaiting,
            Command::Stop,
            Command::StopErrand,
            Command::ContinueRequest,
            Command::ResumeQueue,
            Command::SendNextQueued,
            Command::ContinueCutOff,
            Command::ResumeAfterLimit,
            Command::TryAtLimit,
            Command::RenewConversation,
            Command::AttachFiles,
            Command::ChooseEffort,
            Command::UndoStartingOver,
            Command::UndoPutAway,
            Command::PickAbove,
            Command::PickBelow,
            Command::LeavePicked,
            Command::Take(Step::Commit),
            Command::Take(Step::Push),
            Command::Take(Step::CreatePull),
            Command::Take(Step::FixChecks),
            Command::Take(Step::ResolveConflicts),
            Command::Take(Step::UpdateBranch),
            Command::OpenPull,
            Command::WatchPull,
            Command::ResumeWatch,
            Command::RetryWatch,
            Command::PushAutomatically,
            Command::Rename,
            Command::MarkUnread,
            Command::Archive,
            Command::Snooze(SnoozeUntil::Hour),
            Command::Snooze(SnoozeUntil::Tomorrow),
            Command::Snooze(SnoozeUntil::NextWeek),
            Command::Snooze(SnoozeUntil::Choose),
            Command::EndSnooze,
            Command::EditBot,
            Command::ShowMemory,
            Command::CopyFolder,
            Command::Reveal,
            Command::Delete,
            Command::RunFirstOperation,
            Command::RunOperation(String::new()),
            Command::NewTerminal,
            Command::StopOperations,
            Command::EditCommands,
            Command::DeclineResume,
            Command::LeaveRedo,
            Command::DeclineWatch,
            Command::KeepInList,
        ]
    }

    /// For a session that commands can run in, and if there are some.
    const RUN: &[Command] = &[Command::RunOperation(String::new()), Command::NewTerminal];
    const RUN_FIRST: &[Command] = &[
        Command::RunFirstOperation,
        Command::RunOperation(String::new()),
        Command::NewTerminal,
    ];

    const OF_BOT: &[Command] = &[Command::EditBot, Command::ShowMemory];

    /// Those that can be chosen whenever there is a connection.
    const ALWAYS: [Command; 14] = [
        Command::OpenLicenses,
        Command::OpenHelp,
        Command::ReportProblem,
        Command::ShowLogs,
        Command::OpenSettings,
        Command::QuitAndStop,
        Command::AddProject,
        Command::ToggleSidebar,
        Command::ShowInbox,
        Command::ShowProjects,
        Command::ShowSchedules,
        Command::ToggleChanges,
        Command::TogglePull,
        Command::ToggleTerminal,
    ];

    #[derive(Default)]
    struct Trial {
        is_closed: bool,
        menus: Menus,
        guard: Guard,
        answering: Answering,
        questions: Questions,
        drafts: Drafts,
        is_in_shell: bool,
        around: Around,
        put_away: Option<PutAwayNotice>,
    }

    impl Trial {
        fn with(change: impl FnOnce(&mut Selected)) -> Self {
            let mut trial = Self::default();
            change(trial.menus.selected.insert(Selected::default()));
            trial
        }

        fn item(&self, command: &Command) -> Item {
            let seen = Seen {
                is_open: !self.is_closed,
                menus: &self.menus,
                guard: &self.guard,
                answering: &self.answering,
                asked: self.asked(),
                is_in_shell: self.is_in_shell,
                around: self.around,
                put_away: self.put_away.as_ref(),
            };
            item(command, seen)
        }

        fn asked(&self) -> Asked<'_> {
            Asked {
                questions: &self.questions,
                drafts: &self.drafts,
            }
        }

        /// The menu of the question, as `shown` has it, with `#` for the title.
        fn question(&self) -> Vec<String> {
            let rows = rows(List::Question, &self.menus, self.asked()).into_iter();
            rows.map(|row| match row {
                Row::Title(title) => format!("#{title}"),
                Row::Line => "-".into(),
                Row::Item(title, command) => mark(&title, &self.item(&command)),
            })
            .collect()
        }

        /// Chooses the item at `at` of that menu, and returns what the host or the screen is to do.
        fn choose(&self, at: usize) -> Vec<serde_json::Value> {
            let Row::Item(_, command) =
                rows(List::Question, &self.menus, self.asked()).swap_remove(at)
            else {
                panic!("no item at {at}");
            };
            acts(&command, &self.menus)
        }

        fn title(&self, command: &Command) -> String {
            self.item(command).title.unwrap()
        }

        /// Those that can be chosen besides [`ALWAYS`].
        fn enabled(&self) -> Vec<Command> {
            let can = |command: &Command| self.item(command).is_enabled;
            assert!(ALWAYS.iter().all(can));
            let mut others = all().to_vec();
            others.retain(|command| can(command) && !ALWAYS.contains(command));
            others
        }

        /// The chat shows these approvals, and they are in view.
        fn wait(&mut self, approvals: &[&str], now: Instant) {
            let items: Vec<_> = approvals.iter().map(|id| json!({ "id": id })).collect();
            let chat = json!({
                "session": { "id": "s" },
                "approvals": items,
                "inquiries": [],
                "comments": 0,
                "quotes": [],
                "attachments": [],
            });
            self.guard.show(serde_json::from_value(chat).unwrap(), now);
            for id in approvals {
                let approval = ApprovalKey {
                    errand: None,
                    approval: (*id).to_owned(),
                };
                self.guard.see("s", approval, true, now);
            }
        }
    }

    fn decision(approval: &str, decision: Decision) -> Action {
        Action::Decide {
            session: "s".into(),
            errand: None,
            approval: approval.into(),
            decision,
        }
    }

    #[test]
    fn without_a_connection_only_what_is_not_about_the_host_can_be_chosen() {
        let mut trial = Trial::with(|it| {
            it.can_find = true;
            it.is_watched = true;
            it.is_archived = true;
        });
        trial.menus.projects = projects();
        trial.is_closed = true;
        for command in &all() {
            let needs_none = [
                Command::OpenLicenses,
                Command::OpenHelp,
                Command::ReportProblem,
                Command::ShowLogs,
            ];
            let expected = Item::enabled(needs_none.contains(command));
            assert_eq!(trial.item(command), expected, "{command:?}");
        }
    }

    #[test]
    fn a_text_can_be_looked_for_in_a_shell_without_a_conversation() {
        let mut trial = Trial {
            is_in_shell: true,
            ..Trial::default()
        };
        assert_eq!(
            trial.enabled(),
            [
                Command::FindInChat,
                Command::FindNext,
                Command::FindPrevious,
            ]
        );
        trial.is_closed = true;
        assert!(!trial.item(&Command::FindInChat).is_enabled);
    }

    fn put_away(kind: PutAwayKind, left: Option<u32>) -> PutAwayNotice {
        PutAwayNotice {
            id: "u".into(),
            kind,
            count: 1,
            stopped: false,
            kept: 0,
            left,
        }
    }

    #[test]
    fn what_was_put_away_is_undone_by_its_name() {
        let mut trial = Trial::default();
        for (kind, title) in [
            (PutAwayKind::Archived, tr!("put-away-undo-archive")),
            (PutAwayKind::Snoozed, tr!("put-away-undo-snooze")),
        ] {
            trial.put_away = Some(put_away(kind, None));
            assert_eq!(trial.item(&Command::UndoPutAway).title, Some(title));
        }
        trial.put_away = Some(put_away(PutAwayKind::Archived, Some(1)));
        assert!(
            !trial.item(&Command::UndoPutAway).is_enabled,
            "it was undone"
        );
    }

    #[test]
    fn what_the_window_shows_enables_these() {
        type Case = (fn(&mut Menus), &'static [Command]);
        let cases: [Case; 3] = [
            (|_| {}, &[]),
            (
                |it| it.projects = projects(),
                &[
                    Command::NewSession,
                    Command::NewSessionInFolder,
                    Command::NewSessionFromGithub,
                    Command::NewSchedule,
                ],
            ),
            (|it| it.shows_schedules = true, &[]),
        ];
        for (index, (change, expected)) in cases.into_iter().enumerate() {
            let mut trial = Trial::default();
            change(&mut trial.menus);
            assert_eq!(trial.enabled(), expected, "case {index}");
        }
    }

    const OF_ANY_SESSION: [Command; 3] = [
        Command::GoToMessage,
        Command::AttachFiles,
        Command::EditCommands,
    ];

    #[test]
    fn each_thing_that_the_session_can_do_enables_its_commands() {
        type Case = (fn(&mut Selected), &'static [Command]);
        let cases: [Case; 44] = [
            (|_| {}, &[]),
            (
                |it| it.can_find = true,
                &[
                    Command::FindInChat,
                    Command::FindNext,
                    Command::FindPrevious,
                ],
            ),
            (|it| it.is_working = true, &[Command::Stop]),
            (|it| (it.is_working, it.is_stopping) = (true, true), &[]),
            (
                |it| (it.is_working, it.is_stopping, it.can_force_stop) = (true, true, true),
                &[Command::Stop],
            ),
            (|it| it.can_force_stop = true, &[]),
            (|it| it.has_queue_on_hold = true, &[Command::ResumeQueue]),
            (|it| it.can_decline_resume = true, &[Command::DeclineResume]),
            (
                |it| it.redo = Some(RedoKind::Message),
                &[Command::LeaveRedo],
            ),
            (|it| it.redo = Some(RedoKind::Undo), &[Command::LeaveRedo]),
            (|it| it.offers_watch = true, &[Command::DeclineWatch]),
            (|it| it.merged = Some(3), &[Command::KeepInList]),
            (
                |it| it.next_queued = Some("q".into()),
                &[Command::SendNextQueued],
            ),
            (
                |it| it.limit_offer = Some(LimitOffer::AfterReset),
                &[Command::ResumeAfterLimit],
            ),
            (|it| it.can_try = true, &[Command::TryAtLimit]),
            (|it| it.can_continue = true, &[Command::ContinueCutOff]),
            (|it| it.errand = Some(errand(true)), &[Command::StopErrand]),
            (|it| it.asks_to_go_on = true, &[Command::ContinueRequest]),
            (|it| it.is_lost = true, &[Command::RenewConversation]),
            (|it| it.can_undo = true, &[Command::UndoStartingOver]),
            (|it| it.operations = operations(), &[]),
            (|it| it.can_run = true, RUN),
            (
                |it| (it.operations, it.can_run) = (operations(), true),
                RUN_FIRST,
            ),
            (|it| it.runs = vec!["r".into()], &[Command::StopOperations]),
            (|it| it.can_delete = true, &[Command::Delete]),
            (|it| it.is_archived = true, &[Command::Archive]),
            (|it| it.can_archive = true, &[Command::Archive]),
            (|it| it.archive_stops = true, &[]),
            (|it| it.can_rename = true, &[Command::Rename]),
            (|it| it.can_mark_unread = true, &[Command::MarkUnread]),
            (|it| it.queue_awaits_reset = true, &[]),
            (|it| it.bot = Some(bot()), OF_BOT),
            (|it| it.has_folder = true, &[Command::CopyFolder]),
            (|it| it.can_reveal = true, &[Command::Reveal]),
            (|it| it.is_snoozed = true, &[Command::EndSnooze]),
            (
                |it| it.can_snooze = true,
                &[
                    Command::Snooze(SnoozeUntil::Hour),
                    Command::Snooze(SnoozeUntil::Tomorrow),
                    Command::Snooze(SnoozeUntil::NextWeek),
                    Command::Snooze(SnoozeUntil::Choose),
                ],
            ),
            (
                |it| it.is_watched = true,
                &[Command::WatchPull, Command::PushAutomatically],
            ),
            (|it| it.can_watch = true, &[Command::WatchPull]),
            (|it| it.pushes_itself = true, &[]),
            (|it| it.can_resume_watch = true, &[Command::ResumeWatch]),
            (|it| it.can_retry_watch = true, &[Command::RetryWatch]),
            (|it| it.has_pull = true, &[Command::OpenPull]),
            (
                |it| it.steps = vec![Step::Commit, Step::FixChecks],
                &[Command::Take(Step::Commit), Command::Take(Step::FixChecks)],
            ),
            (
                |it| it.steps = vec![Step::Push, Step::CreatePull, Step::ResolveConflicts],
                &[
                    Command::Take(Step::Push),
                    Command::Take(Step::CreatePull),
                    Command::Take(Step::ResolveConflicts),
                ],
            ),
        ];
        for (index, (change, expected)) in cases.into_iter().enumerate() {
            let mut enabled = Trial::with(change).enabled();
            for command in OF_ANY_SESSION {
                let at = enabled.iter().position(|it| *it == command);
                enabled.remove(at.unwrap());
            }
            assert_eq!(enabled, expected, "case {index}");
        }
    }

    fn projects() -> Vec<ProjectOption> {
        ["one", "two"]
            .map(|id| ProjectOption {
                id: id.into(),
                name: id.into(),
                path: format!("~/{id}"),
                can_be_removed: true,
            })
            .into()
    }

    fn bot() -> SelectedBot {
        SelectedBot {
            project: Some("p".into()),
            bot: "b".into(),
        }
    }

    fn errand(is_worker: bool) -> ErrandToStop {
        let id = "e".into();
        ErrandToStop { id, is_worker }
    }

    fn operations() -> Vec<Named> {
        ["Test", "Build"]
            .map(|name| Named {
                id: name.to_lowercase(),
                name: name.into(),
            })
            .into()
    }

    #[test]
    fn marks_show_what_is_on() {
        let marked = |trial: &Trial| {
            let mut marks = Vec::new();
            for command in &all() {
                if let Some(is_on) = trial.item(command).is_on {
                    marks.push((command.clone(), is_on));
                }
            }
            marks
        };
        let marks = |shown: Command, watch, push| {
            [
                (Command::ShowInbox, shown == Command::ShowInbox),
                (Command::ShowProjects, shown == Command::ShowProjects),
                (Command::ShowSchedules, shown == Command::ShowSchedules),
                (Command::WatchPull, watch),
                (Command::PushAutomatically, push),
            ]
        };
        let mut trial = Trial::default();
        assert_eq!(marked(&trial), marks(Command::ShowInbox, false, false));
        trial.around.lists_projects = true;
        assert_eq!(marked(&trial), marks(Command::ShowProjects, false, false));
        trial.menus.shows_schedules = true;
        assert_eq!(marked(&trial), marks(Command::ShowSchedules, false, false));
        let watched = Trial::with(|it| it.is_watched = true);
        assert_eq!(marked(&watched), marks(Command::ShowInbox, true, false));
        let pushes = Trial::with(|it| it.pushes_itself = true);
        assert_eq!(marked(&pushes), marks(Command::ShowInbox, false, true));
    }

    #[test]
    fn titles_say_what_the_command_does_now() {
        type Case = (fn(&mut Selected), Command, String);
        let run = tr!("operation-run-named", name = "Test");
        let cases: [Case; 18] = [
            (|_| {}, Command::Stop, tr!("menu-stop")),
            (|_| {}, Command::StopErrand, tr!("delegation-stop-menu")),
            (
                |it| it.errand = Some(errand(true)),
                Command::StopErrand,
                tr!("delegation-stop-menu"),
            ),
            (
                |it| it.errand = Some(errand(false)),
                Command::StopErrand,
                tr!("errand-stop-menu"),
            ),
            (
                |it| it.can_force_stop = true,
                Command::Stop,
                tr!("chat-force-stop"),
            ),
            (|_| {}, Command::ResumeQueue, tr!("menu-resume-queue")),
            (
                |it| it.queue_awaits_reset = true,
                Command::ResumeQueue,
                tr!("menu-resume-queue-later"),
            ),
            (|_| {}, Command::ResumeAfterLimit, tr!("limit-book")),
            (
                |it| it.limit_offer = Some(LimitOffer::AfterReset),
                Command::ResumeAfterLimit,
                tr!("limit-book"),
            ),
            (
                |it| it.limit_offer = Some(LimitOffer::Now),
                Command::ResumeAfterLimit,
                tr!("limit-resume"),
            ),
            (
                |it| it.limit_offer = Some(LimitOffer::Again),
                Command::ResumeAfterLimit,
                tr!("limit-try"),
            ),
            (|_| {}, Command::LeaveRedo, tr!("rewind-leave-menu")),
            (
                |it| it.redo = Some(RedoKind::Undo),
                Command::LeaveRedo,
                tr!("rewind-undo-leave-menu"),
            ),
            (|_| {}, Command::Archive, tr!("attention-archive")),
            (
                |it| it.archive_stops = true,
                Command::Archive,
                tr!("attention-archive-stops"),
            ),
            (
                |it| (it.is_archived, it.archive_stops) = (true, true),
                Command::Archive,
                tr!("attention-unarchive"),
            ),
            (|_| {}, Command::RunFirstOperation, tr!("operation-run")),
            (
                |it| it.operations = operations(),
                Command::RunFirstOperation,
                run,
            ),
        ];
        for (change, command, title) in cases {
            assert_eq!(Trial::with(change).title(&command), title);
        }
        let trial = Trial::default();
        let mut titled = all().to_vec();
        titled.retain(|command| trial.item(command).title.is_some());
        let expected = [
            Command::Stop,
            Command::StopErrand,
            Command::ResumeQueue,
            Command::ResumeAfterLimit,
            Command::MarkUnread,
            Command::Archive,
            Command::Snooze(SnoozeUntil::Hour),
            Command::Snooze(SnoozeUntil::Tomorrow),
            Command::Snooze(SnoozeUntil::NextWeek),
            Command::Snooze(SnoozeUntil::Choose),
            Command::EndSnooze,
            Command::Delete,
            Command::RunFirstOperation,
            Command::LeaveRedo,
        ];
        assert_eq!(titled, expected);
    }

    #[test]
    fn a_menu_answers_only_the_approval_that_was_there_when_it_opened() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let answers = [Command::Allow, Command::Deny];
        let mut trial = Trial::default();
        trial.answering.opened(&trial.guard, at(0));
        assert_eq!(trial.enabled(), []);

        trial.wait(&["a"], at(0));
        assert_eq!(trial.enabled(), [Command::GoToWaiting], "it opened before");
        assert_eq!(trial.answering.decide(Decision::Allow), None);
        trial.answering.opened(&trial.guard, at(599));
        assert_eq!(trial.enabled(), [Command::GoToWaiting], "just came up");
        trial.answering.opened(&trial.guard, at(600));
        assert!(answers.iter().all(|it| trial.item(it).is_enabled));

        // Answered elsewhere, and another came up, while the menu is open.
        trial.wait(&["b"], at(700));
        let answer = trial.answering.decide(Decision::Deny);
        assert_eq!(answer, Some(decision("a", Decision::Deny)));
        assert_eq!(trial.answering.decide(Decision::Deny), None, "only once");

        trial.answering.opened(&trial.guard, at(1300));
        let answer = trial.answering.decide(Decision::Allow);
        assert_eq!(answer, Some(decision("b", Decision::Allow)));
    }

    #[test]
    fn a_menu_that_opens_again_forgets_the_approval_of_before() {
        let start = Instant::now();
        let later = start + Duration::from_secs(1);
        let mut trial = Trial::default();
        trial.wait(&["a"], start);
        trial.answering.opened(&trial.guard, later);
        trial.wait(&[], later);
        trial.answering.opened(&trial.guard, later);
        assert_eq!(trial.enabled(), []);
        assert_eq!(trial.answering.decide(Decision::Allow), None);
    }

    fn acts(command: &Command, menus: &Menus) -> Vec<serde_json::Value> {
        let actions = command.actions(menus, &mut Answering::default());
        actions
            .iter()
            .map(|it| serde_json::to_value(it).unwrap())
            .collect()
    }

    #[test]
    fn a_command_does_what_its_title_and_mark_say() {
        type Case = (fn(&mut Selected), Command, serde_json::Value);
        let cases: [Case; 10] = [
            (|_| {}, Command::Stop, json!({ "type": "stop" })),
            (
                |it| it.can_force_stop = true,
                Command::Stop,
                json!({ "type": "forceStop" }),
            ),
            (
                |_| {},
                Command::ResumeAfterLimit,
                json!({ "type": "resumeAfterLimit" }),
            ),
            (
                |it| it.merged = Some(3),
                Command::KeepInList,
                json!({ "type": "keepSession", "pull": 3 }),
            ),
            (
                |_| {},
                Command::WatchPull,
                json!({ "type": "setWatch", "on": true }),
            ),
            (
                |it| it.is_watched = true,
                Command::WatchPull,
                json!({ "type": "setWatch", "on": false }),
            ),
            (
                |_| {},
                Command::PushAutomatically,
                json!({ "type": "setAutoPush", "on": true }),
            ),
            (
                |it| it.pushes_itself = true,
                Command::PushAutomatically,
                json!({ "type": "setAutoPush", "on": false }),
            ),
            (
                |_| {},
                Command::Archive,
                json!({ "type": "setArchived", "on": true }),
            ),
            (
                |it| it.is_archived = true,
                Command::Archive,
                json!({ "type": "setArchived", "on": false }),
            ),
        ];
        for (change, command, mut expected) in cases {
            let mut trial = Trial::with(change);
            trial.menus.selected.as_mut().unwrap().session = "s".into();
            expected["session"] = json!("s");
            assert_eq!(acts(&command, &trial.menus), [expected], "{command:?}");
        }
    }

    #[test]
    fn the_first_queued_message_is_sent_without_denying_or_composing() {
        let mut trial = Trial::with(|it| {
            it.session = "s".into();
            it.next_queued = Some("q".into());
        });
        let sends = json!({ "type": "sendQueued", "session": "s", "id": "q", "denies": [] });
        assert_eq!(acts(&Command::SendNextQueued, &trial.menus), [sends]);
        for place in [ComposePlace::Message, ComposePlace::Comment] {
            for on in [true, false] {
                let spot = ("s".to_owned(), place);
                trial.guard.compose(spot, on, Instant::now());
                let can_send = trial.item(&Command::SendNextQueued).is_enabled;
                assert_eq!(can_send, !on, "{place:?}");
            }
        }
    }

    #[test]
    fn commands_run_and_stop_by_their_ids() {
        let trial = Trial::with(|it| {
            it.session = "s".into();
            it.project = "p".into();
            it.operations = operations();
            it.runs = vec!["1".into(), "2".into()];
            it.errand = Some(errand(true));
        });
        let run = |id| json!({ "type": "runOperation", "session": "s", "operation": id });
        let stop = |id| json!({ "type": "stopRun", "session": "s", "run": id });
        let acts = |command| acts(&command, &trial.menus);
        assert_eq!(acts(Command::RunFirstOperation), [run("test")]);
        assert_eq!(acts(Command::RunOperation("build".into())), [run("build")]);
        assert_eq!(acts(Command::StopOperations), [stop("1"), stop("2")]);
        let stops = json!({ "type": "stopErrand", "session": "s", "errand": "e" });
        assert_eq!(acts(Command::StopErrand), [stops]);
        let edits = json!({ "type": "editCommands", "project": "p" });
        assert_eq!(acts(Command::EditCommands), [edits]);
    }

    #[test]
    fn a_number_can_be_chosen_only_if_its_session_can_be_opened() {
        let mut trial = Trial::default();
        trial.around.numbered[0] = true;
        trial.around.numbered[2] = true;
        let can = |number| trial.item(&Command::SessionAt(number)).is_enabled;
        let all = [0, 1, 2, 3, NUMBERED, NUMBERED + 1].map(can);
        assert_eq!(all, [false, true, false, true, false, false]);
    }

    #[test]
    fn the_user_can_leave_a_session_whose_host_is_away() {
        let mut trial = Trial {
            is_closed: true,
            ..Trial::default()
        };
        trial.around.others_wait = true;
        trial.around.has_beside = true;
        trial.put_away = Some(put_away(PutAwayKind::Archived, None));
        for command in [
            Command::NextWaiting,
            Command::PreviousSession,
            Command::NextSession,
            Command::UndoPutAway,
        ] {
            assert!(trial.item(&command).is_enabled, "{command:?}");
        }
    }

    #[test]
    fn the_bot_is_that_of_the_session() {
        let mut trial = Trial::with(|it| it.bot = Some(bot()));
        let does = |kind| json!({ "type": kind, "project": "p", "bot": "b" });
        assert_eq!(acts(&Command::EditBot, &trial.menus), [does("editBot")]);
        let shows = acts(&Command::ShowMemory, &trial.menus);
        assert_eq!(shows, [does("showMemory")]);
        trial.menus.selected.as_mut().unwrap().bot = None;
        let none: [serde_json::Value; 0] = [];
        for command in OF_BOT {
            assert_eq!(acts(command, &trial.menus), none);
        }
    }

    #[test]
    fn each_command_does_something_else() {
        let trial = Trial::with(|it| {
            it.operations = operations();
            it.runs = vec!["1".into()];
            it.errand = Some(errand(true));
            it.bot = Some(bot());
            it.merged = Some(3);
            it.next_queued = Some("q".into());
        });
        let mut silent = Vec::new();
        let mut done = Vec::new();
        for command in all() {
            let acts = acts(&command, &trial.menus);
            if acts.is_empty() {
                silent.push(command);
            } else {
                assert!(!done.contains(&acts), "{command:?} does {acts:?}");
                done.push(acts);
            }
        }
        // The window or the app does these, or no approval waits.
        let expected = [
            Command::OpenLicenses,
            Command::OpenHelp,
            Command::ReportProblem,
            Command::ShowLogs,
            Command::QuitAndStop,
            Command::FindInChat,
            Command::FindNext,
            Command::FindPrevious,
            Command::ToggleSidebar,
            Command::ToggleChanges,
            Command::TogglePull,
            Command::ToggleTerminal,
            Command::GoToMessage,
            Command::SessionAt(1),
            Command::SessionAt(2),
            Command::SessionAt(3),
            Command::SessionAt(4),
            Command::SessionAt(5),
            Command::SessionAt(6),
            Command::SessionAt(7),
            Command::SessionAt(8),
            Command::SessionAt(9),
            Command::Allow,
            Command::Deny,
            Command::GoToWaiting,
            Command::ChooseEffort,
            Command::UndoPutAway,
            Command::PickAbove,
            Command::PickBelow,
            Command::LeavePicked,
        ];
        assert_eq!(silent, expected);
    }

    #[test]
    fn without_a_session_nothing_is_done_to_one() {
        let menus = Menus::default();
        let mut others = all().to_vec();
        others.retain(|command| !acts(command, &menus).is_empty());
        let expected = [
            Command::OpenSettings,
            Command::NewSession,
            Command::NewSessionInFolder,
            Command::NewSessionFromGithub,
            Command::AddProject,
            Command::NewSchedule,
            Command::ShowInbox,
            Command::ShowProjects,
            Command::ShowSchedules,
            Command::NextWaiting,
            Command::PreviousSession,
            Command::NextSession,
        ];
        assert_eq!(others, expected);
    }

    fn setup() -> Setup {
        let named = |name: &str| (name.to_lowercase(), name.to_owned());
        let model = |name| {
            let (id, name) = named(name);
            ModelItem { id, name }
        };
        let effort = |name| {
            let (id, name) = named(name);
            EffortItem { id, name }
        };
        let agent = |name, can_be_chosen| {
            let (id, name) = named(name);
            AgentOption {
                id,
                name,
                can_be_chosen,
            }
        };
        Setup {
            agent: "one".into(),
            agents: vec![
                agent("One", true),
                agent("Two", true),
                agent("Three", false),
            ],
            can_go_on: true,
            model: Some("small".into()),
            models: vec![model("Small"), model("Large")],
            effort: None,
            efforts: vec![effort("Low"), effort("High")],
            mode: AgentMode::Auto,
            modes: vec![AgentMode::Ask, AgentMode::Auto, AgentMode::Full],
            delegation: Some(DelegationChoice::Auto),
            can_choose_delegation: true,
            place: SessionPlace::NewWorktree,
            can_choose_place: true,
        }
    }

    #[test]
    fn the_efforts_open_by_their_keys_where_the_chat_shows_them() {
        let can_open = |change: fn(&mut Setup)| {
            let mut setup = setup();
            change(&mut setup);
            let trial = Trial::with(|it| it.setup = Some(setup));
            trial.item(&Command::ChooseEffort).is_enabled
        };
        assert!(can_open(|_| {}));
        assert!(!can_open(|it| it.efforts.clear()));
        assert!(!can_open(|it| it.can_go_on = false));
    }

    const CHOICES: [List; 6] = [
        List::Agents,
        List::Models,
        List::Efforts,
        List::Modes,
        List::Delegation,
        List::Places,
    ];

    /// The titles of a list, with `*` for the mark and in brackets if they cannot be chosen.
    fn shown(list: List, change: impl FnOnce(&mut Setup)) -> Vec<String> {
        let mut setup = setup();
        change(&mut setup);
        let trial = Trial::with(|it| it.setup = Some(setup));
        let listed = listed(list, &trial.menus).into_iter();
        listed
            .map(|(title, command)| {
                let item = trial.item(&command);
                assert_eq!(item.title, None, "it would replace {title}");
                mark(&title, &item)
            })
            .collect()
    }

    fn mark(title: &str, item: &Item) -> String {
        let mark = if item.is_on == Some(true) { "*" } else { "" };
        if item.is_enabled {
            format!("{mark}{title}")
        } else {
            format!("({mark}{title})")
        }
    }

    #[test]
    fn the_menu_has_the_question_that_the_keys_are_about() {
        let mut trial = Trial::with(|it| it.session = "s".into());
        assert_eq!(trial.question(), [""; 0]);
        let asks = |questions: &[(usize, bool)]| vec![Inquiry::new("q", None, questions)];
        trial.questions.show(Some("s"), asks(&[(2, false)]));
        let rest = [
            "-",
            "(Previous Question)",
            "(Next Question)",
            "-",
            "(Answer)",
            "Skip",
        ];
        assert_eq!(trial.question(), [&["#q?", "1", "2"], &rest[..]].concat());
        let spot = json!({ "of": { "errand": null, "inquiry": "q" }, "question": 0 });
        let take = json!({ "type": "takeChoice", "session": "s", "at": spot, "choice": 1 });
        assert_eq!(trial.choose(2), [take]);
        let skip = json!({
            "type": "answerQuestions", "session": "s", "errand": null, "inquiry": "q",
            "answers": null,
        });
        assert_eq!(trial.choose(8), [skip]);

        let writing = trial.questions.pick("s", 2, &trial.drafts).unwrap();
        trial.drafts.write("s", writing);
        assert_eq!(trial.question()[..3], ["#q?", "1", "*2"]);
        assert_eq!(trial.question()[7], "Answer");
        let of = &spot["of"];
        let answer = json!({ "type": "submitAnswers", "session": "s", "of": of });
        assert_eq!(trial.choose(7), [answer]);

        trial
            .questions
            .show(Some("s"), asks(&[(2, false), (1, true)]));
        assert_eq!(
            trial.question(),
            [
                "#q?",
                "1",
                "-",
                "Previous Question",
                "Next Question",
                "-",
                "(Answer)",
                "Skip"
            ]
        );
    }

    #[test]
    fn what_the_menu_said_of_a_question_that_is_gone_cannot_be_chosen() {
        let mut trial = Trial::with(|it| it.session = "s".into());
        let inquiry = Inquiry::new("q", None, &[(1, false)]);
        trial.questions.show(Some("s"), vec![inquiry.clone()]);
        let opened = rows(List::Question, &trial.menus, trial.asked());
        let can = |trial: &Trial| {
            let commands = opened.iter().filter_map(|row| match row {
                Row::Item(_, command) => Some(command),
                _ => None,
            });
            commands.filter(|it| trial.item(it).is_enabled).count()
        };
        assert_eq!(can(&trial), 2, "the choice and Skip");
        trial.questions.show(Some("other"), vec![inquiry]);
        assert_eq!(can(&trial), 0, "one of another session with the same ID");
        trial.questions.show(Some("s"), Vec::new());
        assert_eq!(can(&trial), 0);
    }

    #[test]
    fn lists_have_what_can_be_chosen_with_a_mark_at_what_is() {
        type Case = (List, fn(&mut Setup), &'static [&'static str]);
        let cases: [Case; 16] = [
            (List::Agents, |_| {}, &["*One", "Two", "(Three)"]),
            (List::Models, |_| {}, &["Default", "*Small", "Large"]),
            (
                List::Models,
                |it| it.model = None,
                &["*Default", "Small", "Large"],
            ),
            (List::Models, |it| it.models.clear(), &["Default"]),
            (List::Models, |it| it.can_go_on = false, &[]),
            (List::Efforts, |_| {}, &["*Default Thinking", "Low", "High"]),
            (
                List::Efforts,
                |it| it.effort = Some("high".into()),
                &["Default Thinking", "Low", "*High"],
            ),
            (List::Efforts, |it| it.efforts.clear(), &[]),
            (
                List::Modes,
                |_| {},
                &["Ask for approval", "*Auto", "Full access"],
            ),
            (List::Modes, |it| it.modes.clear(), &[]),
            (List::Delegation, |_| {}, &["Off", "*When useful", "Always"]),
            (
                List::Delegation,
                |it| it.can_choose_delegation = false,
                &["(Off)", "(*When useful)", "(Always)"],
            ),
            (List::Delegation, |it| it.delegation = None, &[]),
            (
                List::Places,
                |_| {},
                &[
                    "*New worktree",
                    "Choose Starting Branch…",
                    "From a Pull Request or Issue…",
                    "Project folder",
                ],
            ),
            (
                List::Places,
                |it| it.place = SessionPlace::Folder,
                &[
                    "New worktree",
                    "Choose Starting Branch…",
                    "From a Pull Request or Issue…",
                    "*Project folder",
                ],
            ),
            (
                List::Places,
                |it| (it.place, it.can_choose_place) = (SessionPlace::Worktree, false),
                &[
                    "(*New worktree)",
                    "(Choose Starting Branch…)",
                    "(From a Pull Request or Issue…)",
                    "(Project folder)",
                ],
            ),
        ];
        for (index, (list, change, expected)) in cases.into_iter().enumerate() {
            assert_eq!(shown(list, change), expected, "case {index}");
        }
    }

    #[test]
    fn what_is_listed_does_what_it_says_to_the_selected_session() {
        let trial = Trial::with(|it| {
            it.session = "s".into();
            it.operations = operations();
            it.setup = Some(setup());
        });
        let done = |list, at: usize| {
            let (_, command) = listed(list, &trial.menus).swap_remove(at);
            let [mut act] = acts(&command, &trial.menus).try_into().unwrap();
            assert_eq!(
                act.as_object_mut().unwrap().remove("session"),
                Some(json!("s"))
            );
            act
        };
        let cases = [
            (
                List::Operations,
                1,
                json!({ "type": "runOperation", "operation": "build" }),
            ),
            (
                List::Agents,
                1,
                json!({ "type": "setAgent", "agent": "two" }),
            ),
            (
                List::Models,
                0,
                json!({ "type": "setModel", "model": null }),
            ),
            (
                List::Models,
                2,
                json!({ "type": "setModel", "model": "large" }),
            ),
            (
                List::Efforts,
                0,
                json!({ "type": "setEffort", "effort": null }),
            ),
            (
                List::Efforts,
                1,
                json!({ "type": "setEffort", "effort": "low" }),
            ),
            (
                List::Modes,
                2,
                json!({ "type": "setMode", "mode": { "type": "full" } }),
            ),
            (
                List::Delegation,
                2,
                json!({ "type": "setDelegation", "delegation": { "type": "always" } }),
            ),
            (
                List::Places,
                0,
                json!({ "type": "setPlace", "inFolder": false }),
            ),
            (
                List::Places,
                1,
                json!({ "type": "listBranches", "query": "" }),
            ),
            (
                List::Places,
                2,
                json!({ "type": "pickStart", "kind": { "type": "pulls" }, "query": "" }),
            ),
            (
                List::Places,
                3,
                json!({ "type": "setPlace", "inFolder": true }),
            ),
        ];
        for (list, at, expected) in cases {
            assert_eq!(done(list, at), expected);
        }
    }

    #[test]
    fn those_of_the_same_name_are_told_apart() {
        let mut trial = Trial::with(|it| {
            it.session = "s".into();
            let run = |id: &str, name: &str| Named {
                id: id.into(),
                name: name.into(),
            };
            it.runs_again = vec![run("3", "Test"), run("2", "Build"), run("1", "Test")];
        });
        let titles = |trial: &Trial, list| -> Vec<String> {
            let listed = listed(list, &trial.menus).into_iter();
            listed.map(|(title, _)| title).collect()
        };
        assert_eq!(
            titles(&trial, List::RunsAgain),
            ["Test", "Build", "Test (2)"]
        );
        let (_, last) = listed(List::RunsAgain, &trial.menus).pop().unwrap();
        let again = json!({ "type": "runAgain", "session": "s", "run": "1" });
        assert_eq!(acts(&last, &trial.menus), [again]);

        trial.menus.projects = projects();
        let mini = HostId::Machine("m".into());
        let listed = |menus: &Menus| {
            let own = OfHost {
                host: &HostId::Own,
                machine: None,
                menus,
            };
            let other = OfHost {
                host: &mini,
                machine: Some("Mini"),
                menus,
            };
            let rows = project_rows(&[other, own]).into_iter();
            let items = rows.filter_map(|row| match row {
                Row::Item(title, command) => Some((title, command)),
                _ => None,
            });
            items.collect::<(Vec<_>, Vec<_>)>()
        };
        let (titles, commands) = listed(&trial.menus);
        assert_eq!(titles, ["one – Mini…", "two – Mini…", "one…", "two…"]);
        let of_mini = Command::RemoveProject(mini.clone(), "one".into());
        assert_eq!(commands[0], of_mini);
        trial.menus.projects[1].name = "one".into();
        let titles = listed(&trial.menus).0;
        assert_eq!(titles[1..3], ["one – Mini (~/two)…", "one (~/one)…"]);
        trial.menus.selected = None;
        let last = listed(&trial.menus).1.pop().unwrap();
        let removes = json!({ "type": "removeProject", "project": "two" });
        assert_eq!(
            acts(&last, &trial.menus),
            [removes],
            "without a session too"
        );
        assert!(trial.item(&last).is_enabled);
        trial.menus.projects[1].can_be_removed = false;
        assert!(!trial.item(&last).is_enabled, "it is going");
        trial.menus.projects.pop();
        assert!(!trial.item(&last).is_enabled, "it is gone");
    }

    #[test]
    fn without_a_session_or_a_connection_nothing_listed_can_be_chosen() {
        let mut trial = Trial::with(|it| it.setup = Some(setup()));
        trial.is_closed = true;
        for list in CHOICES {
            assert_eq!(listed(list, &Menus::default()), []);
            for (title, command) in listed(list, &trial.menus) {
                assert!(!trial.item(&command).is_enabled, "{title}");
            }
        }
    }
}
