// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Projects, their sessions, and the bots. A session is one conversation with an agent.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::agent::AgentId;
use crate::bot::Skill;
use crate::clearing::{Cleared, Hindered};
use crate::delegation::Delegation;
use crate::id::new_id;
use crate::limit::{Limit, Stage};
use crate::lost::Lost;
use crate::operation::Operation;
use crate::queue::Queue;
use crate::rewind::{Cut, Halfway};
use crate::watch::{News, Watch};

/// Characters of the first message used as a session's title.
const TITLE_LENGTH: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub expanded: bool,
    /// A shell command that prepares a new worktree; empty for none.
    pub setup: String,
    /// A shell command that runs before a worktree is removed; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cleanup: String,
    /// What the user can run in a session's folder; the first has a button of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<Operation>,
    /// Kept here because the project's bots are files that anyone can write, by folder name.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub bots: HashMap<String, KnownBot>,
    /// The list of its archived sessions is open.
    pub archive_expanded: bool,
    /// The list of its inactive sessions is open.
    #[serde(default)]
    pub inactive_expanded: bool,
}

/// What the user decided about a project's bot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownBot {
    /// The mark of the content that the user agreed to.
    pub agreed: Option<String>,
    pub look: Option<Look>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// An SF Symbol.
    pub symbol: String,
    pub tint: Tint,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            symbol: "sparkles".to_owned(),
            tint: Tint::Blue,
        }
    }
}

/// Where a session works.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Place {
    /// The project's folder, shared with other sessions.
    Folder,
    /// A worktree of its own, made at the first message if the project is in a repository.
    NewWorktree,
    Worktree(Worktree),
    /// It had a worktree, and gets that back when it goes on.
    Cleared(Cleared),
}

impl Place {
    /// The user can still choose another.
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Folder | Self::NewWorktree)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub root: PathBuf,
    /// The folder in it that corresponds to the project's.
    pub folder: PathBuf,
    pub branch: String,
    /// The commit it started from.
    pub base: String,
    pub base_branch: Option<String>,
}

/// What an agent may do without asking, the strictest first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Asks before commands and edits.
    Ask,
    /// Edits files; asks before commands.
    AcceptEdits,
    /// The agent's own reviewer decides what needs asking.
    #[default]
    Auto,
    /// Never asks.
    Full,
}

impl Mode {
    pub const ALL: [Self; 4] = [Self::Ask, Self::AcceptEdits, Self::Auto, Self::Full];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tint {
    Green,
    Orange,
    Yellow,
    Blue,
    Purple,
}

/// A bot of the user's own, which every project has. The rest of it is in its folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnBot {
    pub folder: String,
    pub look: Look,
}

/// An agent with standing instructions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bot {
    /// The name of its folder.
    pub id: String,
    pub name: String,
    pub instructions: String,
    /// An SF Symbol.
    pub symbol: String,
    pub tint: Tint,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<Skill>,
}

