// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is known of the `gh` command, and what the user can do about a branch on its way to GitHub.

use redshift_core::queue::Goal;
use redshift_core::text::visible;
use redshift_core::workspace::{Activity, Place, Session};
use redshift_git::{Destination, Publication};
use redshift_os::on_main;

use super::agents::Found;
use super::question::About;
use super::screen::ScreenId;
use super::{State, refresh_soon, with};
use crate::github;
use crate::publish::Publish;
use crate::snapshot;
use redshift_protocol::contract::{PublishItem, Step, StepItem, StepObstacle};
use redshift_protocol::message::Question;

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

    /// What the user can do about the session's branch: with the main button, and each step on its own.
    pub(super) fn steps(&self, session: &Session) -> (Option<StepItem>, Vec<StepItem>) {
        let Some(publish) = self.publish_of(session) else {
            return (None, Vec::new());
        };
        let item = |step, obstacle: Option<StepObstacle>| StepItem {
            step,
            obstacle: obstacle.or_else(|| self.obstacle_now(&session.id, step)),
        };
        let each = publish.steps().into_iter();
        (
            publish.next_step().map(|step| item(step, None)),
            each.map(|(step, obstacle)| item(step, obstacle)).collect(),
        )
    }

    /// What keeps `step` from being taken now, whatever the branch is like. The agent takes all steps
    /// but the push. While anything goes on, it cannot, but what still makes sense after that waits in
    /// the queue, once each.
    fn obstacle_now(&self, session: &str, step: Step) -> Option<StepObstacle> {
        if step == Step::Push {
            let is_pushing = (self.lives.get(session)).is_some_and(|live| live.publish.pushing);
            return if is_pushing {
                Some(StepObstacle::Pushing)
            } else {
                let is_closed = self.is_closed(session) || self.is_written(session);
                is_closed.then_some(StepObstacle::Closed)
            };
        }
        if !self.can_hear(session) {
            return Some(StepObstacle::Closed);
        }
        if snapshot::activity_of(&self.lives, session) == Activity::Idle {
            return None;
        }
        let goal = match step {
            Step::Commit => Goal::Commit,
            Step::CommitAndPush => Goal::CommitAndPush,
            Step::CommitAndCreatePull => Goal::CommitAndCreatePull,
            Step::PushAndCreatePull | Step::CreatePull => Goal::CreatePull,
            Step::Push | Step::FixChecks | Step::ResolveConflicts | Step::UpdateBranch => {
                return Some(StepObstacle::Working);
            }
        };
        let entry = self.workspace.session(session)?;
        entry.queue.asks_for(goal).then_some(StepObstacle::Queued)
    }

    /// Whether the user can take `step` now.
    fn offers(&self, session: &str, step: Step) -> bool {
        let Some(entry) = self.workspace.session(session) else {
            return false;
        };
        let (next, each) = self.steps(entry);
        let mut all = next.into_iter().chain(each);
        all.any(|item| item.step == step && item.obstacle.is_none())
    }

    pub(super) fn publish_item(&self, session: &str) -> Option<PublishItem> {
        let session = self.workspace.session(session)?;
        let (next, steps) = self.steps(session);
        snapshot::publish_item(self.publish_of(session)?, next, steps)
    }

    pub(super) fn take_step(&mut self, at: ScreenId, session: &str, step: Step) {
        if !self.offers(session, step) {
            return;
        }
        let local = (self.lives.get(session)).and_then(|live| live.publish.local.as_ref());
        match local {
            Some(local) if pushes_to_main(local, step) => {
                let about = About::PushToMain {
                    session: session.to_owned(),
                    step,
                    branch: local.branch.clone(),
                };
                self.ask_user(at, about);
            }
            _ => self.go_step(at, session, step),
        }
    }

    /// `None` if the step is not what the user would agree to any more.
    pub(super) fn question_of_main(
        &self,
        session: &str,
        step: Step,
        branch: &str,
    ) -> Option<Question> {
        let local = self.lives.get(session)?.publish.local.as_ref()?;
        let still = local.branch == branch && pushes_to_main(local, step);
        if !still || !self.offers(session, step) {
            return None;
        }
        let Destination::To {
            remote,
            branch: name,
        } = &local.destination
        else {
            return None;
        };
        let (name, remote) = (visible(name).into_owned(), visible(remote).into_owned());
        let title = tr!("publish-main-title", branch = name.clone());
        Some(if step == Step::Push {
            Question::Confirm {
                title,
                message: tr!(
                    "publish-main-push",
                    count = local.unpushed,
                    branch = name,
                    remote = remote
                ),
                button: tr!("publish-push"),
            }
        } else {
            Question::Confirm {
                title,
                message: tr!("publish-main-commit", branch = name, remote = remote),
                button: tr!("publish-commit-push"),
            }
        })
    }

    pub(super) fn go_step(&mut self, at: ScreenId, session: &str, step: Step) {
        match step {
            Step::Commit => {
                self.ask_in_turn(session, Goal::Commit, |_| tr!("publish-ask-commit"));
            }
            Step::CommitAndPush => self.ask_to_push(session),
            Step::CommitAndCreatePull => self.ask_for_pull(session, true),
            Step::Push => self.push(at, session),
            Step::PushAndCreatePull | Step::CreatePull => self.ask_for_pull(session, false),
            Step::FixChecks => self.ask_to_fix(session),
            Step::ResolveConflicts => self.ask_to_resolve(session),
            Step::UpdateBranch => self.ask_to_update(session),
        }
    }
}

