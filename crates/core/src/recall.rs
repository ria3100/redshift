// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Going through what the user said in a conversation, to say it again. Messages with the same words
//! one after another count as one, and those without words are passed over. Files, comments and
//! quotes that went with a message do not come back.

use crate::errand::Said;
use crate::timeline::Item;
use crate::workspace::words_of;

/// A message that was brought back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recalled {
    /// Its position in the conversation.
    at: usize,
    pub said: Said,
}

impl Recalled {
    /// The last message.
    pub fn last(items: &[Item]) -> Option<Self> {
        (0..items.len()).rev().find_map(|at| Self::of(items, at))
    }

    /// The one before it.
    pub fn earlier(&self, items: &[Item]) -> Option<Self> {
        let mut others = (0..self.place(items)?).rev();
        others.find_map(|at| self.other(items, at))
    }

    /// The one after it.
    pub fn later(&self, items: &[Item]) -> Option<Self> {
        let mut others = self.place(items)? + 1..items.len();
        others.find_map(|at| self.other(items, at))
    }

    pub fn is_in(&self, items: &[Item]) -> bool {
        self.place(items).is_some()
    }

    fn of(items: &[Item], at: usize) -> Option<Self> {
        let Item::User {
            text,
            mentions,
            quotes,
            ..
        } = items.get(at)?
        else {
            return None;
        };
        let said = Said::new(words_of(text, quotes.as_deref()), mentions.clone());
        (!said.text.is_empty()).then_some(Self { at, said })
    }

    fn other(&self, items: &[Item], at: usize) -> Option<Self> {
        Self::of(items, at).filter(|other| other.said.text != self.said.text)
    }

    /// Where it is now: the user may have started over since.
    fn place(&self, items: &[Item]) -> Option<usize> {
        let is_it = |at: &usize| {
            Self::of(items, *at).is_some_and(|other| other.said.text == self.said.text)
        };
        let is_there = Some(self.at).filter(is_it);
        is_there.or_else(|| (0..items.len()).rev().find(is_it))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Reason;
    use crate::workspace::{Comment, Side, message_with};

    fn text(recalled: Option<&Recalled>) -> Option<&str> {
        recalled.map(|recalled| &*recalled.said.text)
    }

    #[test]
    fn it_goes_through_what_the_user_said_and_nothing_else() {
        let comment = Comment {
            id: "c".into(),
            path: "a.rs".into(),
            side: Side::New,
            first: 1,
            last: 1,
            excerpt: "x".into(),
            is_outdated: false,
            text: "why?".into(),
            mentions: Vec::new(),
        };
        let with_comment = |text| {
            let (said, _) = message_with(
                Said::new(text, Vec::new()),
                std::slice::from_ref(&comment),
                &[],
            );
            Item::user(said.text)
        };
        let items = [
            Item::user("one"),
            Item::Assistant { text: "yes".into() },
            Item::user("two"),
            Item::App {
                text: "go on".into(),
                reason: Reason::Limit,
            },
            Item::user("two"),
            with_comment("three"),
            with_comment(""),
            Item::user(""),
        ];
        let three = Recalled::last(&items);
        assert_eq!(text(three.as_ref()), Some("three"));
        let two = three.as_ref().unwrap().earlier(&items);
        assert_eq!(text(two.as_ref()), Some("two"));
        let one = two.as_ref().unwrap().earlier(&items);
        assert_eq!(text(one.as_ref()), Some("one"));
        let one = one.unwrap();
        assert_eq!(one.earlier(&items), None);
        let two = one.later(&items).unwrap();
        assert_eq!(two.said.text, "two");
        assert_eq!(text(two.later(&items).as_ref()), Some("three"));
        assert_eq!(three.unwrap().later(&items), None);
        assert_eq!(Recalled::last(&items[..0]), None);
    }

    #[test]
    fn one_that_is_gone_from_its_place_is_looked_for() {
        let items = ["one", "two", "three"].map(Item::user);
        let three = Recalled::last(&items).unwrap();
        let since = ["zero", "three", "four", "five"].map(Item::user);
        assert_eq!(text(three.earlier(&since).as_ref()), Some("zero"));
        assert_eq!(text(three.later(&since).as_ref()), Some("four"));
        assert_eq!(three.earlier(&since[2..]), None);
    }

    /// Only what has no quotes on record is cut where they seem to begin.
    #[test]
    fn what_looks_like_a_quote_comes_back_if_the_user_wrote_it() {
        let quotes = [crate::quote::tests::quote("t", "Why?")];
        let (pasted, _) = message_with(Said::new("as in", Vec::new()), &[], &quotes);
        let (said, sent) = message_with(pasted.clone(), &[], &quotes);
        let item = |quotes| Item::User {
            text: said.text.clone(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes,
            point: None,
        };
        let last = |item| Recalled::last(&[item]).unwrap().said.text;
        assert_eq!(last(item(sent)), pasted.text);
        assert_eq!(last(item(None)), "as in");
    }
}