/// The bot a new session begins with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Worker {
    /// One of the user's own, by its folder.
    Bot(String),
    /// A copy of a bot of the project.
    ProjectBot(Bot),
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is saved under its own name"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub project: String,
    /// The automatic name. Empty until the first message.
    pub title: String,
    /// What the user calls it instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given_name: Option<String>,
    pub agent: AgentId,
    /// One of the user's own bots, by its folder.
    pub bot: Option<String>,
    /// A bot of the project as it was when the session began; its file may change or go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_bot: Option<Bot>,
    /// `None` is the agent's default.
    pub model: Option<String>,
    /// How much the agent thinks. `None` is its default.
    pub effort: Option<String>,
    pub mode: Mode,
    #[serde(default, skip_serializing_if = "Delegation::is_off")]
    pub delegation: Delegation,
    /// The agent was not told yet that it changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delegation_news: bool,
    pub place: Place,
    /// The agent's ID of the conversation. `None` until an agent that chooses it has told it.
    pub conversation: Option<String>,
    /// The agent has saved the conversation, so it is resumed rather than started.
    pub started: bool,
    /// The conversation begins as a copy of another one up to here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<Cut>,
    /// The agent's ID of the last message of the last turn; `None` while a turn runs, and when it
    /// is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    /// Seconds since 1970.
    pub updated_at: i64,
    /// How the last turn ended, until the user looks at it.
    pub unseen: Option<Outcome>,
    /// The app ended while something went on there, and the user has not looked since.
    pub cut_off: bool,
    /// What goes on there. If a launch finds it, the app ended meanwhile without a word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_work: Option<AtWork>,
    pub archived: bool,
    /// Seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<i64>,
    /// The project's setup command has to run in its worktree before the agent goes on, as that was
    /// cleaned up and then stayed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_owed: bool,
    /// What kept its worktree the last time that was to be deleted by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hindered: Option<Hindered>,
    /// It was taken out of the archive, so it does not go there by itself again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unarchived: bool,
    /// Seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<i64>,
    /// A snooze is over and the user has not looked since.
    pub returned: bool,
    /// The merged pull request after which the user chose to keep the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_after: Option<u32>,
    /// Written on the changes and not sent yet.
    pub comments: Vec<Comment>,
    /// Sent one by one, each when the turn before it is done.
    #[serde(default, skip_serializing_if = "Queue::is_empty")]
    pub queue: Queue,
    /// Stays after its pull request is merged or closed, until the user begins another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<Watch>,
    /// The pull request about whose watching the user was asked last and decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch_answered: Option<u32>,
    /// The agent reached its usage limit, which may not be over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<Limit>,
    /// The agent has no record of the conversation any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost: Option<Lost>,
    /// Found out at each launch by what is kept to undo that the session started over.
    #[serde(skip)]
    pub halfway: Option<Halfway>,
    /// The port its commands were last given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// An operation failed since the user looked.
    #[serde(skip)]
    pub operation_failed: bool,
    /// The schedule that began it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
}

/// Which version of a file a line number is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Old,
    New,
}

/// What the user says about lines of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    pub path: String,
    pub side: Side,
    pub first: u32,
    pub last: u32,
    /// The lines when it was written.
    pub excerpt: String,
    pub text: String,
}

/// A message to the agent with the comments after it. It has no words of its own, so it reads the
/// same in every language.
pub fn message_with(text: &str, comments: &[Comment]) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !text.is_empty() {
        parts.push(text.to_owned());
    }
    for comment in comments {
        let mut part = format!("{}:{}", comment.path, comment.first);
        if comment.last > comment.first {
            let _ = write!(part, "-{}", comment.last);
        }
        if comment.side == Side::Old {
            part.push_str(" (before the change)");
        }
        for line in comment.excerpt.lines() {
            part.push_str("\n> ");
            part.push_str(line);
        }
        part.push_str("\n\n");
        part.push_str(&comment.text);
        parts.push(part);
    }
    parts.join("\n\n")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Done,
    Failed,
}

/// Kept while an agent, or one that works for it, is at work or waits for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AtWork {
    /// How many of the last things in the conversation the agent has not heard yet.
    pub unheard: usize,
    /// The user stopped it, and it has not ended.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
}

/// What a session's agent is doing now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Activity {
    #[default]
    Idle,
    Working,
    NeedsApproval,
}

/// The one thing a session's row says, most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    NeedsApproval,
    Working,
    /// It was started over and that was not finished.
    Halfway,
    Failed,
    /// The app ended while something went on there.
    CutOff,
    /// What the watch found is still there after all tries.
    Stuck,
    /// The session started over, so the watch waits for the user.
    Rewound,
    /// The user has to push what was done for the watch.
    AwaitsPush,
    Done,
    /// Its snooze is over.
    Returned,
    /// The watched pull request was merged or closed.
    PullEnded,
    Snoozed,
    /// It goes on by itself when its usage limit is reset.
    Booked,
    /// As that before the app quit, and the user has to say whether it still does.
    AsksToResume,
    Idle,
}

