// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reads `git diff-tree -p` output.

/// Lines of one file that are kept; more are of no use to a reader and slow to draw.
const MAX_FILE_LINES: usize = 3000;
/// Lines of all files together.
const MAX_LINES: usize = 20_000;
/// Characters of a line that are kept (minified files).
const MAX_LINE_LENGTH: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    /// The new path, or the old one of a deleted file.
    pub path: String,
    /// Where a renamed file was.
    pub old_path: Option<String>,
    pub change: Change,
    pub added: usize,
    pub removed: usize,
    pub binary: bool,
    /// Lines are left out of `hunks`; the counts are still of all of them.
    pub cut: bool,
    pub hunks: Vec<Hunk>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// What Git says the lines are in, such as a function.
    pub context: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Same,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

/// Lines left in the hunk being read. They tell its content from headers that look like it.
#[derive(Default)]
struct Position {
    old: u32,
    new: u32,
    old_left: u32,
    new_left: u32,
}

pub(crate) fn parse(patch: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut at = Position::default();
    let (mut kept_of_all, mut kept_of_file) = (0, 0);
    for line in patch.split_terminator('\n') {
        if at.old_left == 0 && at.new_left == 0 {
            if let Some(names) = line.strip_prefix("diff --git ") {
                files.push(FileDiff {
                    path: same_name(names).unwrap_or_default(),
                    old_path: None,
                    change: Change::Modified,
                    added: 0,
                    removed: 0,
                    binary: false,
                    cut: false,
                    hunks: Vec::new(),
                });
                kept_of_file = 0;
                continue;
            }
            let Some(file) = files.last_mut() else {
                continue;
            };
            if let Some((position, context)) = hunk_header(line) {
                at = position;
                if !file.cut {
                    file.hunks.push(Hunk {
                        context: context.to_owned(),
                        lines: Vec::new(),
                    });
                }
            } else {
                file_header(file, line);
            }
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        let (kind, old, new) = match line.as_bytes().first() {
            Some(b'+') => (LineKind::Added, None, Some(at.new)),
            Some(b'-') => (LineKind::Removed, Some(at.old), None),
            // "\ No newline at end of file"
            Some(b'\\') => continue,
            _ => (LineKind::Same, Some(at.old), Some(at.new)),
        };
        if old.is_some() {
            at.old += 1;
            at.old_left = at.old_left.saturating_sub(1);
        }
        if new.is_some() {
            at.new += 1;
            at.new_left = at.new_left.saturating_sub(1);
        }
        match kind {
            LineKind::Added => file.added += 1,
            LineKind::Removed => file.removed += 1,
            LineKind::Same => {}
        }
        if kept_of_file >= MAX_FILE_LINES || kept_of_all >= MAX_LINES {
            file.cut = true;
            continue;
        }
        kept_of_all += 1;
        kept_of_file += 1;
        if let Some(hunk) = file.hunks.last_mut() {
            hunk.lines.push(DiffLine {
                kind,
                old,
                new,
                text: kept(line.get(1..).unwrap_or_default()),
            });
        }
    }
    files
}

/// What is kept of a line.
pub(crate) fn kept(line: &str) -> String {
    let line = line.trim_end_matches('\r');
    line.chars().take(MAX_LINE_LENGTH).collect()
}

fn file_header(file: &mut FileDiff, line: &str) {
    if line.starts_with("new file mode") {
        file.change = Change::Added;
    } else if line.starts_with("deleted file mode") {
        file.change = Change::Deleted;
    } else if let Some(from) = line.strip_prefix("rename from ") {
        file.change = Change::Renamed;
        file.old_path = Some(unquote(from));
    } else if let Some(to) = line.strip_prefix("rename to ") {
        file.path = unquote(to);
    } else if line.starts_with("Binary files ") {
        file.binary = true;
    } else if let Some(name) = line
        .strip_prefix("--- ")
        .or_else(|| line.strip_prefix("+++ "))
    {
        // Git ends a name that has spaces with a tab here.
        let name = unquote(name.trim_end_matches('\t'));
        if let Some(path) = name.strip_prefix("a/").or_else(|| name.strip_prefix("b/")) {
            path.clone_into(&mut file.path);
        }
    }
}

/// The path in `a/<path> b/<path>`, which files without `---` and `+++` lines (binary, empty, or
/// only another mode) are named by. A rename says its names on lines of their own.
fn same_name(names: &str) -> Option<String> {
    let half = names.len().checked_sub(1)? / 2;
    let (old, new) = (names.get(..half)?, names.get(half + 1..)?);
    let (old, new) = (unquote(old), unquote(new));
    let path = old.strip_prefix("a/")?;
    (Some(path) == new.strip_prefix("b/")).then(|| path.to_owned())
}

/// Undoes Git's C-style quoting of unusual names.
fn unquote(name: &str) -> String {
    let Some(inner) = name
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    else {
        return name.to_owned();
    };
    let mut out = Vec::new();
    let mut bytes = inner.bytes().peekable();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        match bytes.next() {
            Some(b'n') => out.push(b'\n'),
            Some(b't') => out.push(b'\t'),
            Some(b'r') => out.push(b'\r'),
            Some(first @ b'0'..=b'7') => {
                let mut value = u32::from(first - b'0');
                for _ in 0..2 {
                    if let Some(digit) = bytes.next_if(|b| (b'0'..=b'7').contains(b)) {
                        value = value * 8 + u32::from(digit - b'0');
                    }
                }
                out.push(u8::try_from(value).unwrap_or(b'?'));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `@@ -1,2 +3,4 @@ context`
fn hunk_header(line: &str) -> Option<(Position, &str)> {
    let (ranges, context) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |text: &str| -> Option<(u32, u32)> {
        match text.split_once(',') {
            Some((start, length)) => Some((start.parse().ok()?, length.parse().ok()?)),
            None => Some((text.parse().ok()?, 1)),
        }
    };
    let ((old, old_left), (new, new_left)) = (range(old)?, range(new)?);
    let position = Position {
        old,
        new,
        old_left,
        new_left,
    };
    Some((position, context.trim_start()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_numbered_and_counted() {
        let files = parse(concat!(
            "diff --git a/x.rs b/x.rs\n",
            "index 1..2 100644\n",
            "--- a/x.rs\n",
            "+++ b/x.rs\n",
            "@@ -4,3 +4,3 @@ fn main() {\n",
            " a\n",
            "--- b\n",
            "+++ c\n",
            " d\n",
            "\\ No newline at end of file\n",
        ));
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(
            (file.path.as_str(), file.added, file.removed),
            ("x.rs", 1, 1)
        );
        assert_eq!(file.hunks[0].context, "fn main() {");
        let lines: Vec<_> = file.hunks[0]
            .lines
            .iter()
            .map(|line| (line.old, line.new, line.text.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (Some(4), Some(4), "a"),
                (Some(5), None, "-- b"),
                (None, Some(5), "++ c"),
                (Some(6), Some(6), "d")
            ],
            "content that looks like a header stays content"
        );
    }

    #[test]
    fn files_without_text_have_names() {
        let files = parse(concat!(
            "diff --git a/a b.png b/a b.png\n",
            "new file mode 100644\n",
            "index 0..1\n",
            "Binary files /dev/null and b/a b.png differ\n",
            "diff --git a/old b/new\n",
            "similarity index 100%\n",
            "rename from old\n",
            "rename to new\n",
            "diff --git \"a/\\343\\201\\202\" \"b/\\343\\201\\202\"\n",
            "deleted file mode 100644\n",
        ));
        assert_eq!(
            (files[0].path.as_str(), files[0].change),
            ("a b.png", Change::Added)
        );
        assert!(files[0].binary, "no text to show");
        assert_eq!(
            (files[1].path.as_str(), files[1].old_path.as_deref()),
            ("new", Some("old"))
        );
        assert_eq!(
            (files[2].path.as_str(), files[2].change),
            ("あ", Change::Deleted)
        );
    }

    #[test]
    fn names_with_any_characters_are_read_as_they_are() {
        let files = parse(concat!(
            "diff --git \"a/a\\nb\" \"b/c\\t\\342\\200\\256d\"\n",
            "similarity index 100%\n",
            "rename from \"a\\nb\"\n",
            "rename to \"c\\t\\342\\200\\256d\"\n",
            "diff --git \"a/x\\377\" \"b/x\\377\"\n",
            "new file mode 100644\n",
        ));
        let [renamed, not_utf8] = &files[..] else {
            panic!("{files:?}");
        };
        assert_eq!(renamed.old_path.as_deref(), Some("a\nb"));
        assert_eq!(renamed.path, "c\t\u{202E}d");
        assert_eq!(not_utf8.path, "x\u{FFFD}");
    }

    #[test]
    fn long_files_are_cut_but_counted() {
        use std::fmt::Write as _;
        let mut patch = String::from("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -0,0 +1,4000 @@\n");
        for n in 0..4000 {
            let _ = writeln!(patch, "+{n}");
        }
        let files = parse(&patch);
        assert_eq!(files[0].added, 4000);
        assert_eq!(files[0].hunks[0].lines.len(), MAX_FILE_LINES);
        assert!(files[0].cut, "says so");
    }
}
