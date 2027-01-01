// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user says on GitHub about a pull request, and resolving its threads. They see what they
//! say once more before it is sent, and nothing is sent again by itself.

use redshift_core::pull::{PullRef, ReplyTo};
use redshift_core::said::Letter;
use redshift_core::text::visible;
use redshift_os::on_main;
use redshift_protocol::contract::PostTo;
use redshift_protocol::message::{Choice, Question, Refusal};

use super::question::About;
use super::screen::ScreenId;
use super::{State, refresh_soon, with};
use crate::github::{gh, write_from};
use crate::pull::merge::{Deed, Stage};
use crate::pull::reply::{self, Obstacle, Posted, cannot_post, cannot_settle};
use crate::watch::MOST_BYTES;

/// The choice that sends it.
const SENDS: usize = 0;

/// What the user is asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Post {
    session: String,
    pull: PullRef,
    letter: Letter,
}

pub(super) fn place_of(to: PostTo) -> ReplyTo {
    match to {
        PostTo::Pull => ReplyTo::Pull,
        PostTo::Talk { id } => ReplyTo::Thread(id),
    }
}

fn refusal_of(obstacle: Obstacle) -> Refusal {
    match obstacle {
        Obstacle::Gone => Refusal::Gone,
        Obstacle::Ended | Obstacle::Locked | Obstacle::NoPermission => Refusal::Busy,
    }
}

impl State {
    /// Why the user cannot say `text` there now.
    pub(super) fn without_post(
        &self,
        session: &str,
        number: u32,
        to: &ReplyTo,
        text: &str,
    ) -> Option<Refusal> {
        let pull = self.pull_to_change(session, number);
        let Some(content) = pull.and_then(|pull| self.known_of(session, &pull)) else {
            return Some(Refusal::Busy);
        };
        let is_blank = text.trim().is_empty().then_some(Refusal::Busy);
        cannot_post(content, to).map(refusal_of).or(is_blank)
    }

    pub(super) fn without_settling(
        &self,
        session: &str,
        number: u32,
        thread: &str,
        resolved: bool,
    ) -> Option<Refusal> {
        let pull = self.pull_to_change(session, number);
        let Some(content) = pull.and_then(|pull| self.known_of(session, &pull)) else {
            return Some(Refusal::Busy);
        };
        cannot_settle(content, thread, resolved).map(refusal_of)
    }

    /// Shows the user what would be sent, as it is.
    pub(super) fn begin_post(
        &mut self,
        at: ScreenId,
        session: String,
        number: u32,
        to: ReplyTo,
        text: String,
    ) {
        if self.without_post(&session, number, &to, &text).is_some() {
            return;
        }
        let Some(pull) = self.pull_to_change(&session, number) else {
            return;
        };
        let Some(content) = self.known_of(&session, &pull) else {
            return;
        };
        let letter = reply::letter(content, to, text);
        // It may be there from the last time.
        let before = (self.pull_views.write(&session, &pull)).and_then(|write| match &write.deed {
            Deed::Post(before) if write.stage == Stage::Unclear => Some(before),
            _ => None,
        });
        let letter = match before {
            Some(before) if letter.is_again(before) => before.clone(),
            _ => letter,
        };
        let about = About::Post(Box::new(Post {
            session,
            pull,
            letter,
        }));
        let screen = self.screens.get_mut(at);
        if screen.is_some_and(|screen| !screen.questions.has(&about)) {
            self.ask_user(at, about);
        }
    }

    pub(super) fn question_of_post(&self, post: &Post) -> Option<Question> {
        let Letter { to, text, .. } = &post.letter;
        let number = post.pull.number;
        if self.pull_to_change(&post.session, number).as_ref() != Some(&post.pull)
            || (self.without_post(&post.session, number, to, text)).is_some()
        {
            return None;
        }
        let content = self.known_of(&post.session, &post.pull)?;
        let (title, button) = match to {
            ReplyTo::Pull => (
                tr!("pull-post-comment-title", number = number.to_string()),
                tr!("pull-post-comment"),
            ),
            ReplyTo::Thread(id) => (
                tr!(
                    "pull-post-reply-title",
                    place = reply::thread(content, id)?.place()
                ),
                tr!("pull-post-reply"),
            ),
        };
        Some(Question::Choose {
            title,
            message: tr!("pull-post-public"),
            output: visible(text).into_owned(),
            choices: vec![
                Choice::Safe { label: button },
                Choice::Cancel {
                    label: tr!("dialog-cancel"),
                },
            ],
        })
    }

