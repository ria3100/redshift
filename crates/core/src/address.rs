// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which addresses in what others wrote may be opened, and which of it means a file.

use std::borrow::Cow;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ops::Range;

use crate::text::{visible, visible_in_one_line};

/// Names of files that have no extension.
const BARE_NAMES: [&str; 8] = [
    "Brewfile",
    "Dockerfile",
    "Gemfile",
    "Justfile",
    "LICENSE",
    "Makefile",
    "README",
    "Rakefile",
];

/// The ends of names that are of a computer rather than of a folder.
const DOMAINS: [&str; 6] = ["ai", "com", "dev", "io", "net", "org"];

/// Whether `address` leads to a page or begins a mail, and says where. An address of another kind can
/// start any app, or have one do something.
pub fn can_open(address: &str) -> bool {
    let Some((scheme, rest)) = address.split_once(':') else {
        return false;
    };
    // Browsers read a backslash as a slash, and leave out spaces.
    let is_plain = matches!(visible(address), Cow::Borrowed(_))
        && !address.contains(|c: char| c.is_whitespace() || c == '\\');
    if !is_plain {
        return false;
    }
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => rest.strip_prefix("//").is_some_and(|rest| {
            let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
            // What is before an @ only looks like the host.
            !host.is_empty() && !host.starts_with(':') && !host.contains('@')
        }),
        "mailto" => !rest.is_empty(),
        _ => false,
    }
}

/// Whether `address` leads to a page and may be opened.
pub fn is_page(address: &str) -> bool {
    let scheme = address.split(':').next().unwrap_or_default();
    can_open(address) && !scheme.eq_ignore_ascii_case("mailto")
}

/// Whether the page at `address` is on the computer that opens it, or may be: then it is another page
/// than where the address was written. What a browser could read otherwise counts too.
pub fn is_of_this_computer(address: &str) -> bool {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if let Some(bracketed) = host.strip_prefix('[') {
        let inner = bracketed.split(']').next().unwrap_or_default();
        return inner.parse().map_or(true, |ip: Ipv6Addr| {
            let old = ip.to_ipv4().map(is_own);
            ip.is_loopback() || ip.is_unspecified() || old == Some(true)
        });
    }
    let name = host.split(':').next().unwrap_or_default();
    let name = name.strip_suffix('.').unwrap_or(name);
    if let Ok(ip) = name.parse() {
        return is_own(ip);
    }
    let last = name.rsplit('.').next().unwrap_or_default();
    // Browsers also take `127.1` or `0x7f000001` for an address, and letters that look like others.
    let is_number = last.starts_with(|c: char| c.is_ascii_digit());
    let is_plain = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c));
    is_number || !is_plain || last.is_empty() || last.eq_ignore_ascii_case("localhost")
}

fn is_own(ip: Ipv4Addr) -> bool {
    ip.is_loopback() || ip.octets()[0] == 0
}

/// Where in `text` the address of a page is that has the byte `at`, without the punctuation of the
/// sentence around it.
pub fn page_at(text: &str, at: usize) -> Option<Range<usize>> {
    let mut from = 0;
    while let Some(found) = text[from..].find("://") {
        let colon = from + found;
        from = colon + "://".len();
        let scheme = ["https", "http"].into_iter().find(|scheme| {
            let start = colon.checked_sub(scheme.len());
            let before = start.and_then(|start| text.get(start..colon));
            before.is_some_and(|before| before.eq_ignore_ascii_case(scheme))
        });
        let Some(scheme) = scheme else { continue };
        let page = colon - scheme.len()..from + length(&text[from..]);
        from = page.end;
        if page.contains(&at) {
            return is_page(&text[page.clone()]).then_some(page);
        }
    }
    None
}

/// The place of the file that `code` in a sentence means, such as `src/main.rs:12`, without the lines.
/// Whether there is one is not looked at. Most code means no file, so it has to look like one.
pub fn file_in_code(code: &str) -> Option<&str> {
    let (place, has_line) = without_lines(code);
    let name = place.rsplit('/').next()?;
    let first = place.split('/').next()?;
    let is_bare = place.len() == name.len();
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    let is_file = BARE_NAMES.contains(&name)
        || extension.is_some_and(|extension| extension.contains(|c: char| c.is_ascii_alphabetic()));
    let domain = first.rsplit_once('.').filter(|(name, _)| !name.is_empty());
    let is_computer = domain.is_some_and(|(_, last)| DOMAINS.contains(&last));
    // What a shell or a pattern reads otherwise, and what separates several.
    let is_plain = !place.contains(|c: char| c.is_whitespace() || "<>*?#:|&;,!'\"`\\=".contains(c));
    let is_one = is_plain && is_file && !is_computer && (has_line || !is_bare);
    (is_one && shows_as_it_is(place)).then_some(place)
}

