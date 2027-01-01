// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Claude Code (`claude -p` with stream-json on both sides).
//!
//! - One process lives for a whole conversation; each user message is one line on stdin. A message
//!   sent while it works steers the current turn.
//! - It runs with the user's own settings, so their `CLAUDE.md`, permissions, hooks and MCP servers
//!   apply as in the terminal.
//! - Permission prompts arrive as `can_use_tool` control requests and wait for an answer. So do the
//!   agent's questions, in every mode; the answers go back in the tool's input.
//! - The app's tools are an MCP server in this app ([`crate::mcp`]), whose messages arrive as control
//!   requests too. `remember` asks for permission like any other tool; asking a bot does not, as the
//!   user pointed at it, and neither do those for workers. It waits as long as that takes.
//! - A session that may leave work to workers asks the app before each edit, through a hook of this
//!   connection. An edit whose question gets no answer is not made.
//! - When work that it left in the background ends, it begins a turn by itself ([`background`]).

mod background;
mod count;
mod tool;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use redshift_core::bot::is_plain;
use redshift_core::delegation::{Delegation, REFUSED};
use redshift_core::rewind::Cut;
use redshift_core::workspace::Mode;
use serde_json::{Value, json};

use self::background::Background;
use self::count::Count;
use crate::health::version;
use crate::mcp::{self, Served, Server};
use crate::quota;
use crate::{
    Abilities, Accepts, Agent, Answer, Approval, Ask, BotLaunch, Choice, Command, Connection,
    Context, Denial, Edits, Effort, Event, Guide, Health, Host, Image, Inquiry, Launch, Model,
    NAMING, Offers, Onward, Output, Program, Question, Reply, Role, Scope, Standing, Start,
    Trouble, TurnEnd,
};

/// Comes before the ID.
const NO_CONVERSATION: &str = "No conversation found with session ID: ";

/// `--model` aliases, which always resolve to the latest version, and their names.
const MODELS: [(&str, &str); 4] = [
    ("opus", "Opus"),
    ("fable", "Fable"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
];

/// Commands that do something only in a terminal, and `clear`, which would begin a conversation
/// unknown to the app.
const NOT_OFFERED: &[&str] = &["clear", "color", "doctor", "focus", "reload-plugins"];

/// From this version on, asking who is signed in leaves the sign-in as it is: earlier ones could lose
/// it or leave a lock behind. Before 2.1.41 the words would be a message to the agent.
const OLDEST: [u64; 3] = [2, 1, 325];
const OLDEST_NAME: &str = "2.1.325";

/// The tool that asks the user.
const ASK: &str = "AskUserQuestion";

/// Told to the agent when the user closes its questions or writes a message instead.
const UNANSWERED: &str = "The user did not fill in the answers. If they sent a message, it is \
    their answer. If not, go on with your best judgment and say what you assumed.";

/// Told to the agent when the user denies without a word.
const DENIED: &str =
    "The user denied this. If they said what to do instead, it is in their next message.";

/// The tools that edit files, as a hook matches them.
const EDITORS: &str = "Edit|Write|NotebookEdit";
/// What a session does without that edits nothing itself. Others would edit for it.
const WITHOUT_EDITS: [&str; 5] = ["Edit", "Write", "NotebookEdit", "Agent", "Workflow"];
/// What a worker leaves to the agent it works for. Written in other ways the same commands are not
/// covered.
const LEFT_TO_OTHERS: [&str; 2] = ["Bash(git commit:*)", "Bash(git push:*)"];
/// The hook that asks before an edit.
const EDITS: &str = "edits";
/// Seconds until an edit without an answer is refused.
const EDITS_PATIENCE: u64 = 60;

pub(crate) struct ClaudeCode;

impl Agent for ClaudeCode {
    fn name(&self) -> &'static str {
        "Claude Code"
    }

    fn program(&self) -> Program {
        Program {
            name: "claude",
            folders: &[".claude/local"],
            // This app may have been started from a Claude Code.
            unset: &["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT"],
            set: &[background::TELLS_STATE],
        }
    }

    fn abilities(&self) -> Abilities {
        Abilities {
            starts_over: true,
            steering: true,
            denial: Denial::GoesOn,
            images: true,
            modes: &Mode::ALL,
            accepts: Accepts::Edits,
            instructions: true,
            needs_bot_apart: &[],
            tools: true,
            workers: true,
            tool_patience: None,
        }
    }

    fn models(&self) -> Option<Vec<Model>> {
        let models = MODELS.map(|(id, name)| Model {
            id: id.to_owned(),
            name: name.to_owned(),
        });
        Some(models.to_vec())
    }

    fn health(&self, ask: &mut dyn Ask) -> Health {
        let Some((version, numbers)) = version(ask, &[""]) else {
            return Health {
                version: None,
                standing: Standing::Unclear,
            };
        };
        if numbers < OLDEST {
            return Health {
                version: Some(version),
                standing: Standing::TooOld {
                    needed: OLDEST_NAME,
                },
            };
        }
        let answered = ask.run(&["auth", "status", "--json"], "");
        // The rest of the answer is about the user and goes no further.
        let signed_in = answered.and_then(|answered| {
            let answer: Value = serde_json::from_str(&answered.said).ok()?;
            answer["loggedIn"].as_bool()
        });
        Health {
            version: Some(version),
            standing: match signed_in {
                Some(true) => Standing::Usable,
                Some(false) => Standing::SignedOut,
                None => Standing::Unclear,
            },
        }
    }

    fn offers(&self, ask: &mut dyn Ask) -> Option<Offers> {
        let arguments = listing_arguments();
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        let requests = ["initialize", "get_settings"].map(|subtype| {
            let request = json!({ "subtype": subtype });
            let request =
                json!({ "type": "control_request", "request_id": subtype, "request": request });
            format!("{request}\n")
        });
        let answered = ask
            .run(&arguments, &requests.concat())
            .filter(|answered| answered.success)?;
        efforts(&answered.said)
    }

    fn guide(&self) -> Guide {
        Guide {
            install: "curl -fsSL https://claude.ai/install.sh | bash",
            update: "claude update",
            sign_in: "claude auth login",
            page: "https://code.claude.com/docs/en/setup",
        }
    }

    fn mention(&self, path: &str) -> String {
        if path.contains(char::is_whitespace) {
            format!("@\"{path}\"")
        } else {
            format!("@{path}")
        }
    }

    fn launch(&self, launch: &Launch, _host: &Host) -> Start {
        let claude = Claude::launched(launch);
        Start {
            arguments: arguments(launch, claude.server.as_ref()),
            connection: Box::new(claude),
            relays: false,
            gate: None,
            server: None,
        }
    }

    /// It has no tools, and nothing of the user's or the project's.
    fn naming(&self, _ask: &mut dyn Ask) -> Option<Vec<String>> {
        let arguments = [
            "-p",
            "--model",
            "haiku",
            "--tools",
            "",
            "--safe-mode",
            "--no-session-persistence",
            "--system-prompt",
            NAMING,
        ];
        Some(arguments.map(str::to_owned).to_vec())
    }

    fn listing(&self) -> Option<Start> {
        Some(Start {
            arguments: listing_arguments(),
            connection: Box::new(Claude::default()),
            relays: false,
            gate: None,
            server: None,
        })
    }

    fn trial(&self, cut: &Cut, _host: &Host) -> Option<Start> {
        Some(Start {
            arguments: trial_arguments(cut),
            connection: Box::new(Claude::default()),
            relays: false,
            gate: None,
            server: None,
        })
    }

    fn can_cut(&self, heard: &[Event]) -> Result<Option<String>, Trouble> {
        let mut reason = String::new();
        for event in heard {
            match event {
                Event::Broken(trouble) => return Err(trouble.clone()),
                // It answers only when it has the conversation.
                Event::Commands(_) => return Ok(None),
                Event::TurnEnded {
                    how: TurnEnd::Failed(text),
                    ..
                } => reason.clone_from(text),
                _ => {}
            }
        }
        Err(Trouble::Refused(reason))
    }
}

/// How it names a tool of an MCP server.
fn tool_name(server: &str, tool: &str) -> String {
    format!("mcp__{server}__{tool}")
}

/// `server` has the app's tools.
fn arguments(launch: &Launch, server: Option<&Server>) -> Vec<String> {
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
        "--permission-mode",
        mode_name(launch.mode),
    ]
    .map(str::to_owned)
    .to_vec();
    if launch.mode == Mode::Full {
        args.push("--allow-dangerously-skip-permissions".to_owned());
    }
    if launch.role == Role::Errand {
        args.push("--no-session-persistence".to_owned());
    }
    if let Some(prompt) = launch.instructions(server) {
        args.extend(["--append-system-prompt".to_owned(), prompt]);
    }
    if let Some(Server { name, .. }) = server {
        let servers = json!({ "mcpServers": { name: { "type": "sdk", "name": name } } });
        args.extend(["--mcp-config".to_owned(), servers.to_string()]);
    }
    let rules = |tool: &'static str, folders: fn(&BotLaunch) -> &Vec<PathBuf>| {
        let folders = launch.bot.iter().flat_map(folders);
        folders.filter_map(move |folder| rule(tool, folder))
    };
    let free = server.into_iter().flat_map(|server| {
        let tools = server.free_tools();
        tools.map(|tool| tool_name(&server.name, tool))
    });
    let allowed: Vec<String> = rules("Read", |bot| &bot.reads).chain(free).collect();
    let without: &[&str] = match launch.role {
        Role::Session(Delegation::Always) => &WITHOUT_EDITS,
        Role::Session(_) | Role::Errand => &[],
        Role::Worker => &LEFT_TO_OTHERS,
    };
    let without = without.iter().map(|rule| (*rule).to_owned());
    let denied: Vec<String> = rules("Edit", |bot| &bot.locked).chain(without).collect();
    for (flag, rules) in [("--allowedTools", allowed), ("--disallowedTools", denied)] {
        if !rules.is_empty() {
            args.push(flag.to_owned());
            args.extend(rules);
        }
    }
    if let Some(model) = &launch.model {
        args.extend(["--model".to_owned(), model.clone()]);
    }
    if let Some(effort) = &launch.effort {
        args.extend(["--effort".to_owned(), effort.clone()]);
    }
    if let Some(cut) = launch.cut.as_ref().filter(|_| !launch.resume) {
        args.extend(cut_arguments(cut));
    }
    args.push(
        if launch.resume {
            "--resume"
        } else {
            "--session-id"
        }
        .to_owned(),
    );
    args.extend(launch.conversation.clone());
    args
}

