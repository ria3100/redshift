// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Builds what the screens show from the app's state.

pub(crate) mod pull;
pub(crate) mod sidebar;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use redshift_agent::{Accepts, Agent, Approval, Command, Guide, Inquiry, Offers, Scope, Standing};
use redshift_core::agent::{AgentId, Effort};
use redshift_core::bot::same_name;
use redshift_core::clearing::Hindrance;
use redshift_core::completion::rank;
use redshift_core::delegation::Delegation;
use redshift_core::detail::{Detail, Excerpt, PatchHunk};
use redshift_core::errand::{self, Called, Errand, Given, Helper, Mention};
use redshift_core::pull as known_pull;
use redshift_core::queue::{self, Queued};
use redshift_core::quote::Quote;
use redshift_core::rewind::{Commits, Halfway, Stage};
use redshift_core::schedule::BotRef;
use redshift_core::settings::{Choice, Notifications};
use redshift_core::spent;
use redshift_core::text::{visible, visible_in_one_line};
use redshift_core::timeline::{
    AppEnd, Attachment, NoWorkers, NotAsked, Notice, Reason, Row, Tool, ToolKind, ToolStatus,
    WorkCounts,
};
use redshift_core::watch::{Ended, Remark, Subject, Wait, Watch};
use redshift_core::workspace::{
    Activity, Comment, Look, Mode, Place, Project, Session, Side, Status, Symbol, Workspace,
    monogram,
};
use redshift_git::{Altered, Change, FileDiff, LineKind};

use crate::bots::Found as FoundBot;
use crate::changes::Changes;
use crate::checks::{Outcome, one_line};
use crate::controller::Live;
use crate::controller::agents::{Agents, Found, can_be_bot, can_choose_agent};
use crate::controller::bots::{Bots, Remembered, look_of, own_look};
use crate::controller::delegation::can_have_workers;
use crate::controller::github::Github;
use crate::controller::rewind::{Purpose, Redo};
use crate::controller::screen::Screen;
use crate::controller::watch::{View, Watching};
use crate::exchange::{Exchange, Opened};
use crate::github::{self, Trouble};
use crate::publish::{self, Publish};
use crate::rewind::saved_name;
use redshift_protocol::contract::{
    AcceptedWork, AgentMode, AppReason, ApprovalItem, Asker, AttachmentItem, BotEntry, BotItem,
    BotMention, BotSymbol, ChangeCounts, ChangesSnapshot, ChangesState, ChatRow, ChatSnapshot,
    ChecksState, ChoiceItem, CommentItem, CommentPlace, Completing, CompletionItem, CompletionKind,
    CompletionList, ComposePlace, DefaultModel, DelegationChoice, EffortItem, ErrandItem,
    ErrandState, Failure, FileChange, FileItem, GithubTrouble, GivenFile, GivenItem, HunkItem,
    InquiryItem, Interruption, LineChange, LineItem, LineSide, ModelItem, NotificationSettings,
    PointedBot, ProgramItem, ProgramState, PublishItem, PullItem, PullMark, PullState,
    QuestionItem, QueueState, QueuedItem, QuoteItem, RedoFile, RedoItem, RedoState, RemarkItem,
    Remedy, RetryItem, RunResult, RunState, SessionHeader, SessionPlace, SessionProgress,
    SessionStatus, SettingsSnapshot, SetupKind, SetupStep, ShellStage, StateMeaning, StepItem,
    TokenCounts, TroubleKind, Unfinished, WatchItem, WatchMark, WorkEntry, WorkKind, WorkResult,
    WorkStatus, WorkerModel, WorktreeNote,
};
use redshift_protocol::message::{AgentOption, Setup};

/// Lines shown of the start and the end of a long output, and of a long change. A few more are
/// shown rather than hidden.
const PREVIEW_START: usize = 4;
const PREVIEW_END: usize = 6;
const PREVIEW_PATCH: usize = 14;
const SLACK: usize = 2;
/// Files or commands offered at once.
const MAX_COMPLETIONS: usize = 30;
/// Files listed that starting over changes.
const MAX_REDO_FILES: usize = 200;
/// Characters shown of a comment on GitHub.
const REMARK_LENGTH: usize = 200;

/// The branch of each folder that sessions work in, if it has one.
pub(crate) type Branches = HashMap<PathBuf, String>;

/// `guides` is the agent whose steps the user asked for.
pub(crate) fn settings(
    agents: &Agents,
    github: &Github,
    guides: Option<&AgentId>,
) -> SettingsSnapshot {
    SettingsSnapshot {
        agents: agent_items(agents, guides, false),
        github: github_item(github),
        default_agent: agents.first().into(),
        default_mode: agent_mode(agents.settings.mode.unwrap_or_default()),
        default_models: default_models(agents),
        auto_push: agents.settings.auto_push,
        auto_resume: agents.settings.auto_resume,
        clears_worktrees: !agents.settings.keep_worktrees,
        keeps_awake: agents.settings.keeps_awake,
        option_is_meta: agents.settings.option_is_meta,
        delegation: delegation(agents.settings.delegation),
        worker_models: worker_models(agents),
        sharing: crate::sharing::item(),
        notifications: notifications(&agents.settings.notifications),
    }
}

fn notifications(settings: &Notifications) -> NotificationSettings {
    NotificationSettings {
        answers: settings.answers,
        done: settings.done,
        failures: settings.failures,
        sound: settings.sound,
        can_sound: settings.answers || settings.done || settings.failures,
    }
}

fn default_models(agents: &Agents) -> Vec<DefaultModel> {
    let known = AgentId::known();
    known
        .filter_map(|id| {
            let agent = redshift_agent::agent(&id)?;
            let offers = agents.offers_of(&id);
            let choice = agents.settings.choices.get(&id).cloned();
            let Choice { model, effort } = choice.unwrap_or_default();
            Some(DefaultModel {
                name: agent.name().to_owned(),
                is_gone: (model.as_deref()).is_some_and(|model| offers.lacks_model(model)),
                efforts: effort_items(offers.efforts_of(model.as_deref())),
                models: models(Some(agent), Some(&offers)),
                agent: id.into(),
                model,
                effort,
            })
        })
        .collect()
}

pub(crate) fn effort_items(efforts: &[Effort]) -> Vec<EffortItem> {
    efforts
        .iter()
        .map(|effort| EffortItem {
            id: effort.id.clone(),
            name: effort_name(effort),
        })
        .collect()
}

/// The agents use the same IDs. One that is not known has the agent's name for it.
fn effort_name(effort: &Effort) -> String {
    match &*effort.id {
        "minimal" => tr!("effort-minimal"),
        "low" => tr!("effort-low"),
        "medium" => tr!("effort-medium"),
        "high" => tr!("effort-high"),
        "xhigh" => tr!("effort-xhigh"),
        "max" => tr!("effort-max"),
        _ => visible(&effort.name).into_owned(),
    }
}

fn worker_models(agents: &Agents) -> Vec<WorkerModel> {
    let known = AgentId::known();
    known
        .filter_map(|id| {
            let agent = redshift_agent::agent(&id).filter(|agent| can_have_workers(*agent))?;
            Some(WorkerModel {
                name: agent.name().to_owned(),
                model: agents.settings.worker_models.get(&id).cloned(),
                models: models(Some(agent), agents.offers.get(&id)),
                agent: id.into(),
            })
        })
        .collect()
}

pub(crate) fn models(agent: Option<&dyn Agent>, offers: Option<&Offers>) -> Vec<ModelItem> {
    agent
        .and_then(Agent::models)
        .or_else(|| offers.map(|offers| offers.models.clone()))
        .unwrap_or_default()
        .into_iter()
        .map(|model| ModelItem {
            id: model.id,
            name: visible(&model.name).into_owned(),
        })
        .collect()
}

/// The agents that this version works with. With one that can be used there is nothing to do, so
/// steps show by themselves only if all need some, or for the agent in `guides`. With `for_bot`, they
/// are to work as one.
fn agent_items(agents: &Agents, guides: Option<&AgentId>, for_bot: bool) -> Vec<ProgramItem> {
    let all_need_setup = AgentId::known().all(|id| agents.needs_setup(&id));
    let known = AgentId::known();
    known
        .filter_map(|id| {
            let agent = redshift_agent::agent(&id)?;
            let (found, is_checked) = (agents.found(&id), agents.is_checked(&id));
            let (name, guide) = (agent.name(), agent.guide());
            Some(ProgramItem {
                shows_steps: all_need_setup || guides == Some(&id),
                refusal: (for_bot && !can_be_bot(&id)).then(|| tr!("agent-state-no-bots")),
                ..program_item(id.clone().into(), name, guide, found, is_checked)
            })
        })
        .collect()
}

fn github_item(known: &Github) -> ProgramItem {
    let found = known.found.as_ref();
    let id = "gh".to_owned();
    program_item(id, github::NAME, github::GUIDE, found, known.is_checked)
}

fn program_item(
    id: String,
    name: &str,
    guide: Guide,
    found: Option<&Found>,
    is_checked: bool,
) -> ProgramItem {
    let mut needed = None;
    let (state, steps) = match found.map(Found::standing) {
        None => (ProgramState::Unknown, Vec::new()),
        Some(None) => (ProgramState::Missing, steps_to_install(guide)),
        Some(Some(Standing::Usable)) => (ProgramState::Usable, Vec::new()),
        Some(Some(Standing::SignedOut)) => (ProgramState::SignedOut, steps_to_sign_in(guide)),
        Some(Some(Standing::Unclear)) => (ProgramState::Unclear, Vec::new()),
        Some(Some(Standing::TooOld { needed: oldest })) => {
            needed = Some(oldest.to_owned());
            let update = setup_step(SetupKind::Update, guide.update);
            (ProgramState::TooOld, vec![update])
        }
    };
    ProgramItem {
        id,
        name: name.to_owned(),
        state,
        needs_setup: found.is_some_and(Found::needs_setup),
        refusal: None,
        version: match found {
            Some(Found::There(health)) => health.version.as_deref(),
            _ => None,
        }
        .map(|version| visible(version).into_owned()),
        needed,
        is_checked,
        steps,
        shows_steps: false,
        page: guide.page.to_owned(),
    }
}

fn setup_step(kind: SetupKind, command: &str) -> SetupStep {
    SetupStep {
        kind,
        command: command.to_owned(),
    }
}

