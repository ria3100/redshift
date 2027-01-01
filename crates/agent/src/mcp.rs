// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The app as an MCP server for its agent: the tools it offers, and the calls that wait for the app.
//! For Claude Code the messages come over the agent's own connection. An agent that has to start its
//! servers starts this app's program with [`RELAY_ARGUMENT`], which only carries the messages
//! between the agent and a socket of the app.

use std::collections::HashMap;
use std::time::Duration;

use redshift_core::delegation::Delegation;
use redshift_core::id::new_id;
use redshift_core::memory::RULES;
use serde_json::{Value, json};

use crate::{Event, Host, Launch, Output, Role};

/// Makes this app's program such a relay; the path of the socket follows.
pub const RELAY_ARGUMENT: &str = "--relay-tools";
/// The variable of the relay with [`Host::token`].
pub const RELAY_TOKEN: &str = "REDSHIFT_RELAY_TOKEN";

pub(crate) const REMEMBER: &str = "remember";
pub(crate) const ASK_BOT: &str = "ask_bot";
pub(crate) const WAIT_FOR_BOT: &str = "wait_for_bot";
const START_WORKER: &str = "start_worker";
const TELL_WORKER: &str = "tell_worker";
const STOP_WORKER: &str = "stop_worker";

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
    /// Another bot is to do something and answer.
    AskBot {
        bot: String,
        request: String,
    },
    /// The agent still wants the answer of the bot it asked.
    WaitForBot,
    /// A new worker is to do `work`, as the bot if one is named.
    StartWorker {
        title: String,
        work: String,
        bot: Option<String>,
    },
    /// The worker, named by its title, has more to do.
    TellWorker {
        worker: String,
        work: String,
    },
    StopWorker {
        worker: String,
    },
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
    /// The names of the tools it has.
    tools: Vec<&'static str>,
    /// Calls that wait, with their ID in the protocol.
    calls: HashMap<String, Value>,
}

impl Server {
    /// `patience` is how long the agent waits for a tool. `None` if there is no tool for it.
    pub(crate) fn of(launch: &Launch, patience: Option<Duration>) -> Option<Self> {
        let bot = launch.bot.as_ref();
        let remembers = bot.is_some_and(|bot| !bot.memory.is_empty());
        let asks = matches!(launch.role, Role::Session(_));
        let delegates = launch.delegation() != Delegation::Off;
        let tools = [
            (REMEMBER, remembers),
            (ASK_BOT, asks),
            // It does not wait long for a tool, so it has to wait again.
            (WAIT_FOR_BOT, asks && patience.is_some()),
            (START_WORKER, delegates),
            (TELL_WORKER, delegates),
            (STOP_WORKER, delegates),
        ];
        let tools = tools.into_iter().filter(|(_, has)| *has);
        let tools: Vec<_> = tools.map(|(tool, _)| tool).collect();
        let mark: String = new_id().replace('-', "");
        (!tools.is_empty()).then(|| Self {
            name: format!("{NAME}_{}", &mark[..MARK_LENGTH.min(mark.len())]),
            tools,
            calls: HashMap::new(),
        })
    }

    /// Follows what an agent is told about its memory and its workers: another server may have tools
    /// of those names.
    pub(crate) fn introduction(&self) -> Option<String> {
        let told = |tool: &&str| ![ASK_BOT, WAIT_FOR_BOT].contains(tool);
        let tools: Vec<String> = self
            .tools()
            .filter(told)
            .map(|tool| format!("`{tool}`"))
            .collect();
        let name = &self.name;
        match &tools[..] {
            [] => None,
            [tool] => Some(format!(
                "The {tool} tool is the one of the server `{name}`."
            )),
            tools => Some(format!(
                "The tools {} are those of the server `{name}`.",
                tools.join(", ")
            )),
        }
    }

