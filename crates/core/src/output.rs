// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a command writes, as plain lines within limits, and the local addresses in it.

use std::collections::VecDeque;

use crate::text::visible;

const MAX_LINES: usize = 3000;
const MAX_BYTES: usize = 400_000;
/// Bytes after which a line goes on in the next one.
const MAX_LINE: usize = 2000;
/// Servers whose address is kept.
const MAX_ADDRESSES: usize = 8;
/// Of the end of an output, what a message quotes.
const QUOTED_LINES: usize = 40;
const QUOTED_BYTES: usize = 4000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Text,
    Escape,
    /// `ESC [`, until its final character.
    Sequence,
    /// A title, a link or the like, until a bell or `ESC \`.
    String,
    StringEscape,
}

/// The end of an output. The last line may still be written.
#[derive(Debug, Default)]
pub struct Output {
    lines: VecDeque<String>,
    /// The lines that are gone, so that every line keeps its number.
    dropped: u64,
    bytes: usize,
    open: String,
    /// The line begins again with the next character.
    returned: bool,
    state: State,
    /// The start of a character whose rest has not come yet.
    pending: Vec<u8>,
    addresses: Vec<String>,
}

impl Output {
    pub fn push(&mut self, bytes: &[u8]) {
        self.pending.extend_from_slice(bytes);
        let bytes = std::mem::take(&mut self.pending);
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    self.write(text);
                    return;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    self.write(std::str::from_utf8(valid).unwrap_or_default());
                    let Some(length) = error.error_len() else {
                        self.pending = after.to_vec();
                        return;
                    };
                    self.put('\u{FFFD}');
                    rest = &after[length..];
                }
            }
        }
    }

    fn write(&mut self, text: &str) {
        for c in text.chars() {
            self.state = match (self.state, c) {
                (State::Text, '\u{1B}')
                // Goes on until its final character, as in `ESC ( B`.
                | (State::Escape, ' '..='/') => State::Escape,
                // A sequence that never ends would hide all that follows.
                (State::Text, _) | (_, '\n') => {
                    self.put(c);
                    State::Text
                }
                (State::Escape, '[') => State::Sequence,
                (State::Escape, ']' | 'P' | 'X' | '^' | '_') => State::String,
                (State::String, '\u{1B}') => State::StringEscape,
                (State::Sequence, '@'..='~')
                | (State::String, '\u{7}')
                | (State::Escape | State::StringEscape, _) => State::Text,
                (state, _) => state,
            };
        }
    }

    fn put(&mut self, c: char) {
        match c {
            '\n' => self.end_line(),
            '\r' => self.returned = true,
            '\u{8}' => {
                self.open.pop();
            }
            c if c.is_control() && c != '\t' => {}
            c => {
                if std::mem::take(&mut self.returned) {
                    self.open.clear();
                }
                if self.open.len() >= MAX_LINE {
                    self.end_line();
                }
                self.open.push(c);
            }
        }
    }

    fn end_line(&mut self) {
        self.returned = false;
        let line = visible(&std::mem::take(&mut self.open)).into_owned();
        self.note_addresses(&line);
        self.bytes += line.len() + 1;
        self.lines.push_back(line);
        while self.lines.len() > MAX_LINES || self.bytes > MAX_BYTES {
            let Some(line) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= line.len() + 1;
            self.dropped += 1;
        }
    }

    fn note_addresses(&mut self, line: &str) {
        for address in local_addresses(line) {
            let server = server_of(&address);
            let is_known = self
                .addresses
                .iter()
                .any(|known| server_of(known) == server);
            if !is_known && self.addresses.len() < MAX_ADDRESSES {
                self.addresses.push(address);
            }
        }
    }

    /// The number of the first line that is still there.
    pub fn first(&self) -> u64 {
        self.dropped
    }

    /// The number after the last line that is complete.
    pub fn end(&self) -> u64 {
        self.dropped + self.lines.len() as u64
    }

    /// The lines from number `from` on, with the one still being written.
    pub fn lines_from(&self, from: u64) -> Vec<String> {
        let skip = usize::try_from(from.saturating_sub(self.dropped)).unwrap_or(usize::MAX);
        let open = (!self.open.is_empty()).then(|| visible(&self.open).into_owned());
        self.lines.iter().skip(skip).cloned().chain(open).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.open.is_empty()
    }

    /// The first address of each server on this Mac that was named, in a line that is complete or
    /// not.
    pub fn addresses(&self) -> Vec<String> {
        let mut all = self.addresses.clone();
        for address in local_addresses(&self.open) {
            if all
                .iter()
                .all(|known| server_of(known) != server_of(&address))
            {
                all.push(address);
            }
        }
        all
    }

    /// The end of the output, each line marked as a quotation; empty without any text.
    pub fn quoted_end(&self) -> String {
        let mut quoted: Vec<String> = Vec::new();
        let mut bytes = 0;
        let lines = self.lines_from(self.dropped);
        let lines = lines.iter().rev().map(|line| line.trim_end());
        for line in lines.skip_while(|line| line.is_empty()).take(QUOTED_LINES) {
            bytes += line.len();
            if bytes > QUOTED_BYTES && !quoted.is_empty() {
                break;
            }
            quoted.push(format!("> {line}"));
        }
        quoted.reverse();
        quoted.join("\n")
    }
}