fn steps_to_install(guide: Guide) -> Vec<SetupStep> {
    let mut steps = vec![setup_step(SetupKind::Install, guide.install)];
    steps.extend(steps_to_sign_in(guide));
    steps
}

fn steps_to_sign_in(guide: Guide) -> Vec<SetupStep> {
    vec![setup_step(SetupKind::SignIn, guide.sign_in)]
}

pub(crate) fn trouble_item(trouble: &Trouble) -> GithubTrouble {
    let guide = github::GUIDE;
    let (kind, steps, said) = match trouble {
        Trouble::Missing => (TroubleKind::Missing, steps_to_install(guide), None),
        Trouble::SignedOut => (TroubleKind::SignedOut, steps_to_sign_in(guide), None),
        Trouble::NoAnswer(said) => {
            let said = one_line(&visible(said));
            let said = Some(said).filter(|said| !said.is_empty());
            (TroubleKind::NoAnswer, Vec::new(), said)
        }
    };
    GithubTrouble {
        kind,
        steps,
        page: guide.page.to_owned(),
        said,
    }
}

pub(crate) fn activity_of(lives: &HashMap<String, Live>, session: &str) -> Activity {
    lives.get(session).map_or_default(Live::activity)
}

fn progress(session: Option<&Session>, live: Option<&Live>) -> SessionProgress {
    if live
        .and_then(|live| live.redo.as_ref())
        .is_some_and(|redo| redo.runs)
    {
        SessionProgress::Rewinding
    } else if session
        .is_some_and(|session| matches!(session.place, Place::NewWorktree | Place::Cleared(_)))
        && live.is_some_and(Live::prepares)
    {
        SessionProgress::Preparing
    } else if live.is_some_and(Live::can_force_stop) {
        SessionProgress::StopIsLate
    } else if live.is_some_and(Live::is_stopping) {
        SessionProgress::Stopping
    } else if live.is_some_and(|live| live.working_since.is_none() && live.workers() > 0) {
        SessionProgress::Workers
    } else if live.is_some_and(|live| live.waits_for_subagents() && !live.errands.is_running()) {
        SessionProgress::Subagents
    } else {
        SessionProgress::Agent
    }
}

/// The chat with all of its rows (`keep` is 0).
pub(crate) fn chat(
    workspace: &Workspace,
    screen: &Screen,
    lives: &HashMap<String, Live>,
    branches: &Branches,
    bots: &Bots,
    agents: &Agents,
    watching: &Watching,
) -> ChatSnapshot {
    let session = screen
        .selected
        .as_deref()
        .and_then(|id| workspace.session(id));
    let live = session.and_then(|session| lives.get(&session.id));
    let visit = session.and_then(|session| screen.visit(&session.id));
    let names = live
        .zip(session)
        .map_or_else(Names::default, |(live, session)| {
            Names::new(live, workspace, &session.id)
        });
    ChatSnapshot {
        departure: None,
        has_projects: !workspace.projects.is_empty(),
        agents: agent_items(agents, None, session.is_some_and(Session::has_bot)),
        session: session.and_then(|session| {
            let mut header = header(workspace, session, branches, bots, agents, live)?;
            let view = watching.views.get(&session.id);
            (header.watch, header.watched_pull) = watched(session, live, view);
            Some(header)
        }),
        keep: 0,
        grows: None,
        keep_end: 0,
        earlier: 0,
        find: None,
        rows: live.map_or_else(Vec::new, |live| {
            let folder = session.and_then(|session| workspace.path_of(session));
            let agent = session.map(|session| &session.agent);
            let opened = visit.and_then(|visit| visit.opened(None));
            let mut rows = rows(&live.exchange, opened, folder, agent, &names);
            if let Some(turn) = live.turn_before_more().map(count) {
                rows.retain(|row| !matches!(row, ChatRow::TurnEnd { id, .. } if *id == turn));
            }
            offer_redo(&mut rows, session, live);
            rows
        }),
        hears_while_asking: session
            .and_then(|session| redshift_agent::agent(&session.agent))
            .is_some_and(|agent| agent.abilities().hears(Activity::NeedsApproval)),
        approvals: live.map_or_else(Vec::new, |live| {
            let approvals = live.exchanges().flat_map(|(by, talk)| {
                let by = by.map(|errand| asker(errand, &names));
                let approvals = talk.approvals.iter();
                approvals.map(move |approval| approval_item(approval, by.clone()))
            });
            approvals.collect()
        }),
        inquiries: live.map_or_else(Vec::new, |live| {
            let inquiries = live.exchanges().flat_map(|(by, talk)| {
                let by = by.map(|errand| asker(errand, &names));
                let inquiries = talk.inquiries.iter();
                inquiries.map(move |inquiry| inquiry_item(inquiry, by.clone()))
            });
            inquiries.collect()
        }),
        working_since: live.and_then(Live::busy_since).map(seconds),
        comments: session.map_or(0, |session| count(session.comments.len())),
        quotes: Vec::new(),
        attachments: Vec::new(),
        coming: Vec::new(),
        missing: Vec::new(),
        held: Vec::new(),
        can_show_files: !screen.id.is_far(),
        completion: visit.and_then(|visit| visit.completion.clone()),
        branches: None,
        pick: None,
        queue: session.map_or_else(Vec::new, queued_items),
        queue_state: QueueState::Goes,
        progress: progress(session, live),
        retry: live
            .and_then(|live| live.exchange.retry.as_ref())
            .map(|retry| RetryItem {
                at: seconds(retry.at),
                reason: visible(&retry.reason).into_owned(),
            }),
        panels: screen.panels(),
        memory: (screen.memory.as_ref())
            .filter(|_| screen.has_sheets_at_chat())
            .map(Remembered::item),
        commands: None,
        redo: live.and_then(|live| Some(redo_item(live.redo.as_ref()?, live))),
        unfinished: session
            .zip(live)
            .and_then(|(session, live)| unfinished(session, live)),
        asks_to_go_on: live.is_some_and(Live::asks_to_go_on),
        takes_message: false,
        is_recalled: false,
        can_send_queued: false,
        stop: None,
        unsaved: None,
    }
}

fn unfinished(session: &Session, live: &Live) -> Option<Unfinished> {
    if live.redo.as_ref().is_some_and(|redo| redo.runs) {
        return None;
    }
    let kept = live.rewind.as_ref().and_then(|rewind| rewind.kept.as_ref());
    let mut text = match (session.halfway?, kept) {
        (Halfway::Unreadable, _) => tr!("rewind-unreadable", name = saved_name(&session.id)),
        (Halfway::Begun, Some(kept)) => tr!("rewind-unfinished-kept", name = kept.clone()),
        (Halfway::Begun, None) => tr!("rewind-unfinished"),
    };
    if let Some(problem) = &live.keep_problem {
        text = format!("{text}\n{problem}");
    }
    Some(Unfinished {
        text,
        can_undo: live.rewind.is_some(),
    })
}

/// Only where it would do something now.
fn offer_redo(rows: &mut [ChatRow], session: Option<&Session>, live: &Live) {
    let starts_over = |session: &Session| {
        let agent = redshift_agent::agent(&session.agent);
        agent.is_some_and(|agent| agent.abilities().starts_over)
    };
    let is_free = session.is_some_and(|session| session.halfway.is_none() && starts_over(session))
        && live.redo.as_ref().is_none_or(|redo| !redo.runs);
    let last = live.exchange.timeline.last_redone().filter(|_| {
        let rewind = live.rewind.as_ref();
        is_free && rewind.is_some_and(|rewind| rewind.stage == Stage::Done)
    });
    for row in rows {
        match row {
            ChatRow::User { id, can_redo, .. } => {
                let point = usize::try_from(*id)
                    .ok()
                    .and_then(|id| live.exchange.timeline.point(id));
                let can_start_over = session
                    .zip(point)
                    .is_some_and(|(session, point)| session.can_start_over(point));
                *can_redo = is_free && can_start_over;
            }
            ChatRow::Redone { id, can_undo } => *can_undo = last.map(count) == Some(*id),
            _ => {}
        }
    }
}

fn redo_file(file: &Altered) -> RedoFile {
    let path = file.path.to_string_lossy().into_owned();
    RedoFile {
        name: visible_in_one_line(&path).into_owned(),
        path,
        change: change(file.change),
    }
}

fn redo_item(redo: &Redo, live: &Live) -> RedoItem {
    let plan = redo.plan.as_ref().filter(|_| redo.files);
    let ready = plan.and_then(|plan| plan.as_ref().ok());
    let changed = ready.map_or(&[][..], |plan| &plan.changed);
    RedoItem {
        id: redo.id.clone(),
        undoes: matches!(redo.purpose, Purpose::Undo),
        files: redo.files,
        can_files: redo.wanted.is_some(),
        state: match plan {
            _ if redo.runs => RedoState::Runs,
            _ if !redo.files => RedoState::Ready,
            Some(Ok(_)) => RedoState::Ready,
            Some(Err(_)) => RedoState::Blocked,
            None if live.activity() == Activity::Idle => RedoState::Looking,
            None => RedoState::StopsFirst,
        },
        can_do: false,
        changed: changed.iter().take(MAX_REDO_FILES).map(redo_file).collect(),
        count: count(changed.len()),
        removed: count(
            changed
                .iter()
                .filter(|file| file.change == Change::Deleted)
                .count(),
        ),
        kept: count(ready.map_or(0, |plan| plan.kept)),
        commits: ready.and_then(|plan| match plan.commits {
            Commits::Same => None,
            Commits::Back(commits) => Some(tr!("rewind-commits-back", count = commits)),
            Commits::Stay { known: true, .. } => Some(tr!("rewind-commits-pushed")),
            Commits::Stay { known: false, .. } => Some(tr!("rewind-commits-unknown")),
        }),
        problem: match plan {
            Some(Err(problem)) => Some(shown(problem)),
            _ => redo.problem.as_deref().map(shown),
        },
    }
}

fn change(change: Change) -> FileChange {
    match change {
        Change::Added => FileChange::Added,
        Change::Modified => FileChange::Modified,
        Change::Deleted => FileChange::Deleted,
        Change::Renamed => FileChange::Renamed,
    }
}

