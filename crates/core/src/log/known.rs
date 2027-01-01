// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which lines of a file are as an [`Entry`](super::Entry) writes them. Anything can have changed the
//! file since, and what is read from it may go to where everyone can read it.

/// Characters of a word from the code.
const MOST: usize = 80;
/// As [`stamp`](super::entry::stamp) writes it, with `0` for any digit.
const TIME: &str = "0000-00-00T00:00:00.000Z";

#[derive(Clone, Copy)]
enum Value {
    Number,
    /// Whole, or below zero.
    Code,
    Seconds,
    Flag,
    Version,
    /// Words from the code, joined.
    Word,
    Tag,
    Spot,
    /// In quotes, up to the end of the line.
    Said,
}

use Value::{Code, Flag, Number, Said, Seconds, Spot, Tag, Version, Word};

/// A name and its value, and whether it is always there.
type Field = (&'static str, Value, bool);

const KIND: Field = ("kind", Word, true);
const ERRNO: Field = ("errno", Code, false);

/// What comes after the first word of an entry, in this order.
fn fields(name: &str) -> Option<&'static [Field]> {
    Some(match name {
        "began" => &[("version", Version, true), ("macos", Version, true)],
        "vanished" | "ended" | "day-is-full" => &[],
        "failed" => &[KIND, ERRNO],
        "panicked" => &[("at", Spot, false), ("said", Said, false)],
        "save-failed" => &[("what", Word, true), KIND, ERRNO],
        "could-not" => &[("what", Word, true), ("kind", Word, false), ERRNO],
        "refused" => &[("what", Word, true), ("why", Word, false)],
        "message" => &[
            ("is", Word, true),
            ("at", Number, false),
            ("bytes", Number, true),
        ],
        "unended" => &[("processes", Number, true), ("forced", Flag, true)],
        "host" => &[("is", Word, true)],
        "other-host" => &[("version", Version, true)],
        "agent-ended" => &[
            ("session", Tag, true),
            ("agent", Word, true),
            ("code", Code, false),
            ("signal", Code, false),
            ("after", Seconds, true),
            ("asked", Flag, true),
        ],
        "again" => &[("times", Number, true)],
        "left-out" => &[("entries", Number, true), ("disk-full", Flag, true)],
        _ => return None,
    })
}

fn is_number(text: &str) -> bool {
    (1..=20).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
}

impl Value {
    fn fits(self, text: &str) -> bool {
        match self {
            Self::Number => is_number(text),
            Self::Code => text == "?" || is_number(text.strip_prefix('-').unwrap_or(text)),
            Self::Seconds => text
                .strip_suffix('s')
                .and_then(|text| text.split_once('.'))
                .is_some_and(|(whole, part)| is_number(whole) && is_number(part)),
            Self::Flag => matches!(text, "true" | "false"),
            Self::Version => {
                let is_part = |byte: u8| byte.is_ascii_digit() || byte == b'.';
                text == "?" || ((1..=20).contains(&text.len()) && text.bytes().all(is_part))
            }
            Self::Word => {
                let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b"-.,'".contains(&byte);
                (1..=MOST).contains(&text.len()) && text.bytes().all(is_part)
            }
            Self::Tag => {
                text == "?"
                    || (text.len() == 8 && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
            }
            Self::Spot => text.rsplit_once(':').is_some_and(|(file, line)| {
                let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b"/_-.".contains(&byte);
                let is_file = file.strip_suffix(".rs").is_some()
                    && !file.starts_with('/')
                    && !file.contains("..")
                    && file.bytes().all(is_part);
                is_number(line) && (file == "?" || is_file)
            }),
            // A path or an address is not what the code says by itself.
            Self::Said => {
                let inner = text
                    .strip_prefix('"')
                    .and_then(|text| text.strip_suffix('"'));
                inner.is_some_and(|inner| !inner.contains(['/', '@', '~']))
            }
        }
    }
}

/// The line, if it is one: the time, the process and an entry.
pub(super) fn known(line: &str) -> Option<(&str, &str)> {
    let (time, rest) = line.split_once(' ')?;
    let is_time = time.len() == TIME.len()
        && time
            .bytes()
            .zip(TIME.bytes())
            .all(|(byte, like)| match like {
                b'0' => byte.is_ascii_digit(),
                _ => byte == like,
            });
    let (process, entry) = rest.split_once(' ')?;
    let name = entry.split(' ').next()?;
    let mut left = &entry[name.len()..];
    for (key, value, is_needed) in fields(name)? {
        let found = left
            .strip_prefix(' ')
            .and_then(|left| left.strip_prefix(key)?.strip_prefix('='));
        let Some(text) = found else {
            if *is_needed {
                return None;
            }
            continue;
        };
        let end = match value {
            Said => text.len(),
            _ => text.find(' ').unwrap_or(text.len()),
        };
        if !value.fits(&text[..end]) {
            return None;
        }
        left = &text[end..];
    }
    (is_time && is_number(process) && left.is_empty()).then_some((time, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIME: &str = "2027-01-01T06:41:02.114Z";

    fn is_known(rest: &str) -> bool {
        let line = format!("{TIME} {rest}");
        let found = known(&line);
        assert!(found.is_none_or(|found| found == (TIME, rest)));
        found.is_some()
    }

    #[test]
    fn what_somebody_else_wrote_is_not_known() {
        for rest in [
            "7 ended",
            "7 agent-ended session=? agent=claude code=? after=0.1s asked=false",
            "7 agent-ended session=3f2a91c0 agent=claude code=-1 after=0.1s asked=false",
            "7 could-not what=open-the-door kind=Other errno=-2",
            "7 message is=unknown bytes=3",
            "7 panicked",
            "7 panicked at=?:3",
        ] {
            assert!(is_known(rest), "{rest}");
        }
        for rest in [
            "",
            "7",
            "7 ",
            "7  ended",
            "x ended",
            "7 ended ",
            "7 ended at home",
            "7 ended\u{7}",
            "7 remembered what=this",
            "7 began",
            "7 began version=0.1.0",
            "7 began version=0.1.0 macos=26.3 host=my-mac",
            "7 began version=mine macos=26.3",
            "7 began macos=26.3 version=0.1.0",
            "7 could-not what=/Users/me/project",
            "7 could-not what=open the door",
            "7 could-not what=caf\u{e9}",
            "7 could-not what=",
            "7 agent-ended session=my-work1 agent=claude code=1 after=0.1s asked=false",
            "7 agent-ended session=3f2a91c0 agent=claude code=1 after=long asked=false",
            "7 panicked at=/Users/me/crates/a.rs:3",
            "7 panicked at=crates/../me/a.rs:3",
            "7 panicked at=crates/a.rs:3 said=hello",
            "7 panicked at=crates/a.rs:3 said=\"in /Users/me\"",
            "7 panicked at=crates/a.rs:3 said=\"to me@example.com\"",
        ] {
            assert!(!is_known(rest), "{rest}");
        }
        let long = "a".repeat(MOST + 1);
        assert!(!is_known(&format!("7 host is={long}")));
        for time in [
            "",
            "2027-01-01",
            "2027-01-01T06:41:02.114z",
            "my-secret-of-24-letters.",
        ] {
            assert_eq!(known(&format!("{time} 7 ended")), None, "{time}");
        }
    }
}
