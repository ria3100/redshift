// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use serde_json::{Value, json};

use super::*;
use crate::github::tests::output;
use crate::pull::tests::{check, list, plain, pull_ref, read as content, with_checks};

const NO_NETWORK: &str = "error connecting to api.github.com";

pub(crate) fn left() -> Left {
    Left {
        unpushed: 0,
        has_uncommitted: false,
    }
}

fn agreed(pull: &Value) -> Terms {
    Terms::of(&content(pull), Method::Squash, Some(left())).unwrap()
}

fn told(pull: &Value) -> Output {
    let answer = json!({"data": {"rateLimit": {"remaining": 4000},
        "repository": {"pullRequest": pull}}});
    output(0, &answer.to_string(), "")
}

/// What came of it, and what was asked of `gh` to write.
fn merging(
    now: &Value,
    left: &Left,
    written: fn() -> Result<Output, Trouble>,
) -> (Ending, Vec<String>) {
    let mut writes = Vec::new();
    let ending = merge(
        &mut |_| Ok(told(now)),
        &mut |args| {
            writes.push(args.join(" "));
            written()
        },
        &pull_ref(1),
        &agreed(&plain()),
        || Some(left.clone()),
    );
    (ending, writes)
}

#[expect(clippy::unnecessary_wraps, reason = "gh can fail")]
fn done() -> Result<Output, Trouble> {
    Ok(output(0, "", ""))
}

