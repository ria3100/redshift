// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Merging a pull request and ending its draft. Before either GitHub is asked again, and a merge
//! happens only if all is as the user agreed to it.

use std::path::PathBuf;

use redshift_core::pull::{Method, PullRef};
use redshift_core::said::Letter;
use redshift_git::Known;

use super::reply::{Obstacle, found, is_settled};
use super::rerun;
use super::{Ask, Content, Looked, Opinion, look};
use crate::checks::Outcome;
use crate::github::{Output, Trouble};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Deed {
    Merge,
    EndDraft,
    Post(Letter),
    Settle {
        thread: String,
        resolved: bool,
    },
    /// Of the failed check with this address, and of all that failed with it.
    Rerun {
        page: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stage {
    /// GitHub is asked before anything is done.
    Looking,
    Writing,
    /// Nothing was done, as it is not what the user saw any more.
    Changed,
    /// GitHub may have done it or not.
    Unclear,
    /// GitHub did it, and was not heard since.
    Done,
    Failed(Trouble),
    /// Nothing was written.
    Refused(Obstacle),
    /// The checks do not run again.
    NotRun(rerun::Obstacle),
    /// It is in a review that the user began on GitHub, and others see it once that is sent.
    InReview,
}

/// What the user has GitHub change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Write {
    pub(crate) pull: PullRef,
    pub(crate) deed: Deed,
    pub(crate) stage: Stage,
}

impl Write {
    pub(crate) fn is_busy(&self) -> bool {
        matches!(self.stage, Stage::Looking | Stage::Writing)
    }

    /// There is nothing to say about it any more, now that GitHub told this.
    pub(crate) fn is_settled(&self, content: &Content) -> bool {
        let merging = &content.summary.merging;
        merging.ended.is_some()
            || match &self.deed {
                Deed::Merge => false,
                Deed::EndDraft => !merging.is_draft,
                Deed::Post(letter) => found(letter, content).is_some(),
                Deed::Settle { thread, resolved } => is_settled(content, thread, *resolved),
                Deed::Rerun { page } => {
                    let mut checks = content.summary.checks.items.iter();
                    !checks.any(|check| check.url == *page && check.outcome == Outcome::Failed)
                }
            }
    }
}

/// What is in the session's folder but not in the pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Left {
    pub(crate) unpushed: usize,
    pub(crate) has_uncommitted: bool,
}

/// Where the session works.
pub(crate) struct Desk {
    pub(crate) folder: PathBuf,
    pub(crate) known: Known,
}

impl Desk {
    /// `None` if another branch is checked out.
    pub(crate) fn left(&self, pull: &PullRef) -> Option<Left> {
        let repository = crate::work::repository(&self.folder)?;
        let local = repository.publication(&self.known).ok()?;
        (local.branch == pull.branch).then_some(Left {
            unpushed: local.unpushed,
            has_uncommitted: local.uncommitted > 0,
        })
    }
}

/// What the user agrees to. They are asked again if any of it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Terms {
    pub(crate) method: Method,
    pub(crate) commit: String,
    pub(crate) base: String,
    pub(crate) commit_count: u64,
    /// Names of checks that are not required.
    pub(crate) failed: Vec<String>,
    pub(crate) held: Vec<String>,
    pub(crate) running: Vec<String>,
    pub(crate) has_checks: bool,
    /// GitHub has checks that were not read, and so many of them failed.
    pub(crate) more_checks: bool,
    pub(crate) unread_failures: u64,
    /// Who requested changes.
    pub(crate) requested: Vec<String>,
    /// At least so many if there are more threads than were read.
    pub(crate) unresolved: usize,
    pub(crate) more_threads: bool,
    pub(crate) left: Option<Left>,
}

impl Terms {
    /// `None` if it cannot be merged in this way.
    pub(crate) fn of(content: &Content, method: Method, left: Option<Left>) -> Option<Self> {
        let summary = &content.summary;
        if !summary.merging.can_merge() || !summary.methods.allowed.contains(&method) {
            return None;
        }
        let checks = |outcome| {
            let checks = summary.checks.items.iter();
            let names = checks.filter(|check| check.outcome == outcome);
            sorted(names.map(|check| check.name.clone()))
        };
        let opinions = summary.opinions.items.iter();
        let requested = opinions.filter(|(_, opinion)| *opinion == Opinion::ChangesRequested);
        Some(Self {
            method,
            commit: summary.commit.clone(),
            base: summary.base.clone(),
            commit_count: summary.commit_count?,
            failed: checks(Outcome::Failed),
            held: checks(Outcome::Held),
            running: checks(Outcome::Pending),
            has_checks: !summary.checks.items.is_empty(),
            more_checks: summary.checks.is_cut,
            unread_failures: summary.unread_failures,
            requested: sorted(requested.map(|(reviewer, _)| reviewer.clone())),
            unresolved: summary.unresolved,
            more_threads: summary.more_threads,
            left,
        })
    }
}

/// GitHub may tell them in any order.
fn sorted(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

/// What came of it.
pub(crate) enum Ending {
    /// `gh` says so. Only what GitHub tells afterwards is certain.
    Done,
    /// Nothing was written. What was seen instead, with what is left in the folder.
    Changed(Box<Looked>, Option<Left>),
    Failed(Trouble),
    Unclear,
}

pub(crate) fn merge(
    read: Ask<'_>,
    write: Ask<'_>,
    pull: &PullRef,
    agreed: &Terms,
    left: impl FnOnce() -> Option<Left>,
) -> Ending {
    let left = left();
    let looked = look(read, pull);
    let content = looked.result.as_ref().ok();
    let terms = content.and_then(|content| Terms::of(content, agreed.method, left.clone()));
    if terms.as_ref() != Some(agreed) {
        return Ending::Changed(Box::new(looked), left);
    }
    let method = match agreed.method {
        Method::Merge => "--merge",
        Method::Squash => "--squash",
        Method::Rebase => "--rebase",
    };
    // It refuses what the rules of the base branch do not allow, which the API would do for some.
    ending(write(&[
        "pr",
        "merge",
        &pull.number.to_string(),
        "--repo",
        &repository(pull),
        method,
        "--match-head-commit",
        &agreed.commit,
    ]))
}

pub(crate) fn end_draft(read: Ask<'_>, write: Ask<'_>, pull: &PullRef) -> Ending {
    let looked = look(read, pull);
    let content = looked.result.as_ref().ok();
    if !content.is_some_and(|content| content.summary.merging.can_end_draft()) {
        return Ending::Changed(Box::new(looked), None);
    }
    let number = pull.number.to_string();
    ending(write(&[
        "pr",
        "ready",
        &number,
        "--repo",
        &repository(pull),
    ]))
}

fn repository(pull: &PullRef) -> String {
    format!("{}/{}", pull.host, pull.repository)
}

fn ending(written: Result<Output, Trouble>) -> Ending {
    match written.and_then(Output::answer) {
        Ok(_) => Ending::Done,
        Err(Trouble::NoAnswer(said)) if !is_refusal(&said) => Ending::Unclear,
        Err(trouble) => Ending::Failed(trouble),
    }
}

/// Whether `gh` or GitHub said no. After anything else, such as a lost connection or an error of
/// GitHub's own, it may be done.
fn is_refusal(said: &str) -> bool {
    said.contains("is not mergeable") || (said.contains("GraphQL: ") && !is_own_error(said))
}

/// Whether something failed in GitHub itself.
pub(super) fn is_own_error(said: &str) -> bool {
    let errors = ["Something went wrong", "timeout", "timed out"];
    errors.iter().any(|error| said.contains(error))
}

#[cfg(test)]
mod tests;
