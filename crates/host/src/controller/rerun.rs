// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Running failed checks of a pull request again, when the user presses the button for it.

use redshift_core::pull::PullRef;
use redshift_os::on_main;

use super::{State, now, refresh_soon, with};
use crate::github::{gh, write};
use crate::pull::merge::{Deed, Stage};
use crate::pull::rerun::{Again, rerun};
use crate::watch::MOST_BYTES;

impl State {
    pub(super) fn can_rerun(&self, session: &str, number: u32, page: &str) -> bool {
        self.pull_to_rerun(session, number, page).is_some()
    }

    fn pull_to_rerun(&self, session: &str, number: u32, page: &str) -> Option<PullRef> {
        let pull = self.pull_to_change(session, number)?;
        let content = self.known_of(session, &pull)?;
        let again = Again::of(content, &pull, page, self.pull_views.reran())?;
        again.obstacle.is_none().then_some(pull)
    }

    /// The pull request, if its check begins to be run again.
    fn take_rerun(&mut self, session: &str, number: u32, page: &str) -> Option<PullRef> {
        let pull = self.pull_to_rerun(session, number, page)?;
        let page = page.to_owned();
        let begins = self.begin_write(session, &pull, Deed::Rerun { page }, Stage::Writing);
        begins.then_some(pull)
    }

    pub(super) fn begin_rerun(&mut self, session: String, number: u32, page: String) {
        let Some(pull) = self.take_rerun(&session, number, &page) else {
            return;
        };
        crate::work::spawn(move || {
            let mut read = |args: &[&str]| gh(&std::env::temp_dir(), args, MOST_BYTES);
            #[expect(clippy::cast_precision_loss, reason = "seconds of today are exact")]
            let now = now() as f64;
            let (stage, pages) = rerun(&mut read, &mut write, &pull, &page, now);
            on_main(move || {
                with(|state| state.rerun_ended(&session, stage, pages));
                refresh_soon();
            });
        });
    }

