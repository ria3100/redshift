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
}

impl Offers {
    pub fn efforts_of(&self, model: Option<&str>) -> &[Effort] {
        let mut all = self.efforts.iter();
        all.find(|(id, _)| id.as_deref() == model)
            .map_or(&[], |(_, efforts)| efforts)
    }

    pub fn set_efforts(&mut self, model: Option<&str>, efforts: Vec<Effort>) {
        self.efforts.retain(|(id, _)| id.as_deref() != model);
        self.efforts.push((model.map(str::to_owned), efforts));
    }

    /// Takes in a newer list. Where it has the same efforts as before, their names stay, and so do
    /// those of the default model, which such a list does not tell.
    pub fn renew(&mut self, new: Self) {
        let ids = |efforts: &[Effort]| -> Vec<String> {
            efforts.iter().map(|effort| effort.id.clone()).collect()
        };
        let old = std::mem::replace(self, new);
        for (model, efforts) in old.efforts {
            let now = self.efforts_of(model.as_deref());
            if model.is_none() || ids(now) == ids(&efforts) {
                self.set_efforts(model.as_deref(), efforts);
            }
        }
    }
}

/// Saves an ID that is not known yet as an empty one: versions that knew one agent only cannot read
/// a workspace with none.
pub(crate) mod maybe_id {
    use serde::{Deserialize as _, Deserializer, Serializer};

    #[expect(clippy::ref_option, reason = "serde passes the field")]
    pub(crate) fn serialize<S: Serializer>(
        id: &Option<String>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(id.as_deref().unwrap_or_default())
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<String>, D::Error> {
        let id = Option::<String>::deserialize(deserializer)?;
        Ok(id.filter(|id| !id.is_empty()))
    }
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
    /// Those that this version works with, the first being the one to begin with.
    pub const KNOWN: [Self; 2] = [Self::ClaudeCode, Self::Antigravity];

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

#[cfg(test)]
mod tests {
    use super::*;

    fn efforts(all: &[(&str, &str)]) -> Vec<Effort> {
        let effort = |(id, name): &(&str, &str)| Effort {
            id: (*id).to_owned(),
            name: (*name).to_owned(),
        };
        all.iter().map(effort).collect()
    }

    #[test]
    fn a_newer_list_keeps_what_it_does_not_tell() {
        let model = |id: &str| Model {
            id: id.to_owned(),
            name: id.to_uppercase(),
        };
        let mut offers = Offers {
            models: vec![model("a"), model("gone")],
            efforts: Vec::new(),
        };
        offers.set_efforts(None, efforts(&[("low", "Low")]));
        offers.set_efforts(Some("a"), efforts(&[("low", "Low"), ("xhigh", "Extra")]));
        offers.set_efforts(Some("b"), efforts(&[("low", "Low")]));
        let mut new = Offers {
            models: vec![model("a"), model("b")],
            efforts: Vec::new(),
        };
        new.set_efforts(Some("a"), efforts(&[("low", "Low"), ("xhigh", "XHigh")]));
        new.set_efforts(Some("b"), efforts(&[("high", "High")]));
        offers.renew(new.clone());
        assert_eq!(offers.models, new.models);
        assert_eq!(offers.efforts_of(None), efforts(&[("low", "Low")]));
        assert_eq!(offers.efforts_of(Some("a"))[1].name, "Extra");
        assert_eq!(offers.efforts_of(Some("b")), efforts(&[("high", "High")]));
        assert_eq!(offers.efforts_of(Some("gone")), []);
    }
}