/// The place of the file that a link to `address` leads to, as in [`file_in_code`].
pub fn file_of_link(address: &str) -> Option<String> {
    let address = match address.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("file") => {
            let rest = rest.strip_prefix("localhost").unwrap_or(rest);
            rest.starts_with('/').then_some(rest)?
        }
        _ => address,
    };
    let (address, _) = address.split_once('#').unwrap_or((address, ""));
    let (place, _) = without_lines(address);
    let first = place.split('/').next().unwrap_or_default();
    // With a colon there it would be an address of another kind.
    if place.starts_with("//") || first.contains(':') || place.contains('?') {
        return None;
    }
    let place = decoded(place)?;
    let is_file = !place.is_empty() && !place.ends_with('/');
    (is_file && shows_as_it_is(&place)).then_some(place)
}

fn shows_as_it_is(place: &str) -> bool {
    matches!(visible_in_one_line(place), Cow::Borrowed(_))
}

/// `place` without the line, the column or the range at its end, and whether there was one.
fn without_lines(place: &str) -> (&str, bool) {
    let mut rest = place;
    for _ in 0..2 {
        let Some((before, lines)) = rest.rsplit_once(':') else {
            break;
        };
        let mut ends = lines.split(['-', '–']);
        let is_number = |end: &str| !end.is_empty() && end.bytes().all(|b| b.is_ascii_digit());
        if before.is_empty() || !ends.all(is_number) {
            break;
        }
        rest = before;
    }
    (rest, rest.len() < place.len())
}

/// `address` with what is written as `%20` and the like as it is meant.
fn decoded(address: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(address.len());
    let mut rest = address.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let digit = |index: usize| char::from(*after.get(index)?).to_digit(16);
        let code = (byte == b'%').then(|| Some(digit(0)? * 16 + digit(1)?));
        if let Some(code) = code.flatten() {
            bytes.push(u8::try_from(code).ok()?);
            rest = &after[2..];
        } else {
            bytes.push(byte);
            rest = after;
        }
    }
    String::from_utf8(bytes).ok()
}

/// How much at the start of `text` is of an address, after its scheme.
fn length(text: &str) -> usize {
    let mut length = 0;
    let mut end = 0;
    while let Some(c) = text[length..].chars().next() {
        let rest = &text[length..];
        let group = match c {
            '(' => rest.find(')'),
            '[' => rest.find(']'),
            _ => None,
        };
        if let Some(close) = group
            && !rest[1..close].contains(|c: char| c.is_whitespace() || "()[]".contains(c))
        {
            length += close + 1;
            end = length;
        } else if is_part(c) {
            length += c.len_utf8();
            if !".,:;!?*".contains(c) {
                end = length;
            }
        } else {
            break;
        }
    }
    end
}

