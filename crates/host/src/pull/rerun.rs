// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Running failed checks of GitHub Actions again. GitHub takes no second one of a workflow's run
//! until that has ended, so all that failed in it run again together.

use std::collections::HashSet;

use redshift_core::pull::PullRef;
use serde_json::Value;

use super::merge::Stage;
use super::reply::is_refused;
use super::{Ask, Content, look, seconds_of};
use crate::checks::{Check, Outcome};
use crate::github::{Output, Trouble};
use crate::watch::{invalid, text};

/// Seconds after its first run in which GitHub runs a workflow again.
const LONGEST_AGE: f64 = 30.0 * 86_400.0;

/// Why a check cannot run again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Obstacle {
    /// Its workflow has not ended.
    Running,
    TooOld,
    NoPermission,
}

/// A job of GitHub Actions, by its IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Job<'a> {
    /// That of the workflow's run.
    pub(crate) run: &'a str,
    pub(crate) id: &'a str,
}

impl<'a> Job<'a> {
    /// `None` if the check is none in the pull request's own repository.
    pub(crate) fn of(check: &'a Check, pull: &PullRef) -> Option<Self> {
        let address = check.url.strip_prefix("https://")?;
        let mut parts = address.split(['?', '#']).next()?.split('/');
        let mut next_is = |expected: &str| {
            let part = parts.next();
            part.is_some_and(|part| part.eq_ignore_ascii_case(expected))
        };
        let (owner, name) = pull.repository.split_once('/')?;
        let is_here = next_is(&pull.host)
            && next_is(owner)
            && next_is(name)
            && next_is("actions")
            && next_is("runs");
        let (run, word, id) = (parts.next()?, parts.next()?, parts.next()?);
        let is_id = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
        (is_here && word == "job" && is_id(run) && is_id(id)).then_some(Self { run, id })
    }
}

/// What runs again with a failed check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Again {
    run: String,
    /// The addresses of all that failed in that run.
    pub(crate) pages: Vec<String>,
    /// As far as it is known before GitHub is asked.
    pub(crate) obstacle: Option<Obstacle>,
}

impl Again {
    /// `None` if the check at `page` has not failed, or only its service can run it again. `reran`
    /// are the addresses of those that run again already.
    pub(crate) fn of(
        content: &Content,
        pull: &PullRef,
        page: &str,
        reran: &HashSet<String>,
    ) -> Option<Self> {
        let merging = &content.summary.merging;
        if merging.ended.is_some() {
            return None;
        }
        let checks = &content.summary.checks.items;
        let failed = |check: &&Check| check.outcome == Outcome::Failed;
        let mut all_failed = checks.iter().filter(failed);
        let run = Job::of(all_failed.find(|check| check.url == page)?, pull)?.run;
        let in_run = || {
            let is_in = |check: &&Check| Job::of(check, pull).is_some_and(|job| job.run == run);
            checks.iter().filter(is_in)
        };
        let pages: Vec<_> = in_run().filter(failed).map(|it| it.url.clone()).collect();
        let runs = in_run().any(|check| check.outcome == Outcome::Pending)
            || pages.iter().any(|page| reran.contains(page));
        Some(Self {
            run: run.to_owned(),
            obstacle: if merging.rights.can_write == Some(false) {
                Some(Obstacle::NoPermission)
            } else {
                runs.then_some(Obstacle::Running)
            },
            pages,
        })
    }
}

/// How a workflow's run stands.
struct Run {
    has_ended: bool,
    /// Counts how often it ran.
    attempt: u64,
    /// When it ran first, in seconds since 1970.
    began: Option<f64>,
}

fn path(pull: &PullRef, run: &str) -> String {
    format!("repos/{}/actions/runs/{run}", pull.repository)
}

fn run(read: Ask<'_>, pull: &PullRef, run: &str) -> Result<Run, Trouble> {
    let answer = read(&["api", "--hostname", &pull.host, &path(pull, run)])?.answer()?;
    let told: Value = serde_json::from_slice(&answer)?;
    Ok(Run {
        has_ended: told["status"].as_str().ok_or_else(invalid)? == "completed",
        attempt: told["run_attempt"].as_u64().ok_or_else(invalid)?,
        began: seconds_of(text(&told["created_at"])),
    })
}

/// What came of it, and the addresses of the checks that run again.
pub(crate) fn rerun(
    read: Ask<'_>,
    write: Ask<'_>,
    pull: &PullRef,
    page: &str,
    now: f64,
) -> (Stage, Vec<String>) {
    let content = match look(read, pull).result {
        Ok(content) => content,
        Err(trouble) => return (Stage::Failed(trouble), Vec::new()),
    };
    let Some(again) = Again::of(&content, pull, page, &HashSet::new()) else {
        return (Stage::Changed, Vec::new());
    };
    let stage = match again.obstacle {
        Some(obstacle) => Stage::NotRun(obstacle),
        None => begin(read, write, pull, &again.run, now),
    };
    let pages = if stage == Stage::Done {
        again.pages
    } else {
        Vec::new()
    };
    (stage, pages)
}

fn begin(read: Ask<'_>, write: Ask<'_>, pull: &PullRef, id: &str, now: f64) -> Stage {
    let before = match run(read, pull, id) {
        Ok(run) => run,
        Err(trouble) => return Stage::Failed(trouble),
    };
    if !before.has_ended {
        return Stage::NotRun(Obstacle::Running);
    }
    // `gh run rerun` leaves out why GitHub refuses one.
    let path = format!("{}/rerun-failed-jobs", path(pull, id));
    let asked = write(&["api", "--hostname", &pull.host, "--method", "POST", &path]);
    match asked.and_then(Output::answer) {
        Ok(_) => Stage::Done,
        Err(trouble) if is_refused(&trouble) => refused(trouble, &before, now),
        Err(_) => match run(read, pull, id) {
            Ok(after) if after.attempt > before.attempt => Stage::Done,
            _ => Stage::Unclear,
        },
    }
}

/// GitHub answers all of these with the same number, and says why in words.
fn refused(trouble: Trouble, run: &Run, now: f64) -> Stage {
    let Trouble::NoAnswer(said) = &trouble else {
        return Stage::Failed(trouble);
    };
    let says = |words: &[&str]| words.iter().any(|it| said.contains(it));
    let is_old = run.began.is_some_and(|began| now - began > LONGEST_AGE);
    if trouble.is_limit() {
        Stage::Failed(trouble)
    } else if says(&["already running"]) {
        Stage::NotRun(Obstacle::Running)
    } else if says(&["Must have admin rights", "Resource not accessible"]) {
        Stage::NotRun(Obstacle::NoPermission)
    } else if is_old || says(&["over a month ago"]) {
        Stage::NotRun(Obstacle::TooOld)
    } else {
        Stage::Failed(trouble)
    }
}

#[cfg(test)]
mod tests;
