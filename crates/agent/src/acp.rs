// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The Agent Client Protocol: JSON-RPC 2.0 over the agent's input and output, a message a line.
//! What an agent adds to it or words in its own way is its [`Dialect`].
//!
//! - A connection first says hello, then opens a conversation, then sets its model, effort and
//!   mode, a step at a time. What the user says meanwhile is held.
//! - Each message of the user is a request, answered when the turn ends. One sent into a turn takes
//!   the turn over, so the turn is over when no such request is left.
//! - The agent asks before it does something. What the app's modes, a bot's folders and what was
//!   allowed for the session decide is answered here; the rest goes to the user.

mod call;
mod places;

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use redshift_core::rewind::Cut;
use redshift_core::spent::{Tally, Tokens};
use redshift_core::workspace::Mode;
use serde_json::{Map, Value, json};

pub(crate) use self::call::Call;
pub use self::places::meets;
use self::places::{Places, Verdict};
use crate::mcp::{RELAY_ARGUMENT, Served, Server};
use crate::{
    Answer, Approval, Choice, Command, Connection, Effort, Event, Host, Image, Inquiry, Launch,
    Model, Output, Question, Reply, Role, Scope, Trouble, TurnEnd,
};

const PROTOCOL: u64 = 1;
const METHOD_NOT_FOUND: i32 = -32601;
const SIGNED_OUT: i64 = -32000;
const NOT_FOUND: i64 = -32002;
const INTERNAL_ERROR: i64 = -32603;

/// For each step until a conversation is open. The agent starts its MCP servers in one of them.
const STEP_LIMIT: Duration = Duration::from_secs(60);
/// For a turn to end after it was stopped.
const STOP_LIMIT: Duration = Duration::from_secs(10);

const MODEL: &str = "model";
const EFFORT: &str = "thought_level";
const MODE: &str = "mode";

/// What the protocol leaves to the agent.
pub(crate) trait Dialect: Send + Sync {
    /// See [`crate::Abilities::tool_patience`].
    fn tool_patience(&self) -> Option<Duration>;

    /// Why the app cannot work with this version of it.
    fn problem(&self, info: &Value) -> Option<Trouble>;

    fn mode(&self, mode: Mode) -> &'static str;

    /// `_meta` for opening a conversation with instructions, or as a copy up to a message.
    fn opening(&self, instructions: Option<&str>, up_to: Option<&str>) -> Option<Value>;

    /// How it names a tool of an MCP server.
    fn tool(&self, server: &str, tool: &str) -> String;

    /// The command that a call runs.
    fn command<'a>(&self, input: &'a Value) -> Option<&'a str>;

    /// What a call is for, in the agent's words.
    fn purpose<'a>(&self, input: &'a Value) -> Option<&'a str>;

    /// Whether this part of a call's input changes nothing about what it does.
    fn is_remark(&self, key: &str) -> bool;

    /// Folders of a project whose files can make it run commands.
    fn settings(&self) -> &'static [&'static str];

    /// The output itself, without what the agent writes around it, and whether it says that the
    /// call failed.
    fn output<'a>(&self, call: &Call<'a>) -> (Option<&'a str>, bool);
}

/// What a connection is for.
enum Purpose {
    Talk,
    /// Only to make a copy of a conversation.
    Copy,
}

/// How far it is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Greeting,
    Opening,
    Setting,
    Open,
    /// It cannot be used any more.
    Broken,
}

/// A request that has no answer yet.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sent {
    Hello,
    Open,
    /// Finds out whether there is a record of the conversation, which could not be resumed.
    Look,
    Set(&'static str),
    Prompt,
}

/// What the user can allow for the session along with a call.
#[derive(Clone)]
enum Grant {
    /// The input of the command without the remarks.
    Command(Value),
    Edits,
}

/// An approval that waits.
struct Pending {
    request: Value,
    allow: Option<String>,
    deny: Option<String>,
    grant: Option<Grant>,
}

/// A field of a form, for a question.
struct Field {
    key: String,
    /// What the agent gets for each choice.
    values: Vec<Value>,
    multiple: bool,
    /// The field for the user's own words.
    own: Option<String>,
}

struct Form {
    request: Value,
    fields: Vec<Field>,
}

/// A call of a tool, as far as it was told. The parts come one after the other.
#[derive(Default)]
struct Known {
    call: Map<String, Value>,
    /// The agent asked before it.
    asked: bool,
    finished: bool,
}

