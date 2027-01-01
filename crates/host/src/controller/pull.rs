// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The panel with the pull request of a session. It is read only while it is open and the app is in
//! front, and nothing in it reaches the agent by itself.

use std::time::Instant;

use redshift_core::pull::PullRef;
use redshift_core::workspace::Session;
use redshift_os::{after, on_main};
use redshift_protocol::contract::{Action, SidePanel};
use redshift_protocol::message::ToScreen;

use super::screen::{Screen, ScreenId};
use super::{State, refresh_soon, with};
use crate::github::gh;
use crate::pull::reply::found;
use crate::pull::{Comment, Content, Looked, View, log, look};
use crate::snapshot::pull::{PullShown, Writing};
use crate::watch::MOST_BYTES;

/// Seconds between questions whether it is time for the next look.
const TICK: f64 = 5.0;

pub(super) fn start() {
    after(TICK, || {
        with(State::look_at_pulls);
        start();
    });
}

impl State {
    /// Begins the looks that are due.
    pub(super) fn look_at_pulls(&mut self) {
        if !self.screens.is_any_active() || self.is_departing() {
            return;
        }
        let shown = self.screens.iter().filter(|screen| shows_pull(screen));
        let shown: Vec<String> = shown.filter_map(|screen| screen.selected.clone()).collect();
        for session in shown {
            let live = self.lives.get(&session);
            let Some(pull) = live.and_then(|live| live.publish.pull_ref()) else {
                continue;
            };
            if !self.pull_views.begin(&session, &pull, Instant::now()) {
                continue;
            }
            crate::work::spawn(move || {
                let folder = std::env::temp_dir();
                let looked = look(&mut |args| gh(&folder, args, MOST_BYTES), &pull);
                on_main(move || {
                    with(|state| state.pull_looked(&session, &pull, looked));
                    refresh_soon();
                });
            });
        }
    }

    pub(super) fn pull_looked(&mut self, session: &str, pull: &PullRef, looked: Looked) {
        if self.workspace.session(session).is_none() {
            self.pull_views.forget(session);
        }
        self.pull_views.heard(session, pull, looked, Instant::now());
        let view = self.pull_views.get(session, pull);
        if let Some(content) = view.and_then(|view| view.content.as_deref()) {
            let said = &mut self.workspace.said;
            let arrived = said.look_for(pull, |letter| found(letter, content));
            if !arrived.is_empty() {
                self.end_replies(pull, &arrived);
                self.save_workspace();
            }
        }
    }

    /// The panel was opened, or the branch on GitHub is not the one that it shows.
    pub(super) fn hurry_pull(&mut self, session: &str) {
        self.pull_views.hurry(session, Instant::now());
        self.look_at_pulls();
    }

    /// After the way to GitHub was read.
    pub(super) fn follow_pull(&mut self, session: &str) {
        let live = self.lives.get(session);
        let pull = live.and_then(|live| live.publish.pull.as_ref());
        let content = self.pull_views.content(session);
        if let (Some(pull), Some(content)) = (pull, content)
            && pull.commit != content.summary.commit
        {
            self.hurry_pull(session);
        }
    }

    /// The screen is about to show something else. What it showed until now is not new any more.
    pub(super) fn leave_pull(&mut self, at: ScreenId) {
        let shown = self.screens.get(at).filter(|screen| shows_pull(screen));
        if let Some(session) = shown.and_then(|screen| screen.selected.clone()) {
            self.pull_views.saw(&session);
        }
    }

    pub(super) fn toggle_check_log(&mut self, session: String, page: String) {
        let Some((pull, job)) = self.pull_views.toggle_log(&session, &page) else {
            return;
        };
        crate::work::spawn(move || {
            let folder = std::env::temp_dir();
            let read = log::read(&mut |args| gh(&folder, args, log::MOST_BYTES), &pull, &job);
            on_main(move || {
                with(|state| state.pull_views.heard_log(&session, &page, read));
                refresh_soon();
            });
        });
    }

