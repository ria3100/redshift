// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a tool call is about, for the timeline and for asking the user.

use std::fmt::Write as _;

use redshift_core::detail::{Detail, Excerpt, Patch, PatchHunk};
use redshift_core::text::plain_output;
use redshift_core::timeline::ToolKind;
use serde_json::Value;

use crate::mcp::REMEMBER_TOOL;

/// What kind of tool `name` is, and what this call acts on.
pub(super) fn describe(name: &str, input: &Value) -> (ToolKind, String) {
    let field = |key: &str| input[key].as_str().map(str::to_owned);
    let (kind, detail) = match name {
        "Bash" | "Monitor" => (ToolKind::Command, field("command")),
        "Edit" | "MultiEdit" | "Write" => (ToolKind::Edit, field("file_path")),
        "NotebookEdit" => (ToolKind::Edit, field("notebook_path")),
        "Read" => (ToolKind::Read, field("file_path")),
        "Grep" | "Glob" => (ToolKind::Search, field("pattern")),
        "WebSearch" => (ToolKind::Search, field("query")),
        "WebFetch" => (ToolKind::Other, field("url")),
        "AskUserQuestion" => (
            ToolKind::Other,
            input["questions"][0]["question"]
                .as_str()
                .map(str::to_owned),
        ),
        REMEMBER_TOOL => (ToolKind::Memory, field("note")),
        _ => (ToolKind::Other, field("description")),
    };
    (kind, detail.unwrap_or_default())
}

/// All of what a call would do, as text to approve. Nothing is left out: the user allows exactly
/// this.
pub(super) fn full_text(name: &str, input: &Value) -> String {
    let known: &[&str] = match name {
        "Bash" => &["command", "description"],
        "Write" => &["file_path", "content"],
        "Edit" => &["file_path", "old_string", "new_string", "replace_all"],
        REMEMBER_TOOL => &["note", "topic", "details"],
        _ => &[],
    };
    let mut out = String::new();
    let field = |key: &str| input[key].as_str();
    match name {
        "Bash" => {
            if let Some(command) = field("command") {
                out.push_str(command);
            }
        }
        "Write" => {
            if let (Some(path), Some(content)) = (field("file_path"), field("content")) {
                let _ = writeln!(out, "{path}\n");
                push_lines(&mut out, "+ ", content);
            }
        }
        "Edit" => {
            if let (Some(path), Some(old), Some(new)) =
                (field("file_path"), field("old_string"), field("new_string"))
            {
                let _ = writeln!(out, "{path}\n");
                push_lines(&mut out, "- ", old);
                push_lines(&mut out, "+ ", new);
                if input["replace_all"] == true {
                    out.push_str("\nreplace_all: true");
                }
            }
        }
        REMEMBER_TOOL => {
            let topic = field("topic").map(|topic| format!("topic: {topic}"));
            let parts = [field("note"), topic.as_deref(), field("details")];
            out = parts.into_iter().flatten().collect::<Vec<_>>().join("\n\n");
        }
        _ => {}
    }
    if out.is_empty() {
        return pretty(input);
    }
    // Options such as running in the background or without the sandbox.
    for (key, value) in input.as_object().into_iter().flatten() {
        if !known.contains(&key.as_str()) {
            let _ = write!(out, "\n{key}: {value}");
        }
    }
    out.trim_end().to_owned()
}

/// What came of a call: `content` is what the agent was told, `result` what the CLI knows besides.
/// The latter is not documented, so any shape of it may be missing.
pub(super) fn outcome(content: &Value, result: &Value) -> Option<Detail> {
    if let Some(patch) = patch(result) {
        return Some(Detail::Patch(patch));
    }
    if let Some(read) = lines_read(&result["file"]) {
        return Some(read);
    }
    let text = match content {
        Value::String(text) => text.clone(),
        blocks => {
            let texts = blocks.as_array().into_iter().flatten();
            let texts: Vec<&str> = texts.filter_map(|block| block["text"].as_str()).collect();
            texts.join("\n")
        }
    };
    let text = text
        .strip_prefix("<tool_use_error>")
        .and_then(|text| text.strip_suffix("</tool_use_error>"))
        .unwrap_or(&text);
    let excerpt = Excerpt::of(&plain_output(text));
    (!excerpt.is_empty()).then_some(Detail::Text(excerpt))
}