fn cut_arguments(cut: &Cut) -> [String; 5] {
    [
        "--resume",
        &cut.conversation,
        "--fork-session",
        "--resume-session-at",
        &cut.at,
    ]
    .map(str::to_owned)
}

/// Of a process that answers only if it has the conversation. Nothing is asked of a model or saved.
fn trial_arguments(cut: &Cut) -> Vec<String> {
    let mut args = listing_arguments();
    args.extend(cut_arguments(cut));
    args
}

/// A permission rule for all files in `folder`. `None` if its path has characters that mean
/// something in a rule; the agent then asks as for any other file.
fn rule(tool: &str, folder: &Path) -> Option<String> {
    let path = folder.to_str()?;
    let is_plain = path.split('/').all(is_plain);
    // Two slashes begin an absolute path.
    is_plain.then(|| format!("{tool}(/{path}/**)"))
}

/// Of a process that ends with its input. Nothing is asked of a model, and no hook or MCP server
/// runs.
fn listing_arguments() -> Vec<String> {
    [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--settings",
        r#"{"disableAllHooks":true}"#,
    ]
    .map(str::to_owned)
    .to_vec()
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
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a condition of its own"
)]
#[derive(Debug, Default)]
struct Claude {
    /// The conversation that it was started to go on with.
    resumes: Option<String>,
    ready: bool,
    interrupting: bool,
    /// It has said that the turn began.
    began: bool,
    background: Background,
    next_request: u64,
    /// Messages whose text was streamed; the complete message then repeats it.
    streamed: HashSet<String>,
    /// The last message of the turn, as Claude Code names it.
    last: Option<String>,
    /// What it said in the turn when a limit refused a request.
    refusal: Option<Value>,
    /// When the limit that refuses requests now is over. Told only when it changes.
    resets_at: Option<i64>,
    /// What waits for an answer: the input of the call and the rules for the session.
    approvals: HashMap<String, (Value, Vec<Value>)>,
    /// Questions that wait, with the input they came in.
    inquiries: HashMap<String, (Inquiry, Value)>,
    /// The app's tools.
    server: Option<Server>,
    /// The requests that the calls of them came in.
    calls: HashMap<String, String>,
    count: Count,
    /// The model that was last told.
    using: Option<String>,
    /// The request for how full the conversation is that has no answer yet.
    measuring: Option<String>,
    /// It asks before edits.
    asks_to_edit: bool,
    edits: Edits,
}

impl Claude {
    /// For a process with these arguments.
    fn launched(launch: &Launch) -> Self {
        Self {
            resumes: launch.conversation.clone().filter(|_| launch.resume),
            server: Server::of(launch, None),
            asks_to_edit: launch.delegation() == Delegation::Auto,
            ..Self::default()
        }
    }

    /// Whether the result says that there is no such conversation. Only the words tell that from
    /// other failures, so all else has to fit as well, and in doubt it is a failure like any other.
    fn is_unknown(&self, result: &Value) -> bool {
        let Some(id) = self.resumes.as_ref().filter(|_| !self.ready) else {
            return false;
        };
        let words = format!("{NO_CONVERSATION}{id}");
        let mut errors = result["errors"].as_array().into_iter().flatten();
        result["subtype"] == "error_during_execution"
            && result["num_turns"] == 0
            && result["session_id"] == **id
            && errors.any(|error| error.as_str().is_some_and(|text| text.starts_with(&words)))
    }

