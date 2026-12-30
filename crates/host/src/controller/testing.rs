// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A state for tests.

use std::collections::VecDeque;
use std::path::PathBuf;

use redshift_core::agent::AgentId;
use redshift_core::delegation::Delegation;
use redshift_core::id::new_id;
use redshift_core::store::Store;
use redshift_core::workspace::{Place, Workspace};

use super::agents::Agents;
use super::bots::Bots;
use super::schedule::Scheduling;
use super::screen::ScreenId;
use super::{State, now};
use crate::message::ToScreen;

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
    );
    open(&mut state, ScreenId::WINDOW);
    for session in ["a", "b", "c"] {
        state.open(session);
    }
    (state, data)
}

/// Opens a screen that shows what there is.
pub(super) fn open(state: &mut State, at: ScreenId) {
    let screen = state.screens.get_mut(at).unwrap();
    screen.language = "en";
    screen.feed.open();
    state.refresh();
    state.for_screens.retain(|(to, _)| *to != at);
    shows(state, at);
}

/// The screen shows all that it was sent.
pub(super) fn shows(state: &mut State, at: ScreenId) {
    state.screens.get_mut(at).unwrap().feed.shows();
}

/// What is for the screen, in order.
pub(super) fn take(state: &mut State, at: ScreenId) -> Vec<ToScreen> {
    let all = std::mem::take(&mut state.for_screens);
    let (own, others): (VecDeque<_>, _) = all.into_iter().partition(|(to, _)| *to == at);
    state.for_screens = others;
    own.into_iter().map(|(_, what)| what).collect()
}
