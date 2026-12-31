// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the menus can do for what a screen shows.

use redshift_core::workspace::{Activity, Session};

use super::State;
use super::screen::Screen;
use crate::contract::{LimitState, SidebarPlace};
use crate::message::{Menus, Operation, Selected};
use crate::snapshot::activity_of;

impl State {
    pub(super) fn menus(&self, screen: &Screen) -> Menus {
        Menus {
            working: self.working(),
            runs: self.operations.active_that_end(),
            stays: self.operations.active_that_stay(),
            is_shared: crate::sharing::is_on(),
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

    pub(super) fn working(&self) -> usize {
        let lives = self.lives.values();
        lives
            .filter(|live| live.activity() != Activity::Idle)
            .count()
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
            archive_stops: self.archive_stops(id),
            is_snoozed: session.snoozed_until.is_some(),
            can_snooze: session.can_be_snoozed(activity),
            is_watched: watch.is_some(),
            can_watch: live.is_some_and(|live| live.publish.watch().is_some()),
            pushes_itself: watch.is_some_and(|watch| watch.auto_push),
            has_pull: live.is_some_and(|live| live.publish.pull.is_some()),
            steps: (self.steps(session).into_iter())
                .filter_map(|(step, can_take)| can_take.then_some(step))
                .collect(),
        }
    }
}
