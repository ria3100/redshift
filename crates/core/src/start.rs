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
    /// The owner of the repository its branch is in, if that is a fork.
    pub fork: Option<String>,
}

impl PullStart {
    pub fn url(&self) -> String {
        format!(
            "https://{}/{}/pull/{}",
            self.host, self.repository, self.number
        )
    }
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
            self.is_own || self.can_write && self.lets_others_push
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

    #[test]
    fn only_what_someone_else_wrote_in_a_fork_needs_agreement() {
        let own = Origin {
            ended: None,
            is_fork: false,
            is_own: true,
            can_write: true,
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
        let told = [own, colleague, own_fork, stranger, open, reader]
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
            lets_others_push: false,
        };
        assert!(origin(None).can_begin());
        assert!(!origin(Some(Ended::Merged)).can_begin());
        assert!(!origin(Some(Ended::Closed)).can_begin());
    }
}
