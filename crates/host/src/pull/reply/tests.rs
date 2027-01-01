// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use super::*;
use crate::github::tests::output;
use crate::pull::tests::{comment, list, person, plain, pull_ref, read as content, thread};

const TEXT: &str = "Yes, \"$HOME\" `id`\n\n<!-- note -->\n-- fixed";
const LOST: &str = "Post \"https://api.github.com/graphql\": EOF";

/// With the thread "t", in which bob asks something.
fn pull() -> Value {
    let mut pull = plain();
    pull["reviewThreads"] = list(&[thread("t", &[comment("1", &person("bob"), "Why?")])]);
    pull
}

/// The same with what the user said there.
fn with_own(id: &str, text: &str, to: &ReplyTo) -> Value {
    let mut pull = pull();
    let mut own = comment(id, &person("alice"), text);
    own["viewerDidAuthor"] = json!(true);
    match to {
        ReplyTo::Pull => pull["comments"] = list(&[own]),
        ReplyTo::Thread(_) => {
            let first = comment("1", &person("bob"), "Why?");
            pull["reviewThreads"] = list(&[thread("t", &[first, own])]);
        }
    }
    pull
}

fn in_thread() -> ReplyTo {
    ReplyTo::Thread("t".to_owned())
}

fn letter(to: ReplyTo) -> Letter {
    super::letter(&content(&pull()), to, TEXT.to_owned())
}

/// A `gh` that tells these pull requests one after another, and is written to.
#[derive(Default)]
struct Gh {
    told: Vec<Value>,
    looks: usize,
    sent: Vec<(String, Value)>,
    /// What the last letter became.
    comment: Option<String>,
}

impl Gh {
    fn new(told: impl Into<Vec<Value>>) -> Self {
        Self {
            told: told.into(),
            ..Self::default()
        }
    }

    fn run<T>(
        &mut self,
        written: impl Fn() -> Result<Output, Trouble>,
        work: impl FnOnce(Ask<'_>, Send<'_>) -> T,
    ) -> T {
        let Self {
            told, looks, sent, ..
        } = self;
        work(
            &mut |args| {
                assert!(!args.iter().any(|arg| arg.contains("mutation")));
                let pull = told.get(*looks).unwrap_or(&Value::Null);
                *looks += 1;
                let answer = json!({"data": {"rateLimit": {"remaining": 4000},
                    "repository": {"pullRequest": pull}}});
                Ok(output(0, &answer.to_string(), ""))
            },
            &mut |args, input| {
                sent.push((args.join(" "), serde_json::from_str(input).unwrap()));
                written()
            },
        )
    }

    fn post(
        &mut self,
        letter: &Letter,
        written: impl Fn() -> Result<Output, Trouble>,
    ) -> Option<Stage> {
        let posted = self.run(written, |read, send| post(read, send, &pull_ref(1), letter));
        self.comment = posted.comment;
        posted.stage
    }

    fn settle(
        &mut self,
        resolved: bool,
        written: impl Fn() -> Result<Output, Trouble>,
    ) -> Option<Stage> {
        self.run(written, |read, send| {
            settle(read, send, &pull_ref(1), "t", resolved)
        })
    }
}

#[expect(clippy::unnecessary_wraps, reason = "gh can fail")]
fn done(state: &str) -> Result<Output, Trouble> {
    let answer = json!({"data": {"done": {"comment": {"id": "9", "state": state}}}});
    Ok(output(0, &answer.to_string(), ""))
}

#[expect(clippy::unnecessary_wraps, reason = "gh can fail")]
fn failed(kind: &str, message: &str) -> Result<Output, Trouble> {
    let answer = json!({"data": {"done": null},
        "errors": [{"type": kind, "message": message}]});
    Ok(output(1, &answer.to_string(), &format!("gh: {message}\n")))
}

#[expect(clippy::unnecessary_wraps, reason = "gh can fail")]
fn lost() -> Result<Output, Trouble> {
    Ok(output(1, "", LOST))
}

#[test]
fn it_is_sent_as_it_is_and_not_as_an_argument() {
    for (to, name, subject) in [
        (in_thread(), "addPullRequestReviewThreadReply", "t"),
        (ReplyTo::Pull, "addComment", "PR_1"),
    ] {
        let mut gh = Gh::new([pull()]);
        assert_eq!(gh.post(&letter(to), || done("SUBMITTED")), None);
        assert_eq!((gh.looks, gh.comment.as_deref()), (1, Some("9")));
        let [(args, input)] = &gh.sent[..] else {
            panic!("{:?}", gh.sent);
        };
        assert_eq!(args, "api graphql --hostname github.com --input -");
        assert_eq!(
            input["variables"],
            json!({"subject": subject, "text": TEXT})
        );
        let query = input["query"].as_str().unwrap();
        assert!(query.contains(name) && !query.contains("fixed"));
    }
}

