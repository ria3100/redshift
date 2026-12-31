// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a change of a file looks like, line by line.

use redshift_core::detail::PatchHunk;
use similar::{ChangeTag, TextDiff};

/// Lines around a change.
const CONTEXT: usize = 3;

/// `old` is `None` for a new file.
pub(crate) fn hunks(old: Option<&str>, new: &str) -> Vec<PatchHunk> {
    let number = |index: usize| u32::try_from(index).unwrap_or(u32::MAX);
    let diff = TextDiff::from_lines(old.unwrap_or_default(), new);
    let groups = diff.grouped_ops(CONTEXT);
    let hunks = groups.iter().filter_map(|group| {
        let first = group.first()?;
        let begins = |range: std::ops::Range<usize>| number(range.start).saturating_add(1);
        let changes = group.iter().flat_map(|part| diff.iter_changes(part));
        Some(PatchHunk {
            old: if old.is_some() {
                begins(first.old_range())
            } else {
                0
            },
            new: begins(first.new_range()),
            lines: changes
                .map(|change| {
                    let mark = match change.tag() {
                        ChangeTag::Equal => ' ',
                        ChangeTag::Delete => '-',
                        ChangeTag::Insert => '+',
                    };
                    format!("{mark}{}", change.value().trim_end_matches(['\n', '\r']))
                })
                .collect(),
        })
    });
    hunks.collect()
}

/// Of a diff of one file. What comes before the first hunk is left out.
pub(crate) fn unified(diff: &str) -> Vec<PatchHunk> {
    let mut hunks: Vec<PatchHunk> = Vec::new();
    for line in diff.lines() {
        if let Some((old, new)) = begins(line) {
            hunks.push(PatchHunk {
                old,
                new,
                lines: Vec::new(),
            });
        } else if let Some(hunk) = hunks.last_mut()
            && line.starts_with([' ', '+', '-'])
        {
            hunk.lines.push(line.to_owned());
        }
    }
    hunks
}

/// `@@ -3,7 +3,8 @@`
fn begins(line: &str) -> Option<(u32, u32)> {
    let (old, new) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let number = |range: &str| {
        let end = range.find(|digit: char| !digit.is_ascii_digit());
        range[..end.unwrap_or(range.len())].parse().ok()
    };
    Some((number(old)?, number(new)?))
}
