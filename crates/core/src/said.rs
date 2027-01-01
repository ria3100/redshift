// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user said on GitHub from here. It is no request to the agent, unlike what they write on
//! GitHub itself.

use serde::{Deserialize, Serialize};

use crate::pull::{PullRef, ReplyTo};

/// Something the user says about a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Letter {
    pub to: ReplyTo,
    /// It is sent as it is.
    pub text: String,
    /// The comments that were there when the user said it first. The same text in another one of
    /// theirs is this.
    pub known: Vec<String>,
}

impl Letter {
    /// The user says the same again, as it is not known what came of it.
    pub fn is_again(&self, before: &Self) -> bool {
        self.to == before.to && self.text == before.text
    }
}

/// A letter whose comment is not known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Sent {
    letter: Letter,
    /// It was sent before, and may have arrived then.
    is_again: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct About {
    pull: PullRef,
    /// The comments, by GitHub's ID.
    comments: Vec<String>,
    sent: Vec<Sent>,
}

/// By pull request, as several sessions can go by the same one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said(Vec<About>);

impl Said {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn about(&self, pull: &PullRef) -> Option<&About> {
        self.0.iter().find(|about| about.pull.is_same(pull))
    }

    fn about_mut(&mut self, pull: &PullRef) -> Option<&mut About> {
        self.0.iter_mut().find(|about| about.pull.is_same(pull))
    }

    /// To be saved before `letter` is sent, so that its comment is known even after a crash.
    pub fn begin(&mut self, pull: &PullRef, letter: &Letter) {
        if self.about(pull).is_none() {
            self.0.push(About {
                pull: pull.clone(),
                comments: Vec::new(),
                sent: Vec::new(),
            });
        }
        let Some(about) = self.about_mut(pull) else {
            return;
        };
        match about.sent.iter_mut().find(|sent| sent.letter == *letter) {
            Some(before) => before.is_again = true,
            None => about.sent.push(Sent {
                letter: letter.clone(),
                is_again: false,
            }),
        }
    }

    /// `comment` is what the letter became.
    pub fn arrived(&mut self, pull: &PullRef, letter: &Letter, comment: &str) {
        if let Some(about) = self.about_mut(pull) {
            about.sent.retain(|sent| sent.letter != *letter);
            if !about.comments.iter().any(|known| known == comment) {
                about.comments.push(comment.to_owned());
            }
        }
    }

    /// GitHub took nothing this time.
    pub fn failed(&mut self, pull: &PullRef, letter: &Letter) {
        if let Some(about) = self.about_mut(pull) {
            about
                .sent
                .retain(|sent| sent.letter != *letter || sent.is_again);
        }
        self.0
            .retain(|about| !about.comments.is_empty() || !about.sent.is_empty());
    }

    /// Takes in what GitHub has now: `find` returns the comment that a letter became. Returns the
    /// letters that are there.
    pub fn look_for(
        &mut self,
        pull: &PullRef,
        find: impl Fn(&Letter) -> Option<String>,
    ) -> Vec<Letter> {
        let sent = self.about(pull).into_iter().flat_map(|about| &about.sent);
        let found: Vec<_> = sent
            .filter_map(|sent| Some((sent.letter.clone(), find(&sent.letter)?)))
            .collect();
        for (letter, comment) in &found {
            self.arrived(pull, letter, comment);
        }
        found.into_iter().map(|(letter, _)| letter).collect()
    }

    pub fn has(&self, pull: &PullRef, comment: &str) -> bool {
        let about = self.about(pull);
        about.is_some_and(|about| about.comments.iter().any(|known| known == comment))
    }

    /// Forgets the pull requests that no session goes by.
    pub fn keep(&mut self, is_followed: impl Fn(&PullRef) -> bool) {
        self.0.retain(|about| is_followed(&about.pull));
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

    fn letter(text: &str) -> Letter {
        Letter {
            to: ReplyTo::Thread("t".to_owned()),
            text: text.to_owned(),
            known: vec!["1".to_owned()],
        }
    }

    fn waits(said: &Said, pull: &PullRef) -> usize {
        said.about(pull).map_or(0, |about| about.sent.len())
    }

    #[test]
    fn a_comment_is_known_for_every_session_with_the_pull_request() {
        let mut said = Said::default();
        let (here, there) = (pull(1, "a"), pull(1, "b"));
        said.begin(&here, &letter("Yes"));
        assert!(!said.has(&here, "2"));
        said.arrived(&here, &letter("Yes"), "2");
        said.arrived(&here, &letter("Yes"), "2");
        assert!(said.has(&here, "2") && said.has(&there, "2"));
        assert!(!said.has(&pull(2, "a"), "2") && !said.has(&here, "3"));
        assert_eq!(waits(&said, &here), 0);

        let saved = serde_json::to_string(&said).unwrap();
        assert_eq!(serde_json::from_str::<Said>(&saved).unwrap(), said);
        said.keep(|followed| followed.number == 1);
        assert!(!said.is_empty());
        said.keep(|_| false);
        assert!(said.is_empty());
    }

    #[test]
    fn a_letter_waits_until_it_is_clear_what_came_of_it() {
        let (mut said, pull) = (Said::default(), pull(1, "a"));
        said.begin(&pull, &letter("Yes"));
        said.failed(&pull, &letter("Yes"));
        assert!(said.is_empty(), "nothing was written");

        // The second time fails, but the first may still arrive.
        said.begin(&pull, &letter("Yes"));
        said.begin(&pull, &letter("Yes"));
        said.failed(&pull, &letter("Yes"));
        assert_eq!(waits(&said, &pull), 1);
        assert_eq!(said.look_for(&pull, |_| None), []);
        said.begin(&pull, &letter("No"));
        let find = |letter: &Letter| (letter.text == "Yes").then(|| "2".to_owned());
        assert_eq!(said.look_for(&pull, find), [letter("Yes")]);
        assert!(said.has(&pull, "2"));
        assert_eq!(waits(&said, &pull), 1, "the other one");
    }
}
