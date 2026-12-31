// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is known of the `gh` command, and what the user can do about a branch on its way to GitHub.

use redshift_core::workspace::{Activity, Place, Session};

use super::agents::Found;
use super::screen::ScreenId;
use super::{State, refresh_soon, with};
use crate::contract::{PublishItem, Step};
use crate::github;
use crate::macos::on_main;
use crate::publish::Publish;
use crate::snapshot;

/// Whether `gh` can be used, as far as it was asked.
#[derive(Default)]
pub(crate) struct Github {
    pub(crate) found: Option<Found>,
    pub(crate) is_checked: bool,
}

impl State {
    pub(super) fn check_github(&mut self) {
        if std::mem::replace(&mut self.github.is_checked, true) {
            return;
        }
        crate::work::spawn(|| {
            let health = github::health();
            on_main(move || {
                with(|state| {
                    state.github = Github {
                        found: Some(health.map_or(Found::Missing, Found::There)),
                        is_checked: false,
                    };
                });
                refresh_soon();
            });
        });
    }

    /// Looks again if the user may have set it up meanwhile.
    pub(super) fn check_github_to_set_up(&mut self) {
        if self.github.found.as_ref().is_some_and(Found::needs_setup) {
            self.check_github();
        }
    }

    /// What is known of the way to GitHub, in a session that has a folder of its own.
    fn publish_of(&self, session: &Session) -> Option<&Publish> {
        let has_folder = !matches!(session.place, Place::NewWorktree | Place::Cleared(_));
        let live = self.lives.get(&session.id).filter(|_| has_folder)?;
        Some(&live.publish)
    }

    /// What the user can do about the session's branch, the next step first, and whether that can be
    /// done now. The agent takes all steps but the push, which it cannot while anything goes on.
    pub(super) fn steps(&self, session: &Session) -> Vec<(Step, bool)> {
        let id = session.id.as_str();
        let Some(publish) = self.publish_of(session) else {
            return Vec::new();
        };
        let is_idle = snapshot::activity_of(&self.lives, id) == Activity::Idle;
        let hears = is_idle && self.can_hear(id);
        let pushes = !publish.pushing && !self.is_closed(id);
        let steps = publish.steps().into_iter();
        steps
            .map(|step| (step, if step == Step::Push { pushes } else { hears }))
            .collect()
    }

    pub(super) fn publish_item(&self, session: &str) -> Option<PublishItem> {
        let session = self.workspace.session(session)?;
        snapshot::publish_item(self.publish_of(session)?, self.steps(session))
    }

    pub(super) fn take_step(&mut self, at: ScreenId, session: &str, step: Step) {
        let Some(entry) = self.workspace.session(session) else {
            return;
        };
        if !self.steps(entry).contains(&(step, true)) {
            return;
        }
        match step {
            Step::Commit => self.ask(session, &tr!("publish-ask-commit")),
            Step::Push => self.push(at, session),
            Step::CreatePull => self.ask_for_pull(session),
            Step::FixChecks => self.ask_to_fix(session),
            Step::ResolveConflicts => self.ask_to_resolve(session),
        }
    }
}

#[cfg(test)]
mod tests {
    use redshift_git::{Destination, Publication};

    use super::super::testing::with_sessions;
    use super::*;
    use crate::contract::{Action, ProgramState, SetupKind, TroubleKind};
    use crate::github::Trouble;
    use crate::publish::Reading;
    use crate::publish::tests::pull;

    /// With changes to commit and commits to push in session "a".
    fn with_changes() -> (State, std::path::PathBuf) {
        let (mut state, data) = with_sessions();
        state.lives.get_mut("a").unwrap().publish.local = Some(Publication {
            branch: "work".into(),
            uncommitted: 2,
            unpushed: 1,
            destination: Destination::To {
                remote: "origin".into(),
                branch: "work".into(),
            },
            ..Publication::default()
        });
        (state, data)
    }

