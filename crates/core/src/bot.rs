// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A bot is a folder: `SOUL.md` says who it is and how it works, in plain Markdown with its name as
//! the heading, and `skills/<name>/SKILL.md` how it does a particular thing. A project's bots come
//! with its repository, so nothing in them is trusted.

use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::text::visible;

pub const SOUL: &str = "SOUL.md";
pub const SKILLS: &str = "skills";
pub const SKILL: &str = "SKILL.md";

/// Around the front matter of a skill.
const FENCE: &str = "---";
/// Characters of a folder name made from a bot's name.
const MAX_FOLDER_NAME: usize = 60;
/// Characters of a description.
const MAX_DESCRIPTION: usize = 400;

/// The parts of a `SOUL.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Soul {
    /// The heading, if the text begins with one.
    pub name: Option<String>,
    /// What follows the heading.
    pub body: String,
}

impl Soul {
    pub fn parse(text: &str) -> Self {
        let text = text.trim_start_matches('\u{FEFF}').trim();
        let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
        match heading(first) {
            Some(name) => Self {
                name: Some(name.to_owned()),
                body: rest.trim().to_owned(),
            },
            None => Self {
                name: None,
                body: text.to_owned(),
            },
        }
    }

    pub fn write(&self) -> String {
        let heading = self.name.as_ref().map(|name| format!("# {name}"));
        let body = Some(self.body.trim()).filter(|body| !body.is_empty());
        let mut text = heading
            .as_deref()
            .into_iter()
            .chain(body)
            .collect::<Vec<_>>()
            .join("\n\n");
        text.push('\n');
        text
    }

    /// The first paragraph, to be shown.
    pub fn description(&self) -> String {
        first_paragraph(&self.body)
    }
}

/// How a bot does a particular thing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    /// Its folder in [`SKILLS`], which is its name.
    pub name: String,
    /// When to use it, to be shown.
    pub description: String,
}

impl Skill {
    pub fn parse(name: &str, text: &str) -> Self {
        let text = text.trim_start_matches('\u{FEFF}');
        let (front, body) = front_matter(text).unwrap_or(("", text));
        Self {
            name: name.to_owned(),
            description: description(front)
                .map(|text| shown(&text))
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| first_paragraph(body)),
        }
    }
}

/// The instructions of a bot whose skills are in `folder`, for any agent that can read files.
pub fn with_skills(instructions: &str, skills: &[Skill], folder: &Path) -> String {
    let mut text = instructions.trim().to_owned();
    if skills.is_empty() {
        return text;
    }
    text.push_str(
        "\n\n# Your skills\n\nEach is a file with instructions for a particular kind of work. When \
         one fits what you are about to do, read its file first and follow it. Paths in it are \
         relative to its own folder.\n",
    );
    for skill in skills {
        let path = folder.join(&skill.name).join(SKILL);
        let _ = write!(text, "\n- {}: {}", skill.name, path.display());
        if !skill.description.is_empty() {
            let _ = write!(text, "\n  {}", skill.description);
        }
    }
    text
}

fn heading(line: &str) -> Option<&str> {
    let name = line.trim_start_matches('#');
    let level = line.len() - name.len();
    ((1..=6).contains(&level) && name.starts_with([' ', '\t']))
        .then(|| name.trim())
        .filter(|name| !name.is_empty())
}

fn first_paragraph(text: &str) -> String {
    let mut lines = Vec::new();
    let mut in_code = false;
    for line in text.lines().map(str::trim) {
        let is_fence = line.starts_with("```") || line.starts_with("~~~");
        in_code ^= is_fence;
        let is_prose = !in_code
            && !is_fence
            && !line.is_empty()
            && heading(line).is_none()
            && !["- ", "* ", "+ ", ">", "|", "<!--"]
                .iter()
                .any(|mark| line.starts_with(mark));
        if is_prose {
            lines.push(line);
        } else if !lines.is_empty() {
            break;
        }
    }
    shown(&lines.join(" "))
}

/// One line without hidden characters, cut if it is long.
fn shown(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = visible(&line);
    match line.char_indices().nth(MAX_DESCRIPTION) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.into_owned(),
    }
}

/// The front matter and what follows it, if the text begins with one.
fn front_matter(text: &str) -> Option<(&str, &str)> {
    let mut lines = text.split_inclusive('\n');
    let start = lines.next().filter(|line| line.trim_end() == FENCE)?.len();
    let mut end = start;
    for line in lines {
        let next = end + line.len();
        if line.trim_end() == FENCE {
            return Some((&text[start..end], &text[next..]));
        }
        end = next;
    }
    None
}

/// The value of `description`, with the lines that continue it. The rest of YAML is not read.
fn description(front: &str) -> Option<String> {
    let mut lines = front.lines();
    let first = lines.find_map(|line| line.strip_prefix("description:"))?;
    let first = first.trim();
    let is_block = matches!(first, "|" | ">" | "|-" | ">-" | "|+" | ">+");
    let mut parts = Vec::new();
    if !is_block {
        parts.push(first);
    }
    parts.extend(
        lines
            .take_while(|line| line.trim().is_empty() || line.starts_with([' ', '\t']))
            .map(str::trim),
    );
    let text = parts.join(" ").trim().to_owned();
    let quoted = |quote: char| {
        text.strip_prefix(quote)
            .and_then(|text| text.strip_suffix(quote))
    };
    Some(match (quoted('"'), quoted('\'')) {
        _ if is_block => text,
        (Some(inner), _) => inner.replace("\\\"", "\"").replace("\\\\", "\\"),
        (_, Some(inner)) => inner.replace("''", "'"),
        _ => text,
    })
}

