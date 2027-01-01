// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user has GitHub change about a pull request. All of it begins with what they do on a
//! screen, and nothing is tried again by itself.

use std::time::Instant;

use redshift_core::pull::{Method, PullRef};
use redshift_core::workspace::Activity;
use redshift_os::on_main;
use redshift_protocol::contract::MergeMethod;
use redshift_protocol::message::Question;

use super::question::About;
use super::screen::ScreenId;
use super::{State, refresh_soon, with};
use crate::github::{gh, write};
use crate::pull::merge::{Deed, Desk, Ending, Left, Stage, Terms, Write, end_draft, merge};
use crate::pull::{Content, Looked, look};
use crate::snapshot;
use crate::watch::MOST_BYTES;

/// What the user is asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Deal {
    session: String,
    pull: PullRef,
    terms: Terms,
    /// Issues.
    closes: Vec<String>,
    /// The branch that GitHub deletes.
    deletes: Option<String>,
    /// The user agreed to something else before.
    is_again: bool,
}

pub(super) fn method_of(method: MergeMethod) -> Method {
    match method {
        MergeMethod::Merge => Method::Merge,
        MergeMethod::Squash => Method::Squash,
        MergeMethod::Rebase => Method::Rebase,
    }
}

impl State {
    /// The session's pull request, if it is the one with this number and nothing is being done to it.
    pub(super) fn pull_to_change(&self, session: &str, number: u32) -> Option<PullRef> {
        let pull = self.lives.get(session)?.publish.pull_ref()?;
        let is_free = !self.is_departing() && !self.pull_views.is_busy(&pull);
        (pull.number == number && is_free).then_some(pull)
    }

    pub(super) fn known_of(&self, session: &str, pull: &PullRef) -> Option<&Content> {
        let view = self.pull_views.get(session, pull)?;
        view.content.as_deref().filter(|_| !view.is_old)
    }

    pub(super) fn can_merge(&self, session: &str, number: u32, method: Method) -> bool {
        let pull = self.pull_to_change(session, number);
        let content = pull.and_then(|pull| self.known_of(session, &pull));
        content.is_some_and(|content| {
            let summary = &content.summary;
            summary.merging.can_merge() && summary.methods.allowed.contains(&method)
        })
    }

    pub(super) fn can_end_draft(&self, session: &str, number: u32) -> bool {
        let pull = self.pull_to_change(session, number);
        let content = pull.and_then(|pull| self.known_of(session, &pull));
        content.is_some_and(|content| content.summary.merging.can_end_draft())
    }

    fn desk(&self, session: &str) -> Option<Desk> {
        Some(Desk {
            folder: self.folder(session)?,
            known: self.known(session),
        })
    }

    pub(super) fn begin_write(
        &mut self,
        session: &str,
        pull: &PullRef,
        deed: Deed,
        stage: Stage,
    ) -> bool {
        let write = Write {
            pull: pull.clone(),
            deed,
            stage,
        };
        self.pull_views.begin_write(session, write)
    }

    /// Looks at the pull request again, and asks the user about what is there then.
    pub(super) fn begin_merge(
        &mut self,
        at: ScreenId,
        session: String,
        number: u32,
        method: Method,
    ) {
        if !self.can_merge(&session, number, method) {
            return;
        }
        let Some(pull) = self.pull_to_change(&session, number) else {
            return;
        };
        if !self.begin_write(&session, &pull, Deed::Merge, Stage::Looking) {
            return;
        }
        let desk = self.desk(&session);
        crate::work::spawn(move || {
            let left = desk.and_then(|desk| desk.left(&pull));
            let looked = look(&mut read, &pull);
            on_main(move || {
                with(|state| {
                    let found = (looked, left);
                    state.ask_to_merge(at, &session, &pull, method, found, false);
                });
                refresh_soon();
            });
        });
    }