    /// Whether what the user agreed to begins.
    fn begins(&mut self, post: &Post) -> bool {
        let Post {
            session,
            pull,
            letter,
        } = post;
        let begins = self.question_of_post(post).is_some()
            && self.begin_write(session, pull, Deed::Post(letter.clone()), Stage::Writing);
        if begins {
            self.workspace.said.begin(pull, letter);
            self.save_workspace();
        }
        begins
    }

    fn post_ended(&mut self, post: &Post, posted: Posted) {
        let Post {
            session,
            pull,
            letter,
        } = post;
        let said = &mut self.workspace.said;
        if let Some(comment) = &posted.comment {
            said.arrived(pull, letter, comment);
        } else if posted.is_failure() {
            said.failed(pull, letter);
        }
        if posted.is_written() {
            self.end_replies(pull, std::slice::from_ref(letter));
        }
        self.deed_ended(session, posted.stage);
        self.save_workspace();
    }

    pub(super) fn begin_settling(
        &mut self,
        session: String,
        number: u32,
        thread: String,
        resolved: bool,
    ) {
        let Some(pull) = self.take_settling(&session, number, &thread, resolved) else {
            return;
        };
        crate::work::spawn(move || {
            let stage = reply::settle(&mut read, &mut write_from, &pull, &thread, resolved);
            on_main(move || {
                with(|state| state.deed_ended(&session, stage));
                refresh_soon();
            });
        });
    }

    fn take_settling(
        &mut self,
        session: &str,
        number: u32,
        thread: &str,
        resolved: bool,
    ) -> Option<PullRef> {
        if (self.without_settling(session, number, thread, resolved)).is_some() {
            return None;
        }
        let pull = self.pull_to_change(session, number)?;
        let deed = Deed::Settle {
            thread: thread.to_owned(),
            resolved,
        };
        let begins = self.begin_write(session, &pull, deed, Stage::Writing);
        begins.then_some(pull)
    }
}

/// The user answered what [`State::question_of_post`] asks.
pub(super) fn answered(post: Post, chosen: usize) {
    if chosen != SENDS || with(|state| state.begins(&post)) != Some(true) {
        return;
    }
    crate::work::spawn(move || {
        let posted = reply::post(&mut read, &mut write_from, &post.pull, &post.letter);
        on_main(move || {
            with(|state| state.post_ended(&post, posted));
            refresh_soon();
        });
    });
}

