// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Knowing the same repository on several machines by where its remote is.

use std::borrow::Cow;
use std::io;

use redshift_os::sha256;

use crate::Repository;

/// The remotes that are asked first, the first one before the others.
const USUAL: [&str; 2] = ["origin", "upstream"];

impl Repository {
    /// A mark that this folder has in common with the same one in other copies of the repository,
    /// however their remote is written. `None` if no remote is on another machine. It is a hash, as
    /// a URL can have a password in it.
    pub fn common_mark(&self) -> io::Result<Option<String>> {
        let mut remotes = self.remotes()?;
        remotes.sort_by_cached_key(|(name, _)| {
            let usual = USUAL.iter().position(|usual| usual == name);
            (usual.unwrap_or(USUAL.len()), name.clone())
        });
        let Some(place) = remotes.iter().find_map(|(_, url)| place_of(url)) else {
            return Ok(None);
        };
        let folder = self.run(&["rev-parse", "--show-prefix"])?;
        Ok(Some(sha256(format!("{place}\0{folder}").as_bytes())))
    }
}

/// The host and the path that `url` leads to, which are the same over SSH and HTTPS. `None` if it
/// leads to this machine, or nothing can be told.
fn place_of(url: &str) -> Option<String> {
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte);
        if !scheme.bytes().all(is_plain) || scheme.eq_ignore_ascii_case("file") {
            return None;
        }
        let rest = rest.split(['?', '#']).next()?;
        let (host, path) = rest.split_once('/')?;
        (host, decoded(path))
    } else {
        let (host, path) = short(url)?;
        (host, Cow::Borrowed(path))
    };
    let host = without_port(host.rsplit('@').next()?).to_lowercase();
    let path = path.trim_matches('/').to_lowercase();
    let path = path.strip_suffix(".git").unwrap_or(&path);
    let path = path.trim_end_matches('/');
    (!host.is_empty() && !path.is_empty() && !is_here(&host)).then(|| format!("{host}/{path}"))
}

/// The parts of `user@host:path`. As for Git, it is a folder if a slash comes before the colon.
fn short(url: &str) -> Option<(&str, &str)> {
    let mut colon = url.find(':')?;
    if let Some(open) = url[..colon].find('[') {
        let close = open + url[open..].find(']')?;
        colon = close + url[close..].find(':')?;
    }
    let (host, path) = (&url[..colon], &url[colon + 1..]);
    (!host.contains('/') && !path.starts_with(':')).then_some((host, path))
}

/// `host` without the port and the brackets of an address.
fn without_port(host: &str) -> &str {
    let Some(inner) = host.strip_prefix('[') else {
        return host.split(':').next().unwrap_or(host);
    };
    let inner = inner.split(']').next().unwrap_or(inner);
    // `[host:port]:path`, and not an IPv6 address.
    match inner.split_once(':') {
        Some((name, port)) if !port.contains(':') => name,
        _ => inner,
    }
}

/// The name means another machine on each one.
fn is_here(host: &str) -> bool {
    host == "localhost" || host == "::1" || host.starts_with("127.")
}

