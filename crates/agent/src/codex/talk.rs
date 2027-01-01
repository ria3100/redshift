// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A conversation with the app-server.
//!
//! - It greets first, then says who is signed in, then opens the conversation. What the user says
//!   meanwhile is held.
//! - A message begins a turn, with all the rules for it, or goes into the one that runs. One that
//!   comes too late for a turn begins the next.
//! - What it asks is shown to the user, or refused if it cannot be shown for what it is.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Duration;

use redshift_core::delegation::{Delegation, UNAVAILABLE};
use redshift_core::detail::{Detail, Excerpt};
use redshift_core::rewind::Cut;
use redshift_core::text::visible;
use redshift_core::timeline::{NoWorkers, ToolKind};
use redshift_core::usage::Usage;
use redshift_core::workspace::Mode;
use serde_json::{Value, json};

use super::count::Count;
use super::item::{Item, Shown, command};
use super::left::{Left, Running, running};
use super::{NEEDS_BOT_APART, OLDEST, OLDEST_NAME, hook, rules};
use crate::form::{Field, filled, form};
use crate::health::{capitalized, numbers};
use crate::mcp::{RELAY_TOKEN, Server, relay_arguments};
use crate::places::Places;
use crate::quota;
use crate::{
    Answer, Approval, Choice, Connection, Context, Effort, Event, Host, Image, Inquiry, Last,
    Launch, Model, Onward, Output, Question, Reply, Role, Scope, Trouble, TurnEnd,
};

const METHOD_NOT_FOUND: i32 = -32601;
/// How it says that it has no record of a conversation.
const NO_RECORD: &str = "no rollout found";
/// For each step until a conversation is open.
const STEP_LIMIT: Duration = Duration::from_secs(60);
/// For what is left of the allowance, when a turn waits for that to end.
const ALLOWANCE_LIMIT: Duration = Duration::from_secs(10);
/// For what still runs after a turn.
const LOOK_LIMIT: Duration = Duration::from_secs(10);
/// Until that is asked again, as an end may not be told.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// A bot may wait for the user as long as that takes. In seconds.
const TOOL_TIMEOUT: u32 = 24 * 60 * 60;
/// Models that it tells at once.
const PAGE: u32 = 100;
/// The sandbox of a new conversation until its first turn, as the agent does nothing before that. If
/// it could write, Codex would mark the project as trusted in the user's settings.
const NEW: &str = "read-only";
/// With this setting a turn that ends because the reviewer denied too much says so. It looks like one
/// that the user stopped otherwise, as it does before Codex 0.159.0.
const TELLS_DENIALS: (&str, &str) = ("auto_review.circuit_break_action", "strict");
/// Folders of a project whose files can make it run commands or change what it may do.
const SETTINGS: &[&str] = &[".codex", ".agents", ".aws"];

enum Purpose {
    Talk(Box<Conversation>),
    /// Only to find out whether it can be used, and what it offers.
    Look(Vec<Listed>),
    /// Only to find out whether a conversation can be cut there. It leaves nothing behind.
    Try(Cut, Host),
    /// Only to find out how much of the allowance is used.
    Allowance,
}

struct Conversation {
    launch: Launch,
    host: Host,
    places: Places,
    /// The app's tools.
    server: Option<Server>,
    /// What the settings of the conversation say of hooks, so that Codex asks before edits.
    hooks: Option<Value>,
    /// It should have workers, but goes on without them.
    lacks_workers: bool,
}

impl Conversation {
    fn instructions(&self) -> Option<String> {
        let told = self.launch.instructions(self.server.as_ref());
        let missing = self.lacks_workers.then(|| UNAVAILABLE.to_owned());
        let parts: Vec<String> = told.into_iter().chain(missing).collect();
        (!parts.is_empty()).then(|| parts.join("\n\n"))
    }

    /// Workers and the agent would edit in the same folder if nothing held the agent back.
    fn needs_hook(&self) -> bool {
        self.server.is_some() && self.launch.delegation() != Delegation::Off
    }

    fn leave_out_workers(&mut self) {
        self.lacks_workers = true;
        self.launch.role = Role::Session(Delegation::Off);
        self.server = Server::of(&self.launch, None);
    }

    /// The bot's own files are not safe there.
    fn cannot_work_in(&self, mode: Mode) -> bool {
        NEEDS_BOT_APART.contains(&mode) && self.places.has_locked_within()
    }
}

struct Listed {
    model: Model,
    efforts: Vec<Effort>,
    is_default: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Opening,
    Open,
    /// It cannot be used any more.
    Over,
}

/// A request that has no answer yet.
enum Sent {
    Hello,
    Account,
    /// For the app's hook.
    Hooks,
    /// For the user's own instructions, which the app's would take the place of.
    Settings,
    /// With the rules of this mode.
    Open(Mode),
    Models,
    Allowance,
    /// Begins a turn.
    Begin,
    /// Says this into the turn.
    Steer(Vec<Value>),
    /// Which of the `asked` commands still run, with those that were told before.
    Commands {
        thread: String,
        asked: Vec<String>,
        running: Vec<Running>,
    },
    /// Whether the subagent with this conversation still works.
    Subagent(String),
    /// Nothing depends on the answer.
    Other,
}

/// What waits for the user, by what the answer has to look like.
enum Waiting {
    Call {
        is_edit: bool,
    },
    Permissions(Value),
    /// A tool of an MCP server.
    Tool,
    /// The IDs of the questions, with them.
    Questions(Vec<(String, Question)>),
    Form(Vec<Field>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Allow,
    AllowForSession,
    Deny,
    /// The user stopped the turn.
    Cancel,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a fact of its own, not a state among others"
)]
pub(super) struct Talk {
    purpose: Purpose,
    stage: Stage,
    thread: Option<String>,
    requests: u64,
    sent: BTreeMap<u64, Sent>,
    /// What to say as soon as that is possible.
    held: Vec<Value>,
    /// The turn that runs.
    turn: Option<String>,
    /// The turn before.
    ended: Option<String>,
    /// Something was sent for the turn that runs or is to begin.
    said: bool,
    /// The user stopped the turn that runs or begins.
    stopping: bool,
    /// Codex has a record of the conversation, which begins with the first turn.
    recorded: bool,
    /// The message whose text arrives.
    speaking: Option<String>,
    waiting: HashMap<String, (Value, Waiting)>,
    /// What was told of the items of the turn, also of subagents.
    items: HashMap<String, Value>,
    /// The model of the conversation.
    model: Option<String>,
    /// Another one that the turn went to.
    rerouted: Option<String>,
    /// As last told, without what was before the last summary.
    context: Option<Context>,
    count: Count,
    /// As last told.
    allowance: Option<Usage>,
    /// When the limit for all models that was told in this turn is over.
    reset: Option<i64>,
    /// As that, of one for some models. Which ones is not told.
    other_reset: Option<i64>,
    /// Why the turn failed at a limit, while Codex is asked when that is over.
    limited: Option<String>,
    /// Edits in the session's folder are allowed for the session.
    edits: bool,
    left: Left,
    /// The number of the next look at what is left.
    look: Option<u64>,
    /// Why the reviewer denied calls of the turn, by their IDs.
    denials: HashMap<String, String>,
}

