// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A call of a tool as the protocol tells it.

use std::fmt::Write as _;
use std::path::Path;

use redshift_core::detail::{Detail, Excerpt, Patch, PatchHunk};
use redshift_core::text::plain_output;
use redshift_core::timeline::ToolKind;
use serde_json::Value;
use similar::{ChangeTag, TextDiff};

use super::Dialect;
use crate::mcp::Memo;

/// Lines around a change.
const CONTEXT: usize = 3;

pub(crate) struct Call<'a>(pub(crate) &'a Value);

impl<'a> Call<'a> {
    fn text(&self, key: &str) -> &'a str {
        self.0[key].as_str().unwrap_or_default()
    }

    pub(super) fn name(&self) -> &'a str {
        match self.text("name") {
            "" => self.kind(),
            name => name,
        }
    }

    pub(crate) fn kind(&self) -> &'a str {
        self.text("kind")
    }

    pub(super) fn status(&self) -> &'a str {
        self.text("status")
    }

    pub(super) fn input(&self) -> &'a Value {
        &self.0["rawInput"]
    }

    pub(super) fn edits(&self) -> bool {
        self.kind() == "edit"
    }

    pub(super) fn reads(&self) -> bool {
        self.kind() == "read"
    }

    pub(super) fn runs_command(&self) -> bool {
        self.kind() == "execute"
    }

    pub(super) fn changes_files(&self) -> bool {
        matches!(self.kind(), "edit" | "delete" | "move")
    }

    /// As above, or it is a tool of which that is not known. Commands are not judged by their paths.
    pub(super) fn may_change_files(&self) -> bool {
        !matches!(self.kind(), "read" | "search" | "execute")
    }

    /// All files it is about, wherever they are named.
    pub(super) fn paths(&self) -> Vec<&'a Path> {
        let list = |key: &str| self.0[key].as_array().into_iter().flatten();
        let named = list("locations").chain(self.diffs());
        let named = named.filter_map(|place| place["path"].as_str());
        let input = self.input().as_object().into_iter().flatten();
        let input = input.filter(|(key, _)| key.to_lowercase().ends_with("path"));
        let input = input.filter_map(|(_, value)| value.as_str());
        let mut paths: Vec<&Path> = named.chain(input).map(Path::new).collect();
        paths.sort_unstable();
        paths.dedup();
        paths
    }

    fn diffs(&self) -> impl Iterator<Item = &'a Value> + use<'a> {
        let content = self.0["content"].as_array().into_iter().flatten();
        content.filter(|part| part["type"] == "diff")
    }

    pub(super) fn describe(&self, dialect: &dyn Dialect) -> (ToolKind, String) {
        let path = || Some(self.paths().first()?.to_string_lossy().into_owned());
        let title = || self.text("title").to_owned();
        let question = self.input()["questions"][0]["question"].as_str();
        match self.kind() {
            "execute" => {
                let command = dialect.command(self.input()).map(str::to_owned);
                (ToolKind::Command, command.unwrap_or_else(title))
            }
            "edit" | "delete" | "move" => (ToolKind::Edit, path().unwrap_or_else(title)),
            "read" => (ToolKind::Read, path().unwrap_or_else(title)),
            "search" => (ToolKind::Search, title()),
            _ => (ToolKind::Other, question.map_or_else(title, str::to_owned)),
        }
    }

    /// All of what it would do, as text to approve.
    pub(super) fn full_text(&self, dialect: &dyn Dialect) -> String {
        let input = self.input();
        let mut out = String::new();
        let mut shown: Vec<&str> = Vec::new();
        if let Some(command) = dialect.command(input).filter(|_| self.runs_command()) {
            out.push_str(command);
            shown.push(command);
        } else {
            for diff in self.diffs() {
                let field = |key: &str| diff[key].as_str().unwrap_or_default();
                let _ = writeln!(out, "{}\n", field("path"));
                for (mark, key) in [("- ", "oldText"), ("+ ", "newText")] {
                    for line in field(key).lines() {
                        let _ = writeln!(out, "{mark}{line}");
                    }
                    shown.push(field(key));
                }
                shown.push(field("path"));
            }
        }
        if out.is_empty() {
            let input = serde_json::to_string_pretty(input).unwrap_or_default();
            return [self.text("title"), &input].join("\n\n");
        }
        for (key, value) in input.as_object().into_iter().flatten() {
            let is_shown = value.as_str().is_some_and(|text| shown.contains(&text));
            if !is_shown && !dialect.is_remark(key) {
                let _ = write!(out, "\n{key}: {value}");
            }
        }
        out.trim_end().to_owned()
    }

    /// The text it gave, as it came.
    pub(crate) fn output(&self) -> Option<&'a str> {
        let mut content = self.0["content"].as_array().into_iter().flatten();
        let text = content.find_map(|part| part["content"]["text"].as_str());
        let raw = &self.0["rawOutput"];
        text.or_else(|| raw.as_str())
            .or_else(|| raw["output"].as_str())
    }

    pub(crate) fn exit_code(&self) -> Option<i64> {
        self.0["rawOutput"]["exit_code"].as_i64()
    }

    /// `text` is what it gave without what the agent writes around it.
    pub(super) fn outcome(&self, text: Option<&str>) -> Option<Detail> {
        let hunks: Vec<PatchHunk> = self
            .diffs()
            .flat_map(|diff| {
                let side = |key: &str| diff[key].as_str();
                hunks(side("oldText"), side("newText").unwrap_or_default())
            })
            .collect();
        if !hunks.is_empty() && self.status() == "completed" {
            return Some(Detail::Patch(Patch::of(hunks)));
        }
        let text = text?;
        if self.reads()
            && let Some(read) = lines_read(text)
        {
            return Some(read);
        }
        let excerpt = Excerpt::of(&plain_output(text));
        (!excerpt.is_empty()).then_some(Detail::Text(excerpt))
    }

    pub(super) fn memo(&self, id: &str) -> Option<Memo> {
        Memo::of(id, self.input())
    }
}

/// `Showing lines 1-3 of 9`, before the lines.
fn lines_read(text: &str) -> Option<Detail> {
    let range = text.lines().next()?.strip_prefix("Showing lines ")?;
    let (range, total) = range.split_once(" of ")?;
    let (first, last) = range.split_once('-')?;
    let (first, last): (usize, usize) = (first.parse().ok()?, last.parse().ok()?);
    Some(Detail::Read {
        first,
        count: (last + 1).checked_sub(first)?,
        total: total.trim().parse().ok()?,
    })
}

/// `old` is `None` for a new file.
fn hunks(old: Option<&str>, new: &str) -> Vec<PatchHunk> {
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