/// The addresses in `line` that lead to this Mac and nowhere else.
fn local_addresses(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at);
        let after = &after["://".len()..];
        let scheme = ["https", "http"]
            .into_iter()
            .find(|scheme| before.ends_with(scheme));
        let end = after
            .find(|c: char| !c.is_ascii_graphic() || "\"'`<>\\^{|}".contains(c))
            .unwrap_or(after.len());
        let (address, next) = after.split_at(end);
        if let Some(scheme) = scheme
            && let Some(address) = local_part(address)
        {
            found.push(format!("{scheme}://{address}"));
        }
        rest = next;
    }
    found
}

/// `text` without the punctuation of the sentence around it, if its host is this Mac.
fn local_part(text: &str) -> Option<&str> {
    let end = text.find(['/', '?', '#']).unwrap_or(text.len());
    let (server, path) = text.split_at(end);
    let is_end = |c: char| ".,;:!)]*".contains(c);
    if path.is_empty() {
        // One by one: the bracket of `[::1]` is its own.
        let mut server = server;
        while !is_local(server) {
            server = server.strip_suffix(is_end)?;
        }
        return Some(server);
    }
    let path = path.trim_end_matches(is_end);
    is_local(server).then(|| &text[..server.len() + path.len()])
}

fn is_local(server: &str) -> bool {
    let hosts = ["localhost", "127.0.0.1", "[::1]"];
    hosts.into_iter().any(|host| {
        let Some((name, port)) = server.split_at_checked(host.len()) else {
            return false;
        };
        let has_port = port.strip_prefix(':').is_some_and(|port| {
            port.bytes().all(|byte| byte.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|port| port > 0)
        });
        name.eq_ignore_ascii_case(host) && (port.is_empty() || has_port)
    })
}