/// `path` with its `%20` and the like as characters, or as it is if they are no text.
fn decoded(path: &str) -> Cow<'_, str> {
    if !path.contains('%') {
        return Cow::Borrowed(path);
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let digit = |at: usize| char::from(*after.get(at)?).to_digit(16);
        let escaped = (first == b'%')
            .then(|| u8::try_from(digit(0)? * 16 + digit(1)?).ok())
            .flatten();
        bytes.push(escaped.unwrap_or(first));
        rest = if escaped.is_some() {
            &after[2..]
        } else {
            after
        };
    }
    String::from_utf8(bytes).map_or(Cow::Borrowed(path), Cow::Owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::tests::{Fixture, fixture};

    #[test]
    fn a_place_is_the_same_however_it_is_written() {
        for url in [
            "https://example.com/o/shop",
            "https://example.com/o/shop.git",
            "https://example.com/o/shop.git/",
            "http://example.com:8080/o/shop?a=b#c",
            "https://me:secret@example.com/o/shop.git",
            "https://token@example.com/o/shop",
            "ssh://git@example.com:22/o/shop.git",
            "git+ssh://git@example.com/o/shop",
            "git@example.com:o/shop.git",
            "git@example.com:/o/shop",
            "[git@example.com:22]:o/shop",
            "example.com:o/shop",
            "https://example.com/o/%73hop",
            // Some servers tell these apart. They are taken for the same all the same.
            "https://Example.com/O/Shop",
            "git@example.com:O/SHOP.git",
        ] {
            assert_eq!(
                place_of(url).as_deref(),
                Some("example.com/o/shop"),
                "{url}"
            );
        }
    }

    #[test]
    fn other_places_stay_apart() {
        for (url, place) in [
            ("https://example.com/me/shop", "example.com/me/shop"),
            ("https://example.org/o/shop", "example.org/o/shop"),
            (
                "https://example.com/o/shop.github",
                "example.com/o/shop.github",
            ),
            ("git@work:o/shop", "work/o/shop"),
            ("ssh://git@[2001:db8::1]:22/o/shop", "2001:db8::1/o/shop"),
            ("git@[2001:db8::1]:o/shop", "2001:db8::1/o/shop"),
            ("https://example.com/o/a%20b", "example.com/o/a b"),
            ("https://example.com/o/a%2", "example.com/o/a%2"),
            ("https://example.com/o/%ff", "example.com/o/%ff"),
            ("https://example.com/o/%é", "example.com/o/%é"),
        ] {
            assert_eq!(place_of(url).as_deref(), Some(place), "{url}");
        }
    }

    #[test]
    fn what_is_on_this_machine_is_no_place() {
        for url in [
            "",
            "/Volumes/work/shop.git",
            "../shop",
            "./a:b",
            "file:///Volumes/work/shop.git",
            "FILE://host/shop",
            "http://localhost:3000/o/shop",
            "git@127.0.0.1:o/shop",
            "ssh://[::1]:22/o/shop",
            "ext::sh -c run",
            "helper::https://example.com/o/shop",
            "https://example.com",
            "https://example.com/.git",
            "https:///o/shop",
            "example.com:",
            "[",
            "[a:b",
        ] {
            assert_eq!(place_of(url), None, "{url}");
        }
    }

    fn remote(fixture: &Fixture, name: &str, url: &str) {
        let add = ["remote", "add", name, url];
        fixture.repository.run(&add).unwrap();
    }

    fn mark(fixture: &Fixture) -> Option<String> {
        fixture.repository.common_mark().unwrap()
    }

    #[test]
    fn copies_have_their_mark_in_common_by_origin_first() {
        let (one, other) = (fixture(), fixture());
        assert_eq!(mark(&one), None, "it has no remote");
        remote(&one, "origin", "git@example.com:o/shop.git");
        remote(&one, "another", "https://example.com/a/shop");
        remote(&other, "zoo", "https://example.com/z/shop");
        let by_name = mark(&other);
        remote(&other, "fork", "https://example.com/me/shop");
        assert_ne!(mark(&other), by_name, "the first by name");
        remote(&other, "upstream", "https://me:secret@example.com/o/shop");
        assert_eq!(mark(&one), mark(&other));
        // A fork has the same first commit.
        remote(&other, "origin", "https://example.com/me/shop");
        assert_ne!(mark(&one), mark(&other));
    }

    #[test]
    fn a_remote_on_this_machine_is_passed_over() {
        let (fixture, _) = Fixture::with_origin();
        assert_eq!(mark(&fixture), None);
        remote(&fixture, "upstream", "https://example.com/o/shop");
        assert!(mark(&fixture).is_some());
    }

    #[test]
    fn only_the_same_folder_has_the_same_mark() {
        let fixture = fixture();
        remote(&fixture, "origin", "https://example.com/o/shop");
        let root = fixture.repository.root().unwrap();
        let of_root = root.common_mark().unwrap();
        assert!(of_root.is_some());
        assert_ne!(of_root, mark(&fixture), "it is opened at `sub`");
    }
}