    /// Asks the user if it can still be merged. Otherwise the panel says why not.
    fn ask_to_merge(
        &mut self,
        at: ScreenId,
        session: &str,
        pull: &PullRef,
        method: Method,
        (looked, left): (Looked, Option<Left>),
        is_again: bool,
    ) {
        let content = looked.result.as_ref().ok();
        let deal = content.and_then(|content| {
            let summary = &content.summary;
            Some(Deal {
                session: session.to_owned(),
                pull: pull.clone(),
                terms: Terms::of(content, method, left)?,
                closes: summary.closes.clone(),
                deletes: summary.deletes_head.then(|| summary.head.clone()),
                is_again,
            })
        });
        // Why GitHub did not answer shows anyway.
        let is_changed = content.is_some() && deal.is_none();
        self.pull_views
            .end_write(session, is_changed.then_some(Stage::Changed));
        self.pull_looked(session, pull, looked);
        if let Some(deal) = deal.filter(|deal| self.is_shown(deal)) {
            self.ask_user(at, About::Merge(Box::new(deal)));
        }
    }

    /// The session still goes by this pull request.
    fn is_shown(&self, deal: &Deal) -> bool {
        let pull = self.pull_to_change(&deal.session, deal.pull.number);
        pull.as_ref() == Some(&deal.pull)
    }

    pub(super) fn question_of_merge(&self, deal: &Deal) -> Option<Question> {
        if !self.is_shown(deal) {
            return None;
        }
        let is_working = snapshot::activity_of(&self.lives, &deal.session) != Activity::Idle;
        Some(Question::Confirm {
            title: tr!(
                "merge-title",
                number = deal.pull.number.to_string(),
                base = deal.terms.base.clone()
            ),
            message: message(deal, is_working),
            button: match deal.terms.method {
                Method::Merge => tr!("merge-confirm-merge"),
                Method::Squash => tr!("merge-confirm-squash"),
                Method::Rebase => tr!("merge-confirm-rebase"),
            },
        })
    }

    /// Whether the merge that the user agreed to begins.
    fn takes(&mut self, deal: &Deal) -> bool {
        self.is_shown(deal)
            && self.begin_write(&deal.session, &deal.pull, Deed::Merge, Stage::Writing)
    }

    fn merge_ended(&mut self, at: ScreenId, deal: &Deal, ending: Ending) {
        match ending {
            Ending::Changed(looked, left) => {
                let found = (*looked, left);
                let method = deal.terms.method;
                self.ask_to_merge(at, &deal.session, &deal.pull, method, found, true);
            }
            other => self.write_ended(&deal.session, &deal.pull, other),
        }
    }

    pub(super) fn begin_end_draft(&mut self, session: String, number: u32) {
        if !self.can_end_draft(&session, number) {
            return;
        }
        let Some(pull) = self.pull_to_change(&session, number) else {
            return;
        };
        if !self.begin_write(&session, &pull, Deed::EndDraft, Stage::Writing) {
            return;
        }
        crate::work::spawn(move || {
            let ending = end_draft(&mut read, &mut write, &pull);
            on_main(move || {
                with(|state| state.write_ended(&session, &pull, ending));
                refresh_soon();
            });
        });
    }

    fn write_ended(&mut self, session: &str, pull: &PullRef, ending: Ending) {
        let stage = match ending {
            Ending::Changed(looked, _) => {
                let is_changed = looked.result.is_ok();
                self.pull_views
                    .end_write(session, is_changed.then_some(Stage::Changed));
                return self.pull_looked(session, pull, *looked);
            }
            Ending::Done => Stage::Done,
            Ending::Failed(trouble) => Stage::Failed(trouble),
            Ending::Unclear => Stage::Unclear,
        };
        self.deed_ended(session, Some(stage));
        self.read_publish(session);
    }

    /// GitHub is asked what there is now, whatever came of it.
    pub(super) fn deed_ended(&mut self, session: &str, stage: Option<Stage>) {
        self.pull_views.end_write(session, stage);
        self.pull_views.look_anew(session, Instant::now());
        self.look_at_pulls();
    }
}

