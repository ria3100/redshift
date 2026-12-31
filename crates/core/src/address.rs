// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which addresses in what others wrote may be opened.

use std::borrow::Cow;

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
