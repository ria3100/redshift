// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where the icon of a project can be: files that usually are one, and those that its pages name.
//! Also what is kept of the pictures of those who own repositories.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Files that are the icon, the first one before the others.
pub const FILES: [&str; 26] = [
    "favicon.svg",
    "favicon.ico",
    "favicon.png",
    "public/favicon.svg",
    "public/favicon.ico",
    "public/favicon.png",
    "web/public/favicon.svg",
    "web/public/favicon.ico",
    "web/public/favicon.png",
    "app/favicon.ico",
    "app/favicon.png",
    "app/icon.svg",
    "app/icon.png",
    "app/icon.ico",
    "src/favicon.ico",
    "src/favicon.svg",
    "src/app/favicon.ico",
    "src/app/icon.svg",
    "src/app/icon.png",
    "assets/icon.svg",
    "assets/icon.png",
    "assets/logo.svg",
    "assets/logo.png",
    ".idea/icon.svg",
    "Resources/AppIcon.icns",
    "AppIcon.icns",
];
/// Pages that may name it, if none of [`FILES`] is there.
pub const PAGES: [&str; 8] = [
    "index.html",
    "public/index.html",
    "app/routes/__root.tsx",
    "src/routes/__root.tsx",
    "app/root.tsx",
    "src/root.tsx",
    "src/index.html",
    "web/index.html",
];
/// Files that templates bring along, so what a page names comes first.
pub const LAST_FILES: [&str; 5] = [
    "web/favicon.png",
    "static/favicon.svg",
    "static/favicon.ico",
    "static/favicon.png",
    "src/lib/assets/favicon.svg",
];

/// Names of icons that are taken from a page.
const MOST_NAMED: usize = 16;
/// Seconds until the picture of an owner is asked for again.
const LASTS: i64 = 24 * 60 * 60;

/// The files that `text` of `page`, one of [`PAGES`], may mean as its icon. They are as the page has
/// them, so they can lead anywhere.
pub fn named_in(page: &str, text: &str) -> Vec<String> {
    let is_html = is_html(page);
    let plain;
    let text = if is_html {
        text
    } else {
        plain = without_comments(text);
        &plain
    };
    let mut named = in_links(text, is_html);
    named.extend(in_objects(text));
    let named = named.iter().take(MOST_NAMED);
    named.flat_map(|name| places_of(name, page)).collect()
}

fn is_html(page: &str) -> bool {
    Path::new(page).extension().is_some_and(|it| it == "html")
}

/// Of `<link rel="icon" href="…">`.
fn in_links(text: &str, is_html: bool) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        if rest.starts_with("!--") {
            let end = ["-->", "--!>"].into_iter();
            // `<!-->` is a whole comment.
            let end = end
                .filter_map(|end| Some(rest.find(end)? + end.len()))
                .min();
            rest = end.map_or("", |end| &rest[end..]);
            continue;
        }
        let Some(tag) = without_prefix(rest, "link") else {
            continue;
        };
        let Some(attributes) = attributes(tag) else {
            continue;
        };
        let value = |name: &str| {
            let mut all = attributes.iter();
            let (_, value) = all.find(|(other, _)| other.eq_ignore_ascii_case(name))?;
            Some(if is_html {
                without_entities(value)
            } else {
                (*value).to_owned()
            })
        };
        if let (Some(rel), Some(href)) = (value("rel"), value("href"))
            && names_icon(&rel)
            // An expression.
            && (is_html || !href.starts_with('{'))
        {
            found.push(href);
        }
    }
    found
}

/// `text` after `prefix` in any case, if no more letters follow.
fn without_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (start, rest) = text.split_at_checked(prefix.len())?;
    let goes_on = |c: char| c.is_alphanumeric() || "-_.:".contains(c);
    (start.eq_ignore_ascii_case(prefix) && !rest.starts_with(goes_on)).then_some(rest)
}