impl Talk {
    pub(super) fn new(launch: &Launch, host: &Host) -> Self {
        Self::with(Purpose::Talk(Box::new(Conversation {
            places: Places::new(host, launch.bot.as_ref(), SETTINGS),
            launch: launch.clone(),
            host: host.clone(),
            server: Server::of(launch, None),
            hooks: None,
            lacks_workers: false,
        })))
    }

    pub(super) fn server(&self) -> Option<&Server> {
        match &self.purpose {
            Purpose::Talk(talk) => talk.server.as_ref(),
            Purpose::Look(_) | Purpose::Try(..) | Purpose::Allowance => None,
        }
    }

    fn server_mut(&mut self) -> Option<&mut Server> {
        match &mut self.purpose {
            Purpose::Talk(talk) => talk.server.as_mut(),
            Purpose::Look(_) | Purpose::Try(..) | Purpose::Allowance => None,
        }
    }

    pub(super) fn look() -> Self {
        Self::with(Purpose::Look(Vec::new()))
    }

    pub(super) fn try_cut(cut: &Cut, host: &Host) -> Self {
        Self::with(Purpose::Try(cut.clone(), host.clone()))
    }

    pub(super) fn allowance() -> Self {
        Self::with(Purpose::Allowance)
    }

    fn with(purpose: Purpose) -> Self {
        Self {
            purpose,
            stage: Stage::Opening,
            thread: None,
            requests: 0,
            sent: BTreeMap::new(),
            held: Vec::new(),
            turn: None,
            ended: None,
            said: false,
            stopping: false,
            recorded: false,
            speaking: None,
            waiting: HashMap::new(),
            items: HashMap::new(),
            model: None,
            rerouted: None,
            context: None,
            count: Count::default(),
            allowance: None,
            reset: None,
            other_reset: None,
            limited: None,
            edits: false,
            left: Left::default(),
            look: None,
            denials: HashMap::new(),
        }
    }

    fn request(&mut self, sent: Sent, method: &str, params: &Value, output: &mut Output) {
        self.requests += 1;
        self.sent.insert(self.requests, sent);
        let message = json!({ "id": self.requests, "method": method, "params": params });
        output.send.push(message.to_string());
    }

    fn breaks(&mut self, trouble: Trouble, output: &mut Output) {
        self.is_over();
        output.events.push(Event::Broken(trouble));
    }

    fn is_over(&mut self) {
        self.stage = Stage::Over;
        self.sent.clear();
        self.held.clear();
        self.left = Left::default();
        self.look = None;
    }

    fn answered(&mut self, message: &Value, output: &mut Output) {
        let Some(sent) = message["id"].as_u64().and_then(|id| self.sent.remove(&id)) else {
            return;
        };
        let result = &message["result"];
        let error = message.get("error").filter(|error| !error.is_null());
        match (sent, error) {
            (Sent::Other, _) => {}
            (Sent::Begin, Some(_)) if self.stopping => {
                self.end_turn(TurnEnd::Interrupted, None, output);
            }
            (Sent::Begin, Some(error)) => {
                self.end_turn(TurnEnd::Failed(reason(error)), None, output);
            }
            (Sent::Begin, None) => {
                if let Some(turn) = result["turn"]["id"].as_str() {
                    self.begins(turn, output);
                }
                self.go_on(output);
            }
            // The turn ended meanwhile, or takes nothing now. It is said after it.
            (Sent::Steer(input), Some(_)) => {
                self.held.splice(0..0, input);
                if self.turn.is_none() {
                    self.go_on(output);
                }
            }
            (Sent::Steer(_), None) => {
                if self.turn.is_none() && self.onward() == Onward::Nothing {
                    output.events.push(Event::Settled);
                }
            }
            (Sent::Allowance, error) if self.limited.is_some() => {
                let told = error.is_none().then_some(result);
                self.limit_told(told, output);
            }
            (
                Sent::Commands {
                    thread,
                    asked,
                    running,
                },
                error,
            ) => {
                let told = error.is_none().then_some(result);
                self.commands_told(thread, &asked, running, told, output);
            }
            (Sent::Subagent(thread), _) => {
                if result["thread"]["status"]["type"] != "active" {
                    self.left.subagent_is_idle(&thread);
                }
                self.look_later();
            }
            (Sent::Hooks, error) => {
                let told = error.is_none().then_some(result);
                self.hooks_told(told, output);
            }
            (sent, Some(error)) => {
                let text = reason(error);
                let trouble = if matches!(sent, Sent::Open(_)) && text.starts_with(NO_RECORD) {
                    Trouble::NoConversation
                } else {
                    Trouble::Refused(text)
                };
                self.breaks(trouble, output);
            }
            (Sent::Hello, None) => self.greeted(result, output),
            (Sent::Account, None) => self.identified(result, output),
            (Sent::Settings, None) => {
                let theirs = result["config"]["developer_instructions"].as_str();
                self.open(theirs, output);
            }
            (Sent::Open(mode), None) => self.opened(result, mode, output),
            (Sent::Models, None) => self.listed(result, output),
            (Sent::Allowance, None) => {
                self.is_over();
                let usage = quota::codex(quota::codex_main(result));
                output.events.extend(usage.map(Event::Usage));
            }
        }
    }

    fn greeted(&mut self, result: &Value, output: &mut Output) {
        // `redshift/0.180.0 (Mac OS 26.1.0; arm64) …`
        let agent = result["userAgent"].as_str().unwrap_or_default();
        let version = agent.split_once('/').map(|(_, rest)| rest);
        let version = version.and_then(|rest| rest.split_whitespace().next());
        let is_since = |first| {
            version
                .and_then(numbers)
                .is_some_and(|found| found >= first)
        };
        if !is_since(OLDEST) {
            let trouble = Trouble::TooOld {
                found: version.map(str::to_owned),
                needed: OLDEST_NAME,
            };
            self.breaks(trouble, output);
            return;
        }
        if !is_since(hook::SINCE) {
            let needed = hook::SINCE_NAME.to_owned();
            self.leave_out_workers(NoWorkers::TooOld { needed }, output);
        }
        output
            .send
            .push(json!({ "method": "initialized" }).to_string());
        let params = json!({ "refreshToken": false });
        self.request(Sent::Account, "account/read", &params, output);
    }