fn read(args: &[&str]) -> Result<crate::github::Output, crate::github::Trouble> {
    gh(&std::env::temp_dir(), args, MOST_BYTES)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_core::watch::{Remark, Seen};
    use redshift_protocol::contract::{
        Action, PostObstacle, PostState, PullPage, PullPosting, TroubleKind, Writing,
    };
    use redshift_protocol::message::{Revision, ToScreen};
    use serde_json::{Value, json};

    use super::super::pull::tests::{looked, showing, snapshot};
    use super::super::question::Questions;
    use super::super::testing::take;
    use super::super::watch::tests::look_with;
    use super::*;
    use crate::github::Trouble;
    use crate::pull::tests::{comment, list, person, plain, thread};
    use crate::watch::own_comments;

    const AT: ScreenId = ScreenId::WINDOW;
    const TEXT: &str = "Yes\u{202E}\n\n> really";

    struct App {
        state: State,
        data: PathBuf,
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    /// With the thread "t".
    fn content() -> Value {
        let mut content = plain();
        content["reviewThreads"] = list(&[thread("t", &[comment("1", &person("bob"), "Why?")])]);
        content
    }

    fn in_thread() -> PostTo {
        PostTo::Talk { id: "t".into() }
    }

    impl App {
        fn new(content: &Value) -> Self {
            let (state, data) = showing(content);
            Self { state, data }
        }

        fn page(&self) -> PullPage {
            snapshot(&self.state).page.unwrap()
        }

        fn refusal(&self, to: PostTo, text: &str) -> Option<Refusal> {
            let action = Action::PostToPull {
                session: "a".into(),
                number: 12,
                to,
                text: text.into(),
            };
            self.state.refusal(AT, &action)
        }

        fn settling(&self, resolved: bool) -> Option<Refusal> {
            let action = Action::SettleTalk {
                session: "a".into(),
                number: 12,
                talk: "t".into(),
                resolved,
            };
            self.state.refusal(AT, &action)
        }

        fn say(&mut self, to: PostTo) -> Vec<Question> {
            let to = place_of(to);
            self.state.begin_post(AT, "a".into(), 12, to, TEXT.into());
            let all = take(&mut self.state, AT).into_iter();
            all.filter_map(|what| match what {
                ToScreen::Ask { question, .. } => Some(question),
                _ => None,
            })
            .collect()
        }

        /// What the user was asked about last.
        fn post(&mut self, to: PostTo) -> Post {
            let content = looked(&content()).result.unwrap();
            Post {
                session: "a".into(),
                pull: self.state.lives["a"].publish.pull_ref().unwrap(),
                letter: reply::letter(&content, place_of(to), TEXT.into()),
            }
        }

        fn close_question(&mut self) {
            self.state.screens.get_mut(AT).unwrap().questions = Questions::default();
        }

        fn look(&mut self, content: &Value) {
            let pull = self.state.lives["a"].publish.pull_ref().unwrap();
            self.state.pull_looked("a", &pull, looked(content));
        }
    }

    #[test]
    fn the_user_sees_every_time_what_is_sent() {
        let mut app = App::new(&content());
        for to in [in_thread(), PostTo::Pull] {
            for _ in 0..2 {
                let asked = app.say(to.clone());
                let [
                    Question::Choose {
                        title,
                        output,
                        choices,
                        ..
                    },
                ] = &asked[..]
                else {
                    panic!("{asked:?}");
                };
                let place = if to == PostTo::Pull { "#12" } else { "a.rs:3" };
                assert!(title.contains(place));
                assert_eq!(output, "Yes⟨U+202E⟩\n\n> really");
                assert!(matches!(choices[SENDS], Choice::Safe { .. }));
                assert!(matches!(choices[1], Choice::Cancel { .. }));
                assert_eq!(app.say(to.clone()), [], "it was pressed twice");
                assert!(!app.state.pull_views.is_writing(), "only a question");
                app.close_question();
            }
        }
        assert_eq!(app.post(in_thread()).letter.text, TEXT, "sent as it is");
    }

    #[test]
    fn it_is_sent_once_and_waited_for() {
        let mut app = App::new(&content());
        let post = app.post(in_thread());
        assert!(!app.state.work().goes_on());
        assert!(app.state.begins(&post));
        assert!(!app.state.begins(&post), "the same answer twice");
        assert!(app.state.work().goes_on(), "quitting waits");
        let page = app.page();
        let posting = PullPosting {
            to: in_thread(),
            state: PostState::Posting,
        };
        assert_eq!((page.posting, page.work), (Some(posting), None));
        assert!(page.is_busy);
        assert_eq!(app.refusal(PostTo::Pull, TEXT), Some(Refusal::Busy));
        assert_eq!(app.settling(true), Some(Refusal::Busy));
        assert_eq!(app.say(PostTo::Pull), []);
        app.state.deed_ended("a", None);
        assert!(!app.state.work().goes_on());
        let page = app.page();
        assert!(page.posting.is_none() && page.is_busy, "until GitHub tells");
        assert_eq!(app.refusal(PostTo::Pull, TEXT), Some(Refusal::Busy));
        app.look(&content());
        assert!(!app.page().is_busy);
        assert_eq!(app.refusal(PostTo::Pull, TEXT), None);
    }

    #[test]
    fn without_a_clear_result_the_user_decides() {
        let mut app = App::new(&content());
        let post = app.post(in_thread());
        assert!(app.state.begins(&post));
        app.state.deed_ended("a", Some(Stage::Unclear));
        let state = |app: &App| app.page().posting.map(|posting| posting.state);
        assert_eq!(state(&app), Some(PostState::Unclear));
        assert!(!app.state.pull_views.is_writing());
        app.look(&content());
        assert_eq!(state(&app), Some(PostState::Unclear), "it may still come");

        let mut now = content();
        let mut own = comment("2", &person("alice"), TEXT);
        own["viewerDidAuthor"] = json!(true);
        now["reviewThreads"] = list(&[thread("t", &[comment("1", &person("bob"), "Why?"), own])]);
        // Sending it again takes the comments that there were before, so a late one is found.
        app.say(in_thread());
        let questions = &app.state.screens.get_mut(AT).unwrap().questions;
        assert!(questions.has(&About::Post(Box::new(post.clone()))));
        app.look(&now);
        assert_eq!(state(&app), None, "it is there");

        for (stage, expected) in [
            (
                Stage::Refused(Obstacle::Gone),
                PostState::Refused {
                    why: PostObstacle::Gone,
                },
            ),
            (Stage::InReview, PostState::InReview),
        ] {
            let mut app = App::new(&content());
            assert!(app.state.begins(&post));
            app.state.deed_ended("a", Some(stage));
            assert_eq!(state(&app), Some(expected));
        }
        let mut app = App::new(&content());
        assert!(app.state.begins(&post));
        let trouble = Trouble::NoAnswer("Body is too long".into());
        app.state.deed_ended("a", Some(Stage::Failed(trouble)));
        let Some(PostState::NotPosted { trouble }) = state(&app) else {
            panic!("{:?}", state(&app));
        };
        assert_eq!(trouble.kind, TroubleKind::NoAnswer);
    }

    /// A change, and what is in the way then.
    type Case = (fn(&mut Value), PostObstacle);

    #[test]
    fn what_cannot_be_said_is_refused_and_the_screen_knows_why() {
        let app = App::new(&content());
        assert_eq!(app.refusal(in_thread(), TEXT), None);
        assert_eq!(app.refusal(in_thread(), " \n"), Some(Refusal::Busy));
        let other = PostTo::Talk { id: "u".into() };
        assert_eq!(app.refusal(other, TEXT), Some(Refusal::Gone));

        let changes: [Case; 3] = [
            (|it| it["state"] = json!("MERGED"), PostObstacle::Ended),
            (
                |it| {
                    it["reviewThreads"]["nodes"][0]["viewerCanReply"] = json!(false);
                    it["reviewThreads"]["nodes"][0]["viewerCanResolve"] = json!(false);
                },
                PostObstacle::NoPermission,
            ),
            (
                |it| {
                    it["locked"] = json!(true);
                    it["baseRepository"]["viewerPermission"] = json!("READ");
                    it["reviewThreads"]["nodes"][0]["viewerCanReply"] = json!(false);
                    it["reviewThreads"]["nodes"][0]["viewerCanResolve"] = json!(false);
                },
                PostObstacle::Locked,
            ),
        ];
        for (change, why) in changes {
            let mut now = content();
            change(&mut now);
            let app = App::new(&now);
            assert_eq!(app.refusal(in_thread(), TEXT), Some(Refusal::Busy));
            assert_eq!(app.settling(true), Some(Refusal::Busy));
            let page = app.page();
            let thread = page.talks[0].thread.as_ref().unwrap();
            assert_eq!(thread.cannot_reply, Some(why));
            assert!(thread.cannot_settle.is_some());
            let on_the_whole = Some(why).filter(|why| *why != PostObstacle::NoPermission);
            assert_eq!(page.cannot_comment, on_the_whole);
        }
    }

    #[test]
    fn another_pull_request_ends_the_question() {
        let mut app = App::new(&content());
        let post = app.post(in_thread());
        assert!(app.state.question_of_post(&post).is_some());
        let live = app.state.lives.get_mut("a").unwrap();
        live.publish.pull.as_mut().unwrap().number = 13;
        assert_eq!(app.state.question_of_post(&post), None);
        assert!(!app.state.begins(&post));
    }

    #[test]
    fn a_thread_is_resolved_without_a_question() {
        let mut app = App::new(&content());
        assert_eq!(app.settling(true), None);
        assert!(app.state.take_settling("a", 12, "t", true).is_some());
        assert_eq!(app.state.take_settling("a", 12, "t", true), None, "once");
        let posting = app.page().posting.unwrap();
        assert_eq!(
            (posting.to, posting.state),
            (in_thread(), PostState::Resolving)
        );
        assert!(app.state.work().goes_on());
        app.state.deed_ended("a", Some(Stage::Unclear));
        let mut now = content();
        now["reviewThreads"]["nodes"][0]["isResolved"] = json!(true);
        app.look(&now);
        let page = app.page();
        assert!(page.posting.is_none() && page.talks[0].thread.as_ref().unwrap().resolved);
        assert!(app.state.take_settling("a", 12, "t", false).is_some());
        assert_eq!(app.page().posting.unwrap().state, PostState::Reopening);
    }

    /// A comment of the user, who can write to the repository, as the watch reads it.
    fn remark(id: &str, text: &str) -> Remark {
        Remark {
            id: id.into(),
            written: "t1".into(),
            author: "alice".into(),
            place: None,
            url: String::new(),
            text: text.into(),
            trusted: true,
        }
    }

    impl App {
        fn watched() -> Self {
            let mut app = Self::new(&content());
            let watch = app.state.lives["a"].publish.watch().unwrap();
            app.state
                .workspace
                .session_mut("a")
                .unwrap()
                .begin_watch(watch);
            app
        }

        /// The watch finds these comments of the user in the thread "t". Returns whether the agent
        /// works on them.
        fn watch_finds(&mut self, comments: &[(&str, &str)]) -> bool {
            let own = comments.iter().map(|(id, text)| {
                let mut own = comment(id, &person("alice"), text);
                own["id"] = json!(id);
                own["viewerDidAuthor"] = json!(true);
                own
            });
            let mut now = content();
            now["reviewThreads"] = list(&[thread("t", &own.collect::<Vec<_>>())]);
            let seen = Seen {
                head: "c1".into(),
                remarks: comments.iter().map(|(id, text)| remark(id, text)).collect(),
                ..Seen::default()
            };
            look_with(&mut self.state, seen, own_comments(&now));
            self.state.lives["a"].works_for_watch()
        }
    }

    fn posted(comment: Option<&str>, stage: Option<Stage>) -> Posted {
        Posted {
            comment: comment.map(str::to_owned),
            stage,
        }
    }

    #[test]
    fn what_was_said_from_here_is_no_work_for_the_agent() {
        for (stage, says) in [(None, "in public"), (Some(Stage::InReview), "in a review")] {
            let mut app = App::watched();
            let post = app.post(in_thread());
            assert!(app.state.begins(&post));
            app.state.post_ended(&post, posted(Some("2"), stage));
            assert!(!app.watch_finds(&[("2", TEXT)]), "{says}");
            // Also once it was edited, and after the app was started again.
            assert!(!app.watch_finds(&[("2", "Fix it")]), "{says}");
            let saved = app.state.store.load_workspace().unwrap().unwrap();
            app.state.workspace = saved;
            assert!(!app.watch_finds(&[("2", TEXT)]), "{says}");
            assert!(app.watch_finds(&[("2", TEXT), ("3", TEXT)]), "on GitHub");
        }
    }

    #[test]
    fn the_watch_may_read_it_before_its_id_is_known() {
        let mut app = App::watched();
        let post = app.post(in_thread());
        assert!(app.state.begins(&post));
        // GitHub may show it in another way than it was sent.
        assert!(!app.watch_finds(&[("2", "Yes")]), "it is on its way");
        app.state.post_ended(&post, posted(Some("2"), None));
        assert!(!app.watch_finds(&[("2", "Yes")]));
        assert!(app.watch_finds(&[("3", "Yes")]), "nothing is on its way");
    }

    #[test]
    fn without_a_clear_result_it_is_known_by_its_text() {
        let unclear = || {
            let mut app = App::watched();
            let post = app.post(in_thread());
            assert!(app.state.begins(&post));
            app.state
                .post_ended(&post, posted(None, Some(Stage::Unclear)));
            // The app was started again, so the panel knows nothing of it.
            app.state.pull_views.forget("a");
            app.state.pull_views.saw("a");
            app.state.workspace = app.state.store.load_workspace().unwrap().unwrap();
            app
        };
        let mut app = unclear();
        assert!(!app.watch_finds(&[("2", TEXT)]));
        assert!(
            !app.watch_finds(&[("2", "Fix it")]),
            "by its ID from now on"
        );
        assert!(app.watch_finds(&[("2", TEXT), ("3", TEXT)]), "only one");
        assert!(unclear().watch_finds(&[("2", "Fix it")]), "another text");

        // Nothing was written, so the same text is from GitHub itself.
        let mut app = App::watched();
        let post = app.post(in_thread());
        assert!(app.state.begins(&post));
        let failed = Stage::Failed(Trouble::SignedOut);
        app.state.post_ended(&post, failed.into());
        assert!(app.watch_finds(&[("2", TEXT)]));
    }

    #[test]
    fn what_the_panel_finds_is_known_to_the_watch() {
        let mut app = App::watched();
        let post = app.post(in_thread());
        assert!(app.state.begins(&post));
        app.state
            .post_ended(&post, posted(None, Some(Stage::Unclear)));
        let mut own = comment("2", &person("alice"), TEXT);
        own["viewerDidAuthor"] = json!(true);
        let id = own["id"].as_str().unwrap().to_owned();
        let mut now = content();
        now["reviewThreads"] = list(&[thread("t", &[own])]);
        app.look(&now);
        assert!(app.state.workspace.said.has(&post.pull, &id));
        assert!(!app.watch_finds(&[(&id, "Fix it")]));
    }

    #[test]
    fn it_is_forgotten_with_the_last_session_of_the_pull_request() {
        let mut app = App::watched();
        let post = app.post(in_thread());
        assert!(app.state.begins(&post));
        app.state.post_ended(&post, posted(Some("2"), None));
        let watch = app.state.lives["a"].publish.watch().unwrap();
        let other = app.state.workspace.session_mut("b").unwrap();
        other.begin_watch(watch);
        app.state.lives.remove("a");
        app.state
            .workspace
            .sessions
            .retain(|session| session.id != "a");
        app.state.save_workspace();
        assert!(app.state.workspace.said.has(&post.pull, "2"), "it has one");
        app.state.workspace.session_mut("b").unwrap().end_watch();
        app.state.save_workspace();
        assert!(app.state.workspace.said.is_empty());
    }

    /// What the user wrote for the thread "t" and has not sent.
    fn draft(state: &State, session: &str) -> Option<String> {
        let replies = &state.drafts.get(session)?.replies;
        Some(replies.first()?.text.value().clone())
    }

    fn write_draft(app: &mut App, session: &str) {
        let writing = Writing::Reply {
            pull: app.page().key,
            to: in_thread(),
            text: TEXT.into(),
        };
        let revision = Revision::new(Vec::new());
        app.state.write(AT, session, writing, &revision);
    }

    #[test]
    fn what_is_written_goes_only_once_github_has_it() {
        let text = || Some(TEXT.to_owned());
        for (stage, is_there) in [
            (None, true),
            (Some(Stage::InReview), true),
            (Some(Stage::Unclear), false),
            (Some(Stage::Refused(Obstacle::Gone)), false),
            (Some(Stage::Failed(Trouble::SignedOut)), false),
        ] {
            let mut app = App::new(&content());
            write_draft(&mut app, "a");
            let post = app.post(in_thread());
            assert!(app.state.begins(&post));
            assert_eq!(draft(&app.state, "a"), text(), "it is on its way");
            let comment = is_there.then_some("2");
            app.state.post_ended(&post, posted(comment, stage.clone()));
            let left = if is_there {
                Some(String::new())
            } else {
                text()
            };
            assert_eq!(draft(&app.state, "a"), left, "{stage:?}");
            let saved = app
                .state
                .store
                .load_drafts("a")
                .unwrap()
                .unwrap_or_default();
            let saved = saved.replies.first().map(|it| it.text.value().clone());
            if is_there {
                assert_eq!(saved.unwrap_or_default(), "", "nor after a crash");
            }
        }

        // It arrived late, and the watch of another session sees it first.
        let mut app = App::watched();
        for session in ["a", "b"] {
            write_draft(&mut app, session);
        }
        let post = app.post(in_thread());
        assert!(app.state.begins(&post));
        app.state
            .post_ended(&post, posted(None, Some(Stage::Unclear)));
        assert!(!app.watch_finds(&[("2", TEXT)]));
        for session in ["a", "b"] {
            assert_eq!(draft(&app.state, session).as_deref(), Some(""));
        }
    }

    #[test]
    fn a_screen_gets_what_was_written_before() {
        let mut app = App::new(&content());
        write_draft(&mut app, "a");
        let screen = app.state.screens.get_mut(AT).unwrap();
        screen.copies.doubt();
        take(&mut app.state, AT);
        app.state.refresh_drafts(AT);
        let key = app.page().key;
        let has = take(&mut app.state, AT).into_iter().any(|what| {
            matches!(what, ToScreen::Draft {
                writing: Writing::Reply { pull, to, text }, ..
            } if (&*pull, &to, &*text) == (&*key, &in_thread(), TEXT))
        });
        assert!(has);
    }
}
