// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is being typed in a message that can be completed: `@` and a part of a bot's or a file's
//! name, or `/` and a part of a command.

/// From `start` to the insertion point. After its first character comes the part of the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Typed {
    pub is_command: bool,
    /// In UTF-16.
    pub start: usize,
    /// Before a file's name: the agent sees a mention only after a space.
    pub needs_space: bool,
}

/// `before` is the text up to the insertion point. Nothing is selected there, and no input method
/// composes a text. Looks at single code points: a mark that combines with an `@` or a space is too
/// rare there to rely on another crate for it.
pub fn typed(before: &str) -> Option<Typed> {
    let word_start = before
        .char_indices()
        .rfind(|(_, c)| c.is_whitespace())
        .map_or(0, |(at, space)| at + space.len_utf8());
    let word = &before[word_start..];
    if word_start == 0 && word.starts_with('/') {
        return Some(Typed {
            is_command: true,
            start: 0,
            needs_space: false,
        });
    }
    let (ahead, _) = word.rsplit_once('@')?;
    // Not in an address; Japanese has no space before it.
    if ahead.ends_with(|c: char| c.is_ascii()) {
        return None;
    }
    Some(Typed {
        is_command: false,
        start: utf16_len(&before[..word_start + ahead.len()]),
        needs_space: !ahead.is_empty(),
    })
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `|` is the insertion point. What is typed, where it starts, and whether a space is needed.
    fn at(marked: &str) -> Option<(String, usize, bool)> {
        let (before, _) = marked.split_once('|').unwrap();
        let typed = typed(before)?;
        let units: Vec<_> = before.encode_utf16().skip(typed.start).collect();
        let what = String::from_utf16(&units).unwrap();
        assert_eq!(typed.is_command, what.starts_with('/'), "{marked:?}");
        Some((what, typed.start, typed.needs_space))
    }

    fn check(cases: &[(&str, &str, usize, bool)]) {
        for (marked, what, start, needs_space) in cases {
            let expected = Some(((*what).to_owned(), *start, *needs_space));
            assert_eq!(at(marked), expected, "{marked:?}");
        }
    }

    fn check_none(cases: &[&str]) {
        for marked in cases {
            assert_eq!(at(marked), None, "{marked:?}");
        }
    }

    #[test]
    fn a_command_is_typed_only_at_the_start_of_the_text() {
        check(&[
            ("/|", "/", 0, false),
            ("/comp|", "/comp", 0, false),
            ("/co|mp", "/co", 0, false),
            ("//|", "//", 0, false),
            ("/圧縮|", "/圧縮", 0, false),
            // It stays one with an `@` in it.
            ("/a@b|", "/a@b", 0, false),
            ("/あ@b|", "/あ@b", 0, false),
        ]);
        check_none(&[
            "|/comp",
            " /comp|",
            "\n/comp|",
            "see /comp|",
            "a/comp|",
            "/comp |",
            "/comp a|",
        ]);
    }

    #[test]
    fn a_name_is_typed_after_the_last_at_sign_of_a_word() {
        check(&[
            ("@|", "@", 0, false),
            ("@src/ma|", "@src/ma", 0, false),
            ("@sr|c/main", "@sr", 0, false),
            ("see @a|", "@a", 4, false),
            ("see\n@a|", "@a", 4, false),
            ("see\r\n@a|", "@a", 5, false),
            ("see\t@a|", "@a", 4, false),
            ("@a @b|", "@b", 3, false),
            ("@名前|", "@名前", 0, false),
            ("@@あ@b|", "@b", 3, true),
            ("a/あ@b|", "@b", 3, true),
        ]);
        check_none(&["|", "a|", "|@a", "@a |", "@a b|", "@a\n|"]);
    }

    #[test]
    fn an_address_is_no_name() {
        check_none(&["a@b|", "1@|", "(@a|", "\"@a|", "@@|", "@a@b|", "あ@a@b|"]);
    }

    #[test]
    fn japanese_has_no_space_before_a_name_but_the_agent_needs_one() {
        check(&[
            ("見て@a|", "@a", 2, true),
            ("これ、@|", "@", 3, true),
            ("（@a|", "@a", 1, true),
            // A space of full width is one, too.
            ("見て\u{3000}@a|", "@a", 3, false),
            ("見て\u{a0}@a|", "@a", 3, false),
            // This one has no width, and is none.
            ("a\u{200b}@a|", "@a", 2, true),
        ]);
    }

    #[test]
    fn positions_are_in_utf_16() {
        check(&[
            ("😀@a|", "@a", 2, true),
            ("😀 @a|", "@a", 3, false),
            ("👨\u{200d}👩\u{200d}👧@a|", "@a", 8, true),
            ("🇯🇵@😀b|", "@😀b", 4, true),
            ("か\u{3099}@a|", "@a", 2, true),
            ("e\u{301}@a|", "@a", 2, true),
            ("/😀|", "/😀", 0, false),
        ]);
    }
}
