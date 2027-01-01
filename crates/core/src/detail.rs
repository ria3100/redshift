// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What came of a tool call, within limits. It is kept apart from the conversation, which is
//! written again and again.

use serde::{Deserialize, Serialize};

/// Bytes kept of the start and the end of an output.
const MAX_START: usize = 16_000;
const MAX_END: usize = 8_000;
/// Characters kept of a line.
const MAX_LINE: usize = 2_000;
/// Lines and bytes kept of a change to a file.
const MAX_PATCH_LINES: usize = 600;
const MAX_PATCH_BYTES: usize = 48_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Detail {
    Text(Excerpt),
    /// Why the agent's own reviewer did not allow the call.
    Denied(Excerpt),
    Patch(Patch),
    /// Lines `first` and on of a file that has `total`.
    Read {
        first: usize,
        count: usize,
        total: usize,
    },
}

/// A text without its middle if it is long.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excerpt {
    pub start: Vec<String>,
    /// Lines between the two that were not kept.
    pub omitted: usize,
    pub end: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patch {
    pub hunks: Vec<PatchHunk>,
    /// Lines at the end that were not kept.
    pub omitted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchHunk {
    /// The numbers of its first line before and after.
    pub old: u32,
    pub new: u32,
    /// Each begins with a space, `+` or `-`.
    pub lines: Vec<String>,
}

impl Excerpt {
    pub fn of(text: &str) -> Self {
        let lines: Vec<String> = text.trim_end().lines().map(short).collect();
        let fits = |lines: &mut dyn Iterator<Item = &String>, limit: usize| {
            let mut size = 0;
            lines
                .take_while(|line| {
                    size += line.len() + 1;
                    size <= limit
                })
                .count()
        };
        let all: usize = lines.iter().map(|line| line.len() + 1).sum();
        if all <= MAX_START + MAX_END {
            return Self {
                start: lines,
                ..Self::default()
            };
        }
        let start = fits(&mut lines.iter(), MAX_START);
        let end = fits(&mut lines[start..].iter().rev(), MAX_END);
        Self {
            omitted: lines.len() - start - end,
            end: lines[lines.len() - end..].to_vec(),
            start: lines[..start].to_vec(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.start.is_empty() && self.end.is_empty()
    }
}

impl Patch {
    pub fn of(hunks: impl IntoIterator<Item = PatchHunk>) -> Self {
        let mut patch = Self::default();
        let (mut lines, mut bytes) = (0, 0);
        for hunk in hunks {
            let mut kept = Vec::new();
            for line in hunk.lines {
                let line = short(&line);
                lines += 1;
                bytes += line.len();
                if patch.omitted > 0 || lines > MAX_PATCH_LINES || bytes > MAX_PATCH_BYTES {
                    patch.omitted += 1;
                } else {
                    kept.push(line);
                }
            }
            if !kept.is_empty() {
                patch.hunks.push(PatchHunk {
                    lines: kept,
                    ..hunk
                });
            }
        }
        patch
    }
}

fn short(line: &str) -> String {
    match line.char_indices().nth(MAX_LINE) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_output_keeps_both_ends() {
        let short = Excerpt::of("a\nb\n");
        assert_eq!((short.start.len(), short.omitted), (2, 0));
        let lines: Vec<String> = (0..10_000).map(|n| format!("line {n}")).collect();
        let long = Excerpt::of(&lines.join("\n"));
        assert_eq!(long.start[0], "line 0");
        assert_eq!(long.end.last().unwrap(), "line 9999");
        assert_eq!(long.start.len() + long.omitted + long.end.len(), 10_000);
        let size: usize = long.start.iter().chain(&long.end).map(String::len).sum();
        assert!(size < MAX_START + MAX_END, "{size} bytes");
        assert!(Excerpt::of(&"é".repeat(100_000)).start[0].len() < 2 * MAX_LINE + 4);
    }

    #[test]
    fn a_long_change_is_cut_at_its_end() {
        let hunk = |count: usize| PatchHunk {
            old: 1,
            new: 1,
            lines: vec!["+x".to_owned(); count],
        };
        let patch = Patch::of([hunk(500), hunk(500), hunk(5)]);
        assert_eq!(patch.hunks.len(), 2);
        assert_eq!(patch.omitted, 1005 - MAX_PATCH_LINES);
    }
}
