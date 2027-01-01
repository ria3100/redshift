// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use serde_json::json;

use super::*;
use crate::github::tests::output;
use crate::pull::tests::{check, plain, pull_ref, read as content, with_checks};

const RUN: &str = "api --hostname github.com repos/o/r/actions/runs/7";
const WRITTEN: &str =
    "api --hostname github.com --method POST repos/o/r/actions/runs/7/rerun-failed-jobs";
const LOST: &str = "Post \"https://api.github.com/repos\": EOF";
/// 2027-01-02T00:00:00Z, a day after the run began.
const NOW: f64 = 1_798_848_000.0;

fn page(run: u32, job: u32) -> String {
    format!("https://github.com/o/r/actions/runs/{run}/job/{job}")
}

fn job(run: u32, job: u32, conclusion: &str) -> Value {
    let mut check = check(&format!("test {job}"), conclusion, false);
    check["detailsUrl"] = page(run, job).into();
    check
}

fn running(run: u32, id: u32) -> Value {
    let mut check = job(run, id, "");
    check["status"] = "IN_PROGRESS".into();
    check
}

fn failed() -> Value {
    with_checks(
        plain(),
        &[
            job(7, 1, "FAILURE"),
            job(7, 2, "FAILURE"),
            job(7, 3, "SUCCESS"),
            job(8, 4, "FAILURE"),
            running(9, 5),
        ],
    )
}

fn again(pull: &Value, page: &str, reran: &[String]) -> Option<Again> {
    let reran = reran.iter().cloned().collect();
    Again::of(&content(pull), &pull_ref(1), page, &reran)
}

#[test]
fn all_that_failed_in_a_run_go_together() {
    let found = again(&failed(), &page(7, 2), &[]).unwrap();
    assert_eq!(found.pages, [page(7, 1), page(7, 2)]);
    assert_eq!(found.obstacle, None, "another workflow may run");
    for other in [page(7, 3), page(9, 5), page(7, 6)] {
        assert_eq!(again(&failed(), &other, &[]), None, "{other}");
    }
    let elsewhere = with_checks(plain(), &[check("lint", "FAILURE", false)]);
    assert_eq!(again(&elsewhere, "https://ci.example/1", &[]), None);
}

#[test]
fn what_is_known_to_be_in_the_way_is_told_before() {
    let why = |pull: &Value, reran: &[String]| again(pull, &page(7, 1), reran).unwrap().obstacle;
    let runs = with_checks(plain(), &[job(7, 1, "FAILURE"), running(7, 2)]);
    assert_eq!(why(&runs, &[]), Some(Obstacle::Running));
    assert_eq!(why(&failed(), &[page(7, 2)]), Some(Obstacle::Running));
    assert_eq!(why(&failed(), &[page(8, 4)]), None);

    let mut reader = failed();
    reader["baseRepository"]["viewerPermission"] = "READ".into();
    assert_eq!(why(&reader, &[]), Some(Obstacle::NoPermission));
    let mut untold = failed();
    untold["baseRepository"]["viewerPermission"] = Value::Null;
    assert_eq!(why(&untold, &[]), None, "GitHub says it then");

    let mut merged = failed();
    merged["state"] = "MERGED".into();
    assert_eq!(again(&merged, &page(7, 1), &[]), None);
}

/// A `gh` that tells `pull`, and of the run one after another of these.
fn run_by(
    pull: &Value,
    runs: &[Value],
    written: Result<Output, Trouble>,
) -> ((Stage, Vec<String>), Vec<String>) {
    let (mut asked, mut runs) = (Vec::new(), runs.iter());
    let (mut sent, mut written) = (Vec::new(), Some(written));
    let came = rerun(
        &mut |args| {
            if args[1] == "graphql" {
                let answer = json!({"data": {"repository": {"pullRequest": pull}}});
                return Ok(output(0, &answer.to_string(), ""));
            }
            asked.push(args.join(" "));
            Ok(output(0, &runs.next().unwrap().to_string(), ""))
        },
        &mut |args| {
            sent.push(args.join(" "));
            written.take().expect("it is written once")
        },
        &pull_ref(1),
        &page(7, 1),
        NOW,
    );
    assert!(asked.iter().all(|args| args == RUN), "{asked:?}");
    (came, sent)
}