    fn identified(&mut self, result: &Value, output: &mut Output) {
        let needs_account = result["requiresOpenaiAuth"].as_bool();
        if needs_account == Some(true) && result["account"].is_null() {
            self.breaks(Trouble::SignedOut, output);
            return;
        }
        match &self.purpose {
            Purpose::Talk(talk) if talk.needs_hook() => {
                let params = json!({ "cwds": [talk.host.folder] });
                self.request(Sent::Hooks, "hooks/list", &params, output);
            }
            Purpose::Talk(_) | Purpose::Try(..) => self.prepare(output),
            Purpose::Look(_) if needs_account.is_none() => self.breaks(Trouble::NoAnswer, output),
            Purpose::Look(_) => self.list(None, output),
            Purpose::Allowance => self.ask_for_allowance(output),
        }
    }

    /// `None` if Codex did not say.
    fn hooks_told(&mut self, told: Option<&Value>, output: &mut Output) {
        if let Purpose::Talk(talk) = &mut self.purpose {
            talk.hooks = told.and_then(|told| hook::trusted(told, &talk.host));
            if talk.hooks.is_none() {
                self.leave_out_workers(NoWorkers::NoHook, output);
            }
        }
        self.prepare(output);
    }

    /// Does nothing if there are to be none.
    fn leave_out_workers(&mut self, why: NoWorkers, output: &mut Output) {
        if let Purpose::Talk(talk) = &mut self.purpose
            && talk.needs_hook()
        {
            talk.leave_out_workers();
            output.events.push(Event::NoWorkers(why));
        }
    }

    /// Opens the conversation, once the user's own instructions are known if they are needed.
    fn prepare(&mut self, output: &mut Output) {
        match &self.purpose {
            Purpose::Talk(talk) if talk.instructions().is_some() => {
                let params = json!({ "cwd": talk.host.folder, "includeLayers": false });
                self.request(Sent::Settings, "config/read", &params, output);
            }
            _ => self.open(None, output),
        }
    }

    fn ask_for_allowance(&mut self, output: &mut Output) {
        let method = "account/rateLimits/read";
        self.request(Sent::Allowance, method, &Value::Null, output);
    }

    fn list(&mut self, from: Option<&str>, output: &mut Output) {
        let params = json!({ "limit": PAGE, "includeHidden": false, "cursor": from });
        self.request(Sent::Models, "model/list", &params, output);
    }

    fn listed(&mut self, result: &Value, output: &mut Output) {
        let Purpose::Look(all) = &mut self.purpose else {
            return;
        };
        let page = result["data"].as_array().into_iter().flatten();
        let page: Vec<Listed> = page.filter_map(listed).collect();
        let next = result["nextCursor"].as_str().filter(|_| !page.is_empty());
        all.extend(page);
        if let Some(next) = next {
            self.list(Some(next), output);
            return;
        }
        let all = std::mem::take(all);
        self.is_over();
        let models = all.iter().map(|listed| listed.model.clone()).collect();
        output.events.push(Event::Models(models));
        let default = all.iter().find(|listed| listed.is_default);
        let efforts = default.map(|listed| listed.efforts.clone());
        output.events.extend(efforts.map(Event::Efforts));
        for Listed { model, efforts, .. } in all {
            output.events.push(Event::Using(model.id));
            output.events.push(Event::Efforts(efforts));
        }
    }

    /// `theirs` are the user's own instructions.
    fn open(&mut self, theirs: Option<&str>, output: &mut Output) {
        let (host, mode, model) = match &self.purpose {
            Purpose::Talk(talk) => (&talk.host, talk.launch.mode, talk.launch.model.as_ref()),
            Purpose::Try(_, host) => (host, Mode::Ask, None),
            Purpose::Look(_) | Purpose::Allowance => return,
        };
        let rules = rules(mode);
        let is_new = self.cut().is_none() && self.resumes().is_none();
        let mut params = json!({
            "cwd": host.folder,
            "approvalPolicy": rules.approval,
            "approvalsReviewer": rules.reviewer,
            "sandbox": if is_new { NEW } else { rules.opening },
        });
        if let Some(model) = model {
            params["model"] = json!(model);
        }
        if let Purpose::Talk(talk) = &self.purpose {
            if let Some(own) = talk.instructions() {
                let parts = [theirs.unwrap_or_default().trim(), &own];
                let parts = parts.into_iter().filter(|part| !part.is_empty());
                let all = parts.collect::<Vec<_>>().join("\n\n");
                params["developerInstructions"] = json!(all);
            }
            params["config"] = json!({ TELLS_DENIALS.0: TELLS_DENIALS.1 });
            if let Some(server) = &talk.server {
                let name = format!("mcp_servers.{}", server.name);
                params["config"][name] = tools(&talk.host);
            }
            if let Some(hooks) = &talk.hooks {
                params["config"]["hooks.state"] = hooks.clone();
            }
            if talk.launch.role == Role::Errand {
                params["ephemeral"] = json!(true);
            }
        }
        let method = if let Some(cut) = self.cut() {
            params["threadId"] = json!(cut.conversation);
            // It is the last one of the copy.
            params["lastTurnId"] = json!(cut.at);
            params["excludeTurns"] = json!(true);
            if matches!(self.purpose, Purpose::Try(..)) {
                params["ephemeral"] = json!(true);
            }
            "thread/fork"
        } else if let Some(conversation) = self.resumes() {
            params["threadId"] = json!(conversation);
            params["excludeTurns"] = json!(true);
            "thread/resume"
        } else {
            "thread/start"
        };
        self.request(Sent::Open(mode), method, &params, output);
    }

    /// Where the conversation begins as a copy of another one.
    fn cut(&self) -> Option<&Cut> {
        match &self.purpose {
            Purpose::Talk(talk) => talk.launch.cut.as_ref().filter(|_| !talk.launch.resume),
            Purpose::Try(cut, _) => Some(cut),
            Purpose::Look(_) | Purpose::Allowance => None,
        }
    }

    fn resumes(&self) -> Option<&str> {
        match &self.purpose {
            Purpose::Talk(talk) if talk.launch.resume => talk.launch.conversation.as_deref(),
            _ => None,
        }
    }

    fn opened(&mut self, result: &Value, mode: Mode, output: &mut Output) {
        if matches!(self.purpose, Purpose::Try(..)) {
            self.is_over();
            output.events.push(Event::Ready { conversation: None });
            return;
        }
        if let Some(problem) = other_rules(result, mode) {
            self.breaks(Trouble::Refused(problem), output);
            return;
        }
        let Some(id) = result["thread"]["id"].as_str() else {
            self.breaks(Trouble::Refused("no thread".to_owned()), output);
            return;
        };
        // The same goes for a copy: until a turn begins, it is still known where it is cut.
        self.recorded = self.resumes().is_some();
        self.thread = Some(id.to_owned());
        self.stage = Stage::Open;
        if self.recorded {
            output.events.push(Event::Ready {
                conversation: self.thread.clone(),
            });
        } else if self.cut().is_none() {
            self.count.begins_at_nothing();
        }
        self.model = result["model"].as_str().map(str::to_owned);
        output.events.extend(self.model.clone().map(Event::Using));
        self.go_on(output);
    }

