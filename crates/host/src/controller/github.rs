// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is known of the `gh` command, and what the user can do about a branch on its way to GitHub.

use redshift_core::workspace::{Activity, Place, Session};
use redshift_os::on_main;

use super::agents::Found;
use super::screen::ScreenId;
use super::{State, refresh_soon, with};
use crate::github;
use crate::publish::Publish;
use crate::snapshot;
use redshift_protocol::contract::{PublishItem, Step};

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

    /// A pull request of `branch` is known, whether or not GitHub answered since the launch.
    pub(super) fn may_have_pull(&self, session: &str, branch: &str) -> bool {
        let live = self.lives.get(session);
        let remembers = |entry: &Session| entry.known_pulls().on(branch).is_some();
        live.is_some_and(|live| live.publish.pull.is_some())
            || self.workspace.session(session).is_some_and(remembers)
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
    use std::cell::RefCell;
    use std::path::PathBuf;

    use redshift_core::watch::Ended;
    use redshift_git::{Destination, Publication};

    use super::super::testing::with_sessions;
    use super::*;
    use crate::github::tests::output;
    use crate::github::{Output, Trouble};
    use crate::publish::Reading;
    use crate::publish::tests::{Project, pull, said};
    use redshift_protocol::contract::{Action, ProgramState, SetupKind, TroubleKind};

    /// With changes to commit and commits to push in session "a".
    fn with_changes() -> (State, PathBuf) {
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
        let kinds = |steps: Vec<redshift_protocol::contract::SetupStep>| -> Vec<SetupKind> {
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

    /// GitHub, as `gh` tells of it: the pull requests with their branch and state.
    #[derive(Default)]
    struct Hub {
        pulls: Vec<(u32, &'static str, &'static str)>,
        /// What it says about a pull request that is asked for by its number.
        refuses: Option<&'static str>,
        /// What it says about a branch.
        refuses_branches: Option<&'static str>,
    }

    const GONE: &str = "GraphQL: Could not resolve to a PullRequest with the number of 12.";
    const NO_ACCESS: &str = "GraphQL: Could not resolve to a Repository with the name 'o/r'.";
    const OFFLINE: &str = "error connecting to api.github.com";

    impl Hub {
        fn new(pulls: &[(u32, &'static str, &'static str)]) -> Self {
            Self {
                pulls: pulls.to_vec(),
                ..Self::default()
            }
        }

        fn answer(&self, args: &[&str], branch: &str) -> Output {
            let tell = |found: Option<&(u32, &str, &str)>, none: &str| match found {
                Some((number, head, state)) => said(*number, head, state),
                None => output(1, "", none),
            };
            match args {
                ["pr", "view", "--json", _] => {
                    if let Some(refusal) = self.refuses_branches {
                        return output(1, "", refusal);
                    }
                    let all = self.pulls.iter().filter(|(_, head, _)| *head == branch);
                    let found = all.max_by_key(|(number, _, state)| (*state == "OPEN", *number));
                    tell(found, "no pull requests found for branch")
                }
                ["pr", "view", url, "--json", _] => {
                    if let Some(refusal) = self.refuses {
                        return output(1, "", refusal);
                    }
                    let number = url.strip_prefix("https://github.com/o/r/pull/").unwrap();
                    let is_it = |pull: &&(u32, _, _)| pull.0.to_string() == number;
                    tell(self.pulls.iter().find(is_it), GONE)
                }
                _ => panic!("{args:?}"),
            }
        }
    }

    /// Session "a" in a repository, on branch "work" with a commit of its own.
    struct Desk {
        state: State,
        project: Project,
        data: PathBuf,
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    impl Desk {
        fn new() -> Self {
            let (state, data) = with_sessions();
            let project = Project::at(state.folder("a").unwrap());
            let desk = Self {
                state,
                project,
                data,
            };
            desk.switch("work");
            desk
        }

        fn switch(&self, branch: &str) {
            self.project.git(&["switch", "-q", "-C", branch]);
            let commit = ["commit", "-q", "--allow-empty", "-m", branch];
            self.project.git(&commit);
        }

        fn return_to(&self, branch: &str) {
            self.project.git(&["switch", "-q", branch]);
        }

        fn read(&mut self, hub: &Hub) {
            let folder = self.state.folder("a").unwrap();
            let publish = &mut self.state.lives.get_mut("a").unwrap().publish;
            assert!(publish.begin(&folder));
            let head = std::fs::read_to_string(folder.join(".git/HEAD")).unwrap();
            let branch = head.trim().strip_prefix("ref: refs/heads/").unwrap();
            let readings = RefCell::new(Vec::new());
            let lookup = self.state.lookup("a");
            let gh = |args: &[&str]| Ok(hub.answer(args, branch));
            crate::publish::ask(&folder, lookup, &gh, &|reading| {
                readings.borrow_mut().push(reading);
            });
            for reading in readings.into_inner() {
                self.state.publish_read("a", &folder, reading);
            }
        }

        fn publish(&self) -> &Publish {
            &self.state.lives["a"].publish
        }

        /// The number in the top bar.
        fn shown(&self) -> Option<u32> {
            Some(self.state.publish_item("a")?.pull?.number)
        }

        /// The pull request after which archiving is suggested.
        fn suggests(&self) -> Option<u32> {
            let screen = self.state.screens.get(ScreenId::WINDOW).unwrap();
            self.state.chat(screen).session.unwrap().merged
        }

        fn creates(&self) -> bool {
            self.publish().can_create_pull()
        }

        fn session(&mut self) -> &mut Session {
            self.state.workspace.session_mut("a").unwrap()
        }

        /// Watches the pull request that is shown.
        fn watch(&mut self) {
            let watch = self.publish().watch().unwrap();
            self.session().begin_watch(watch);
        }

        /// The app is started again.
        fn restart(&mut self) {
            let saved = serde_json::to_string(self.session()).unwrap();
            *self.session() = serde_json::from_str(&saved).unwrap();
            self.state.lives.get_mut("a").unwrap().publish = Publish::default();
        }
    }

    #[test]
    fn an_open_pull_request_stays_the_one_of_its_branch() {
        let mut desk = Desk::new();
        desk.read(&Hub::new(&[(12, "work", "OPEN")]));
        assert_eq!(desk.shown(), Some(12));
        desk.watch();
        let both = Hub::new(&[(12, "work", "OPEN"), (13, "work", "OPEN")]);
        desk.read(&both);
        assert_eq!(desk.shown(), Some(12), "the watched one");
        desk.session().end_watch();
        desk.read(&both);
        assert_eq!(desk.shown(), Some(12), "nor without a watch");
        desk.restart();
        desk.read(&both);
        assert_eq!(desk.shown(), Some(12), "nor after a restart");
        desk.read(&Hub::new(&[(12, "work", "CLOSED"), (13, "work", "OPEN")]));
        assert_eq!(desk.shown(), Some(13), "the open one takes its place");
        desk.read(&both);
        assert_eq!(desk.shown(), Some(13));
    }

    #[test]
    fn a_session_saved_without_a_pull_request_finds_it_by_the_branch() {
        let mut desk = Desk::new();
        let saved = serde_json::to_string(desk.session()).unwrap();
        assert!(!saved.contains("pulls"), "as it was saved before");
        desk.restart();
        desk.read(&Hub::new(&[(12, "work", "OPEN")]));
        assert_eq!(desk.shown(), Some(12));
        assert_eq!(desk.session().pulls.on("work").unwrap().number, 12);
    }

    #[test]
    fn each_branch_keeps_its_pull_request() {
        let mut desk = Desk::new();
        desk.read(&Hub::new(&[(12, "work", "OPEN")]));
        let hub = Hub::new(&[
            (12, "work", "OPEN"),
            (13, "work", "OPEN"),
            (14, "other", "OPEN"),
        ]);
        desk.switch("other");
        desk.read(&hub);
        assert_eq!(desk.shown(), Some(14));
        desk.switch("new");
        desk.read(&hub);
        assert_eq!(desk.shown(), None);
        assert!(desk.creates(), "that branch has none");
        desk.return_to("work");
        desk.read(&hub);
        assert_eq!(desk.shown(), Some(12), "the one from before");
        desk.return_to("other");
        desk.read(&hub);
        assert_eq!(desk.shown(), Some(14));
    }

    #[test]
    fn a_created_pull_request_takes_the_place_of_the_one_before() {
        let closed = Hub::new(&[(12, "work", "CLOSED")]);
        // Someone opened the old one again meanwhile.
        let both = Hub::new(&[(12, "work", "OPEN"), (13, "work", "OPEN")]);
        let mut desk = Desk::new();
        desk.read(&closed);
        let step = Step::CreatePull;
        desk.state.take_step(ScreenId::WINDOW, "a", step);
        assert!(desk.state.lives["a"].working_since.is_some());
        desk.read(&closed);
        assert!(desk.publish().expects_new, "the agent is not done");
        desk.state.lives.get_mut("a").unwrap().working_since = None;
        desk.read(&both);
        assert_eq!(desk.shown(), Some(13));
        assert!(!desk.publish().expects_new);
        desk.read(&both);
        assert_eq!(desk.shown(), Some(13), "it is remembered");
    }

    #[test]
    fn a_created_pull_request_does_not_take_over_a_watch() {
        let mut desk = Desk::new();
        desk.read(&Hub::new(&[(12, "work", "OPEN")]));
        desk.watch();
        desk.state.lives.get_mut("a").unwrap().publish.expects_new = true;
        let both = Hub::new(&[(12, "work", "OPEN"), (13, "work", "OPEN")]);
        desk.read(&both);
        assert_eq!(desk.shown(), Some(12));
        // The watch has not looked yet.
        desk.read(&Hub::new(&[(12, "work", "MERGED"), (13, "work", "OPEN")]));
        assert_eq!(desk.shown(), Some(13));
        assert_eq!(desk.session().watch.as_ref().unwrap().pull, 12);
        assert_eq!(desk.suggests(), None);
        desk.session().watch.as_mut().unwrap().ended = Some(Ended::Merged);
        desk.read(&both);
        assert_eq!(desk.shown(), Some(13), "after the watch, too");
        assert_eq!(desk.session().watch.as_ref().unwrap().pull, 12);
    }

    #[test]
    fn archiving_is_not_suggested_while_the_watched_pull_request_is_open() {
        let mut desk = Desk::new();
        desk.read(&Hub::new(&[(12, "work", "OPEN")]));
        desk.watch();
        desk.switch("other");
        let hub = Hub::new(&[(12, "work", "OPEN"), (13, "other", "MERGED")]);
        desk.read(&hub);
        assert_eq!((desk.shown(), desk.suggests()), (Some(13), None));
        desk.session().end_watch();
        assert_eq!(desk.suggests(), Some(13));
    }

    #[test]
    fn archiving_is_not_suggested_while_the_next_pull_request_is_open() {
        let mut desk = Desk::new();
        desk.read(&Hub::new(&[(12, "work", "OPEN")]));
        desk.watch();
        desk.session().watch.as_mut().unwrap().ended = Some(Ended::Merged);
        desk.read(&Hub::new(&[(12, "work", "MERGED"), (13, "work", "OPEN")]));
        assert_eq!((desk.shown(), desk.suggests()), (Some(13), None));
        desk.read(&Hub::new(&[(12, "work", "MERGED"), (13, "work", "CLOSED")]));
        assert_eq!(desk.suggests(), Some(12));
    }

    /// While `silent` answers, nothing is suggested; once GitHub answers again it is as before.
    fn suggests_nothing(silent: &Hub, restarts: bool) {
        let merged = Hub::new(&[(12, "work", "MERGED")]);
        let mut desk = Desk::new();
        desk.read(&merged);
        assert_eq!(desk.suggests(), Some(12));
        assert!(desk.creates(), "there are commits to push");
        if restarts {
            desk.restart();
            assert!(desk.state.may_have_pull("a", "work"));
            assert_eq!((desk.suggests(), desk.creates()), (None, false));
        }
        for _ in 0..2 {
            desk.read(silent);
            assert_eq!((desk.suggests(), desk.creates()), (None, false));
        }
        assert!(desk.publish().trouble().is_some(), "it is told");
        assert!(desk.session().pulls.on("work").is_some());
        desk.read(&merged);
        assert_eq!((desk.suggests(), desk.creates()), (Some(12), true));
    }

    fn refusing(refusal: &'static str) -> Hub {
        Hub {
            refuses: Some(refusal),
            ..Hub::default()
        }
    }

    #[test]
    fn nothing_is_suggested_offline() {
        suggests_nothing(&refusing(OFFLINE), false);
    }

    #[test]
    fn nothing_is_suggested_offline_after_a_restart() {
        suggests_nothing(&refusing(OFFLINE), true);
    }

    #[test]
    fn nothing_is_suggested_once_the_pull_request_is_gone() {
        suggests_nothing(&refusing(GONE), false);
    }

    #[test]
    fn nothing_is_suggested_once_it_is_gone_after_a_restart() {
        suggests_nothing(&refusing(GONE), true);
    }

    #[test]
    fn nothing_is_suggested_without_access() {
        suggests_nothing(&refusing(NO_ACCESS), false);
    }

    #[test]
    fn nothing_is_suggested_without_access_after_a_restart() {
        suggests_nothing(&refusing(NO_ACCESS), true);
    }

    #[test]
    fn nothing_is_suggested_while_there_may_be_another_one() {
        let half = Hub {
            refuses_branches: Some(OFFLINE),
            ..Hub::new(&[(12, "work", "MERGED")])
        };
        suggests_nothing(&half, false);
    }

    #[test]
    fn a_session_is_kept_only_after_the_pull_request_that_was_asked_about() {
        let mut desk = Desk::new();
        desk.read(&Hub::new(&[(12, "work", "OPEN")]));
        desk.watch();
        desk.session().watch.as_mut().unwrap().ended = Some(Ended::Merged);
        let first = Hub::new(&[(12, "work", "MERGED")]);
        let both = Hub::new(&[(12, "work", "MERGED"), (13, "work", "MERGED")]);
        for (hub, pull) in [(&first, 12), (&both, 13)] {
            desk.read(hub);
            assert_eq!(desk.suggests(), Some(pull));
            let session = "a".to_owned();
            let keep = Action::KeepSession { session, pull };
            desk.state.perform(ScreenId::WINDOW, keep);
            assert_eq!(desk.suggests(), None);
        }
        desk.switch("main");
        desk.read(&both);
        assert_eq!(desk.suggests(), None, "nor about the first again");
    }

    #[test]
    fn an_open_pull_request_takes_the_place_of_one_that_is_gone() {
        let mut desk = Desk::new();
        desk.read(&Hub::new(&[(12, "work", "OPEN")]));
        desk.read(&Hub::new(&[(13, "work", "MERGED")]));
        assert_eq!(desk.shown(), Some(12), "a merged one is no answer");
        desk.read(&Hub::new(&[(13, "work", "OPEN")]));
        assert_eq!(desk.shown(), Some(13));
    }

    #[test]
    fn a_remembered_pull_request_is_asked_about_without_a_remote() {
        let mut desk = Desk::new();
        desk.read(&Hub::new(&[(12, "work", "MERGED")]));
        desk.project.git(&["remote", "remove", "origin"]);
        desk.read(&Hub {
            refuses: Some(OFFLINE),
            ..Hub::default()
        });
        assert_eq!(desk.suggests(), None);
    }
}
