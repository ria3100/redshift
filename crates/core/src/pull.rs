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

    /// Whatever the branches are called here.
    pub fn is_same(&self, other: &Self) -> bool {
        self.number == other.number
            && self.repository == other.repository
            && self.host == other.host
    }
}

/// Where the user says something about a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "camelCase")]
pub enum ReplyTo {
    /// A comment on the whole.
    Pull,
    /// A thread of a review, by its ID on GitHub.
    Thread(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullState {
    Draft,
    Open,
    Merged,
    Closed,
}

impl PullState {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Draft | Self::Open)
    }
}

/// What GitHub said of a pull request the last time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastSeen {
    pub title: String,
    pub state: PullState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Remembered {
    #[serde(flatten)]
    pull: PullRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_seen: Option<LastSeen>,
}

/// One for each branch, the last found at the end.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pulls(Vec<Remembered>);

impl Pulls {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn on(&self, branch: &str) -> Option<&PullRef> {
        self.last_seen_on(branch).map(|(pull, _)| pull)
    }

    /// The one of `branch`, and how it was, if that is known.
    pub fn last_seen_on(&self, branch: &str) -> Option<(&PullRef, Option<&LastSeen>)> {
        let found = self.0.iter().find(|known| known.pull.branch == branch)?;
        Some((&found.pull, found.last_seen.as_ref()))
    }

    pub fn has(&self, host: &str, repository: &str, number: u32) -> bool {
        self.0.iter().any(|Remembered { pull, .. }| {
            pull.host == host && pull.repository == repository && pull.number == number
        })
    }

    /// `pull` takes the place of what its branch had. Returns whether that is new.
    pub fn remember(&mut self, pull: PullRef) -> bool {
        if self.on(&pull.branch) == Some(&pull) {
            return false;
        }
        self.0.retain(|other| other.pull.branch != pull.branch);
        self.0.push(Remembered {
            pull,
            last_seen: None,
        });
        let surplus = self.0.len().saturating_sub(MOST);
        self.0.drain(..surplus);
        true
    }

    /// Keeps how `pull` is, wherever it is remembered. Returns whether that is new.
    pub fn see(&mut self, pull: &PullRef, now: &LastSeen) -> bool {
        self.see_if(pull, now, |_| true)
    }

    /// The same, but only where it was `before` until now: what was heard meanwhile is newer.
    pub fn see_after(&mut self, pull: &PullRef, before: Option<&LastSeen>, now: &LastSeen) -> bool {
        self.see_if(pull, now, |seen| seen == before)
    }

    fn see_if(
        &mut self,
        pull: &PullRef,
        now: &LastSeen,
        may: impl Fn(Option<&LastSeen>) -> bool,
    ) -> bool {
        let mut is_new = false;
        for known in &mut self.0 {
            let seen = known.last_seen.as_ref();
            if known.pull.is_same(pull) && seen != Some(now) && may(seen) {
                known.last_seen = Some(now.clone());
                is_new = true;
            }
        }
        is_new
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

impl Hurdle {
    /// A required check has not passed.
    fn is_check(&self) -> bool {
        matches!(
            self,
            Self::Failed(_) | Self::Held(_) | Self::Running(_) | Self::Missing(_)
        )
    }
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
    pub rights: Rights,
    pub hurdles: Vec<Hurdle>,
}

/// What the user is to the repository and the pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rights {
    /// Whether they may write to the repository, if GitHub told.
    pub can_write: Option<bool>,
    /// They made the pull request.
    pub is_author: bool,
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
            Verdict::Allowed => {
                let checks = self.hurdles.iter().filter(|hurdle| hurdle.is_check());
                let checks: Vec<_> = checks.cloned().collect();
                // GitHub may let some people merge in spite of them.
                if checks.is_empty() {
                    Standing::Ready
                } else {
                    Standing::Blocked(checks)
                }
            }
            Verdict::Blocked => Standing::Blocked(self.hurdles.clone()),
            Verdict::Behind => Standing::Behind,
            Verdict::Conflicts => Standing::Conflicts,
            Verdict::Unknown => Standing::Checking,
        }
    }

    /// Whether the user can merge it from here. A queue can only be used on GitHub.
    pub fn can_merge(&self) -> bool {
        self.standing() == Standing::Ready && !self.has_queue && self.rights.can_write == Some(true)
    }

    /// Whether the user can say that it is no draft any more.
    pub fn can_end_draft(&self) -> bool {
        self.standing() == Standing::Draft
            && (self.rights.is_author || self.rights.can_write == Some(true))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    /// With a commit that joins the branches.
    Merge,
    /// As one commit.
    Squash,
    Rebase,
}

impl Method {
    pub const ALL: [Self; 3] = [Self::Merge, Self::Squash, Self::Rebase];
}

/// How a pull request may be merged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Methods {
    pub allowed: Vec<Method>,
    /// Chosen at first.
    pub preferred: Option<Method>,
}