/// The name of a new folder for a bot called `name`.
pub fn folder_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(MAX_FOLDER_NAME)
        .collect();
    let safe = safe.trim_matches('-');
    if safe.is_empty() {
        "bot".to_owned()
    } else {
        safe.to_owned()
    }
}

/// Whether a bot or a skill can be in a folder with this name: one part of a path, not hidden, and
/// without what has a meaning in an agent's rules about files.
pub fn is_folder_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && name.trim() == name && is_plain(name)
}

/// Whether no character of `text` has a meaning in an agent's rules about files, or is hidden.
pub fn is_plain(text: &str) -> bool {
    text.chars()
        .all(|c| !c.is_ascii() || c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '))
        && visible(text) == text
}

/// Whether two bots would be taken for each other.
pub fn same_name(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(text: &str) -> (Option<String>, String, String) {
        let soul = Soul::parse(text);
        let description = soul.description();
        (soul.name, description, soul.body)
    }

    #[test]
    fn a_soul_has_a_name_and_a_description() {
        assert_eq!(
            parts("\u{FEFF}\n# Reviewer\r\n\r\nReads diffs\r\nand tests.\r\n\r\n## Rules\r\n- One"),
            (
                Some("Reviewer".into()),
                "Reads diffs and tests.".into(),
                "Reads diffs\r\nand tests.\r\n\r\n## Rules\r\n- One".into()
            )
        );
        assert_eq!(
            parts("Just text\n\n# Later"),
            (None, "Just text".into(), "Just text\n\n# Later".into())
        );
        assert_eq!(parts("#hash"), (None, "#hash".into(), "#hash".into()));
        assert_eq!(parts(""), (None, String::new(), String::new()));
    }

    #[test]
    fn a_description_is_prose_without_hidden_characters() {
        let of = |body: &str| first_paragraph(body);
        assert_eq!(
            of("## Role\n- a\n\n```\ncode\n```\nDoes this."),
            "Does this."
        );
        assert_eq!(of("a\u{202E}b"), "a⟨U+202E⟩b");
        assert_eq!(of(&"あ".repeat(500)).chars().count(), MAX_DESCRIPTION + 1);
        assert_eq!(of("- only\n- a list"), "");
    }

    #[test]
    fn what_is_written_reads_the_same() {
        for (name, body) in [
            (Some("C#"), "One\n\n---\nTwo"),
            (Some("# x"), ""),
            (None, "Text"),
        ] {
            let soul = Soul {
                name: name.map(str::to_owned),
                body: body.into(),
            };
            assert_eq!(Soul::parse(&soul.write()), soul);
        }
    }

    #[test]
    fn a_skill_says_when_to_use_it() {
        let of = |text: &str| Skill::parse("x", text).description;
        assert_eq!(of("# Release\n\nMakes a release."), "Makes a release.");
        assert_eq!(
            of("---\nname: r\ndescription: \"For \\\"it\\\"\"\n---\nB"),
            "For \"it\""
        );
        assert_eq!(
            of("---\ndescription: >-\n  One\n  two\nname: x\n---\nB"),
            "One two"
        );
        assert_eq!(of("---\nname: x\n---\n# T\n\nBody"), "Body");
        assert_eq!(of("---\ndescription: open"), "--- description: open");
    }

    #[test]
    fn skills_are_listed_with_their_files() {
        assert_eq!(with_skills("Do\n", &[], Path::new("/s")), "Do");
        let text = with_skills(
            "Do",
            &[Skill::parse("ship it", "Ships.")],
            Path::new("/a b"),
        );
        assert!(text.starts_with("Do\n\n# Your skills"));
        assert!(
            text.ends_with("\n- ship it: /a b/ship it/SKILL.md\n  Ships."),
            "{text}"
        );
    }

    #[test]
    fn folder_names_stay_one_part_of_a_path_and_no_rule() {
        assert_eq!(folder_name("コード レビュー"), "コード-レビュー");
        assert_eq!(folder_name("../../etc/passwd"), "etc-passwd");
        assert_eq!(folder_name("..."), "bot");
        assert_eq!(folder_name(&"あ".repeat(200)).chars().count(), 60);
        for name in ["review", "コード レビュー", "a.b-c_d"] {
            assert!(is_folder_name(name), "{name}");
        }
        for name in [
            "",
            ".hidden",
            "..",
            "a/b",
            "a),Bash",
            "a*",
            "a,b",
            "a\nb",
            "a ",
            "a\u{202E}b",
            "[a]",
        ] {
            assert!(!is_folder_name(name), "{name}");
        }
        assert!(same_name(" Reviewer", "REVIEWER"));
    }
}