/// One setting of a conversation, with what it can be.
#[derive(Default)]
struct Setting {
    id: String,
    current: String,
    options: Vec<(String, String)>,
}

pub(crate) struct Acp {
    dialect: &'static dyn Dialect,
    purpose: Purpose,
    launch: Launch,
    host: Host,
    places: Places,
    /// The app's tools.
    server: Option<Server>,
    stage: Stage,
    session: Option<String>,
    requests: u64,
    sent: BTreeMap<u64, Sent>,
    /// What to say once the conversation is open.
    held: Vec<Value>,
    settings: HashMap<&'static str, Setting>,
    /// The value each setting was last asked to have.
    wanted: HashMap<&'static str, String>,
    /// The turn was told to stop.
    stopping: Option<u64>,
    /// The agent has begun to answer.
    begun: bool,
    /// The message whose text arrives.
    speaking: Option<String>,
    /// The last message of the turn.
    last: Option<String>,
    /// Why the conversation could not be resumed.
    unresumed: Option<String>,
    /// Why a message of the turn was not taken.
    failure: Option<String>,
    /// What the messages of the turn took.
    spent: Tally,
    pendings: HashMap<String, Pending>,
    forms: HashMap<String, Form>,
    calls: HashMap<String, Known>,
    /// Commands that are allowed for the session.
    commands: Vec<Value>,
    /// Edits in the session's folder are allowed for the session.
    edits: bool,
}

impl Acp {
    pub(crate) fn talk(dialect: &'static dyn Dialect, launch: &Launch, host: &Host) -> Self {
        Self::new(dialect, Purpose::Talk, launch.clone(), host)
    }

    /// Makes a copy of a conversation up to a message, and tells its ID as [`Event::Ready`].
    pub(crate) fn copy(dialect: &'static dyn Dialect, cut: &Cut, host: &Host) -> Self {
        let launch = Launch {
            conversation: None,
            resume: false,
            cut: Some(cut.clone()),
            mode: Mode::Ask,
            model: None,
            effort: None,
            bot: None,
            role: Role::Errand,
        };
        Self::new(dialect, Purpose::Copy, launch, host)
    }

    fn new(dialect: &'static dyn Dialect, purpose: Purpose, launch: Launch, host: &Host) -> Self {
        let bot = launch.bot.as_ref();
        let server = match purpose {
            Purpose::Talk => Server::of(&launch, dialect.tool_patience()),
            Purpose::Copy => None,
        };
        Self {
            dialect,
            purpose,
            places: Places::new(host, bot, dialect.settings()),
            host: host.clone(),
            launch,
            server,
            stage: Stage::Greeting,
            session: None,
            requests: 0,
            sent: BTreeMap::new(),
            held: Vec::new(),
            settings: HashMap::new(),
            wanted: HashMap::new(),
            stopping: None,
            begun: false,
            speaking: None,
            last: None,
            unresumed: None,
            failure: None,
            spent: Tally::default(),
            pendings: HashMap::new(),
            forms: HashMap::new(),
            calls: HashMap::new(),
            commands: Vec::new(),
            edits: false,
        }
    }

    fn request(&mut self, sent: Sent, method: &str, params: &Value, output: &mut Output) {
        self.requests += 1;
        self.sent.insert(self.requests, sent);
        let message = json!({
            "jsonrpc": "2.0",
            "id": self.requests,
            "method": method,
            "params": params,
        });
        output.send.push(message.to_string());
    }

    fn breaks(&mut self, trouble: Trouble, output: &mut Output) {
        self.stage = Stage::Broken;
        self.sent.clear();
        self.held.clear();
        output.events.push(Event::Broken(trouble));
    }

    fn prompts(&self) -> usize {
        let prompts = self.sent.values().filter(|sent| **sent == Sent::Prompt);
        prompts.count()
    }