    /// Whatever the answers to these are, nothing follows from them any more.
    fn forget(&mut self, which: impl Fn(&Sent) -> bool) {
        for sent in self.sent.values_mut().filter(|sent| which(sent)) {
            *sent = Sent::Other;
        }
    }

    /// A turn was asked for and is not known yet.
    fn is_beginning(&self) -> bool {
        self.turn.is_none() && self.sent.values().any(|sent| matches!(sent, Sent::Begin))
    }

    /// Says what is held, if it can be said now.
    fn go_on(&mut self, output: &mut Output) {
        let Purpose::Talk(talk) = &self.purpose else {
            return;
        };
        if self.stage != Stage::Open || self.stopping || self.held.is_empty() || self.is_beginning()
        {
            return;
        }
        let input = std::mem::take(&mut self.held);
        let mut params = json!({ "threadId": self.thread, "input": input });
        if let Some(turn) = &self.turn {
            params["expectedTurnId"] = json!(turn);
            self.request(Sent::Steer(input), "turn/steer", &params, output);
            return;
        }
        let rules = rules(talk.launch.mode);
        params["approvalPolicy"] = rules.approval;
        params["approvalsReviewer"] = json!(rules.reviewer);
        params["sandboxPolicy"] = json!({ "type": rules.sandbox });
        if let Some(model) = &talk.launch.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &talk.launch.effort {
            params["effort"] = json!(effort);
        }
        self.said = true;
        self.request(Sent::Begin, "turn/start", &params, output);
    }

    /// The answer to the request and a notification both tell it, in any order.
    fn begins(&mut self, turn: &str, output: &mut Output) {
        if [&self.turn, &self.ended]
            .iter()
            .any(|known| known.as_deref() == Some(turn))
        {
            return;
        }
        self.turn = Some(turn.to_owned());
        self.look = None;
        self.said = true;
        self.reset = None;
        self.other_reset = None;
        self.forget(|sent| matches!(sent, Sent::Begin));
        if !std::mem::replace(&mut self.recorded, true) {
            output.events.push(Event::Ready {
                conversation: self.thread.clone(),
            });
        }
        output.events.push(Event::TurnStarted);
        if self.stopping {
            self.stop(output);
        } else {
            self.go_on(output);
        }
    }

    fn stop(&mut self, output: &mut Output) {
        let params = json!({ "threadId": self.thread, "turnId": self.turn });
        self.request(Sent::Other, "turn/interrupt", &params, output);
    }

    fn ends(&mut self, turn: &Value, output: &mut Output) {
        let id = turn["id"].as_str();
        if id.is_none() || id != self.turn.as_deref() || self.limited.is_some() {
            return;
        }
        let error = &turn["error"];
        let how = match turn["status"].as_str() {
            Some("completed") => TurnEnd::Done,
            Some("interrupted") if self.stopping || error["codexErrorInfo"] != "tooManyDenials" => {
                TurnEnd::Interrupted
            }
            status => {
                let model = match &self.purpose {
                    Purpose::Talk(talk) => talk.launch.model.clone(),
                    Purpose::Look(_) | Purpose::Try(..) | Purpose::Allowance => None,
                };
                let trouble = match (error["codexErrorInfo"].as_str(), model) {
                    (Some("unauthorized"), _) => Some(Trouble::SignedOut),
                    (Some("modelNotFound"), Some(model)) => Some(Trouble::NoModel(model)),
                    _ => None,
                };
                if let Some(trouble) = trouble {
                    self.end_text(output);
                    self.breaks(trouble, output);
                    return;
                }
                let details = error["additionalDetails"].as_str();
                let texts = [error["message"].as_str(), details];
                let texts: Vec<&str> = texts.into_iter().flatten().collect();
                let text = if texts.is_empty() {
                    status.unwrap_or("no status").to_owned()
                } else {
                    visible(&texts.join("\n")).into_owned()
                };
                if error["codexErrorInfo"] == "usageLimitExceeded" {
                    self.limited = Some(text);
                    if self.reset.is_some() {
                        self.end_at_limit(output);
                    } else {
                        self.ask_for_allowance(output);
                    }
                    return;
                }
                TurnEnd::Failed(text)
            }
        };
        self.end_turn(how, id, output);
    }

    /// `None` if Codex did not say.
    fn limit_told(&mut self, told: Option<&Value>, output: &mut Output) {
        if let Some(told) = told {
            self.allowance_told(quota::codex_main(told), output);
        }
        self.end_at_limit(output);
    }

    fn end_at_limit(&mut self, output: &mut Output) {
        let Some(text) = self.limited.take() else {
            return;
        };
        let how = match self.reset.or(self.other_reset) {
            _ if self.stopping => TurnEnd::Interrupted,
            Some(resets_at) => TurnEnd::Limited { resets_at, text },
            None => TurnEnd::Failed(text),
        };
        let turn = self.turn.clone();
        self.end_turn(how, turn.as_deref(), output);
    }

    /// The same is told again with each answer of the model, and may be old by then.
    fn allowance_told(&mut self, limits: &Value, output: &mut Output) {
        let reset = quota::codex_reset(limits);
        if quota::is_codex_main(limits) {
            self.reset = reset;
        } else {
            self.other_reset = reset;
        }
        let usage = quota::codex(limits);
        if usage.is_some() && usage != self.allowance {
            self.allowance.clone_from(&usage);
            output.events.extend(usage.map(Event::Usage));
        }
    }

    fn end_turn(&mut self, how: TurnEnd, last: Option<&str>, output: &mut Output) {
        self.end_text(output);
        self.refuse_all(output);
        self.items.clear();
        self.denials.clear();
        if how == TurnEnd::Done
            && let (Some(thread), Some(turn)) = (&self.thread, &self.turn)
        {
            // To begin them is all that the turn did. What comes of them may follow.
            let begun = self.left.commands_of(thread, turn).into_iter();
            output.events.extend(begun.map(|id| Event::ToolFinished {
                id,
                failed: false,
                detail: None,
            }));
        }
        let stopped = self.turn.take().filter(|_| self.stopping);
        self.stopping = false;
        self.said = false;
        if self.rerouted.take().is_some() {
            output.events.extend(self.model.clone().map(Event::Using));
        }
        let last = match last {
            Some(turn) => {
                self.ended = Some(turn.to_owned());
                Last::At(turn.to_owned())
            }
            None => Last::AsBefore,
        };
        // What was not answered to the end is not counted.
        let spent = self.count.turn_ended().filter(|_| how == TurnEnd::Done);
        output
            .events
            .extend([Event::Spent(spent), Event::TurnEnded { how, last }]);
        if let Some(turn) = stopped {
            for (thread, turn) in self.left.stop(&turn) {
                let params = json!({ "threadId": thread, "turnId": turn });
                self.request(Sent::Other, "turn/interrupt", &params, output);
            }
        }
        self.ask_what_is_left(output);
        self.go_on(output);
    }

