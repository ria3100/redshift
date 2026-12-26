// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a tool call is about, for the timeline and for asking the user.

use std::fmt::Write as _;

use redshift_core::timeline::ToolKind;
use serde_json::Value;

/// What kind of tool `name` is, and what this call acts on.
pub fn describe(name: &str, input: &Value) -> (ToolKind, String) {
    let field = |key: &str| input[key].as_str().map(str::to_owned);
    let (kind, detail) = match name {
        "Bash" | "Monitor" => (ToolKind::Command, field("command")),
        "Edit" | "MultiEdit" | "Write" => (ToolKind::Edit, field("file_path")),
        "NotebookEdit" => (ToolKind::Edit, field("notebook_path")),
        "Read" => (ToolKind::Read, field("file_path")),
        "Grep" | "Glob" => (ToolKind::Search, field("pattern")),
        "WebSearch" => (ToolKind::Search, field("query")),
        "WebFetch" => (ToolKind::Other, field("url")),
        _ => (ToolKind::Other, field("description")),
    };
    (kind, detail.unwrap_or_default())
}

/// All of what a call would do, as text to approve. Nothing is left out: the user allows exactly
/// this.
pub fn full_text(name: &str, input: &Value) -> String {
    let known: &[&str] = match name {
        "Bash" => &["command", "description"],
        "Write" => &["file_path", "content"],
        "Edit" => &["file_path", "old_string", "new_string", "replace_all"],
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
