// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Text that others wrote, made safe to look at.

use std::borrow::Cow;
use std::fmt::Write as _;

/// `text` with every character that would not show, or would make others show elsewhere, written
/// as its code. Nothing is left out, so what is read is what is there.
pub fn visible(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_hidden) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) {
            let _ = write!(out, "⟨U+{:04X}⟩", u32::from(c));
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

fn is_hidden(c: char) -> bool {
    match c {
        '\n' | '\t' => false,
        // The order of the text, spaces without a width, and tags. Joiners stay: scripts and emoji
        // need them.
        '\u{061C}'
        | '\u{200B}'
        | '\u{200E}'
        | '\u{200F}'
        | '\u{2028}'
        | '\u{2029}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2069}'
        | '\u{FEFF}'
        | '\u{E0000}'..='\u{E007F}' => true,
        c => c.is_control(),
    }
}

/// The output of a program as a terminal would leave it: without colors and other sequences, and
/// with only the last state of a line that was written over.
pub fn plain_output(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1B}' {
            plain.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                chars.by_ref().find(|c| ('@'..='~').contains(c));
            }
            // Ends with a bell or a sequence of its own.
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' || (c == '\u{1B}' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    let lines: Vec<&str> = plain
        .split('\n')
        .map(|line| {
            let line = line.trim_end_matches('\r');
            line.rsplit_once('\r').map_or(line, |(_, last)| last)
        })
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_shown() {
        assert!(matches!(visible("ls 日本 👨‍👩‍👧\n\tx"), Cow::Borrowed(_)));
        assert_eq!(
            visible("rm \u{202E}txt.a\u{200B}\r"),
            "rm ⟨U+202E⟩txt.a⟨U+200B⟩⟨U+000D⟩"
        );
    }

    #[test]
    fn an_output_is_what_a_terminal_leaves() {
        assert_eq!(
            plain_output("\u{1B}[1;31mred\u{1B}[0m\r\n10%\r50%\r100%\n\u{1B}]0;title\u{7}end"),
            "red\n100%\nend"
        );
    }
}