impl Session {
    /// One that nothing was said in yet, in the project's folder.
    pub(crate) fn new(project: &str, agent: &AgentId, now: i64) -> Self {
        Self {
            id: new_id(),
            project: project.to_owned(),
            title: String::new(),
            given_name: None,
            agent: agent.clone(),
            bot: None,
            project_bot: None,
            model: None,
            effort: None,
            mode: Mode::default(),
            delegation: Delegation::Off,
            delegation_news: false,
            place: Place::Folder,
            conversation: agent.new_conversation(),
            started: false,
            cut: None,
            last: None,
            updated_at: now,
            unseen: None,
            cut_off: false,
            at_work: None,
            archived: false,
            archived_at: None,
            setup_owed: false,
            hindered: None,
            unarchived: false,
            snoozed_until: None,
            returned: false,
            kept_after: None,
            comments: Vec::new(),
            queue: Queue::default(),
            watch: None,
            watch_answered: None,
            limit: None,
            lost: None,
            halfway: None,
            port: None,
            operation_failed: false,
            schedule: None,
        }
    }

    /// What it is called everywhere. Empty until the first message.
    pub fn name(&self) -> &str {
        self.given_name.as_deref().unwrap_or(&self.title)
    }

    /// Not before it has an automatic name to go back to.
    pub fn can_be_renamed(&self) -> bool {
        !self.title.is_empty()
    }

    /// Without text in `name` it has its automatic name again.
    pub fn rename(&mut self, name: &str) {
        let words: Vec<_> = name.split_whitespace().collect();
        self.given_name = Some(title_of(&words.join(" "))).filter(|name| !name.is_empty());
    }

