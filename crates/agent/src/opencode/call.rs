// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Calls of tools, and what OpenCode asks about them, in the words of the app.

use std::fmt::Write as _;

use redshift_core::detail::{Detail, Excerpt, Patch};
use redshift_core::text::plain_output;
use redshift_core::timeline::ToolKind;
use serde_json::Value;

use crate::form::Field;
use crate::patch::unified;
use crate::{Choice, Question};

/// Keys of what a call acts on, the most telling first.
const SUBJECTS: [&str; 6] = ["command", "pattern", "query", "url", "path", "description"];

/// A call that is not over yet.
pub(super) struct Call {
    pub(super) name: String,
    /// `null` until all of it is known.
    pub(super) input: Value,
    pub(super) is_shown: bool,
}

impl Call {
    pub(super) fn kind(&self) -> ToolKind {
        match &*self.name {
            "shell" => ToolKind::Command,
            "edit" | "write" | "patch" => ToolKind::Edit,
            "read" => ToolKind::Read,
            "glob" | "grep" | "websearch" => ToolKind::Search,
            _ => ToolKind::Other,
        }
    }

    pub(super) fn only_reads(&self) -> bool {
        matches!(&*self.name, "read" | "glob" | "grep")
    }

    /// What it acts on.
    pub(super) fn detail(&self) -> String {
        let input = &self.input;
        let patched = input["patchText"].as_str().and_then(|patch| {
            let mut lines = patch.lines().filter_map(|line| line.strip_prefix("*** "));
            lines.find_map(|line| line.split_once(" File: ").map(|(_, path)| path))
        });
        let question = input["questions"][0]["question"].as_str();
        let mut named = SUBJECTS.iter().filter_map(|key| input[*key].as_str());
        match patched.or(question).or_else(|| named.next()) {
            Some(detail) => detail.to_owned(),
            None if input.is_null() => String::new(),
            None => input.to_string(),
        }
    }

    /// What came of it. `told` is the end of it as the server tells that.
    pub(super) fn outcome(&self, told: &Value) -> (bool, Option<Detail>) {
        let error = told["error"]["message"].as_str();
        let exit = told["metadata"]["exit"].as_i64().unwrap_or_default();
        let failed = !told["error"].is_null() || exit != 0;
        if self.kind() == ToolKind::Edit && !failed {
            let files = told["metadata"]["files"].as_array().into_iter().flatten();
            let patches = files.filter_map(|file| file["patch"].as_str());
            let hunks: Vec<_> = patches.flat_map(unified).collect();
            return (
                failed,
                (!hunks.is_empty()).then(|| Detail::Patch(Patch::of(hunks))),
            );
        }
        let content = told["content"].as_array().into_iter().flatten();
        let content: Vec<&str> = content.filter_map(|part| part["text"].as_str()).collect();
        let text = match error {
            Some(error) if content.is_empty() => error.to_owned(),
            _ => content.join("\n"),
        };
        let excerpt = Excerpt::of(&plain_output(&text));
        (
            failed,
            (!excerpt.is_empty()).then_some(Detail::Text(excerpt)),
        )
    }
}

/// What waits for an approval, as it is shown.
pub(super) struct Request<'a> {
    pub(super) action: &'a str,
    pub(super) kind: ToolKind,
    pub(super) resources: Vec<&'a str>,
    pub(super) detail: String,
    pub(super) text: String,
    pub(super) reason: Option<String>,
    /// It has to be asked about each time.
    pub(super) is_required: bool,
}