fn is_part(c: char) -> bool {
    match c {
        // Marks on letters, and what joins letters.
        '\u{300}'..='\u{36F}' | '\u{3099}' | '\u{309A}' | '\u{200C}' | '\u{200D}' => true,
        c => c.is_alphanumeric() || "_-.~:/?#@!$&*+,;=%".contains(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pages_and_mails_are_opened() {
        for address in [
            "https://example.com",
            "HTTP://example.com:8080/a?b=c@d#e",
            "http://localhost:3000",
            "http://[::1]:3000/",
            "https://xn--wgv71a.jp/",
            "https://例え.jp/道",
            "mailto:a@example.com?subject=Hi",
        ] {
            assert!(can_open(address), "{address}");
        }
        for address in [
            "",
            "notes.txt",
            "/etc/hosts",
            "#part",
            "//example.com",
            "https:example.com",
            "https://",
            "https:///a",
            "https://:80",
            "mailto:",
            "file:///etc/hosts",
            "FILE:///etc/hosts",
            "javascript:alert(1)",
            "data:text/html,a",
            "redshift://https://example.com",
            "x-apple.systempreferences:com.apple.preference.security",
            "vscode://file/a",
        ] {
            assert!(!can_open(address), "{address}");
        }
    }

    #[test]
    fn a_page_is_found_in_a_sentence() {
        for (text, page) in [
            ("see https://a.b/c.", "https://a.b/c"),
            ("(HTTP://a.b:1/?c=d#e)", "HTTP://a.b:1/?c=d#e"),
            ("https://a.b/c_(d), e", "https://a.b/c_(d)"),
            ("[x](https://a.b/)", "https://a.b/"),
            ("http://[::1]:3000/", "http://[::1]:3000/"),
            ("「https://例え.jp/道」を", "https://例え.jp/道"),
            ("\"https://a.b\"", "https://a.b"),
            ("https://a.b/?to=https://c.d", "https://a.b/?to=https://c.d"),
        ] {
            let at = text.find("://").unwrap();
            assert_eq!(page_at(text, at).map(|at| &text[at]), Some(page), "{text}");
        }
        let two = "https://a.b https://c.d";
        assert_eq!(page_at(two, 13), Some(12..23));
        assert_eq!(page_at(two, 11), None);
        for text in [
            "file:///a",
            "ftp://a.b",
            "https://a@b.c",
            "https://",
            "a://道",
        ] {
            assert_eq!(page_at(text, 0), None, "{text}");
        }
        assert!(!is_page("mailto:a@example.com"));
    }

    #[test]
    fn code_that_looks_like_a_file_means_one() {
        for (code, place) in [
            ("src/main.rs", "src/main.rs"),
            ("src/main.rs:12", "src/main.rs"),
            ("src/main.rs:12:4", "src/main.rs"),
            ("src/main.rs:12-40", "src/main.rs"),
            ("main.rs:12–40", "main.rs"),
            ("./a.txt", "./a.txt"),
            ("../a.txt", "../a.txt"),
            ("/Users/a/b.txt", "/Users/a/b.txt"),
            (".github/workflows/ci.yml", ".github/workflows/ci.yml"),
            ("docker/Dockerfile", "docker/Dockerfile"),
            ("app/[id]/(a)/page.tsx", "app/[id]/(a)/page.tsx"),
            ("資料/仕様.md", "資料/仕様.md"),
            ("a/.env", "a/.env"),
        ] {
            assert_eq!(file_in_code(code), Some(place), "{code}");
        }
        for code in [
            "",
            "/",
            ":12",
            "main.rs",
            "self.name",
            "and/or",
            "src/",
            "src/a",
            "12:30",
            "a/b@1.2.3",
            "https://a.b/c.html",
            "github.com/a/b.git",
            "example.com:8080",
            "src/*.rs",
            "a/b.rs,c/d.rs",
            "cat a/b.rs",
            "X=a/b.rs",
            "a/b.rs\n",
            "a/b\u{202E}.rs",
        ] {
            assert_eq!(file_in_code(code), None, "{code:?}");
        }
    }

    #[test]
    fn a_link_without_a_scheme_or_to_a_file_means_one() {
        for (address, place) in [
            ("src/main.rs", "src/main.rs"),
            ("notes", "notes"),
            ("main.rs:12", "main.rs"),
            ("src/main.rs#L12-L40", "src/main.rs"),
            ("my%20notes/%E4%BB%95%E6%A7%98.md", "my notes/仕様.md"),
            ("100%/a%2", "100%/a%2"),
            ("%2e%2e/a", "../a"),
            ("/etc/hosts", "/etc/hosts"),
            ("file:///etc/hosts", "/etc/hosts"),
            ("FILE://localhost/etc/hosts", "/etc/hosts"),
        ] {
            assert_eq!(file_of_link(address).as_deref(), Some(place), "{address}");
        }
        for address in [
            "",
            "#part",
            "docs/",
            "//example.com/a",
            "https://example.com/a",
            "mailto:a@example.com",
            "javascript:alert(1)",
            "x-other:a",
            "file://server/a",
            "file:a",
            "a?b",
            "a%00b",
            "a%0Ab",
            "a%E2%80%AEb",
            "a%FF",
        ] {
            assert_eq!(file_of_link(address), None, "{address}");
        }
    }

    #[test]
    fn a_page_of_this_computer_is_told_from_others() {
        for host in [
            "localhost",
            "LOCALHOST:3000",
            "localhost.",
            "app.localhost",
            "127.0.0.1:80",
            "127.1",
            "2130706433",
            "0x7f000001",
            "0.0.0.0",
            "[::1]:3000",
            "[::]",
            "[::ffff:127.0.0.1]",
            "ｌｏｃａｌｈｏｓｔ",
            "local%68ost",
            "",
        ] {
            assert!(is_of_this_computer(&format!("http://{host}/a")), "{host}");
        }
        for host in ["github.com", "a.b-c.dev:3000", "192.168.0.2", "[fd00::1]"] {
            assert!(!is_of_this_computer(&format!("https://{host}/localhost")));
        }
    }

    #[test]
    fn an_address_that_looks_like_another_is_not_opened() {
        for address in [
            "https://github.com@example.com/a",
            "https://github.com:pass@example.com",
            "https://example.com\\@github.com",
            "https://example.com/\u{202E}moc.buhtig",
            "https://exa\u{200B}mple.com",
            "https://example.com/a b",
            "https://example.com/\n",
            " https://example.com",
        ] {
            assert!(!can_open(address), "{address:?}");
        }
    }
}