    pub fn status(&self, activity: Activity) -> Status {
        let watch = self.watch.as_ref().filter(|_| !self.archived);
        let news = watch.and_then(|watch| watch.news);
        match (activity, self.unseen) {
            (Activity::NeedsApproval, _) => Status::NeedsApproval,
            (Activity::Working, _) => Status::Working,
            (Activity::Idle, _) if self.halfway.is_some() => Status::Halfway,
            (Activity::Idle, _) if self.snoozed_until.is_some() => Status::Snoozed,
            (Activity::Idle, Some(Outcome::Failed)) => Status::Failed,
            (Activity::Idle, _) if self.cut_off => Status::CutOff,
            (Activity::Idle, _) if news == Some(News::Stuck) => Status::Stuck,
            (Activity::Idle, _) if watch.is_some_and(|watch| watch.rewound) => Status::Rewound,
            (Activity::Idle, _) if watch.is_some_and(|watch| watch.awaits_push) => {
                Status::AwaitsPush
            }
            (Activity::Idle, Some(Outcome::Done)) => Status::Done,
            (Activity::Idle, None) if self.returned => Status::Returned,
            (Activity::Idle, None) if news == Some(News::Ended) => Status::PullEnded,
            (Activity::Idle, None) => match self.limit.map(|limit| limit.stage) {
                Some(Stage::Booked { .. }) => Status::Booked,
                Some(Stage::Asks) => Status::AsksToResume,
                _ => Status::Idle,
            },
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub projects: Vec<Project>,
    /// Newest first.
    pub sessions: Vec<Session>,
    /// In the order they are shown. A folder that is not here is shown after them.
    pub own_bots: Vec<OwnBot>,
    /// The last one that was selected on any screen. A new screen begins with it.
    pub selected: Option<String>,
}

impl Workspace {
    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    pub fn project_mut(&mut self, id: &str) -> Option<&mut Project> {
        self.projects.iter_mut().find(|project| project.id == id)
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|session| session.id == id)
    }

    pub fn session_mut(&mut self, id: &str) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|session| session.id == id)
    }

    /// Where the session's folder is, or was and will be again.
    pub fn path_of<'a>(&'a self, session: &'a Session) -> Option<&'a Path> {
        match &session.place {
            Place::Cleared(cleared) => Some(&cleared.worktree.folder),
            _ => self.folder_of(session),
        }
    }

    /// The folder a session works in, unless that was deleted.
    pub fn folder_of<'a>(&'a self, session: &'a Session) -> Option<&'a Path> {
        match &session.place {
            Place::Worktree(worktree) => Some(&worktree.folder),
            Place::Folder | Place::NewWorktree => Some(&self.project(&session.project)?.path),
            Place::Cleared(_) => None,
        }
    }

    /// The folder that is a session's to show or to copy: not that of the project while its worktree
    /// is not made yet.
    pub fn folder_to_show<'a>(&'a self, session: &'a Session) -> Option<&'a Path> {
        match session.place {
            Place::NewWorktree => None,
            _ => self.folder_of(session),
        }
    }

    pub fn sessions_of<'a>(&'a self, project: &'a str) -> impl Iterator<Item = &'a Session> {
        self.sessions
            .iter()
            .filter(move |session| session.project == project)
    }

    /// Adds the folder, or finds the project that already is that folder. Returns its ID.
    pub fn add_project(&mut self, path: &Path) -> String {
        if let Some(project) = self.projects.iter().find(|project| project.path == path) {
            return project.id.clone();
        }
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let id = new_id();
        self.projects.push(Project {
            id: id.clone(),
            name,
            path: path.to_path_buf(),
            expanded: true,
            setup: String::new(),
            cleanup: String::new(),
            operations: Vec::new(),
            bots: HashMap::new(),
            archive_expanded: false,
            inactive_expanded: false,
        });
        id
    }

    /// Removes a project from the list with its sessions. Returns the sessions' IDs.
    pub fn remove_project(&mut self, id: &str) -> Vec<String> {
        let sessions: Vec<String> = self
            .sessions_of(id)
            .map(|session| session.id.clone())
            .collect();
        for session in &sessions {
            self.remove_session(session);
        }
        self.projects.retain(|project| project.id != id);
        sessions
    }

    /// The project new sessions go to when none is named: the selected session's, else the first.
    pub fn current_project(&self, selected: Option<&str>) -> Option<&Project> {
        selected
            .and_then(|id| self.session(id))
            .and_then(|session| self.project(&session.project))
            .or_else(|| self.projects.first())
    }

    /// Selects a new session in `project`, or one there that nothing was said in yet, with the agent,
    /// model and mode of the project's latest session that the user began. Without one it has
    /// `agent`. Returns its ID.
    pub fn new_session(
        &mut self,
        project: &str,
        worker: Option<Worker>,
        place: Place,
        agent: &AgentId,
        delegation: Delegation,
        now: i64,
    ) -> Option<String> {
        self.project_mut(project)?.expanded = true;
        let (bot, project_bot) = match worker {
            Some(Worker::Bot(folder)) => (Some(folder), None),
            Some(Worker::ProjectBot(bot)) => (None, Some(bot)),
            None => (None, None),
        };
        let blank = self.sessions.iter_mut().find(|session| {
            session.project == project && session.title.is_empty() && session.agent.is_known()
        });
        let id = if let Some(session) = blank {
            session.bot = bot;
            session.project_bot = project_bot;
            session.place = place;
            session.id.clone()
        } else {
            let latest = self
                .sessions_of(project)
                .find(|session| session.agent.is_known() && session.schedule.is_none());
            let agent = latest.map_or(agent, |session| &session.agent).clone();
            let session = Session {
                bot,
                project_bot,
                model: latest.and_then(|session| session.model.clone()),
                effort: latest.and_then(|session| session.effort.clone()),
                mode: latest.map_or_default(|session| session.mode),
                delegation,
                delegation_news: false,
                place,
                ..Session::new(project, &agent, now)
            };
            let id = session.id.clone();
            self.sessions.insert(0, session);
            id
        };
        self.selected = Some(id.clone());
        Some(id)
    }

    /// Selects a session; seeing it settles how its last turn ended.
    pub fn select(&mut self, id: &str) {
        if let Some(session) = self.session_mut(id) {
            session.settle();
            self.selected = Some(id.to_owned());
        }
    }

    /// Removes a session. Returns its neighbour in the project's list, which is selected in its
    /// place where it was.
    pub fn remove_session(&mut self, id: &str) -> Option<String> {
        let next = self.leave(id);
        self.sessions.retain(|session| session.id != id);
        next
    }

    /// Archives a session. Returns its neighbour in the project's list, which is selected in its
    /// place where it was.
    pub fn archive(&mut self, id: &str, now: i64) -> Option<String> {
        let next = self.leave(id);
        if let Some(session) = self.session_mut(id) {
            session.archive(now);
        }
        next
    }

    /// Selects the neighbour of a session in its place, if it is selected. Returns the neighbour: the
    /// one after it that is not archived, or else the one before.
    fn leave(&mut self, id: &str) -> Option<String> {
        let index = self.sessions.iter().position(|session| session.id == id)?;
        let (newer, rest) = self.sessions.split_at(index);
        let (left, older) = rest.split_first()?;
        let same = |session: &&Session| session.project == left.project && !session.archived;
        let next = older
            .iter()
            .find(same)
            .or_else(|| newer.iter().rev().find(same))
            .map(|session| session.id.clone());
        if self.selected.as_deref() == Some(id) {
            self.selected = None;
            if let Some(next) = &next {
                self.select(next);
            }
        }
        next
    }

    /// Adds one of the user's own bots, or changes how it looks.
    pub fn keep_bot(&mut self, folder: &str, look: Look) {
        match self.own_bots.iter_mut().find(|bot| bot.folder == folder) {
            Some(bot) => bot.look = look,
            None => self.own_bots.push(OwnBot {
                folder: folder.to_owned(),
                look,
            }),
        }
    }

    /// The sessions of the bot go on without it.
    pub fn remove_bot(&mut self, folder: &str) {
        self.own_bots.retain(|bot| bot.folder != folder);
        for session in &mut self.sessions {
            if session.bot.as_deref() == Some(folder) {
                session.bot = None;
            }
        }
    }
}