/// A pull request that is not as it was.
type Case = (&'static str, fn(&mut Value));

#[test]
fn it_is_merged_exactly_as_agreed() {
    let (ending, writes) = merging(&plain(), &left(), done);
    assert!(matches!(ending, Ending::Done));
    let expected = "pr merge 1 --repo github.com/o/r --squash --match-head-commit c2";
    assert_eq!(writes, [expected]);
    for (method, flag) in [(Method::Merge, "--merge"), (Method::Rebase, "--rebase")] {
        let agreed = Terms::of(&content(&plain()), method, None).unwrap();
        let mut writes = Vec::new();
        let _ = merge(
            &mut |_| Ok(told(&plain())),
            &mut |args| {
                writes.push(args.join(" "));
                done()
            },
            &pull_ref(1),
            &agreed,
            || None,
        );
        assert_eq!(writes, [expected.replace("--squash", flag)]);
    }
}

#[test]
fn nothing_is_merged_if_what_the_user_agreed_to_changed() {
    let cases: [Case; 9] = [
        ("the commit", |it| {
            it["headRefOid"] = json!("c3");
            it["lastCommit"]["nodes"][0]["commit"]["oid"] = json!("c3");
        }),
        ("the base", |it| it["baseRefName"] = json!("1.x")),
        ("the number of commits", |it| {
            it["lastCommit"]["totalCount"] = json!(3);
        }),
        ("the methods", |it| {
            it["baseRepository"]["squashMergeAllowed"] = json!(false);
        }),
        ("a check failed", |it| {
            *it = with_checks(it.clone(), &[check("lint", "FAILURE", false)]);
        }),
        ("a check was cancelled", |it| {
            *it = with_checks(it.clone(), &[check("lint", "CANCELLED", false)]);
        }),
        ("a check began", |it| {
            let mut runs = check("lint", "", false);
            runs["status"] = json!("IN_PROGRESS");
            *it = with_checks(it.clone(), &[runs]);
        }),
        ("somebody requested changes", |it| {
            it["opinions"]["nodes"] =
                json!([{"state": "CHANGES_REQUESTED", "author": {"login": "bob"}}]);
        }),
        ("a comment is not resolved", |it| {
            it["resolutions"] = list(&[json!({"isResolved": false})]);
        }),
    ];
    for (what, change) in cases {
        let mut now = plain();
        change(&mut now);
        let (ending, writes) = merging(&now, &left(), done);
        assert!(matches!(ending, Ending::Changed(..)), "{what}");
        assert!(writes.is_empty(), "{what}: {writes:?}");
    }
    let unpushed = Left {
        unpushed: 1,
        ..left()
    };
    let uncommitted = Left {
        has_uncommitted: true,
        ..left()
    };
    for now in [unpushed, uncommitted] {
        let (ending, writes) = merging(&plain(), &now, done);
        assert!(matches!(ending, Ending::Changed(_, Some(left)) if left == now));
        assert_eq!(writes.len(), 0);
    }
}

#[test]
fn nothing_is_merged_that_github_does_not_allow() {
    let required = |it: &mut Value, conclusion: &str| {
        *it = with_checks(it.clone(), &[check("test", conclusion, true)]);
    };
    // The same as the user agreed to, so that only the rules are in the way.
    let refuses = |what: &str, now: &Value| {
        let mut before = agreed(&plain());
        let after = content(now).summary;
        (before.commit, before.base) = (after.commit, after.base);
        let mut writes = 0;
        let ending = merge(
            &mut |_| Ok(told(now)),
            &mut |_| {
                writes += 1;
                done()
            },
            &pull_ref(1),
            &before,
            || Some(left()),
        );
        assert!(matches!(ending, Ending::Changed(..)), "{what}");
        assert_eq!(writes, 0, "{what}");
        assert_eq!(
            Terms::of(&content(now), Method::Squash, None),
            None,
            "{what}"
        );
    };
    for status in ["BLOCKED", "BEHIND", "DIRTY", "UNKNOWN", "SOMETHING_NEW"] {
        let mut now = plain();
        now["mergeStateStatus"] = json!(status);
        refuses(status, &now);
    }
    for conclusion in ["FAILURE", "CANCELLED", "ACTION_REQUIRED"] {
        let mut now = plain();
        required(&mut now, conclusion);
        refuses(conclusion, &now);
    }
    let mut runs = plain();
    required(&mut runs, "");
    let run = "/lastCommit/nodes/0/commit/statusCheckRollup/contexts/nodes/0/status";
    *runs.pointer_mut(run).unwrap() = json!("QUEUED");
    refuses("a required check that runs", &runs);
    let cases: [Case; 8] = [
        ("a check of an old rule has not begun", |it| {
            it["baseRef"]["refUpdateRule"] = json!({"requiredStatusCheckContexts": ["far"]});
        }),
        ("a check of a new rule has not begun", |it| {
            it["baseRef"]["rules"] =
                list(&[json!({"parameters": {"requiredStatusChecks": [{"context": "far"}]}})]);
        }),
        ("no permission", |it| {
            it["baseRepository"]["viewerPermission"] = json!("READ");
        }),
        ("an unknown permission", |it| {
            it["baseRepository"]["viewerPermission"] = Value::Null;
        }),
        ("a draft", |it| it["isDraft"] = json!(true)),
        ("merged", |it| it["state"] = json!("MERGED")),
        ("closed", |it| it["state"] = json!("CLOSED")),
        ("a queue", |it| it["isMergeQueueEnabled"] = json!(true)),
    ];
    for (what, change) in cases {
        let mut now = plain();
        change(&mut now);
        refuses(what, &now);
    }
}

#[test]
fn an_answer_in_part_is_not_enough() {
    let answer = json!({"data": {"repository": {"pullRequest": plain()}},
        "errors": [{"path": ["repository", "pullRequest", "opinions"], "message": "No"}]});
    let mut writes = 0;
    let mut write = |_: &[&str]| {
        writes += 1;
        done()
    };
    let terms = agreed(&plain());
    let mut part = |_: &[&str]| Ok(output(1, &answer.to_string(), "gh: No"));
    let ending = merge(&mut part, &mut write, &pull_ref(1), &terms, || Some(left()));
    assert!(matches!(ending, Ending::Changed(..)));
    let mut nothing = |_: &[&str]| Ok(output(1, "", NO_NETWORK));
    let ending = merge(&mut nothing, &mut write, &pull_ref(1), &terms, || {
        Some(left())
    });
    assert!(matches!(ending, Ending::Changed(looked, _) if looked.result.is_err()));
    assert_eq!(writes, 0);
}

#[test]
fn what_github_does_by_itself_does_not_have_to_be_agreed_to_again() {
    let mut now = plain();
    now["baseRepository"]["deleteBranchOnMerge"] = json!(true);
    now["closingIssuesReferences"] = list(&[json!({"number": 7,
        "repository": {"nameWithOwner": "o/r"}})]);
    assert!(matches!(merging(&now, &left(), done).0, Ending::Done));
}

#[test]
fn checks_in_another_order_are_the_same() {
    let checks = [check("a", "FAILURE", false), check("b", "FAILURE", false)];
    let [a, b] = checks.clone();
    let before = agreed(&with_checks(plain(), &checks));
    assert_eq!(before, agreed(&with_checks(plain(), &[b, a])));
    assert_eq!(before.failed, ["CI / a", "CI / b"]);
}

#[test]
fn it_is_known_when_the_result_is_not() {
    type Said = fn() -> Result<Output, Trouble>;
    let refusals: [Said; 4] = [
        || {
            Ok(output(
                1,
                "",
                "X Pull request o/r#1 is not mergeable: the base branch policy prohibits the merge.",
            ))
        },
        || {
            Ok(output(
                1,
                "",
                "GraphQL: Head branch was modified. Review and try the merge again. (mergePullRequest)",
            ))
        },
        || {
            Ok(output(
                4,
                "",
                "To get started with GitHub CLI, please run: gh auth login",
            ))
        },
        || Err(Trouble::Missing),
    ];
    for said in refusals {
        let (ending, writes) = merging(&plain(), &left(), said);
        assert!(matches!(ending, Ending::Failed(_)));
        assert!(writes.len() <= 1);
    }
    let unclear: [Said; 5] = [
        || Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into()),
        || Ok(output(1, "", NO_NETWORK)),
        || {
            Ok(output(
                1,
                "",
                "HTTP 502: Bad Gateway (https://api.github.com/graphql)",
            ))
        },
        || {
            Ok(output(
                1,
                "",
                "GraphQL: Something went wrong while executing your query.",
            ))
        },
        || Ok(output(1, "", "")),
    ];
    for said in unclear {
        let (ending, writes) = merging(&plain(), &left(), said);
        assert!(matches!(ending, Ending::Unclear));
        assert_eq!(writes.len(), 1, "it is not tried again");
    }
}

#[test]
fn only_a_draft_is_made_ready() {
    let ending = |now: &Value| {
        let mut writes = Vec::new();
        let mut write = |args: &[&str]| {
            writes.push(args.join(" "));
            done()
        };
        let ending = end_draft(&mut |_| Ok(told(now)), &mut write, &pull_ref(1));
        (ending, writes)
    };
    let mut draft = plain();
    draft["isDraft"] = json!(true);
    let (done, writes) = ending(&draft);
    assert!(matches!(done, Ending::Done));
    assert_eq!(writes, ["pr ready 1 --repo github.com/o/r"]);

    draft["baseRepository"]["viewerPermission"] = json!("READ");
    let (refused, writes) = ending(&draft);
    assert!(matches!(refused, Ending::Changed(..)) && writes.is_empty());
    draft["viewerDidAuthor"] = json!(true);
    assert_eq!(ending(&draft).1.len(), 1, "it is the user's own");
    let (refused, writes) = ending(&plain());
    assert!(matches!(refused, Ending::Changed(..)) && writes.is_empty());
}