/// Those of a tag, from after its name on. `None` if it does not end.
fn attributes(tag: &str) -> Option<Vec<(&str, &str)>> {
    let mut all = Vec::new();
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if rest.starts_with('>') {
            return Some(all);
        }
        let ends = |c: char| c.is_ascii_whitespace() || "=/><\"'".contains(c);
        let (name, after) = rest.split_at(rest.find(ends)?);
        let Some(value) = after.trim_start().strip_prefix('=') else {
            if name.is_empty() {
                return None;
            }
            rest = after;
            continue;
        };
        let value = value.trim_start();
        let quote = value.chars().next().filter(|c| "\"'".contains(*c));
        let value = if let Some(quote) = quote {
            let (value, after) = value[1..].split_once(quote)?;
            rest = after;
            value
        } else {
            let end = value.find(|c: char| c.is_ascii_whitespace() || c == '>')?;
            rest = &value[end..];
            &value[..end]
        };
        all.push((name, value));
    }
}

fn names_icon(rel: &str) -> bool {
    let mut words = rel.split_ascii_whitespace();
    words.any(|word| word.eq_ignore_ascii_case("icon"))
}

/// Of `{ rel: "icon", href: "…" }`.
fn in_objects(text: &str) -> Vec<String> {
    let named = text.split('}').filter_map(|object| {
        let is_icon = values(object, "rel").any(names_icon);
        let href = is_icon.then(|| values(object, "href").next())??;
        Some(href.to_owned())
    });
    named.collect()
}

/// What `key` has in an object, if it is a text in quotes.
fn values<'a>(object: &'a str, key: &str) -> impl Iterator<Item = &'a str> {
    object.match_indices(key).filter_map(move |(at, _)| {
        let (before, after) = (&object[..at], &object[at + key.len()..]);
        let quote = before.chars().next_back().filter(|c| "\"'".contains(*c));
        let (before, after) = match quote {
            Some(quote) => (&before[..before.len() - 1], after.strip_prefix(quote)?),
            None => (before, after),
        };
        let begins = |c: char| c.is_whitespace() || ",{".contains(c);
        if !before.is_empty() && !before.ends_with(begins) {
            return None;
        }
        let value = after.trim_start().strip_prefix(':')?.trim_start();
        let quote = value.chars().next().filter(|c| "\"'".contains(*c))?;
        Some(value[1..].split_once(quote)?.0)
    })
}

/// A script without its comments. What is in quotes stays.
fn without_comments(script: &str) -> String {
    let mut out = String::with_capacity(script.len());
    let mut quote = None;
    let mut chars = script.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(open) = quote {
            out.push(c);
            if c == '\\' {
                out.extend(chars.next());
            } else if c == open || (c == '\n' && open != '`') {
                quote = None;
            }
            continue;
        }
        match (c, chars.peek()) {
            // Else it is an address within text.
            ('/', Some('/')) if !out.ends_with(':') => {
                while chars.next_if(|c| *c != '\n').is_some() {}
                out.push(' ');
            }
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if (last, c) == ('*', '/') {
                        break;
                    }
                    last = c;
                }
                out.push(' ');
            }
            _ => {
                quote = Some(c).filter(|c| "\"'`".contains(*c));
                out.push(c);
            }
        }
    }
    out
}

