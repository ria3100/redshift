// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which pull request a session can begin with, and what the user looks for one by.

use serde::{Deserialize, Serialize};

use crate::watch::Ended;

/// A repository on GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    pub host: String,
    /// As in `owner/name`.
    pub repository: String,
}

/// The pull request that a worktree begins with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullStart {
    pub host: String,
    /// As in `owner/name`.
    pub repository: String,
    pub number: u32,
    pub title: String,
    /// The name of its branch on GitHub.
    pub head: String,
    /// The name of the branch it is to be merged into.
    pub base: String,
    /// Where its branch is, if that is another repository.
    pub fork: Option<Fork>,
}

/// The issue that a session began with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub host: String,
    /// As in `owner/name`.
    pub repository: String,
    pub number: u32,
    pub title: String,
}

impl Issue {
    pub fn is_same(&self, other: &Self) -> bool {
        self.number == other.number
            && self.repository == other.repository
            && self.host == other.host
    }

    /// The branch for its work: the number, and the letters and digits of the title.
    pub fn branch(&self) -> String {
        let title: String = (self.title.chars())
            .map(|letter| {
                if letter.is_alphanumeric() {
                    letter
                } else {
                    '-'
                }
            })
            .collect();
        let words: Vec<&str> = title.split('-').filter(|word| !word.is_empty()).collect();
        let name = format!("issue-{}-{}", self.number, words.join("-"));
        let name: String = name.chars().take(MOST_NAME).collect();
        name.trim_end_matches('-').to_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fork {
    /// As in `owner/name`. `None` if it is gone.
    pub repository: Option<String>,
    /// The user may push to the branch.
    pub can_push: bool,
}

/// Characters of a branch's name that a branch of a fork keeps here.
const MOST_NAME: usize = 60;
/// Names tried for a branch of a fork.
const MOST_NAMES: usize = 99;

impl PullStart {
    pub fn url(&self) -> String {
        format!(
            "https://{}/{}/pull/{}",
            self.host, self.repository, self.number
        )
    }

    /// What GitHub calls its latest commit, in the repository it is to be merged into.
    pub fn reference(&self) -> String {
        format!("refs/pull/{}/head", self.number)
    }

    /// What its branch can be called here, the best name first. One of a fork says where it is
    /// from, and leaves the names of the user's own branches free.
    pub fn branches(&self) -> Vec<String> {
        if self.fork.is_none() {
            return vec![self.head.clone()];
        }
        let name = plain(&self.head);
        let flat = format!("pr-{}-{}", self.number, name.replace('/', "-"));
        let more = (2..=MOST_NAMES).map(|n| format!("{flat}-{n}"));
        [format!("pr-{}/{name}", self.number), flat.clone()]
            .into_iter()
            .chain(more)
            .collect()
    }

    /// Whether `branch` here is its branch. Commits come to it from `reference` of the repository
    /// of `owner`, if that is known.
    pub fn is_on(&self, branch: &str, source: Option<(&str, &str)>) -> bool {
        match &self.fork {
            None => branch == self.head,
            Some(_) => source.is_some_and(|(owner, reference)| self.is_from(owner, reference)),
        }
    }

    /// Whether `reference` of the repository of `owner` is what its branch of a fork gets.
    pub fn is_from(&self, owner: &str, reference: &str) -> bool {
        let is_owner = |repository: &str| {
            let (wanted, _) = repository.split_once('/').unwrap_or_default();
            wanted.eq_ignore_ascii_case(owner)
        };
        let fork = (self.fork.as_ref()).and_then(|fork| fork.repository.as_deref());
        reference == self.reference() && is_owner(&self.repository)
            || reference.strip_prefix("refs/heads/") == Some(&self.head)
                && fork.is_some_and(is_owner)
    }
}

/// `name` with only letters, digits and `/._-`, and not too long for a folder.
fn plain(name: &str) -> String {
    let is_kept = |letter: char| letter.is_alphanumeric() || "/._-".contains(letter);
    let name: String = name
        .chars()
        .take(MOST_NAME)
        .map(|letter| if is_kept(letter) { letter } else { '-' })
        .collect();
    // What a cut can leave at the end, and Git takes in no name.
    let name = name.trim_end_matches(['/', '.']);
    name.strip_suffix(".lock").unwrap_or(name).to_owned()
}

/// What the user typed to find one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    /// The latest.
    Any,
    Number(u32),
    Words(String),
    /// The address of something in another repository.
    Elsewhere,
}

impl Wanted {
    /// Takes a number, with or without `#`, an address, and either of them after
    /// `gh pr checkout`. All else is words.
    pub fn read(typed: &str, home: &Home) -> Self {
        let typed = typed.trim();
        if typed.is_empty() {
            return Self::Any;
        }
        let command = ["gh pr checkout ", "gh pr co "];
        let about = command.iter().find_map(|start| typed.strip_prefix(start));
        // What may come after it are options.
        let about = about.and_then(|rest| rest.split_whitespace().next());
        let one = about.unwrap_or(typed);
        let digits = one.strip_prefix('#').unwrap_or(one);
        if let Some(number) = number(digits) {
            return Self::Number(number);
        }
        match address(one) {
            Some((found, number)) if found.is(home) => Self::Number(number),
            Some(_) => Self::Elsewhere,
            None => Self::Words(typed.to_owned()),
        }
    }
}

impl Home {
    /// GitHub does not tell capital letters apart.
    fn is(&self, other: &Self) -> bool {
        self.host.eq_ignore_ascii_case(&other.host)
            && self.repository.eq_ignore_ascii_case(&other.repository)
    }
}

fn number(digits: &str) -> Option<u32> {
    let is_plain = digits.bytes().all(|byte| byte.is_ascii_digit());
    digits.parse().ok().filter(|number| is_plain && *number > 0)
}

/// Of a pull request or an issue, whatever page of it.
fn address(text: &str) -> Option<(Home, u32)> {
    let rest = ["https://", "http://"]
        .iter()
        .find_map(|scheme| text.strip_prefix(scheme))?;
    let path = rest.split(['?', '#']).next()?;
    let mut parts = path.split('/');
    let (host, owner, name) = (parts.next()?, parts.next()?, parts.next()?);
    if !matches!(parts.next()?, "pull" | "issues") {
        return None;
    }
    let home = Home {
        host: host.to_owned(),
        repository: format!("{owner}/{name}"),
    };
    Some((home, number(parts.next()?)?))
}

/// What GitHub says of a pull request that matters for beginning with it.
#[expect(
    clippy::struct_excessive_bools,
    reason = "GitHub tells each of them by itself"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Origin {
    pub ended: Option<Ended>,
    /// Its branch is in another repository than the one it is to be merged into.
    pub is_fork: bool,
    pub is_own: bool,
    /// The user may write to the repository it is to be merged into.
    pub can_write: bool,
    /// The repository with its branch is still there.
    pub has_branch: bool,
    /// Who made it lets those who may write there push to its branch.
    pub lets_others_push: bool,
}

impl Origin {
    pub fn can_begin(&self) -> bool {
        self.ended.is_none()
    }