    /// Which of the app's tools it is.
    fn own_tool(&self, name: &str) -> Option<&'static str> {
        let server = self.server.as_ref()?;
        server
            .tools()
            .find(|tool| tool_name(&server.name, tool) == name)
    }

    fn serve(&mut self, request: &str, message: &Value, output: &mut Output) {
        let Some(server) = &mut self.server else {
            return;
        };
        // Each message here is a request, also one that takes no answer in the server's protocol.
        let reply = match server.serve(message) {
            Served::Reply(reply) => reply,
            Served::Call(call) => {
                self.calls.insert(call.id.clone(), request.to_owned());
                output.events.push(Event::Called(call));
                return;
            }
            Served::Cancelled(id) => {
                self.calls.remove(&id);
                output.events.push(Event::Withdrawn { id });
                mcp::answer(&json!(0), &json!({}))
            }
            Served::Nothing => mcp::answer(&json!(0), &json!({})),
        };
        let reply = respond(request, &json!({ "mcp_response": reply }));
        output.send.push(reply);
    }

    fn request(&mut self, request: &Value) -> String {
        self.next_request += 1;
        json!({
            "type": "control_request",
            "request_id": self.last_request(),
            "request": request,
        })
        .to_string()
    }

    /// The ID of what was requested last.
    fn last_request(&self) -> String {
        format!("redshift-{}", self.next_request)
    }

    fn settle(&mut self, output: &mut Output) {
        if self.background.has_settled() {
            if self.count.is_behind() {
                output.events.push(Event::Spent(None));
            }
            output.events.push(Event::Settled);
        }
    }

    /// A turn ended with `message`, or what had ended was taken in without one.
    fn end_turn(&mut self, message: &Value, output: &mut Output) {
        if self.is_unknown(message) {
            output.events.push(Event::Broken(Trouble::NoConversation));
            return;
        }
        let subagents = self.background.onward() == Onward::Subagents;
        let by_itself = message["origin"]["kind"] == "task-notification";
        let failed = message["is_error"] == true || message["subtype"] != "success";
        if by_itself && !failed && message["num_turns"] == 0 {
            // Another turn takes in what ended.
            self.background.turn_skipped();
            if !self.count.is_asked() {
                let spent = self.count.result(message, subagents);
                output.events.push(Event::Spent(spent));
            }
            return;
        }
        if !std::mem::take(&mut self.began) && by_itself {
            // It failed before the first word.
            output.events.push(Event::TurnStarted);
        }
        self.background.turn_ended(by_itself);
        let refusal = self.refusal.take();
        let interrupted = std::mem::take(&mut self.interrupting);
        self.streamed.clear();
        let how = if interrupted {
            TurnEnd::Interrupted
        } else if failed
            && refusal.is_some()
            && let Some(resets_at) = self.resets_at
        {
            TurnEnd::Limited {
                resets_at,
                text: failure(message),
            }
        } else if failed {
            TurnEnd::Failed(failure(message))
        } else {
            TurnEnd::Done
        };
        // The end of a turn at the limit says the same.
        if !matches!(how, TurnEnd::Limited { .. })
            && let Some(refusal) = refusal
        {
            self.assistant(&refusal, output);
        }
        let last = self.last.take().into();
        let spent = Event::Spent(self.count.result(message, subagents));
        output
            .events
            .extend([spent, Event::TurnEnded { how, last }]);
        self.measure(output);
    }

    /// Asks how full the conversation is. Nothing waits for the answer, and versions that do not know
    /// the request answer with an error. Before the first turn of a process the limit in the answer
    /// may be another one, also in a conversation that goes on (seen with 2.1.358).
    fn measure(&mut self, output: &mut Output) {
        // Without the detail it counts by asking the server.
        let question = json!({ "subtype": "get_context_usage", "detail": "summary" });
        output.send.push(self.request(&question));
        self.measuring = Some(self.last_request());
    }

    fn measured(&mut self, response: &Value, output: &mut Output) {
        let id = response["request_id"].as_str();
        if id.is_none() || id != self.measuring.as_deref() {
            return;
        }
        self.measuring = None;
        output
            .events
            .extend(context(&response["response"]).map(Event::Context));
    }

    fn uses(&mut self, model: &Value, output: &mut Output) {
        // The mark is not of the model but of how much it takes, which is told in tokens.
        if let Some(model) = model.as_str().map(|id| id.trim_end_matches("[1m]"))
            && self.using.as_deref() != Some(model)
        {
            self.using = Some(model.to_owned());
            output.events.push(Event::Using(model.to_owned()));
        }
    }

    fn begin_turn(&mut self, output: &mut Output) {
        self.count.turn_began();
        self.background.turn_began();
        self.began = true;
        output.events.push(Event::TurnStarted);
    }

    fn stream(&mut self, event: &Value, output: &mut Output) {
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                if let Some(id) = event["message"]["id"].as_str() {
                    self.streamed.insert(id.to_owned());
                }
                self.begin_turn(output);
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
                    if let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str())
                        // Those of the app are events of their own.
                        && self.own_tool(name).is_none()
                    {
                        let (kind, detail) = tool::describe(name, &block["input"]);
                        output.events.push(Event::ToolStarted {
                            id: id.to_owned(),
                            name: name.to_owned(),
                            kind,
                            detail,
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
        let server = self.server.as_ref();
        let is_own = server.is_some_and(|server| request["server_name"] == *server.name);
        if is_own && request["subtype"] == "mcp_message" {
            self.serve(id, &request["message"], output);
            return;
        }
        if request["subtype"] == "hook_callback" && request["callback_id"] == EDITS {
            output.send.push(respond(id, &may_edit(self.edits)));
            return;
        }
        if request["subtype"] != "can_use_tool" {
            output.send.push(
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
        if request["tool_name"] == ASK {
            let input = &request["input"];
            let questions = questions(input);
            if questions.is_empty() {
                let response = json!({ "behavior": "deny", "message": "There was no question." });
                output.send.push(respond(id, &response));
                return;
            }
            let inquiry = Inquiry {
                id: id.to_owned(),
                questions,
            };
            self.inquiries
                .insert(id.to_owned(), (inquiry.clone(), input.clone()));
            output.events.push(Event::Asked(inquiry));
            return;
        }
        let name = request["tool_name"].as_str().unwrap_or_default();
        let name = self.own_tool(name).unwrap_or(name);
        let input = &request["input"];
        let rules = session_rules(&request["permission_suggestions"]);
        let (kind, detail) = tool::describe(name, input);
        let approval = Approval {
            id: id.to_owned(),
            tool: name.to_owned(),
            kind,
            detail,
            text: tool::full_text(name, input),
            reason: request["description"]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_owned),
            session_scope: scope(&rules),
        };
        self.approvals.insert(id.to_owned(), (input.clone(), rules));
        output.events.push(Event::ApprovalRequested(approval));
    }
}

/// The answer to the hook.
fn may_edit(edits: Edits) -> Value {
    match edits {
        // Asks for permission as without the hook.
        Edits::Allowed => json!({ "continue": true }),
        Edits::Refused => json!({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": REFUSED,
            },
        }),
    }
}

fn sends(message: String) -> Output {
    Output {
        send: vec![message],
        ..Output::default()
    }
}

impl Connection for Claude {
    fn start(&mut self) -> Output {
        let mut request = json!({ "subtype": "initialize" });
        if let Some(server) = &self.server {
            request["sdkMcpServers"] = json!([server.name]);
        }
        if self.asks_to_edit {
            let hook = json!({
                "matcher": EDITORS,
                "hookCallbackIds": [EDITS],
                "timeout": EDITS_PATIENCE,
            });
            request["hooks"] = json!({ "PreToolUse": [hook] });
        }
        sends(self.request(&request))
    }

    fn prompt(&mut self, material: Option<&str>, text: &str, images: &[Image]) -> Output {
        let content = if images.is_empty() && material.is_none() {
            json!(text)
        } else {
            // Commands and mentions work only in the last block.
            let block = |text: &str| json!({ "type": "text", "text": text });
            let text = (!text.is_empty()).then(|| block(text));
            let images = images.iter().map(|image| {
                json!({
                    "type": "image",
                    "source": { "type": "base64", "media_type": image.kind, "data": image.data },
                })
            });
            material
                .map(block)
                .into_iter()
                .chain(images)
                .chain(text)
                .collect()
        };
        let mut output = Output::default();
        if !self.background.has_turn() && self.background.onward() == Onward::Nothing {
            let question = self.request(&Count::question());
            self.count.asked(self.last_request());
            output.send.push(question);
        }
        self.background.prompted();
        let message = json!({ "type": "user", "message": { "role": "user", "content": content } });
        output.send.push(message.to_string());
        output
    }

    fn set_mode(&mut self, mode: Mode) -> Option<Output> {
        // The wire has no "manual"; it is the default there.
        let name = match mode {
            Mode::Full => return None,
            Mode::Ask => "default",
            Mode::AcceptEdits | Mode::Auto => mode_name(mode),
        };
        let request = json!({ "subtype": "set_permission_mode", "mode": name });
        Some(sends(self.request(&request)))
    }

    fn set_edits(&mut self, edits: Edits) -> Vec<String> {
        self.edits = edits;
        Vec::new()
    }

    fn interrupt(&mut self) -> Output {
        // Without a turn no end comes that this would be about.
        self.interrupting = self.background.has_turn();
        self.background.interrupted();
        let mut output = sends(self.request(&json!({ "subtype": "interrupt" })));
        let approvals = self.approvals.drain().map(|(id, _)| id);
        let inquiries = self.inquiries.drain().map(|(id, _)| id);
        output.send.extend(approvals.chain(inquiries).map(|id| {
            respond(
                &id,
                &json!({ "behavior": "deny", "message": DENIED, "interrupt": true }),
            )
        }));
        self.settle(&mut output);
        output
    }

    fn answer(&mut self, id: &str, answer: &Answer) -> Output {
        let Some((input, rules)) = self.approvals.remove(id) else {
            return Output::default();
        };
        let response = match answer {
            Answer::Allow => json!({ "behavior": "allow", "updatedInput": input }),
            Answer::AllowForSession => json!({
                "behavior": "allow",
                "updatedInput": input,
                "updatedPermissions": rules,
            }),
            Answer::Deny => json!({ "behavior": "deny", "message": DENIED }),
        };
        sends(respond(id, &response))
    }

    fn answer_questions(&mut self, id: &str, answers: Option<&[Reply]>) -> Output {
        let Some((inquiry, mut input)) = self.inquiries.remove(id) else {
            return Output::default();
        };
        let response = match answers {
            Some(answers) => {
                let answers: serde_json::Map<String, Value> = inquiry
                    .questions
                    .into_iter()
                    .zip(answers)
                    .map(|(question, reply)| {
                        let answer = question.answer(reply).unwrap_or_default();
                        (question.text, json!(answer))
                    })
                    .collect();
                input["answers"] = Value::Object(answers);
                json!({ "behavior": "allow", "updatedInput": input })
            }
            None => json!({ "behavior": "deny", "message": UNANSWERED }),
        };
        sends(respond(id, &response))
    }

    fn returned(&mut self, id: &str, result: Result<&str, &str>) -> Output {
        let request = self.calls.remove(id);
        let server = self.server.as_mut();
        let message = server.and_then(|server| server.returned(id, result));
        match request.zip(message) {
            Some((request, message)) => {
                sends(respond(&request, &json!({ "mcp_response": message })))
            }
            None => Output::default(),
        }
    }

    fn handle(&mut self, line: &str) -> Output {
        let mut output = Output::default();
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return output;
        };
        // What a subagent does inside is not part of this conversation; its approvals are.
        let inside = message["parent_tool_use_id"].is_string();
        if !inside
            && matches!(message["type"].as_str(), Some("assistant" | "user"))
            && let Some(id) = message["uuid"].as_str()
        {
            self.last = Some(id.to_owned());
        }
        match message["type"].as_str().unwrap_or_default() {
            "system" if message["subtype"] == "init" => {
                if !std::mem::replace(&mut self.ready, true) {
                    output.events.push(Event::Ready { conversation: None });
                }
                self.uses(&message["model"], &mut output);
                self.background.turn_began();
            }
            // One that is local holds for a side request only.
            "system"
                if message["subtype"] == "model_refusal_fallback"
                    && message["scope"] != "local" =>
            {
                self.uses(&message["fallback_model"], &mut output);
            }
            "system" if message["subtype"] == "compact_boundary" => {
                // An answer that is still to come may be about the time before.
                self.measuring = None;
                output.events.push(Event::Compacted);
            }
            "system" if message["subtype"] == "background_tasks_changed" => {
                self.background.listed(&message["tasks"]);
            }
            "system" if message["subtype"] == "session_state_changed" => {
                self.background.heard_state(&message["state"]);
            }
            "system" if message["subtype"] == "commands_changed" => {
                output.events.extend(commands(&message["commands"]));
            }
            "control_response" => {
                self.count.answered(&message["response"]);
                self.measured(&message["response"], &mut output);
                let response = &message["response"]["response"];
                output.events.extend(commands(&response["commands"]));
            }
            "stream_event" if !inside => self.stream(&message["event"], &mut output),
            "assistant" if !inside => {
                if message["error"] == "rate_limit" {
                    // Whether it is the user's limit is certain at the end of the turn.
                    self.refusal = Some(message["message"].clone());
                } else if message["api_error"] != "no_credential" {
                    // That one names a command of its own, which there is not here.
                    self.assistant(&message["message"], &mut output);
                }
                if message["error"] == "authentication_failed" {
                    output.events.push(Event::Broken(Trouble::SignedOut));
                }
            }
            "user" if !inside => {
                for block in blocks(&message["message"]) {
                    if block["type"] == "tool_result"
                        && let Some(id) = block["tool_use_id"].as_str()
                    {
                        output.events.push(Event::ToolFinished {
                            id: id.to_owned(),
                            failed: block["is_error"] == true,
                            detail: tool::outcome(&block["content"], &message["tool_use_result"]),
                        });
                    }
                }
            }
            "control_request" => self.control(&message, &mut output),
            "control_cancel_request" => {
                if let Some(id) = message["request_id"].as_str()
                    && (self.approvals.remove(id).is_some() || self.inquiries.remove(id).is_some())
                {
                    output.events.push(Event::Withdrawn { id: id.to_owned() });
                }
            }
            "rate_limit_event" => {
                let info = &message["rate_limit_info"];
                self.resets_at = quota::claude_reset(info);
                output.events.extend(quota::claude(info).map(Event::Usage));
            }
            "result" => self.end_turn(&message, &mut output),
            _ => {}
        }
        self.settle(&mut output);
        output
    }

    fn onward(&self) -> Onward {
        self.background.onward()
    }

    fn leaves_work(&self) -> bool {
        self.background.runs_any()
    }

    fn awaits(&self) -> Option<(u64, Duration)> {
        self.background.awaits()
    }

    fn give_up(&mut self, awaited: u64) -> Output {
        self.background.give_up(awaited);
        let mut output = Output::default();
        self.settle(&mut output);
        output
    }
}

