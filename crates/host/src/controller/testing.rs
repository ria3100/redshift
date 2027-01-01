// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A state for tests.

use std::cmp::Reverse;
use std::collections::VecDeque;
use std::path::PathBuf;

use redshift_core::id::new_id;
use redshift_core::settings::Defaults;
use redshift_core::sidebar::{Entry, Heading};
use redshift_core::store::Store;
use redshift_core::workspace::{Place, Reuse, Workspace};

use super::agents::Agents;
use super::bots::Bots;
use super::schedule::Scheduling;
use super::screen::ScreenId;
use super::{State, now};
use redshift_protocol::message::{Listed, ToScreen};

/// With the sessions "a", "b" and "c" of a project, in this order; "a" is selected. The caller
/// removes the folder, which has all data and the project.
pub(super) fn with_sessions() -> (State, PathBuf) {
    let data = std::env::temp_dir().join(format!("redshift-screens-{}", new_id()));
    let folder = data.join("shop");
    std::fs::create_dir_all(&folder).unwrap();
    let mut workspace = Workspace::default();
    let project = workspace.add_project(&folder);
    for title in ["c", "b", "a"] {
        let (defaults, place) = (|_: Option<&_>| Defaults::default(), Some(Place::Folder));
        let id = workspace
            .new_session(&project, None, place, defaults, |_| Reuse::Never, now())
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
    screen.is_front = true;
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

/// The headings that have any, each with its sessions in the order of their spots.
pub(super) fn lists(state: &State, at: ScreenId) -> Vec<(Heading, Vec<String>)> {
    let mut entries = state.entries(state.screens.get(at).unwrap());
    entries.sort_by_key(|Entry { spot, .. }| {
        let at = Reverse(spot.at.unwrap_or(i64::MAX));
        (spot.heading, spot.rank, at)
    });
    let lists = entries.chunk_by(|one, other| one.spot.heading == other.spot.heading);
    let ids = |list: &[Entry<'_>]| list.iter().map(|it| it.session.id.clone()).collect();
    lists
        .map(|list| (list[0].spot.heading, ids(list)))
        .collect()
}

/// All that is put away shows too.
pub(super) fn list_all(state: &mut State, at: ScreenId) {
    let screen = state.screens.get_mut(at).unwrap();
    (screen.inactive, screen.archived) = (Listed::All, Listed::All);
}
