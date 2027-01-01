// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The other machines whose hosts the app connects to.

use serde::{Deserialize, Serialize};

use crate::id::new_id;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub id: String,
    /// As the user calls it.
    pub name: String,
    /// What the user writes after `ssh`.
    pub destination: String,
    /// What it is called in files of keys, once it was connected to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_name: Option<String>,
    /// The [`Identity`] of its host, once it told that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

/// By which an app knows a host again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    /// Random.
    pub id: String,
    /// A hash of it and of the Mac that it was made on. Only for that Mac.
    pub made_on: String,
}

/// Without the user.
fn address(destination: &str) -> &str {
    destination.rsplit('@').next().unwrap_or_default()
}

impl Machine {
    /// It is called by its address until it is named.
    pub fn new(destination: impl Into<String>) -> Self {
        let destination = destination.into();
        Self {
            id: new_id(),
            name: address(&destination).to_owned(),
            destination,
            key_name: None,
            host: None,
        }
    }

    pub fn is_named(&self) -> bool {
        self.name != address(&self.destination)
    }
}
