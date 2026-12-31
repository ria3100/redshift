// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which pull request belongs to a branch. A branch can have several, and GitHub does not always
//! find one by the branch, so the one that was found is remembered.

use serde::{Deserialize, Serialize};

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
}