    /// The watch says which pull request its branch has.
    fn watches_pull(&self, session: &str) -> bool {
        let branch = (self.lives.get(session))
            .and_then(|live| live.publish.local.as_ref())
            .map(|local| &local.branch);
        (self.watch(session)).is_some_and(|watch| Some(&watch.branch) == branch)
    }

    /// Goes by another pull request of the same branch from now on, as if it had been found.
    pub(super) fn choose_pull(&mut self, session: &str, repository: &str, number: u32) {
        let content = self.pull_views.content(session);
        let mut others = content.into_iter().flat_map(|content| &content.others);
        let is_there = others.any(|it| it.repository == repository && it.number == number);
        let live = self.lives.get(session);
        let shown = live.and_then(|live| live.publish.pull_ref());
        let (Some(shown), true, false) = (shown, is_there, self.watches_pull(session)) else {
            return;
        };
        let chosen = PullRef {
            repository: repository.to_owned(),
            number,
            ..shown
        };
        let entry = self.workspace.session_mut(session);
        if entry.is_some_and(|entry| entry.pulls.remember(chosen)) {
            self.save_workspace();
            self.read_publish(session);
        }
    }

    /// Without what is in it while the panel is closed.
    pub(super) fn pull_shown(&self, screen: &Screen) -> PullShown {
        let shown = |session: &Session| {
            let live = self.lives.get(&session.id)?;
            let pull = live.publish.pull_ref();
            if !shows_pull(screen) {
                return Some(PullShown {
                    session: Some(session.id.clone()),
                    loading: pull.is_some(),
                    pull,
                    ..PullShown::default()
                });
            }
            let view = (pull.as_ref()).and_then(|pull| self.pull_views.get(&session.id, pull));
            let trouble = view.and_then(|view| view.trouble.as_ref());
            let trouble = trouble.or_else(|| live.publish.trouble().filter(|_| pull.is_none()));
            let content = view.and_then(|view| view.content.clone());
            let (_, steps) = self.steps(session);
            let has_nothing = content.is_none() && trouble.is_none();
            let rests = has_nothing
                && (pull.as_ref())
                    .is_some_and(|pull| self.pull_views.rests(&pull.host, Instant::now()));
            Some(PullShown {
                session: Some(session.id.clone()),
                loading: has_nothing && !rests && (pull.is_some() || live.publish.is_awaited()),
                rests,
                content,
                is_old: view.is_some_and(|view| view.is_old),
                trouble: trouble.cloned(),
                solves: steps,
                news: view.and_then(View::news),
                log: view.and_then(View::log).cloned(),
                is_watched: self.watches_pull(&session.id),
                writing: (pull.as_ref()).map_or_else(Writing::default, |pull| Writing {
                    own: self.pull_views.write(&session.id, pull).cloned(),
                    is_busy: self.pull_views.is_busy(pull),
                    reran: self.pull_views.reran().clone(),
                }),
                pull,
            })
        };
        let selected = screen.selected.as_deref();
        let session = selected.and_then(|session| self.workspace.session(session));
        session.and_then(shown).unwrap_or_else(|| PullShown {
            session: session.map(|session| session.id.clone()),
            ..PullShown::default()
        })
    }

    /// Opens a page about a part of the pull request, if it is one of those that GitHub told.
    pub(super) fn open_pull_part(&mut self, at: ScreenId, action: &Action) {
        let url = match action {
            Action::OpenCheck { session, page } => {
                let checks = self
                    .pull_views
                    .content(session)
                    .map(|it| &it.summary.checks.items);
                let mut checks = checks.into_iter().flatten();
                checks
                    .find(|check| check.url == *page)
                    .map(|check| check.url.clone())
            }
            Action::OpenPullComment { session, comment } => {
                let mut all = self
                    .pull_views
                    .content(session)
                    .into_iter()
                    .flat_map(comments);
                all.find(|other| other.id == *comment)
                    .and_then(|comment| comment.url.clone())
            }
            _ => None,
        };
        if let Some(url) = url.filter(|url| !url.is_empty()) {
            self.send_to(at, ToScreen::OpenUrl { url });
        }
    }
}