/// How much each of [`MODELS`] can think, and the model that is used if none is chosen, with the
/// names of the versions. The entry `default` in the list is not that one: the user's own settings
/// may name another. The rest of the answers is about the user and goes no further.
fn efforts(said: &str) -> Option<Offers> {
    let answers: Vec<Value> = said
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| message["type"] == "control_response")
        .map(|mut message| message["response"]["response"].take())
        .collect();
    let listed = answers
        .iter()
        .find_map(|answer| answer["models"].as_array())?;
    let used = answers
        .iter()
        .find_map(|answer| answer["applied"]["model"].as_str());
    let of = |model: &Value| -> Vec<Effort> {
        let levels = model["supportedEffortLevels"].as_array();
        let levels = levels.into_iter().flatten().filter_map(Value::as_str);
        let effort = |level: &str| Effort {
            id: level.to_owned(),
            name: level.to_owned(),
        };
        levels.map(effort).collect()
    };
    // The entry `default` is one of the others, by another name.
    let versions = listed.iter().filter(|model| model["value"] != "default");
    let versions = versions.filter_map(|model| {
        Some(Model {
            id: model["resolvedModel"].as_str()?.to_owned(),
            name: model["displayName"].as_str()?.to_owned(),
        })
    });
    let mut offers = Offers {
        names: versions.collect(),
        ..Offers::default()
    };
    for (id, _) in MODELS {
        if let Some(model) = listed.iter().find(|model| model["value"] == id) {
            offers.set_efforts(Some(id), of(model));
        }
    }
    let used = used.and_then(|used| {
        let named = |key: &str| listed.iter().find(|model| model[key] == used);
        named("value").or_else(|| named("resolvedModel"))
    });
    // Nothing is offered for one that is not in the list.
    offers.set_efforts(None, used.map_or_else(Vec::new, of));
    Some(offers)
}

/// From the answer to `get_context_usage`. The limit is the one that Claude Code works with, which
/// can be less than the model's and change on the way.
fn context(told: &Value) -> Option<Context> {
    let context = Context::of(told["totalTokens"].as_u64(), told["maxTokens"].as_u64())?;
    let by_itself = told["isAutoCompactEnabled"] == true;
    Some(Context {
        compacts_at: told["autoCompactThreshold"].as_u64().filter(|_| by_itself),
        ..context
    })
}