impl Methods {
    /// Those that the repository and each rule of the branch allow. A `linear` history has no
    /// commits that join branches.
    pub fn new(
        repository: &[Method],
        rules: &[Vec<Method>],
        linear: bool,
        preferred: Option<Method>,
    ) -> Self {
        let mut allowed = Method::ALL.to_vec();
        allowed.retain(|method| {
            repository.contains(method)
                && rules.iter().all(|rule| rule.contains(method))
                && !(linear && *method == Method::Merge)
        });
        let preferred = preferred.filter(|method| allowed.contains(method));
        Self {
            preferred: preferred.or_else(|| allowed.first().copied()),
            allowed,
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
            rights: Rights {
                can_write: Some(true),
                is_author: false,
            },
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

    #[test]
    fn only_what_github_allows_can_be_merged() {
        let ready = facts(Verdict::Allowed);
        assert!(ready.can_merge());
        for verdict in [
            Verdict::Blocked,
            Verdict::Behind,
            Verdict::Conflicts,
            Verdict::Unknown,
        ] {
            assert!(!facts(verdict).can_merge(), "{verdict:?}");
        }
        let changes: [fn(&mut Facts); 7] = [
            |it| it.is_draft = true,
            |it| it.ended = Some(Ended::Merged),
            |it| it.ended = Some(Ended::Closed),
            |it| it.is_partial = true,
            |it| it.has_queue = true,
            |it| it.rights.can_write = Some(false),
            |it| it.rights.can_write = None,
        ];
        for (at, change) in changes.iter().enumerate() {
            let mut facts = ready.clone();
            change(&mut facts);
            assert!(!facts.can_merge(), "{at}");
        }
    }

    #[test]
    fn a_required_check_that_has_not_passed_is_in_the_way_whatever_github_says() {
        let names = || vec!["test".to_owned()];
        for hurdle in [
            Hurdle::Failed(names()),
            Hurdle::Held(names()),
            Hurdle::Running(names()),
            Hurdle::Missing(names()),
        ] {
            let mut facts = facts(Verdict::Allowed);
            facts.hurdles.push(hurdle.clone());
            assert!(!facts.can_merge(), "{hurdle:?}");
            assert_eq!(facts.standing(), Standing::Blocked(vec![hurdle]));
        }
    }

    #[test]
    fn its_author_and_who_can_write_may_end_a_draft() {
        for (can_write, is_author, may) in [
            (Some(true), false, true),
            (Some(false), true, true),
            (None, true, true),
            (Some(false), false, false),
            (None, false, false),
        ] {
            let mut facts = facts(Verdict::Blocked);
            facts.rights = Rights {
                can_write,
                is_author,
            };
            assert!(!facts.can_end_draft(), "it is none");
            facts.is_draft = true;
            assert_eq!(facts.can_end_draft(), may);
            facts.ended = Some(Ended::Closed);
            assert!(!facts.can_end_draft());
        }
    }

    #[test]
    fn a_method_has_to_be_allowed_everywhere() {
        use Method::{Merge, Rebase, Squash};
        let all = Method::ALL;
        for (repository, rules, linear, preferred, allowed, first) in [
            (
                &all[..],
                vec![],
                false,
                Some(Squash),
                &all[..],
                Some(Squash),
            ),
            (
                &all,
                vec![],
                true,
                Some(Merge),
                &[Squash, Rebase],
                Some(Squash),
            ),
            (
                &all,
                vec![vec![Merge, Rebase], vec![Rebase]],
                false,
                None,
                &[Rebase],
                Some(Rebase),
            ),
            (&[Merge], vec![vec![Squash]], false, Some(Merge), &[], None),
            (
                &[Rebase, Merge],
                vec![],
                false,
                Some(Squash),
                &[Merge, Rebase],
                Some(Merge),
            ),
        ] {
            let methods = Methods::new(repository, &rules, linear, preferred);
            assert_eq!(methods.allowed, allowed);
            assert_eq!(methods.preferred, first);
        }
    }

    #[test]
    fn how_it_was_is_kept_with_it() {
        let saved = r#"[{"host":"github.com","repository":"o/r","number":1,"branch":"a"}]"#;
        let mut pulls: Pulls = serde_json::from_str(saved).unwrap();
        assert_eq!(pulls.last_seen_on("a"), Some((&pull(1, "a"), None)));
        assert_eq!(serde_json::to_string(&pulls).unwrap(), saved);
        let now = LastSeen {
            title: "Add zip".to_owned(),
            state: PullState::Merged,
        };
        assert!(pulls.see(&pull(1, "a"), &now));
        assert!(!pulls.see(&pull(1, "a"), &now), "it is known");
        assert!(!pulls.see(&pull(2, "a"), &now), "it is another one");
        let old = LastSeen {
            state: PullState::Open,
            ..now.clone()
        };
        assert!(!pulls.see_after(&pull(1, "b"), None, &old), "asked before");
        assert!(pulls.see_after(&pull(1, "b"), Some(&now), &old));
        assert!(pulls.see(&pull(1, "a"), &now));
        assert!(!pulls.remember(pull(1, "a")));
        let saved = serde_json::to_string(&pulls).unwrap();
        let pulls: Pulls = serde_json::from_str(&saved).unwrap();
        assert_eq!(pulls.last_seen_on("a"), Some((&pull(1, "a"), Some(&now))));
    }
}
