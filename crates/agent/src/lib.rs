// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Talking to agents. The app owns the process and its I/O; an adapter only builds outgoing lines
//! and turns incoming lines into [`Event`]s, so it can be tested without a process.

pub mod claude;
mod mcp;
pub mod tool;

pub use mcp::{Memo, REMEMBER_TOOL};
use redshift_core::detail::Detail;
use serde_json::Value;

/// A model to choose; `id` is what the agent is given, `name` a proper name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The agent has the conversation; from now on it is resumed.
    Ready,
    /// What can be written as `/name`.
    Commands(Vec<Command>),
    /// The agent began to work, on a message or on its own (a background command ended).
    TurnStarted,
    Text(String),
    /// The current piece of text is complete.
    TextEnd,
    ToolStarted {
        id: String,
        name: String,
        input: Value,
    },
    ToolFinished {
        id: String,
        failed: bool,
        /// What came of it, if there is something to show.
        detail: Option<Detail>,
    },
    ApprovalRequested(Approval),
    Asked(Inquiry),
    /// The agent no longer waits for this approval or these answers.
    Withdrawn {
        id: String,
    },
    /// The bot wants to remember something; [`Claude::remembered`](claude::Claude::remembered) tells
    /// it what came of that.
    Remember(Memo),
    TurnEnded(TurnEnd),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub description: String,
}

/// An image to send with a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// A MIME type.
    pub kind: &'static str,
    /// In Base64.
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEnd {
    Done,
    Interrupted,
    Failed(String),
}

/// The agent asks to use a tool.
#[derive(Debug, Clone, PartialEq)]
pub struct Approval {
    pub id: String,
    pub tool: String,
    /// The agent's own words for what the call does.
    pub reason: Option<String>,
    pub input: Value,
    /// What "for this session" would allow; empty when that is not offered.
    pub session_rules: Vec<Value>,
}

impl Approval {
    /// The rules of [`Self::session_rules`] as the agent writes them, to show before allowing.
    pub fn session_scope(&self) -> Vec<String> {
        let mut scope = Vec::new();
        for update in &self.session_rules {
            match update["type"].as_str() {
                Some("addRules") => {
                    for rule in update["rules"].as_array().into_iter().flatten() {
                        let tool = rule["toolName"].as_str().unwrap_or_default();
                        scope.push(match rule["ruleContent"].as_str() {
                            Some(content) => format!("{tool}({content})"),
                            None => tool.to_owned(),
                        });
                    }
                }
                Some("addDirectories") => scope.extend(
                    update["directories"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                ),
                Some("setMode") => {
                    scope.extend(update["mode"].as_str().map(str::to_owned));
                }
                _ => {}
            }
        }
        scope
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Allow,
    AllowForSession,
    /// What to do instead is a message of the user's own ([`Claude::prompt`](claude::Claude::prompt)),
    /// sent before this: the agent does not follow instructions in a tool's result.
    Deny,
}

/// The agent asks the user to decide something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inquiry {
    pub id: String,
    /// At least one.
    pub questions: Vec<Question>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    /// A word or two on what it is about.
    pub header: String,
    pub choices: Vec<Choice>,
    /// Several choices can be taken.
    pub multiple: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub detail: String,
}

impl Question {
    /// The answer as the agent reads it: the labels of the choices taken, by index, and the user's
    /// own words. `None` if that does not answer the question.
    pub fn answer(&self, taken: &[usize], own: &str) -> Option<String> {
        let mut parts = Vec::new();
        for (index, choice) in self.choices.iter().enumerate() {
            if taken.contains(&index) {
                parts.push(choice.label.as_str());
            }
        }
        let own = own.trim();
        if !own.is_empty() {
            parts.push(own);
        }
        let fits = if self.multiple {
            !parts.is_empty()
        } else {
            parts.len() == 1
        };
        fits.then(|| parts.join(", "))
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Output {
    pub events: Vec<Event>,
    /// Lines to send back.
    pub replies: Vec<String>,
}
