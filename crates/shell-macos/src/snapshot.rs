// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Builds what the screens show from the app's state.

use std::collections::HashMap;
use std::path::Path;

use redshift_agent::{Approval, claude, tool};
use redshift_core::timeline::{Notice, Row, Tool, ToolKind, ToolStatus, WorkCounts};
use redshift_core::workspace::{Bot, Mode, Status, Task, Tint, Workspace, monogram};

use crate::controller::Live;
use crate::swift_ui::contract::{
    AgentMode, ApprovalItem, BotItem, BotTint, ChatRow, ChatSnapshot, ModelItem, ProjectItem,
    SidebarSnapshot, TaskHeader, TaskItem, TaskStatus, WorkEntry, WorkKind, WorkStatus,
};

/// A proper name.
const AGENT_NAME: &str = "Claude Code";

/// The branch of each project that has one, by project ID.
pub(crate) type Branches = HashMap<String, String>;

pub(crate) fn sidebar(
    workspace: &Workspace,
    lives: &HashMap<String, Live>,
    branches: &Branches,
) -> SidebarSnapshot {
    let task_item = |task: &Task| {
        let live = lives.get(&task.id);
        TaskItem {
            id: task.id.clone(),
            title: task.title.clone(),
            status: status(task.status(live.map_or_default(Live::activity))),
            waiting_for: live
                .and_then(|live| live.approvals.first())
                .map(|approval| headline(approval, folder_of(workspace, task))),
            branch: branches.get(&task.project).cloned(),
            updated_at: seconds(task.updated_at),
            agent: AGENT_NAME.to_owned(),
            bot: bot_of(workspace, task),
        }
    };
    SidebarSnapshot {
        bots: workspace.bots.iter().map(bot).collect(),
        projects: workspace
            .projects
            .iter()
            .map(|project| ProjectItem {
                id: project.id.clone(),
                name: project.name.clone(),
                monogram: monogram(&project.name),
                path: with_tilde(&project.path),
                expanded: project.expanded,
                tasks: workspace.tasks_of(&project.id).map(task_item).collect(),
            })
            .collect(),
        selected: workspace.selected.clone(),
    }
}

/// The chat with all of its rows (`keep` is 0).
pub(crate) fn chat(
    workspace: &Workspace,
    lives: &HashMap<String, Live>,
    branches: &Branches,
    sidebar_shown: bool,
) -> ChatSnapshot {
    let task = workspace
        .selected
        .as_deref()
        .and_then(|id| workspace.task(id));
    let live = task.and_then(|task| lives.get(&task.id));
    let others_waiting = workspace
        .tasks
        .iter()
        .filter(|other| task.is_none_or(|task| task.id != other.id))
        .filter(|other| {
            lives
                .get(&other.id)
                .is_some_and(|live| !live.approvals.is_empty())
        })
        .count();
    ChatSnapshot {
        has_projects: !workspace.projects.is_empty(),
        task: task.and_then(|task| header(workspace, task, branches)),
        keep: 0,
        rows: live.map_or_else(Vec::new, |live| {
            let folder = task.and_then(|task| folder_of(workspace, task));
            live.timeline
                .rows()
                .iter()
                .map(|item| row(item, folder))
                .collect()
        }),
        approvals: live.map_or_else(Vec::new, |live| {
            live.approvals.iter().map(approval_item).collect()
        }),
        working_since: live.and_then(|live| live.working_since).map(seconds),
        others_waiting: count(others_waiting),
        sidebar_shown,
    }
}

fn header(workspace: &Workspace, task: &Task, branches: &Branches) -> Option<TaskHeader> {
    let project = workspace.project(&task.project)?;
    Some(TaskHeader {
        id: task.id.clone(),
        title: task.title.clone(),
        project: project.name.clone(),
        monogram: monogram(&project.name),
        path: with_tilde(&project.path),
        branch: branches.get(&project.id).cloned(),
        agent: AGENT_NAME.to_owned(),
        bot: bot_of(workspace, task),
        mode: match task.mode {
            Mode::Ask => AgentMode::Ask,
            Mode::AcceptEdits => AgentMode::AcceptEdits,
            Mode::Auto => AgentMode::Auto,
            Mode::Full => AgentMode::Full,
        },
        model: task.model.clone(),
        models: claude::MODELS
            .iter()
            .map(|model| ModelItem {
                id: model.id.to_owned(),
                name: model.name.to_owned(),
            })
            .collect(),
    })
}