fn run(status: &str, attempt: u64) -> Value {
    json!({"status": status, "run_attempt": attempt, "created_at": "2027-01-01T00:00:00Z"})
}

fn refused(said: &str) -> Output {
    output(1, "{}", said)
}

#[test]
fn github_is_asked_to_run_the_failed_ones_once() {
    let (came, sent) = run_by(&failed(), &[run("completed", 1)], Ok(output(0, "{}", "")));
    assert_eq!(came, (Stage::Done, vec![page(7, 1), page(7, 2)]));
    assert_eq!(sent, [WRITTEN]);
}

#[test]
fn nothing_is_written_if_it_is_not_as_the_user_saw_it() {
    let none = || Ok(refused("not to be asked"));
    let passed = with_checks(plain(), &[job(7, 10, "SUCCESS")]);
    let (came, sent) = run_by(&passed, &[], none());
    assert_eq!((came, sent.len()), ((Stage::Changed, vec![]), 0));

    // GitHub may list the failed ones while they run already.
    for status in ["queued", "in_progress", "waiting"] {
        let (came, sent) = run_by(&failed(), &[run(status, 2)], none());
        let expected = Stage::NotRun(Obstacle::Running);
        assert_eq!((came, sent.len()), ((expected, vec![]), 0), "{status}");
    }
    let mut reader = failed();
    reader["baseRepository"]["viewerPermission"] = "TRIAGE".into();
    let (came, sent) = run_by(&reader, &[], none());
    let expected = Stage::NotRun(Obstacle::NoPermission);
    assert_eq!((came, sent.len()), ((expected, vec![]), 0));
}

#[test]
fn why_github_refuses_is_told() {
    let old = json!({"status": "completed", "run_attempt": 1,
        "created_at": "2026-11-30T00:00:00Z"});
    let new = run("completed", 1);
    let admin = "gh: Must have admin rights to Repository. (HTTP 403)";
    let token = "gh: Resource not accessible by personal access token (HTTP 403)";
    let runs = "gh: This workflow is already running (HTTP 403)";
    let month =
        "gh: Unable to retry this workflow run because it was created over a month ago (HTTP 403)";
    let cannot = "gh: This workflow run cannot be retried (HTTP 403)";
    for (run, said, why) in [
        (&new, admin, Obstacle::NoPermission),
        (&old, admin, Obstacle::NoPermission),
        (&new, token, Obstacle::NoPermission),
        (&new, runs, Obstacle::Running),
        (&new, month, Obstacle::TooOld),
        (&old, cannot, Obstacle::TooOld),
    ] {
        let (came, _) = run_by(&failed(), std::slice::from_ref(run), Ok(refused(said)));
        assert_eq!(came, (Stage::NotRun(why), vec![]), "{said}");
    }
    let limit = "gh: API rate limit exceeded (HTTP 403)";
    for (run, said) in [(&new, cannot), (&old, limit)] {
        let (came, _) = run_by(&failed(), std::slice::from_ref(run), Ok(refused(said)));
        let expected = Stage::Failed(Trouble::NoAnswer(said.to_owned()));
        assert_eq!(came, (expected, vec![]), "in the words of GitHub");
    }
}

#[test]
fn a_lost_answer_is_looked_for_and_nothing_is_sent_again() {
    let server = "gh: Server Error (HTTP 502)";
    for said in [LOST, server] {
        let before = run("completed", 1);
        let runs = [before.clone(), run("queued", 2)];
        let (came, sent) = run_by(&failed(), &runs, Ok(refused(said)));
        assert_eq!((came.0, sent.len()), (Stage::Done, 1));
        let (came, sent) = run_by(&failed(), &[before.clone(), before], Ok(refused(said)));
        assert_eq!((came.0, sent.len()), (Stage::Unclear, 1));
    }
    let gone = Err(Trouble::NoAnswer("timed out".to_owned()));
    let (came, _) = run_by(&failed(), &[run("completed", 1), json!({})], gone);
    assert_eq!(came, (Stage::Unclear, vec![]));
}
