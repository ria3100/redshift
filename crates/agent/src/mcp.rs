// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The app as an MCP server for its agent: the tools it offers, and the calls that wait for the app.
//! For Claude Code the messages come over the agent's own connection. An agent that has to start its
//! servers starts this app's program with [`RELAY_ARGUMENT`], which only carries the messages
//! between the agent and a socket of the app.

use std::collections::HashMap;

use redshift_core::id::new_id;
use redshift_core::memory::RULES;
use serde_json::{Value, json};

use crate::Launch;

/// Makes this app's program such a relay; the path of the socket follows.
pub const RELAY_ARGUMENT: &str = "--relay-tools";

pub(crate) const REMEMBER: &str = "remember";

const NAME: &str = "redshift";
/// Characters that tell the server of one start from any other.
const MARK_LENGTH: usize = 12;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;

/// The agent uses one of the app's tools and waits for [`crate::Connection::returned`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub id: String,
    pub wanted: Wanted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    /// The bot wants to keep something in its memory.
    Remember(Memo),
}

/// What the agent wants its bot to remember, unchecked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memo {
    pub note: String,
    pub topic: Option<String>,
    pub details: Option<String>,
}

pub(crate) enum Served {
    /// The message to send back.
    Reply(Value),
    /// It is answered when it is known what came of it.
    Call(Call),
    /// Nobody waits any more for the call with this ID.
    Cancelled(String),
    /// The message takes no answer.
    Nothing,
}

/// The tools for one process of an agent.
#[derive(Debug, Default)]
pub(crate) struct Server {
    /// Another one each time, so that a server in the user's or the project's settings is never
    /// taken for the app's.
    pub(crate) name: String,
    remembers: bool,
    /// Calls that wait, with their ID in the protocol.
    calls: HashMap<String, Value>,
}

impl Server {
    /// `None` if there is no tool for it.
    pub(crate) fn of(launch: &Launch) -> Option<Self> {
        let bot = launch.bot.as_ref();
        let remembers = bot.is_some_and(|bot| !bot.memory.is_empty());
        let mark: String = new_id().replace('-', "");
        remembers.then(|| Self {
            name: format!("{NAME}_{}", &mark[..MARK_LENGTH.min(mark.len())]),
            remembers,
            calls: HashMap::new(),
        })
    }

    /// Follows what a bot is told about its memory: another server may have a tool of that name.
    pub(crate) fn introduction(&self) -> Option<String> {
        self.remembers.then(|| {
            format!(
                "The `{REMEMBER}` tool is the one of the server `{}`.",
                self.name
            )
        })
    }

    /// The names of the tools it has.
    pub(crate) fn tools(&self) -> impl Iterator<Item = &'static str> {
        self.remembers.then_some(REMEMBER).into_iter()
    }

    pub(crate) fn serve(&mut self, message: &Value) -> Served {
        let params = &message["params"];
        let result = match message["method"].as_str().unwrap_or_default() {
            "initialize" => json!({
                "protocolVersion": params["protocolVersion"],
                "capabilities": { "tools": {} },
                "serverInfo": { "name": NAME, "version": env!("CARGO_PKG_VERSION") },
            }),
            "tools/list" => {
                let tools: Vec<Value> = self.tools().map(described).collect();
                json!({ "tools": tools })
            }
            "tools/call" => {
                let Some(wanted) = self.wanted(params) else {
                    let text = "no such tool, or something is missing in the call";
                    return Served::Reply(error(message, INVALID_PARAMS, text));
                };
                let id = name_of(&message["id"]);
                self.calls.insert(id.clone(), message["id"].clone());
                return Served::Call(Call { id, wanted });
            }
            "notifications/cancelled" => {
                let id = name_of(&params["requestId"]);
                return match self.calls.remove(&id) {
                    Some(_) => Served::Cancelled(id),
                    None => Served::Nothing,
                };
            }
            "ping" => json!({}),
            _ if message.get("id").is_none() => return Served::Nothing,
            _ => return Served::Reply(error(message, METHOD_NOT_FOUND, "method not found")),
        };
        Served::Reply(answer(&message["id"], &result))
    }

    /// The answer to a call, unless nobody waits for it. The error is for the agent.
    pub(crate) fn returned(&mut self, id: &str, result: Result<&str, &str>) -> Option<Value> {
        let call = self.calls.remove(id)?;
        let (Ok(text) | Err(text)) = result;
        let result = json!({
            "content": [{ "type": "text", "text": text }],
            "isError": result.is_err(),
        });
        Some(answer(&call, &result))
    }

    fn wanted(&self, params: &Value) -> Option<Wanted> {
        let name = params["name"].as_str()?;
        let field = |key: &str| params["arguments"][key].as_str().map(str::to_owned);
        match self.tools().find(|tool| *tool == name)? {
            REMEMBER => Some(Wanted::Remember(Memo {
                note: field("note")?,
                topic: field("topic"),
                details: field("details"),
            })),
            _ => None,
        }
    }
}

/// Apart from the IDs of what the agent asks the user in its own protocol.
fn name_of(call: &Value) -> String {
    format!("tool-{call}")
}

pub(crate) fn answer(call: &Value, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": call, "result": result })
}

fn error(message: &Value, code: i32, text: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": message["id"],
        "error": { "code": code, "message": text },
    })
}

fn described(tool: &str) -> Value {
    json!({
        "name": tool,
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
