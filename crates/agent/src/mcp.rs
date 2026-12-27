// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The app as an MCP server for its agent, with one tool: a bot's `remember`. For Claude Code it
//! has no process or port; the messages come over the agent's own connection. An agent that has to
//! start its servers gets a process that only hands over ([`hand_over`]): the app sees the call on
//! its connection with the agent, and keeps what is in it from there.

use redshift_core::memory::RULES;
use serde_json::{Value, json};

pub(crate) const SERVER: &str = "redshift";
pub(crate) const REMEMBER: &str = "remember";
/// Makes this app's program such a server, for an agent that starts its servers itself.
pub const ARGUMENT: &str = "--memory-tool";
const HANDED_OVER: &str = "Handed to the app. It shows the user whether it was kept; do not say that \
    it was.";
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;

/// How the agent calls the tool.
pub(crate) const REMEMBER_TOOL: &str = "mcp__redshift__remember";

/// What the agent wants its bot to remember, unchecked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memo {
    /// Names the call when it is [answered](crate::Connection::remembered).
    pub id: String,
    pub note: String,
    pub topic: Option<String>,
    pub details: Option<String>,
}

impl Memo {
    /// What a call with this input wants to be kept.
    pub(crate) fn of(id: &str, input: &Value) -> Option<Self> {
        let field = |key: &str| input[key].as_str().map(str::to_owned);
        Some(Self {
            id: id.to_owned(),
            note: field("note")?,
            topic: field("topic"),
            details: field("details"),
        })
    }
}

pub(crate) enum Served {
    /// The message to send back.
    Reply(Value),
    /// The call is answered when it is known what came of it.
    Remember(Memo),
}

/// Handles a message of the agent that arrived as the request `id`.
pub(crate) fn serve(id: &str, message: &Value) -> Served {
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"],
            "capabilities": { "tools": {} },
            "serverInfo": { "name": SERVER, "version": env!("CARGO_PKG_VERSION") },
        }),
        "tools/list" => json!({ "tools": [remember_tool()] }),
        "tools/call" => {
            let memo = Memo::of(id, &params["arguments"]);
            return match memo.filter(|_| params["name"] == REMEMBER) {
                Some(memo) => Served::Remember(memo),
                None => Served::Reply(error(message, INVALID_PARAMS, "no such tool, or no `note`")),
            };
        }
        "ping" => json!({}),
        method if method.starts_with("notifications/") => json!({}),
        _ => return Served::Reply(error(message, METHOD_NOT_FOUND, "method not found")),
    };
    Served::Reply(answer(&message["id"], &result))
}

/// Answers a line that the agent wrote to such a process, if it takes an answer. The process keeps
/// nothing and does not know whether the app will.
pub fn hand_over(line: &str) -> Option<String> {
    let message: Value = serde_json::from_str(line).ok()?;
    let call = message.get("id")?;
    let answer = match serve("", &message) {
        Served::Reply(answer) => answer,
        Served::Remember(_) => called(call, Ok(HANDED_OVER)),
    };
    Some(answer.to_string())
}

/// The answer to a call of the tool. The error is for the agent.
pub(crate) fn called(call: &Value, done: Result<&str, &str>) -> Value {
    let (Ok(text) | Err(text)) = done;
    let result = json!({
        "content": [{ "type": "text", "text": text }],
        "isError": done.is_err(),
    });
    answer(call, &result)
}

fn answer(call: &Value, result: &Value) -> Value {
    // A notification has no ID, but the agent waits for a message here all the same.
    let call = if call.is_null() { &json!(0) } else { call };
    json!({ "jsonrpc": "2.0", "id": call, "result": result })
}

fn error(message: &Value, code: i32, text: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": message["id"],
        "error": { "code": code, "message": text },
    })
}

fn remember_tool() -> Value {
    json!({
        "name": REMEMBER,
        "description": format!(
            "Saves one thing in your own memory, which you are given at the start of every later \
             conversation, in any project folder or worktree you work in. The user sees what you \
             save and can change it. {RULES}"
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "note": {
                    "type": "string",
                    "description": "One line that makes sense on its own later.",
                },
                "topic": {
                    "type": "string",
                    "description": "Only with `details`: a few words that name the file they are \
                        kept in. Details with the same topic are kept together.",
                },
                "details": {
                    "type": "string",
                    "description": "What does not fit in one line, in Markdown. It is read only \
                        when needed, so `note` has to say what is there.",
                },
            },
            "required": ["note"],
        },
        // Without this the agent would have to look for the tool first.
        "_meta": { "anthropic/alwaysLoad": true, "antigravity/alwaysLoad": true },
    })
}
