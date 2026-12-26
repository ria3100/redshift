// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Projects, their tasks, and the bots. A task is one conversation with an agent.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::id::new_id;

/// Characters of the first message used as a task's title.
const TITLE_LENGTH: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub expanded: bool,
}

/// What an agent may do without asking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Asks before commands and edits.
    #[default]
    Ask,
    /// Edits files; asks before commands.
    AcceptEdits,
    /// The agent's own reviewer decides what needs asking.
    Auto,
    /// Never asks.
    Full,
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

/// An agent with standing instructions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bot {
    pub id: String,
    pub name: String,
    pub instructions: String,
    /// An SF Symbol.
    pub symbol: String,
    pub tint: Tint,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub project: String,
    /// Empty until the first message.
    pub title: String,
    pub bot: Option<String>,
    /// `None` is the agent's default.
    pub model: Option<String>,
    pub mode: Mode,
    /// The agent's ID of the conversation, chosen here.
    pub conversation: String,
    /// The agent has saved the conversation, so it is resumed rather than started.
    pub started: bool,
    /// Seconds since 1970.
    pub updated_at: i64,
    /// How the last turn ended, until the user looks at it.
    pub unseen: Option<Outcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Done,
    Failed,
}

/// What a task's agent is doing now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Activity {
    #[default]
    Idle,
    Working,
    NeedsApproval,
}

/// The one thing a task's row says, most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    NeedsApproval,
    Working,
    Failed,
    Done,
    Idle,
}

impl Task {
    pub fn status(&self, activity: Activity) -> Status {
        match (activity, self.unseen) {
            (Activity::NeedsApproval, _) => Status::NeedsApproval,
            (Activity::Working, _) => Status::Working,
            (Activity::Idle, Some(Outcome::Failed)) => Status::Failed,
            (Activity::Idle, Some(Outcome::Done)) => Status::Done,
            (Activity::Idle, None) => Status::Idle,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub projects: Vec<Project>,
    /// Newest first.
    pub tasks: Vec<Task>,
    pub bots: Vec<Bot>,
    pub selected: Option<String>,
}

impl Workspace {
    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    pub fn project_mut(&mut self, id: &str) -> Option<&mut Project> {
        self.projects.iter_mut().find(|project| project.id == id)
    }

    pub fn task(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|task| task.id == id)
    }

    pub fn task_mut(&mut self, id: &str) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|task| task.id == id)
    }

    pub fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.iter().find(|bot| bot.id == id)
    }

    pub fn tasks_of<'a>(&'a self, project: &'a str) -> impl Iterator<Item = &'a Task> {
        self.tasks
            .iter()
            .filter(move |task| task.project == project)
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
        });
        id
    }

    /// Removes a project from the list with its tasks. Returns the tasks' IDs.
    pub fn remove_project(&mut self, id: &str) -> Vec<String> {
        let tasks: Vec<String> = self.tasks_of(id).map(|task| task.id.clone()).collect();
        for task in &tasks {
            self.remove_task(task);
        }
        self.projects.retain(|project| project.id != id);
        tasks
    }

    /// The project new tasks go to when none is named: the selected task's, else the first.
    pub fn current_project(&self) -> Option<&Project> {
        self.selected
            .as_deref()
            .and_then(|id| self.task(id))
            .and_then(|task| self.project(&task.project))
            .or_else(|| self.projects.first())
    }

    /// Selects a new task in `project`, or one there that nothing was said in yet, with the model
    /// and mode of the project's latest task. Returns its ID.
    pub fn new_task(&mut self, project: &str, bot: Option<&str>, now: i64) -> Option<String> {
        self.project_mut(project)?.expanded = true;
        let bot = bot.filter(|id| self.bot(id).is_some()).map(str::to_owned);
        let blank = self
            .tasks
            .iter_mut()
            .find(|task| task.project == project && task.title.is_empty());
        let id = if let Some(task) = blank {
            task.bot = bot;
            task.id.clone()
        } else {
            let latest = self.tasks_of(project).next();
            let task = Task {
                id: new_id(),
                project: project.to_owned(),
                title: String::new(),
                bot,
                model: latest.and_then(|task| task.model.clone()),
                mode: latest.map_or_default(|task| task.mode),
                conversation: new_id(),
                started: false,
                updated_at: now,
                unseen: None,
            };
            let id = task.id.clone();
            self.tasks.insert(0, task);
            id
        };
        self.selected = Some(id.clone());
        Some(id)
    }

    /// Selects a task; seeing it settles how its last turn ended.
    pub fn select(&mut self, id: &str) {
        if let Some(task) = self.task_mut(id) {
            task.unseen = None;
            self.selected = Some(id.to_owned());
        }
    }

    /// Removes a task; its neighbour in the project is selected if it was.
    pub fn remove_task(&mut self, id: &str) {
        let Some(index) = self.tasks.iter().position(|task| task.id == id) else {
            return;
        };
        let removed = self.tasks.remove(index);
        if self.selected.as_deref() == Some(id) {
            let (newer, older) = self.tasks.split_at(index);
            let same = |task: &&Task| task.project == removed.project;
            let next = older
                .iter()
                .find(same)
                .or_else(|| newer.iter().rev().find(same))
                .map(|task| task.id.clone());
            self.selected = None;
            if let Some(next) = next {
                self.select(&next);
            }
        }
    }

    /// Adds a bot, or replaces the one with its ID.
    pub fn save_bot(&mut self, bot: Bot) {
        match self.bots.iter_mut().find(|other| other.id == bot.id) {
            Some(other) => *other = bot,
            None => self.bots.push(bot),
        }
    }

    pub fn remove_bot(&mut self, id: &str) {
        self.bots.retain(|bot| bot.id != id);
        for task in &mut self.tasks {
            if task.bot.as_deref() == Some(id) {
                task.bot = None;
            }
        }
    }
}