    /// Asks what still runs of all that is left.
    fn ask_what_is_left(&mut self, output: &mut Output) {
        self.look = None;
        for (thread, asked) in self.left.commands() {
            self.ask_for_commands(thread, asked, Vec::new(), None, output);
        }
        for thread in self.left.subagents() {
            let params = json!({ "threadId": thread, "includeTurns": false });
            self.request(Sent::Subagent(thread), "thread/read", &params, output);
        }
    }

    fn ask_for_commands(
        &mut self,
        thread: String,
        asked: Vec<String>,
        running: Vec<Running>,
        from: Option<&str>,
        output: &mut Output,
    ) {
        let params = json!({ "threadId": thread, "cursor": from });
        let sent = Sent::Commands {
            thread,
            asked,
            running,
        };
        self.request(sent, "thread/backgroundTerminals/list", &params, output);
    }

    /// `told` is `None` if Codex did not say. This is not a part of its protocol that is certain to
    /// stay, so the commands are not taken for running then: nothing might ever say that they ended.
    fn commands_told(
        &mut self,
        thread: String,
        asked: &[String],
        mut before: Vec<Running>,
        told: Option<&Value>,
        output: &mut Output,
    ) {
        if let Some(told) = told
            && let Some(page) = running(told)
        {
            let next = told["nextCursor"].as_str().filter(|_| !page.is_empty());
            before.extend(page);
            if next.is_some() {
                self.ask_for_commands(thread, asked.to_vec(), before, next, output);
                return;
            }
            for process in self.left.listed(asked, &before) {
                let params = json!({ "threadId": thread, "processId": process });
                let method = "thread/backgroundTerminals/terminate";
                self.request(Sent::Other, method, &params, output);
            }
        } else {
            self.left.listed(asked, &[]);
        }
        self.look_later();
    }

    /// Within a turn nobody needs to know, and after it all is asked anyway.
    fn look_later(&mut self) {
        let is_look = |sent: &Sent| matches!(sent, Sent::Commands { .. } | Sent::Subagent(_));
        if self.turn.is_none() && !self.left.is_empty() && !self.sent.values().any(is_look) {
            self.requests += 1;
            self.look = Some(self.requests);
        }
    }

    fn end_text(&mut self, output: &mut Output) {
        if self.speaking.take().is_some() {
            output.events.push(Event::TextEnd);
        }
    }

    /// Lets Codex know that nobody answers.
    fn refuse_all(&mut self, output: &mut Output) {
        for (_, (request, waiting)) in self.waiting.drain() {
            output
                .send
                .push(respond(&request, &waiting.reply(Verdict::Cancel)));
        }
    }

    fn told(&mut self, method: &str, params: &Value, output: &mut Output) {
        if method == "serverRequest/resolved" {
            let id = params["requestId"].to_string();
            if self.waiting.remove(&id).is_some() {
                output.events.push(Event::Withdrawn { id });
            }
            return;
        }
        match method {
            "item/started" => self.item(params, false, output),
            "item/completed" => {
                self.item(params, true, output);
                self.check_edit(&params["item"], output);
            }
            "item/fileChange/patchUpdated" => {
                let id = params["itemId"].as_str().unwrap_or_default();
                if let Some(item) = self.items.get_mut(id) {
                    item["changes"] = params["changes"].clone();
                }
            }
            "account/rateLimits/updated" => self.allowance_told(&params["rateLimits"], output),
            "turn/started" | "turn/completed" | "thread/closed" if !self.is_own(params) => {
                self.subagent_told(method, params);
            }
            // A subagent works.
            "thread/tokenUsage/updated" if !self.is_own(params) => self.count.misses_some(),
            _ if !self.is_own(params) => {}
            // The reviewer is a model of its own.
            "item/autoApprovalReview/started" => self.count.misses_some(),
            "item/autoApprovalReview/completed" => self.reviewed(params),
            "turn/started" => {
                if let Some(turn) = params["turn"]["id"].as_str() {
                    self.begins(turn, output);
                }
            }
            "turn/completed" => self.ends(&params["turn"], output),
            "item/agentMessage/delta" => {
                let id = params["itemId"].as_str().unwrap_or_default();
                if let Some(text) = params["delta"].as_str() {
                    self.say(id, text, output);
                }
            }
            "thread/tokenUsage/updated" => {
                let usage = &params["tokenUsage"];
                self.count.told(usage);
                let used = usage["last"]["totalTokens"].as_u64();
                self.context = Context::of(used, usage["modelContextWindow"].as_u64());
                output.events.extend(self.context.map(Event::Context));
            }
            "model/rerouted" => {
                let model = params["toModel"].as_str().map(str::to_owned);
                if model.is_some() && self.rerouted != model {
                    self.rerouted.clone_from(&model);
                    output.events.extend(model.map(Event::Using));
                }
            }
            "thread/name/updated" => {
                if let Some(title) = params["threadName"].as_str() {
                    output.events.push(Event::Titled(title.to_owned()));
                }
            }
            _ => {}
        }
    }

    fn subagent_told(&mut self, method: &str, params: &Value) {
        let Some(thread) = params["threadId"]
            .as_str()
            .filter(|_| self.thread.is_some())
        else {
            return;
        };
        match (method, params["turn"]["id"].as_str()) {
            ("turn/started", Some(turn)) => {
                self.left.subagent_began(thread, turn, self.turn.as_deref());
            }
            ("turn/completed", Some(turn)) => self.left.subagent_ended(thread, turn),
            ("thread/closed", _) => self.left.closed(thread),
            _ => {}
        }
    }

    /// The reason comes before the end of the call.
    fn reviewed(&mut self, params: &Value) {
        let review = &params["review"];
        let reason = review["rationale"].as_str().map_or("", str::trim);
        if let Some(id) = params["targetItemId"].as_str()
            && review["status"] == "denied"
            && !reason.is_empty()
        {
            self.denials.insert(id.to_owned(), reason.to_owned());
        }
    }

    /// Subagents have conversations of their own. What they do is only needed for what they ask.
    fn is_own(&self, params: &Value) -> bool {
        self.thread.is_some() && self.thread.as_deref() == params["threadId"].as_str()
    }

    fn say(&mut self, item: &str, text: &str, output: &mut Output) {
        if self.speaking.as_deref().is_some_and(|other| other != item) {
            self.end_text(output);
        }
        self.speaking = Some(item.to_owned());
        output.events.push(Event::Text(text.to_owned()));
    }

    /// Every edit of such a file that Codex asks about is refused, so this one it did not ask about.
    fn check_edit(&mut self, item: &Value, output: &mut Output) {
        let item = Item(item);
        let Purpose::Talk(talk) = &self.purpose else {
            return;
        };
        if item.kind() == "fileChange"
            && !item.failed()
            && let Some(path) = talk.places.locked(&item.paths())
        {
            self.breaks(Trouble::EditedBot(path), output);
        }
    }

