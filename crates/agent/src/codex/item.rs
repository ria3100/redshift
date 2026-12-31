// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What Codex tells of its work, and what it asks about, in the words of the app.

use std::fmt::Write as _;
use std::path::Path;

use redshift_core::detail::{Detail, Excerpt, Patch, PatchHunk};
use redshift_core::text::plain_output;
use redshift_core::timeline::ToolKind;
use serde_json::Value;

use crate::acp::hunks;

/// A `ThreadItem`.
pub(super) struct Item<'a>(pub(super) &'a Value);

/// How a call is shown.
pub(super) struct Shown {
    pub(super) name: String,
    pub(super) kind: ToolKind,
    pub(super) detail: String,
}

impl<'a> Item<'a> {
    fn text(&self, key: &str) -> &'a str {
        self.0[key].as_str().unwrap_or_default()
    }

    pub(super) fn kind(&self) -> &'a str {
        self.text("type")
    }

    /// `None` if it is no call of a tool.
    pub(super) fn call(&self) -> Option<Shown> {
        let name = self.kind();
        let (name, kind, detail) = match name {
            "commandExecution" => {
                let command = without_shell(self.text("command"));
                (name.to_owned(), ToolKind::Command, command.to_owned())
            }
            "fileChange" => {
                let path = self.paths().first().map(|path| path.to_string_lossy());
                let path = path.unwrap_or_default().into_owned();
                (name.to_owned(), ToolKind::Edit, path)
            }
            "mcpToolCall" => {
                let name = format!("{}.{}", self.text("server"), self.text("tool"));
                (name, ToolKind::Other, compact(&self.0["arguments"]))
            }
            "dynamicToolCall" => {
                let detail = compact(&self.0["arguments"]);
                (self.text("tool").to_owned(), ToolKind::Other, detail)
            }
            "collabAgentToolCall" => {
                let detail = self.text("prompt").to_owned();
                (self.text("tool").to_owned(), ToolKind::Other, detail)
            }
            "webSearch" => {
                let query = self.text("query").to_owned();
                (name.to_owned(), ToolKind::Search, query)
            }
            "imageView" => {
                let path = self.text("path").to_owned();
                (name.to_owned(), ToolKind::Read, path)
            }
            _ => return None,
        };
        Some(Shown { name, kind, detail })
    }

    /// Of a call that is over. One without a status cannot fail.
    pub(super) fn failed(&self) -> bool {
        !matches!(self.text("status"), "" | "completed")
    }

    fn changes(&self) -> impl Iterator<Item = &'a Value> + use<'a> {
        self.0["changes"].as_array().into_iter().flatten()
    }

    /// All files that it changes, with those that it moves some to.
    pub(super) fn paths(&self) -> Vec<&'a Path> {
        let paths = self.changes().flat_map(|change| {
            let moved = change["kind"]["move_path"].as_str();
            [change["path"].as_str(), moved]
        });
        paths.flatten().map(Path::new).collect()
    }

    /// All that it changes, as text to approve. `None` if that is not wholly known.
    pub(super) fn full_text(&self) -> Option<String> {
        let mut out = String::new();
        for change in self.changes() {
            let (path, diff) = (change["path"].as_str()?, change["diff"].as_str()?);
            let kind = change["kind"]["type"].as_str()?;
            let _ = writeln!(out, "{path}");
            if let Some(to) = change["kind"]["move_path"].as_str() {
                let _ = writeln!(out, "-> {to}");
            }
            let mark = match kind {
                "add" => "+ ",
                "delete" => "- ",
                "update" => "",
                _ => return None,
            };
            out.push('\n');
            for line in diff.lines() {
                let _ = writeln!(out, "{mark}{line}");
            }
            out.push('\n');
        }
        let text = out.trim_end();
        (!text.is_empty()).then(|| text.to_owned())
    }

    pub(super) fn outcome(&self) -> Option<Detail> {
        if self.kind() == "fileChange" {
            let hunks: Vec<PatchHunk> = self.changes().flat_map(changed).collect();
            return (!hunks.is_empty() && !self.failed()).then(|| Detail::Patch(Patch::of(hunks)));
        }
        let content = self.0["result"]["content"].as_array().into_iter().flatten();
        let content: Vec<&str> = content.filter_map(|part| part["text"].as_str()).collect();
        let text = match self.0["aggregatedOutput"].as_str() {
            Some(output) => output.to_owned(),
            None if content.is_empty() => self.0["error"]["message"].as_str()?.to_owned(),
            None => content.join("\n"),
        };
        let excerpt = Excerpt::of(&plain_output(&text));
        (!excerpt.is_empty()).then_some(Detail::Text(excerpt))
    }
}