    /// The setup command and the agent would run what someone else wrote, and nobody who may write
    /// to the repository took that in.
    pub fn needs_agreement(&self) -> bool {
        self.is_fork && !self.is_own
    }

    pub fn can_push(&self) -> bool {
        if self.is_fork {
            self.has_branch && (self.is_own || self.can_write && self.lets_others_push)
        } else {
            self.can_write
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> Home {
        Home {
            host: "github.com".into(),
            repository: "o/r".into(),
        }
    }

    #[test]
    fn the_branch_for_an_issue_has_its_number_and_only_letters_and_digits() {
        let branch = |title: &str| {
            Issue {
                host: "github.com".into(),
                repository: "o/r".into(),
                number: 97,
                title: title.into(),
            }
            .branch()
        };
        assert_eq!(
            branch("Keys do $(rm -rf ~) ../nothing.lock"),
            "issue-97-Keys-do-rm-rf-nothing-lock"
        );
        assert_eq!(
            branch("矢印キーで`選べない`"),
            "issue-97-矢印キーで-選べない"
        );
        assert_eq!(branch("?!"), "issue-97");
        let long = branch(&"word ".repeat(40));
        assert!(long.len() <= MOST_NAME && !long.ends_with('-'), "{long}");
    }

    #[test]
    fn what_is_typed_is_a_number_an_address_or_words() {
        let words = |text: &str| Wanted::Words(text.to_owned());
        let cases = [
            ("  ", Wanted::Any),
            ("12", Wanted::Number(12)),
            (" #12 ", Wanted::Number(12)),
            ("https://github.com/o/r/pull/12", Wanted::Number(12)),
            (
                "https://GitHub.com/O/R/pull/12/files?w=1",
                Wanted::Number(12),
            ),
            (
                "https://github.com/o/r/pull/12#discussion_r1",
                Wanted::Number(12),
            ),
            ("https://github.com/o/r/issues/12", Wanted::Number(12)),
            ("gh pr checkout 12", Wanted::Number(12)),
            ("gh pr co 12 --force", Wanted::Number(12)),
            (
                "gh pr checkout https://github.com/o/r/pull/12",
                Wanted::Number(12),
            ),
            ("https://github.com/o/other/pull/12", Wanted::Elsewhere),
            ("https://example.com/o/r/pull/12", Wanted::Elsewhere),
            ("0", words("0")),
            ("+12", words("+12")),
            ("99999999999", words("99999999999")),
            ("12 monkeys", words("12 monkeys")),
            ("https://github.com/o/r", words("https://github.com/o/r")),
            ("gh pr checkout", words("gh pr checkout")),
        ];
        for (typed, wanted) in cases {
            assert_eq!(Wanted::read(typed, &home()), wanted, "{typed}");
        }
    }

    fn foreign(head: &str) -> PullStart {
        PullStart {
            host: "github.com".into(),
            repository: "o/r".into(),
            number: 123,
            title: "Fix the keys".into(),
            head: head.into(),
            base: "main".into(),
            fork: Some(Fork {
                repository: Some("guest/r".into()),
                can_push: true,
            }),
        }
    }

    #[test]
    fn a_branch_of_a_fork_is_called_after_the_pull_request() {
        let long = "k".repeat(200);
        let cases = [
            ("keys", "pr-123/keys"),
            ("main", "pr-123/main"),
            ("fix/keys", "pr-123/fix/keys"),
            ("-rf", "pr-123/-rf"),
            ("鍵", "pr-123/鍵"),
            ("a$(x)`b`", "pr-123/a--x--b-"),
            (&long, &format!("pr-123/{}", "k".repeat(60))),
            (
                &format!("{}.lock2", "k".repeat(55)),
                &format!("pr-123/{}", "k".repeat(55)),
            ),
            (
                &format!("{}/more", "k".repeat(59)),
                &format!("pr-123/{}", "k".repeat(59)),
            ),
        ];
        for (head, name) in cases {
            assert_eq!(foreign(head).branches()[0], name);
        }
        let names = foreign("fix/keys").branches();
        assert_eq!(names[1..3], ["pr-123-fix-keys", "pr-123-fix-keys-2"]);
        let own = PullStart {
            fork: None,
            ..foreign("fix/keys")
        };
        assert_eq!(own.branches(), ["fix/keys"]);
    }

    #[test]
    fn a_branch_of_a_fork_is_known_by_its_source() {
        let pull = foreign("keys");
        let is_on = |owner, reference| pull.is_on("any", Some((owner, reference)));
        assert!(is_on("Guest", "refs/heads/keys"));
        assert!(is_on("o", "refs/pull/123/head"));
        assert!(!is_on("o", "refs/heads/keys"), "the user's own");
        assert!(!is_on("guest", "refs/heads/keys-2"));
        assert!(!is_on("o", "refs/pull/12/head"));
        assert!(!pull.is_on("keys", None));
        let own = PullStart { fork: None, ..pull };
        assert!(own.is_on("keys", None));
    }

    #[test]
    fn only_what_someone_else_wrote_in_a_fork_needs_agreement() {
        let own = Origin {
            ended: None,
            is_fork: false,
            is_own: true,
            can_write: true,
            has_branch: true,
            lets_others_push: false,
        };
        let colleague = Origin {
            is_own: false,
            ..own
        };
        let own_fork = Origin {
            is_fork: true,
            can_write: false,
            ..own
        };
        let stranger = Origin {
            is_own: false,
            is_fork: true,
            ..own
        };
        let open = Origin {
            lets_others_push: true,
            ..stranger
        };
        let reader = Origin {
            can_write: false,
            ..open
        };
        let gone = Origin {
            has_branch: false,
            ..own_fork
        };
        let told = [own, colleague, own_fork, stranger, open, reader, gone]
            .map(|it| (it.needs_agreement(), it.can_push()));
        assert_eq!(
            told,
            [
                (false, true),
                (false, true),
                (false, true),
                (true, false),
                (true, true),
                (true, false),
                (false, false),
            ]
        );
    }

    #[test]
    fn only_an_open_one_can_be_begun_with() {
        let origin = |ended| Origin {
            ended,
            is_fork: false,
            is_own: true,
            can_write: true,
            has_branch: true,
            lets_others_push: false,
        };
        assert!(origin(None).can_begin());
        assert!(!origin(Some(Ended::Merged)).can_begin());
        assert!(!origin(Some(Ended::Closed)).can_begin());
    }
}