#[test]
fn a_comment_on_the_whole_has_an_id_too() {
    let written = || {
        let answer = json!({"data": {"done": {"commentEdge": {"node": {"id": "9"}}}}});
        Ok(output(0, &answer.to_string(), ""))
    };
    let mut gh = Gh::new([pull()]);
    assert_eq!(gh.post(&letter(ReplyTo::Pull), written), None);
    assert_eq!(gh.comment.as_deref(), Some("9"));
}

#[test]
fn without_a_clear_answer_github_is_asked_and_nothing_is_sent_again() {
    let unclear: [fn() -> Result<Output, Trouble>; 5] = [
        lost,
        || Err(Trouble::NoAnswer("timed out".to_owned())),
        || {
            failed(
                "INTERNAL",
                "Something went wrong while executing your query",
            )
        },
        || Ok(output(1, "<html>", "gh: HTTP 502")),
        || Ok(output(0, "", "")),
    ];
    for to in [in_thread(), ReplyTo::Pull] {
        for answer in unclear {
            let mut gh = Gh::new([pull(), pull()]);
            assert_eq!(gh.post(&letter(to.clone()), answer), Some(Stage::Unclear));
            assert_eq!((gh.looks, gh.sent.len(), &gh.comment), (2, 1, &None));

            let mut gh = Gh::new([pull(), with_own("2", TEXT, &to)]);
            assert_eq!(gh.post(&letter(to.clone()), answer), None, "it is there");
            assert_eq!((gh.sent.len(), gh.comment.as_deref()), (1, Some("2")));
        }
        let mut gh = Gh::new([pull()]);
        assert_eq!(
            gh.post(&letter(to), lost),
            Some(Stage::Unclear),
            "nor is the look answered"
        );
    }
}

#[test]
fn what_came_late_is_not_sent_twice() {
    for to in [in_thread(), ReplyTo::Pull] {
        let letter = letter(to.clone());
        let mut gh = Gh::new([with_own("2", TEXT, &to)]);
        assert_eq!(gh.post(&letter, || done("SUBMITTED")), None);
        assert_eq!((gh.sent, gh.comment.as_deref()), (vec![], Some("2")));
        // Another text of theirs, or the same by somebody else, is not it.
        let other = with_own("2", "Yes", &to);
        let mut by_bob = with_own("2", TEXT, &to);
        for comments in [
            "/comments/nodes/0",
            "/reviewThreads/nodes/0/comments/nodes/1",
        ] {
            if let Some(comment) = by_bob.pointer_mut(comments) {
                comment["viewerDidAuthor"] = json!(false);
            }
        }
        for now in [other, by_bob] {
            let mut gh = Gh::new([now]);
            assert_eq!(gh.post(&letter, || done("SUBMITTED")), None);
            assert_eq!(gh.sent.len(), 1);
        }
        // They may say the same again once they saw the first.
        let before = with_own("2", TEXT, &to);
        let again = super::letter(&content(&before), to, TEXT.to_owned());
        let mut gh = Gh::new([before]);
        assert_eq!(gh.post(&again, || done("SUBMITTED")), None);
        assert_eq!(gh.sent.len(), 1);
    }
}

/// A pull request that is not as it was, and what is in the way then.
type Case = (fn(&mut Value), Option<Obstacle>, Option<Obstacle>);

