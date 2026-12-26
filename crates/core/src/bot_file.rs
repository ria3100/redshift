// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A project's bots: Markdown files with `name` and `description` in their front matter and the
//! instructions as their text. They come with the repository, so nothing in them is trusted.

use std::borrow::Cow;

/// The marks around the front matter.
const FENCE: &str = "---";
/// Characters of a file name made from a bot's name.
const MAX_FILE_NAME: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotFile {
    pub name: Option<String>,
    pub description: Option<String>,
    pub instructions: String,
}

/// Why the front matter cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadFrontMatter {
    /// It has no end.
    Open,
    /// This line, counted from 1, is not a key with a value of one line.
    Line(usize),
}

impl BotFile {
    pub fn parse(text: &str) -> Result<Self, BadFrontMatter> {
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let Some((front, body)) = split(text)? else {
            return Ok(Self {
                instructions: text.trim().to_owned(),
                ..Self::default()
            });
        };
        let mut file = Self {
            instructions: body.trim().to_owned(),
            ..Self::default()
        };
        // The key that lines with an indent belong to is one that is read here.
        let mut inside = false;
        for (index, line) in front.lines().enumerate() {
            // The first line is the fence.
            let bad = BadFrontMatter::Line(index + 2);
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            if line.starts_with([' ', '\t', '-']) {
                if inside {
                    return Err(bad);
                }
                continue;
            }
            let (key, value) = line.split_once(':').ok_or(bad)?;
            let field = match key.trim_end() {
                "name" => &mut file.name,
                "description" => &mut file.description,
                _ => {
                    inside = false;
                    continue;
                }
            };
            inside = true;
            // Which of two would count is not clear to who reads the file.
            if field.is_some() {
                return Err(bad);
            }
            *field = Some(scalar(value).ok_or(bad)?);
        }
        for field in [&mut file.name, &mut file.description] {
            *field = field.take().filter(|value| !value.is_empty());
        }
        Ok(file)
    }

    /// The text of a file with this content. What else the front matter of `original` says stays.
    pub fn write(&self, original: &str) -> Result<String, BadFrontMatter> {
        let original = original.strip_prefix('\u{FEFF}').unwrap_or(original);
        let front = split(original)?.map_or("", |(front, _)| front);
        let mut lines = vec![FENCE.to_owned()];
        for (key, value) in [("name", &self.name), ("description", &self.description)] {
            if let Some(value) = value {
                lines.push(format!("{key}: {}", quoted(value)));
            }
        }
        let others = front.lines().filter(|line| {
            !line
                .split_once(':')
                .is_some_and(|(key, _)| matches!(key.trim_end(), "name" | "description"))
        });
        lines.extend(others.map(str::to_owned));
        lines.extend([FENCE.to_owned(), String::new()]);
        let instructions = self.instructions.trim();
        if !instructions.is_empty() {
            lines.extend(instructions.lines().map(str::to_owned));
        }
        let end = if original.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut text = lines.join(end);
        text.push_str(end);
        Ok(text)
    }
}

/// The front matter and what follows it, if the text begins with one.
fn split(text: &str) -> Result<Option<(&str, &str)>, BadFrontMatter> {
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next().filter(|line| line.trim_end() == FENCE) else {
        return Ok(None);
    };
    let start = first.len();
    let mut end = start;
    for line in lines {
        let next = end + line.len();
        if line.trim_end() == FENCE {
            return Ok(Some((&text[start..end], &text[next..])));
        }
        end = next;
    }
    Err(BadFrontMatter::Open)
}

/// A value of one line, plain or in quotes; `None` for everything else YAML has.
fn scalar(value: &str) -> Option<String> {
    let value = value.trim();
    let mut chars = value.chars();
    let quote = match chars.next() {
        None | Some('#') => return Some(String::new()),
        Some(quote @ ('"' | '\'')) => quote,
        Some('|' | '>' | '&' | '*' | '!' | '[' | '{' | '%' | '@' | '`') => return None,
        Some(_) => {
            let plain = value.split_once(" #").map_or(value, |(plain, _)| plain);
            return (!plain.contains(": ")).then(|| plain.trim_end().to_owned());
        }
    };
    let mut text = String::new();
    let rest = loop {
        match chars.next()? {
            '\\' if quote == '"' => match chars.next()? {
                c @ ('"' | '\\') => text.push(c),
                _ => return None,
            },
            c if c == quote => {
                if quote == '\'' && chars.as_str().starts_with('\'') {
                    chars.next();
                    text.push(quote);
                } else {
                    break chars.as_str().trim();
                }
            }
            c => text.push(c),
        }
    };
    (rest.is_empty() || rest.starts_with('#')).then(|| text.trim().to_owned())
}

/// `value` as [`scalar`] and other readers of YAML take it for the same text.
fn quoted(value: &str) -> Cow<'_, str> {
    let plain = value.starts_with(char::is_alphabetic)
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | ',' | '/'))
        && !matches!(
            value.to_ascii_lowercase().as_str(),
            "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "y" | "n"
        );
    if plain {
        Cow::Borrowed(value)
    } else {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        Cow::Owned(format!("\"{escaped}\""))
    }
}