/// A session's title: the first line with text of its first message.
pub fn title_of(message: &str) -> String {
    let line = message
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= TITLE_LENGTH {
        return line.to_owned();
    }
    let mut title: String = line.chars().take(TITLE_LENGTH - 1).collect();
    title.push('…');
    title
}

/// Two letters that stand for a project: the first of its first two words, or of its name.
pub fn monogram(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let letters: String = match words.as_slice() {
        [] => String::new(),
        [word] => word.chars().take(2).collect(),
        [first, second, ..] => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
    };
    letters.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> (Workspace, String) {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/tmp/shop"));
        (workspace, project)
    }

    /// A session that something was said in.
    fn used_session(workspace: &mut Workspace, project: &str, title: &str) -> String {
        let id = workspace
            .new_session(
                project,
                None,
                Place::Folder,
                &AgentId::ClaudeCode,
                Delegation::Off,
                0,
            )
            .unwrap();
        workspace.session_mut(&id).unwrap().title = title.into();
        id
    }

    #[test]
    fn a_folder_is_one_project() {
        let (mut workspace, project) = workspace();
        assert_eq!(workspace.add_project(Path::new("/tmp/shop")), project);
        assert_eq!(workspace.projects.len(), 1);
        assert_eq!(workspace.projects[0].name, "shop");
    }

    #[test]
    fn a_blank_session_is_used_again() {
        let (mut workspace, project) = workspace();
        let first = workspace
            .new_session(
                &project,
                None,
                Place::Folder,
                &AgentId::ClaudeCode,
                Delegation::Off,
                0,
            )
            .unwrap();
        assert_eq!(
            workspace.new_session(
                &project,
                None,
                Place::Folder,
                &AgentId::ClaudeCode,
                Delegation::Off,
                1
            ),
            Some(first.clone())
        );
        workspace.session_mut(&first).unwrap().title = "x".into();
        workspace.session_mut(&first).unwrap().mode = Mode::AcceptEdits;
        let second = workspace
            .new_session(
                &project,
                None,
                Place::Folder,
                &AgentId::ClaudeCode,
                Delegation::Off,
                2,
            )
            .unwrap();
        assert_ne!(first, second);
        assert_eq!(workspace.sessions[0].id, second, "newest first");
        assert_eq!(
            workspace.sessions[0].mode,
            Mode::AcceptEdits,
            "keeps the mode"
        );
        assert_eq!(
            workspace.new_session(
                "gone",
                None,
                Place::Folder,
                &AgentId::ClaudeCode,
                Delegation::Off,
                3
            ),
            None
        );
    }

    #[test]
    fn archiving_the_selected_session_selects_its_neighbour() {
        let (mut workspace, project) = workspace();
        let old = used_session(&mut workspace, &project, "old");
        let middle = used_session(&mut workspace, &project, "middle");
        let new = used_session(&mut workspace, &project, "new");
        workspace.select(&middle);
        assert_eq!(workspace.archive(&middle, 5).as_ref(), Some(&old));
        assert_eq!(workspace.selected.as_ref(), Some(&old));
        assert_eq!(workspace.session(&middle).unwrap().archived_at, Some(5));
        workspace.archive(&new, 5);
        assert_eq!(workspace.selected.as_ref(), Some(&old), "it stays");
        assert_eq!(workspace.archive(&old, 5), None, "all are archived");
        assert_eq!(workspace.selected, None);
    }

    #[test]
    fn removing_the_selected_session_selects_its_neighbour() {
        let (mut workspace, project) = workspace();
        let old = used_session(&mut workspace, &project, "old");
        let middle = used_session(&mut workspace, &project, "middle");
        let new = used_session(&mut workspace, &project, "new");
        workspace.select(&middle);
        workspace.session_mut(&old).unwrap().archived = true;
        workspace.remove_session(&middle);
        assert_eq!(workspace.selected.as_deref(), Some(new.as_str()));
        workspace.session_mut(&old).unwrap().archived = false;
        let middle = used_session(&mut workspace, &project, "middle");
        workspace.sessions.swap(0, 1);
        workspace.remove_session(&middle);
        assert_eq!(workspace.selected.as_deref(), Some(old.as_str()));
        assert_eq!(workspace.remove_session(&old).as_ref(), Some(&new));
        assert_eq!(workspace.selected.as_deref(), Some(new.as_str()));
        workspace.remove_session(&new);
        assert_eq!(workspace.selected, None);
    }

    #[test]
    fn removing_a_project_takes_only_its_sessions() {
        let (mut workspace, shop) = workspace();
        let api = workspace.add_project(Path::new("/tmp/api"));
        let kept = used_session(&mut workspace, &api, "kept");
        let gone = used_session(&mut workspace, &shop, "gone");
        assert_eq!(workspace.remove_project(&shop), [gone]);
        assert_eq!(workspace.sessions.len(), 1);
        assert_eq!(workspace.sessions[0].id, kept);
        assert_eq!(workspace.selected, None, "nothing left to select there");
    }

    #[test]
    fn approval_is_the_most_urgent_status() {
        let (mut workspace, project) = workspace();
        let id = used_session(&mut workspace, &project, "x");
        let session = workspace.session_mut(&id).unwrap();
        session.unseen = Some(Outcome::Done);
        assert_eq!(
            session.status(Activity::NeedsApproval),
            Status::NeedsApproval
        );
        assert_eq!(session.status(Activity::Working), Status::Working);
        assert_eq!(session.status(Activity::Idle), Status::Done);
        workspace.select(&id);
        assert_eq!(
            workspace.session(&id).unwrap().status(Activity::Idle),
            Status::Idle
        );
    }

    #[test]
    fn titles_are_one_short_line() {
        assert_eq!(title_of("\n  Fix the bug \nplease"), "Fix the bug");
        let long = title_of(&"あ".repeat(100));
        assert_eq!(long.chars().count(), TITLE_LENGTH);
        assert!(long.ends_with('…'), "says it was cut");
    }

    #[test]
    fn a_given_name_stands_before_the_automatic_one() {
        let (mut workspace, project) = workspace();
        let id = used_session(&mut workspace, &project, "Fix the bug");
        let session = workspace.session_mut(&id).unwrap();
        assert!(session.can_be_renamed());
        assert_eq!(session.name(), "Fix the bug");
        session.rename("  Login\n page ");
        assert_eq!(session.name(), "Login page");
        session.title = "Better".into();
        assert_eq!(session.name(), "Login page");
        session.rename(&"あ".repeat(100));
        assert_eq!(session.name().chars().count(), TITLE_LENGTH);
        session.rename(" \n");
        assert_eq!((session.name(), &session.given_name), ("Better", &None));
        session.title.clear();
        assert!(!session.can_be_renamed(), "nothing was sent yet");
    }

    #[test]
    fn monograms() {
        for (name, expected) in [
            ("shop", "SH"),
            ("my-hono-app", "MH"),
            ("a", "A"),
            ("ß", "SS"),
            ("--", ""),
        ] {
            assert_eq!(monogram(name), expected, "{name}");
        }
    }

    #[test]
    fn comments_follow_the_message() {
        let comment = Comment {
            id: "c".into(),
            path: "src/a.rs".into(),
            side: Side::New,
            first: 3,
            last: 4,
            excerpt: "a\nb".into(),
            text: "Why?".into(),
        };
        let old = Comment {
            side: Side::Old,
            last: 3,
            excerpt: "x".into(),
            ..comment.clone()
        };
        assert_eq!(
            message_with("Fix", &[comment, old.clone()]),
            "Fix\n\nsrc/a.rs:3-4\n> a\n> b\n\nWhy?\n\nsrc/a.rs:3 (before the change)\n> x\n\nWhy?"
        );
        assert!(
            message_with("", &[old]).starts_with("src/a.rs"),
            "comments alone"
        );
    }

    #[test]
    fn a_session_works_where_it_is_placed() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/tmp/shop"));
        let id = workspace
            .new_session(
                &project,
                None,
                Place::NewWorktree,
                &AgentId::ClaudeCode,
                Delegation::Off,
                1,
            )
            .unwrap();
        let folder = |workspace: &Workspace| {
            let session = workspace.session(&id).unwrap();
            workspace.folder_of(session).unwrap().to_path_buf()
        };
        assert_eq!(folder(&workspace), Path::new("/tmp/shop"), "none made yet");
        workspace.session_mut(&id).unwrap().place = Place::Worktree(Worktree {
            root: "/w/zip".into(),
            folder: "/w/zip/sub".into(),
            branch: "zip".into(),
            base: "abc".into(),
            base_branch: None,
        });
        assert_eq!(folder(&workspace), Path::new("/w/zip/sub"));
    }

    #[test]
    fn a_blank_session_takes_another_bot() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/shop"));
        let mut begin = |worker| {
            let id = workspace
                .new_session(
                    &project,
                    Some(worker),
                    Place::Folder,
                    &AgentId::ClaudeCode,
                    Delegation::Off,
                    0,
                )
                .unwrap();
            let session = workspace.session(&id).unwrap().clone();
            (id, session.bot, session.project_bot)
        };
        let copy = bot("review", "Own");
        let (id, own, project_bot) = begin(Worker::ProjectBot(copy.clone()));
        assert_eq!((own, project_bot), (None, Some(copy)));
        assert_eq!(begin(Worker::Bot("x".into())), (id, Some("x".into()), None));
    }

    fn bot(id: &str, instructions: &str) -> Bot {
        Bot {
            id: id.into(),
            name: "Reviewer".into(),
            instructions: instructions.into(),
            symbol: "hammer".into(),
            tint: Tint::Purple,
            skills: Vec::new(),
        }
    }

    #[test]
    fn sessions_go_on_without_a_bot_that_is_removed() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/shop"));
        workspace.keep_bot("A", Look::default());
        let id = workspace
            .new_session(
                &project,
                Some(Worker::Bot("A".into())),
                Place::Folder,
                &AgentId::ClaudeCode,
                Delegation::Off,
                0,
            )
            .unwrap();
        workspace.remove_bot("A");
        assert_eq!(workspace.session(&id).unwrap().bot, None);
        assert_eq!(workspace.own_bots, []);
    }
}