    /// The call is of one of the app's tools.
    fn is_of_app(&self, item: &Value) -> bool {
        let name = item["server"].as_str();
        let mut server = self.server().into_iter();
        item["type"] == "mcpToolCall" && server.any(|server| Some(&*server.name) == name)
    }

    fn item(&mut self, params: &Value, is_over: bool, output: &mut Output) {
        let (value, is_own) = (&params["item"], self.is_own(params));
        let Some(id) = value["id"].as_str() else {
            return;
        };
        let item = Item(value);
        if is_own && matches!(item.kind(), "collabAgentToolCall" | "subAgentActivity") {
            self.count.misses_some();
        }
        if item.kind() == "agentMessage" {
            if is_own && is_over {
                let text = value["text"].as_str().unwrap_or_default();
                if self.speaking.as_deref() != Some(id) && !text.is_empty() {
                    self.say(id, text, output);
                }
                self.end_text(output);
            }
            return;
        }
        // What comes of those arrives through the relay.
        if self.is_of_app(value) {
            return;
        }
        if item.kind() == "commandExecution"
            && let Some(thread) = params["threadId"].as_str()
        {
            if is_over {
                self.left.command_ended(id);
            } else {
                self.left.command_began(id, thread, self.turn.as_deref());
            }
        }
        // It was told to begin in the turn that it is of, which is over.
        let turn = params["turnId"].as_str();
        let is_late = is_over && turn.is_some() && turn != self.turn.as_deref();
        let is_new = self.items.insert(id.to_owned(), value.clone()).is_none() && !is_late;
        if item.kind() == "contextCompaction" {
            if is_own && is_new {
                self.context = None;
            }
            if is_own && is_over {
                output.events.push(Event::Compacted);
                // This was told before the summary is said to be done.
                output.events.extend(self.context.map(Event::Context));
            }
            return;
        }
        let Some(Shown { name, kind, detail }) = item.call().filter(|_| is_own) else {
            return;
        };
        if is_new {
            self.end_text(output);
            output.events.push(Event::ToolStarted {
                id: id.to_owned(),
                name,
                kind,
                detail,
            });
        }
        if is_over {
            let denied = self.denials.remove(id).filter(|_| item.is_declined());
            let denied = denied.map(|reason| Detail::Denied(Excerpt::of(&reason)));
            output.events.push(Event::ToolFinished {
                id: id.to_owned(),
                failed: item.failed(),
                detail: item.outcome().or(denied),
            });
        }
    }

    /// Something that Codex waits for. What is not known here is refused, and so is what cannot be
    /// shown to the user for what it is.
    fn asked(&mut self, request: &Value, method: &str, params: &Value, output: &mut Output) {
        let id = request.to_string();
        let Purpose::Talk(talk) = &self.purpose else {
            output.send.push(unknown(request));
            return;
        };
        let approval = |shown: Shown, text: String, session_scope: Vec<Scope>| Approval {
            id: id.clone(),
            tool: shown.name,
            kind: shown.kind,
            detail: shown.detail,
            text,
            reason: params["reason"].as_str().map(str::to_owned),
            session_scope,
        };
        let (waiting, asks) = match method {
            "item/commandExecution/requestApproval" => {
                let can = |decision: &str| {
                    let all = params["availableDecisions"].as_array();
                    all.is_none_or(|all| all.iter().any(|one| one == decision))
                };
                let is_plain = ["networkApprovalContext", "additionalPermissions"]
                    .iter()
                    .all(|key| params[*key].is_null())
                    && matches!(params["kind"].as_str(), None | Some("command"));
                let scope = if is_plain && can("acceptForSession") {
                    vec![Scope::SameCommand]
                } else {
                    Vec::new()
                };
                let asks = command(params, &talk.host.folder)
                    .filter(|_| can("accept"))
                    .map(|(shown, text)| approval(shown, text, scope));
                (Waiting::Call { is_edit: false }, asks)
            }
            "item/fileChange/requestApproval" => {
                let item = params["itemId"].as_str().and_then(|id| self.items.get(id));
                let item = item.map(Item);
                let root = params["grantRoot"].as_str();
                let edits_bot = changes_locked(item.as_ref(), root, &talk.places);
                let is_open = root.is_none()
                    && item
                        .as_ref()
                        .is_some_and(|item| talk.places.are_open(&item.paths()));
                let asks = item.and_then(|item| {
                    let mut text = item.full_text()?;
                    if let Some(root) = root {
                        text = format!("{text}\n\ngrantRoot: {root}");
                    }
                    let scope = if is_open {
                        vec![Scope::Edits]
                    } else {
                        Vec::new()
                    };
                    Some(approval(item.call()?, text, scope))
                });
                let asks = asks.filter(|_| !edits_bot);
                let waiting = Waiting::Call { is_edit: true };
                if self.edits && is_open && asks.is_some() && !self.stopping {
                    output
                        .send
                        .push(respond(request, &waiting.reply(Verdict::Allow)));
                    return;
                }
                (waiting, asks)
            }
            "item/permissions/requestApproval" => {
                let wanted = &params["permissions"];
                let asks = wanted.as_object().filter(|all| {
                    !all.is_empty() && !gives_locked(&wanted["fileSystem"], &talk.places)
                });
                let asks = asks.map(|_| {
                    let shown = Shown {
                        name: "request_permissions".to_owned(),
                        kind: ToolKind::Other,
                        detail: wanted.to_string(),
                    };
                    let text = serde_json::to_string_pretty(wanted).unwrap_or_default();
                    approval(shown, text, Vec::new())
                });
                (Waiting::Permissions(wanted.clone()), asks)
            }
            "mcpServer/elicitation/request" => {
                self.server_asks(request, params, output);
                return;
            }
            "item/tool/requestUserInput" => {
                let all = questions(params).unwrap_or_default();
                let shown = all.iter().map(|(_, question)| question.clone()).collect();
                self.inquire(request, Waiting::Questions(all), shown, output);
                return;
            }
            _ => {
                output.send.push(unknown(request));
                return;
            }
        };
        self.approve(request, waiting, asks, output);
    }

    /// Without something to show it is refused.
    fn approve(
        &mut self,
        request: &Value,
        waiting: Waiting,
        asks: Option<Approval>,
        output: &mut Output,
    ) {
        match asks {
            _ if self.stopping => output
                .send
                .push(respond(request, &waiting.reply(Verdict::Cancel))),
            None => output
                .send
                .push(respond(request, &waiting.reply(Verdict::Deny))),
            Some(asks) => {
                self.waiting
                    .insert(asks.id.clone(), (request.clone(), waiting));
                output.events.push(Event::ApprovalRequested(asks));
            }
        }
    }