    fn answered(&mut self, message: &Value, output: &mut Output) {
        let Some(sent) = message["id"].as_u64().and_then(|id| self.sent.remove(&id)) else {
            return;
        };
        let error = message.get("error");
        let result = &message["result"];
        if sent == Sent::Prompt {
            self.prompt_answered(error, result, output);
            return;
        }
        if let Some(error) = error {
            let trouble = match (error["code"].as_i64(), sent) {
                // That can have any reason. Only loading tells whether there is a record.
                (Some(INTERNAL_ERROR), Sent::Open) if self.launch.resume => {
                    self.unresumed = Some(reason(error));
                    let params = json!({
                        "sessionId": self.launch.conversation,
                        "cwd": self.host.folder,
                        "mcpServers": [],
                    });
                    self.request(Sent::Look, "session/load", &params, output);
                    return;
                }
                (Some(NOT_FOUND), Sent::Look) => Trouble::NoConversation,
                (Some(SIGNED_OUT), _) => Trouble::SignedOut,
                _ => Trouble::Refused(self.unresumed.take().unwrap_or_else(|| reason(error))),
            };
            self.breaks(trouble, output);
            return;
        }
        match sent {
            Sent::Hello => match self.dialect.problem(&result["agentInfo"]) {
                Some(trouble) => self.breaks(trouble, output),
                None if result["protocolVersion"].as_u64() != Some(PROTOCOL) => {
                    let version = format!("protocolVersion: {}", result["protocolVersion"]);
                    self.breaks(Trouble::Refused(version), output);
                }
                None => self.open(output),
            },
            // It has the record. It does not go on here, since the relay for the app's tools has been
            // used up by the first try; the next process tries again.
            Sent::Look => {
                let reason = self.unresumed.take().unwrap_or_default();
                self.breaks(Trouble::Refused(reason), output);
            }
            Sent::Open => {
                let resumed = self.launch.conversation.clone();
                let id = result["sessionId"].as_str().map(str::to_owned);
                let Some(id) = id.or(resumed.filter(|_| self.launch.resume)) else {
                    self.breaks(Trouble::Refused("no sessionId".to_owned()), output);
                    return;
                };
                self.session = Some(id.clone());
                output.events.push(Event::Ready {
                    conversation: Some(id),
                });
                if matches!(self.purpose, Purpose::Copy) {
                    self.stage = Stage::Broken;
                    return;
                }
                self.stage = Stage::Setting;
                self.configured(&result["configOptions"], output);
                self.set_next(output);
            }
            Sent::Set(_) => {
                self.configured(&result["configOptions"], output);
                self.set_next(output);
            }
            Sent::Prompt => {}
        }
    }

    fn open(&mut self, output: &mut Output) {
        self.stage = Stage::Opening;
        let cut = self.launch.cut.clone().filter(|_| !self.launch.resume);
        let mut params = json!({ "cwd": self.host.folder, "mcpServers": [] });
        if let Some(server) = &self.server {
            params["mcpServers"] = json!([{
                "name": server.name,
                "command": self.host.executable,
                "args": [RELAY_ARGUMENT, self.host.socket, self.host.protocol.to_string()],
                "env": [],
            }]);
        }
        let instructions = self.launch.instructions(self.server.as_ref());
        let up_to = cut.as_ref().map(|cut| &*cut.at);
        if let Some(meta) = self.dialect.opening(instructions.as_deref(), up_to) {
            params["_meta"] = meta;
        }
        let method = if let Some(cut) = &cut {
            params["sessionId"] = json!(cut.conversation);
            "session/fork"
        } else if self.launch.resume {
            params["sessionId"] = json!(self.launch.conversation);
            "session/resume"
        } else {
            "session/new"
        };
        self.request(Sent::Open, method, &params, output);
    }