fn patch(result: &Value) -> Option<Patch> {
    let number = |value: &Value| u32::try_from(value.as_u64()?).ok();
    let hunks = result["structuredPatch"].as_array()?;
    if hunks.is_empty() {
        let content = result["content"]
            .as_str()
            .filter(|_| result["type"] == "create")?;
        return Some(Patch::of([PatchHunk {
            old: 0,
            new: 1,
            lines: content.lines().map(|line| format!("+{line}")).collect(),
        }]));
    }
    Some(Patch::of(hunks.iter().filter_map(|hunk| {
        Some(PatchHunk {
            old: number(&hunk["oldStart"])?,
            new: number(&hunk["newStart"])?,
            lines: hunk["lines"]
                .as_array()?
                .iter()
                .filter_map(|line| line.as_str().map(str::to_owned))
                .collect(),
        })
    })))
}

fn lines_read(file: &Value) -> Option<Detail> {
    let number = |key: &str| usize::try_from(file[key].as_u64()?).ok();
    let (first, count, total) = (
        number("startLine")?,
        number("numLines")?,
        number("totalLines")?,
    );
    // The CLI counts an empty line after the last line break.
    let extra = usize::from(
        first + count == total + 1
            && file["content"]
                .as_str()
                .is_some_and(|text| text.ends_with('\n')),
    );
    Some(Detail::Read {
        first,
        count: count.saturating_sub(extra),
        total: total.saturating_sub(extra),
    })
}

fn push_lines(out: &mut String, prefix: &str, text: &str) {
    for line in text.lines() {
        let _ = writeln!(out, "{prefix}{line}");
    }
}

fn pretty(input: &Value) -> String {
    serde_json::to_string_pretty(input).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn known_tools_name_what_they_act_on() {
        assert_eq!(
            describe("Bash", &json!({ "command": "ls" })),
            (ToolKind::Command, "ls".into())
        );
        assert_eq!(
            describe("Write", &json!({ "file_path": "/a" })),
            (ToolKind::Edit, "/a".into())
        );
        assert_eq!(
            describe("mcp__x__y", &json!({})),
            (ToolKind::Other, String::new())
        );
    }

    #[test]
    fn outcomes_follow_what_the_cli_sends() {
        let text = |text: &str| Some(Detail::Text(Excerpt::of(text)));
        assert_eq!(
            outcome(
                &json!("Exit code 3\n\u{1b}[31merr\u{1b}[0m"),
                &json!("Error: Exit code 3\nerr")
            ),
            text("Exit code 3\nerr")
        );
        assert_eq!(
            outcome(
                &json!([{ "type": "text", "text": "<tool_use_error>No</tool_use_error>" }, { "type": "image" }]),
                &Value::Null
            ),
            text("No")
        );
        assert_eq!(outcome(&json!(""), &json!({ "stdout": "" })), None);
        let edited = json!({ "structuredPatch": [{ "oldStart": 4, "oldLines": 1, "newStart": 5, "newLines": 1, "lines": ["-b", "+B"] }] });
        assert_eq!(
            outcome(&json!("updated"), &edited),
            Some(Detail::Patch(Patch::of([PatchHunk {
                old: 4,
                new: 5,
                lines: vec!["-b".into(), "+B".into()],
            }])))
        );
        let made = json!({ "type": "create", "content": "x\ny\n", "structuredPatch": [] });
        let Some(Detail::Patch(patch)) = outcome(&json!("created"), &made) else {
            panic!("a new file is all added");
        };
        assert_eq!(patch.hunks[0].lines, ["+x", "+y"]);
        let read = json!({ "type": "text", "file": { "content": "a\nb\n", "startLine": 1, "numLines": 3, "totalLines": 3 } });
        assert_eq!(
            outcome(&json!("1\ta\n2\tb\n3\t"), &read),
            Some(Detail::Read {
                first: 1,
                count: 2,
                total: 2
            })
        );
    }

    #[test]
    fn approval_text_leaves_nothing_out() {
        assert_eq!(
            full_text(
                "Bash",
                &json!({ "command": "rm x", "description": "d", "dangerouslyDisableSandbox": true })
            ),
            "rm x\ndangerouslyDisableSandbox: true"
        );
        assert_eq!(
            full_text(
                "Edit",
                &json!({ "file_path": "/a", "old_string": "x\ny", "new_string": "z", "replace_all": true })
            ),
            "/a\n\n- x\n- y\n+ z\n\nreplace_all: true"
        );
        assert_eq!(
            full_text(
                REMEMBER_TOOL,
                &json!({ "note": "a", "topic": "t", "details": "b", "odd": 1 })
            ),
            "a\n\ntopic: t\n\nb\nodd: 1"
        );
        assert_eq!(
            full_text("mcp__x__y", &json!({ "to": "all" })),
            "{\n  \"to\": \"all\"\n}"
        );
        assert_eq!(
            full_text("Bash", &json!({ "odd": 1 })),
            "{\n  \"odd\": 1\n}",
            "an input of an unknown shape is shown as it is"
        );
    }
}