/// The user agreed.
pub(super) fn begin(at: ScreenId, deal: Deal) {
    if with(|state| state.takes(&deal)) != Some(true) {
        return;
    }
    let desk = with(|state| state.desk(&deal.session)).flatten();
    crate::work::spawn(move || {
        let left = || desk.and_then(|desk| desk.left(&deal.pull));
        let ending = merge(&mut read, &mut write, &deal.pull, &deal.terms, left);
        on_main(move || {
            with(|state| state.merge_ended(at, &deal, ending));
            refresh_soon();
        });
    });
}

fn read(args: &[&str]) -> Result<crate::github::Output, crate::github::Trouble> {
    gh(&std::env::temp_dir(), args, MOST_BYTES)
}

/// What happens, then a line for each thing that the user should know before.
fn message(deal: &Deal, is_working: bool) -> String {
    let terms = &deal.terms;
    let (count, base) = (terms.commit_count, terms.base.clone());
    let what = match terms.method {
        Method::Merge => tr!("merge-merge", count = count, base = base),
        Method::Squash => tr!("merge-squash", count = count, base = base),
        Method::Rebase => tr!("merge-rebase", count = count, base = base),
    };
    let has_none = !terms.has_checks && !terms.more_checks;
    let named = |names: &[String]| Some(names.join(", ")).filter(|names| !names.is_empty());
    let some = |count: usize| Some(count).filter(|count| *count > 0);
    let unresolved = some(terms.unresolved);
    let left = terms.left.as_ref();
    let unread = Some(terms.unread_failures).filter(|count| *count > 0);
    let lines = [
        has_none.then(|| tr!("merge-no-checks")),
        named(&terms.failed).map(|names| tr!("merge-failed", names = names)),
        unread.map(|count| tr!("pull-unread-failures", count = count)),
        named(&terms.held).map(|names| tr!("merge-held", names = names)),
        named(&terms.running).map(|names| tr!("merge-running", names = names)),
        terms.more_checks.then(|| tr!("merge-more-checks")),
        named(&terms.requested).map(|names| tr!("pull-changes-requested", names = names)),
        unresolved.map(|count| tr!("pull-unresolved", count = count)),
        terms.more_threads.then(|| tr!("merge-more-threads")),
        (left.and_then(|left| some(left.unpushed)))
            .map(|count| tr!("merge-unpushed", count = count)),
        (left.is_some_and(|left| left.has_uncommitted)).then(|| tr!("merge-uncommitted")),
        is_working.then(|| tr!("merge-working")),
        named(&deal.closes).map(|issues| tr!("merge-closes", issues = issues)),
        (deal.deletes.as_ref()).map(|branch| tr!("merge-deletes", branch = branch.clone())),
    ];
    let lines: Vec<_> = lines.into_iter().flatten().collect();
    let again = deal.is_again.then(|| tr!("merge-changed"));
    let parts = [
        again,
        Some(what),
        Some(lines.join("\n")).filter(|lines| !lines.is_empty()),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use redshift_protocol::contract::{Action, MergeStanding, PullPage, PullWork};
    use redshift_protocol::message::{Refusal, ToScreen};
    use serde_json::{Value, json};

    use super::super::pull::tests::{looked, showing, snapshot};
    use super::super::question::Questions;
    use super::super::testing::take;
    use super::*;
    use crate::github::Trouble;
    use crate::pull::tests::{check, list, plain, with_checks};

    const AT: ScreenId = ScreenId::WINDOW;

    /// GitHub was asked and did not answer.
    fn unheard() -> Looked {
        Looked {
            result: Err(Trouble::NoAnswer("offline".to_owned())),
            is_limited: false,
        }
    }

    struct App {
        state: State,
        data: PathBuf,
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    impl App {
        fn new(content: &Value) -> Self {
            let (mut state, data) = showing(content);
            // The app reads the way to GitHub by itself after a write.
            let folder = state.folder("a").unwrap();
            let publish = &mut state.lives.get_mut("a").unwrap().publish;
            let (pull, local) = (publish.pull.clone(), publish.local.clone());
            assert!(publish.begin(&folder));
            (publish.pull, publish.local) = (pull, local);
            Self { state, data }
        }

        fn pull(&self) -> PullRef {
            self.state.lives["a"].publish.pull_ref().unwrap()
        }

        fn page(&self) -> PullPage {
            snapshot(&self.state).page.unwrap()
        }

        fn refusal(&self, method: MergeMethod) -> Option<Refusal> {
            let action = Action::MergePull {
                session: "a".into(),
                number: 12,
                method,
            };
            self.state.refusal(AT, &action)
        }

        /// As if GitHub had been asked after the user chose to merge.
        fn look(&mut self, content: &Value, is_again: bool) {
            let found = (looked(content), None);
            let pull = self.pull();
            let method = Method::Squash;
            self.state
                .ask_to_merge(AT, "a", &pull, method, found, is_again);
        }

        fn asked(&mut self) -> Vec<String> {
            let all = take(&mut self.state, AT).into_iter();
            all.filter_map(|what| match what {
                ToScreen::Ask {
                    question: Question::Confirm { message, .. },
                    ..
                } => Some(message),
                _ => None,
            })
            .collect()
        }

        fn deal(&self, content: &Value) -> Deal {
            let content = looked(content).result.unwrap();
            Deal {
                session: "a".into(),
                pull: self.pull(),
                terms: Terms::of(&content, Method::Squash, None).unwrap(),
                closes: Vec::new(),
                deletes: None,
                is_again: false,
            }
        }
    }

    fn status(status: &str) -> Value {
        let mut content = plain();
        content["mergeStateStatus"] = json!(status);
        content
    }

    #[test]
    fn the_host_refuses_what_cannot_be_merged() {
        let app = App::new(&plain());
        assert_eq!(app.refusal(MergeMethod::Squash), None);
        assert!(app.page().merging.is_some());
        let mut all: Vec<Value> = ["BLOCKED", "BEHIND", "DIRTY", "UNKNOWN"].map(status).into();
        all.push(with_checks(plain(), &[check("test", "FAILURE", true)]));
        let mut no_permission = plain();
        no_permission["baseRepository"]["viewerPermission"] = json!("READ");
        all.push(no_permission);
        for content in all {
            let app = App::new(&content);
            assert_eq!(app.refusal(MergeMethod::Squash), Some(Refusal::Busy));
            assert_eq!(app.page().merging, None);
        }
        let mut content = plain();
        content["baseRepository"]["rebaseMergeAllowed"] = json!(false);
        let mut app = App::new(&content);
        assert_eq!(app.refusal(MergeMethod::Rebase), Some(Refusal::Busy));
        assert_eq!(app.refusal(MergeMethod::Squash), None);
        // The user saw another one.
        let live = app.state.lives.get_mut("a").unwrap();
        live.publish.pull.as_mut().unwrap().number = 13;
        assert_eq!(app.refusal(MergeMethod::Squash), Some(Refusal::Busy));
    }

    #[test]
    fn it_is_asked_every_time_and_says_what_matters() {
        let mut content = with_checks(plain(), &[check("lint", "FAILURE", false)]);
        content["opinions"]["nodes"] =
            json!([{"state": "CHANGES_REQUESTED", "author": {"login": "bob"}}]);
        content["resolutions"] = list(&[json!({"isResolved": false})]);
        content["baseRepository"]["deleteBranchOnMerge"] = json!(true);
        content["closingIssuesReferences"] =
            list(&[json!({"number": 7, "repository": {"nameWithOwner": "o/r"}})]);
        let mut app = App::new(&content);
        app.look(&content, false);
        let asked = app.asked();
        let [message] = &asked[..] else {
            panic!("{asked:?}");
        };
        for part in ["2", "main", "CI / lint", "bob", "#7", "work"] {
            assert!(message.contains(part), "{part}: {message}");
        }
        assert!(!app.state.pull_views.is_writing(), "only a question");

        app.state.screens.get_mut(AT).unwrap().questions = Questions::default();
        app.look(&content, false);
        assert_eq!(app.asked().len(), 1, "again");
    }

    #[test]
    fn what_changed_meanwhile_is_asked_about_again() {
        let mut app = App::new(&plain());
        let deal = app.deal(&plain());
        assert!(app.state.takes(&deal));
        assert_eq!(app.page().work, Some(PullWork::Merging));
        let now = with_checks(plain(), &[check("lint", "FAILURE", false)]);
        let ending = Ending::Changed(Box::new(looked(&now)), None);
        app.state.merge_ended(AT, &deal, ending);
        let asked = app.asked();
        assert!(
            asked.len() == 1 && asked[0].contains("CI / lint"),
            "{asked:?}"
        );
        assert!(!app.state.pull_views.is_writing());

        let mut app = App::new(&plain());
        assert!(app.state.takes(&deal));
        let ending = Ending::Changed(Box::new(looked(&status("BLOCKED"))), None);
        app.state.merge_ended(AT, &deal, ending);
        assert!(app.asked().is_empty(), "it cannot be merged any more");
        assert_eq!(app.page().work, Some(PullWork::Changed));
    }

    #[test]
    fn it_is_merged_once_and_waited_for() {
        let mut app = App::new(&plain());
        let deal = app.deal(&plain());
        assert!(!app.state.work().goes_on());
        assert!(app.state.takes(&deal));
        assert!(!app.state.takes(&deal), "the same answer twice");
        assert!(app.state.work().goes_on());
        assert_eq!(app.refusal(MergeMethod::Squash), Some(Refusal::Busy));
        app.state.merge_ended(AT, &deal, Ending::Done);
        assert!(!app.state.work().goes_on());
        let page = app.page();
        assert_eq!((page.work, page.merging), (Some(PullWork::Merged), None));
        assert_eq!(page.standing, MergeStanding::Checking, "until GitHub tells");
        let pull = app.pull();
        app.state.pull_looked("a", &pull, unheard());
        let page = app.page();
        assert_eq!((page.work, page.merging), (Some(PullWork::Merged), None));
        assert_eq!(page.standing, MergeStanding::Checking);
        assert!(snapshot(&app.state).trouble.is_some());
        assert_eq!(app.refusal(MergeMethod::Squash), Some(Refusal::Busy));
        let mut merged = plain();
        merged["state"] = json!("MERGED");
        app.state.pull_looked("a", &pull, looked(&merged));
        let page = app.page();
        assert_eq!((page.standing, page.work), (MergeStanding::Merged, None));
    }

    #[test]
    fn a_draft_that_was_ended_says_so_until_github_is_heard() {
        let mut draft = plain();
        draft["isDraft"] = json!(true);
        let mut app = App::new(&draft);
        let pull = app.pull();
        assert!(app.page().can_end_draft);
        assert!(
            app.state
                .begin_write("a", &pull, Deed::EndDraft, Stage::Writing)
        );
        app.state.write_ended("a", &pull, Ending::Done);
        app.state.pull_looked("a", &pull, unheard());
        let page = app.page();
        assert_eq!(page.work, Some(PullWork::DraftEnded));
        assert!(!page.can_end_draft && page.merging.is_none());
        app.state.pull_looked("a", &pull, looked(&plain()));
        let page = app.page();
        assert!(page.work.is_none() && page.merging.is_some());
    }

    #[test]
    fn without_a_clear_result_github_is_only_asked() {
        let mut app = App::new(&plain());
        let deal = app.deal(&plain());
        assert!(app.state.takes(&deal));
        app.state.merge_ended(AT, &deal, Ending::Unclear);
        assert_eq!(app.page().work, Some(PullWork::Unclear));
        assert!(!app.state.pull_views.is_writing() && app.asked().is_empty());
        let pull = app.pull();
        app.state.pull_looked("a", &pull, looked(&plain()));
        assert_eq!(
            app.page().work,
            Some(PullWork::Unclear),
            "it may still come"
        );
        let mut merged = plain();
        merged["state"] = json!("MERGED");
        app.state.pull_looked("a", &pull, looked(&merged));
        assert_eq!(app.page().work, None);

        let mut app = App::new(&plain());
        assert!(app.state.takes(&deal));
        let trouble = Trouble::NoAnswer("GraphQL: No (mergePullRequest)".into());
        app.state.merge_ended(AT, &deal, Ending::Failed(trouble));
        assert!(matches!(app.page().work, Some(PullWork::NotMerged { .. })));
    }

    #[test]
    fn another_pull_request_ends_the_question() {
        let mut app = App::new(&plain());
        let deal = app.deal(&plain());
        assert!(app.state.question_of_merge(&deal).is_some());
        let live = app.state.lives.get_mut("a").unwrap();
        live.publish.pull.as_mut().unwrap().number = 13;
        assert!(app.state.question_of_merge(&deal).is_none());
        assert!(!app.state.takes(&deal));
    }

    #[test]
    fn only_a_draft_can_be_ended() {
        let mut draft = status("BLOCKED");
        draft["isDraft"] = json!(true);
        for (content, can) in [(draft, true), (plain(), false)] {
            let app = App::new(&content);
            let action = Action::EndDraft {
                session: "a".into(),
                number: 12,
            };
            assert_eq!(app.state.refusal(AT, &action).is_none(), can);
            assert_eq!(app.page().can_end_draft, can);
        }
    }

    /// Whether the source has a way to what writes, by a `use` or by the whole path.
    fn takes_what_writes(source: &str) -> bool {
        source.split("github::").skip(1).any(|rest| {
            let names = match rest.strip_prefix('{') {
                Some(list) => list.split('}').next().unwrap_or_default(),
                None => rest
                    .split([' ', ';', '(', ')', ','])
                    .next()
                    .unwrap_or_default(),
            };
            let mut names = names.split(',').map(str::trim);
            names.any(|name| name.starts_with("write") || name == "*")
        })
    }

    #[test]
    fn what_is_only_told_something_does_not_write() {
        for (source, writes) in [
            ("use crate::github::{Trouble, gh_told};", false),
            ("use crate::github::gh_told;", false),
            (
                "use crate::github::{\n    Trouble, gh, gh_told,\n    write_from,\n};",
                true,
            ),
            ("use crate::github::write;", true),
            ("crate::github::write_from(args, input)", true),
            ("use crate::github::{gh, write as say};", true),
            ("use crate::github::*;", true),
        ] {
            assert_eq!(takes_what_writes(source), writes, "{source}");
        }
    }

    #[test]
    fn nothing_but_the_user_writes_to_github() {
        let mut app = App::new(&plain());
        let watch = app.state.lives["a"].publish.watch().unwrap();
        let entry = app.state.workspace.session_mut("a").unwrap();
        entry.begin_watch(watch);
        let pull = app.pull();
        for _ in 0..3 {
            app.state.pull_looked("a", &pull, looked(&plain()));
            app.state.refresh();
        }
        assert!(app.asked().is_empty() && !app.state.pull_views.is_busy(&pull));

        // Schedules, bots, the watch and the agents have no way to what writes.
        let mut found = Vec::new();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut folders = vec![source];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    let uses = takes_what_writes(&text) || text.contains("mutation(");
                    let begins = [
                        ".begin_merge(",
                        ".begin_end_draft(",
                        ".begin_post(",
                        ".begin_settling(",
                        ".begin_rerun(",
                        "merge::begin(",
                        "reply::answered(",
                    ];
                    let begins = begins.iter().any(|call| text.contains(call));
                    if uses || begins {
                        let name = path.file_name().unwrap().to_string_lossy();
                        let folder = path.parent().unwrap().file_name().unwrap();
                        found.push(format!("{}/{name}", folder.to_string_lossy()));
                    }
                }
            }
        }
        found.sort();
        let expected = [
            "controller/merge.rs",
            "controller/question.rs",
            "controller/reply.rs",
            "controller/rerun.rs",
            // What it asks goes to GitHub through `controller/reply.rs`.
            "pull/reply.rs",
            "src/controller.rs",
        ];
        assert_eq!(found, expected);
    }
}
