// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A state for tests.

use std::path::PathBuf;

use redshift_core::agent::AgentId;
use redshift_core::delegation::Delegation;
use redshift_core::id::new_id;
use redshift_core::store::Store;
use redshift_core::workspace::{Place, Workspace};

use super::agents::Agents;
use super::bots::Bots;
use super::schedule::Scheduling;
use super::{State, now};

/// With the sessions "a", "b" and "c" of a project, in this order; "a" is selected. The caller
/// removes the folder, which has all data and the project.
pub(super) fn with_sessions() -> (State, PathBuf) {
    let data = std::env::temp_dir().join(format!("redshift-screens-{}", new_id()));
    let folder = data.join("shop");
    std::fs::create_dir_all(&folder).unwrap();
    let mut workspace = Workspace::default();
    let project = workspace.add_project(&folder);
    for title in ["c", "b", "a"] {
        let (agent, delegation) = (AgentId::ClaudeCode, Delegation::Off);
        let id = workspace
            .new_session(&project, None, Place::Folder, &agent, delegation, now())
            .unwrap();
        let session = workspace.session_mut(&id).unwrap();
        session.id = title.into();
        session.title = title.into();
    }
    workspace.select("a");
    let mut state = State::new(
        Store::new(data.join("data")),
        workspace,
        Agents::default(),
        Bots::default(),
        Scheduling::default(),
        "en",
    );
    for session in ["a", "b", "c"] {
        state.open(session);
    }
    (state, data)
}
