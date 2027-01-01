// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Small pictures of the images in the chat. The host is asked for one at a time, as the connection
//! may be slow, and what came is kept for the next time that it is seen.

use std::collections::VecDeque;

use redshift_protocol::message::{Bytes, FromScreen};

/// Bytes of pictures that are kept.
const MOST: usize = 16 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    session: String,
    path: String,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Does {
    Ask(FromScreen),
    Show { path: String, data: Vec<u8> },
}

#[derive(Default)]
pub(crate) struct Pictures {
    /// The last was seen last, and is asked for first.
    wanted: Vec<Wanted>,
    asked: Option<Wanted>,
    /// The last was shown last. A file never changes, as each has a name of its own.
    kept: VecDeque<(String, Vec<u8>)>,
}

impl Pictures {
    /// The user sees the image at `path`.
    pub(crate) fn want(&mut self, session: String, path: String, can_ask: bool) -> Option<Does> {
        if let Some(index) = self.kept.iter().position(|(kept, _)| *kept == path) {
            let (path, data) = self.kept.remove(index)?;
            self.kept.push_back((path.clone(), data.clone()));
            return Some(Does::Show { path, data });
        }
        if self.asked.as_ref().is_none_or(|asked| asked.path != path) {
            self.wanted.retain(|wanted| wanted.path != path);
            self.wanted.push(Wanted { session, path });
        }
        self.ask(can_ask)
    }

    /// The host answered. What it does not have is asked for again once the user sees it again.
    pub(crate) fn came(&mut self, path: String, data: Option<Bytes>) -> Vec<Does> {
        self.asked.take_if(|asked| asked.path == path);
        let shows = data.map(|Bytes(data)| {
            self.keep(path.clone(), data.clone());
            Does::Show { path, data }
        });
        shows.into_iter().chain(self.ask(true)).collect()
    }

    /// There is a new connection, which knows nothing of what was asked before.
    pub(crate) fn again(&mut self) -> Option<Does> {
        self.wanted.extend(self.asked.take());
        self.ask(true)
    }

    fn ask(&mut self, can_ask: bool) -> Option<Does> {
        if !can_ask || self.asked.is_some() {
            return None;
        }
        let next = self.wanted.pop()?;
        self.asked = Some(next.clone());
        let Wanted { session, path } = next;
        Some(Does::Ask(FromScreen::AskPicture { session, path }))
    }

    fn keep(&mut self, path: String, data: Vec<u8>) {
        self.kept.push_back((path, data));
        let size = |kept: &VecDeque<(String, Vec<u8>)>| {
            kept.iter().map(|(_, data)| data.len()).sum::<usize>()
        };
        while size(&self.kept) > MOST {
            self.kept.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(path: &str) -> Does {
        let (session, path) = ("s".into(), path.into());
        Does::Ask(FromScreen::AskPicture { session, path })
    }

    fn shows(path: &str, data: &[u8]) -> Does {
        let (path, data) = (path.into(), data.into());
        Does::Show { path, data }
    }

    fn want(pictures: &mut Pictures, path: &str) -> Option<Does> {
        pictures.want("s".into(), path.into(), true)
    }

    fn came(pictures: &mut Pictures, path: &str, data: Option<&[u8]>) -> Vec<Does> {
        pictures.came(path.into(), data.map(|data| Bytes(data.into())))
    }

    #[test]
    fn one_is_asked_for_at_a_time_and_what_was_seen_last_comes_first() {
        let mut all = Pictures::default();
        assert_eq!(want(&mut all, "1"), Some(asks("1")));
        for path in ["2", "3", "1", "2", "4", "3"] {
            assert_eq!(want(&mut all, path), None, "{path}");
        }
        for (path, next) in [("1", "3"), ("3", "4"), ("4", "2")] {
            let expected = [shows(path, b"x"), asks(next)];
            assert_eq!(came(&mut all, path, Some(b"x")), expected);
        }
        assert_eq!(came(&mut all, "2", Some(b"x")), [shows("2", b"x")]);
        assert_eq!(want(&mut all, "1"), Some(shows("1", b"x")), "it is kept");
    }

    #[test]
    fn what_the_host_does_not_have_holds_up_no_other_and_is_asked_for_again() {
        let mut all = Pictures::default();
        want(&mut all, "1");
        want(&mut all, "2");
        assert_eq!(came(&mut all, "1", None), [asks("2")]);
        assert_eq!(came(&mut all, "2", None), []);
        assert_eq!(want(&mut all, "1"), Some(asks("1")));
    }

    #[test]
    fn a_new_connection_is_asked_for_what_the_last_one_did_not_answer() {
        let mut all = Pictures::default();
        assert_eq!(all.want("s".into(), "1".into(), false), None);
        assert_eq!(all.again(), Some(asks("1")));
        want(&mut all, "2");
        assert_eq!(all.again(), Some(asks("1")));
        assert_eq!(
            came(&mut all, "1", Some(b"x")),
            [shows("1", b"x"), asks("2")]
        );
    }

    #[test]
    fn those_that_were_shown_longest_ago_go_first_when_there_are_too_many() {
        let mut all = Pictures::default();
        let data = vec![0; MOST / 3];
        for path in ["1", "2", "3"] {
            want(&mut all, path);
            came(&mut all, path, Some(&data));
        }
        assert!(matches!(want(&mut all, "1"), Some(Does::Show { .. })));
        want(&mut all, "4");
        came(&mut all, "4", Some(&data));
        for path in ["1", "3", "4"] {
            assert!(matches!(want(&mut all, path), Some(Does::Show { .. })));
        }
        assert_eq!(want(&mut all, "2"), Some(asks("2")));
    }
}
