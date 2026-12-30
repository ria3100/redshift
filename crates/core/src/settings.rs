// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user settled for the whole app.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::agent::AgentId;
use crate::delegation::Delegation;

/// Kept apart from the workspace, so that a version that does not know them leaves them alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[expect(clippy::struct_excessive_bools, reason = "each is another setting")]
pub struct Settings {
    /// The agent of a project's first session. `None` until the user chooses one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentId>,
    /// Watches that begin push what the agent committed for them.
    pub auto_push: bool,
    /// Sessions go on by themselves after a usage limit was reset.
    pub auto_resume: bool,
    /// Worktrees of archived sessions are not deleted by themselves.
    pub keep_worktrees: bool,
    /// The Mac does not go to sleep by itself while agents or commands work.
    pub keeps_awake: bool,
    /// What new sessions begin with.
    pub delegation: Delegation,
    /// The model of workers for each agent. Without one they have that of their session.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub worker_models: HashMap<AgentId, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            agent: None,
            auto_push: false,
            auto_resume: false,
            keep_worktrees: false,
            keeps_awake: true,
            delegation: Delegation::Auto,
            worker_models: HashMap::new(),
        }
    }
}

impl Settings {
    /// The agent for a project without sessions: the user's choice, or else the first that can be
    /// used.
    pub fn first_agent(&self, can_be_used: impl Fn(&AgentId) -> bool) -> AgentId {
        let chosen = self.agent.clone().filter(AgentId::is_known);
        chosen
            .or_else(|| AgentId::KNOWN.into_iter().find(can_be_used))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_choice_the_first_that_can_be_used_begins() {
        let mut settings = Settings::default();
        assert_eq!(settings.first_agent(|_| true), AgentId::ClaudeCode);
        assert_eq!(settings.first_agent(|_| false), AgentId::ClaudeCode);
        let only = |agent: &AgentId| *agent == AgentId::Antigravity;
        assert_eq!(settings.first_agent(only), AgentId::Antigravity);
        settings.agent = Some(AgentId::ClaudeCode);
        assert_eq!(settings.first_agent(only), AgentId::ClaudeCode);
        settings.agent = Some(AgentId::Unknown("later".into()));
        assert_eq!(settings.first_agent(only), AgentId::Antigravity);
    }

    #[test]
    fn settings_of_another_version_are_read() {
        let read = |json: &str| serde_json::from_str::<Settings>(json).unwrap();
        assert_eq!(read("{}"), Settings::default());
        let later = read(r#"{"agent":"antigravity","autoPush":true,"later":1}"#);
        assert_eq!(later.agent, Some(AgentId::Antigravity));
        assert!(later.auto_push && later.keeps_awake);
        assert_eq!(later.delegation, Delegation::Auto);
        assert_eq!(read(r#"{"delegation":"off"}"#).delegation, Delegation::Off);
    }
}
