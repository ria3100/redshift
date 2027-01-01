// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the menus can do for what a screen shows.

use redshift_core::queue::QueueState;
use redshift_core::sidebar::Tab;
use redshift_core::text::visible;
use redshift_core::watch::Watch;
use redshift_core::workspace::{Activity, Session};

use super::looking::Group;
use super::screen::Screen;
use super::{Live, State, now};
use crate::snapshot::{
    self, Names, activity_of, can_resume_watch, merged_pull, offered_watch, setup, with_tilde,
};
use redshift_protocol::contract::{ErrandItem, SidebarPlace};
use redshift_protocol::message::{ErrandToStop, Menus, Named, ProjectOption, Selected};

/// The last one of each bot and worker.
fn errands(live: &Live, names: &Names<'_>) -> Vec<Named> {
    let errands = live.exchange.timeline.errands();
    let last = errands.filter(|errand| live.last_of(errand).id == errand.id);
    let mut last: Vec<Named> = last
        .map(|errand| {
            let ErrandItem { id, name, .. } = snapshot::errand(errand, names);
            Named { id, name }
        })
        .collect();
    last.reverse();
    last
}

impl State {
    pub(super) fn menus(&self, screen: &Screen) -> Menus {
        Menus {
            work: self.work(),
            is_shared: crate::sharing::is_on(),
            projects: (self.workspace.projects.iter())
                .map(|project| ProjectOption {
                    id: project.id.clone(),
                    name: visible(&project.name).into_owned(),
                    path: with_tilde(&project.path),
                    can_be_removed: self.can_remove(&project.id)
                        && !self.looking.is_told(&Group::Project(project.id.clone())),
                })
                .collect(),
            shows_schedules: screen.place == SidebarPlace::Schedules,
            lists_projects: screen.tab == Tab::Projects,
            others_wait: self.next_waiting(screen.id).is_some(),
            has_beside: self.beside(screen.id, true).is_some(),
            selected: screen
                .selected
                .as_deref()
                .and_then(|selected| self.workspace.session(selected))
                .map(|session| self.menus_of(screen, session)),
            agents: self.agents.report(),
            put_away: self.put_away_notice(screen),
        }
    }

    fn next_queued(&self, session: &Session, activity: Activity) -> Option<String> {
        // Saying something may deny what waits for the user, which is only done where it is read.
        let can_send = activity != Activity::NeedsApproval && self.can_send_queued(&session.id);
        let first = session.queue.items().first().filter(|_| can_send);
        first.map(|message| message.id.clone())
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
        let is_repository = (self.workspace.project(&session.project))
            .is_some_and(|project| self.branches.contains_key(&project.path));
        // The chat says that instead.
        let is_aside = session.archived || session.snoozed_until.is_some();
        let merged = merged_pull(session, live).filter(|_| !is_aside);
        Selected {
            session: id.to_owned(),
            project: session.project.clone(),
            can_find: live.is_some_and(|live| !live.exchange.timeline.is_empty()),
            is_working: activity != Activity::Idle && !self.is_removing(id),
            is_stopping: live.is_some_and(Live::is_stopping),
            can_force_stop: live.is_some_and(Live::can_force_stop),
            has_queue_on_hold: matches!(queue, QueueState::OnHold | QueueState::AtLimit),
            next_queued: self.next_queued(session, activity),
            queue_awaits_reset: queue == QueueState::AtLimit,
            can_decline_resume: limit.as_ref().is_some_and(|item| item.can_cancel),
            limit_offer: limit.as_ref().and_then(|item| item.offer.clone()),
            can_try: limit.is_some_and(|item| item.can_try),
            can_continue: self.can_continue(id),
            errand: self.errand_to_stop(id).map(|errand| ErrandToStop {
                id: errand.id.clone(),
                is_worker: errand.worker.is_some(),
            }),
            asks_to_go_on: live.is_some_and(Live::asks_to_go_on),
            is_lost: session.is_lost(),
            can_undo: self.can_undo(id),
            redo: self.redo_to_leave(id),
            operations: operations
                .into_iter()
                .map(|item| Named {
                    id: item.id,
                    name: item.name,
                })
                .collect(),
            can_run: obstacle.is_none(),
            runs: self.runs_to_stop(id),
            runs_again: self.runs_again(id),
            runs_to_quote: self.runs_to_quote(id),
            errands: live.map_or_else(Vec::new, |live| {
                errands(live, &Names::new(live, &self.workspace, id))
            }),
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
            offers_watch: !is_aside && merged.is_none() && offered_watch(session, live).is_some(),
            can_watch: live.is_some_and(|live| live.publish.watch().is_some()),
            pushes_itself: watch.is_some_and(|watch| watch.auto_push),
            can_resume_watch: watch.is_some_and(|watch| can_resume_watch(watch, live)),
            can_retry_watch: watch.is_some_and(Watch::can_retry),
            merged,
            has_pull: live.is_some_and(|live| live.publish.pull.is_some()),
            steps: (self.steps(session).1.into_iter())
                .filter_map(|item| item.obstacle.is_none().then_some(item.step))
                .collect(),
            bot: self.selected_bot(session),
            setup: Some(setup(session, is_repository, &self.agents, live)),
        }
    }
}