    /// An MCP server asks: with a form, or, if that has no fields, whether a tool can be used.
    fn server_asks(&mut self, request: &Value, params: &Value, output: &mut Output) {
        let Purpose::Talk(talk) = &self.purpose else {
            return;
        };
        let schema = &params["requestedSchema"];
        let fields = schema["properties"].as_object();
        if params["mode"] != "form" || fields.is_none() {
            let refusal = Waiting::Tool.reply(Verdict::Deny);
            output.send.push(respond(request, &refusal));
            return;
        }
        if fields.is_some_and(|fields| !fields.is_empty()) {
            let (fields, questions) = form(schema);
            self.inquire(request, Waiting::Form(fields), questions, output);
            return;
        }
        if talk.launch.mode == Mode::Full && !self.stopping {
            let consent = Waiting::Tool.reply(Verdict::Allow);
            output.send.push(respond(request, &consent));
            return;
        }
        let message = params["message"].as_str().filter(|text| !text.is_empty());
        let asks = message.map(|message| {
            let meta = Some(&params["_meta"]).filter(|meta| !meta.is_null());
            let meta = meta.and_then(|meta| serde_json::to_string_pretty(meta).ok());
            let parts = [Some(message.to_owned()), meta];
            Approval {
                id: request.to_string(),
                tool: params["serverName"].as_str().unwrap_or_default().to_owned(),
                kind: ToolKind::Other,
                detail: message.to_owned(),
                text: parts.into_iter().flatten().collect::<Vec<_>>().join("\n\n"),
                reason: None,
                session_scope: Vec::new(),
            }
        });
        self.approve(request, Waiting::Tool, asks, output);
    }

    /// Without a question that can be asked it is refused.
    fn inquire(
        &mut self,
        request: &Value,
        waiting: Waiting,
        questions: Vec<Question>,
        output: &mut Output,
    ) {
        if questions.is_empty() || self.stopping {
            let verdict = if self.stopping {
                Verdict::Cancel
            } else {
                Verdict::Deny
            };
            output.send.push(respond(request, &waiting.reply(verdict)));
            return;
        }
        let id = request.to_string();
        self.waiting.insert(id.clone(), (request.clone(), waiting));
        output.events.push(Event::Asked(Inquiry { id, questions }));
    }
}

impl Waiting {
    fn reply(&self, verdict: Verdict) -> Value {
        let allows = matches!(verdict, Verdict::Allow | Verdict::AllowForSession);
        match self {
            Self::Call { is_edit } => {
                let decision = match verdict {
                    // Which edits that means is decided here.
                    Verdict::AllowForSession if !is_edit => "acceptForSession",
                    Verdict::Allow | Verdict::AllowForSession => "accept",
                    Verdict::Deny => "decline",
                    Verdict::Cancel => "cancel",
                };
                json!({ "decision": decision })
            }
            Self::Permissions(wanted) if allows => {
                json!({ "permissions": wanted, "scope": "turn" })
            }
            Self::Permissions(_) => json!({ "permissions": {}, "scope": "turn" }),
            Self::Tool | Self::Form(_) => match verdict {
                Verdict::Allow | Verdict::AllowForSession => {
                    json!({ "action": "accept", "content": {} })
                }
                Verdict::Deny => json!({ "action": "decline" }),
                Verdict::Cancel => json!({ "action": "cancel" }),
            },
            Self::Questions(_) => json!({ "answers": {} }),
        }
    }

    fn answers(&self, replies: &[Reply]) -> Value {
        match self {
            Self::Questions(questions) => {
                let answers = questions.iter().zip(replies);
                let answers = answers.filter_map(|((id, question), reply)| {
                    Some((id.clone(), json!({ "answers": [question.answer(reply)?] })))
                });
                let answers: serde_json::Map<String, Value> = answers.collect();
                json!({ "answers": answers })
            }
            Self::Form(fields) => {
                json!({ "action": "accept", "content": filled(fields, replies) })
            }
            Self::Call { .. } | Self::Permissions(_) | Self::Tool => self.reply(Verdict::Deny),
        }
    }
}