#[test]
fn it_is_looked_at_again_before_anything_is_written() {
    let cases: [Case; 7] = [
        (
            |it| it["state"] = json!("MERGED"),
            Some(Obstacle::Ended),
            Some(Obstacle::Ended),
        ),
        (
            |it| it["state"] = json!("CLOSED"),
            Some(Obstacle::Ended),
            Some(Obstacle::Ended),
        ),
        (
            |it| it["reviewThreads"] = list(&[]),
            Some(Obstacle::Gone),
            None,
        ),
        (
            |it| it["reviewThreads"]["nodes"][0]["viewerCanReply"] = json!(false),
            Some(Obstacle::NoPermission),
            None,
        ),
        (
            |it| {
                it["locked"] = json!(true);
                it["baseRepository"]["viewerPermission"] = json!("READ");
                it["reviewThreads"]["nodes"][0]["viewerCanReply"] = json!(false);
            },
            Some(Obstacle::Locked),
            Some(Obstacle::Locked),
        ),
        (|it| it["locked"] = json!(true), None, None),
        (
            |it| it["baseRepository"]["viewerPermission"] = json!("READ"),
            None,
            None,
        ),
    ];
    for (at, (change, in_the_thread, on_the_whole)) in cases.into_iter().enumerate() {
        for (to, obstacle) in [(in_thread(), in_the_thread), (ReplyTo::Pull, on_the_whole)] {
            let mut now = pull();
            change(&mut now);
            let mut gh = Gh::new([now]);
            let stage = gh.post(&letter(to), || done("SUBMITTED"));
            assert_eq!(stage, obstacle.map(Stage::Refused), "{at}");
            assert_eq!(gh.sent.len(), usize::from(obstacle.is_none()), "{at}");
        }
    }
    let mut gh = Gh::new([]);
    let stage = gh.post(&letter(in_thread()), || done("SUBMITTED"));
    assert!(matches!(stage, Some(Stage::Failed(_))));
    assert_eq!(gh.sent, [], "GitHub did not tell");
}

/// What `gh` ends with, and what is told of it.
type Ended = (fn() -> Result<Output, Trouble>, Option<Stage>);

#[test]
fn what_github_says_no_to_is_told_as_it_says_it() {
    let said = |trouble| Some(Stage::Failed(trouble));
    let cases: [Ended; 7] = [
        (
            || failed("UNPROCESSABLE", "Body is too long"),
            said(Trouble::NoAnswer("Body is too long".to_owned())),
        ),
        (
            || failed("FORBIDDEN", "Not accessible"),
            said(Trouble::NoAnswer("Not accessible".to_owned())),
        ),
        (
            || failed("NOT_FOUND", "Could not resolve to a node with the id"),
            Some(Stage::Refused(Obstacle::Gone)),
        ),
        (
            || Ok(output(1, "{}", "gh: Bad credentials (HTTP 401)")),
            said(Trouble::SignedOut),
        ),
        (
            || Ok(output(1, "", "gh: No (HTTP 403)")),
            said(Trouble::NoAnswer("gh: No (HTTP 403)".to_owned())),
        ),
        (|| Err(Trouble::Missing), said(Trouble::Missing)),
        (|| done("PENDING"), Some(Stage::InReview)),
    ];
    for (answer, stage) in cases {
        let mut gh = Gh::new([pull()]);
        assert_eq!(gh.post(&letter(in_thread()), answer), stage);
        assert_eq!((gh.looks, gh.sent.len()), (1, 1), "{stage:?}");
        let is_there = stage == Some(Stage::InReview);
        assert_eq!(gh.comment.is_some(), is_there, "{stage:?}");
    }
}

#[test]
fn a_thread_is_resolved_and_opened_again() {
    let with = |resolved: bool| {
        let mut pull = pull();
        pull["reviewThreads"]["nodes"][0]["isResolved"] = json!(resolved);
        pull
    };
    for (resolved, name) in [
        (true, " resolveReviewThread"),
        (false, " unresolveReviewThread"),
    ] {
        let mut gh = Gh::new([with(!resolved)]);
        assert_eq!(gh.settle(resolved, || done("")), None);
        let [(_, input)] = &gh.sent[..] else {
            panic!("{:?}", gh.sent);
        };
        assert!(input["query"].as_str().unwrap().contains(name));
        assert_eq!(input["variables"], json!({"subject": "t"}));

        let mut gh = Gh::new([with(resolved)]);
        assert_eq!(gh.settle(resolved, || done("")), None);
        assert_eq!(gh.sent, [], "somebody did it meanwhile");

        let mut gh = Gh::new([with(!resolved), with(!resolved)]);
        assert_eq!(gh.settle(resolved, lost), Some(Stage::Unclear));
        let mut gh = Gh::new([with(!resolved), with(resolved)]);
        assert_eq!(gh.settle(resolved, lost), None);
        assert_eq!(gh.sent.len(), 1);

        let mut refused = with(!resolved);
        for name in ["viewerCanResolve", "viewerCanUnresolve"] {
            refused["reviewThreads"]["nodes"][0][name] = json!(false);
        }
        let mut ended = with(!resolved);
        ended["state"] = json!("MERGED");
        for (now, obstacle) in [
            (refused, Obstacle::NoPermission),
            (ended, Obstacle::Ended),
            (plain(), Obstacle::Gone),
        ] {
            let mut gh = Gh::new([now]);
            let stage = gh.settle(resolved, || done(""));
            assert_eq!(stage, Some(Stage::Refused(obstacle)));
            assert_eq!(gh.sent, []);
        }
    }
}
