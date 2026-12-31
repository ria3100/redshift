// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the menus can do for what a screen shows.

use redshift_core::queue::QueueState;
use redshift_core::watch::Watch;
use redshift_core::workspace::{Activity, Session};

use super::screen::Screen;
use super::{State, now};
use crate::snapshot::{activity_of, can_resume_watch};
use redshift_protocol::contract::{LimitState, SidebarPlace};
use redshift_protocol::message::{Menus, Operation, Selected};

impl State {
    pub(super) fn menus(&self, screen: &Screen) -> Menus {
        Menus {
            work: self.work(),
            is_shared: crate::sharing::is_on(),
            has_projects: !self.workspace.projects.is_empty(),
            shows_schedules: screen.place == SidebarPlace::Schedules,
            others_wait: self.next_waiting(screen.id).is_some(),
            has_beside: self.beside(screen.id, true).is_some(),
            selected: screen
                .selected
                .as_deref()
                .and_then(|selected| self.workspace.session(selected))
                .map(|session| self.menus_of(screen, session)),
        }
    }

    fn menus_of(&self, screen: &Screen, session: &Session) -> Selected {
        let id = session.id.as_str();
        let live = self.lives.get(id);
        let activity = activity_of(&self.lives, id);
        let limit = self.limit_item(id);
        let has_folder = self.workspace.folder_to_show(session).is_some();
        let watch = self.watch(id);
        let (operations, obstacle) = self.operation_items(id);
        let queue = session.queue_state(now());
        Selected {
            session: id.to_owned(),
            project: session.project.clone(),
            can_find: live.is_some_and(|live| !live.exchange.timeline.is_empty()),
            is_working: activity != Activity::Idle,
            is_stopping: live.is_some_and(super::Live::is_stopping),
            can_force_stop: live.is_some_and(super::Live::can_force_stop),
            has_queue_on_hold: matches!(queue, QueueState::OnHold | QueueState::AtLimit),
            queue_awaits_reset: queue == QueueState::AtLimit,
            is_booked: (limit.as_ref())
                .is_some_and(|item| item.can_cancel && item.state == LimitState::Booked),
            limit_offer: limit.as_ref().and_then(|item| item.offer.clone()),
            can_try: limit.is_some_and(|item| item.can_try),
            can_continue: self.can_continue(id),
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
            can_delete: self.can_delete(id),
            can_mark_unread: session.can_be_marked_unread(activity),
            is_archived: session.archived,
            can_archive: session.can_be_archived(activity),
            archive_stops: self.archive_stops(id),
            can_rename: session.can_be_renamed(),
            has_folder,
            can_reveal: has_folder && !screen.id.is_far(),
            is_snoozed: session.snoozed_until.is_some(),
            can_snooze: session.can_be_snoozed(activity),
            is_watched: watch.is_some(),
            can_watch: live.is_some_and(|live| live.publish.watch().is_some()),
            pushes_itself: watch.is_some_and(|watch| watch.auto_push),
            can_resume_watch: watch.is_some_and(|watch| can_resume_watch(watch, live)),
            can_retry_watch: watch.is_some_and(Watch::can_retry),
            has_pull: live.is_some_and(|live| live.publish.pull.is_some()),
            steps: (self.steps(session).1.into_iter())
                .filter_map(|item| item.obstacle.is_none().then_some(item.step))
                .collect(),
        }
    }
}