/// With the characters that `&amp;` and the like stand for, as far as an address has them.
fn without_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let known = after.split_once(';').and_then(|(name, after)| {
            let c = match name {
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                "lt" => '<',
                "gt" => '>',
                _ => {
                    let code = name.strip_prefix('#')?;
                    let code = match code.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => code.parse(),
                    };
                    char::from_u32(code.ok()?)?
                }
            };
            Some((c, after))
        });
        if let Some((c, after)) = known {
            out.push(c);
            rest = after;
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Where the file can be that `page` calls `href`, from the project's folder on.
fn places_of(href: &str, page: &str) -> Vec<String> {
    let href = href.trim();
    let href = &href[..href.find(['?', '#']).unwrap_or(href.len())];
    let has_scheme = href.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    if has_scheme || href.starts_with("//") {
        return Vec::new();
    }
    let name = decoded(href.strip_prefix('/').unwrap_or(href));
    if name.is_empty() || name.contains('\0') {
        return Vec::new();
    }
    let mut places = vec![format!("public/{name}"), name.clone()];
    if let Some((folder, _)) = page.rsplit_once('/').filter(|_| is_html(page)) {
        let beside = [
            format!("{folder}/public/{name}"),
            format!("{folder}/{name}"),
        ];
        if href.starts_with('/') {
            places.extend(beside);
        } else {
            places.extend(beside.into_iter().rev());
        }
    }
    places
}

/// Without `%20` and the like, unless that is no text.
fn decoded(name: &str) -> String {
    let mut bytes = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let hex = (first == b'%').then(|| after.split_at_checked(2)).flatten();
        let byte = hex.and_then(|(hex, after)| {
            let is_hex = hex.iter().all(u8::is_ascii_hexdigit);
            let hex = str::from_utf8(hex).ok().filter(|_| is_hex)?;
            Some((u8::from_str_radix(hex, 16).ok()?, after))
        });
        let (byte, after) = byte.unwrap_or((first, after));
        bytes.push(byte);
        rest = after;
    }
    String::from_utf8(bytes).unwrap_or_else(|_| name.to_owned())
}

/// The pictures of owners, which are kept for when there is no connection. Nobody is named: a mark
/// stands for each.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Owners {
    /// The mark of the owner, by the ID of the project.
    of: HashMap<String, String>,
    /// By the mark.
    known: HashMap<String, Known>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Known {
    /// In seconds since 1970.
    asked_at: i64,
    /// A small PNG in Base64.
    picture: Option<String>,
}

impl Owners {
    /// `None` if the project has none, or an icon of its own.
    pub fn set(&mut self, project: &str, mark: Option<String>) {
        match mark {
            Some(mark) => self.of.insert(project.to_owned(), mark),
            None => self.of.remove(project),
        };
    }

    /// Forgets projects that are gone, and the pictures that no project has any more.
    pub fn keep_only(&mut self, projects: &HashSet<&str>) {
        self.of.retain(|project, _| projects.contains(&**project));
        let used: HashSet<&String> = self.of.values().collect();
        self.known.retain(|mark, _| used.contains(mark));
    }

    pub fn picture_for(&self, project: &str) -> Option<&str> {
        self.known.get(self.of.get(project)?)?.picture.as_deref()
    }

    /// Whether to ask for it `now`.
    pub fn is_due(&self, mark: &str, now: i64) -> bool {
        let known = self.known.get(mark);
        // The clock may have been set back.
        known.is_none_or(|known| !(0..LASTS).contains(&(now - known.asked_at)))
    }