    fn offered(state: &State) -> Vec<(Step, bool)> {
        let item = state.publish_item("a").unwrap();
        let steps = item.steps.into_iter();
        steps.map(|step| (step.step, step.can_take)).collect()
    }

    #[test]
    fn a_step_is_offered_only_if_it_would_be_taken() {
        let (mut state, data) = with_changes();
        assert_eq!(offered(&state), [(Step::Commit, true), (Step::Push, true)]);
        state.lives.get_mut("a").unwrap().working_since = Some(1);
        let working = [(Step::Commit, false), (Step::Push, true)];
        assert_eq!(offered(&state), working, "a push needs no agent");
        state.take_step(ScreenId::WINDOW, "a", Step::Commit);
        let live = state.lives.get_mut("a").unwrap();
        assert!(live.exchange.timeline.is_empty(), "nothing was asked");
        live.working_since = None;
        live.publish.pushing = true;
        assert_eq!(offered(&state), [(Step::Commit, true), (Step::Push, false)]);
        state.workspace.session_mut("a").unwrap().lose_talk(0);
        let lost = [(Step::Commit, false), (Step::Push, false)];
        assert_eq!(offered(&state), lost, "the agent would not hear it");
        state.take_step(ScreenId::WINDOW, "a", Step::FixChecks);
        assert!(state.lives["a"].exchange.timeline.is_empty());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_session_without_a_folder_has_no_steps() {
        let (mut state, data) = with_changes();
        state.workspace.session_mut("a").unwrap().place = Place::NewWorktree;
        assert_eq!(state.publish_item("a"), None);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_user_is_asked_once_whether_to_watch() {
        let (mut state, data) = with_changes();
        state.lives.get_mut("a").unwrap().publish.pull = Some(pull(""));
        let offered = |state: &State| {
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            state.chat(screen).session.unwrap().offers_watch
        };
        assert_eq!(offered(&state), Some(12), "whoever made it");
        let session = "a".to_owned();
        state.perform(ScreenId::WINDOW, Action::DeclineWatch { session });
        assert_eq!(offered(&state), None);
        let entry = state.workspace.session("a").unwrap();
        assert_eq!(entry.watch_answered, Some(12), "saved with it");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_to_do_about_github_is_shown_with_the_branch_and_in_the_settings() {
        let (mut state, data) = with_changes();
        let live = state.lives.get_mut("a").unwrap();
        let local = live.publish.local.clone();
        live.publish = Publish::default();
        live.publish.begin(&data);
        live.publish.heard(&data, Reading::Local(local));
        let no_answer = Reading::NoAnswer {
            trouble: Trouble::Missing,
            is_on_github: true,
        };
        live.publish.heard(&data, no_answer);
        let trouble = state.publish_item("a").unwrap().trouble.unwrap();
        assert_eq!(trouble.kind, TroubleKind::Missing);
        let kinds = |steps: Vec<crate::contract::SetupStep>| -> Vec<SetupKind> {
            steps.into_iter().map(|step| step.kind).collect()
        };
        assert_eq!(
            kinds(trouble.steps),
            [SetupKind::Install, SetupKind::SignIn]
        );
        let settings = |state: &State| {
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            state.settings(screen).github
        };
        assert_eq!(settings(&state).state, ProgramState::Unknown);
        state.github.found = Some(Found::There(redshift_agent::Health {
            version: Some("2.106.0".into()),
            standing: redshift_agent::Standing::SignedOut,
        }));
        let item = settings(&state);
        assert_eq!(item.state, ProgramState::SignedOut);
        assert_eq!(kinds(item.steps), [SetupKind::SignIn]);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_works_is_never_idle() {
        let (mut state, data) = with_sessions();
        let live = state.lives.get_mut("a").unwrap();
        assert_eq!((live.busy_since(), live.activity()), (None, Activity::Idle));
        live.working_since = Some(1);
        assert!(live.busy_since().is_some() && live.activity() != Activity::Idle);
        std::fs::remove_dir_all(data).unwrap();
    }
}
