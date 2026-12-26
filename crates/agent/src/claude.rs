// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Claude Code (`claude -p` with stream-json on both sides).
//!
//! - One process lives for a whole conversation; each user message is one line on stdin. A message
//!   sent while it works steers the current turn.
//! - It runs with the user's own settings, so their `CLAUDE.md`, permissions, hooks and MCP servers
//!   apply as in the terminal.
//! - Permission prompts arrive as `can_use_tool` control requests and wait for an answer.

use std::collections::{HashMap, HashSet};

use redshift_core::workspace::Mode;
use serde_json::{Value, json};

use crate::{Answer, Approval, Event, Model, Output, TurnEnd};

pub const PROGRAM: &str = "claude";

/// `--model` aliases, which always resolve to the latest version.
pub const MODELS: &[Model] = &[
    model("opus", "Opus"),
    model("fable", "Fable"),
    model("sonnet", "Sonnet"),
    model("haiku", "Haiku"),
];

/// Told to the agent when the user denies without a word.
const DENIED: &str =
    "The user denied this. If they said what to do instead, it is in their next message.";

const fn model(id: &'static str, name: &'static str) -> Model {
    Model { id, name }
}

/// How a process is started. A change takes a new process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub conversation: String,
    /// Continue the conversation instead of starting it.
    pub resume: bool,
    pub mode: Mode,
    pub model: Option<String>,
    /// A bot's standing instructions.
    pub instructions: Option<String>,
}

impl Launch {
    pub fn arguments(&self) -> Vec<String> {
        let mut args: Vec<String> = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-prompt-tool",
            "stdio",
            // Its questions need a form this app does not have; the agent asks in text instead.
            "--disallowed-tools",
            "AskUserQuestion",
            "--permission-mode",
            mode_name(self.mode),
        ]
        .map(str::to_owned)
        .to_vec();
        if self.mode == Mode::Full {
            args.push("--allow-dangerously-skip-permissions".to_owned());
        }
        if let Some(instructions) = &self.instructions {
            args.extend(["--append-system-prompt".to_owned(), instructions.clone()]);
        }
        if let Some(model) = &self.model {
            args.extend(["--model".to_owned(), model.clone()]);
        }
        args.push(
            if self.resume {
                "--resume"
            } else {
                "--session-id"
            }
            .to_owned(),
        );
        args.push(self.conversation.clone());
        args
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Ask => "manual",
        Mode::AcceptEdits => "acceptEdits",
        Mode::Auto => "auto",
        Mode::Full => "bypassPermissions",
    }
}

/// One running Claude Code process.
#[derive(Debug, Default)]
pub struct Claude {
    ready: bool,
    interrupting: bool,
    next_request: u64,
    /// Messages whose text was streamed; the complete message then repeats it.
    streamed: HashSet<String>,
    approvals: HashMap<String, Approval>,
}

impl Claude {
    pub fn new() -> Self {
        Self::default()
    }

    /// The line a process gets first.
    pub fn start(&mut self) -> String {
        self.request(&json!({ "subtype": "initialize" }))
    }

    /// Line that sends a user message.
    pub fn prompt(text: &str) -> String {
        json!({ "type": "user", "message": { "role": "user", "content": text } }).to_string()
    }

    /// Line that changes the mode of a running process. [`Mode::Full`] can only be started with.
    pub fn set_mode(&mut self, mode: Mode) -> Option<String> {
        // The wire has no "manual"; it is the default there.
        let name = match mode {
            Mode::Full => return None,
            Mode::Ask => "default",
            Mode::AcceptEdits | Mode::Auto => mode_name(mode),
        };
        Some(self.request(&json!({ "subtype": "set_permission_mode", "mode": name })))
    }