fn row(row: &Row<'_>, folder: Option<&Path>) -> ChatRow {
    match row {
        Row::User { id, text } => ChatRow::User {
            id: count(*id),
            text: (*text).to_owned(),
        },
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
            entries: tools.iter().map(|tool| entry(tool, folder)).collect(),
        },
        Row::Notice { id, notice } => match notice {
            Notice::Interrupted => ChatRow::Interrupted { id: count(*id) },
            Notice::Failed { text } => ChatRow::Failed {
                id: count(*id),
                text: text.clone(),
            },
        },
        Row::TurnEnd { id, seconds } => ChatRow::TurnEnd {
            id: count(*id),
            seconds: u32::try_from(*seconds).unwrap_or(u32::MAX),
        },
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
    parts.join(" · ")
}

fn entry(tool: &Tool, folder: Option<&Path>) -> WorkEntry {
    WorkEntry {
        id: tool.id.clone(),
        kind: work_kind(tool.kind),
        name: tool.name.clone(),
        detail: within(&tool.detail, folder).to_owned(),
        status: match tool.status {
            ToolStatus::Running => WorkStatus::Running,
            ToolStatus::Done => WorkStatus::Done,
            ToolStatus::Failed => WorkStatus::Failed,
        },
    }
}

fn approval_item(approval: &Approval) -> ApprovalItem {
    ApprovalItem {
        id: approval.id.clone(),
        tool: approval.tool.clone(),
        kind: work_kind(tool::describe(&approval.tool, &approval.input).0),
        reason: approval.reason.clone(),
        text: tool::full_text(&approval.tool, &approval.input),
        session_scope: approval.session_scope(),
    }
}

/// What a waiting task's row shows of the approval.
fn folder_of<'a>(workspace: &'a Workspace, task: &Task) -> Option<&'a Path> {
    Some(&workspace.project(&task.project)?.path)
}

/// `detail` from the project's folder on, if it is a path in it.
fn within<'a>(detail: &'a str, folder: Option<&Path>) -> &'a str {
    folder
        .and_then(Path::to_str)
        .and_then(|folder| detail.strip_prefix(folder)?.strip_prefix('/'))
        .unwrap_or(detail)
}

fn headline(approval: &Approval, folder: Option<&Path>) -> String {
    let (_, detail) = tool::describe(&approval.tool, &approval.input);
    let line = detail.lines().next().unwrap_or_default();
    if line.is_empty() {
        approval.tool.clone()
    } else {
        within(line, folder).to_owned()
    }
}

fn work_kind(kind: ToolKind) -> WorkKind {
    match kind {
        ToolKind::Command => WorkKind::Command,
        ToolKind::Edit => WorkKind::Edit,
        ToolKind::Read => WorkKind::Read,
        ToolKind::Search => WorkKind::Search,
        ToolKind::Other => WorkKind::Other,
    }
}

fn status(status: Status) -> TaskStatus {
    match status {
        Status::NeedsApproval => TaskStatus::NeedsApproval,
        Status::Working => TaskStatus::Working,
        Status::Failed => TaskStatus::Failed,
        Status::Done => TaskStatus::Done,
        Status::Idle => TaskStatus::Idle,
    }
}

fn bot_of(workspace: &Workspace, task: &Task) -> Option<BotItem> {
    task.bot
        .as_deref()
        .and_then(|id| workspace.bot(id))
        .map(bot)
}

fn bot(bot: &Bot) -> BotItem {
    BotItem {
        id: bot.id.clone(),
        name: bot.name.clone(),
        instructions: bot.instructions.clone(),
        symbol: bot.symbol.clone(),
        tint: match bot.tint {
            Tint::Green => BotTint::Green,
            Tint::Orange => BotTint::Orange,
            Tint::Yellow => BotTint::Yellow,
            Tint::Blue => BotTint::Blue,
            Tint::Purple => BotTint::Purple,
        },
    }
}

fn with_tilde(path: &Path) -> String {
    match path.strip_prefix(crate::profile::home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "times are far below 2^53 seconds"
)]
fn seconds(time: i64) -> f64 {
    time as f64
}