fn commands(list: &Value) -> Option<Event> {
    let commands = list
        .as_array()?
        .iter()
        .filter_map(|command| {
            Some(Command {
                name: command["name"].as_str()?.to_owned(),
                description: command["description"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            })
        })
        .filter(|command| !NOT_OFFERED.contains(&command.name.as_str()))
        .collect();
    Some(Event::Commands(commands))
}

fn questions(input: &Value) -> Vec<Question> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let all = input["questions"].as_array().into_iter().flatten();
    all.filter(|question| question["question"].is_string())
        .map(|question| Question {
            text: text(&question["question"]),
            header: text(&question["header"]),
            choices: question["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|choice| choice["label"].is_string())
                .map(|choice| Choice {
                    label: text(&choice["label"]),
                    detail: text(&choice["description"]),
                })
                .collect(),
            multiple: question["multiSelect"] == true,
        })
        .collect()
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

/// The rules as Claude Code writes them, to show before allowing.
fn scope(rules: &[Value]) -> Vec<Scope> {
    let mut scope = Vec::new();
    for update in rules {
        match update["type"].as_str() {
            Some("addRules") => {
                for rule in update["rules"].as_array().into_iter().flatten() {
                    let tool = rule["toolName"].as_str().unwrap_or_default();
                    scope.push(match rule["ruleContent"].as_str() {
                        Some(content) => format!("{tool}({content})"),
                        None => tool.to_owned(),
                    });
                }
            }
            Some("addDirectories") => scope.extend(
                update["directories"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned),
            ),
            Some("setMode") => {
                scope.extend(update["mode"].as_str().map(str::to_owned));
            }
            _ => {}
        }
    }
    scope.into_iter().map(Scope::Rule).collect()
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
    use std::io::Write as _;
    use std::{process, slice};

    use super::*;
    use crate::Answered;
    use crate::Last;
    use crate::health::tests::{answering, program};
    use redshift_core::timeline::ToolKind;

    use crate::BotLaunch;

    fn launch() -> Launch {
        Launch {
            conversation: Some("abc".into()),
            resume: false,
            cut: None,
            mode: Mode::Ask,
            model: None,
            effort: None,
            bot: None,
            role: Role::Session(Delegation::Off),
        }
    }

    fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        let index = args.iter().position(|arg| arg == flag)?;
        args.get(index + 1).map(String::as_str)
    }

    fn ended(how: TurnEnd) -> Event {
        Event::TurnEnded {
            how,
            last: Last::Unknown,
        }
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

    fn reply(output: &Output) -> Value {
        response(&output.send[0])
    }

    fn response(line: &str) -> Value {
        serde_json::from_str::<Value>(line).unwrap()["response"]["response"].clone()
    }

    #[test]
    fn an_effort_is_only_passed_if_there_is_one() {
        assert!(!arguments(&launch(), None).contains(&"--effort".to_owned()));
        let launch = Launch {
            effort: Some("xhigh".into()),
            ..launch()
        };
        assert_eq!(after(&arguments(&launch, None), "--effort"), Some("xhigh"));
    }

    #[test]
    fn efforts_are_told_for_each_model() {
        let all = ["low", "medium", "high", "xhigh", "max"];
        let model = |value: &str, resolved: &str, levels: &[&str]| {
            let name = format!("Name of {value}");
            let mut model =
                json!({ "value": value, "resolvedModel": resolved, "displayName": name });
            if !levels.is_empty() {
                model["supportedEffortLevels"] = json!(levels);
            }
            model
        };
        let models = json!([
            model("default", "claude-opus-5-6", &all),
            model("opus", "claude-opus-5-6", &all),
            model("haiku", "claude-haiku-4-5", &[]),
            model("claude-opus-4-6", "claude-opus-4-6", &["low", "high"]),
        ]);
        let answer = |response: Value| {
            let line = json!({ "type": "control_response", "response": { "response": response } });
            format!("{line}\n")
        };
        let asked = |used: Value| {
            let said = [answer(json!({ "models": models })), answer(used)].concat();
            let offers = ClaudeCode.offers(&mut answering(|arguments, input| {
                assert!(arguments.contains(&"--no-session-persistence"));
                assert_eq!(input.lines().count(), 2);
                Some(Answered {
                    success: true,
                    said: said.clone(),
                    ..Answered::default()
                })
            }));
            offers.unwrap()
        };
        let ids = |offers: &Offers, model: Option<&str>| -> Vec<String> {
            let efforts = offers.efforts_of(model).iter();
            efforts.map(|effort| effort.id.clone()).collect()
        };
        let using = |model: &str| asked(json!({ "applied": { "model": model } }));

        let offers = using("claude-opus-5-6");
        assert_eq!(ids(&offers, Some("opus")), all);
        assert_eq!(ids(&offers, None), all);
        assert_eq!(offers.name_of("claude-opus-5-6"), "Name of opus");
        assert_eq!(offers.name_of("claude-haiku-4-5"), "Name of haiku");
        assert!(offers.lacks_effort(Some("haiku"), "low"), "it has none");
        assert!(!offers.lacks_effort(Some("sonnet"), "low"), "not told");
        let offers = using("claude-opus-4-6");
        assert_eq!(ids(&offers, None), ["low", "high"], "the user's own model");
        for unknown in [using("other"), asked(json!({}))] {
            assert_eq!(ids(&unknown, None), [""; 0]);
        }
        assert_eq!(efforts(&answer(json!({ "commands": [] }))), None);
        assert_eq!(efforts("not JSON"), None);
    }

    #[test]
    #[ignore = "asks the installed Claude Code"]
    fn the_installed_one_tells_the_efforts_of_all_models() {
        let offers = ClaudeCode.offers(&mut answering(|arguments, input| {
            let mut child = process::Command::new("claude")
                .args(arguments)
                .env_remove("CLAUDECODE")
                .current_dir(std::env::temp_dir())
                .stdin(process::Stdio::piped())
                .stdout(process::Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            stdin.write_all(input.as_bytes()).unwrap();
            drop(stdin);
            let output = child.wait_with_output().unwrap();
            Some(Answered {
                success: output.status.success(),
                said: String::from_utf8(output.stdout).unwrap(),
                ..Answered::default()
            })
        }));
        let offers = offers.unwrap();
        for (id, _) in MODELS {
            assert!(!offers.lacks_effort(Some(id), "low"), "{id}");
            assert!(!offers.efforts_of(Some(id)).is_empty(), "{id}");
        }
    }

    #[test]
    fn a_session_that_always_delegates_has_no_tools_for_edits() {
        let args = |role| {
            let launch = Launch { role, ..launch() };
            arguments(&launch, Server::of(&launch, None).as_ref())
        };
        let has = |args: &[String], text: &str| args.iter().any(|arg| arg.contains(text));
        let auto = args(Role::Session(Delegation::Auto));
        assert!(has(&auto, "__start_worker") && has(&auto, "# Workers"));
        assert!(!has(&auto, "--disallowedTools"));
        let always = args(Role::Session(Delegation::Always));
        assert_eq!(after(&always, "--disallowedTools"), Some("Edit"));
        let worker = args(Role::Worker);
        assert_eq!(
            after(&worker, "--disallowedTools"),
            Some("Bash(git commit:*)")
        );
        assert!(!has(&worker, "worker") && !has(&worker, "--no-session-persistence"));
        assert!(has(&args(Role::Errand), "--no-session-persistence"));
    }

    #[test]
    fn edits_are_refused_while_a_worker_makes_them() {
        let mut claude = Claude::launched(&Launch {
            role: Role::Session(Delegation::Auto),
            ..launch()
        });
        assert!(claude.start().send[0].contains(EDITORS));
        let asks = json!({
            "type": "control_request",
            "request_id": "h",
            "request": { "subtype": "hook_callback", "callback_id": EDITS, "input": {} },
        })
        .to_string();
        assert_eq!(reply(&claude.handle(&asks)), json!({ "continue": true }));
        claude.set_edits(Edits::Refused);
        let refusal = reply(&claude.handle(&asks));
        let refusal = &refusal["hookSpecificOutput"];
        assert_eq!(refusal["permissionDecision"], "deny");
        assert_eq!(refusal["permissionDecisionReason"], REFUSED);
        claude.set_edits(Edits::Allowed);
        assert_eq!(reply(&claude.handle(&asks)), json!({ "continue": true }));
        assert!(!Claude::launched(&launch()).start().send[0].contains("hooks"));
    }

    #[test]
    fn arguments_follow_the_session() {
        let args = arguments(&launch(), None);
        assert_eq!(after(&args, "--session-id"), Some("abc"));
        assert_eq!(after(&args, "--permission-mode"), Some("manual"));
        assert_eq!(after(&args, "--permission-prompt-tool"), Some("stdio"));
        assert!(
            !args.iter().any(|a| a.contains("dangerously")),
            "asking is never skipped unless chosen"
        );
        let args = arguments(
            &Launch {
                resume: true,
                mode: Mode::Full,
                model: Some("haiku".into()),
                bot: Some(bot("Review", "Notes")),
                ..launch()
            },
            None,
        );
        assert_eq!(after(&args, "--resume"), Some("abc"));
        assert_eq!(after(&args, "--permission-mode"), Some("bypassPermissions"));
        assert_eq!(after(&args, "--model"), Some("haiku"));
        assert_eq!(
            after(&args, "--append-system-prompt"),
            Some("Review\n\nNotes")
        );
        assert_eq!(after(&args, "--allowedTools"), Some("Read(//own dir/**)"));
        assert_eq!(
            after(&args, "--disallowedTools"),
            Some("Edit(//own dir/**)")
        );
        assert!(!args.iter().any(|arg| arg.contains("Bash")), "{args:?}");
        let is_kept = |args: &[String]| !args.iter().any(|a| a == "--no-session-persistence");
        assert!(is_kept(&args));
        let errand = Launch {
            role: Role::Errand,
            ..launch()
        };
        assert!(!is_kept(&arguments(&errand, None)));
    }

    fn limit_lines(info: &Value, error: &str) -> [String; 3] {
        let refused = "You've hit your session limit";
        [
            json!({ "type": "rate_limit_event", "rate_limit_info": info }).to_string(),
            json!({ "type": "assistant", "error": error, "uuid": "u",
                "message": { "id": "m", "content": [{ "type": "text", "text": refused }] } })
            .to_string(),
            json!({ "type": "result", "subtype": "success", "is_error": true, "result": refused })
                .to_string(),
        ]
    }

    #[test]
    fn a_turn_at_the_limit_tells_when_it_is_over() {
        let hear = |claude: &mut Claude, lines: &[String]| -> Vec<Event> {
            lines
                .iter()
                .flat_map(|line| claude.handle(line).events)
                .filter(|event| !matches!(event, Event::Spent(_)))
                .collect()
        };
        let text = "You've hit your session limit".to_owned();
        let rejected =
            json!({ "status": "rejected", "resetsAt": 100, "rateLimitType": "five_hour" });
        let mut claude = Claude::default();
        let limited = Event::TurnEnded {
            how: TurnEnd::Limited {
                resets_at: 100,
                text: text.clone(),
            },
            last: Last::At("u".into()),
        };
        let lines = limit_lines(&rejected, "rate_limit");
        assert_eq!(hear(&mut claude, &lines), std::slice::from_ref(&limited));
        assert_eq!(
            hear(&mut claude, &lines[1..]),
            [limited],
            "it is told only once when the limit is over"
        );
        let failed = [
            Event::Text(text.clone()),
            Event::TextEnd,
            Event::TurnEnded {
                how: TurnEnd::Failed(text),
                last: Last::At("u".into()),
            },
        ];
        for (info, error) in [
            (
                json!({ "status": "allowed", "resetsAt": 100 }),
                "rate_limit",
            ),
            (json!({ "status": "rejected" }), "rate_limit"),
            (rejected, "billing_error"),
        ] {
            let lines = limit_lines(&info, error);
            assert_eq!(hear(&mut Claude::default(), &lines), failed, "{lines:?}");
        }
    }

    #[test]
    fn a_conversation_begins_as_a_copy_only_once() {
        let cut = Cut {
            conversation: "old".into(),
            at: "m1".into(),
        };
        let new = Launch {
            cut: Some(cut.clone()),
            ..launch()
        };
        let args = arguments(&new, None);
        assert_eq!(after(&args, "--resume"), Some("old"));
        assert_eq!(after(&args, "--resume-session-at"), Some("m1"));
        assert_eq!(after(&args, "--session-id"), Some("abc"));
        assert!(args.iter().any(|arg| arg == "--fork-session"));
        let resumed = Launch {
            resume: true,
            ..launch()
        };
        assert!(resumed.is_served_by(&new), "the agent has it now");
        assert!(!arguments(&resumed, None).contains(&"--fork-session".to_owned()));
        let args = trial_arguments(&cut);
        assert_eq!(after(&args, "--resume"), Some("old"));
        assert!(args.iter().any(|arg| arg == "--no-session-persistence"));
    }

    fn no_conversation(id: &str) -> Value {
        json!({
            "type": "result",
            "subtype": "error_during_execution",
            "is_error": true,
            "num_turns": 0,
            "session_id": id,
            "errors": [format!("No conversation found with session ID: {id}")],
        })
    }

    #[test]
    fn a_conversation_without_a_record_is_told_from_other_failures() {
        let resumed = Launch {
            resume: true,
            ..launch()
        };
        let heard = |launch: &Launch, lines: &[Value]| {
            let mut claude = Claude::launched(launch);
            let events = lines
                .iter()
                .map(|line| claude.handle(&line.to_string()).events);
            events.flatten().collect::<Vec<_>>()
        };
        let gone = no_conversation("abc");
        assert_eq!(
            heard(&resumed, slice::from_ref(&gone)),
            [Event::Broken(Trouble::NoConversation)]
        );

        let init = json!({ "type": "system", "subtype": "init" });
        let with = |key: &str, value: Value| {
            let mut other = gone.clone();
            other[key] = value;
            vec![other]
        };
        for (launch, lines) in [
            (&launch(), vec![gone.clone()]),
            (&resumed, vec![init, gone.clone()]),
            (&resumed, vec![no_conversation("another")]),
            (&resumed, with("num_turns", json!(1))),
            (&resumed, with("subtype", json!("error_max_turns"))),
            (&resumed, with("errors", json!(["No network"]))),
            (&resumed, with("errors", Value::Null)),
        ] {
            let heard = heard(launch, &lines);
            let last = heard.last();
            let failed = |event: &Event| {
                matches!(
                    event,
                    Event::TurnEnded {
                        how: TurnEnd::Failed(_),
                        ..
                    }
                )
            };
            assert!(last.is_some_and(failed), "{lines:?}: {heard:?}");
        }
    }

    /// Uses no model and leaves no conversation.
    #[test]
    #[ignore = "asks the installed Claude Code"]
    fn the_installed_one_words_a_missing_conversation_as_expected() {
        let launch = Launch {
            conversation: Some(redshift_core::id::new_id()),
            resume: true,
            ..launch()
        };
        let mut claude = Claude::launched(&launch);
        let folder = std::env::temp_dir();
        let program = ClaudeCode.program();
        let mut process = process::Command::new(program.name);
        for name in program.unset {
            process.env_remove(name);
        }
        let mut process = process
            .envs(program.set.iter().copied())
            .args(arguments(&launch, claude.server.as_ref()))
            .current_dir(folder)
            .stdin(process::Stdio::piped())
            .stdout(process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = process.stdin.take().unwrap();
        for line in claude
            .start()
            .send
            .iter()
            .chain(&claude.prompt(None, "Say OK", &[]).send)
        {
            writeln!(input, "{line}").unwrap();
        }
        drop(input);
        let output = process.wait_with_output().unwrap();
        let output = String::from_utf8(output.stdout).unwrap();
        let events: Vec<Event> = output
            .lines()
            .flat_map(|line| claude.handle(line).events)
            .collect();
        assert!(
            events.contains(&Event::Broken(Trouble::NoConversation)),
            "{output}"
        );
    }

    #[test]
    fn a_trial_answers_only_if_it_has_the_conversation() {
        let failed = ended(TurnEnd::Failed("no such message".into()));
        let can_cut = |heard: &[Event]| ClaudeCode.can_cut(heard);
        assert_eq!(can_cut(&[Event::Commands(Vec::new())]), Ok(None));
        let refused = |reason: &str| Err(Trouble::Refused(reason.into()));
        assert_eq!(can_cut(&[failed]), refused("no such message"));
        assert_eq!(can_cut(&[]), refused(""));
    }

    #[test]
    fn a_trial_that_is_cut_off_is_no_consent() {
        let answer = r#"{"type":"control_response","response":{"response":{"commands":[]}}}"#;
        let begun = r#"{"type":"system","subtype":"init","session_id":"s","model":"m"}"#;
        let tried = |lines: &[&str]| {
            let mut claude = Claude::default();
            claude.start();
            let events = lines.iter().flat_map(|line| claude.handle(line).events);
            ClaudeCode.can_cut(&events.collect::<Vec<_>>())
        };
        for length in 0..answer.len() {
            let heard = tried(&[begun, &answer[..length]]);
            assert!(heard.is_err(), "{length}: {heard:?}");
        }
        assert_eq!(tried(&[begun, answer]), Ok(None));
    }

    #[test]
    fn the_last_message_is_known_by_its_id() {
        let mut claude = Claude::default();
        let mut hear = |kind: &str, id: &str, inside: Option<&str>| {
            let line = json!({
                "type": kind, "uuid": id, "parent_tool_use_id": inside,
                "message": { "id": "m", "content": [] },
            });
            claude.handle(&line.to_string()).events
        };
        hear("assistant", "a", None);
        hear("user", "b", None);
        hear("assistant", "c", Some("tool"));
        let mut last = || match hear("result", "d", None).pop() {
            Some(Event::TurnEnded { last, .. }) => last,
            other => panic!("the end of a turn: {other:?}"),
        };
        assert_eq!(last(), Last::At("b".into()));
        assert_eq!(last(), Last::Unknown, "a turn without a message");
    }

    fn bot(instructions: &str, memory: &str) -> BotLaunch {
        BotLaunch {
            instructions: instructions.into(),
            memory: memory.into(),
            reads: vec!["/own dir".into(), "/a),Bash,Read(b".into()],
            locked: vec!["/own dir".into()],
        }
    }

    #[test]
    fn a_bot_remembers_through_the_app() {
        let launch = Launch {
            bot: Some(bot("", "- a")),
            ..launch()
        };
        let mut claude = Claude::launched(&launch);
        let name = claude.server.as_ref().unwrap().name.clone();
        let request = |id: u32, server: &str, method: &str, params: &Value| {
            let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            let request = json!({
                "subtype": "mcp_message", "server_name": server, "message": message,
            });
            let id = format!("r{id}");
            json!({ "type": "control_request", "request_id": id, "request": request }).to_string()
        };
        let args = arguments(&launch, claude.server.as_ref());
        assert!(after(&args, "--mcp-config").unwrap().contains(&name));
        let start = claude.start();
        assert!(start.send[0].contains(&format!(r#""sdkMcpServers":["{name}"]"#)));
        let list = claude.handle(&request(1, &name, "tools/list", &json!({})));
        let tools = &reply(&list)["mcp_response"]["result"]["tools"];
        assert_eq!(tools[0]["name"], "remember");
        let odd = json!({ "name": "other" });
        let odd = claude.handle(&request(2, &name, "tools/call", &odd));
        assert!(reply(&odd)["mcp_response"]["error"].is_object());

        let call = json!({ "name": "remember", "arguments": { "note": "a" } });
        let output = claude.handle(&request(3, &name, "tools/call", &call));
        let memo = mcp::Memo {
            note: "a".into(),
            topic: None,
            details: None,
        };
        let expected = mcp::Call {
            id: "tool-3".into(),
            wanted: mcp::Wanted::Remember(memo),
        };
        assert_eq!(output.events, [Event::Called(expected)]);
        assert_eq!(output.send, Vec::<String>::new(), "not before it is done");
        let line = claude.returned("tool-3", Err("full"));
        let message = &reply(&line)["mcp_response"];
        assert_eq!(
            (&message["id"], &message["result"]["isError"]),
            (&json!(3), &json!(true))
        );
        assert_eq!(claude.returned("tool-3", Ok("again")), Output::default());

        claude.handle(&request(4, &name, "tools/call", &call));
        let gone = json!({ "requestId": 4 });
        let output = claude.handle(&request(5, &name, "notifications/cancelled", &gone));
        let withdrawn = Event::Withdrawn {
            id: "tool-4".into(),
        };
        assert_eq!(output.events, [withdrawn]);
        assert_eq!(output.send.len(), 1, "each message here takes an answer");
        assert_eq!(claude.returned("tool-4", Ok("late")), Output::default());

        let theirs = claude.handle(&request(6, "redshift", "tools/call", &call));
        assert_eq!(
            theirs.events,
            [],
            "a server of the same name in the settings"
        );
        let mut other = Claude::default();
        assert!(!other.start().send[0].contains("sdkMcpServers"));
    }

    #[test]
    fn only_the_apps_own_tool_is_shown_in_another_way() {
        let launch = Launch {
            bot: Some(bot("", "- a")),
            ..launch()
        };
        let mut claude = Claude::launched(&launch);
        let own = tool_name(&claude.server.as_ref().unwrap().name, "remember");
        let mut rows = |name: &str| {
            let call = json!({ "type": "tool_use", "id": "t", "name": name, "input": {} });
            let message = json!({ "id": "m", "content": [call] });
            let line = json!({ "type": "assistant", "message": message }).to_string();
            claude.handle(&line).events.len()
        };
        assert_eq!(rows(&own), 0);
        assert_eq!(rows("mcp__redshift__remember"), 1);
        assert_eq!(rows("mcp__redshift_0123456789ab__remember"), 1);
    }

    #[test]
    fn streamed_text_is_not_repeated_by_the_whole_message() {
        let mut claude = Claude::default();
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
        assert_eq!(Claude::default().handle(line).events, []);
    }

    #[test]
    fn images_come_before_the_text() {
        let content = |text: &str, images: &[Image]| {
            let output = Claude::default().prompt(None, text, images);
            serde_json::from_str::<Value>(&output.send[1]).unwrap()["message"]["content"].clone()
        };
        assert_eq!(content("hi", &[]), "hi");
        let image = Image {
            kind: "image/png",
            data: "AA==".into(),
        };
        let both = content("hi", std::slice::from_ref(&image));
        assert_eq!(both[0]["source"]["media_type"], "image/png");
        assert_eq!(both[1]["text"], "hi");
        let alone = content("", &[image]);
        assert_eq!(alone.as_array().unwrap().len(), 1, "no empty text");
        let output = Claude::default().prompt(Some("> @a"), "/hi", &[]);
        let sent: Value = serde_json::from_str(&output.send[1]).unwrap();
        let text = |text: &str| json!({ "type": "text", "text": text });
        assert_eq!(
            sent["message"]["content"],
            json!([text("> @a"), text("/hi")])
        );
    }

    #[test]
    fn commands_are_announced_and_change() {
        let line = r#"{"type":"control_response","response":{"response":{"commands":[
            {"name":"init","description":"Begin"},{"name":"clear"},{"description":"?"}]}}}"#;
        let expected = Command {
            name: "init".into(),
            description: "Begin".into(),
        };
        assert_eq!(
            Claude::default().handle(line).events,
            [Event::Commands(vec![expected])]
        );
        let line = r#"{"type":"system","subtype":"commands_changed","commands":[]}"#;
        assert_eq!(
            Claude::default().handle(line).events,
            [Event::Commands(Vec::new())]
        );
        let other = r#"{"type":"control_response","response":{"response":{}}}"#;
        assert_eq!(Claude::default().handle(other).events, []);
    }

    #[test]
    fn an_approval_is_answered_once() {
        let mut claude = Claude::default();
        let output = claude.handle(&approval_line());
        let [Event::ApprovalRequested(approval)] = output.events.as_slice() else {
            panic!("one request: {output:?}");
        };
        assert_eq!(
            approval.session_scope,
            [Scope::Rule("Bash(touch a)".into())],
            "no mode change"
        );
        assert_eq!(
            (approval.kind, &*approval.detail),
            (ToolKind::Command, "touch a")
        );
        let response = reply(&claude.answer("r", &Answer::AllowForSession));
        assert_eq!(response["behavior"], "allow");
        assert_eq!(response["updatedInput"]["command"], "touch a");
        assert_eq!(response["updatedPermissions"][0]["destination"], "session");
        assert_eq!(claude.answer("r", &Answer::Allow), Output::default());
    }

    #[test]
    fn a_denial_is_answered() {
        let mut claude = Claude::default();
        claude.handle(&approval_line());
        let line = claude.answer("r", &Answer::Deny);
        assert_eq!(reply(&line)["behavior"], "deny");
        assert_eq!(reply(&line)["message"], DENIED);
    }

    #[test]
    fn a_withdrawn_approval_cannot_be_answered() {
        let mut claude = Claude::default();
        claude.handle(&approval_line());
        let output = claude.handle(r#"{"type":"control_cancel_request","request_id":"r"}"#);
        assert_eq!(output.events, [Event::Withdrawn { id: "r".into() }]);
        assert_eq!(claude.answer("r", &Answer::Allow), Output::default());
    }

    #[test]
    fn stopping_denies_what_waits_and_is_no_failure() {
        let mut claude = Claude::default();
        claude.prompt(None, "a", &[]);
        claude.handle(&approval_line());
        let lines = claude.interrupt().send;
        assert_eq!(lines.len(), 2, "the interrupt and the denial");
        assert_eq!(response(&lines[1])["behavior"], "deny");
        let result =
            json!({ "type": "result", "subtype": "error_during_execution", "is_error": true });
        let result = slice::from_ref(&result);
        assert_eq!(hear(&mut claude, result), [ended(TurnEnd::Interrupted)]);
        assert_eq!(
            hear(&mut claude, result),
            [ended(TurnEnd::Failed("error_during_execution".into()))],
            "the next failure is one"
        );
    }

    fn hear_all(claude: &mut Claude, lines: &[Value]) -> Vec<Event> {
        let events = lines
            .iter()
            .map(|line| claude.handle(&line.to_string()).events);
        events.flatten().collect()
    }

    /// Without what was spent.
    fn hear(claude: &mut Claude, lines: &[Value]) -> Vec<Event> {
        let mut events = hear_all(claude, lines);
        events.retain(|event| !matches!(event, Event::Spent(_)));
        events
    }

    /// What was spent with these.
    fn spent(claude: &mut Claude, lines: &[Value]) -> Vec<Option<u64>> {
        let events = hear_all(claude, lines).into_iter();
        let spent = events.filter_map(|event| match event {
            Event::Spent(spent) => Some(spent.map(|spent| spent.output)),
            _ => None,
        });
        spent.collect()
    }

    fn used(output: u64) -> Value {
        json!({ "m": {
            "inputTokens": 0,
            "cacheCreationInputTokens": 0,
            "cacheReadInputTokens": 0,
            "outputTokens": output,
        } })
    }

    /// The answer to what was asked with a message.
    fn count(prompted: &Output, output: u64) -> Value {
        let [asked, _] = prompted.send.as_slice() else {
            panic!("the count is asked for before the message: {prompted:?}");
        };
        let asked: Value = serde_json::from_str(asked).unwrap();
        assert_eq!(asked["request"]["subtype"], "get_usage");
        json!({
            "type": "control_response",
            "response": {
                "subtype": "success",
                "request_id": asked["request_id"],
                "response": { "session": { "model_usage": used(output) } },
            },
        })
    }

    fn result_at(origin: Option<&str>, turns: u32, output: u64) -> Value {
        let mut result = result(origin, turns);
        result["modelUsage"] = used(output);
        result
    }

    #[test]
    fn what_subagents_take_counts_for_the_request() {
        let mut claude = Claude::default();
        let prompted = claude.prompt(None, "a", &[]);
        let lines = [count(&prompted, 100)];
        hear(&mut claude, &lines);
        hear(&mut claude, &began());
        let agent = listed(&[("local_agent", "x")]);
        assert_eq!(
            spent(&mut claude, &[agent, result_at(None, 1, 110)]),
            [Some(10)]
        );
        assert_eq!(
            claude.prompt(None, "b", &[]).send.len(),
            1,
            "it is still the same request"
        );
        hear(&mut claude, &began());
        let later = [listed(&[]), result_at(OF_TASK, 1, 150)];
        assert_eq!(spent(&mut claude, &later), [Some(40)]);
    }

    #[test]
    fn what_came_after_a_request_does_not_count_for_the_next() {
        let mut claude = asked();
        let works = listed(&[("local_agent", "x")]);
        hear(&mut claude, &[works, result_at(None, 1, 10)]);
        claude.interrupt();
        hear(&mut claude, &[listed(&[])]);
        let prompted = claude.prompt(None, "b", &[]);
        let lines = [result_at(OF_TASK, 0, 60), count(&prompted, 60)];
        assert_eq!(spent(&mut claude, &lines), []);
        hear(&mut claude, &began());
        assert_eq!(spent(&mut claude, &[result_at(None, 1, 65)]), [Some(5)]);
    }

    #[test]
    fn subagents_that_end_without_a_count_leave_a_gap() {
        let mut claude = asked();
        let works = || listed(&[("local_agent", "x")]);
        hear(&mut claude, &[state("running"), works(), result(None, 1)]);
        let ends = [listed(&[]), state("idle")];
        assert_eq!(spent(&mut claude, &ends), [None]);

        let prompted = claude.prompt(None, "b", &[]);
        let lines = [count(&prompted, 5), works(), result_at(None, 1, 6)];
        assert_eq!(spent(&mut claude, &lines), [Some(1)]);
        let ends = [listed(&[]), result_at(OF_TASK, 0, 9), state("idle")];
        assert_eq!(spent(&mut claude, &ends), [Some(3)], "it was told");
    }

    #[test]
    fn a_command_in_the_background_is_told_but_not_waited_for() {
        let mut claude = asked();
        hear(
            &mut claude,
            &[listed(&[("local_bash", "x")]), result(None, 1)],
        );
        assert!(claude.leaves_work());
        assert_eq!(claude.onward(), Onward::Nothing);
        hear(&mut claude, &[listed(&[])]);
        assert!(!claude.leaves_work());
    }

    fn listed(tasks: &[(&str, &str)]) -> Value {
        let tasks = tasks
            .iter()
            .map(|(kind, id)| json!({ "task_type": kind, "task_id": id }));
        json!({
            "type": "system",
            "subtype": "background_tasks_changed",
            "tasks": tasks.collect::<Vec<_>>(),
        })
    }

    fn state(state: &str) -> Value {
        json!({ "type": "system", "subtype": "session_state_changed", "state": state })
    }

    fn began() -> [Value; 2] {
        [
            json!({ "type": "system", "subtype": "init" }),
            json!({ "type": "stream_event", "event": { "type": "message_start" } }),
        ]
    }

    fn result(origin: Option<&str>, turns: u32) -> Value {
        json!({
            "type": "result",
            "subtype": "success",
            "num_turns": turns,
            "origin": origin.map(|kind| json!({ "kind": kind })),
        })
    }

    const OF_TASK: Option<&str> = Some("task-notification");
    const DONE: Event = Event::TurnEnded {
        how: TurnEnd::Done,
        last: Last::Unknown,
    };

    fn asked() -> Claude {
        let mut claude = Claude {
            ready: true,
            ..Claude::default()
        };
        claude.prompt(None, "a", &[]);
        assert_eq!(hear(&mut claude, &began()), [Event::TurnStarted]);
        claude
    }

    #[test]
    fn a_turn_after_a_subagent_is_waited_for() {
        let mut claude = asked();
        let agent = ("local_agent", "x");
        assert_eq!(hear(&mut claude, &[listed(&[agent])]), []);
        assert_eq!(hear(&mut claude, &[result(None, 1)]), [DONE]);
        assert_eq!(claude.onward(), Onward::Subagents);
        assert_eq!(claude.awaits(), None, "it takes as long as it takes");
        assert_eq!(hear(&mut claude, &[listed(&[])]), []);
        assert_eq!(claude.onward(), Onward::Turn);
        assert_eq!(hear(&mut claude, &began()), [Event::TurnStarted]);
        assert_eq!(hear(&mut claude, &[result(OF_TASK, 1)]), [DONE]);
        assert_eq!(claude.onward(), Onward::Nothing);
    }

    #[test]
    fn the_app_hears_once_that_nothing_comes() {
        let mut claude = asked();
        let works = listed(&[("local_workflow", "x"), ("local_agent", "y")]);
        hear(&mut claude, &[state("running"), works, result(None, 1)]);
        let one = listed(&[("local_agent", "y")]);
        assert_eq!(hear(&mut claude, &[one, listed(&[])]), []);
        assert_eq!(claude.awaits(), None, "it says so itself");
        assert_eq!(hear(&mut claude, &began()), [Event::TurnStarted]);
        assert_eq!(hear(&mut claude, &[result(OF_TASK, 1)]), [DONE]);
        assert_eq!(claude.onward(), Onward::Turn, "until it is idle");
        assert_eq!(hear(&mut claude, &[result(OF_TASK, 0)]), []);
        assert_eq!(hear(&mut claude, &[state("idle")]), [Event::Settled]);
        assert_eq!(hear(&mut claude, &[state("idle")]), []);
    }

    #[test]
    fn a_turn_that_does_not_come_is_given_up() {
        let mut claude = asked();
        let works = listed(&[("local_agent", "x")]);
        hear(&mut claude, &[works, listed(&[]), result(None, 1)]);
        let (awaited, _) = claude.awaits().unwrap();
        assert_eq!(claude.give_up(awaited + 1), Output::default());
        assert_eq!(claude.give_up(awaited).events, [Event::Settled]);
        assert_eq!(claude.onward(), Onward::Nothing);
    }

    #[test]
    fn commands_and_unknown_work_are_not_waited_for() {
        let mut claude = asked();
        let works = listed(&[("local_bash", "x"), ("new_kind", "y")]);
        assert_eq!(hear(&mut claude, &[works, result(None, 1)]), [DONE]);
        assert_eq!(claude.onward(), Onward::Nothing);
        hear(&mut claude, &[listed(&[])]);
        assert_eq!(claude.onward(), Onward::Nothing);
    }

    #[test]
    fn a_message_in_the_middle_of_a_turn_may_get_its_own() {
        let mut claude = asked();
        hear(&mut claude, &[state("running")]);
        claude.prompt(None, "b", &[]);
        assert_eq!(hear(&mut claude, &[result(None, 1)]), [DONE]);
        assert_eq!(claude.onward(), Onward::Turn);
        hear(&mut claude, &began());
        assert_eq!(
            hear(&mut claude, &[result(None, 1), state("idle")]),
            [DONE, Event::Settled]
        );
    }

    #[test]
    fn ends_from_before_a_resume_come_before_the_answer() {
        let mut claude = Claude::default();
        claude.prompt(None, "a", &[]);
        assert_eq!(hear(&mut claude, &[result(OF_TASK, 0)]), []);
        assert!(claude.background.has_turn(), "the answer is to come");
        hear(&mut claude, &began());
        assert_eq!(hear(&mut claude, &[result(None, 1)]), [DONE]);
        assert_eq!(claude.onward(), Onward::Nothing);
    }

    #[test]
    fn stopping_ends_what_is_waited_for() {
        let mut claude = asked();
        let works = listed(&[("local_agent", "x"), ("local_bash", "y")]);
        hear(&mut claude, &[works.clone(), result(None, 1)]);
        assert_eq!(claude.interrupt().send.len(), 1);
        assert_eq!(claude.onward(), Onward::Nothing);
        hear(&mut claude, &[works, listed(&[("local_bash", "y")])]);
        assert_eq!(claude.onward(), Onward::Nothing);

        claude.prompt(None, "b", &[]);
        let failed = json!({ "type": "result", "subtype": "error_during_execution" });
        assert_eq!(
            hear(&mut claude, &[failed]),
            [ended(TurnEnd::Failed("error_during_execution".into()))],
            "no turn ran that the stop was for"
        );
    }

    fn question_line() -> String {
        json!({
            "type": "control_request",
            "request_id": "q",
            "request": {
                "subtype": "can_use_tool",
                "tool_name": "AskUserQuestion",
                "requires_user_interaction": true,
                "input": { "questions": [
                    { "question": "Which color?", "header": "Color", "multiSelect": false,
                      "options": [{ "label": "Red", "description": "Warm" }, { "label": "Blue" }] },
                    { "question": "Which sizes?", "header": "Sizes", "multiSelect": true,
                      "options": [{ "label": "S" }, { "label": "M" }, { "label": "L" }] },
                ] },
            },
        })
        .to_string()
    }

    #[test]
    fn questions_are_answered_in_their_input() {
        let mut claude = Claude::default();
        let output = claude.handle(&question_line());
        let [Event::Asked(inquiry)] = output.events.as_slice() else {
            panic!("one inquiry: {output:?}");
        };
        let [color, sizes] = inquiry.questions.as_slice() else {
            panic!("two questions: {inquiry:?}");
        };
        let says = |taken: &[usize], own: &str| Reply {
            taken: taken.to_vec(),
            own: own.into(),
        };
        assert_eq!(color.answer(&says(&[], " ")), None, "nothing chosen");
        assert_eq!(color.answer(&says(&[0, 1], "")), None, "one choice only");
        assert_eq!(color.answer(&says(&[7], "")), None, "no such choice");
        assert_eq!(sizes.answer(&says(&[], "")), None, "several, but not none");
        let answers = [says(&[], " Green "), says(&[2, 0], "XL")];
        let line = claude.answer_questions("q", Some(&answers));
        let response = reply(&line);
        assert_eq!(response["behavior"], "allow");
        let input = &response["updatedInput"];
        assert_eq!(input["answers"]["Which color?"], "Green");
        assert_eq!(input["answers"]["Which sizes?"], "S, L, XL");
        assert_eq!(input["questions"][0]["header"], "Color", "kept");
        let again = claude.answer_questions("q", None);
        assert_eq!(again, Output::default(), "answered once");
    }

    #[test]
    fn questions_can_be_closed_stopped_or_withdrawn() {
        let mut claude = Claude::default();
        claude.handle(&question_line());
        let line = claude.answer_questions("q", None);
        assert_eq!(reply(&line)["behavior"], "deny");
        assert_eq!(reply(&line)["message"], UNANSWERED);

        claude.handle(&question_line());
        assert_eq!(
            claude.interrupt().send.len(),
            2,
            "the interrupt and the denial"
        );

        claude.handle(&question_line());
        let output = claude.handle(r#"{"type":"control_cancel_request","request_id":"q"}"#);
        assert_eq!(output.events, [Event::Withdrawn { id: "q".into() }]);
    }

    #[test]
    fn the_sign_in_is_asked_only_where_that_is_safe() {
        let standing =
            |answers: &[(&str, bool, &str)]| ClaudeCode.health(&mut program(answers)).standing;
        let new = ("--version", true, "2.1.358 (Claude Code)\n");
        let says = |success, text| standing(&[new, ("auth status --json", success, text)]);
        let signed_in = r#"{"loggedIn":true,"email":"someone@example.com"}"#;
        assert_eq!(says(true, signed_in), Standing::Usable);
        assert_eq!(says(true, "Signed in"), Standing::Unclear);
        assert_eq!(standing(&[new]), Standing::Unclear, "it did not answer");
        let mut asked = Vec::new();
        let health = ClaudeCode.health(&mut answering(|arguments, _| {
            asked.push(arguments.join(" "));
            Some(Answered {
                success: true,
                said: "2.1.324 (Claude Code)".into(),
                complained: String::new(),
            })
        }));
        let needed = OLDEST_NAME;
        assert_eq!(health.standing, Standing::TooOld { needed });
        assert_eq!(crate::health::numbers(needed), Some(OLDEST));
        assert_eq!(asked, ["--version"], "an older one could lose the sign-in");
        // It fails without a sign-in, but says so in its output.
        let health = ClaudeCode.health(&mut answering(|arguments, _| {
            let is_version = arguments == ["--version"];
            let said = if is_version {
                "2.1.358"
            } else {
                r#"{"loggedIn":false}"#
            };
            Some(Answered {
                success: is_version,
                said: said.into(),
                complained: String::new(),
            })
        }));
        assert_eq!(health.standing, Standing::SignedOut);
    }

    #[test]
    fn a_missing_sign_in_is_no_answer() {
        let mut claude = Claude::default();
        let said = |api: &str| {
            json!({
                "type": "assistant", "error": "authentication_failed", "api_error": api,
                "message": { "content": [{ "type": "text", "text": "Please run /login" }] },
            })
            .to_string()
        };
        let broken = Event::Broken(Trouble::SignedOut);
        let events = claude.handle(&said("no_credential")).events;
        assert_eq!(events, std::slice::from_ref(&broken));
        let events = claude.handle(&said("expired")).events;
        assert_eq!(
            events.first(),
            Some(&Event::Text("Please run /login".into()))
        );
        assert_eq!(events.last(), Some(&broken));
    }

    #[test]
    fn unknown_requests_are_refused() {
        let line =
            r#"{"type":"control_request","request_id":"q","request":{"subtype":"elicitation"}}"#;
        let output = Claude::default().handle(line);
        assert!(output.events.is_empty(), "nothing to show");
        assert!(output.send[0].contains(r#""subtype":"error""#), "refused");
    }

    /// The answer to the last request, which has to be about how full the conversation is.
    fn measured(claude: &mut Claude, asked: &Output, answer: &Value) -> Output {
        let [question] = &asked.send[..] else {
            panic!("{asked:?}");
        };
        let question: Value = serde_json::from_str(question).unwrap();
        let request = json!({ "subtype": "get_context_usage", "detail": "summary" });
        assert_eq!(question["request"], request);
        let mut response = answer.clone();
        response["request_id"] = question["request_id"].clone();
        let answer = json!({ "type": "control_response", "response": response });
        claude.handle(&answer.to_string())
    }

    fn fullness(used: u64) -> Value {
        json!({ "subtype": "success", "response": {
            "totalTokens": used, "maxTokens": 1000, "autoCompactThreshold": 900,
            "isAutoCompactEnabled": true, "model": "claude-haiku-5-5",
        } })
    }

    #[test]
    fn after_each_turn_it_is_asked_once_how_full_the_conversation_is() {
        let full = |compacts_at| {
            [Event::Context(Context {
                used: 300,
                limit: 1000,
                compacts_at,
            })]
        };
        let done = result(None, 1).to_string();
        let mut claude = asked();
        let output = claude.handle(&done);
        let answered = measured(&mut claude, &output, &fullness(300));
        assert_eq!(answered.events, full(Some(900)));
        assert_eq!(answered.send, [""; 0]);
        let again = measured(&mut claude, &output, &fullness(300));
        assert_eq!(again, Output::default(), "it has its answer");

        let mut by_hand = fullness(300);
        by_hand["response"]["isAutoCompactEnabled"] = json!(false);
        let mut claude = asked();
        let output = claude.handle(&done);
        assert_eq!(
            measured(&mut claude, &output, &by_hand).events,
            full(None),
            "it does not summarize by itself"
        );
    }

    #[test]
    fn without_an_answer_the_conversation_goes_on() {
        let done = result(None, 1).to_string();
        let unknown = json!({
            "subtype": "error",
            "error": "Unsupported control request subtype: get_context_usage",
        });
        let odd = json!({ "subtype": "success", "response": { "totalTokens": "300" } });
        for answer in [Some(unknown), Some(odd), None] {
            let mut claude = asked();
            let output = claude.handle(&done);
            if let Some(answer) = &answer {
                let answered = measured(&mut claude, &output, answer);
                assert_eq!(answered, Output::default(), "{answer}");
            }
            assert_eq!(claude.onward(), Onward::Nothing);
            assert_eq!(claude.awaits(), None);
            claude.prompt(None, "b", &[]);
            assert_eq!(hear(&mut claude, &began()), [Event::TurnStarted]);
            assert_eq!(hear(&mut claude, &[result(None, 1)]), [DONE]);
        }
    }

    #[test]
    fn a_summary_is_told_and_what_was_before_does_not_hold() {
        let boundary = json!({
            "type": "system", "subtype": "compact_boundary",
            "compact_metadata": { "trigger": "auto", "pre_tokens": 900, "post_tokens": 100 },
        });
        let mut claude = asked();
        let output = claude.handle(&result(None, 1).to_string());
        claude.prompt(None, "b", &[]);
        hear(&mut claude, &began());
        assert_eq!(hear(&mut claude, &[boundary]), [Event::Compacted]);
        let late = measured(&mut claude, &output, &fullness(900));
        assert_eq!(late, Output::default());
        let failed = json!({
            "type": "system", "subtype": "status", "status": null, "compact_result": "failed",
        });
        assert_eq!(hear(&mut claude, &[failed]), []);
    }

    #[test]
    fn the_model_is_told_when_it_changes() {
        let init = json!({ "type": "system", "subtype": "init", "model": "claude-opus-5-6" });
        let fallback = |scope: &str| {
            json!({
                "type": "system", "subtype": "model_refusal_fallback", "scope": scope,
                "original_model": "claude-opus-5-6", "fallback_model": "claude-opus-4-8",
            })
        };
        let using = |model: &str| Event::Using(model.into());
        let mut claude = Claude {
            ready: true,
            ..Claude::default()
        };
        let first = hear(&mut claude, slice::from_ref(&init));
        assert_eq!(first, [using("claude-opus-5-6")]);
        assert_eq!(hear(&mut claude, slice::from_ref(&init)), [], "told once");
        assert_eq!(hear(&mut claude, &[fallback("local")]), []);
        let other = hear(&mut claude, &[fallback("session")]);
        assert_eq!(other, [using("claude-opus-4-8")]);
        assert_eq!(hear(&mut claude, &[init]), [using("claude-opus-5-6")]);
        let long = json!({ "type": "system", "subtype": "init", "model": "claude-opus-5-6[1m]" });
        assert_eq!(hear(&mut claude, &[long]), [], "the same model");
    }
}