impl State {
    /// If the branch has another name there, Git's settings say which. The agent is not told: who
    /// made the pull request chose that name, which can be a command to a shell, and there may be a
    /// password in the address.
    fn ask_to_push(&mut self, session: &str) {
        let local = (self.lives.get(session)).and_then(|live| live.publish.local.as_ref());
        let is_elsewhere = local.is_some_and(|local| {
            matches!(&local.destination, Destination::To { branch, .. } if *branch != local.branch)
        });
        self.ask_in_turn(session, Goal::CommitAndPush, |branch| {
            if is_elsewhere {
                tr!("publish-ask-push-set")
            } else {
                tr!("publish-ask-push", branch = branch.to_owned())
            }
        });
    }
}

/// It would reach the branch that others start from, without a pull request.
fn pushes_to_main(local: &Publication, step: Step) -> bool {
    local.is_main
        && matches!(local.destination, Destination::To { .. })
        && matches!(step, Step::Push | Step::CommitAndPush)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use redshift_core::timeline::{Item, NotAsked, Notice};
    use redshift_core::watch::{Ended, Watch};

    use super::super::testing::with_sessions;
    use super::*;
    use crate::changes::Changes;
    use crate::github::tests::output;
    use crate::github::{Output, Trouble};
    use crate::publish::Reading;
    use crate::publish::tests::{Project, pull, said};
    use redshift_protocol::contract::{
        Action, ChangesScope, ProgramState, SetupKind, SidePanel, TroubleKind,
    };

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

    /// The main button, then each step on its own.
    fn offered(state: &State) -> (Option<StepItem>, Vec<StepItem>) {
        let item = state.publish_item("a").unwrap();
        (item.next, item.steps)
    }

    fn item(step: Step, obstacle: Option<StepObstacle>) -> StepItem {
        StepItem { step, obstacle }
    }

    fn said_to_agent(state: &State) -> Vec<String> {
        let items = state.lives["a"].exchange.timeline.items().iter();
        let said = items.filter_map(|item| match item {
            Item::User { text, .. } => Some(text.clone()),
            _ => None,
        });
        said.collect()
    }

    #[test]
    fn a_step_is_offered_only_if_it_would_be_taken() {
        let (mut state, data) = with_changes();
        let all = |commit, push, create| {
            [
                item(Step::Commit, commit),
                item(Step::Push, push),
                item(Step::CreatePull, create),
            ]
        };
        let unknown = Some(StepObstacle::Unknown);
        let (next, each) = offered(&state);
        assert_eq!(next, Some(item(Step::CommitAndPush, None)));
        assert_eq!(each, all(None, None, unknown));
        state.lives.get_mut("a").unwrap().working_since = Some(1);
        let (next, each) = offered(&state);
        assert_eq!(next, Some(item(Step::CommitAndPush, None)));
        assert_eq!(each, all(None, None, unknown));
        for _ in 0..2 {
            state.take_step(ScreenId::WINDOW, "a", Step::Commit);
        }
        let queued = Some(StepObstacle::Queued);
        assert_eq!(offered(&state).1, all(queued, None, unknown));
        let queue = &state.workspace.session("a").unwrap().queue;
        assert_eq!(queue.items().len(), 1, "once");
        let live = state.lives.get_mut("a").unwrap();
        assert!(live.exchange.timeline.is_empty(), "nothing was asked yet");
        live.working_since = None;
        live.publish.pushing = true;
        let pushing = Some(StepObstacle::Pushing);
        assert_eq!(offered(&state).1, all(None, pushing, unknown));
        state.workspace.session_mut("a").unwrap().lose_talk(0);
        assert_eq!(
            offered(&state).1[0].obstacle,
            Some(StepObstacle::Closed),
            "the agent would not hear it"
        );
        state.take_step(ScreenId::WINDOW, "a", Step::FixChecks);
        assert!(state.lives["a"].exchange.timeline.is_empty());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_would_be_out_of_date_does_not_wait() {
        const FAILED: &str = r#"{"context":"deploy","state":"FAILURE"}"#;
        let (mut state, data) = with_changes();
        let live = state.lives.get_mut("a").unwrap();
        live.publish.pull = Some(pull(FAILED));
        live.publish.pull.as_mut().unwrap().is_behind = true;
        live.working_since = Some(1);
        for step in [Step::FixChecks, Step::ResolveConflicts, Step::UpdateBranch] {
            let wanted = item(step, Some(StepObstacle::Working));
            assert!(offered(&state).1.contains(&wanted));
            state.take_step(ScreenId::WINDOW, "a", step);
        }
        assert!(state.workspace.session("a").unwrap().queue.is_empty());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_push_to_the_main_branch_is_asked_about_every_time() {
        let (mut state, data) = with_changes();
        let change = |state: &mut State, change: &dyn Fn(&mut Publication)| {
            let live = state.lives.get_mut("a").unwrap();
            change(live.publish.local.as_mut().unwrap());
        };
        change(&mut state, &|local| {
            local.branch = "main".into();
            local.is_main = true;
            local.destination = Destination::To {
                remote: "origin".into(),
                branch: "main".into(),
            };
        });
        for step in [Step::CommitAndPush, Step::Push] {
            state.take_step(ScreenId::WINDOW, "a", step);
            assert!(said_to_agent(&state).is_empty() && !state.lives["a"].publish.pushing);
            let question = state.question_of_main("a", step, "main");
            assert!(
                matches!(question, Some(Question::Confirm { .. })),
                "{step:?}"
            );
        }
        let screen = state.screens.get_mut(ScreenId::WINDOW).unwrap();
        assert!(screen.questions.are_open());
        assert_eq!(state.question_of_main("a", Step::Push, "other"), None);
        change(&mut state, &|local| local.unpushed = 0);
        assert_eq!(state.question_of_main("a", Step::Push, "main"), None);
        state.take_step(ScreenId::WINDOW, "a", Step::Commit);
        assert_eq!(said_to_agent(&state).len(), 1, "a commit stays here");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_agent_is_asked_for_no_more_than_the_step_says() {
        for (step, wanted) in [
            (Step::Commit, "publish-ask-commit"),
            (Step::CommitAndPush, "publish-ask-push"),
            (Step::CommitAndCreatePull, "publish-ask-pull"),
            (Step::PushAndCreatePull, "publish-ask-pull-only"),
            (Step::CreatePull, "publish-ask-pull-only"),
        ] {
            let (mut state, data) = with_changes();
            state.go_step(ScreenId::WINDOW, "a", step);
            let wanted = match wanted {
                "publish-ask-commit" => tr!("publish-ask-commit"),
                "publish-ask-push" => tr!("publish-ask-push", branch = "work"),
                "publish-ask-pull" => tr!("publish-ask-pull"),
                _ => tr!("publish-ask-pull-only"),
            };
            assert_eq!(said_to_agent(&state), [wanted], "{step:?}");
            let expects = state.lives["a"].publish.expects_new;
            let creates = !matches!(step, Step::Commit | Step::CommitAndPush);
            assert_eq!(expects, creates, "{step:?}");
            std::fs::remove_dir_all(data).unwrap();
        }
    }

    #[test]
    fn the_agent_hears_neither_the_address_nor_the_name_of_a_branch_elsewhere() {
        let (mut state, data) = with_changes();
        let local = &mut state.lives.get_mut("a").unwrap().publish.local;
        let local = local.as_mut().unwrap();
        local.branch = "mine$(x)".into();
        local.destination = Destination::To {
            remote: "https://me:secret@github.com/guest/r.git".into(),
            branch: "keys$(x)".into(),
        };
        state.go_step(ScreenId::WINDOW, "a", Step::CommitAndPush);
        let said = said_to_agent(&state);
        assert_eq!(said, [tr!("publish-ask-push-set")]);
        assert!(said[0].contains("`git -c push.default=upstream push`"));
        for hidden in ["$(", "keys", "mine", "secret", "guest", "github.com"] {
            assert!(!said[0].contains(hidden), "{hidden}");
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_pull_request_closes_the_issue_that_the_session_began_with() {
        let (mut state, data) = with_changes();
        let issue = crate::start::tests::found_issue(97).issue;
        state.workspace.session_mut("a").unwrap().issue = Some(issue);
        state.go_step(ScreenId::WINDOW, "a", Step::CreatePull);
        let closes = tr!("publish-ask-pull-closes", number = "97");
        let wanted = format!("{}{closes}", tr!("publish-ask-pull-only"));
        assert!(closes.contains("Closes #97"));
        assert_eq!(said_to_agent(&state), [wanted]);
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
            let offered = state.chat(screen).session.unwrap().offers_watch;
            let selected = state.menus(screen).selected.unwrap();
            assert_eq!(selected.offers_watch, offered.is_some());
            offered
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
    fn a_watch_that_ended_makes_room_for_another_pull_request() {
        let (mut state, data) = with_changes();
        let mut show = |watched: Option<(u32, Option<Ended>)>, is_open: bool| {
            let watch = watched.map(|(number, ended)| {
                let mut watch = Watch::new(number, ("github.com", "o/r"), "work", "work");
                watch.ended = ended;
                watch
            });
            state.workspace.session_mut("a").unwrap().watch = watch;
            state.lives.get_mut("a").unwrap().publish.pull = is_open.then(|| pull(""));
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            let session = state.chat(screen).session.unwrap();
            (session.watch.map(|watch| watch.pull), session.watched_pull)
        };
        let ended = Some(Ended::Closed);
        assert_eq!(show(None, false), (None, None));
        assert_eq!(show(None, true), (None, Some(12)));
        assert_eq!(show(Some((12, None)), true), (Some(12), Some(12)));
        assert_eq!(show(Some((11, None)), true), (Some(11), Some(11)));
        assert_eq!(show(Some((12, ended)), true), (Some(12), Some(12)));
        assert_eq!(show(Some((11, ended)), true), (None, Some(12)));
        assert_eq!(show(Some((11, ended)), false), (Some(11), Some(11)));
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
            self.hear(hub);
        }

        fn hear(&mut self, hub: &Hub) {
            let folder = self.state.folder("a").unwrap();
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

        /// The agent works, and the user presses the button for `step` meanwhile.
        fn press_at_work(&mut self, step: Step) {
            self.state.lives.get_mut("a").unwrap().working_since = Some(1);
            self.state.take_step(ScreenId::WINDOW, "a", step);
            assert_eq!(self.session().queue.items().len(), 1);
        }

        /// The agent is done, and the branch is read while the queue is to go on.
        fn finish(&mut self, hub: &Hub) {
            let folder = self.state.folder("a").unwrap();
            let live = self.state.lives.get_mut("a").unwrap();
            live.working_since = None;
            assert!(live.publish.begin(&folder));
            self.state.go_on("a");
            assert_eq!(self.session().queue.items().len(), 1, "not known yet");
            self.hear(hub);
            assert!(self.session().queue.is_empty());
        }

        fn not_asked(&self) -> Vec<NotAsked> {
            let items = self.state.lives["a"].exchange.timeline.items().iter();
            let whys = items.filter_map(|item| match item {
                Item::Notice(Notice::NotAsked { why }) => Some(*why),
                _ => None,
            });
            whys.collect()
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
    fn another_open_pull_request_can_be_chosen() {
        let both = Hub::new(&[(12, "work", "OPEN"), (13, "work", "OPEN")]);
        let mut desk = Desk::new();
        desk.read(&Hub::new(&[(12, "work", "OPEN")]));
        desk.state.show_other_pull("a", 13);
        let folder = desk.state.folder("a").unwrap();
        let publish = &mut desk.state.lives.get_mut("a").unwrap().publish;
        // So that choosing does not ask GitHub itself.
        assert!(publish.begin(&folder));

        desk.state.choose_pull("a", "o/r", 14);
        desk.state.choose_pull("a", "o/other", 13);
        assert_eq!(desk.session().pulls.on("work").unwrap().number, 12);
        desk.watch();
        desk.state.choose_pull("a", "o/r", 13);
        assert_eq!(desk.session().pulls.on("work").unwrap().number, 12);
        desk.session().end_watch();

        desk.state.choose_pull("a", "o/r", 13);
        desk.state.remember_pull("a", true);
        let chosen = desk.session().pulls.on("work").unwrap().number;
        assert_eq!(chosen, 13, "an answer from before does not undo it");
        desk.state.lives.get_mut("a").unwrap().publish = Publish::default();
        desk.read(&both);
        assert_eq!(desk.shown(), Some(13));
        desk.restart();
        desk.read(&both);
        assert_eq!(desk.shown(), Some(13));
    }

    #[test]
    fn the_changes_are_read_again_once_the_base_of_the_branch_is_known() {
        let mut desk = Desk::new();
        let at = ScreenId::WINDOW;
        for scope in [ChangesScope::Uncommitted, ChangesScope::Branch] {
            desk.state.lives.get_mut("a").unwrap().publish = Publish::default();
            let screen = desk.state.screens.get_mut(at).unwrap();
            screen.panel = Some(SidePanel::Changes);
            screen.changes = Changes::default();
            screen.changes.choose(scope, Some("a".into()));
            desk.read(&Hub::new(&[(12, "work", "OPEN")]));
            let reading = &desk.state.screens.get(at).unwrap().changes.reading;
            assert!(reading.is_some());
        }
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
    fn a_pull_request_that_waited_is_expected_once_it_is_asked_for() {
        let closed = Hub::new(&[(12, "work", "CLOSED")]);
        let mut desk = Desk::new();
        desk.read(&closed);
        desk.press_at_work(Step::PushAndCreatePull);
        assert!(!desk.publish().expects_new, "the agent does something else");
        // As it is after a restart.
        let saved = serde_json::to_string(desk.session()).unwrap();
        *desk.session() = serde_json::from_str(&saved).unwrap();
        desk.session().queue.resume();
        desk.finish(&closed);
        assert_eq!(said_to_agent(&desk.state).len(), 1);
        assert!(desk.publish().expects_new && desk.state.lives["a"].working_since.is_some());
        desk.state.lives.get_mut("a").unwrap().working_since = None;
        desk.read(&Hub::new(&[(12, "work", "OPEN"), (13, "work", "OPEN")]));
        assert_eq!(desk.shown(), Some(13));
    }

    #[test]
    fn what_makes_no_sense_any_more_is_not_asked() {
        let none = Hub::new(&[]);
        let open = Hub::new(&[(12, "work", "OPEN")]);
        let begin = |hub: &Hub, step| {
            let mut desk = Desk::new();
            std::fs::write(desk.state.folder("a").unwrap().join("new.txt"), "x").unwrap();
            desk.read(hub);
            desk.press_at_work(step);
            desk
        };
        let commit = |desk: &Desk| {
            desk.project.git(&["add", "."]);
            desk.project.git(&["commit", "-q", "-m", "by the agent"]);
        };

        let mut desk = begin(&none, Step::Commit);
        commit(&desk);
        desk.finish(&none);
        assert_eq!(desk.not_asked(), [NotAsked::Done], "it is committed");
        assert_eq!(said_to_agent(&desk.state), [""; 0]);

        let mut desk = begin(&none, Step::CommitAndCreatePull);
        commit(&desk);
        desk.finish(&open);
        assert_eq!(desk.not_asked(), [NotAsked::Done], "it is there");
        assert!(!desk.publish().expects_new);

        let mut desk = begin(&open, Step::CommitAndPush);
        commit(&desk);
        desk.finish(&open);
        assert_eq!(said_to_agent(&desk.state).len(), 1, "it is not pushed");

        let mut desk = begin(&open, Step::CommitAndPush);
        desk.switch("other");
        desk.finish(&none);
        assert_eq!(desk.not_asked(), [NotAsked::OtherBranch]);

        let mut desk = begin(&none, Step::CommitAndCreatePull);
        let silent = Hub {
            refuses_branches: Some(OFFLINE),
            ..Hub::default()
        };
        desk.finish(&silent);
        assert_eq!(said_to_agent(&desk.state).len(), 1, "the agent will see");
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
    fn the_menu_offers_to_keep_a_session_while_the_chat_does() {
        let mut desk = Desk::new();
        desk.read(&Hub::new(&[(12, "work", "MERGED")]));
        let offered = |desk: &Desk| {
            let screen = desk.state.screens.get(ScreenId::WINDOW).unwrap();
            desk.state.menus(screen).selected.unwrap().merged
        };
        assert_eq!(offered(&desk), desk.suggests());
        assert_eq!(offered(&desk), Some(12));
        desk.session().snoozed_until = Some(crate::controller::now() + 60);
        assert_eq!(offered(&desk), None, "the chat says that it is snoozed");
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