pub(crate) fn place_of(session: &Session) -> SessionPlace {
    match session.place {
        Place::Folder => SessionPlace::Folder,
        Place::NewWorktree => SessionPlace::NewWorktree,
        Place::Worktree(_) | Place::Cleared(_) => SessionPlace::Worktree,
    }
}

pub(crate) fn branch_of(
    workspace: &Workspace,
    session: &Session,
    branches: &Branches,
) -> Option<String> {
    match &session.place {
        Place::Cleared(cleared) => Some(shown(&cleared.branch)),
        _ => branches
            .get(workspace.folder_of(session)?)
            .map(|branch| shown(branch)),
    }
}

pub(crate) fn changes(
    workspace: &Workspace,
    lives: &HashMap<String, Live>,
    changes: &Changes,
    outdated: Vec<CommentPlace>,
) -> ChangesSnapshot {
    let session = changes.session.as_deref();
    let loaded = &changes.loaded;
    ChangesSnapshot {
        session: changes.session.clone(),
        scope: changes.scope.clone(),
        base: loaded.base.as_deref().map(shown),
        last_turn: session
            .and_then(|session| lives.get(session))
            .and_then(|live| live.exchange.timeline.last_changes())
            .map(count),
        state: match &loaded.state {
            ChangesState::Failed { text } => ChangesState::Failed { text: shown(text) },
            state => state.clone(),
        },
        files: loaded.files.iter().map(file_item).collect(),
        elsewhere: loaded.elsewhere.clone(),
        comments: session
            .and_then(|session| workspace.session(session))
            .map_or_else(Vec::new, |session| {
                session.comments.iter().map(comment_item).collect()
            }),
        outdated,
    }
}

