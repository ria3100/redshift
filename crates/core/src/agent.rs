// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which agent a session talks to. How that is done is up to the agent's own code; this is only
//! what is saved.

use serde::{Deserialize, Serialize};

use crate::id::new_id;

const CLAUDE_CODE: &str = "claudeCode";
const ANTIGRAVITY: &str = "antigravity";

/// Data that does not name an agent is of Claude Code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum AgentId {
    #[default]
    ClaudeCode,
    Antigravity,
    /// One that this version does not know, as it was saved. Its sessions can be read but not go on.
    Unknown(String),
}

impl From<String> for AgentId {
    fn from(name: String) -> Self {
        match &*name {
            CLAUDE_CODE => Self::ClaudeCode,
            ANTIGRAVITY => Self::Antigravity,
            _ => Self::Unknown(name),
        }
    }
}

impl From<AgentId> for String {
    fn from(agent: AgentId) -> Self {
        match agent {
            AgentId::ClaudeCode => CLAUDE_CODE.to_owned(),
            AgentId::Antigravity => ANTIGRAVITY.to_owned(),
            AgentId::Unknown(name) => name,
        }
    }
}

impl AgentId {
    pub fn is_known(&self) -> bool {
        !matches!(self, Self::Unknown(_))
    }

    /// The ID of a conversation that begins. `None` if the agent chooses it.
    pub fn new_conversation(&self) -> Option<String> {
        match self {
            Self::ClaudeCode => Some(new_id()),
            Self::Antigravity | Self::Unknown(_) => None,
        }
    }
}
