// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the host wants to know from the user.

use redshift_protocol::message::{Answer, FromScreen};

/// The questions of one host.
#[derive(Default)]
pub struct Asking {
    /// The last one, until it is answered. It comes again with a new connection.
    asked: Option<String>,
}

impl Asking {
    /// Returns whether the question is to be put to the user.
    pub fn came(&mut self, id: &str) -> bool {
        let is_new = self.asked.as_deref() != Some(id);
        if is_new {
            self.asked = Some(id.to_owned());
        }
        is_new
    }

    /// Its dialog is about to open. If it may not, this is what the host is told instead.
    pub fn refuse(&mut self, id: &str, may_open: bool) -> Option<FromScreen> {
        (!may_open).then(|| {
            self.asked = None;
            FromScreen::Unasked { id: id.to_owned() }
        })
    }

    pub fn answered(&mut self, id: String, answer: Answer) -> FromScreen {
        self.asked = None;
        FromScreen::Answered { id, answer }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_that_comes_again_is_put_once() {
        let mut asking = Asking::default();
        assert!(asking.came("1"));
        assert_eq!(asking.refuse("1", true), None);
        assert!(!asking.came("1"), "the connection is new");
        let answer = asking.answered("1".into(), Answer::Confirmed);
        let expected = FromScreen::Answered {
            id: "1".into(),
            answer: Answer::Confirmed,
        };
        assert_eq!(answer, expected);
        assert!(asking.came("1") && asking.came("2"));
    }

    #[test]
    fn what_may_not_open_can_come_again() {
        let mut asking = Asking::default();
        assert!(asking.came("1"));
        let unasked = Some(FromScreen::Unasked { id: "1".into() });
        assert_eq!(asking.refuse("1", false), unasked);
        assert!(asking.came("1"), "the user may stay after all");
    }
}
