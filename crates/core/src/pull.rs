// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which pull request belongs to a branch. A branch can have several, and GitHub does not always
//! find one by the branch, so the one that was found is remembered. Also what stands between a pull
//! request and its merge.

use serde::{Deserialize, Serialize};

use crate::watch::Ended;

/// Branches of a session whose pull requests are remembered.
const MOST: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRef {
    pub host: String,
    /// As in `owner/name`.
    pub repository: String,
    pub number: u32,
    /// The branch in the session's folder.
    pub branch: String,
}

impl PullRef {
    pub fn url(&self) -> String {
        format!(
            "https://{}/{}/pull/{}",
            self.host, self.repository, self.number
        )
    }
}

/// One for each branch, the last found at the end.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pulls(Vec<PullRef>);

impl Pulls {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn on(&self, branch: &str) -> Option<&PullRef> {
        self.0.iter().find(|pull| pull.branch == branch)
    }

    /// `pull` takes the place of what its branch had. Returns whether that is new.
    pub fn remember(&mut self, pull: PullRef) -> bool {
        if self.on(&pull.branch) == Some(&pull) {
            return false;
        }
        self.0.retain(|other| other.branch != pull.branch);
        self.0.push(pull);
        let surplus = self.0.len().saturating_sub(MOST);
        self.0.drain(..surplus);
        true
    }
}

/// What GitHub says about merging. It knows rules that it does not tell, so nothing else decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Also if checks that are not required failed or still run.
    Allowed,
    /// The rules of the base branch are not met.
    Blocked,
    /// The rules ask for the latest commit of the base branch.
    Behind,
    Conflicts,
    /// GitHub is still finding out, or said something new.
    Unknown,
}

/// What GitHub is known to wait for, with the names of checks or people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hurdle {
    Failed(Vec<String>),
    /// Checks that were cancelled or wait for a person.
    Held(Vec<String>),
    Running(Vec<String>),
    /// Checks that nothing has begun.
    Missing(Vec<String>),
    ChangesRequested(Vec<String>),
    LacksApproval,
    /// Threads that have to be resolved, at least so many.
    Unresolved(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub ended: Option<Ended>,
    /// GitHub can call a draft ready.
    pub is_draft: bool,
    pub verdict: Verdict,
    /// GitHub did not tell all that it was asked about merging.
    pub is_partial: bool,
    /// The base branch takes changes from a queue only.
    pub has_queue: bool,
    /// Whether the user may write to the repository, if GitHub told.
    pub can_write: Option<bool>,
    pub hurdles: Vec<Hurdle>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    Ended(Ended),
    Draft,
    Ready,
    /// Without a hurdle, GitHub does not tell why.
    Blocked(Vec<Hurdle>),
    Behind,
    Conflicts,
    Checking,
    /// GitHub told too little to say.
    Unclear,
}

impl Facts {
    pub fn standing(&self) -> Standing {
        if let Some(ended) = self.ended {
            return Standing::Ended(ended);
        }
        if self.is_draft {
            return Standing::Draft;
        }
        match self.verdict {
            Verdict::Allowed | Verdict::Unknown if self.is_partial => Standing::Unclear,
            Verdict::Allowed => Standing::Ready,
            Verdict::Blocked => Standing::Blocked(self.hurdles.clone()),
            Verdict::Behind => Standing::Behind,
            Verdict::Conflicts => Standing::Conflicts,
            Verdict::Unknown => Standing::Checking,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull(number: u32, branch: &str) -> PullRef {
        PullRef {
            host: "github.com".to_owned(),
            repository: "o/r".to_owned(),
            number,
            branch: branch.to_owned(),
        }
    }

    #[test]
    fn each_branch_has_its_own() {
        let mut pulls = Pulls::default();
        assert!(pulls.remember(pull(1, "a")) && pulls.remember(pull(2, "b")));
        assert!(!pulls.remember(pull(1, "a")), "it is known");
        assert!(pulls.remember(pull(3, "a")));
        let number = |pulls: &Pulls, branch: &str| pulls.on(branch).map(|pull| pull.number);
        assert_eq!(number(&pulls, "a"), Some(3));
        assert_eq!(number(&pulls, "b"), Some(2));
        for other in 0..16 {
            pulls.remember(pull(other, &format!("c{other}")));
        }
        assert_eq!(number(&pulls, "a"), None, "only so many are kept");
        assert_eq!(number(&pulls, "c0"), Some(0));
    }

    fn facts(verdict: Verdict) -> Facts {
        Facts {
            ended: None,
            is_draft: false,
            verdict,
            is_partial: false,
            has_queue: false,
            can_write: Some(true),
            hurdles: vec![Hurdle::LacksApproval],
        }
    }

    #[test]
    fn github_decides_whether_it_can_be_merged() {
        let blocked = Standing::Blocked(vec![Hurdle::LacksApproval]);
        for (verdict, standing) in [
            (Verdict::Allowed, Standing::Ready),
            (Verdict::Blocked, blocked),
            (Verdict::Behind, Standing::Behind),
            (Verdict::Conflicts, Standing::Conflicts),
            (Verdict::Unknown, Standing::Checking),
        ] {
            let mut facts = facts(verdict);
            assert_eq!(facts.standing(), standing);
            facts.is_partial = true;
            let is_certain = !matches!(verdict, Verdict::Allowed | Verdict::Unknown);
            let partly = if is_certain {
                standing
            } else {
                Standing::Unclear
            };
            assert_eq!(facts.standing(), partly);
            // GitHub can call a draft ready to merge.
            facts.is_draft = true;
            assert_eq!(facts.standing(), Standing::Draft);
            facts.ended = Some(Ended::Merged);
            assert_eq!(facts.standing(), Standing::Ended(Ended::Merged));
        }
    }
}
