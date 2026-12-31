// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Text that others wrote, made safe to look at.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt::Write as _;

use pulldown_cmark::{Event, Options, Parser, Tag};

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

/// `visible` for Markdown, where a character can also be written as its number or name (`&#x202E;`).
pub fn visible_in_markdown(text: &str) -> String {
    let mut out = String::new();
    let mut done = 0;
    for (event, range) in Parser::new_ext(text, Options::ENABLE_TABLES).into_offset_iter() {
        if let Event::Text(shown) = event
            && text[range.clone()].starts_with('&')
            && let Cow::Owned(shown) = visible(&shown)
        {
            out.push_str(&text[done..range.start]);
            out.push_str(&shown);
            done = range.end;
        }
    }
    out.push_str(&text[done..]);
    visible(&out).into_owned()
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

/// `text` in Markdown without its HTML comments, which GitHub does not show. `None` if it has none.
/// One that begins a line and never ends hides all that follows, also outside of its list or quote.
/// Those in code, and one that begins within a paragraph and does not end there, are shown.
pub fn without_comments(text: &str) -> Option<String> {
    let mut out = String::new();
    // Up to where `text` was taken over or left out.
    let mut done = 0;
    let mut open = None;
    for (event, range) in Parser::new_ext(text, Options::ENABLE_TABLES).into_offset_iter() {
        if !matches!(event, Event::Html(_) | Event::InlineHtml(_)) {
            continue;
        }
        let mut at = range.start;
        loop {
            let start = if let Some(start) = open {
                start
            } else if let Some(found) = text[at..range.end].find("<!--") {
                let start = at + found;
                // `<!-->` is a whole one.
                at = start + 2;
                *open.insert(start)
            } else {
                break;
            };
            let Some(length) = text[at..range.end].find("-->") else {
                break;
            };
            out.push_str(&text[done..start]);
            at += length + 3;
            done = at;
            open = None;
        }
    }
    if let Some(start) = open {
        out.push_str(&text[done..start]);
    } else if done == 0 {
        return None;
    } else {
        out.push_str(&text[done..]);
    }
    Some(out)
}

/// `text` in Markdown without the addresses it gives names to (`[name]: address (title)`) but no
/// link uses, as in `[//]: # (a remark)`: they are not shown either. `None` if it has none.
pub fn without_unused_names(text: &str) -> Option<String> {
    let mut parser = Parser::new_ext(text, Options::ENABLE_TABLES);
    let mut used: HashSet<String> = parser
        .by_ref()
        .filter_map(|event| match event {
            Event::Start(Tag::Link { id, .. } | Tag::Image { id, .. }) => Some(name_of(&id)),
            _ => None,
        })
        .collect();
    let mut unused = Vec::new();
    let mut rest = text.to_owned();
    // Of those with the same name the parser tells only the first, which is the one that links use.
    loop {
        let parser = Parser::new_ext(&rest, Options::ENABLE_TABLES);
        let mut spans = Vec::new();
        for (name, given) in parser.reference_definitions().iter() {
            if !used.remove(&name_of(name)) {
                unused.push(given.span.clone());
            }
            spans.push(given.span.clone());
        }
        if spans.is_empty() {
            break;
        }
        for span in spans {
            let blank: String = rest[span.clone()].bytes().map(blank_for).collect();
            rest.replace_range(span, &blank);
        }
    }
    if unused.is_empty() {
        return None;
    }
    unused.sort_by_key(|span| span.start);
    let mut out = String::new();
    let mut done = 0;
    for span in unused {
        out.push_str(&text[done..span.start]);
        done = span.end;
    }
    out.push_str(&text[done..]);
    Some(out)
}

/// `text` in Markdown without the tags of its HTML. What they hold stays, as text or Markdown.
pub fn without_tags(text: &str) -> String {
    let mut out = String::new();
    let mut done = 0;
    let mut open = None;
    for (event, range) in Parser::new_ext(text, Options::ENABLE_TABLES).into_offset_iter() {
        if !matches!(event, Event::Html(_) | Event::InlineHtml(_)) {
            open = None;
            continue;
        }
        let bytes = text.as_bytes();
        for at in range {
            let begins = |next: &u8| next.is_ascii_alphabetic() || *next == b'/';
            match (bytes[at], open) {
                (b'<', None) if bytes.get(at + 1).is_some_and(begins) => open = Some(at),
                (b'>', Some(start)) => {
                    out.push_str(&text[done..start]);
                    if text[start..]
                        .get(..3)
                        .is_some_and(|tag| tag.eq_ignore_ascii_case("<br"))
                    {
                        out.push('\n');
                    }
                    done = at + 1;
                    open = None;
                }
                _ => {}
            }
        }
    }
    out.push_str(&text[done..]);
    out
}

fn blank_for(byte: u8) -> char {
    if byte == b'\n' { '\n' } else { ' ' }
}

fn name_of(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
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

    #[test]
    fn comments_that_github_does_not_show_are_left_out() {
        for (text, rest) in [
            ("a <!-- b --> c", "a  c"),
            ("a\n<!-- b\n\n```\nc -->\nd <!-- e -->f", "a\n\nd f"),
            ("<!-->a<!--->b", "ab"),
            ("```\n<!-- a -->\n```\n<!-- b -->", "```\n<!-- a -->\n```\n"),
            ("```a`b\n<!-- c -->", "```a`b\n"),
            ("<!-- a --><!-- b -->c", "c"),
            ("a\n<!-- b\n\nc", "a\n"),
            ("   <!-- b\n\n`c`", "   "),
            ("- a\n- <!-- b\n\nc", "- a\n- "),
            ("> <!-- b\n\nc\n\n<!-- d --> e", ">  e"),
            ("<div>\n<!-- b\n</div>\n\nc", "<div>\n"),
            ("<!-- b\n\nc --> d", " d"),
            ("a ` <!-- b --> c", "a `  c"),
            ("> a <!-- b\n> c --> d", "> a  d"),
        ] {
            assert_eq!(without_comments(text).as_deref(), Some(rest), "{text}");
        }
        for text in [
            "",
            "a -->",
            "a <!-- b",
            "a <!-- b\n\nc --> d",
            "    <!-- b\n\nc",
            "`a\nb <!-- c -->`",
            "`<!-- a -->`",
            "~~~~ x\n~~~\n<!-- a -->\n~~~~",
        ] {
            assert_eq!(without_comments(text), None, "{text}");
        }
    }

    #[test]
    fn characters_that_markdown_writes_as_codes_are_shown() {
        for (text, shown) in [
            ("a&#x202E;b", "a⟨U+202E⟩b"),
            ("a&#8203;b &rlm;c", "a⟨U+200B⟩b ⟨U+200F⟩c"),
            ("[a&#x202E;b](http://a.b)", "[a⟨U+202E⟩b](http://a.b)"),
            ("a\u{202E}b", "a⟨U+202E⟩b"),
            ("a &amp; b &lt;c&gt;", "a &amp; b &lt;c&gt;"),
            ("`&#x202E;`", "`&#x202E;`"),
            ("|a|\n|-|\n|&#x202E;|", "|a|\n|-|\n|⟨U+202E⟩|"),
        ] {
            assert_eq!(visible_in_markdown(text), shown, "{text}");
        }
    }

    #[test]
    fn tags_go_and_what_they_hold_stays() {
        for (text, rest) in [
            ("a <b>c</b> d", "a c d"),
            ("a<br/>b<BR>c", "a\nb\nc"),
            (
                "<details>\n<summary>More</summary>\n\n**a**\n\n</details>",
                "\nMore\n\n**a**\n\n",
            ),
            ("<img\n  src=\"http://a.b\">c", "c"),
            ("<p>1 < 2 is <i>so</i></p>", "1 < 2 is so"),
            ("`<b>` 1 < 2 > 1", "`<b>` 1 < 2 > 1"),
            ("```\n<b>\n```", "```\n<b>\n```"),
            ("<div\n\na > b", "<div\n\na > b"),
        ] {
            assert_eq!(without_tags(text), rest, "{text}");
        }
    }

    #[test]
    fn names_that_no_link_uses_are_left_out() {
        for (text, rest) in [
            ("[//]: # (a remark)", ""),
            ("a\n\n[//]: # \"a\nremark\"\n\nb", "a\n\n\n\nb"),
            ("[ab]: http://a.b (hidden)\r\n[c]: http://c.d", "\r\n"),
            (
                "[A  b]\n\n[a b]: http://a.b\n[c]: http://c.d",
                "[A  b]\n\n[a b]: http://a.b\n",
            ),
            ("a\n\n[x]: b\n[x]: c", "a\n\n\n"),
            ("[x]\n\n[x]: b\n[X]: c (道\nd)", "[x]\n\n[x]: b\n"),
        ] {
            assert_eq!(without_unused_names(text).as_deref(), Some(rest), "{text}");
        }
        for text in [
            "",
            "a [b](c) [d]",
            "```\n[//]: # (shown)\n```",
            "a\n[//]: # (shown)",
            "[a][b] ![c]\n\n[b]: http://a.b\n[c]: d.png",
        ] {
            assert_eq!(without_unused_names(text), None, "{text}");
        }
    }
}