    /// Those that it can use without asking: the user pointed at the bots, and chose that there are
    /// workers.
    pub(crate) fn free_tools(&self) -> impl Iterator<Item = &'static str> {
        self.tools().filter(|tool| *tool != REMEMBER)
    }

    pub(crate) fn tools(&self) -> impl Iterator<Item = &'static str> {
        self.tools.iter().copied()
    }

    /// What came through the relay.
    pub(crate) fn hear(&mut self, message: &str) -> Output {
        let mut output = Output::default();
        let Ok(message) = serde_json::from_str::<Value>(message) else {
            return output;
        };
        match self.serve(&message) {
            Served::Reply(reply) => output.relay.push(reply.to_string()),
            Served::Call(call) => output.events.push(Event::Called(call)),
            Served::Cancelled(id) => output.events.push(Event::Withdrawn { id }),
            Served::Nothing => {}
        }
        output
    }

    /// As [`Self::returned`], through the relay.
    pub(crate) fn tell(&mut self, id: &str, result: Result<&str, &str>) -> Output {
        let message = self.returned(id, result);
        Output {
            relay: message.iter().map(Value::to_string).collect(),
            ..Output::default()
        }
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
            ASK_BOT => Some(Wanted::AskBot {
                bot: field("bot")?,
                request: field("request")?,
            }),
            WAIT_FOR_BOT => Some(Wanted::WaitForBot),
            START_WORKER => Some(Wanted::StartWorker {
                title: field("title")?,
                work: field("work")?,
                bot: field("bot"),
            }),
            TELL_WORKER => Some(Wanted::TellWorker {
                worker: field("worker")?,
                work: field("work")?,
            }),
            STOP_WORKER => Some(Wanted::StopWorker {
                worker: field("worker")?,
            }),
            _ => None,
        }
    }
}