    /// Without a new `picture`, the one that is known stays.
    pub fn answered(&mut self, mark: &str, now: i64, picture: Option<String>) {
        let old = self.known.remove(mark).and_then(|known| known.picture);
        let known = Known {
            asked_at: now,
            picture: picture.or(old),
        };
        self.known.insert(mark.to_owned(), known);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(page: &str, text: &str) -> Vec<String> {
        named_in(page, text)
    }

    #[test]
    fn a_page_names_its_icon() {
        let both = ["public/a.png", "a.png"];
        for link in [
            r#"<link rel="icon" href="/a.png">"#,
            "<LINK HREF='a.png?v=2#x' data-x REL='shortcut ICON' />",
            "<link href=a.png rel=icon>",
            r#"<link title="a > b" rel="icon" href=" a.png ">"#,
            r#"<link rel="&#105;con" href="&#x61;.png">"#,
            r#"<!-- <link rel="icon" href="old.png"> --><link rel="icon" href="a.png">"#,
            r#"<!--><link rel="icon" href="a.png">"#,
        ] {
            assert_eq!(names("index.html", link), both, "{link}");
        }
        for none in [
            r#"<link rel="stylesheet" href="a.css">"#,
            r#"<link rel="apple-touch-icon" href="a.png">"#,
            r#"<links rel="icon" href="a.png">"#,
            r#"<!-- <link rel="icon" href="a.png">"#,
            r#"<link rel="icon" href="a.png"#,
            r#"<link rel="icon" href="data:image/png;base64,AA">"#,
            r#"<link rel="icon" href="https://example.com/a.png">"#,
            r#"<link rel="icon" href="//example.com/a.png">"#,
            r#"<link rel="icon" href="%00">"#,
            r#"<link rel="icon">"#,
            "<",
            "<!--",
            "<link =",
        ] {
            assert_eq!(names("index.html", none), [""; 0], "{none}");
        }
    }

    #[test]
    fn a_script_names_its_icon() {
        let both = ["public/a.png", "a.png"];
        for script in [
            r#"<link rel="icon" href="/a.png" />"#,
            r#"links: [{ rel: "icon", type: "image/png", href: "/a.png" }]"#,
            r#"[{ "href": "a.png", 'rel': 'shortcut icon' }]"#,
            "// { rel: 'icon', href: 'old.png' }\n[{ rel: 'icon', href: 'a.png' }]",
            "/* { rel: 'icon', href: 'old.png' } */ [{ rel: 'icon', href: 'a.png' }]",
            "const a = 'https://x'; [{ rel: 'icon', href: 'a.png' }]",
        ] {
            assert_eq!(names("src/root.tsx", script), both, "{script}");
        }
        for none in [
            r"<link rel='icon' href={icon} />",
            r#"{ rel: "stylesheet", href: "a.css" }"#,
            r#"{ rel: "icon" }, { href: "a.png" }"#,
            r#"{ barrel: "icon", href: "a.png" }"#,
            r#"{ rel: "icon", href: icon }"#,
        ] {
            assert_eq!(names("src/root.tsx", none), [""; 0], "{none}");
        }
    }

    #[test]
    fn a_page_in_a_folder_means_files_beside_it_too() {
        let link = |href: &str| format!(r#"<link rel="icon" href="{href}">"#);
        assert_eq!(
            names("web/index.html", &link("/my%20icon.png")),
            [
                "public/my icon.png",
                "my icon.png",
                "web/public/my icon.png",
                "web/my icon.png"
            ]
        );
        let beside = names("web/index.html", &link("a.png"));
        assert_eq!(beside[2..], ["web/a.png", "web/public/a.png"]);
        assert_eq!(names("index.html", &link("50%.png"))[1], "50%.png");
    }

    #[test]
    fn a_page_cannot_name_icons_without_end() {
        let many = r#"<link rel="icon" href="a.png">"#.repeat(MOST_NAMED + 1);
        assert_eq!(names("index.html", &many).len(), MOST_NAMED * 2);
    }

    #[test]
    fn an_owner_is_asked_about_once_a_day() {
        let mut owners = Owners::default();
        assert!(owners.is_due("o", 100));
        owners.answered("o", 100, Some("p".into()));
        assert!(!owners.is_due("o", 100 + LASTS - 1));
        assert!(owners.is_due("o", 100 + LASTS));
        assert!(owners.is_due("o", 99), "the clock was set back");
        owners.set("a", Some("o".into()));
        owners.answered("o", 100 + LASTS, None);
        assert_eq!(owners.picture_for("a"), Some("p"), "it is kept");
        assert!(!owners.is_due("o", 101 + LASTS));
    }

    #[test]
    fn a_picture_goes_with_the_last_project_that_has_it() {
        let mut owners = Owners::default();
        for project in ["a", "b"] {
            owners.set(project, Some("o".into()));
        }
        owners.answered("o", 1, Some("p".into()));
        owners.keep_only(&HashSet::from(["b"]));
        assert_eq!(owners.picture_for("a"), None);
        assert_eq!(owners.picture_for("b"), Some("p"));
        owners.keep_only(&HashSet::new());
        assert_eq!(owners, Owners::default());
    }
}