/// The hunks of one file. For a new or deleted one Codex tells the text instead.
fn changed(change: &Value) -> Vec<PatchHunk> {
    let diff = change["diff"].as_str().unwrap_or_default();
    match change["kind"]["type"].as_str() {
        Some("add") => hunks(None, diff),
        Some("delete") => hunks(Some(diff), ""),
        _ => unified(diff),
    }
}

fn unified(diff: &str) -> Vec<PatchHunk> {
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

/// Codex runs most commands as `/bin/zsh -lc '…'`. Only where nothing in it is written in another
/// way for the shell, the command itself is returned.
fn without_shell(command: &str) -> &str {
    let inner = ["/bin/zsh", "/bin/bash", "/bin/sh"]
        .iter()
        .filter_map(|shell| command.strip_prefix(shell))
        .find_map(|rest| {
            rest.strip_prefix(" -lc ")
                .or_else(|| rest.strip_prefix(" -c "))
        });
    let inner = inner.and_then(|inner| inner.strip_prefix('\'')?.strip_suffix('\''));
    inner
        .filter(|inner| !inner.contains('\''))
        .unwrap_or(command)
}

fn compact(value: &Value) -> String {
    if value.is_null() {
        String::new()
    } else {
        value.to_string()
    }
}

/// What a command that waits for an approval would do. `None` if that is not told, or if it is a
/// kind of request that this version does not know.
pub(super) fn command(params: &Value, folder: &Path) -> Option<(Shown, String)> {
    let kind = params.get("kind").filter(|kind| !kind.is_null());
    let writes = match kind.map(Value::as_str) {
        None | Some(Some("command")) => false,
        Some(Some("writeStdin")) => true,
        Some(_) => return None,
    };
    let command = params["command"].as_str().filter(|text| !text.is_empty());
    let network = &params["networkApprovalContext"];
    let (shown, mut text) = if network.is_null() {
        let command = command?;
        let shown = Shown {
            name: "commandExecution".to_owned(),
            kind: ToolKind::Command,
            detail: without_shell(command).to_owned(),
        };
        (shown, command.to_owned())
    } else {
        let (protocol, host) = (network["protocol"].as_str()?, network["host"].as_str()?);
        let place = format!("{protocol}://{host}");
        let shown = Shown {
            name: "network".to_owned(),
            kind: ToolKind::Other,
            detail: place.clone(),
        };
        let command = command.map(|command| format!("\n\n{command}"));
        (shown, [place, command.unwrap_or_default()].concat())
    };
    let mut more = String::new();
    if writes {
        more.push_str("\nkind: writeStdin");
    }
    for (key, value) in params.as_object()? {
        let is_told = match key.as_str() {
            // For the program, shown elsewhere, or not chosen here.
            "threadId"
            | "turnId"
            | "itemId"
            | "approvalId"
            | "startedAtMs"
            | "kind"
            | "reason"
            | "command"
            | "commandActions"
            | "networkApprovalContext"
            | "availableDecisions"
            | "proposedExecpolicyAmendment"
            | "proposedNetworkPolicyAmendments" => true,
            "environmentId" => value == "local",
            "cwd" => value.as_str().map(Path::new) == Some(folder),
            _ => false,
        };
        if !is_told && !value.is_null() {
            let _ = write!(more, "\n{key}: {value}");
        }
    }
    if !more.is_empty() {
        text.push('\n');
        text.push_str(&more);
    }
    Some((shown, text))
}