/// What the relay is started with.
pub(crate) fn relay_arguments(host: &Host) -> Value {
    json!([RELAY_ARGUMENT, host.socket, host.protocol.to_string()])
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

/// What a tool for workers does, what it takes, and what of that it needs.
fn for_workers(tool: &str) -> (String, Value, Value) {
    match tool {
        START_WORKER => (
            "Starts a worker, another agent, on work in this folder and returns at once. It goes \
             on after your turn; end yours, and the app begins your next one with its report. One \
             worker works at a time."
                .to_owned(),
            json!({
                "title": {
                    "type": "string",
                    "description": "What the work is about, in two to five words. The user sees \
                        it, and you name the worker by it.",
                },
                "work": {
                    "type": "string",
                    "description": "All that the worker has to know: what to do and why, where, \
                        what is settled, what not to touch, and how to check it. It knows nothing \
                        of this conversation; it gets this and the changes in the folder.",
                },
                "bot": {
                    "type": "string",
                    "description": "Only when the user wants it from a bot that they pointed at \
                        with @ in this conversation: the bot's name, as the note with their message has it.",
                },
            }),
            json!(["title", "work"]),
        ),
        TELL_WORKER => (
            "Gives a worker that is done, or was cut off, more to do in the same conversation and \
             returns at once, as `start_worker` does. For corrections and what follows from its \
             work."
                .to_owned(),
            json!({
                "worker": { "type": "string", "description": "Its title." },
                "work": {
                    "type": "string",
                    "description": "What to do now. It knows what it did before, and nothing of \
                        what you found since.",
                },
            }),
            json!(["worker", "work"]),
        ),
        _ => (
            "Stops a worker at once, when what it does is not wanted any more. What it changed \
             stays."
                .to_owned(),
            json!({ "worker": { "type": "string", "description": "Its title." } }),
            json!(["worker"]),
        ),
    }
}

fn described(tool: &str) -> Value {
    let (description, properties, required) = match tool {
        REMEMBER => (
            format!(
                "Saves one thing in your own memory, which you are given at the start of every \
                 later conversation, in any project folder or worktree you work in. The user sees \
                 what you save and can change it. {RULES}"
            ),
            json!({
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
            }),
            json!(["note"]),
        ),
        WAIT_FOR_BOT => (
            "Waits on for the bot that you asked with `ask_bot` and returns its answer.".to_owned(),
            json!({}),
            json!([]),
        ),
        START_WORKER | TELL_WORKER | STOP_WORKER => for_workers(tool),
        _ => (
            "Has one of the user's bots do something in this folder and returns its answer. Only \
             for bots that the user pointed at with @ in this conversation, and only when the user \
             wants that from the bot. It can take many minutes; you wait meanwhile. The bot knows \
             nothing of this conversation: it gets your request and the changes in the folder."
                .to_owned(),
            json!({
                "bot": {
                    "type": "string",
                    "description": "The bot's name, as the note with the user's message has it.",
                },
                "request": {
                    "type": "string",
                    "description": "All that the bot has to know: what the user wants from it, \
                        what it is about, and whether it may change files.",
                },
            }),
            json!(["bot", "request"]),
        ),
    };
    json!({
        "name": tool,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
        // Without this the agent would have to look for the tool first.
        "_meta": { "anthropic/alwaysLoad": true, "antigravity/alwaysLoad": true },
    })
}

#[cfg(test)]
mod tests {
    use redshift_core::workspace::Mode;

    use super::*;

    const NONE: Role = Role::Session(Delegation::Off);

    fn launch(role: Role) -> Launch {
        Launch {
            conversation: None,
            resume: false,
            cut: None,
            mode: Mode::Ask,
            model: None,
            effort: None,
            bot: None,
            role,
        }
    }

    #[test]
    fn a_bot_on_an_errand_cannot_ask_bots() {
        let short = Some(Duration::from_secs(1));
        assert!(Server::of(&launch(Role::Errand), short).is_none());
        assert!(Server::of(&launch(Role::Worker), short).is_none());
        let tools = |patience| {
            let server = Server::of(&launch(NONE), patience).unwrap();
            assert_eq!(server.introduction(), None);
            server.tools().collect::<Vec<_>>()
        };
        assert_eq!(tools(None), [ASK_BOT]);
        assert_eq!(tools(short), [ASK_BOT, WAIT_FOR_BOT]);
    }

    #[test]
    fn a_session_that_delegates_has_tools_for_workers() {
        let mut server = Server::of(&launch(Role::Session(Delegation::Auto)), None).unwrap();
        assert_eq!(
            server.tools().collect::<Vec<_>>(),
            [ASK_BOT, START_WORKER, TELL_WORKER, STOP_WORKER]
        );
        assert!(server.introduction().unwrap().contains("`start_worker`"));
        let mut call = |name: &str, arguments: Value| {
            let params = json!({ "name": name, "arguments": arguments });
            match server.serve(&json!({ "id": 1, "method": "tools/call", "params": params })) {
                Served::Call(call) => Some(call.wanted),
                _ => None,
            }
        };
        assert_eq!(call(START_WORKER, json!({ "title": "a" })), None);
        let start = Wanted::StartWorker {
            title: "a".into(),
            work: "b".into(),
            bot: None,
        };
        assert_eq!(
            call(START_WORKER, json!({ "title": "a", "work": "b" })),
            Some(start)
        );
        let tell = Wanted::TellWorker {
            worker: "a".into(),
            work: "c".into(),
        };
        assert_eq!(
            call(TELL_WORKER, json!({ "worker": "a", "work": "c" })),
            Some(tell)
        );
        let stop = Wanted::StopWorker { worker: "a".into() };
        assert_eq!(call(STOP_WORKER, json!({ "worker": "a" })), Some(stop));
    }

    #[test]
    fn a_call_without_its_request_is_refused() {
        let mut server = Server::of(&launch(NONE), None).unwrap();
        let mut call = |arguments: Value| {
            let params = json!({ "name": ASK_BOT, "arguments": arguments });
            server.serve(&json!({ "id": 1, "method": "tools/call", "params": params }))
        };
        assert!(matches!(call(json!({ "bot": "a" })), Served::Reply(_)));
        let whole = json!({ "bot": "a", "request": "look" });
        assert!(matches!(
            call(whole),
            Served::Call(Call { wanted: Wanted::AskBot { bot, request }, .. })
                if bot == "a" && request == "look"
        ));
    }
}