impl<'a> Request<'a> {
    /// `told` is a `Permission.Request`, and `call` what it is for. `None` if they do not tell all
    /// that would be done.
    pub(super) fn read(told: &'a Value, call: Option<&Call>) -> Option<Self> {
        let action = told["action"].as_str()?;
        let resources = told["resources"].as_array()?.iter().map(Value::as_str);
        let resources: Vec<&str> = resources.collect::<Option<_>>()?;
        let metadata = &told["metadata"];
        let input = call
            .map(|call| &call.input)
            .filter(|input| !input.is_null());
        let kind = match action {
            "shell" => ToolKind::Command,
            "edit" => ToolKind::Edit,
            "read" => ToolKind::Read,
            "glob" | "grep" | "websearch" => ToolKind::Search,
            _ => ToolKind::Other,
        };
        let changes = match action {
            "edit" => changes(metadata),
            _ => None,
        };
        let mut text = match (changes, input) {
            (Some(changes), _) => changes,
            (None, Some(input)) => whole(input),
            // The parts that were found in a command are not all of it.
            (None, None) if matches!(kind, ToolKind::Command | ToolKind::Edit) => return None,
            (None, None) if resources.is_empty() => return None,
            (None, None) => String::new(),
        };
        let named = resources
            .iter()
            .filter(|resource| !text.contains(**resource));
        let named: Vec<String> = named
            .map(|resource| format!("{action}: {resource}"))
            .collect();
        if !named.is_empty() {
            text = [named.join("\n"), text].join("\n\n");
        }
        for (key, value) in metadata.as_object().into_iter().flatten() {
            let is_told = match &**key {
                "reason" | "required" => true,
                "files" | "diff" | "filepath" => action == "edit",
                _ => false,
            };
            if !is_told {
                let _ = write!(text, "\n{key}: {value}");
            }
        }
        let command = input.and_then(|input| input["command"].as_str());
        let detail = command.filter(|_| kind == ToolKind::Command);
        let detail = detail.or_else(|| resources.first().copied());
        let reason = [&told["message"], &metadata["reason"]];
        Some(Self {
            action,
            kind,
            detail: detail.unwrap_or(action).to_owned(),
            resources,
            text: text.trim().to_owned(),
            reason: reason
                .iter()
                .find_map(|reason| Some(reason.as_str()?.to_owned())),
            is_required: metadata["required"] == true,
        })
    }
}

/// The changes of files, which come with the request. `None` if one is not wholly told.
fn changes(metadata: &Value) -> Option<String> {
    let files = metadata["files"]
        .as_array()
        .filter(|files| !files.is_empty())?;
    let mut out = String::new();
    for file in files {
        let (name, patch) = (file["file"].as_str()?, file["patch"].as_str()?);
        let status = file["status"].as_str()?;
        let _ = writeln!(out, "{name} ({status})\n");
        let hunks = patch.lines().skip_while(|line| !line.starts_with("@@"));
        for line in hunks {
            let _ = writeln!(out, "{line}");
        }
        out.push('\n');
    }
    Some(out.trim_end().to_owned())
}

/// All of the input of a call. A command comes first, as it is.
fn whole(input: &Value) -> String {
    let Some(fields) = input.as_object() else {
        return input.to_string();
    };
    let command = input["command"].as_str();
    let mut out = command.map_or_else(String::new, |command| format!("{command}\n"));
    for (key, value) in fields {
        if key != "command" || command.is_none() {
            let _ = write!(out, "\n{key}: {value}");
        }
    }
    out.trim().to_owned()
}

/// The questions of a `Form.Info`. `None` if one of its fields cannot be asked about, or depends on
/// another.
pub(super) fn questions(form: &Value) -> Option<(Vec<Field>, Vec<Question>)> {
    let fields = form["fields"]
        .as_array()
        .filter(|fields| !fields.is_empty())?;
    let asked = fields.iter().map(|field| {
        let multiple = match field["type"].as_str()? {
            "string" => false,
            "multiselect" => true,
            _ => return None,
        };
        let depends = field["when"]
            .as_array()
            .is_some_and(|when| !when.is_empty());
        if field["hidden"] == true || depends {
            return None;
        }
        let key = field["key"].as_str()?;
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let options = field["options"].as_array().into_iter().flatten();
        let (values, choices) = options
            .map(|option| {
                let choice = Choice {
                    label: text(&option["label"]),
                    detail: text(&option["description"]),
                };
                (option["value"].clone(), choice)
            })
            .unzip();
        let title = text(&field["title"]);
        let description = field["description"].as_str();
        let question = Question {
            text: match description {
                Some(description) => description.to_owned(),
                None if title.is_empty() => key.to_owned(),
                None => title.clone(),
            },
            header: description.map_or_default(|_| title),
            choices,
            multiple,
        };
        Some((Field::new(key.to_owned(), values, multiple), question))
    });
    asked.collect()
}