    /// Lines that stop the turn. What waits for an answer is denied.
    pub fn interrupt(&mut self) -> Vec<String> {
        self.interrupting = true;
        let mut lines = vec![self.request(&json!({ "subtype": "interrupt" }))];
        lines.extend(self.approvals.drain().map(|(id, _)| {
            respond(
                &id,
                &json!({ "behavior": "deny", "message": DENIED, "interrupt": true }),
            )
        }));
        lines
    }

    /// Line that answers a request; `None` when it was answered or withdrawn before.
    pub fn answer(&mut self, id: &str, answer: &Answer) -> Option<String> {
        let approval = self.approvals.remove(id)?;
        let response = match answer {
            Answer::Allow => json!({ "behavior": "allow", "updatedInput": approval.input }),
            Answer::AllowForSession => json!({
                "behavior": "allow",
                "updatedInput": approval.input,
                "updatedPermissions": approval.session_rules,
            }),
            Answer::Deny => json!({ "behavior": "deny", "message": DENIED }),
        };
        Some(respond(id, &response))
    }

    fn request(&mut self, request: &Value) -> String {
        self.next_request += 1;
        json!({
            "type": "control_request",
            "request_id": format!("redshift-{}", self.next_request),
            "request": request,
        })
        .to_string()
    }

    pub fn handle(&mut self, line: &str) -> Output {
        let mut output = Output::default();
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return output;
        };
        // What a subagent does inside is not part of this conversation; its approvals are.
        let inside = message["parent_tool_use_id"].is_string();
        match message["type"].as_str().unwrap_or_default() {
            "system" if message["subtype"] == "init" && !self.ready => {
                self.ready = true;
                output.events.push(Event::Ready);
            }
            "stream_event" if !inside => self.stream(&message["event"], &mut output),
            "assistant" if !inside => self.assistant(&message["message"], &mut output),
            "user" if !inside => {
                for block in blocks(&message["message"]) {
                    if block["type"] == "tool_result"
                        && let Some(id) = block["tool_use_id"].as_str()
                    {
                        output.events.push(Event::ToolFinished {
                            id: id.to_owned(),
                            failed: block["is_error"] == true,
                        });
                    }
                }
            }
            "control_request" => self.control(&message, &mut output),
            "control_cancel_request" => {
                if let Some(id) = message["request_id"].as_str()
                    && self.approvals.remove(id).is_some()
                {
                    output
                        .events
                        .push(Event::ApprovalWithdrawn { id: id.to_owned() });
                }
            }
            "result" => {
                let interrupted = std::mem::take(&mut self.interrupting);
                self.streamed.clear();
                let failed = message["is_error"] == true || message["subtype"] != "success";
                output.events.push(Event::TurnEnded(if interrupted {
                    TurnEnd::Interrupted
                } else if failed {
                    TurnEnd::Failed(failure(&message))
                } else {
                    TurnEnd::Done
                }));
            }
            _ => {}
        }
        output
    }

    fn stream(&mut self, event: &Value, output: &mut Output) {
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                if let Some(id) = event["message"]["id"].as_str() {
                    self.streamed.insert(id.to_owned());
                }
                output.events.push(Event::TurnStarted);
            }
            "content_block_delta" if event["delta"]["type"] == "text_delta" => {
                if let Some(text) = event["delta"]["text"].as_str() {
                    output.events.push(Event::Text(text.to_owned()));
                }
            }
            "content_block_stop" => output.events.push(Event::TextEnd),
            _ => {}
        }
    }

    fn assistant(&mut self, message: &Value, output: &mut Output) {
        let streamed = message["id"]
            .as_str()
            .is_some_and(|id| self.streamed.contains(id));
        for block in blocks(message) {
            match block["type"].as_str().unwrap_or_default() {
                // Messages Claude Code writes itself are not streamed.
                "text" if !streamed => {
                    if let Some(text) = block["text"].as_str() {
                        output
                            .events
                            .extend([Event::Text(text.to_owned()), Event::TextEnd]);
                    }
                }
                "tool_use" => {
                    if let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str()) {
                        output.events.push(Event::ToolStarted {
                            id: id.to_owned(),
                            name: name.to_owned(),
                            input: block["input"].clone(),
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn control(&mut self, message: &Value, output: &mut Output) {
        let Some(id) = message["request_id"].as_str() else {
            return;
        };
        let request = &message["request"];
        if request["subtype"] != "can_use_tool" {
            output.replies.push(
                json!({
                    "type": "control_response",
                    "response": {
                        "subtype": "error",
                        "request_id": id,
                        "error": "not supported by this app",
                    },
                })
                .to_string(),
            );
            return;
        }
        let approval = Approval {
            id: id.to_owned(),
            tool: request["tool_name"].as_str().unwrap_or_default().to_owned(),
            reason: request["description"]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_owned),
            input: request["input"].clone(),
            session_rules: session_rules(&request["permission_suggestions"]),
        };
        self.approvals.insert(id.to_owned(), approval.clone());
        output.events.push(Event::ApprovalRequested(approval));
    }
}

/// The suggested permissions, kept to this session. A change of mode allows far more than the call
/// at hand, so it is used only when no rule is suggested.
fn session_rules(suggestions: &Value) -> Vec<Value> {
    let all: Vec<&Value> = suggestions.as_array().into_iter().flatten().collect();
    let has_rules = all.iter().any(|s| s["type"] == "addRules");
    all.into_iter()
        .filter(|s| !has_rules || s["type"] != "setMode")
        .map(|s| {
            let mut s = s.clone();
            s["destination"] = json!("session");
            s
        })
        .collect()
}

fn respond(id: &str, response: &Value) -> String {
    json!({
        "type": "control_response",
        "response": { "subtype": "success", "request_id": id, "response": response },
    })
    .to_string()
}

fn blocks(message: &Value) -> impl Iterator<Item = &Value> {
    message["content"].as_array().into_iter().flatten()
}

/// The words of a failed result.
fn failure(message: &Value) -> String {
    message["result"]
        .as_str()
        .filter(|text| !text.is_empty())
        .or_else(|| message["errors"][0].as_str())
        .or_else(|| message["subtype"].as_str())
        .unwrap_or("error")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch() -> Launch {
        Launch {
            conversation: "abc".into(),
            resume: false,
            mode: Mode::Ask,
            model: None,
            instructions: None,
        }
    }

    fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        let index = args.iter().position(|arg| arg == flag)?;
        args.get(index + 1).map(String::as_str)
    }

    fn approval_line() -> String {
        json!({
            "type": "control_request",
            "request_id": "r",
            "request": {
                "subtype": "can_use_tool",
                "tool_name": "Bash",
                "input": { "command": "touch a" },
                "description": "Create a",
                "permission_suggestions": [
                    { "type": "addRules", "rules": [{ "toolName": "Bash", "ruleContent": "touch a" }],
                      "behavior": "allow", "destination": "localSettings" },
                    { "type": "setMode", "mode": "acceptEdits", "destination": "session" },
                ],
            },
        })
        .to_string()
    }

    fn reply(line: &str) -> Value {
        serde_json::from_str::<Value>(line).unwrap()["response"]["response"].clone()
    }

    #[test]
    fn arguments_follow_the_task() {
        let args = launch().arguments();
        assert_eq!(after(&args, "--session-id"), Some("abc"));
        assert_eq!(after(&args, "--permission-mode"), Some("manual"));
        assert_eq!(after(&args, "--permission-prompt-tool"), Some("stdio"));
        assert!(
            !args.iter().any(|a| a.contains("dangerously")),
            "asking is never skipped unless chosen"
        );
        let args = Launch {
            resume: true,
            mode: Mode::Full,
            model: Some("haiku".into()),
            instructions: Some("Review".into()),
            ..launch()
        }
        .arguments();
        assert_eq!(after(&args, "--resume"), Some("abc"));
        assert_eq!(after(&args, "--permission-mode"), Some("bypassPermissions"));
        assert_eq!(after(&args, "--model"), Some("haiku"));
        assert_eq!(after(&args, "--append-system-prompt"), Some("Review"));
    }

    #[test]
    fn streamed_text_is_not_repeated_by_the_whole_message() {
        let mut claude = Claude::new();
        let start = r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"message_start","message":{"id":"m"}}}"#;
        assert_eq!(claude.handle(start).events, [Event::TurnStarted]);
        let delta = r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}}"#;
        assert_eq!(claude.handle(delta).events, [Event::Text("Hi".into())]);
        let whole = r#"{"type":"assistant","parent_tool_use_id":null,"message":{"id":"m","content":[{"type":"text","text":"Hi"}]}}"#;
        assert_eq!(claude.handle(whole).events, []);
        let own = r#"{"type":"assistant","parent_tool_use_id":null,"message":{"id":"other","content":[{"type":"text","text":"Limit"}]}}"#;
        assert_eq!(
            claude.handle(own).events,
            [Event::Text("Limit".into()), Event::TextEnd]
        );
    }

    #[test]
    fn work_inside_a_subagent_is_hidden() {
        let line = r#"{"type":"assistant","parent_tool_use_id":"t","message":{"id":"m","content":[{"type":"tool_use","id":"x","name":"Bash","input":{}}]}}"#;
        assert_eq!(Claude::new().handle(line).events, []);
    }

    #[test]
    fn an_approval_is_answered_once() {
        let mut claude = Claude::new();
        let output = claude.handle(&approval_line());
        let [Event::ApprovalRequested(approval)] = output.events.as_slice() else {
            panic!("one request: {output:?}");
        };
        assert_eq!(
            approval.session_scope(),
            ["Bash(touch a)"],
            "no mode change"
        );
        let line = claude.answer("r", &Answer::AllowForSession).unwrap();
        let response = reply(&line);
        assert_eq!(response["behavior"], "allow");
        assert_eq!(response["updatedInput"]["command"], "touch a");
        assert_eq!(response["updatedPermissions"][0]["destination"], "session");
        assert_eq!(claude.answer("r", &Answer::Allow), None);
    }

    #[test]
    fn a_denial_is_answered() {
        let mut claude = Claude::new();
        claude.handle(&approval_line());
        let line = claude.answer("r", &Answer::Deny).unwrap();
        assert_eq!(reply(&line)["behavior"], "deny");
        assert_eq!(reply(&line)["message"], DENIED);
    }

    #[test]
    fn a_withdrawn_approval_cannot_be_answered() {
        let mut claude = Claude::new();
        claude.handle(&approval_line());
        let output = claude.handle(r#"{"type":"control_cancel_request","request_id":"r"}"#);
        assert_eq!(output.events, [Event::ApprovalWithdrawn { id: "r".into() }]);
        assert_eq!(claude.answer("r", &Answer::Allow), None);
    }

    #[test]
    fn stopping_denies_what_waits_and_is_no_failure() {
        let mut claude = Claude::new();
        claude.handle(&approval_line());
        let lines = claude.interrupt();
        assert_eq!(lines.len(), 2, "the interrupt and the denial");
        assert_eq!(reply(&lines[1])["behavior"], "deny");
        let result = r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#;
        assert_eq!(
            claude.handle(result).events,
            [Event::TurnEnded(TurnEnd::Interrupted)]
        );
        assert_eq!(
            claude.handle(result).events,
            [Event::TurnEnded(TurnEnd::Failed(
                "error_during_execution".into()
            ))],
            "the next failure is one"
        );
    }

    #[test]
    fn unknown_requests_are_refused() {
        let line =
            r#"{"type":"control_request","request_id":"q","request":{"subtype":"elicitation"}}"#;
        let output = Claude::new().handle(line);
        assert!(output.events.is_empty(), "nothing to show");
        assert!(
            output.replies[0].contains(r#""subtype":"error""#),
            "refused"
        );
    }
}