pub(super) fn shows_pull(screen: &Screen) -> bool {
    screen.panel == Some(SidePanel::Pull)
}

fn comments(content: &Content) -> impl Iterator<Item = &Comment> {
    let threads = content.threads.items.iter();
    let of_threads = threads.flat_map(|thread| &thread.comments.items);
    of_threads.chain(&content.comments.items)
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::PathBuf;

    use redshift_git::Publication;
    use redshift_protocol::contract::{
        ChecksState, FoldReason, MergeStanding, PullLog, PullNews, PullSnapshot, StateMeaning,
        Step, TroubleKind,
    };
    use redshift_protocol::message::Snapshot;
    use serde_json::{Value, json};

    use super::super::testing::{shows, take, with_sessions};
    use super::*;
    use crate::github::Trouble;
    use crate::publish::tests::pull;
    use crate::pull::tests::{check, comment, list, person, plain, read, thread, with_checks};

    const AT: ScreenId = ScreenId::WINDOW;

    /// The panel is open on session "a", whose pull request GitHub told this of.
    pub(in crate::controller) fn showing(content: &Value) -> (State, PathBuf) {
        let (mut state, data) = with_sessions();
        let live = state.lives.get_mut("a").unwrap();
        live.publish.pull = Some(pull(""));
        live.publish.local = Some(Publication {
            branch: "work".into(),
            ..Publication::default()
        });
        let pull = live.publish.pull_ref().unwrap();
        state.screens.get_mut(AT).unwrap().panel = Some(SidePanel::Pull);
        assert!(state.pull_views.begin("a", &pull, Instant::now()));
        state.pull_looked("a", &pull, looked(content));
        (state, data)
    }

    pub(in crate::controller) fn looked(content: &Value) -> Looked {
        Looked {
            result: Ok(read(content)),
            is_limited: false,
        }
    }

    pub(in crate::controller) fn snapshot(state: &State) -> PullSnapshot {
        let shown = |screen: &Screen| state.pull_shown(screen).snapshot();
        state.made_for(AT, shown).unwrap()
    }

    fn opened(state: &mut State, action: Action) -> Vec<ToScreen> {
        state.for_screens.clear();
        state.perform(AT, action);
        take(state, AT)
    }

    #[test]
    fn the_panel_shows_what_is_in_it() {
        let mut content = with_checks(
            plain(),
            &[
                check("lint", "SUCCESS", false),
                check("test", "FAILURE", true),
            ],
        );
        let mut resolved = thread(
            "t1",
            &[comment("2027-01-02T00:00:00Z", &person("bob"), "b")],
        );
        resolved["isResolved"] = json!(true);
        content["reviewThreads"] = list(&[
            resolved,
            thread(
                "t2",
                &[comment("2027-01-04T00:00:00Z", &person("bob"), "d")],
            ),
        ]);
        content["comments"] = list(&[comment("2027-01-03T00:00:00Z", &Value::Null, "c")]);
        let (state, data) = showing(&content);
        let shown = snapshot(&state);
        assert_eq!(
            (shown.session.as_deref(), shown.loading),
            (Some("a"), false)
        );
        let page = shown.page.unwrap();
        let checks: Vec<_> = page
            .checks
            .iter()
            .map(|it| (&it.state, it.required))
            .collect();
        assert_eq!(
            checks,
            [(&ChecksState::Failed, true), (&ChecksState::Passed, false)]
        );
        let talks: Vec<_> = (page.talks.iter())
            .map(|talk| (talk.place.as_deref(), &talk.folded))
            .collect();
        assert_eq!(
            talks,
            [
                (Some("a.rs:3"), &None),
                (None, &None),
                (Some("a.rs:3"), &Some(FoldReason::Resolved)),
            ],
            "the latest first"
        );
        assert_eq!(page.talks[1].comments[0].author, "");
        let written = page.talks[1].comments[0].written;
        assert_eq!(written, Some(1_798_934_400.0));
        assert_eq!(page.meaning, StateMeaning::Waits, "a required check failed");
        let _ = std::fs::remove_dir_all(data);
    }

    impl State {
        /// The panel knows of another pull request from the same branch.
        pub(in crate::controller) fn show_other_pull(&mut self, session: &str, number: u32) {
            let pull = self.lives[session].publish.pull_ref().unwrap();
            self.pull_views.begin(session, &pull, Instant::now());
            self.pull_looked(session, &pull, looked(&with_other(number)));
        }
    }

    fn with_other(number: u32) -> Value {
        let mut content = plain();
        content["headRef"]["associatedPullRequests"] = list(&[json!({
            "number": number, "title": "Same for 1.x", "baseRefName": "1.x",
            "repository": {"nameWithOwner": "o/r"},
        })]);
        content
    }

    #[test]
    fn other_pull_requests_show_and_cannot_be_chosen_during_a_watch() {
        let (mut state, data) = showing(&with_other(13));
        let page = snapshot(&state).page.unwrap();
        let other = &page.others[0];
        assert_eq!((other.number, &*other.base), (13, "1.x"));
        assert!(page.can_choose);
        let watch = state.lives["a"].publish.watch().unwrap();
        state.workspace.session_mut("a").unwrap().begin_watch(watch);
        assert!(!snapshot(&state).page.unwrap().can_choose);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn commits_are_new_until_the_user_has_looked() {
        let mut before = plain();
        before["headRefOid"] = "c1".into();
        let (mut state, data) = showing(&before);
        let news = |state: &State| snapshot(state).page.unwrap().news;
        assert_eq!(news(&state), None);
        let pull = state.lives["a"].publish.pull_ref().unwrap();
        state.pull_looked("a", &pull, looked(&plain()));
        assert_eq!(news(&state), Some(PullNews::Commits { count: 1 }));
        state.pull_looked("a", &pull, looked(&plain()));
        assert!(news(&state).is_some(), "it is still open");
        state.leave_pull(AT);
        assert_eq!(news(&state), None);

        let mut rewritten = plain();
        rewritten["headRefOid"] = "c3".into();
        rewritten["commits"] = list(&[json!({"commit": {"oid": "c3"}})]);
        state.pull_looked("a", &pull, looked(&rewritten));
        assert_eq!(news(&state), Some(PullNews::Unclear));
        state.screens.get_mut(AT).unwrap().panel = None;
        state.leave_pull(AT);
        state.screens.get_mut(AT).unwrap().panel = Some(SidePanel::Pull);
        assert!(news(&state).is_some(), "nobody saw it in a closed panel");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_log_of_one_check_shows_at_a_time() {
        let page = |job: u32| format!("https://github.com/o/r/actions/runs/1/job/{job}");
        let failed = |job: u32| {
            let mut check = check(&format!("test {job}"), "FAILURE", false);
            check["detailsUrl"] = page(job).into();
            check
        };
        let elsewhere = check("lint", "FAILURE", false);
        let content = with_checks(plain(), &[failed(1), failed(2), elsewhere]);
        let (mut state, data) = showing(&content);
        let logs = |state: &State| {
            let checks = snapshot(state).page.unwrap().checks.into_iter();
            checks.map(|it| (it.has_log, it.log)).collect::<Vec<_>>()
        };
        assert_eq!(logs(&state), [(false, None), (true, None), (true, None)]);

        let views = &mut state.pull_views;
        assert!(views.toggle_log("a", "https://ci.example/1").is_none());
        assert_eq!(views.toggle_log("a", &page(1)).unwrap().1, "1");
        assert_eq!(views.toggle_log("a", &page(2)).unwrap().1, "2");
        let read = |text: &str| {
            Ok(log::Excerpt {
                text: text.to_owned(),
                is_cut: false,
            })
        };
        views.heard_log("a", &page(1), read("old"));
        assert_eq!(
            logs(&state)[1..],
            [(true, None), (true, Some(PullLog::Reading))]
        );
        state.pull_views.heard_log("a", &page(2), read("new"));
        let shown = PullLog::Read {
            text: "new".into(),
            cut: false,
        };
        assert_eq!(logs(&state)[2].1, Some(shown));
        assert!(state.pull_views.toggle_log("a", &page(2)).is_none());
        assert!(logs(&state).iter().all(|(_, log)| log.is_none()));

        assert!(state.pull_views.toggle_log("a", &page(2)).is_some());
        let pull = state.lives["a"].publish.pull_ref().unwrap();
        // It ran again.
        let again = with_checks(plain(), &[failed(3)]);
        state.pull_looked("a", &pull, looked(&again));
        state.pull_looked("a", &pull, looked(&content));
        assert!(logs(&state).iter().all(|(_, log)| log.is_none()));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_branch_that_is_behind_can_be_given_to_the_agent() {
        let mut content = plain();
        content["mergeStateStatus"] = json!("BEHIND");
        let (mut state, data) = showing(&content);
        assert_eq!(snapshot(&state).page.unwrap().resolve, None);
        let publish = &mut state.lives.get_mut("a").unwrap().publish;
        publish.pull.as_mut().unwrap().is_behind = true;
        let resolve = snapshot(&state).page.unwrap().resolve;
        assert_eq!(resolve.unwrap().step, Step::UpdateBranch);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn conflicts_can_be_given_to_the_agent() {
        let mut content = plain();
        content["mergeStateStatus"] = json!("DIRTY");
        let (state, data) = showing(&content);
        let page = snapshot(&state).page.unwrap();
        assert_eq!(page.standing, MergeStanding::Conflicts);
        let offered = |state: &State| {
            let each = state.steps(state.workspace.session("a").unwrap()).1;
            each.into_iter()
                .find(|item| item.step == Step::ResolveConflicts)
        };
        assert_eq!(page.resolve, offered(&state), "as in the top bar");

        content["mergeStateStatus"] = json!("CLEAN");
        let (state, other) = showing(&content);
        assert_eq!(snapshot(&state).page.unwrap().resolve, None);
        for data in [data, other] {
            let _ = std::fs::remove_dir_all(data);
        }
    }

    #[test]
    fn only_pages_that_github_told_of_are_opened() {
        let mut content = with_checks(plain(), &[check("lint", "SUCCESS", false)]);
        content["comments"] = list(&[comment("c", &person("bob"), "c")]);
        let (mut state, data) = showing(&content);
        let session = || "a".to_owned();
        let check = |page: &str| Action::OpenCheck {
            session: session(),
            page: page.into(),
        };
        let comment = |comment: &str| Action::OpenPullComment {
            session: session(),
            comment: comment.into(),
        };
        let open = |url: &str| vec![ToScreen::OpenUrl { url: url.into() }];
        let ci = "https://ci.example/1";
        assert_eq!(opened(&mut state, check(ci)), open(ci));
        assert_eq!(opened(&mut state, check("https://ci.example/2")), []);
        assert_eq!(opened(&mut state, check("")), []);
        let page = "https://github.com/o/r/pull/1#x";
        assert_eq!(opened(&mut state, comment("c")), open(page));
        assert_eq!(opened(&mut state, comment("d")), []);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn another_pull_request_does_not_show_the_old_one() {
        let (mut state, data) = showing(&plain());
        assert!(snapshot(&state).page.is_some());
        let live = state.lives.get_mut("a").unwrap();
        live.publish.pull.as_mut().unwrap().number = 13;
        let shown = snapshot(&state);
        assert!(shown.page.is_none() && shown.loading);
        assert_eq!(shown.number, Some(13));

        state.lives.get_mut("a").unwrap().publish.pull = None;
        let shown = snapshot(&state);
        assert!(shown.page.is_none() && !shown.loading);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn what_was_read_stays_with_the_trouble() {
        let (mut state, data) = showing(&plain());
        let pull = state.lives["a"].publish.pull_ref().unwrap();
        let failed = Looked {
            result: Err(Trouble::NoAnswer("no network".into())),
            is_limited: false,
        };
        state.pull_looked("a", &pull, failed);
        let shown = snapshot(&state);
        assert!(shown.page.is_some());
        assert_eq!(shown.trouble.unwrap().kind, TroubleKind::NoAnswer);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn it_is_sent_only_while_it_shows_and_when_it_changed() {
        let (mut state, data) = showing(&plain());
        let sent = |state: &mut State| {
            state.refresh();
            let all = take(state, AT);
            shows(state, AT);
            let snapshots = all.iter().filter_map(|what| match what {
                ToScreen::Show { snapshots, .. } => Some(snapshots),
                _ => None,
            });
            let pulls = |it: &&Snapshot| matches!(it, Snapshot::Pull { .. });
            snapshots.flatten().filter(pulls).count()
        };
        assert_eq!(sent(&mut state), 1);
        assert_eq!(sent(&mut state), 0);
        let mut merged = plain();
        merged["state"] = json!("MERGED");
        let pull = state.lives["a"].publish.pull_ref().unwrap();
        state.pull_looked("a", &pull, looked(&merged));
        state.screens.get_mut(AT).unwrap().panel = None;
        assert_eq!(sent(&mut state), 0);
        state.screens.get_mut(AT).unwrap().panel = Some(SidePanel::Pull);
        assert_eq!(sent(&mut state), 1);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_closed_panel_does_not_keep_another_session() {
        let (mut state, data) = showing(&plain());
        let sent = |state: &mut State| {
            state.refresh();
            let all = take(state, AT);
            shows(state, AT);
            let shows = all.into_iter().filter_map(|what| match what {
                ToScreen::Show { snapshots, .. } => Some(snapshots),
                _ => None,
            });
            let pulls = shows.flatten().filter_map(|it| match it {
                Snapshot::Pull { body } => Some(*body),
                _ => None,
            });
            pulls.collect::<Vec<_>>()
        };
        assert_eq!(sent(&mut state).len(), 1);
        state.screens.get_mut(AT).unwrap().panel = None;
        assert_eq!(sent(&mut state), []);

        state.screens.get_mut(AT).unwrap().selected = Some("b".into());
        let closed = sent(&mut state);
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].session.as_deref(), Some("b"));
        assert!(closed[0].page.is_none() && closed[0].number.is_none());
        assert_eq!(sent(&mut state), []);

        state.screens.get_mut(AT).unwrap().selected = Some("a".into());
        let closed = sent(&mut state);
        assert_eq!((closed.len(), closed[0].number), (1, Some(12)));
        assert!(closed[0].page.is_none() && closed[0].loading);

        state.screens.get_mut(AT).unwrap().panel = Some(SidePanel::Pull);
        let opened = sent(&mut state);
        assert!(opened.len() == 1 && opened[0].page.is_some());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn near_the_limit_another_session_says_that_github_is_left_alone() {
        let (mut state, data) = showing(&plain());
        let pull = state.lives["a"].publish.pull_ref().unwrap();
        let limited = Looked {
            is_limited: true,
            ..looked(&plain())
        };
        state.pull_looked("a", &pull, limited);
        assert!(snapshot(&state).page.is_some() && !snapshot(&state).rests);

        let known = &state.lives["a"].publish;
        let (of_a, local) = (known.pull.clone(), known.local.clone());
        let live = state.lives.get_mut("b").unwrap();
        (live.publish.pull, live.publish.local) = (of_a, local);
        state.screens.get_mut(AT).unwrap().selected = Some("b".into());
        let shown = snapshot(&state);
        assert!(shown.rests && !shown.loading && shown.page.is_none());
        let _ = std::fs::remove_dir_all(data);
    }
}
