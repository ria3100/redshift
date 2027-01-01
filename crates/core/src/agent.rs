// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which agent a session talks to. How that is done is up to the agent's own code; this is only
//! what is saved.

use serde::{Deserialize, Serialize};

use crate::id::new_id;

const CLAUDE_CODE: &str = "claudeCode";
const ANTIGRAVITY: &str = "antigravity";
const CODEX: &str = "codex";
const OPEN_CODE: &str = "openCode";

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum AgentId {
    #[default]
    ClaudeCode,
    Antigravity,
    Codex,
    /// Only in [`Self::known`] where it is tried out.
    OpenCode,
    /// One that this version does not know, as it was saved. Its sessions can be read but not go on.
    Unknown(String),
}

/// A model to choose; `id` is what the agent is given, `name` a proper name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
}

/// How much an agent thinks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effort {
    pub id: String,
    pub name: String,
}

/// What an agent last told that can be chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offers {
    pub models: Vec<Model>,
    /// How much a model can think, by its ID; `None` is the agent's default model.
    pub efforts: Vec<(Option<String>, Vec<Effort>)>,
    /// What models are called by the IDs that the agent tells of them, if those are others than the
    /// ones to choose by.
    #[serde(default)]
    pub names: Vec<Model>,
}

impl Offers {
    /// What the model `id` is called. One that is not known is called by its ID.
    pub fn name_of<'a>(&'a self, id: &'a str) -> &'a str {
        let mut all = self.models.iter().chain(&self.names);
        all.find(|model| model.id == id)
            .map_or(id, |model| &model.name)
    }

    pub fn efforts_of(&self, model: Option<&str>) -> &[Effort] {
        let mut all = self.efforts.iter();
        all.find(|(id, _)| id.as_deref() == model)
            .map_or(&[], |(_, efforts)| efforts)
    }

    /// Whether the user can choose `model`; `None` is the default.
    pub fn has_model(&self, model: Option<&str>) -> bool {
        model.is_none_or(|model| self.models.iter().any(|known| known.id == model))
    }

    /// Whether the user can choose `effort` for `model`; `None` is the default of each.
    pub fn has_effort(&self, model: Option<&str>, effort: Option<&str>) -> bool {
        let known = self.efforts_of(model);
        effort.is_none_or(|effort| known.iter().any(|known| known.id == effort))
    }

    /// Whether it is known that `model` cannot be chosen.
    pub fn lacks_model(&self, model: &str) -> bool {
        !self.models.is_empty() && self.models.iter().all(|known| known.id != model)
    }

    /// Whether it is known that `model` cannot think that much.
    pub fn lacks_effort(&self, model: Option<&str>, effort: &str) -> bool {
        let mut all = self.efforts.iter();
        all.find(|(id, _)| id.as_deref() == model)
            .is_some_and(|(_, efforts)| efforts.iter().all(|known| known.id != effort))
    }

    pub fn set_efforts(&mut self, model: Option<&str>, efforts: Vec<Effort>) {
        self.efforts.retain(|(id, _)| id.as_deref() != model);
        self.efforts.push((model.map(str::to_owned), efforts));
    }

    /// Takes in a newer list. Where it has the same efforts as before, their names stay, and so do
    /// those of the default model if the list does not tell them.
    pub fn renew(&mut self, new: Self) {
        let ids = |efforts: &[Effort]| -> Vec<String> {
            efforts.iter().map(|effort| effort.id.clone()).collect()
        };
        let old = std::mem::replace(self, new);
        for (model, efforts) in old.efforts {
            let is_told = self.efforts.iter().any(|(id, _)| *id == model);
            let now = self.efforts_of(model.as_deref());
            if (model.is_none() && !is_told) || ids(now) == ids(&efforts) {
                self.set_efforts(model.as_deref(), efforts);
            }
        }
    }
}

impl From<String> for AgentId {
    fn from(name: String) -> Self {
        match &*name {
            CLAUDE_CODE => Self::ClaudeCode,
            ANTIGRAVITY => Self::Antigravity,
            CODEX => Self::Codex,
            OPEN_CODE if tries_open_code() => Self::OpenCode,
            _ => Self::Unknown(name),
        }
    }
}