    fn rerun_ended(&mut self, session: &str, stage: Stage, pages: Vec<String>) {
        self.pull_views.began_again(pages);
        self.deed_ended(session, Some(stage));
        self.read_publish(session);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_core::watch::{FailedCheck, Seen};
    use redshift_protocol::contract::{
        Action, PullCheck, PullRerunning, RerunObstacle, RerunState,
    };
    use redshift_protocol::message::Refusal;
    use serde_json::{Value, json};

    use super::super::pull::tests::{looked, showing, snapshot};
    use super::super::screen::ScreenId;
    use super::super::watch::tests::look_with;
    use super::*;
    use crate::pull::rerun::Obstacle;
    use crate::pull::tests::{check, plain, with_checks};

    const AT: ScreenId = ScreenId::WINDOW;

    struct App {
        state: State,
        data: PathBuf,
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    fn page(job: u32) -> String {
        format!("https://github.com/o/r/actions/runs/7/job/{job}")
    }

    /// Of the jobs with these IDs.
    fn with_jobs(jobs: &[(u32, &str)]) -> Value {
        let jobs = jobs.iter().map(|(id, status)| {
            let mut job = check(&format!("test {}", id % 10), "FAILURE", false);
            job["detailsUrl"] = page(*id).into();
            job["status"] = json!(status);
            job
        });
        with_checks(plain(), &jobs.collect::<Vec<_>>())
    }

    fn failed() -> Value {
        with_jobs(&[(1, "COMPLETED"), (2, "COMPLETED")])
    }

    impl App {
        fn new() -> Self {
            let (mut state, data) = showing(&failed());
            // The app reads the way to GitHub by itself after a write.
            let folder = state.folder("a").unwrap();
            let publish = &mut state.lives.get_mut("a").unwrap().publish;
            let (pull, local) = (publish.pull.clone(), publish.local.clone());
            assert!(publish.begin(&folder));
            (publish.pull, publish.local) = (pull, local);
            Self { state, data }
        }

        fn watched() -> Self {
            let mut app = Self::new();
            let watch = app.state.lives["a"].publish.watch().unwrap();
            app.state
                .workspace
                .session_mut("a")
                .unwrap()
                .begin_watch(watch);
            app
        }

        fn refusal(&self, job: u32) -> Option<Refusal> {
            let action = Action::RerunCheck {
                session: "a".into(),
                number: 12,
                page: page(job),
            };
            self.state.refusal(AT, &action)
        }

        fn take(&mut self) -> bool {
            self.state.take_rerun("a", 12, &page(1)).is_some()
        }

        /// GitHub took it.
        fn started(&mut self) {
            assert!(self.take());
            let pages = vec![page(1), page(2)];
            self.state.rerun_ended("a", Stage::Done, pages);
        }

        fn look(&mut self, content: &Value) {
            let pull = self.state.lives["a"].publish.pull_ref().unwrap();
            self.state.pull_looked("a", &pull, looked(content));
            // What the write asked for may still be under way.
            self.state.pull_looked("a", &pull, looked(content));
        }

        fn shown(&self) -> (Vec<PullCheck>, Option<PullRerunning>) {
            let page = snapshot(&self.state).page.unwrap();
            (page.checks, page.rerunning)
        }

        fn obstacles(&self) -> Vec<Option<RerunObstacle>> {
            let checks = self.shown().0.into_iter();
            checks.filter_map(|it| Some(it.rerun?.obstacle)).collect()
        }

        /// Whether the agent begins to work on what the watch sees.
        fn watch_sees(&mut self, job: u32, run: &str) -> bool {
            let seen = Seen {
                head: "c2".into(),
                failed: vec![FailedCheck {
                    name: "CI / test 1".into(),
                    url: page(job),
                    run: run.into(),
                }],
                ..Seen::default()
            };
            look_with(&mut self.state, seen, Vec::new());
            self.state.lives["a"].works_for_watch()
        }
    }

    fn state_of(state: RerunState) -> PullRerunning {
        PullRerunning {
            page: page(1),
            state,
        }
    }

    #[test]
    fn pressing_twice_begins_once() {
        let mut app = App::new();
        assert_eq!(app.shown().0[0].rerun.as_ref().unwrap().checks, 2);
        assert_eq!(
            (app.refusal(1), app.refusal(3)),
            (None, Some(Refusal::Busy))
        );
        assert!(app.take());
        assert_eq!(app.shown().1.unwrap(), state_of(RerunState::Starting));
        assert!(!app.take());
        assert_eq!(app.refusal(2), Some(Refusal::Busy));
        assert!(app.state.pull_views.is_writing(), "quitting waits for it");
    }

    #[test]
    fn it_has_started_until_github_shows_it() {
        let mut app = App::new();
        app.started();
        // GitHub can still tell of the run before.
        app.look(&failed());
        assert_eq!(app.shown().1.unwrap(), state_of(RerunState::Started));
        assert_eq!(app.obstacles(), [Some(RerunObstacle::Running); 2]);
        assert!(!app.take());
        app.state.leave_pull(AT);
        assert_eq!(app.shown().1, None);
        assert!(!app.take(), "nor after the user looked elsewhere");

        app.look(&with_jobs(&[(11, "QUEUED"), (12, "QUEUED")]));
        assert_eq!((app.shown().1, app.obstacles()), (None, vec![]));
        app.look(&with_jobs(&[(11, "COMPLETED"), (12, "QUEUED")]));
        assert_eq!(app.obstacles(), [Some(RerunObstacle::Running)]);
        app.look(&with_jobs(&[(11, "COMPLETED"), (12, "COMPLETED")]));
        assert_eq!(app.obstacles(), [None, None], "it can be done once more");
    }

    #[test]
    fn why_it_was_refused_stays_and_it_can_be_tried_again() {
        let mut app = App::new();
        assert!(app.take());
        let refused = Stage::NotRun(Obstacle::TooOld);
        app.state.rerun_ended("a", refused, Vec::new());
        app.look(&failed());
        let why = RerunObstacle::TooOld;
        assert_eq!(
            app.shown().1.unwrap(),
            state_of(RerunState::Refused { why })
        );
        assert_eq!(app.obstacles(), [None, None]);
        assert!(app.take());
    }

    #[test]
    fn the_watch_takes_what_runs_again_for_running() {
        let mut app = App::watched();
        assert!(app.take());
        assert!(!app.watch_sees(1, "t1"), "it is about to run again");
        let mut app = App::watched();
        app.started();
        assert!(!app.watch_sees(1, "t1"), "GitHub does not show it yet");
        assert!(app.watch_sees(11, "t2"), "it failed again");

        assert!(
            App::watched().watch_sees(1, "t1"),
            "nobody had it run again"
        );
    }

    #[test]
    fn a_refused_one_is_left_to_the_watch() {
        let mut app = App::watched();
        assert!(app.take());
        let refused = Stage::NotRun(Obstacle::NoPermission);
        app.state.rerun_ended("a", refused, Vec::new());
        assert!(app.watch_sees(1, "t1"));
    }
}