impl Connection for Talk {
    fn start(&mut self) -> Output {
        let mut output = Output::default();
        if let Purpose::Talk(talk) = &self.purpose
            && talk.cannot_work_in(talk.launch.mode)
        {
            let trouble = Trouble::ModeWithBot(talk.launch.mode);
            self.breaks(trouble, &mut output);
            return output;
        }
        let version = env!("CARGO_PKG_VERSION");
        let params = json!({
            "clientInfo": { "name": "redshift", "title": "Redshift", "version": version },
            // It asks the user questions only then.
            "capabilities": { "experimentalApi": true },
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
        if self.stage == Stage::Over || !message.is_object() {
            return output;
        }
        let params = &message["params"];
        match (message["method"].as_str(), message.get("id")) {
            (None, _) => self.answered(&message, &mut output),
            (Some(method), Some(id)) => self.asked(id, method, params, &mut output),
            (Some(method), None) => self.told(method, params, &mut output),
        }
        output
    }

    fn prompt(&mut self, material: Option<&str>, text: &str, images: &[Image]) -> Output {
        let mut output = Output::default();
        if self.stage == Stage::Over {
            return output;
        }
        let part = |text: &str| json!({ "type": "text", "text": text });
        self.held.extend(material.map(part));
        self.held.extend(images.iter().map(|image| {
            let url = format!("data:{};base64,{}", image.kind, image.data);
            json!({ "type": "image", "url": url })
        }));
        self.held.extend((!text.is_empty()).then(|| part(text)));
        self.go_on(&mut output);
        output
    }

    /// Holds from the next turn on, as Codex takes no other rules within one.
    fn set_mode(&mut self, mode: Mode) -> Option<Output> {
        if let Purpose::Talk(talk) = &mut self.purpose {
            if talk.cannot_work_in(mode) {
                // Nothing more than before is allowed until the next process refuses.
                talk.launch.mode = Mode::Ask;
                return None;
            }
            talk.launch.mode = mode;
        }
        Some(Output::default())
    }

    fn onward(&self) -> Onward {
        let has_more = |sent: &Sent| matches!(sent, Sent::Begin | Sent::Steer(_));
        if self.turn.is_none() && (self.sent.values().any(has_more) || !self.held.is_empty()) {
            Onward::Turn
        } else {
            Onward::Nothing
        }
    }

    fn is_as_before(&self) -> bool {
        !self.said
    }

    fn leaves_work(&self) -> bool {
        !self.left.is_empty()
    }

    fn interrupt(&mut self) -> Output {
        let mut output = Output::default();
        self.held.clear();
        self.refuse_all(&mut output);
        // Not to be said again.
        self.forget(|sent| matches!(sent, Sent::Steer(_)));
        if self.turn.is_some() {
            self.stopping = true;
            self.stop(&mut output);
        } else if self.is_beginning() {
            self.stopping = true;
        } else {
            self.end_turn(TurnEnd::Interrupted, None, &mut output);
        }
        output
    }

    fn answer(&mut self, id: &str, answer: &Answer) -> Output {
        let mut output = Output::default();
        let is_question =
            |waiting: &Waiting| matches!(waiting, Waiting::Questions(_) | Waiting::Form(_));
        if (self.waiting.get(id)).is_none_or(|(_, waiting)| is_question(waiting)) {
            return output;
        }
        let Some((request, waiting)) = self.waiting.remove(id) else {
            return output;
        };
        let verdict = match answer {
            Answer::Allow => Verdict::Allow,
            Answer::AllowForSession => Verdict::AllowForSession,
            Answer::Deny => Verdict::Deny,
        };
        self.edits |= verdict == Verdict::AllowForSession
            && matches!(waiting, Waiting::Call { is_edit: true });
        output.send.push(respond(&request, &waiting.reply(verdict)));
        output
    }

    fn answer_questions(&mut self, id: &str, answers: Option<&[Reply]>) -> Output {
        let mut output = Output::default();
        if let Some((request, waiting)) = self.waiting.remove(id) {
            let reply = match answers {
                Some(answers) => waiting.answers(answers),
                None => waiting.reply(Verdict::Deny),
            };
            output.send.push(respond(&request, &reply));
        }
        output
    }

    fn returned(&mut self, id: &str, result: Result<&str, &str>) -> Output {
        let server = self.server_mut();
        server.map_or_default(|server| server.tell(id, result))
    }

    fn relayed(&mut self, message: &str) -> Output {
        let server = self.server_mut();
        server.map_or_default(|server| server.hear(message))
    }

    fn awaits(&self) -> Option<(u64, Duration)> {
        let limit = |sent: &Sent| match sent {
            Sent::Allowance if self.limited.is_some() => Some(ALLOWANCE_LIMIT),
            Sent::Hello
            | Sent::Account
            | Sent::Hooks
            | Sent::Settings
            | Sent::Open(_)
            | Sent::Models
            | Sent::Allowance => Some(STEP_LIMIT),
            Sent::Commands { .. } | Sent::Subagent(_) => Some(LOOK_LIMIT),
            Sent::Begin | Sent::Steer(_) | Sent::Other => None,
        };
        let mut sent = self.sent.iter();
        let answer = sent.find_map(|(id, sent)| Some((*id, limit(sent)?)));
        answer.or_else(|| Some((self.look?, LOOK_AGAIN)))
    }

    fn give_up(&mut self, id: u64) -> Output {
        let mut output = Output::default();
        if self.awaits().is_none_or(|(awaited, _)| awaited != id) {
            return output;
        }
        match self.sent.remove(&id) {
            None => self.ask_what_is_left(&mut output),
            Some(Sent::Commands { thread, asked, .. }) => {
                self.commands_told(thread, &asked, Vec::new(), None, &mut output);
            }
            Some(Sent::Subagent(thread)) => {
                self.left.subagent_is_idle(&thread);
                self.look_later();
            }
            Some(_) if self.limited.is_some() => self.limit_told(None, &mut output),
            Some(_) => self.breaks(Trouble::NoAnswer, &mut output),
        }
        output
    }
}

/// The server for the app's tools, as the user's settings would have it.
fn tools(host: &Host) -> Value {
    json!({
        "command": host.executable,
        "args": relay_arguments(host),
        "env": { RELAY_TOKEN: host.token },
        // The app itself decides about its tools, and shows what it did.
        "default_tools_approval_mode": "approve",
        "tool_timeout_sec": TOOL_TIMEOUT,
        // From within code the model would ask again and again for what takes long, and it would
        // have to look for the others first.
        "omit_tools_from": ["code_mode", "deferred"],
    })
}

/// Whether an edit, or all edits within `root`, would change a bot's own files.
fn changes_locked(item: Option<&Item<'_>>, root: Option<&str>, places: &Places) -> bool {
    root.is_some_and(|root| places.reaches_locked(Some(root.as_ref())))
        || item.is_some_and(|item| places.locked(&item.paths()).is_some())
}

/// Whether an `AdditionalFileSystemPermissions` would let a bot change its own files.
fn gives_locked(wanted: &Value, places: &Places) -> bool {
    let list = |key: &str| wanted[key].as_array().into_iter().flatten();
    let paths = list("write").map(Value::as_str);
    let entries = list("entries").filter(|entry| entry["access"] != "read");
    let entries = entries.map(|entry| entry["path"]["path"].as_str());
    let mut all = paths.chain(entries);
    all.any(|path| places.reaches_locked(path.map(Path::new)))
}

fn respond(request: &Value, result: &Value) -> String {
    json!({ "id": request, "result": result }).to_string()
}

fn unknown(request: &Value) -> String {
    let error = json!({ "code": METHOD_NOT_FOUND, "message": "method not found" });
    json!({ "id": request, "error": error }).to_string()
}

fn reason(error: &Value) -> String {
    let message = error["message"].as_str().unwrap_or_default();
    match error["data"].as_str() {
        Some(data) => format!("{message}: {data}"),
        None => message.to_owned(),
    }
}

/// How the conversation was opened with rules that ask less than those of `mode`, or with some that
/// cannot be read: settings of an organization, or a later version, can change them.
fn other_rules(opened: &Value, mode: Mode) -> Option<String> {
    let rules = rules(mode);
    if mode == Mode::Full {
        return None;
    }
    let approval = &opened["approvalPolicy"];
    // The strictest.
    if *approval != rules.approval && approval != "untrusted" {
        return Some(format!("approvalPolicy: {approval}"));
    }
    let reviewer = &opened["approvalsReviewer"];
    if reviewer != rules.reviewer && reviewer != "user" {
        return Some(format!("approvalsReviewer: {reviewer}"));
    }
    let sandbox = &opened["sandbox"]["type"];
    (sandbox != "readOnly").then(|| format!("sandbox: {sandbox}"))
}

fn listed(model: &Value) -> Option<Listed> {
    if model["hidden"] == true {
        return None;
    }
    let id = model["model"].as_str()?.to_owned();
    let efforts = model["supportedReasoningEfforts"].as_array();
    let efforts = efforts.into_iter().flatten().filter_map(|effort| {
        let id = effort["reasoningEffort"].as_str()?;
        Some(Effort {
            id: id.to_owned(),
            name: capitalized(id),
        })
    });
    Some(Listed {
        efforts: efforts.collect(),
        is_default: model["isDefault"] == true,
        model: Model {
            name: model["displayName"].as_str().unwrap_or(&id).to_owned(),
            id,
        },
    })
}

/// `None` if one of them cannot be asked. What is typed here is shown and kept, so that is so for a
/// secret.
fn questions(params: &Value) -> Option<Vec<(String, Question)>> {
    let all = params["questions"].as_array()?.iter();
    all.map(|question| {
        if question["isSecret"] == true {
            return None;
        }
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let choices = question["options"].as_array().into_iter().flatten();
        let choices = choices.map(|option| Choice {
            label: text(&option["label"]),
            detail: text(&option["description"]),
        });
        let asked = Question {
            text: question["question"].as_str()?.to_owned(),
            header: text(&question["header"]),
            choices: choices.collect(),
            multiple: false,
        };
        Some((question["id"].as_str()?.to_owned(), asked))
    })
    .collect()
}