fn file_item(file: &FileDiff) -> FileItem {
    FileItem {
        path: file.path.clone(),
        name: visible_in_one_line(&file.path).into_owned(),
        old_name: (file.old_path.as_deref()).map(|path| visible_in_one_line(path).into_owned()),
        change: change(file.change),
        added: count(file.added),
        removed: count(file.removed),
        binary: file.binary,
        cut: file.cut,
        hunks: file
            .hunks
            .iter()
            .map(|hunk| HunkItem {
                context: shown(&hunk.context),
                lines: hunk
                    .lines
                    .iter()
                    .map(|line| LineItem {
                        kind: match line.kind {
                            LineKind::Same => LineChange::Same,
                            LineKind::Added => LineChange::Added,
                            LineKind::Removed => LineChange::Removed,
                        },
                        old: line.old,
                        new: line.new,
                        text: visible(&line.text).into_owned(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn queued_items(session: &Session) -> Vec<QueuedItem> {
    session.queue.items().iter().map(queued).collect()
}

pub(crate) fn quote_item(quote: &Quote) -> QuoteItem {
    QuoteItem {
        id: quote.id.clone(),
        place: (quote.place.as_deref()).map(|place| visible_in_one_line(place).into_owned()),
        author: (quote.remarks.first()).map_or_else(String::new, |first| {
            visible_in_one_line(&first.author).into_owned()
        }),
        remarks: count(quote.remarks.len()),
        text: quote.text(),
        confirmed: quote.is_confirmed(),
        left_out: quote.left_out,
        is_short: quote.is_short(),
    }
}

fn comment_item(comment: &Comment) -> CommentItem {
    CommentItem {
        id: comment.id.clone(),
        path: comment.path.clone(),
        name: visible_in_one_line(&comment.path).into_owned(),
        side: match comment.side {
            Side::Old => LineSide::Old,
            Side::New => LineSide::New,
        },
        first: comment.first,
        last: comment.last,
        code: shown(&comment.excerpt),
        text: comment.text.clone(),
        mentions: mentions(&comment.mentions),
    }
}

/// The name under which an unknown one was saved is all there is of it.
pub(crate) fn agent_name(id: &AgentId) -> String {
    redshift_agent::agent(id).map_or_else(
        || visible(&String::from(id.clone())).into_owned(),
        |agent| agent.name().to_owned(),
    )
}

fn delegation(delegation: Delegation) -> DelegationChoice {
    match delegation {
        Delegation::Off => DelegationChoice::Off,
        Delegation::Auto => DelegationChoice::Auto,
        Delegation::Always => DelegationChoice::Always,
    }
}

/// As it is called where the user chooses it.
pub(crate) fn mode_name(mode: Mode) -> String {
    match mode {
        Mode::Ask => tr!("mode-ask"),
        Mode::AcceptEdits => tr!("mode-edits"),
        Mode::Auto => tr!("mode-auto"),
        Mode::Full => tr!("mode-full"),
    }
}

pub(crate) fn agent_mode(mode: Mode) -> AgentMode {
    match mode {
        Mode::Ask => AgentMode::Ask,
        Mode::AcceptEdits => AgentMode::AcceptEdits,
        Mode::Auto => AgentMode::Auto,
        Mode::Full => AgentMode::Full,
    }
}

fn accepted(accepts: Accepts) -> AcceptedWork {
    match accepts {
        Accepts::Edits => AcceptedWork::Edits,
        Accepts::EditsInFolder => AcceptedWork::EditsInFolder,
        Accepts::Sandboxed => AcceptedWork::Sandboxed,
    }
}

fn header(
    workspace: &Workspace,
    session: &Session,
    branches: &Branches,
    bots: &Bots,
    agents: &Agents,
    live: Option<&Live>,
) -> Option<SessionHeader> {
    let agent = redshift_agent::agent(&session.agent);
    let project = workspace.project(&session.project)?;
    let setup = setup(session, branches.contains_key(&project.path), agents, live);
    Some(SessionHeader {
        id: session.id.clone(),
        title: session.name().to_owned(),
        project: project.name.clone(),
        project_id: project.id.clone(),
        monogram: monogram(&project.name),
        icon: None,
        path: with_tilde(workspace.path_of(session)?),
        branch: branch_of(workspace, session, branches),
        place: setup.place,
        can_choose_place: setup.can_choose_place,
        latest_main: None,
        starts_at: None,
        agent: agent_name(&session.agent),
        agent_id: setup.agent,
        can_choose_agent: can_choose_agent(session, live),
        bot: bot_of(workspace, bots, session),
        cannot_go_on: (!setup.can_go_on)
            .then(|| tr!("agent-unknown", agent = agent_name(&session.agent))),
        mode: setup.mode,
        modes: setup.modes,
        accepts: agent.map_or(AcceptedWork::Edits, |agent| {
            accepted(agent.abilities().accepts)
        }),
        delegation: setup.delegation,
        can_choose_delegation: setup.can_choose_delegation,
        model: setup.model,
        model_name: model_name(session, agents, live),
        models: setup.models,
        effort: setup.effort,
        efforts: setup.efforts,
        publish: None,
        watch: None,
        watched_pull: None,
        offers_watch: offered_watch(session, live),
        archived: session.archived,
        archive_stops: false,
        worktree_note: worktree_note(session, live),
        snoozed_until: session.snoozed_until.map(seconds),
        merged: merged_pull(session, live),
        operations: Vec::new(),
        cannot_run: None,
        stops: Vec::new(),
        usage: None,
        context: None,
        limit: None,
        is_lost: session.is_lost(),
    })
}

/// The pull request that the chat offers to watch.
pub(crate) fn offered_watch(session: &Session, live: Option<&Live>) -> Option<u32> {
    can_watch(live).filter(|pull| session.offers_watch(*pull))
}

/// The pull request that was merged, so that the session can be archived.
pub(crate) fn merged_pull(session: &Session, live: Option<&Live>) -> Option<u32> {
    let live = live
        .filter(|live| session.can_be_archived(live.activity()))
        .filter(|live| live.publish.has_no_open_pull())?;
    let pull = live.publish.pull.as_ref();
    let merged = pull.filter(|pull| pull.state == known_pull::PullState::Merged);
    session.merged(merged.map(|pull| pull.number))
}

/// The choices below the message field, which the menu bar has too.
pub(crate) fn setup(
    session: &Session,
    is_repository: bool,
    agents: &Agents,
    live: Option<&Live>,
) -> Setup {
    let agent = redshift_agent::agent(&session.agent);
    let offers: Option<&Offers> = agents.offers.get(&session.agent);
    let works = live.is_some_and(|live| live.working_since.is_some());
    let can_choose_agent = can_choose_agent(session, live);
    let items = agent_items(agents, None, session.has_bot()).into_iter();
    Setup {
        agent: session.agent.clone().into(),
        agents: items
            .map(|item| AgentOption {
                can_be_chosen: can_choose_agent && !item.needs_setup && item.refusal.is_none(),
                id: item.id,
                name: item.name,
            })
            .collect(),
        can_go_on: agent.is_some(),
        model: session.model.clone(),
        models: models(agent, offers),
        effort: session.effort.clone(),
        efforts: offers.map_or_else(Vec::new, |offers| {
            effort_items(offers.efforts_of(session.model.as_deref()))
        }),
        mode: agent_mode(session.mode),
        modes: agent.map_or_else(Vec::new, |agent| {
            let all = agent.abilities().modes.iter();
            all.copied().map(agent_mode).collect()
        }),
        delegation: agent
            .filter(|agent| can_have_workers(*agent))
            .map(|_| delegation(session.delegation)),
        can_choose_delegation: live.is_none_or(Live::can_choose_delegation),
        place: place_of(session),
        can_choose_place: !session.has_begun()
            && !works
            && session.place.is_open()
            && is_repository,
    }
}

/// The model as the user chose it, or the default with the one that it turned out to be.
fn model_name(session: &Session, agents: &Agents, live: Option<&Live>) -> String {
    let offers = agents.offers_of(&session.agent);
    let using = live.and_then(|live| live.using.as_deref());
    match (&session.model, using) {
        (Some(id), _) => shown(offers.name_of(id)),
        (None, Some(id)) => tr!("model-default-named", model = shown(offers.name_of(id))),
        (None, None) => tr!("model-default"),
    }
}

/// What the user is asked in the session, in a line.
fn asked_in(live: &Live) -> Option<String> {
    let mut talks = live.exchanges();
    let inquiry = talks.find_map(|(_, talk)| talk.inquiries.first());
    let question = inquiry.and_then(|inquiry| inquiry.questions.first());
    question
        .map(|question| visible(first_line(&question.text)).into_owned())
        .or_else(|| live.asks_to_go_on().then(|| tr!("delegation-asks")))
}

/// What the user should know about the session's worktree.
fn worktree_note(session: &Session, live: Option<&Live>) -> Option<WorktreeNote> {
    if let Place::Cleared(cleared) = &session.place {
        let is_made = live.is_some_and(Live::prepares);
        return (!is_made).then(|| WorktreeNote::Cleared {
            at: seconds(cleared.at),
        });
    }
    if let Some(note) = live.and_then(|live| live.note.as_deref()) {
        return Some(WorktreeNote::Told { text: shown(note) });
    }
    let text = match session.hindered.as_ref()?.why {
        Hindrance::CleanupFailed => tr!("clearing-cleanup-failed"),
        Hindrance::CleanupTookLong => tr!("clearing-cleanup-long"),
        Hindrance::CleanupChanged => tr!("clearing-cleanup-changed"),
        Hindrance::Refused => tr!("clearing-refused"),
    };
    Some(WorktreeNote::Told { text })
}

/// The open pull request that can be watched.
fn can_watch(live: Option<&Live>) -> Option<u32> {
    Some(live?.publish.watch()?.pull)
}

/// The watch, and the pull request that it is about or could be. A watch that ended makes room for
/// another pull request.
fn watched(
    session: &Session,
    live: Option<&Live>,
    view: Option<&View>,
) -> (Option<WatchItem>, Option<u32>) {
    let can_watch = can_watch(live);
    let watch = watch_item(session, live, view)
        .filter(|watch| watch.on || can_watch.is_none_or(|pull| pull == watch.pull));
    let pull = watch.as_ref().map(|watch| watch.pull).or(can_watch);
    (watch, pull)
}

fn watch_item(session: &Session, live: Option<&Live>, view: Option<&View>) -> Option<WatchItem> {
    let watch = session.watch.as_ref()?;
    let given_up: Vec<String> = watch
        .given_up()
        .map(|subject| match subject {
            Subject::Check(name) => shown(name),
            Subject::Conflict => tr!("publish-has-conflicts"),
            Subject::Comment(_) => tr!("watch-comment"),
        })
        .collect();
    let (mark, state) = watch_state(watch, live, view, !given_up.is_empty());
    Some(WatchItem {
        pull: watch.pull,
        on: watch.is_on(),
        auto_push: watch.auto_push,
        mark,
        state,
        checked_at: watch.checked_at.map(seconds),
        trouble: view
            .and_then(|view| view.trouble.as_ref())
            .map(trouble_item),
        push_problem: watch.push_problem.clone(),
        given_up,
        can_resume: can_resume_watch(watch, live),
        can_retry: watch.can_retry(),
        others: view.map_or_else(Vec::new, |view| {
            view.others.iter().map(remark_item).collect()
        }),
        cut: view.is_some_and(|view| view.cut),
    })
}

fn remark_item(remark: &Remark) -> RemarkItem {
    let line = visible(first_line(&remark.text));
    RemarkItem {
        id: remark.id.clone(),
        author: shown(&remark.author),
        place: remark.place.clone(),
        text: line.chars().take(REMARK_LENGTH).collect(),
    }
}

/// What the agent does for the watch ends first.
pub(crate) fn can_resume_watch(watch: &Watch, live: Option<&Live>) -> bool {
    watch.is_on() && watch.paused && !live.is_some_and(Live::works_for_watch)
}

/// The most important thing about the watch.
fn watch_state(
    watch: &Watch,
    live: Option<&Live>,
    view: Option<&View>,
    is_stuck: bool,
) -> (WatchMark, String) {
    match watch.ended {
        Some(Ended::Merged) => return (WatchMark::Ended, tr!("watch-state-merged")),
        Some(Ended::Closed) => return (WatchMark::Ended, tr!("watch-state-closed")),
        None => {}
    }
    if live.is_some_and(Live::works_for_watch) {
        return (WatchMark::Working, tr!("watch-state-working"));
    }
    if watch.rewound {
        return (WatchMark::Paused, tr!("watch-state-rewound"));
    }
    if watch.paused {
        return (WatchMark::Paused, tr!("watch-state-paused"));
    }
    if watch.awaits_push {
        return (WatchMark::AwaitsPush, tr!("watch-state-push"));
    }
    let wait = view.and_then(|view| view.wait);
    let state = match wait {
        Some(Wait::Archived) => tr!("watch-wait-archived"),
        Some(Wait::Leftover) => tr!("watch-wait-leftover"),
        Some(Wait::Halfway) => tr!("watch-wait-halfway"),
        Some(Wait::Lost) => tr!("watch-wait-lost"),
        Some(Wait::Snoozed) => tr!("watch-wait-snoozed"),
        Some(Wait::Limit) => tr!("watch-wait-limit"),
        Some(Wait::Busy) => tr!("watch-wait-busy"),
        Some(Wait::Queue) => tr!("watch-wait-queue"),
        Some(Wait::Draft) => tr!("watch-wait-draft"),
        Some(Wait::OtherBranch) => tr!("watch-wait-branch", branch = shown(&watch.branch)),
        Some(Wait::Unpushed) => tr!("watch-wait-unpushed"),
        Some(Wait::Checks) => tr!("publish-checks-pending"),
        None | Some(Wait::Paused) if is_stuck => tr!("watch-state-stuck"),
        None | Some(Wait::Paused) if watch.awaits_run() => tr!("watch-state-unchanged"),
        None | Some(Wait::Paused) if view.is_some_and(|view| view.checks_held) => {
            tr!("watch-state-held")
        }
        None | Some(Wait::Paused) => tr!("watch-state-quiet"),
    };
    let mark = if is_stuck {
        WatchMark::Stuck
    } else {
        WatchMark::Quiet
    };
    (mark, state)
}

pub(crate) fn publish_item(
    publish: &Publish,
    next: Option<StepItem>,
    steps: Vec<StepItem>,
) -> Option<PublishItem> {
    let local = publish.local.as_ref()?;
    Some(PublishItem {
        uncommitted: count(local.uncommitted),
        unpushed: count(local.unpushed),
        next,
        steps,
        trouble: publish.trouble().map(trouble_item),
        pushing: publish.pushing,
        pull: publish.pull.as_ref().map(pull_item),
    })
}

fn pull_state(state: known_pull::PullState) -> PullState {
    match state {
        known_pull::PullState::Draft => PullState::Draft,
        known_pull::PullState::Open => PullState::Open,
        known_pull::PullState::Merged => PullState::Merged,
        known_pull::PullState::Closed => PullState::Closed,
    }
}

fn pull_mark(session: &Session, branch: &str) -> Option<PullMark> {
    let (pull, seen) = session.pulls.last_seen_on(branch)?;
    let seen = seen?;
    Some(PullMark {
        number: pull.number,
        title: visible(&seen.title).into_owned(),
        state: pull_state(seen.state),
    })
}

fn pull_item(pull: &publish::Pull) -> PullItem {
    let state = pull_state(pull.state);
    let checks = checks_state(pull.checks);
    PullItem {
        number: pull.number,
        title: visible(&pull.title).into_owned(),
        meaning: pull_meaning(&state, &checks, pull.conflicts),
        state,
        checks,
        conflicts: pull.conflicts,
    }
}

fn checks_state(outcome: Option<Outcome>) -> ChecksState {
    match outcome {
        None => ChecksState::None,
        Some(Outcome::Pending) => ChecksState::Pending,
        Some(Outcome::Passed) => ChecksState::Passed,
        Some(Outcome::Held) => ChecksState::Held,
        Some(Outcome::Failed) => ChecksState::Failed,
    }
}

/// Checks that are held need a person. Those that are pending are only told: the clock says it.
fn pull_meaning(state: &PullState, checks: &ChecksState, conflicts: bool) -> StateMeaning {
    match (state, checks) {
        (PullState::Merged | PullState::Closed, _) => StateMeaning::Other,
        _ if conflicts => StateMeaning::Failed,
        (_, ChecksState::Failed) => StateMeaning::Failed,
        (_, ChecksState::Held) => StateMeaning::Waits,
        (_, ChecksState::Passed) => StateMeaning::Done,
        (_, ChecksState::Pending | ChecksState::None) => StateMeaning::Other,
    }
}

/// The names of the bots in a conversation as the user reads them, told apart where they pointed at
/// two of one name.
#[derive(Default)]
pub(crate) struct Names<'a> {
    called: Called<'a>,
    project: &'a str,
}

impl<'a> Names<'a> {
    pub(crate) fn new(live: &'a Live, workspace: &'a Workspace, session: &str) -> Self {
        let entry = workspace.session(session);
        let project = entry.and_then(|entry| workspace.project(&entry.project));
        Self {
            called: Called::in_items(live.exchange.timeline.items()),
            project: project.map_or("", |project| &project.name),
        }
    }

    pub(crate) fn of(&self, helper: &Helper) -> String {
        let name = shown(&helper.name);
        if !self.called.shares_name(helper) {
            return name;
        }
        let project = matches!(helper.bot, BotRef::Project(_)).then_some(self.project);
        tr!("errand-name-whose", name = name, whose = whose(project))
    }

    /// A worker goes by what it is there for, also when it is a bot.
    fn of_errand(&self, errand: &Errand) -> String {
        match (&errand.worker, &errand.helper) {
            (None, Some(helper)) => self.of(helper),
            _ => shown(errand.worker.as_ref().map_or("", |worker| &worker.title)),
        }
    }
}

/// A conversation, which `agent` is one of the parties of.
pub(crate) fn rows(
    exchange: &Exchange,
    opened: Option<&Opened>,
    folder: Option<&Path>,
    agent: Option<&AgentId>,
    names: &Names<'_>,
) -> Vec<ChatRow> {
    let closed = Opened::default();
    let opened = opened.unwrap_or(&closed);
    let rows = exchange.timeline.rows();
    let rows = rows.iter();
    rows.map(|item| row(item, folder, opened, agent, names))
        .collect()
}

/// Whether it can be stopped, and what it is done with, is not known here.
pub(crate) fn errand(errand: &Errand, names: &Names<'_>) -> ErrandItem {
    ErrandItem {
        id: errand.id.clone(),
        name: names.of_errand(errand),
        bot: errand.helper.as_ref().map(helper),
        is_worker: errand.worker.is_some(),
        state: match errand.state {
            errand::State::Running => ErrandState::Running,
            errand::State::Done => ErrandState::Done,
            errand::State::Stopped => ErrandState::Stopped,
            errand::State::CutOff => ErrandState::CutOff,
            errand::State::Failed => ErrandState::Failed,
            errand::State::Limited => ErrandState::Limited,
            errand::State::TimedOut => ErrandState::TimedOut,
        },
        began: seconds(errand.began),
        seconds: u32::try_from(errand.seconds).unwrap_or(u32::MAX),
        remembered: count(errand.remembered),
        is_owed: errand.is_owed,
        can_stop: false,
        with: None,
    }
}

pub(crate) fn helper(helper: &Helper) -> BotItem {
    bot(helper.bot.folder(), &helper.name, &helper.look)
}

pub(crate) fn mentions(mentions: &[Mention]) -> Vec<BotMention> {
    let mentions = mentions.iter().map(|mention| BotMention {
        at: count(mention.at),
        bot: PointedBot {
            bot: helper(&mention.helper),
            of_project: matches!(mention.helper.bot, BotRef::Project(_)),
        },
    });
    mentions.collect()
}

/// The changes that a bot was given.
pub(crate) fn given(given: &Given, is_open: bool) -> GivenItem {
    let branch = |base: &Option<String>| match base {
        Some(base) => tr!("errand-given-since", base = visible(base).into_owned()),
        None => tr!("errand-given-branch"),
    };
    let files = given
        .files
        .iter()
        .filter(|_| is_open)
        .map(|file| GivenFile {
            path: file.path.clone(),
            name: visible_in_one_line(&file.path).into_owned(),
            added: count(file.added),
            removed: count(file.removed),
            hunks: file
                .hunks
                .iter()
                .map(|hunk| hunk_item(hunk, hunk.lines.len()))
                .collect(),
            cut: file.cut,
        });
    GivenItem {
        note: match &given.scope {
            errand::Scope::Unknown => tr!("errand-given-unknown"),
            errand::Scope::Nothing => tr!("errand-given-nothing"),
            errand::Scope::Uncommitted { .. } => tr!("errand-given-uncommitted"),
            errand::Scope::Branch { base } => branch(base),
        },
        count: count(given.files.len()),
        is_open,
        files: files.collect(),
    }
}

pub(crate) fn shown(text: &str) -> String {
    visible(text).into_owned()
}

fn row(
    row: &Row<'_>,
    folder: Option<&Path>,
    opened: &Opened,
    agent: Option<&AgentId>,
    names: &Names<'_>,
) -> ChatRow {
    match row {
        Row::User {
            id,
            text,
            mentions: marks,
            attachments,
            quotes,
            has_point,
        } => ChatRow::User {
            id: count(*id),
            text: (*text).to_owned(),
            mentions: mentions(marks),
            attachments: attachments.iter().map(attachment).collect(),
            quotes: (quotes.iter())
                .map(|(quote, text)| QuoteItem {
                    text: (*text).to_owned(),
                    ..quote_item(quote)
                })
                .collect(),
            can_redo: *has_point,
        },
        Row::App { id, text, reason } => ChatRow::App {
            id: count(*id),
            text: visible(text).into_owned(),
            reason: match reason {
                Reason::Watch => AppReason::Watch,
                Reason::Limit => AppReason::Limit,
                Reason::CutOff => AppReason::CutOff,
                Reason::Schedule => AppReason::Schedule,
                Reason::Workers => AppReason::Workers,
                Reason::Errand => AppReason::Errand,
            },
        },
        Row::Errand { id, errand: of } => ChatRow::Errand {
            id: count(*id),
            errand: errand(of, names),
        },
        Row::Unreadable { id } => ChatRow::Unreadable { id: count(*id) },
        Row::Assistant {
            id,
            text,
            streaming,
        } => ChatRow::Assistant {
            id: count(*id),
            text: (*text).to_owned(),
            streaming: *streaming,
        },
        Row::Work { id, tools } => ChatRow::Work {
            id: count(*id),
            summary: summary(tools),
            has_failed: tools
                .last()
                .is_some_and(|tool| tool.status == ToolStatus::Failed),
            is_open: opened.rows.contains(id),
            entries: tools
                .iter()
                .map(|tool| entry(tool, folder, opened))
                .collect(),
        },
        Row::Notice { id, notice } => notice_row(count(*id), notice, agent),
        Row::TurnEnd {
            id,
            seconds,
            spent,
            changes,
            has_answer,
        } => ChatRow::TurnEnd {
            id: count(*id),
            seconds: u32::try_from(*seconds).unwrap_or(u32::MAX),
            tokens: spent.map(|spent| TokenCounts {
                short: spent::short(spent.fresh()),
                total: spent.fresh(),
                input: spent.input,
                cache_written: spent.cache_written,
                cache_read: spent.cache_read,
                output: spent.output,
            }),
            changes: changes.map(|changes| ChangeCounts {
                files: count(changes.files),
                added: count(changes.added),
                removed: count(changes.removed),
            }),
            has_answer: *has_answer,
        },
    }
}

fn interrupted(id: u32, by: Interruption) -> ChatRow {
    ChatRow::Interrupted {
        id,
        by,
        can_continue: false,
    }
}

fn notice_row(id: u32, notice: &Notice, agent: Option<&AgentId>) -> ChatRow {
    match notice {
        Notice::Interrupted => interrupted(id, Interruption::User),
        Notice::CutOff { by, .. } => interrupted(
            id,
            match by {
                AppEnd::Quit => Interruption::Quit,
                AppEnd::Crash => Interruption::Crash,
            },
        ),
        Notice::Failed {
            text,
            needs_setup,
            at_limit,
            resets_at,
        } => ChatRow::Failed {
            id,
            failure: if *at_limit {
                Failure::Limit
            } else {
                Failure::Error
            },
            text: shown(text),
            resets_at: resets_at.map(seconds),
            remedy: agent.filter(|_| *needs_setup).map(|agent| Remedy::SetUp {
                agent: agent.clone().into(),
            }),
        },
        Notice::Unprepared { text } => ChatRow::Failed {
            id,
            failure: Failure::Unprepared,
            text: shown(text),
            resets_at: None,
            remedy: None,
        },
        Notice::Lost => ChatRow::Failed {
            id,
            failure: Failure::Lost,
            text: String::new(),
            resets_at: None,
            remedy: None,
        },
        Notice::Renewed { text, turns } => ChatRow::Renewed {
            id,
            text: visible(text).into_owned(),
            turns: count(*turns),
        },
        Notice::Remembered { note, file } => ChatRow::Remembered {
            id,
            note: note.clone(),
            file: file.clone(),
        },
        Notice::NotRemembered { note, reason } => ChatRow::NotRemembered {
            id,
            note: note.clone(),
            reason: reason.clone(),
        },
        Notice::Redone => ChatRow::Redone {
            id,
            can_undo: false,
        },
        Notice::NotAsked { why } => ChatRow::NotAsked {
            id,
            text: match why {
                NotAsked::Done => tr!("publish-not-asked-done"),
                NotAsked::OtherBranch => tr!("publish-not-asked-branch"),
            },
        },
        Notice::NoWorkers { why } => ChatRow::NoWorkers {
            id,
            text: without_workers(why, agent),
        },
        Notice::Compacted => ChatRow::Compacted { id },
    }
}

fn without_workers(why: &NoWorkers, agent: Option<&AgentId>) -> String {
    let agent = agent.and_then(redshift_agent::agent);
    let agent = agent.map_or_default(redshift_agent::Agent::name);
    match why {
        NoWorkers::TooOld { needed } => {
            tr!(
                "delegation-too-old",
                agent = agent,
                needed = visible(needed).into_owned()
            )
        }
        NoWorkers::NoHook => tr!("delegation-no-hook", agent = agent),
    }
}

/// Separate facts beside each other, not one sentence.
fn summary(tools: &[&Tool]) -> String {
    let counts = WorkCounts::of(tools);
    let mut parts = Vec::new();
    if counts.commands > 0 {
        parts.push(tr!("chat-work-commands", count = counts.commands));
    }
    if counts.files_changed > 0 {
        parts.push(tr!("chat-work-changed", count = counts.files_changed));
    }
    if counts.files_read > 0 {
        parts.push(tr!("chat-work-read", count = counts.files_read));
    }
    if counts.searches > 0 {
        parts.push(tr!("chat-work-searches", count = counts.searches));
    }
    if counts.others > 0 {
        parts.push(tr!("chat-work-others", count = counts.others));
    }
    if parts.is_empty() {
        // Only edits that wait, were denied or failed.
        return tr!("changes-none");
    }
    parts.join(" · ")
}

fn entry(tool: &Tool, folder: Option<&Path>, opened: &Opened) -> WorkEntry {
    let full = opened.full.contains(&tool.id);
    WorkEntry {
        id: tool.id.clone(),
        kind: work_kind(tool.kind),
        name: visible(&tool.name).into_owned(),
        detail: visible(within(&tool.detail, folder)).into_owned(),
        result: opened
            .details
            .get(&tool.id)
            .map(|detail| result(detail, full)),
        full,
        status: match tool.status {
            ToolStatus::Running => WorkStatus::Running,
            ToolStatus::Done => WorkStatus::Done,
            ToolStatus::Failed => WorkStatus::Failed,
        },
    }
}

/// What an entry shows of `detail`: both ends of a long text, and the start of a long change,
/// unless `full`.
fn result(detail: &Detail, full: bool) -> WorkResult {
    match detail {
        Detail::Text(text) => text_result(text, full, |start| start),
        Detail::Denied(reason) => text_result(reason, full, |reason| {
            tr!("chat-entry-denied", reason = reason)
        }),
        Detail::Patch(patch) => {
            let kept: usize = patch.hunks.iter().map(|hunk| hunk.lines.len()).sum();
            let limit = if full || kept <= PREVIEW_PATCH + SLACK {
                kept
            } else {
                PREVIEW_PATCH
            };
            let mut left = limit;
            let hunks = patch
                .hunks
                .iter()
                .map_while(|hunk| {
                    let taken = hunk.lines.len().min(left);
                    left -= taken;
                    (taken > 0).then(|| hunk_item(hunk, taken))
                })
                .collect();
            WorkResult::Patch {
                hunks,
                hidden: count(kept - limit),
                omitted: count(patch.omitted),
            }
        }
        Detail::Read {
            first,
            count: lines,
            total,
        } => WorkResult::Read {
            first: count(*first),
            last: count((first + lines).saturating_sub(1)),
            total: count(*total),
        },
    }
}

/// `named` makes what is shown of its start.
fn text_result(text: &Excerpt, full: bool, named: impl FnOnce(String) -> String) -> WorkResult {
    let shown = |lines: &[String]| visible(&lines.join("\n")).into_owned();
    let kept = text.start.len() + text.end.len();
    let (start, hidden, end) = if full || kept <= PREVIEW_START + PREVIEW_END + SLACK {
        (shown(&text.start), 0, shown(&text.end))
    } else {
        let last: Vec<String> = text
            .start
            .iter()
            .chain(&text.end)
            .skip(kept - PREVIEW_END)
            .cloned()
            .collect();
        (
            shown(&text.start[..PREVIEW_START.min(text.start.len())]),
            kept - PREVIEW_START.min(text.start.len()) - PREVIEW_END,
            shown(&last),
        )
    };
    WorkResult::Text {
        start: named(start),
        hidden: count(hidden),
        omitted: count(text.omitted),
        end,
    }
}

/// The first `taken` lines of `hunk`, with their numbers.
fn hunk_item(hunk: &PatchHunk, taken: usize) -> HunkItem {
    let (mut old, mut new) = (hunk.old, hunk.new);
    let next = |number: &mut u32| {
        let this = *number;
        *number = number.saturating_add(1);
        Some(this)
    };
    let lines = hunk.lines[..taken].iter().map(|line| {
        let (kind, text) = if let Some(text) = line.strip_prefix('+') {
            (LineChange::Added, text)
        } else if let Some(text) = line.strip_prefix('-') {
            (LineChange::Removed, text)
        } else {
            (LineChange::Same, line.strip_prefix(' ').unwrap_or(line))
        };
        LineItem {
            old: (kind != LineChange::Added)
                .then(|| next(&mut old))
                .flatten(),
            new: (kind != LineChange::Removed)
                .then(|| next(&mut new))
                .flatten(),
            kind,
            text: visible(text).into_owned(),
        }
    });
    HunkItem {
        context: String::new(),
        lines: lines.collect(),
    }
}

fn asker(errand: &Errand, names: &Names<'_>) -> Asker {
    Asker {
        errand: errand.talk().to_owned(),
        name: names.of_errand(errand),
        is_worker: errand.worker.is_some(),
    }
}

fn approval_item(approval: &Approval, asker: Option<Asker>) -> ApprovalItem {
    ApprovalItem {
        asker,
        id: approval.id.clone(),
        tool: visible(&approval.tool).into_owned(),
        kind: work_kind(approval.kind),
        reason: approval
            .reason
            .as_deref()
            .map(|reason| visible(reason).into_owned()),
        text: visible(&approval.text).into_owned(),
        session_scope: approval
            .session_scope
            .iter()
            .map(|scope| match scope {
                Scope::Rule(rule) => visible(rule).into_owned(),
                Scope::SameCommand => tr!("approval-same-command"),
                Scope::Edits => tr!("approval-edits"),
            })
            .collect(),
    }
}

fn queued(message: &Queued) -> QueuedItem {
    QueuedItem {
        id: message.id.clone(),
        text: message.text.clone(),
        mentions: mentions(&message.mentions),
        files: message
            .attachments
            .iter()
            .map(|file| visible(&file.name).into_owned())
            .collect(),
    }
}

pub(crate) fn attachment(file: &Attachment) -> AttachmentItem {
    AttachmentItem {
        name: visible(&file.name).into_owned(),
        path: file.path.to_string_lossy().into_owned(),
        is_image: file.is_image,
    }
}

/// The bots and files, or the commands, that fit what is typed.
pub(crate) fn completion(
    agent: &dyn Agent,
    place: ComposePlace,
    of: Completing,
    files: &[String],
    commands: &[Command],
    bots: &[(PointedBot, String)],
    project: &str,
) -> Option<CompletionList> {
    let items: Vec<CompletionItem> = match &of {
        Completing::File { text } => bots
            .iter()
            .filter(|(bot, _)| fits(&bot.bot.name, text))
            .map(|(bot, role)| CompletionItem {
                insert: format!("@{}", bot.bot.name),
                title: shown(&bot.bot.name),
                detail: {
                    let origin = if bot.of_project {
                        tr!(
                            "errand-origin-project",
                            project = visible(project).into_owned()
                        )
                    } else {
                        tr!("errand-origin-own")
                    };
                    let role = Some(shown(first_line(role))).filter(|role| !role.is_empty());
                    let parts: Vec<String> = std::iter::once(origin).chain(role).collect();
                    parts.join(" · ")
                },
                kind: CompletionKind::Bot { bot: bot.clone() },
            })
            .chain(ranked_files(agent, text, files))
            .collect(),
        Completing::Command { text } => rank(
            text,
            commands.iter().map(|command| command.name.as_str()),
            MAX_COMPLETIONS,
        )
        .into_iter()
        .filter_map(|name| commands.iter().find(|command| command.name == name))
        .map(|command| CompletionItem {
            insert: format!("/{} ", command.name),
            title: format!("/{}", visible(&command.name)),
            detail: visible(first_line(&command.description)).into_owned(),
            kind: CompletionKind::Command,
        })
        .collect(),
    };
    (!items.is_empty()).then_some(CompletionList { place, of, items })
}

fn fits(name: &str, typed: &str) -> bool {
    name.to_lowercase().contains(&typed.to_lowercase())
}

fn ranked_files(
    agent: &dyn Agent,
    typed: &str,
    files: &[String],
) -> impl Iterator<Item = CompletionItem> {
    let files = rank(typed, files.iter().map(String::as_str), MAX_COMPLETIONS);
    files.into_iter().map(|file| {
        let is_folder = file.ends_with('/');
        let path = file.trim_end_matches('/');
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        CompletionItem {
            // After a folder, the user goes on to what is in it.
            insert: format!(
                "{}{}",
                agent.mention(file),
                if is_folder { "" } else { " " }
            ),
            title: visible_in_one_line(name).into_owned(),
            detail: visible_in_one_line(parent).into_owned(),
            kind: if is_folder {
                CompletionKind::Folder
            } else {
                CompletionKind::File
            },
        }
    })
}

fn inquiry_item(inquiry: &Inquiry, asker: Option<Asker>) -> InquiryItem {
    InquiryItem {
        asker,
        id: inquiry.id.clone(),
        questions: inquiry
            .questions
            .iter()
            .map(|question| QuestionItem {
                text: shown(&question.text),
                header: shown(&question.header),
                choices: question
                    .choices
                    .iter()
                    .map(|choice| ChoiceItem {
                        label: shown(&choice.label),
                        detail: shown(&choice.detail),
                    })
                    .collect(),
                multiple: question.multiple,
            })
            .collect(),
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

/// `detail` from the project's folder on, if it is a path in it.
fn within<'a>(detail: &'a str, folder: Option<&Path>) -> &'a str {
    folder
        .and_then(Path::to_str)
        .and_then(|folder| detail.strip_prefix(folder)?.strip_prefix('/'))
        .unwrap_or(detail)
}

/// What a waiting session's row shows of the approval.
fn headline(approval: &Approval, folder: Option<&Path>) -> String {
    let line = first_line(&approval.detail);
    let line = if line.is_empty() {
        &approval.tool
    } else {
        within(line, folder)
    };
    visible(line).into_owned()
}

fn work_kind(kind: ToolKind) -> WorkKind {
    match kind {
        ToolKind::Command => WorkKind::Command,
        ToolKind::Edit => WorkKind::Edit,
        ToolKind::Read => WorkKind::Read,
        ToolKind::Search => WorkKind::Search,
        ToolKind::Memory => WorkKind::Memory,
        ToolKind::Other => WorkKind::Other,
    }
}

pub(crate) fn queue_state(state: queue::QueueState) -> QueueState {
    match state {
        queue::QueueState::Goes => QueueState::Goes,
        queue::QueueState::OnHold => QueueState::OnHold,
        queue::QueueState::AtLimit => QueueState::AtLimit,
        queue::QueueState::AfterReset => QueueState::AfterReset,
        queue::QueueState::Lost => QueueState::Lost,
    }
}

fn status_of(session: &Session, live: Option<&Live>, activity: Activity) -> SessionStatus {
    let is_stopping = live.is_some_and(Live::is_stopping);
    match status(session.status(activity)) {
        SessionStatus::Working if is_stopping => SessionStatus::Stopping,
        status => status,
    }
}

fn status(status: Status) -> SessionStatus {
    match status {
        Status::NeedsApproval => SessionStatus::NeedsApproval,
        Status::Working => SessionStatus::Working,
        Status::Failed => SessionStatus::Failed,
        Status::CutOff => SessionStatus::CutOff,
        Status::Stuck => SessionStatus::Stuck,
        Status::AwaitsPush => SessionStatus::AwaitsPush,
        Status::Rewound => SessionStatus::Rewound,
        Status::Halfway => SessionStatus::Halfway,
        Status::Done => SessionStatus::Done,
        Status::PullEnded => SessionStatus::PullEnded,
        Status::Returned => SessionStatus::Returned,
        Status::Snoozed => SessionStatus::Snoozed,
        Status::Booked => SessionStatus::Booked,
        Status::AsksToResume => SessionStatus::AsksToResume,
        Status::Idle => SessionStatus::Idle,
    }
}

/// `None` where there is nothing to say.
fn meaning(status: &SessionStatus) -> Option<StateMeaning> {
    Some(match status {
        SessionStatus::Failed | SessionStatus::Stuck => StateMeaning::Failed,
        SessionStatus::Done => StateMeaning::Done,
        SessionStatus::NeedsApproval
        | SessionStatus::Halfway
        | SessionStatus::CutOff
        | SessionStatus::AwaitsPush
        | SessionStatus::Rewound
        | SessionStatus::Returned
        | SessionStatus::AsksToResume => StateMeaning::Waits,
        SessionStatus::Working | SessionStatus::Stopping => StateMeaning::Working,
        SessionStatus::PullEnded | SessionStatus::Booked => StateMeaning::Other,
        SessionStatus::Snoozed | SessionStatus::Idle => return None,
    })
}

/// A run that ended waits for nobody: its session does, if anything.
pub(crate) fn run_meaning(result: &RunResult) -> StateMeaning {
    match result {
        RunResult::Failed => StateMeaning::Failed,
        RunResult::Done => StateMeaning::Done,
        RunResult::Waits => StateMeaning::Waits,
        RunResult::Running => StateMeaning::Working,
        RunResult::Booked | RunResult::Stopped | RunResult::Interrupted | RunResult::Limited => {
            StateMeaning::Other
        }
    }
}

pub(crate) fn errand_meaning(state: errand::State, needs_user: bool) -> StateMeaning {
    match state {
        errand::State::Running if needs_user => StateMeaning::Waits,
        errand::State::Running => StateMeaning::Working,
        errand::State::Done => StateMeaning::Done,
        errand::State::Failed => StateMeaning::Failed,
        errand::State::Stopped
        | errand::State::CutOff
        | errand::State::Limited
        | errand::State::TimedOut => StateMeaning::Other,
    }
}

/// One that goes on is only told: a server may run for days, and a spinner shows it. One that cannot
/// be stopped asks nothing of the user: stopping it has failed.
pub(crate) fn operation_meaning(run: &RunState) -> StateMeaning {
    match run {
        RunState::Done => StateMeaning::Done,
        RunState::Failed | RunState::Stuck => StateMeaning::Failed,
        RunState::Runs | RunState::Lingers | RunState::Stops | RunState::Stopped => {
            StateMeaning::Other
        }
    }
}

pub(crate) fn shell_meaning(stage: &ShellStage) -> StateMeaning {
    match stage {
        ShellStage::Stuck => StateMeaning::Failed,
        ShellStage::Goes | ShellStage::Stops | ShellStage::Ended { .. } => StateMeaning::Other,
    }
}

pub(crate) fn bot_of(workspace: &Workspace, bots: &Bots, session: &Session) -> Option<BotItem> {
    if let Some(own) = &session.project_bot {
        let look = Look { symbol: own.symbol };
        return Some(bot(&own.id, &own.name, &look));
    }
    let folder = session.bot.as_deref()?;
    let name = &bots.own(folder)?.bot.as_ref().ok()?.name;
    Some(bot(folder, name, &own_look(workspace, folder)))
}

/// Those that sessions of the project can begin with.
fn bot_entries(workspace: &Workspace, project: Option<&Project>, bots: &Bots) -> Vec<BotEntry> {
    let found = bots.of(project);
    let place = |bot: &FoundBot| {
        let mut known = workspace.own_bots.iter();
        known
            .position(|known| known.folder == bot.folder)
            .unwrap_or(usize::MAX)
    };
    let mut own: Vec<&FoundBot> = bots.own.iter().collect();
    own.sort_by_key(|bot| place(bot));
    let own = own
        .into_iter()
        .map(|bot| bot_entry(None, &own_look(workspace, &bot.folder), bot, found));
    let of_project = project.into_iter().flat_map(|project| {
        found.iter().map(|bot| {
            let look = look_of(project, &bot.folder);
            bot_entry(Some(project), &look, bot, &bots.own)
        })
    });
    of_project.chain(own).collect()
}

/// Whose a bot is, in a word: the user's own, or the project's.
fn whose(project: Option<&str>) -> String {
    project.map_or_else(
        || tr!("errand-whose-own"),
        |project| visible(project).into_owned(),
    )
}

/// Whose the bot `name` is, if one of `others` has the same name. Those of the project are the
/// others of the user's own, and the other way around.
pub(crate) fn origin(name: &str, project: Option<&Project>, others: &[FoundBot]) -> Option<String> {
    let mut others = others.iter().filter_map(|other| other.bot.as_ref().ok());
    let is_shared = others.any(|other| same_name(&other.name, name));
    is_shared.then(|| whose(project.map(|project| &*project.name)))
}

fn bot_entry(
    project: Option<&Project>,
    look: &Look,
    found: &FoundBot,
    others: &[FoundBot],
) -> BotEntry {
    let (name, description, problem) = match &found.bot {
        Ok(bot) => (bot.name.clone(), bot.description.clone(), None),
        Err(problem) => (
            visible_in_one_line(&found.folder).into_owned(),
            String::new(),
            Some(problem.text()),
        ),
    };
    BotEntry {
        project: project.map(|project| project.id.clone()),
        bot: bot(&found.folder, &name, look),
        origin: found
            .bot
            .as_ref()
            .ok()
            .and_then(|bot| origin(&bot.name, project, others)),
        description,
        problem,
    }
}

pub(crate) fn bot(folder: &str, name: &str, look: &Look) -> BotItem {
    BotItem {
        id: folder.to_owned(),
        name: name.to_owned(),
        symbol: bot_symbol(look.symbol),
    }
}

fn bot_symbol(symbol: Symbol) -> BotSymbol {
    match symbol {
        Symbol::Sparkles => BotSymbol::Sparkles,
        Symbol::Glasses => BotSymbol::Glasses,
        Symbol::Beacon => BotSymbol::Beacon,
        Symbol::Hammer => BotSymbol::Hammer,
        Symbol::Ladybug => BotSymbol::Ladybug,
        Symbol::Checklist => BotSymbol::Checklist,
        Symbol::Document => BotSymbol::Document,
        Symbol::Shield => BotSymbol::Shield,
        Symbol::Wand => BotSymbol::Wand,
        Symbol::Magnifier => BotSymbol::Magnifier,
        Symbol::Box => BotSymbol::Box,
        Symbol::Brush => BotSymbol::Brush,
    }
}

/// `path` as it is shown, in one line.
pub(crate) fn with_tilde(path: &Path) -> String {
    let path = match path.strip_prefix(redshift_protocol::place::home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    };
    visible_in_one_line(&path).into_owned()
}

pub(crate) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "times are far below 2^53 seconds"
)]
pub(crate) fn seconds(time: i64) -> f64 {
    time as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use redshift_core::detail::Patch;
    use redshift_core::errand::Said;
    use redshift_core::timeline::{Item, Timeline};

    #[test]
    fn a_changed_file_shows_its_name_with_hidden_characters_and_is_known_by_its_path() {
        for (path, name) in [
            ("src/a b.rs", "src/a b.rs"),
            ("a\u{202E}sr.txt", "a⟨U+202E⟩sr.txt"),
            ("a.rs\nb\tc", "a.rs⟨U+000A⟩b⟨U+0009⟩c"),
            ("not utf-8 \u{FFFD}", "not utf-8 \u{FFFD}"),
        ] {
            let file = file_item(&FileDiff {
                path: path.to_owned(),
                old_path: Some(path.to_owned()),
                change: redshift_git::Change::Renamed,
                added: 0,
                removed: 0,
                binary: false,
                cut: false,
                hunks: Vec::new(),
            });
            assert_eq!((&*file.path, &*file.name), (path, name));
            assert_eq!(file.old_name.as_deref(), Some(name), "where it was");
            let comment = Comment {
                id: "c".into(),
                path: path.to_owned(),
                side: Side::New,
                first: 1,
                last: 1,
                excerpt: String::new(),
                is_outdated: false,
                text: "why?".into(),
                mentions: Vec::new(),
            };
            let item = comment_item(&comment);
            assert_eq!((&*item.path, &*item.name), (path, name));
            let told = redshift_core::workspace::message_with(Said::default(), &[comment], &[]);
            assert!(told.0.text.starts_with(path), "the agent gets the path");
        }
    }

    #[test]
    fn a_file_given_to_a_bot_is_known_by_its_path_and_shown_by_its_name() {
        let path = "a\n\u{202E}b.rs";
        let of = Given {
            scope: errand::Scope::Unknown,
            files: vec![errand::Changed {
                path: path.to_owned(),
                added: 1,
                removed: 0,
                hunks: Vec::new(),
                cut: false,
            }],
        };
        let file = given(&of, true).files.remove(0);
        assert_eq!((&*file.path, &*file.name), (path, "a⟨U+000A⟩⟨U+202E⟩b.rs"));
    }

    #[test]
    fn a_file_to_take_back_is_known_by_its_path_and_shown_by_its_name() {
        let path = "a\n\u{202E}b.rs";
        let file = redo_file(&Altered {
            path: path.into(),
            change: redshift_git::Change::Modified,
        });
        assert_eq!((&*file.path, &*file.name), (path, "a⟨U+000A⟩⟨U+202E⟩b.rs"));
    }

    #[test]
    fn a_bot_that_cannot_be_read_is_named_by_its_folder_in_one_line() {
        let found = FoundBot {
            folder: "a\n\u{202E}b".into(),
            bot: Err(crate::bots::Problem::TooMany),
        };
        let bot = bot_entry(None, &Look::default(), &found, &[]).bot;
        assert_eq!(
            (&*bot.id, &*bot.name),
            (&*found.folder, "a⟨U+000A⟩⟨U+202E⟩b")
        );
    }

    #[test]
    fn a_folder_shows_in_one_line_with_all_that_is_in_it() {
        let home = &redshift_protocol::place::home();
        assert_eq!(with_tilde(home), "~");
        assert_eq!(
            with_tilde(&home.join("a\n\u{202E}b")),
            "~/a⟨U+000A⟩⟨U+202E⟩b"
        );
        assert_eq!(with_tilde(Path::new("/x\ty")), "/x⟨U+0009⟩y");
    }

    #[test]
    fn what_waits_for_the_user_means_the_same_whatever_the_state() {
        let of = |status: Status| meaning(&super::status(status));
        for status in [
            Status::NeedsApproval,
            Status::Halfway,
            Status::CutOff,
            Status::AwaitsPush,
            Status::Rewound,
            Status::Returned,
            Status::AsksToResume,
        ] {
            assert_eq!(of(status), Some(StateMeaning::Waits), "{status:?}");
        }
        assert_eq!(of(Status::Stuck), of(Status::Failed));
        assert_eq!(of(Status::Failed), Some(StateMeaning::Failed));
        assert_eq!(of(Status::Done), Some(StateMeaning::Done));
        assert_eq!(of(Status::Working), Some(StateMeaning::Working));
        for status in [Status::Booked, Status::PullEnded] {
            assert_eq!(of(status), Some(StateMeaning::Other), "{status:?}");
        }
        for status in [Status::Snoozed, Status::Idle] {
            assert_eq!(of(status), None, "{status:?}");
        }
        assert_eq!(meaning(&SessionStatus::Stopping), of(Status::Working));
    }

    #[test]
    fn what_is_offered_says_what_it_is() {
        let agent = redshift_agent::agent(&AgentId::ClaudeCode).unwrap();
        let command = |name: &str| Command {
            name: name.into(),
            description: String::new(),
        };
        let bot = PointedBot {
            of_project: false,
            bot: bot("reviewer", "a reviewer", &Look::default()),
        };
        let files = ["a.rs".to_owned(), "a/".to_owned()];
        let kinds = |of: Completing| -> Vec<CompletionKind> {
            let bots = [(bot.clone(), String::new())];
            let list = completion(
                agent,
                ComposePlace::Message,
                of,
                &files,
                &[command("a")],
                &bots,
                "shop",
            )
            .unwrap();
            list.items.into_iter().map(|item| item.kind).collect()
        };
        let text = || "a".to_owned();
        assert_eq!(
            kinds(Completing::Command { text: text() }),
            [CompletionKind::Command]
        );
        let found = kinds(Completing::File { text: text() });
        assert_eq!(found.len(), 3);
        for kind in [
            CompletionKind::File,
            CompletionKind::Folder,
            CompletionKind::Bot { bot: bot.clone() },
        ] {
            assert!(found.contains(&kind), "{kind:?}");
        }
    }

    #[test]
    fn edits_that_changed_nothing_are_summed_up_as_such() {
        let edit = |id: &str, status| Tool {
            id: id.into(),
            kind: ToolKind::Edit,
            name: "Edit".into(),
            detail: id.into(),
            status,
        };
        let waits = edit("a", ToolStatus::Running);
        let (failed, done) = (edit("b", ToolStatus::Failed), edit("c", ToolStatus::Done));
        assert_eq!(summary(&[&waits, &failed]), "No changes");
        assert_eq!(summary(&[&waits, &failed, &done]), "1 file changed");
    }

    #[test]
    fn work_has_failed_when_its_last_call_did() {
        let after = |ends: &[Option<bool>]| {
            let mut timeline = Timeline::default();
            for (index, end) in ends.iter().enumerate() {
                let id = index.to_string();
                timeline.push(Item::Tool(Tool {
                    id: id.clone(),
                    kind: ToolKind::Command,
                    name: "Bash".into(),
                    detail: String::new(),
                    status: ToolStatus::Running,
                }));
                if let Some(failed) = end {
                    timeline.finish_tool(&id, *failed);
                }
            }
            match row(
                &timeline.rows()[0],
                None,
                &Opened::default(),
                None,
                &Names::default(),
            ) {
                ChatRow::Work { has_failed, .. } => has_failed,
                other => panic!("{other:?}"),
            }
        };
        assert!(after(&[Some(true)]));
        assert!(after(&[Some(false), Some(true)]));
        assert!(!after(&[Some(true), Some(false)]));
        assert!(!after(&[Some(true), None]), "the agent went on");
    }

    #[test]
    fn a_run_means_what_its_session_does_until_it_ends() {
        for (result, status) in [
            (RunResult::Running, Status::Working),
            (RunResult::Waits, Status::NeedsApproval),
            (RunResult::Booked, Status::Booked),
            (RunResult::Done, Status::Done),
            (RunResult::Failed, Status::Failed),
        ] {
            let session = meaning(&super::status(status));
            assert_eq!(Some(run_meaning(&result)), session, "{result:?}");
        }
        for result in [
            RunResult::Stopped,
            RunResult::Interrupted,
            RunResult::Limited,
        ] {
            assert_eq!(run_meaning(&result), StateMeaning::Other, "{result:?}");
        }
    }

    #[test]
    fn only_an_errand_that_goes_on_waits_for_the_user() {
        let running = errand::State::Running;
        assert_eq!(errand_meaning(running, true), StateMeaning::Waits);
        assert_eq!(errand_meaning(running, false), StateMeaning::Working);
        for (state, expected) in [
            (errand::State::Done, StateMeaning::Done),
            (errand::State::Failed, StateMeaning::Failed),
            (errand::State::Stopped, StateMeaning::Other),
            (errand::State::CutOff, StateMeaning::Other),
            (errand::State::Limited, StateMeaning::Other),
            (errand::State::TimedOut, StateMeaning::Other),
        ] {
            for needs_user in [false, true] {
                assert_eq!(errand_meaning(state, needs_user), expected, "{state:?}");
            }
        }
    }

    #[test]
    fn a_title_from_github_hides_nothing() {
        let mut pull = publish::tests::pull("[]");
        pull.title = "Add \u{202E}zip".to_owned();
        assert_eq!(pull_item(&pull).title, "Add ⟨U+202E⟩zip");
    }

    #[test]
    fn why_a_turn_failed_hides_nothing() {
        let text = || "no \u{202E}access".to_owned();
        for notice in [
            Notice::failed(text()),
            Notice::Unprepared { text: text() },
            Notice::Failed {
                text: text(),
                needs_setup: false,
                at_limit: true,
                resets_at: None,
            },
        ] {
            match notice_row(0, &notice, None) {
                ChatRow::Failed { text, .. } => assert_eq!(text, "no ⟨U+202E⟩access"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn what_git_says_of_changes_hides_nothing() {
        let hidden = |text: &str| format!("{text}\u{202E}");
        let mut of = Changes::default();
        of.loaded.base = Some(hidden("main"));
        of.loaded.state = ChangesState::Failed { text: hidden("no") };
        of.loaded.files = vec![FileDiff {
            path: "a.rs".into(),
            old_path: None,
            change: Change::Modified,
            added: 0,
            removed: 0,
            binary: false,
            cut: false,
            hunks: vec![redshift_git::Hunk {
                context: hidden("fn a()"),
                lines: Vec::new(),
            }],
        }];
        let shown = changes(&Workspace::default(), &HashMap::new(), &of, Vec::new());
        assert_eq!(shown.base.unwrap(), "main⟨U+202E⟩");
        let text = "no⟨U+202E⟩".into();
        assert_eq!(shown.state, ChangesState::Failed { text });
        assert_eq!(shown.files[0].hunks[0].context, "fn a()⟨U+202E⟩");
    }

    #[test]
    fn a_file_is_offered_by_a_name_that_hides_nothing_and_inserted_as_it_is() {
        let agent = redshift_agent::agent(&AgentId::ClaudeCode).unwrap();
        let files = ["a\u{202E}/b\n\u{202E}.rs".to_owned()];
        let of = Completing::File { text: "b".into() };
        let item = completion(agent, ComposePlace::Message, of, &files, &[], &[], "")
            .unwrap()
            .items
            .remove(0);
        assert_eq!(
            (&*item.title, &*item.detail),
            ("b⟨U+000A⟩⟨U+202E⟩.rs", "a⟨U+202E⟩")
        );
        assert!(item.insert.contains(&files[0]), "{}", item.insert);
    }

    #[test]
    fn a_pull_request_waits_for_the_user_only_if_its_checks_do() {
        for (checks, expected) in [
            (ChecksState::None, StateMeaning::Other),
            (ChecksState::Pending, StateMeaning::Other),
            (ChecksState::Held, StateMeaning::Waits),
            (ChecksState::Passed, StateMeaning::Done),
            (ChecksState::Failed, StateMeaning::Failed),
        ] {
            for state in [PullState::Draft, PullState::Open] {
                assert_eq!(pull_meaning(&state, &checks, false), expected);
                assert_eq!(pull_meaning(&state, &checks, true), StateMeaning::Failed);
            }
            for state in [PullState::Merged, PullState::Closed] {
                assert_eq!(pull_meaning(&state, &checks, true), StateMeaning::Other);
            }
        }
    }

    #[test]
    fn what_cannot_be_stopped_has_failed_in_a_run_and_in_a_shell() {
        assert_eq!(operation_meaning(&RunState::Stuck), StateMeaning::Failed);
        assert_eq!(shell_meaning(&ShellStage::Stuck), StateMeaning::Failed);
        assert_eq!(operation_meaning(&RunState::Stops), StateMeaning::Other);
        assert_eq!(shell_meaning(&ShellStage::Stops), StateMeaning::Other);
    }

    #[test]
    fn a_long_output_shows_its_ends_until_asked() {
        let text: Vec<String> = (1..=30).map(|n| n.to_string()).collect();
        let detail = Detail::Text(Excerpt::of(&text.join("\n")));
        assert_eq!(
            result(&detail, false),
            WorkResult::Text {
                start: "1\n2\n3\n4".into(),
                hidden: 20,
                omitted: 0,
                end: "25\n26\n27\n28\n29\n30".into(),
            }
        );
        let WorkResult::Text { start, hidden, .. } = result(&detail, true) else {
            panic!("a text");
        };
        assert_eq!((start.lines().count(), hidden), (30, 0));
        let one_line = Detail::Text(Excerpt::of("x"));
        assert!(matches!(
            result(&one_line, false),
            WorkResult::Text { hidden: 0, .. }
        ));
    }

    #[test]
    fn a_call_that_was_denied_says_so_with_the_reason() {
        let denied = Detail::Denied(Excerpt::of("It deletes\u{202E} all."));
        let kept = serde_json::to_string(&denied).unwrap();
        assert_eq!(serde_json::from_str::<Detail>(&kept).unwrap(), denied);
        let WorkResult::Text { start, .. } = result(&denied, false) else {
            panic!("a text");
        };
        let reason = "It deletes⟨U+202E⟩ all.";
        assert_eq!(start, tr!("chat-entry-denied", reason = reason));
        assert!(start.ends_with(reason), "{start}");
    }

    #[test]
    fn lines_of_a_change_are_numbered() {
        let lines = [" a", "-b", "+B\u{202E}", " c"].map(str::to_owned);
        let patch = Patch::of([PatchHunk {
            old: 7,
            new: 9,
            lines: lines.to_vec(),
        }]);
        let WorkResult::Patch { hunks, .. } = result(&Detail::Patch(patch), false) else {
            panic!("a change");
        };
        let numbers: Vec<_> = hunks[0]
            .lines
            .iter()
            .map(|line| (line.old, line.new))
            .collect();
        assert_eq!(
            numbers,
            [
                (Some(7), Some(9)),
                (Some(8), None),
                (None, Some(10)),
                (Some(9), Some(11))
            ]
        );
        assert_eq!(hunks[0].lines[2].text, "B⟨U+202E⟩");
    }
}
