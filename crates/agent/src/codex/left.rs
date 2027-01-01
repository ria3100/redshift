// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What can go on after a turn: commands that Codex left running, and its subagents. Their ends are
//! told, but not always, so what goes on is asked from time to time.

use std::collections::BTreeMap;

use serde_json::Value;

/// A command that began and whose end was not told.
struct Command {
    /// The conversation that it belongs to, which may be that of a subagent.
    thread: String,
    /// The turn of the session in which it began.
    during: Option<String>,
    /// The user stopped that turn.
    stopped: bool,
}

/// A turn of a subagent.
struct Work {
    turn: String,
    during: Option<String>,
}

#[derive(Default)]
pub(super) struct Left {
    /// By the IDs of their items.
    commands: BTreeMap<String, Command>,
    /// By their conversations.
    subagents: BTreeMap<String, Work>,
}

/// A command that runs, as `thread/backgroundTerminals/list` has it.
pub(super) struct Running {
    item: String,
    process: String,
}

impl Left {
    pub(super) fn is_empty(&self) -> bool {
        self.commands.is_empty() && self.subagents.is_empty()
    }

    pub(super) fn command_began(&mut self, item: &str, thread: &str, during: Option<&str>) {
        let command = Command {
            thread: thread.to_owned(),
            during: during.map(str::to_owned),
            stopped: false,
        };
        self.commands.entry(item.to_owned()).or_insert(command);
    }

    pub(super) fn command_ended(&mut self, item: &str) {
        self.commands.remove(item);
    }

    pub(super) fn subagent_began(&mut self, thread: &str, turn: &str, during: Option<&str>) {
        let work = Work {
            turn: turn.to_owned(),
            during: during.map(str::to_owned),
        };
        self.subagents.insert(thread.to_owned(), work);
    }

    /// One whose end was told late may be in its next turn.
    pub(super) fn subagent_ended(&mut self, thread: &str, turn: &str) {
        if self.subagents.get(thread).is_some_and(|it| it.turn == turn) {
            self.subagents.remove(thread);
        }
    }

    pub(super) fn subagent_is_idle(&mut self, thread: &str) {
        self.subagents.remove(thread);
    }

    /// Nothing of the conversation goes on.
    pub(super) fn closed(&mut self, thread: &str) {
        self.subagents.remove(thread);
        self.commands.retain(|_, command| command.thread != thread);
    }

    /// The user stopped the turn, and with it all that began in it. Returns the turns of subagents
    /// that are to be stopped, with their conversations.
    pub(super) fn stop(&mut self, turn: &str) -> Vec<(String, String)> {
        for command in self.commands.values_mut() {
            command.stopped |= command.during.as_deref() == Some(turn);
        }
        let works = self.subagents.iter();
        let works = works.filter(|(_, work)| work.during.as_deref() == Some(turn));
        works
            .map(|(thread, work)| (thread.clone(), work.turn.clone()))
            .collect()
    }

    /// The commands that the agent of the conversation began itself in the turn.
    pub(super) fn commands_of(&self, thread: &str, turn: &str) -> Vec<String> {
        let commands = self.commands.iter();
        let commands = commands.filter(|(_, command)| {
            command.thread == thread && command.during.as_deref() == Some(turn)
        });
        commands.map(|(item, _)| item.clone()).collect()
    }

    /// The commands by conversation.
    pub(super) fn commands(&self) -> BTreeMap<String, Vec<String>> {
        let mut all: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (item, command) in &self.commands {
            let of_thread = all.entry(command.thread.clone()).or_default();
            of_thread.push(item.clone());
        }
        all
    }

    pub(super) fn subagents(&self) -> Vec<String> {
        self.subagents.keys().cloned().collect()
    }

    /// Of the commands that were `asked` about only the `running` ones go on. Returns the processes
    /// of those that the user stopped.
    pub(super) fn listed(&mut self, asked: &[String], running: &[Running]) -> Vec<String> {
        for item in asked {
            if !running.iter().any(|it| it.item == *item) {
                self.commands.remove(item);
            }
        }
        let is_stopped = |it: &&Running| self.commands.get(&it.item).is_some_and(|it| it.stopped);
        let stopped = running.iter().filter(is_stopped);
        stopped.map(|it| it.process.clone()).collect()
    }
}

/// `None` if it cannot be read.
pub(super) fn running(page: &Value) -> Option<Vec<Running>> {
    let one = |command: &Value| {
        Some(Running {
            item: command["itemId"].as_str()?.to_owned(),
            process: command["processId"].as_str()?.to_owned(),
        })
    };
    page["data"].as_array()?.iter().map(one).collect()
}
