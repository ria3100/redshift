// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the checks of a commit came to. Everything that asks about checks goes by this.

use std::collections::BTreeMap;

use serde_json::Value;

/// Characters of a check's name or address that are passed on.
const MOST_TEXT: usize = 200;
/// How `gh pr view` writes a time that there is not; GraphQL answers null.
const NO_TIME: &str = "0001-01-01T00:00:00Z";

/// From the best to the worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Outcome {
    Passed,
    /// It was cancelled or waits for a person: nothing that a change of the code solves.
    Held,
    Pending,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Check {
    /// With its workflow, if it has one.
    pub(crate) name: String,
    pub(crate) url: String,
    /// When this run began, which sets it apart from the others; empty if GitHub does not say.
    pub(crate) run: String,
    pub(crate) outcome: Outcome,
    /// The base branch asks for it. Only known where the question asked for `isRequired`.
    pub(crate) required: bool,
}

/// Reads what GitHub lists: runs of Actions and results that other services report, in two shapes.
/// `workflow` finds the name of a check's workflow. A check that ran again is listed with each of its
/// runs; only the last one counts.
pub(crate) fn read<'a>(
    checks: impl Iterator<Item = &'a Value>,
    workflow: impl Fn(&'a Value) -> &'a str,
) -> Vec<Check> {
    let mut latest: BTreeMap<(&str, &str), &Value> = BTreeMap::new();
    for check in checks {
        let name = check["name"].as_str().or_else(|| check["context"].as_str());
        let key = (workflow(check), name.unwrap_or_default());
        let is_later = latest
            .get(&key)
            .is_none_or(|other| age(check) >= age(other));
        if is_later {
            latest.insert(key, check);
        }
    }
    let latest = latest.into_iter();
    latest
        .map(|((workflow, name), check)| {
            let url = check["detailsUrl"].as_str();
            Check {
                name: match workflow {
                    "" => one_line(name),
                    workflow => one_line(&format!("{workflow} / {name}")),
                },
                url: one_line(
                    url.or_else(|| check["targetUrl"].as_str())
                        .unwrap_or_default(),
                ),
                run: began(check).unwrap_or_default().to_owned(),
                outcome: outcome(check),
                required: check["isRequired"] == true,
            }
        })
        .collect()
}

/// Orders the runs of a check, the latest last. One that waits to run may have no time yet, or that of
/// the second in which the one before it ended.
fn age(run: &Value) -> (bool, Option<&str>, bool) {
    let began = began(run);
    let is_unfinished = (run["status"].as_str()).is_some_and(|status| status != "COMPLETED");
    (is_unfinished && began.is_none(), began, is_unfinished)
}

fn began(run: &Value) -> Option<&str> {
    let time = run["startedAt"].as_str();
    time.filter(|time| !time.is_empty() && *time != NO_TIME)
}

fn outcome(check: &Value) -> Outcome {
    let result = match (check["state"].as_str(), check["status"].as_str()) {
        (Some(state), _) => state,
        (None, Some("COMPLETED")) => check["conclusion"].as_str().unwrap_or_default(),
        // Somebody has to allow it.
        (None, Some("WAITING")) => return Outcome::Held,
        (None, _) => return Outcome::Pending,
    };
    result_of(result)
}

/// Of a run that ended, or of what another service reported.
pub(crate) fn result_of(result: &str) -> Outcome {
    match result {
        "SUCCESS" | "NEUTRAL" | "SKIPPED" => Outcome::Passed,
        "PENDING" | "EXPECTED" => Outcome::Pending,
        "FAILURE" | "ERROR" | "TIMED_OUT" | "STARTUP_FAILURE" => Outcome::Failed,
        _ => Outcome::Held,
    }
}

/// Others choose these texts, and they end up in a message to the agent.
pub(crate) fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MOST_TEXT)
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn run(status: &str, conclusion: &str) -> Value {
        json!({"name": "test", "status": status, "conclusion": conclusion, "startedAt": "t1"})
    }

    #[test]
    fn only_what_a_change_of_the_code_can_solve_has_failed() {
        let judged = |check: &Value| outcome(check);
        for (conclusion, expected) in [
            ("SUCCESS", Outcome::Passed),
            ("NEUTRAL", Outcome::Passed),
            ("SKIPPED", Outcome::Passed),
            ("FAILURE", Outcome::Failed),
            ("TIMED_OUT", Outcome::Failed),
            ("STARTUP_FAILURE", Outcome::Failed),
            ("CANCELLED", Outcome::Held),
            ("ACTION_REQUIRED", Outcome::Held),
            ("STALE", Outcome::Held),
        ] {
            assert_eq!(
                judged(&run("COMPLETED", conclusion)),
                expected,
                "{conclusion}"
            );
        }
        assert_eq!(judged(&run("WAITING", "")), Outcome::Held);
        assert_eq!(judged(&run("QUEUED", "")), Outcome::Pending);
        for (state, expected) in [
            ("SUCCESS", Outcome::Passed),
            ("EXPECTED", Outcome::Pending),
            ("ERROR", Outcome::Failed),
        ] {
            assert_eq!(judged(&json!({"context": "ext", "state": state})), expected);
        }
    }

    #[test]
    fn only_the_latest_run_of_a_check_counts() {
        let at = |conclusion: &str, time: &str| {
            let mut run = run("COMPLETED", conclusion);
            run["startedAt"] = json!(time);
            run
        };
        let runs = [at("SUCCESS", "t2"), at("FAILURE", "t1")];
        let found = read(runs.iter(), |_| "CI");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].outcome, Outcome::Passed);
        assert_eq!((&*found[0].name, &*found[0].run), ("CI / test", "t2"));
        let both = read(runs.iter(), |run| run["startedAt"].as_str().unwrap());
        assert_eq!(both.len(), 2, "of two workflows");
    }

    #[test]
    fn a_run_that_waits_counts_before_what_failed() {
        let failed = run("COMPLETED", "FAILURE");
        // GraphQL has null for what is not known yet, `gh pr view` an empty text and the first year.
        let same_second = json!("t1");
        for (time, conclusion) in [
            (Value::Null, Value::Null),
            (json!(NO_TIME), json!("")),
            (same_second, Value::Null),
        ] {
            let mut queued = run("QUEUED", "");
            queued["startedAt"] = time.clone();
            queued["conclusion"] = conclusion;
            for runs in [[&failed, &queued], [&queued, &failed]] {
                let found = read(runs.into_iter(), |_| "CI");
                let outcomes: Vec<_> = found.iter().map(|check| check.outcome).collect();
                assert_eq!(outcomes, [Outcome::Pending], "{time}");
            }
        }
        // Without a time, a run that ended says nothing about being the last.
        let mut ended = run("COMPLETED", "SUCCESS");
        ended["startedAt"] = json!(NO_TIME);
        let found = read([&failed, &ended].into_iter(), |_| "CI");
        assert_eq!(found[0].outcome, Outcome::Failed);
    }
}