impl From<AgentId> for String {
    fn from(agent: AgentId) -> Self {
        match agent {
            AgentId::ClaudeCode => CLAUDE_CODE.to_owned(),
            AgentId::Antigravity => ANTIGRAVITY.to_owned(),
            AgentId::Codex => CODEX.to_owned(),
            AgentId::OpenCode => OPEN_CODE.to_owned(),
            AgentId::Unknown(name) => name,
        }
    }
}

/// OpenCode was not tried for real yet, so only a debug build with `REDSHIFT_DEBUG_OPENCODE` has it.
fn tries_open_code() -> bool {
    cfg!(debug_assertions) && std::env::var_os("REDSHIFT_DEBUG_OPENCODE").is_some()
}

impl AgentId {
    pub const KNOWN: [Self; 3] = [Self::ClaudeCode, Self::Antigravity, Self::Codex];

    /// Those that this version works with, the first being the one to begin with.
    pub fn known() -> impl Iterator<Item = Self> {
        let tried = tries_open_code().then_some(Self::OpenCode);
        Self::KNOWN.into_iter().chain(tried)
    }

    pub fn is_known(&self) -> bool {
        !matches!(self, Self::Unknown(_))
    }

    /// The ID of a conversation that begins. `None` if the agent chooses it.
    pub fn new_conversation(&self) -> Option<String> {
        match self {
            Self::ClaudeCode => Some(new_id()),
            Self::Antigravity | Self::Codex | Self::OpenCode | Self::Unknown(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_offered_can_be_chosen_or_the_default() {
        let mut offers = Offers::default();
        assert!(offers.has_model(None) && offers.has_effort(None, None));
        assert!(!offers.has_model(Some("m")), "none is known yet");
        offers.models = vec![Model {
            id: "m".into(),
            name: "M".into(),
        }];
        offers.set_efforts(Some("m"), efforts(&[("low", "Low")]));
        assert!(offers.has_model(Some("m")) && !offers.has_model(Some("n")));
        assert!(offers.has_effort(Some("m"), Some("low")));
        assert!(!offers.has_effort(Some("m"), Some("high")));
        assert!(!offers.has_effort(None, Some("low")), "of another model");
    }

    fn efforts(all: &[(&str, &str)]) -> Vec<Effort> {
        let effort = |(id, name): &(&str, &str)| Effort {
            id: (*id).to_owned(),
            name: (*name).to_owned(),
        };
        all.iter().map(effort).collect()
    }

    #[test]
    fn an_agent_is_saved_by_a_name_that_is_read_again() {
        let names = AgentId::KNOWN.map(String::from);
        assert_eq!(names, ["claudeCode", "antigravity", "codex"]);
        assert_eq!(names.map(AgentId::from), AgentId::KNOWN);
        let untried = AgentId::from(String::from(AgentId::OpenCode));
        assert_eq!(untried, AgentId::Unknown("openCode".into()));
    }

    #[test]
    fn a_newer_list_keeps_what_it_does_not_tell() {
        let model = |id: &str| Model {
            id: id.to_owned(),
            name: id.to_uppercase(),
        };
        let mut offers = Offers {
            models: vec![model("a"), model("gone")],
            ..Offers::default()
        };
        offers.set_efforts(None, efforts(&[("low", "Low")]));
        offers.set_efforts(Some("a"), efforts(&[("low", "Low"), ("xhigh", "Extra")]));
        offers.set_efforts(Some("b"), efforts(&[("low", "Low")]));
        let mut new = Offers {
            models: vec![model("a"), model("b")],
            names: vec![model("a-1")],
            ..Offers::default()
        };
        new.set_efforts(Some("a"), efforts(&[("low", "Low"), ("xhigh", "XHigh")]));
        new.set_efforts(Some("b"), efforts(&[("high", "High")]));
        offers.renew(new.clone());
        assert_eq!(offers.models, new.models);
        assert_eq!(offers.name_of("a"), "A");
        assert_eq!(offers.name_of("a-1"), "A-1");
        assert_eq!(offers.name_of("gone"), "gone", "not known any more");
        assert_eq!(offers.efforts_of(None), efforts(&[("low", "Low")]));
        assert_eq!(offers.efforts_of(Some("a"))[1].name, "Extra");
        assert_eq!(offers.efforts_of(Some("b")), efforts(&[("high", "High")]));
        assert_eq!(offers.efforts_of(Some("gone")), []);
        new.set_efforts(None, efforts(&[("max", "Max")]));
        offers.renew(new);
        assert_eq!(offers.efforts_of(None), efforts(&[("max", "Max")]));
    }
}