/// The name of a new file for a bot called `name`, without an extension. It is one part of a path
/// and not hidden.
pub fn file_stem(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(MAX_FILE_NAME)
        .collect();
    let safe = safe.trim_matches('-');
    if safe.is_empty() {
        "bot".to_owned()
    } else {
        safe.to_owned()
    }
}

/// Whether `name` is that of a file a bot can be in: one part of a path, not hidden.
pub fn is_bot_file(name: &str) -> bool {
    name.strip_suffix(".md")
        .is_some_and(|stem| !stem.is_empty() && !name.starts_with('.') && !name.contains('/'))
}

/// Whether two bots would be taken for each other.
pub fn same_name(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<(String, String, String), BadFrontMatter> {
        BotFile::parse(text).map(|file| {
            (
                file.name.unwrap_or_default(),
                file.description.unwrap_or_default(),
                file.instructions,
            )
        })
    }

    fn read(name: &str, description: &str, instructions: &str) -> (String, String, String) {
        (name.into(), description.into(), instructions.into())
    }

    #[test]
    fn a_file_has_a_name_a_description_and_instructions() {
        assert_eq!(
            parse(
                "---\nname: Reviewer\ndescription: \"Reads \\\"diffs\\\"\" # c\n---\n\nReview.\n---\nEnd\n"
            ),
            Ok(read("Reviewer", "Reads \"diffs\"", "Review.\n---\nEnd"))
        );
        assert_eq!(
            parse("\u{FEFF}---\r\nname: 'It''s'\r\n---\r\nDo\r\n"),
            Ok(read("It's", "", "Do"))
        );
        assert_eq!(parse("Just text"), Ok(read("", "", "Just text")));
        assert_eq!(parse(""), Ok(read("", "", "")));
    }

    #[test]
    fn other_keys_are_passed_over() {
        let text = "---\ntools:\n  - Bash\n  - Edit\nmodel: {a: b}\n# note\nname: R\nmore: |\n  name: X\n---\nDo";
        assert_eq!(parse(text), Ok(read("R", "", "Do")));
    }

    #[test]
    fn front_matter_that_is_not_understood_is_an_error() {
        assert_eq!(parse("---\nname: R\nDo"), Err(BadFrontMatter::Open));
        for (text, line) in [
            ("---\nname: |\n  R\n---\n", 2),
            ("---\nname:\n  R\n---\n", 3),
            ("---\nname: R\n  and more\n---\n", 3),
            ("---\nname: [R]\n---\n", 2),
            ("---\nname: \"R\n---\n", 2),
            ("---\nname: \"R\" x\n---\n", 2),
            ("---\nname: \"a\\nb\"\n---\n", 2),
            ("---\nname: a: b\n---\n", 2),
            ("---\nname: R\nname: S\n---\n", 3),
            ("---\nname: R\nnonsense\n---\n", 3),
        ] {
            assert_eq!(parse(text), Err(BadFrontMatter::Line(line)), "{text}");
        }
    }

    #[test]
    fn what_is_written_reads_the_same() {
        for name in [
            "Reviewer",
            "整理: 係",
            "a # b",
            "\"q\" \\",
            "yes",
            "- x",
            "it's",
            "7",
        ] {
            let file = BotFile {
                name: Some(name.into()),
                description: Some("Does: this".into()),
                instructions: "One\n\n---\nTwo".into(),
            };
            let text = file.write("").unwrap();
            assert_eq!(BotFile::parse(&text).as_ref(), Ok(&file), "{text}");
        }
    }

    #[test]
    fn writing_keeps_the_other_keys() {
        let file = BotFile {
            name: Some("New".into()),
            description: None,
            instructions: "Do".into(),
        };
        assert_eq!(
            file.write("---\nname: Old\ntools:\n  - Bash\ndescription: D\n---\nX")
                .unwrap(),
            "---\nname: New\ntools:\n  - Bash\n---\n\nDo\n"
        );
        assert_eq!(
            file.write("---\r\nname: Old\r\n---\r\nX").unwrap(),
            "---\r\nname: New\r\n---\r\n\r\nDo\r\n"
        );
        assert!(file.write("---\nname: Old").is_err());
    }

    #[test]
    fn file_names_stay_in_their_folder() {
        assert_eq!(file_stem("コード レビュー"), "コード-レビュー");
        assert_eq!(file_stem("../../etc/passwd"), "etc-passwd");
        assert_eq!(file_stem("..."), "bot");
        assert_eq!(file_stem(&"あ".repeat(200)).chars().count(), 60);
        assert!(is_bot_file("review.md") && is_bot_file("コード.md"));
        for name in [".md", ".hidden.md", "../x.md", "a/b.md", "x.txt", ""] {
            assert!(!is_bot_file(name), "{name}");
        }
        assert!(same_name(" Reviewer", "REVIEWER"));
    }
}
