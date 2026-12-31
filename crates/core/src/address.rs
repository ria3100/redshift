// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which addresses in what others wrote may be opened.

use std::borrow::Cow;
use std::ops::Range;

use crate::text::visible;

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