/// A task's title: the first line with text of its first message.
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

    /// A task that something was said in.
    fn used_task(workspace: &mut Workspace, project: &str, title: &str) -> String {
        let id = workspace.new_task(project, None, 0).unwrap();
        workspace.task_mut(&id).unwrap().title = title.into();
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
    fn a_blank_task_is_used_again() {
        let (mut workspace, project) = workspace();
        let first = workspace.new_task(&project, None, 0).unwrap();
        assert_eq!(workspace.new_task(&project, None, 1), Some(first.clone()));
        workspace.task_mut(&first).unwrap().title = "x".into();
        workspace.task_mut(&first).unwrap().mode = Mode::AcceptEdits;
        let second = workspace.new_task(&project, None, 2).unwrap();
        assert_ne!(first, second);
        assert_eq!(workspace.tasks[0].id, second, "newest first");
        assert_eq!(workspace.tasks[0].mode, Mode::AcceptEdits, "keeps the mode");
        assert_eq!(workspace.new_task("gone", None, 3), None);
    }

    #[test]
    fn removing_the_selected_task_selects_its_neighbour() {
        let (mut workspace, project) = workspace();
        let old = used_task(&mut workspace, &project, "old");
        let middle = used_task(&mut workspace, &project, "middle");
        let new = used_task(&mut workspace, &project, "new");
        workspace.select(&middle);
        workspace.remove_task(&middle);
        assert_eq!(workspace.selected.as_deref(), Some(old.as_str()));
        workspace.remove_task(&old);
        assert_eq!(workspace.selected.as_deref(), Some(new.as_str()));
        workspace.remove_task(&new);
        assert_eq!(workspace.selected, None);
    }

    #[test]
    fn removing_a_project_takes_only_its_tasks() {
        let (mut workspace, shop) = workspace();
        let api = workspace.add_project(Path::new("/tmp/api"));
        let kept = used_task(&mut workspace, &api, "kept");
        let gone = used_task(&mut workspace, &shop, "gone");
        assert_eq!(workspace.remove_project(&shop), [gone]);
        assert_eq!(workspace.tasks.len(), 1);
        assert_eq!(workspace.tasks[0].id, kept);
        assert_eq!(workspace.selected, None, "nothing left to select there");
    }

    #[test]
    fn approval_is_the_most_urgent_status() {
        let (mut workspace, project) = workspace();
        let id = used_task(&mut workspace, &project, "x");
        let task = workspace.task_mut(&id).unwrap();
        task.unseen = Some(Outcome::Done);
        assert_eq!(task.status(Activity::NeedsApproval), Status::NeedsApproval);
        assert_eq!(task.status(Activity::Working), Status::Working);
        assert_eq!(task.status(Activity::Idle), Status::Done);
        workspace.select(&id);
        assert_eq!(
            workspace.task(&id).unwrap().status(Activity::Idle),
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
}