    /// Takes in what the conversation is set to.
    fn configured(&mut self, options: &Value, output: &mut Output) {
        for option in options.as_array().into_iter().flatten() {
            let is = |key: &str| option["category"] == key || option["id"] == key;
            let Some(key) = [MODEL, EFFORT, MODE].into_iter().find(|key| is(key)) else {
                continue;
            };
            let choices = option["options"].as_array().into_iter().flatten();
            let setting = Setting {
                id: option["id"].as_str().unwrap_or(key).to_owned(),
                current: option["currentValue"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                options: choices
                    .filter_map(|choice| {
                        let value = choice["value"].as_str()?;
                        let name = choice["name"].as_str().unwrap_or(value);
                        Some((value.to_owned(), name.to_owned()))
                    })
                    .collect(),
            };
            let before = self.settings.get(key);
            if before.is_none_or(|before| before.options != setting.options) {
                let options = setting.options.iter().cloned();
                match key {
                    MODEL => output.events.push(Event::Models(
                        options.map(|(id, name)| Model { id, name }).collect(),
                    )),
                    EFFORT => output.events.push(Event::Efforts(
                        options.map(|(id, name)| Effort { id, name }).collect(),
                    )),
                    _ => {}
                }
            }
            let is_new = before.is_none_or(|before| before.current != setting.current);
            if key == MODEL && is_new && !setting.current.is_empty() {
                output.events.push(Event::Using(setting.current.clone()));
            }
            self.settings.insert(key, setting);
        }
    }

    /// Sets what is not yet as it should be, and then says what was held.
    fn set_next(&mut self, output: &mut Output) {
        if self.sent.values().any(|sent| matches!(sent, Sent::Set(_))) {
            return;
        }
        for key in [MODEL, EFFORT, MODE] {
            let wanted = match key {
                MODEL => self.launch.model.clone(),
                EFFORT => self.launch.effort.clone(),
                _ => Some(self.dialect.mode(self.launch.mode).to_owned()),
            };
            let Some(wanted) = wanted else { continue };
            let setting = self.settings.get(key);
            if setting.is_some_and(|setting| setting.current == wanted) {
                continue;
            }
            let has = |setting: &Setting| setting.options.iter().any(|(id, _)| *id == wanted);
            if key == MODEL
                && setting.is_some_and(|setting| !setting.options.is_empty() && !has(setting))
            {
                self.breaks(Trouble::NoModel(wanted), output);
                return;
            }
            // What there is depends on the model.
            if key == EFFORT && !setting.is_some_and(has) {
                continue;
            }
            if self.wanted.get(key) == Some(&wanted) {
                self.breaks(Trouble::Refused(format!("{key}: {wanted}")), output);
                return;
            }
            self.set(key, &wanted, output);
            return;
        }
        self.wanted.clear();
        self.stage = Stage::Open;
        for prompt in std::mem::take(&mut self.held) {
            self.say(&prompt, output);
        }
    }

    fn set(&mut self, key: &'static str, value: &str, output: &mut Output) {
        let id = self.settings.get(key).map_or(key, |setting| &*setting.id);
        let params = json!({ "sessionId": self.session, "configId": id, "value": value });
        self.wanted.insert(key, value.to_owned());
        self.request(Sent::Set(key), "session/set_config_option", &params, output);
    }

    /// The agent may change its mode by itself. One that asks less than the user wants is not left.
    fn watch_mode(&mut self, output: &mut Output) {
        let current = self.settings.get(MODE).map(|mode| &*mode.current);
        let is_ours = Mode::ALL
            .iter()
            .any(|mode| Some(self.dialect.mode(*mode)) == current);
        if self.stage == Stage::Open && is_ours {
            self.set_next(output);
        }
    }

    fn say(&mut self, content: &Value, output: &mut Output) {
        let params = json!({ "sessionId": self.session, "prompt": content });
        self.request(Sent::Prompt, "session/prompt", &params, output);
    }

    fn prompt_answered(&mut self, error: Option<&Value>, result: &Value, output: &mut Output) {
        if let Some(error) = error {
            self.failure = Some(reason(error));
        }
        self.spent.add(tokens(&result["usage"]));
        if self.prompts() > 0 {
            return;
        }
        let how = match (self.failure.take(), result["stopReason"].as_str()) {
            (Some(reason), _) => TurnEnd::Failed(reason),
            (None, Some("end_turn")) => TurnEnd::Done,
            (None, Some("cancelled")) => TurnEnd::Interrupted,
            (None, other) => TurnEnd::Failed(other.unwrap_or("no stopReason").to_owned()),
        };
        self.end_turn(how, output);
    }

    fn end_turn(&mut self, how: TurnEnd, output: &mut Output) {
        self.end_text(output);
        self.cancel_requests(output);
        self.stopping = None;
        self.begun = false;
        self.failure = None;
        let last = self.last.take();
        let spent = Event::Spent(std::mem::take(&mut self.spent).total());
        output
            .events
            .extend([spent, Event::TurnEnded { how, last }]);
    }

    fn end_text(&mut self, output: &mut Output) {
        if self.speaking.take().is_some() {
            output.events.push(Event::TextEnd);
        }
    }

    /// Lets the agent know that nobody answers.
    fn cancel_requests(&mut self, output: &mut Output) {
        for (_, pending) in self.pendings.drain() {
            output.send.push(chosen(&pending.request, None));
        }
        for (_, form) in self.forms.drain() {
            let result = json!({ "action": "cancel" });
            output.send.push(respond(&form.request, &result));
        }
    }

    fn updated(&mut self, update: &Value, output: &mut Output) {
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        match kind {
            "available_commands_update" => {
                let list = update["availableCommands"].as_array().into_iter().flatten();
                let commands = list.filter_map(|command| {
                    Some(Command {
                        name: command["name"].as_str()?.to_owned(),
                        description: command["description"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned(),
                    })
                });
                output.events.push(Event::Commands(commands.collect()));
            }
            "session_info_update" => {
                if let Some(title) = update["title"].as_str() {
                    output.events.push(Event::Titled(title.to_owned()));
                }
            }
            "config_option_update" => {
                self.configured(&update["configOptions"], output);
                self.watch_mode(output);
            }
            "current_mode_update" => {
                if let (Some(mode), Some(id)) = (
                    self.settings.get_mut(MODE),
                    update["currentModeId"].as_str(),
                ) {
                    id.clone_into(&mut mode.current);
                }
                self.watch_mode(output);
            }
            // Before that they are of earlier turns.
            _ if self.stage != Stage::Open => {}
            "agent_message_chunk" => {
                self.begin(output);
                let id = update["messageId"].as_str().unwrap_or_default();
                if self.speaking.as_deref().is_some_and(|other| other != id) {
                    self.end_text(output);
                }
                if let Some(text) = update["content"]["text"].as_str() {
                    self.speaking = Some(id.to_owned());
                    output.events.push(Event::Text(text.to_owned()));
                }
                self.passed(id);
            }
            "agent_thought_chunk" => {
                self.begin(output);
                self.passed(update["messageId"].as_str().unwrap_or_default());
            }
            "tool_call" | "tool_call_update" => {
                self.begin(output);
                self.called(update, output);
            }
            _ => {}
        }
    }

    fn begin(&mut self, output: &mut Output) {
        if !self.begun && self.prompts() > 0 {
            self.begun = true;
            output.events.push(Event::TurnStarted);
        }
    }

    fn passed(&mut self, message: &str) {
        if !message.is_empty() {
            self.last = Some(message.to_owned());
        }
    }

    /// The call is of one of the app's tools.
    fn is_own(&self, call: &Call<'_>) -> bool {
        self.server.as_ref().is_some_and(|server| {
            let mut tools = server.tools();
            tools.any(|tool| self.dialect.tool(&server.name, tool) == call.name())
        })
    }

    /// Something about a call of a tool.
    fn called(&mut self, update: &Value, output: &mut Output) {
        let Some(id) = update["toolCallId"].as_str() else {
            return;
        };
        let is_new = !self.calls.contains_key(id);
        let known = self.calls.entry(id.to_owned()).or_default();
        if known.finished {
            return;
        }
        merge(&mut known.call, update);
        let asked = known.asked;
        let value = Value::Object(known.call.clone());
        let call = Call(&value);
        // What comes of those arrives through the relay.
        let is_own = self.is_own(&call);
        if is_new && !is_own {
            self.end_text(output);
            let (kind, detail) = call.describe(self.dialect);
            output.events.push(Event::ToolStarted {
                id: id.to_owned(),
                name: call.name().to_owned(),
                kind,
                detail,
            });
        }
        let failed = match call.status() {
            "completed" => false,
            "failed" | "cancelled" => true,
            _ => return,
        };
        if let Some(known) = self.calls.get_mut(id) {
            known.finished = true;
            known.call.clear();
        }
        if is_own {
            return;
        }
        let (text, says_failed) = self.dialect.output(&call);
        output.events.push(Event::ToolFinished {
            id: id.to_owned(),
            failed: failed || says_failed,
            detail: call.outcome(text),
        });
        // A setting of the user's can let it edit without asking.
        if !failed
            && !asked
            && call.changes_files()
            && let Some(path) = self.places.locked(&call.paths())
        {
            self.breaks(Trouble::EditedBot(path), output);
        }
    }

    fn asks_to_act(&mut self, request: &Value, params: &Value, output: &mut Output) {
        let update = &params["toolCall"];
        let id = update["toolCallId"].as_str().unwrap_or_default();
        let known = self.calls.entry(id.to_owned()).or_default();
        known.asked = true;
        let mut value = known.call.clone();
        merge(&mut value, update);
        let value = Value::Object(value);
        let call = Call(&value);
        let option = |kind: &str| {
            let mut options = params["options"].as_array().into_iter().flatten();
            let option = options.find(|option| option["kind"] == kind)?;
            option["optionId"].as_str().map(str::to_owned)
        };
        let (allow, deny) = (option("allow_once"), option("reject_once"));
        if self.stopping.is_some() {
            output.send.push(chosen(request, None));
            return;
        }
        let grant = self.grant(&call);
        match self.decide(&call, grant.as_ref()) {
            Verdict::Allow => output.send.push(chosen(request, allow.as_deref())),
            Verdict::Deny => output.send.push(chosen(request, deny.as_deref())),
            Verdict::Ask => {
                let id = request.to_string();
                let (kind, detail) = call.describe(self.dialect);
                output.events.push(Event::ApprovalRequested(Approval {
                    id: id.clone(),
                    tool: call.name().to_owned(),
                    kind,
                    detail,
                    text: call.full_text(self.dialect),
                    reason: self.dialect.purpose(call.input()).map(str::to_owned),
                    session_scope: match grant {
                        Some(Grant::Command(_)) => vec![Scope::SameCommand],
                        Some(Grant::Edits) => vec![Scope::Edits],
                        None => Vec::new(),
                    },
                }));
                let pending = Pending {
                    request: request.clone(),
                    allow,
                    deny,
                    grant,
                };
                self.pendings.insert(id, pending);
            }
        }
    }

    fn grant(&self, call: &Call<'_>) -> Option<Grant> {
        if call.runs_command() {
            self.dialect.command(call.input())?;
            let mut input = call.input().as_object()?.clone();
            input.retain(|key, _| !self.dialect.is_remark(key));
            return Some(Grant::Command(Value::Object(input)));
        }
        let within = call.edits() && self.places.are_open(&call.paths());
        within.then_some(Grant::Edits)
    }

    fn decide(&self, call: &Call<'_>, grant: Option<&Grant>) -> Verdict {
        let paths = call.paths();
        // The app itself decides about them, and shows what it did.
        if self.is_own(call) {
            return Verdict::Allow;
        }
        if call.may_change_files() && self.places.locked(&paths).is_some() {
            return Verdict::Deny;
        }
        let allowed = match grant {
            _ if self.launch.mode == Mode::Full => true,
            Some(Grant::Edits) => self.edits || self.launch.mode == Mode::AcceptEdits,
            Some(Grant::Command(input)) => self.commands.contains(input),
            None => call.reads() && self.places.are_readable(&paths),
        };
        if allowed {
            Verdict::Allow
        } else {
            Verdict::Ask
        }
    }

    fn asks_user(&mut self, request: &Value, params: &Value, output: &mut Output) {
        let (fields, questions) = form(&params["requestedSchema"]);
        if questions.is_empty() || self.stopping.is_some() {
            let action = if questions.is_empty() {
                "decline"
            } else {
                "cancel"
            };
            output
                .send
                .push(respond(request, &json!({ "action": action })));
            return;
        }
        let id = request.to_string();
        let form = Form {
            request: request.clone(),
            fields,
        };
        self.forms.insert(id.clone(), form);
        output.events.push(Event::Asked(Inquiry { id, questions }));
    }
}

impl Connection for Acp {
    fn start(&mut self) -> Output {
        let mut output = Output::default();
        if self.launch.mode == Mode::Auto && self.places.has_locked_within() {
            self.breaks(Trouble::AutoWithBot, &mut output);
            return output;
        }
        let params = json!({
            "protocolVersion": PROTOCOL,
            "clientInfo": { "name": "redshift", "version": env!("CARGO_PKG_VERSION") },
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false,
                "elicitation": { "form": {} },
            },
        });
        self.request(Sent::Hello, "initialize", &params, &mut output);
        output
    }

    fn handle(&mut self, message: &str) -> Output {
        let mut output = Output::default();
        // Something else may write to the output.
        let Ok(message) = serde_json::from_str::<Value>(message) else {
            return output;
        };
        if self.stage == Stage::Broken || !message.is_object() {
            return output;
        }
        let params = &message["params"];
        match (message["method"].as_str(), message.get("id")) {
            (None, _) => self.answered(&message, &mut output),
            (Some("session/request_permission"), Some(id)) => {
                self.asks_to_act(id, params, &mut output);
            }
            (Some("elicitation/create"), Some(id)) => self.asks_user(id, params, &mut output),
            (Some(_), Some(id)) => {
                let error = json!({ "code": METHOD_NOT_FOUND, "message": "method not found" });
                let reply = json!({ "jsonrpc": "2.0", "id": id, "error": error });
                output.send.push(reply.to_string());
            }
            (Some("session/update"), None) => {
                let session = params["sessionId"].as_str();
                if self.session.is_none() || self.session.as_deref() == session {
                    self.updated(&params["update"], &mut output);
                }
            }
            (Some("$/cancel_request"), None) => {
                let id = params["requestId"].to_string();
                if self.pendings.remove(&id).is_some() || self.forms.remove(&id).is_some() {
                    output.events.push(Event::Withdrawn { id });
                }
            }
            (Some(_), None) => {}
        }
        output
    }

    fn prompt(&mut self, material: Option<&str>, text: &str, images: &[Image]) -> Output {
        let mut output = Output::default();
        let images = images
            .iter()
            .map(|image| json!({ "type": "image", "mimeType": image.kind, "data": image.data }));
        let block = |text: &str| json!({ "type": "text", "text": text });
        let text = (!text.is_empty()).then(|| block(text));
        let material = material.map(block).into_iter();
        let content: Value = material.chain(images).chain(text).collect();
        self.stopping = None;
        if self.stage == Stage::Open {
            self.say(&content, &mut output);
        } else {
            self.held.push(content);
        }
        output
    }

    fn set_mode(&mut self, mode: Mode) -> Option<Output> {
        if mode == Mode::Auto && self.places.has_locked_within() {
            // Nothing more than before is allowed until the next process refuses.
            self.launch.mode = Mode::Ask;
            return None;
        }
        self.launch.mode = mode;
        let mut output = Output::default();
        if self.stage == Stage::Open {
            self.set_next(&mut output);
        }
        Some(output)
    }

    fn interrupt(&mut self) -> Output {
        let mut output = Output::default();
        self.held.clear();
        self.cancel_requests(&mut output);
        if self.prompts() == 0 {
            self.end_turn(TurnEnd::Interrupted, &mut output);
            return output;
        }
        let params = json!({ "sessionId": self.session });
        let cancel = json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": params });
        output.send.push(cancel.to_string());
        self.requests += 1;
        self.stopping = Some(self.requests);
        output
    }

    fn answer(&mut self, id: &str, answer: &Answer) -> Output {
        let Some(pending) = self.pendings.remove(id) else {
            return Output::default();
        };
        let option = match answer {
            Answer::Allow | Answer::AllowForSession => pending.allow,
            Answer::Deny => pending.deny,
        };
        if *answer == Answer::AllowForSession {
            match pending.grant {
                Some(Grant::Command(input)) => self.commands.push(input),
                Some(Grant::Edits) => self.edits = true,
                None => {}
            }
        }
        sends(chosen(&pending.request, option.as_deref()))
    }

    fn answer_questions(&mut self, id: &str, answers: Option<&[Reply]>) -> Output {
        let Some(form) = self.forms.remove(id) else {
            return Output::default();
        };
        let result = match answers {
            Some(answers) => {
                json!({ "action": "accept", "content": filled(&form.fields, answers) })
            }
            None => json!({ "action": "decline" }),
        };
        sends(respond(&form.request, &result))
    }

    fn returned(&mut self, id: &str, result: Result<&str, &str>) -> Output {
        let server = self.server.as_mut();
        let message = server.and_then(|server| server.returned(id, result));
        Output {
            relay: message.iter().map(Value::to_string).collect(),
            ..Output::default()
        }
    }

    fn relayed(&mut self, message: &str) -> Output {
        let mut output = Output::default();
        let message = serde_json::from_str::<Value>(message);
        let (Some(server), Ok(message)) = (&mut self.server, message) else {
            return output;
        };
        match server.serve(&message) {
            Served::Reply(reply) => output.relay.push(reply.to_string()),
            Served::Call(call) => output.events.push(Event::Called(call)),
            Served::Cancelled(id) => output.events.push(Event::Withdrawn { id }),
            Served::Nothing => {}
        }
        output
    }

    fn awaits(&self) -> Option<(u64, Duration)> {
        let step = self.sent.iter().find(|(_, sent)| **sent != Sent::Prompt);
        let step = step.map(|(id, _)| (*id, STEP_LIMIT));
        step.or(self.stopping.map(|id| (id, STOP_LIMIT)))
    }

    fn give_up(&mut self, id: u64) -> Output {
        let mut output = Output::default();
        if self.awaits().is_some_and(|(awaited, _)| awaited == id) {
            self.breaks(Trouble::NoAnswer, &mut output);
        }
        output
    }
}

fn sends(message: String) -> Output {
    Output {
        send: vec![message],
        ..Output::default()
    }
}

fn respond(request: &Value, result: &Value) -> String {
    json!({ "jsonrpc": "2.0", "id": request, "result": result }).to_string()
}

/// Answers whether the agent may act. Without an option it is told that nobody decided.
fn chosen(request: &Value, option: Option<&str>) -> String {
    let outcome = match option {
        Some(option) => json!({ "outcome": "selected", "optionId": option }),
        None => json!({ "outcome": "cancelled" }),
    };
    respond(request, &json!({ "outcome": outcome }))
}

/// What one message took. The output has the thoughts in it already.
fn tokens(usage: &Value) -> Option<Tokens> {
    Some(Tokens {
        input: usage["inputTokens"].as_u64()?,
        cache_written: usage["cachedWriteTokens"].as_u64()?,
        cache_read: usage["cachedReadTokens"].as_u64()?,
        output: usage["outputTokens"].as_u64()?,
    })
}

fn reason(error: &Value) -> String {
    let message = error["message"].as_str().unwrap_or_default();
    match error["data"].as_str() {
        Some(data) => format!("{message}: {data}"),
        None => message.to_owned(),
    }
}

/// Later parts take the place of earlier ones.
fn merge(call: &mut Map<String, Value>, update: &Value) {
    for (key, value) in update.as_object().into_iter().flatten() {
        if !value.is_null() {
            call.insert(key.clone(), value.clone());
        }
    }
}

/// The questions of a form. A field that no question can stand for makes it none.
fn form(schema: &Value) -> (Vec<Field>, Vec<Question>) {
    let Some(properties) = schema["properties"].as_object() else {
        return Default::default();
    };
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut fields = Vec::new();
    let mut questions = Vec::new();
    for (key, property) in properties {
        let main = key.strip_suffix("_other");
        if main.is_some_and(|main| properties.contains_key(main)) {
            continue;
        }
        let multiple = property["type"] == "array";
        if !multiple && property["type"] != "string" {
            return Default::default();
        }
        let source = if multiple {
            &property["items"]
        } else {
            property
        };
        let titled = ["oneOf", "anyOf"]
            .iter()
            .find_map(|key| source[*key].as_array());
        let (values, choices): (Vec<Value>, Vec<Choice>) = match titled {
            Some(options) => options
                .iter()
                .map(|option| {
                    let label = option["title"].as_str().or(option["const"].as_str());
                    let choice = Choice {
                        label: label.unwrap_or_default().to_owned(),
                        detail: text(&option["description"]),
                    };
                    (option["const"].clone(), choice)
                })
                .unzip(),
            None => source["enum"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|value| {
                    let choice = Choice {
                        label: text(value),
                        detail: String::new(),
                    };
                    (value.clone(), choice)
                })
                .unzip(),
        };
        let title = property["title"].as_str().unwrap_or(key);
        questions.push(Question {
            text: title.to_owned(),
            header: String::new(),
            choices,
            multiple,
        });
        let own = format!("{key}_other");
        fields.push(Field {
            key: key.clone(),
            values,
            multiple,
            own: properties.contains_key(&own).then_some(own),
        });
    }
    (fields, questions)
}

fn filled(fields: &[Field], answers: &[Reply]) -> Value {
    let mut content = Map::new();
    for (field, answer) in fields.iter().zip(answers) {
        let taken = answer
            .taken
            .iter()
            .filter_map(|index| field.values.get(*index));
        let mut taken: Vec<Value> = taken.cloned().collect();
        let own = answer.own.trim();
        if !own.is_empty() {
            match &field.own {
                Some(key) => {
                    content.insert(key.clone(), json!(own));
                }
                None => taken.push(json!(own)),
            }
        }
        if field.multiple && !taken.is_empty() {
            content.insert(field.key.clone(), Value::Array(taken));
        } else if let Some(value) = taken.into_iter().next() {
            content.insert(field.key.clone(), value);
        }
    }
    Value::Object(content)
}

#[cfg(test)]
mod tests;