#[cfg(test)]
mod tests {
    use redshift_protocol::contract::{Action, AgentMode};
    use redshift_protocol::message::Setup;

    use super::super::screen::ScreenId;
    use super::super::testing::with_sessions;

    const AT: ScreenId = ScreenId::WINDOW;

    #[test]
    fn the_menus_offer_what_is_below_the_message_field() {
        let (state, folder) = with_sessions();
        let screen = state.screens.get(AT).unwrap();
        let below = state.chat(screen).session.unwrap();
        let setup = state.menus(screen).selected.unwrap().setup.unwrap();
        let names = |setup: &Setup| -> Vec<String> {
            setup.models.iter().map(|it| it.name.clone()).collect()
        };
        let shown: Vec<String> = below.models.iter().map(|it| it.name.clone()).collect();
        assert_ne!(shown, Vec::<String>::new());
        assert_eq!(names(&setup), shown);
        assert_eq!((setup.mode, setup.modes), (below.mode, below.modes));
        assert_eq!((setup.agent, setup.model), (below.agent_id, below.model));
        let can_choose = setup.agents.iter().any(|agent| agent.can_be_chosen);
        assert!(!can_choose || below.can_choose_agent);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_model_and_an_effort_that_are_not_offered_are_not_taken() {
        let (mut state, folder) = with_sessions();
        let agent = state.workspace.session("a").unwrap().agent.clone();
        let effort = |id: &str| redshift_core::agent::Effort {
            id: id.into(),
            name: id.into(),
        };
        let offers = state.agents.offers.entry(agent).or_default();
        offers.set_efforts(Some("opus"), vec![effort("low")]);
        let mut choose = |model: Option<&str>, effort: Option<&str>| {
            let (model, effort) = (model.map(str::to_owned), effort.map(str::to_owned));
            let session = || "a".to_owned();
            if model.is_some() {
                let session = session();
                state.set_up(Action::SetModel { session, model });
            }
            let session = session();
            state.set_up(Action::SetEffort { session, effort });
            let entry = state.workspace.session("a").unwrap();
            (entry.model.clone(), entry.effort.clone())
        };
        let of =
            |model: &str, effort: Option<&str>| (Some(model.to_owned()), effort.map(str::to_owned));
        assert_eq!(choose(Some("opus"), Some("low")), of("opus", Some("low")));
        assert_eq!(choose(Some("other"), Some("much")), of("opus", Some("low")));
        assert_eq!(choose(None, None), of("opus", None));
        state.set_up(Action::SetMode {
            session: "a".into(),
            mode: AgentMode::Full,
        });
        let mode = state.workspace.session("a").unwrap().mode;
        assert_eq!(crate::snapshot::agent_mode(mode), AgentMode::Full);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