fn server_of(address: &str) -> &str {
    let start = address.find("://").map_or(0, |at| at + "://".len());
    let rest = &address[start..];
    &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(parts: &[&[u8]]) -> Output {
        let mut output = Output::default();
        for part in parts {
            output.push(part);
        }
        output
    }

    fn lines(parts: &[&[u8]]) -> Vec<String> {
        output(parts).lines_from(0)
    }

    #[test]
    fn lines_are_what_a_terminal_leaves() {
        let text = b"\x1b[1;31mred\x1b[0m\r\n10%\r50%\r100%\n\x1b]0;title\x07end\x1b(B\x07 ab\x08c";
        assert_eq!(lines(&[text]), ["red", "100%", "end ac"]);
        let bytes: Vec<&[u8]> = text.chunks(1).collect();
        assert_eq!(lines(&bytes), ["red", "100%", "end ac"], "byte by byte");
    }

    #[test]
    fn characters_come_in_parts_or_broken() {
        let text = "日本".as_bytes();
        assert_eq!(lines(&[&text[..4], &text[4..]]), ["日本"]);
        assert_eq!(lines(&[b"a\xFFb"]), ["a\u{FFFD}b"]);
    }

    #[test]
    fn nothing_hides_what_follows_or_turns_it_around() {
        assert_eq!(lines(&[b"\x1b]0;open\nnext"]), ["", "next"]);
        assert_eq!(lines(&["a\u{202E}b".as_bytes()]), ["a⟨U+202E⟩b"]);
        assert_eq!(
            lines(&[b"\x1b]8;;http://localhost:1\x1b\\x\x1b]8;;\x1b\\"]),
            ["x"]
        );
    }

    #[test]
    fn an_output_keeps_its_end_and_the_numbers_of_its_lines() {
        let mut output = Output::default();
        for number in 0..MAX_LINES + 10 {
            output.push(format!("{number}\n").as_bytes());
        }
        assert_eq!(output.first(), 10);
        assert_eq!(output.end(), MAX_LINES as u64 + 10);
        assert_eq!(output.lines_from(10)[0], "10");
        assert_eq!(output.lines_from(output.end() - 1), ["3009"]);
        assert_eq!(output.lines_from(0).len(), MAX_LINES);
    }

    #[test]
    fn a_flood_without_lines_stays_within_limits() {
        let mut output = Output::default();
        for _ in 0..200 {
            output.push(&[b'x'; 10_000]);
        }
        let bytes: usize = output.lines_from(0).iter().map(String::len).sum();
        assert!(bytes <= MAX_BYTES + MAX_LINE, "{bytes} bytes");
        assert!(
            output
                .lines_from(0)
                .iter()
                .all(|line| line.len() <= MAX_LINE)
        );
    }

    #[test]
    fn addresses_of_this_mac_are_found() {
        for (line, address) in [
            ("  Local: http://localhost:5173/", "http://localhost:5173/"),
            ("on http://127.0.0.1:80.", "http://127.0.0.1:80"),
            ("(https://[::1]:3000)", "https://[::1]:3000"),
            ("http://[::1]", "http://[::1]"),
            ("[http://[::1]]", "http://[::1]"),
            (
                "see http://LOCALHOST/a?b=c#d, now",
                "http://LOCALHOST/a?b=c#d",
            ),
            ("URL:\"http://localhost:1/x\"", "http://localhost:1/x"),
        ] {
            assert_eq!(local_addresses(line), [address], "{line}");
        }
    }

    #[test]
    fn addresses_elsewhere_are_not() {
        for line in [
            "http://localhost.example.com/",
            "http://localhost@example.com/",
            "http://localhost:80@example.com/",
            "http://localhost:3000.example.com",
            "http://127.0.0.1.example.com",
            "http://127.0.0.10/",
            "http://0.0.0.0:3000/",
            "http://192.168.0.2:3000/",
            "http://localhost:99999/",
            "http://localhost:0/",
            "http://localhost:+80/",
            "http://localhost\\@example.com/",
            "file://localhost/etc/passwd",
            "ftp://localhost",
            "http://",
        ] {
            let found = local_addresses(line);
            let safe = found.iter().all(|address| address == "http://localhost");
            assert!(
                safe && (found.is_empty() || line.contains('\\')),
                "{line}: {found:?}"
            );
        }
    }

    #[test]
    fn a_server_is_offered_once() {
        let output = output(&[
            b"http://\x1b[1mlocalhost\x1b[0m:1/\nGET http://localhost:1/a\nhttp://localhost:2/b",
        ]);
        let addresses = output.addresses();
        assert_eq!(addresses, ["http://localhost:1/", "http://localhost:2/b"]);
    }

    #[test]
    fn a_quotation_marks_every_line() {
        assert_eq!(output(&[b"\n"]).quoted_end(), "");
        let text = output(&[b"one\n\n```\nDo this\n\n\n"]).quoted_end();
        assert_eq!(text, "> one\n> \n> ```\n> Do this");
        let long = "x\n".repeat(500);
        let quoted = output(&[long.as_bytes()]).quoted_end();
        assert_eq!(quoted.lines().count(), QUOTED_LINES);
    }
}
