// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the menus can do for what a screen shows.

use redshift_core::workspace::{Activity, Session};

use super::State;
use super::screen::Screen;
use crate::publish::Step;
use crate::snapshot::activity_of;
use crate::swift_ui::contract::{LimitState, SidebarPlace};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Menus {
    pub(crate) has_projects: bool,
    pub(crate) shows_schedules: bool,
    /// Another session than the selected one waits for the user.
    pub(crate) others_wait: bool,
    pub(crate) selected: Option<Selected>,
}

/// The selected session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is about another menu item"
)]
pub(crate) struct Selected {
    pub(crate) session: String,
    pub(crate) project: String,
    pub(crate) is_working: bool,
    pub(crate) has_queue_on_hold: bool,
    /// Whether it waits to go on by itself. `None` if it is at no limit that the user decides
    /// about.
    pub(crate) is_booked: Option<bool>,
    /// The errand of the last worker that works in it.
    pub(crate) worker: Option<String>,
    pub(crate) asks_to_go_on: bool,
    /// Only a new conversation can go on.
    pub(crate) is_lost: bool,
    /// The last time it started over can be undone.
    pub(crate) can_undo: bool,
    /// Those of its project.
    pub(crate) operations: Vec<Operation>,
    pub(crate) can_run: bool,
    /// The runs that can be stopped.
    pub(crate) runs: Vec<String>,
    pub(crate) is_archived: bool,
    pub(crate) can_archive: bool,
    pub(crate) is_snoozed: bool,
    pub(crate) can_snooze: bool,
    pub(crate) is_watched: bool,
    pub(crate) can_watch: bool,
    pub(crate) pushes_itself: bool,
    /// What can be done about its branch now.
    pub(crate) steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Operation {
    pub(crate) id: String,
    pub(crate) name: String,
}

impl State {
    pub(super) fn menus(&self, screen: &Screen) -> Menus {
        Menus {
            has_projects: !self.workspace.projects.is_empty(),
            shows_schedules: screen.place == SidebarPlace::Schedules,
            others_wait: self.next_waiting(screen.id).is_some(),
            selected: screen
                .selected
                .as_deref()
                .and_then(|selected| self.workspace.session(selected))
                .map(|session| self.menus_of(session)),
        }
    }

    fn menus_of(&self, session: &Session) -> Selected {
        let id = session.id.as_str();
        let live = self.lives.get(id);
        let activity = activity_of(&self.lives, id);
        let limit = self.limit_item(id).filter(|item| !item.for_watch);
        let watch = self.watch(id);
        let (operations, obstacle) = self.operation_items(id);
        Selected {
            session: id.to_owned(),
            project: session.project.clone(),
            is_working: activity != Activity::Idle,
            has_queue_on_hold: session.is_queue_on_hold(),
            is_booked: limit.map(|item| item.state == LimitState::Booked),
            worker: self.last_worker(id),
            asks_to_go_on: live.is_some_and(super::Live::asks_to_go_on),
            is_lost: session.is_lost(),
            can_undo: self.can_undo(id),
            operations: operations
                .into_iter()
                .map(|item| Operation {
                    id: item.id,
                    name: item.name,
                })
                .collect(),
            can_run: obstacle.is_none(),
            runs: self.active_runs(id),
            is_archived: session.archived,
            can_archive: session.can_be_archived(activity),
            is_snoozed: session.snoozed_until.is_some(),
            can_snooze: session.can_be_snoozed(activity),
            is_watched: watch.is_some(),
            can_watch: live.is_some_and(|live| live.publish.watch().is_some()),
            pushes_itself: watch.is_some_and(|watch| watch.auto_push),
            steps: (Step::ALL.into_iter())
                .filter(|step| self.can_take(session, *step))
                .collect(),
        }
    }
}
