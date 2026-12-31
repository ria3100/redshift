// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user settled for the whole app.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::agent::{AgentId, Offers};
use crate::attention::Kind;
use crate::delegation::Delegation;
use crate::workspace::Mode;

/// Kept apart from the workspace, so that a version that does not know them leaves them alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[expect(clippy::struct_excessive_bools, reason = "each is another setting")]
pub struct Settings {
    /// The agent of new sessions. `None` until the user chooses one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentId>,
    /// What new sessions may do without asking. `None` is [`Mode::default`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    /// What new sessions of each agent begin with. Without one the agent decides.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub choices: HashMap<AgentId, Choice>,
    /// Watches that begin push what the agent committed for them.
    pub auto_push: bool,
    /// Sessions go on by themselves after a usage limit was reset.
    pub auto_resume: bool,
    /// Worktrees of archived sessions are not deleted by themselves.
    pub keep_worktrees: bool,
    /// The Mac does not go to sleep by itself while agents or commands work.
    pub keeps_awake: bool,
    /// In shells, Option is the Meta key and types no other characters.
    pub option_is_meta: bool,
    /// Whether agents of new sessions leave work to workers.
    pub delegation: Delegation,
    /// The model of workers for each agent. Without one they have that of their session.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub worker_models: HashMap<AgentId, String>,
    pub notifications: Notifications,
}

/// Which notifications the user wants, on every screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[expect(clippy::struct_excessive_bools, reason = "each is another setting")]
pub struct Notifications {
    pub answers: bool,
    pub done: bool,
    pub failures: bool,
    /// They make a sound.
    pub sound: bool,
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            answers: true,
            done: true,
            failures: true,
            sound: true,
        }
    }
}

impl Notifications {
    pub fn wants(&self, kind: Kind) -> bool {
        match kind {
            Kind::Answer => self.answers,
            Kind::Done => self.done,
            Kind::Failure => self.failures,
        }
    }
}

/// The model of an agent and how much it thinks. `None` is the agent's default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Choice {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// What a session has before the user changes something in it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Defaults {
    pub agent: AgentId,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Mode,
    pub delegation: Delegation,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            agent: None,
            mode: None,
            choices: HashMap::new(),
            auto_push: false,
            auto_resume: false,
            keep_worktrees: false,
            keeps_awake: true,
            option_is_meta: false,
            delegation: Delegation::Auto,
            worker_models: HashMap::new(),
            notifications: Notifications::default(),
        }
    }
}

impl Settings {
    /// The agent of new sessions: the user's choice, or else the first that can be used.
    pub fn first_agent(&self, can_be_used: impl Fn(&AgentId) -> bool) -> AgentId {
        let chosen = self.agent.clone().filter(AgentId::is_known);
        chosen
            .or_else(|| AgentId::KNOWN.into_iter().find(can_be_used))
            .unwrap_or_default()
    }

    /// What a new session of `agent` begins with, which has the modes `able` and `offers`. Nothing is
    /// taken from other sessions. A choice that the agent does not have now counts as none.
    pub fn defaults(&self, agent: AgentId, able: &[Mode], offers: &Offers) -> Defaults {
        let Choice { model, effort } = self.choices.get(&agent).cloned().unwrap_or_default();
        let model = model.filter(|model| !offers.lacks_model(model));
        let effort = effort.filter(|effort| !offers.lacks_effort(model.as_deref(), effort));
        let mode = self.mode.unwrap_or_default();
        Defaults {
            agent,
            model,
            effort,
            mode: if able.contains(&mode) {
                mode
            } else {
                Mode::Ask
            },
            delegation: self.delegation,
        }
    }

    /// Changes what new sessions of `agent` begin with.
    pub fn choose(&mut self, agent: AgentId, change: impl FnOnce(&mut Choice)) {
        let mut choice = self.choices.remove(&agent).unwrap_or_default();
        change(&mut choice);
        if choice != Choice::default() {
            self.choices.insert(agent, choice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Effort, Model};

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
    fn a_choice_that_is_known_not_to_be_there_counts_as_none() {
        let agent = AgentId::Antigravity;
        let mut settings = Settings::default();
        settings.choose(agent.clone(), |choice| choice.model = Some("m".into()));
        settings.choose(agent.clone(), |choice| choice.effort = Some("high".into()));
        let with = |offers: &Offers| {
            let defaults = settings.defaults(agent.clone(), &Mode::ALL, offers);
            (defaults.model, defaults.effort)
        };
        let both = (Some("m".to_owned()), Some("high".to_owned()));
        let mut offers = Offers::default();
        assert_eq!(with(&offers), both, "nothing was told yet");
        let model = |id: &str| Model {
            id: id.into(),
            name: id.into(),
        };
        let effort = |id: &str| Effort {
            id: id.into(),
            name: id.into(),
        };
        offers.models = vec![model("m")];
        offers.set_efforts(Some("m"), vec![effort("low"), effort("high")]);
        assert_eq!(with(&offers), both);
        offers.set_efforts(Some("m"), vec![effort("low")]);
        assert_eq!(with(&offers), (Some("m".into()), None));
        offers.models = vec![model("n")];
        offers.set_efforts(None, vec![effort("low")]);
        assert_eq!(with(&offers), (None, None));
        let other = settings.defaults(AgentId::ClaudeCode, &Mode::ALL, &Offers::default());
        assert_eq!((other.model, other.effort), (None, None), "each its own");
        assert_eq!(other.mode, Mode::Auto);
        settings.mode = Some(Mode::Full);
        let able = [Mode::Ask, Mode::Auto];
        let lacking = settings.defaults(agent.clone(), &able, &offers);
        assert_eq!(lacking.mode, Mode::Ask);
        settings.choose(agent, |choice| *choice = Choice::default());
        assert!(settings.choices.is_empty());
    }

    #[test]
    fn settings_of_another_version_are_read() {
        let read = |json: &str| serde_json::from_str::<Settings>(json).unwrap();
        assert_eq!(read("{}"), Settings::default());
        let later = read(r#"{"agent":"antigravity","autoPush":true,"later":1}"#);
        assert_eq!(later.agent, Some(AgentId::Antigravity));
        assert!(later.auto_push && later.keeps_awake && !later.option_is_meta);
        assert_eq!(later.delegation, Delegation::Auto);
        assert_eq!(later.notifications, Notifications::default());
        let quiet = read(r#"{"notifications":{"done":false}}"#).notifications;
        assert!(!quiet.done && quiet.answers && quiet.failures && quiet.sound);
        assert_eq!(read(r#"{"delegation":"off"}"#).delegation, Delegation::Off);
    }
}
