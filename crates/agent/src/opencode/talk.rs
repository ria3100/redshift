// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A conversation with the server.
//!
//! - Its version is asked first. It gets the app's tools, then the conversation is opened with the
//!   rules of the mode, and what the agent is told as a bot is put there. What the user says
//!   meanwhile is held.
//! - Every message is sent as one for the turn that runs. The server begins a turn with it if none
//!   does.
//! - Subagents have conversations of their own on the same server, always in the background: a turn
//!   can end before they do, and what they report begins another. They get the same rules, and what
//!   they ask is asked here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use redshift_core::delegation::REFUSED;
use redshift_core::rewind::Cut;
use redshift_core::spent::Tokens;
use redshift_core::timeline::ToolKind;
use redshift_core::usage::{Pool, Usage, Window};
use redshift_core::workspace::Mode;
use serde_json::{Value, json};

use super::call::{Call, Request, questions};
use super::http::{Heard, Method, Refusal, escaped, heard, request};
use super::rules::{Fixed, rules};
use super::{OLDEST, OLDEST_NAME};
use crate::form::{Field, filled};
use crate::health::{capitalized, numbers};
use crate::mcp::{RELAY_TOKEN, Server, relay_arguments};
use crate::places::Places;
use crate::quota;
use crate::{
    Answer, Approval, Connection, Context, Edits, Effort, Event, Host, Image, Inquiry, Last,
    Launch, Model, Onward, Output, Reply, Retry, Scope, Trouble, TurnEnd,
};

const NOT_FOUND: u64 = 404;
/// For each step until a conversation is open, and for the models of a server that just started.
const STEP_LIMIT: Duration = Duration::from_secs(60);
/// How long the models are waited for that a server does not have when it starts. Without a sign-in
/// there are none.
const MODELS_LIMIT: Duration = Duration::from_secs(5);
/// How long a turn is waited for that the report of a subagent should begin, and how long the
/// allowance when a turn ended at its limit.
const PATIENCE: Duration = Duration::from_secs(10);
/// Awaited while the server has no models yet; no request has this number.
const MODELS: u64 = 0;
/// The provider whose models share the allowance of OpenCode Go.
const GO: &str = "opencode-go";
/// Errors that are about what the user may use, not about how fast.
const LIMITS: &[&str] = &[
    "provider.go-limit",
    "provider.free-limit",
    "provider.budget-limit",
    "provider.chatgpt-limit",
    "provider.chatgpt-workspace-limit",
    "provider.quota",
];
/// Folders of a project whose files can make it run commands or change what it may do.
const SETTINGS: &[&str] = &[
    ".opencode",
    ".agents",
    ".claude",
    "opencode.json",
    "opencode.jsonc",
];
/// What the agent is told besides the user's words, by these names in the conversation.
const INSTRUCTIONS: &str = "redshift";
/// Apart from those, as it is another one with each start and is told whole when it changes.
const TOOLS: &str = "redshift-tools";
/// A bot may wait for the user as long as that takes. In milliseconds.
const TOOL_TIMEOUT: u32 = 24 * 60 * 60 * 1000;
/// Messages that are asked for at once.
const PAGE: u32 = 100;
// Without words OpenCode takes a refusal as a stop.
const DENIED: &str = "The user denied this. Do not try it again in another way.";
const LOCKED: &str = "These files cannot be changed here. Go on without that.";
const NOT_SHOWN: &str = "This was denied, as it could not be shown to the user in full.";
const NOT_ANSWERED: &str = "The user closed this without an answer. Go on without it.";
const NOT_ASKED: &str = "The user cannot be asked in this form. Ask with choices or for a text.";

enum Purpose {
    Talk(Box<Conversation>),
    /// Only to find out whether it can be used, and what it offers.
    Look {
        is_waiting: bool,
    },
    /// Only to find out whether a conversation can be cut there.
    Try(Cut),
}

struct Conversation {
    launch: Launch,
    host: Host,
    places: Places,
    /// For the app's tools, if it gets any.
    server: Option<Server>,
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
    Models,
    /// The models too, for how much each can take.
    Limits,
    /// How much of the allowance of OpenCode Go is used.
    Allowance,
    /// The names of the providers, for the models that have this allowance.
    Payers(Vec<Window>),
    /// The names of the providers of these models.
    Providers(Vec<Value>),
    /// The model that is used if none is chosen, to go with these or to think as was chosen.
    Default(Vec<Listed>),
    /// The rules of the conversation with this ID.
    Rules(String),
    /// The server with the app's tools.
    Tools,
    /// Something that the agent is told in the conversation.
    Instructions,
    /// Whether the conversation has the message at which it would be cut.
    Trial,
    /// Messages of a conversation from the last one on, to find the one at which the copy ends.
    Messages {
        /// The one that comes after them.
        next: Option<String>,
        /// What the copy is to work with.
        model: Option<Value>,
    },
    /// A copy, to work with this.
    Copy(Option<Value>),
    Model,
    /// The agents of OpenCode, to open the conversation then or because they changed.
    Agents {
        opens: bool,
    },
    /// Tells the conversation, which should have these rules.
    Open(Value),
    Prompt,
    Stop,
    /// Answers to the form at this path.
    Form(String),
    /// Nothing depends on the answer.
    Other,
}

struct Listed {
    model: Model,
    efforts: Vec<Effort>,
}

/// The rules that a conversation has.
struct Given {
    /// The one that works in it, if that is known.
    agent: Option<String>,
    rules: Value,
}

/// What goes on in the background, other than subagents.
struct Job {
    session: String,
    /// It began in the turn that runs.
    is_of_turn: bool,
}

/// What waits for the user, by its ID.
struct Waiting {
    session: String,
    what: Asked,
}

enum Asked {
    Permission {
        /// What to allow for the session, if that is offered.
        always: Option<Always>,
    },
    Form(Vec<Field>),
}

enum Always {
    Edits,
    /// An action for a call with this input.
    Same(String, Value),
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a fact of its own, not a state among others"
)]
pub(super) struct Talk {
    purpose: Purpose,
    stage: Stage,
    session: Option<String>,
    /// The app knows the conversation. A copy is told only with its first turn: until then it is
    /// still known where it is cut.
    is_known: bool,
    /// Others edit for now.
    no_edits: bool,
    requests: u64,
    sent: BTreeMap<u64, Sent>,
    /// Messages to send as soon as that is possible.
    held: Vec<Value>,
    /// IDs of messages that the server has and the agent does not.
    queued: HashSet<String>,
    /// Those that the agent got before the server answered.
    early: HashSet<String>,
    works: bool,
    /// Something was sent for the turn that runs or is to begin.
    said: bool,
    /// The user stopped the turn that runs or begins.
    stopping: bool,
    /// Nothing was said since the user stopped it.
    halted: bool,
    /// The agents of OpenCode with their rules, the default one first.
    agents: Vec<(String, Vec<Value>)>,
    /// By conversation, also of subagents.
    given: BTreeMap<String, Given>,
    /// Subagents, and whether they work.
    others: BTreeMap<String, bool>,
    /// Their last report should begin a turn. The number tells this wait from others.
    waking: Option<u64>,
    /// The last message of the turn.
    last: Option<String>,
    /// The piece of text that arrives.
    speaking: Option<String>,
    /// Why a message of the turn was not taken.
    failure: Option<String>,
    /// It waits to ask the model again.
    retries: bool,
    /// The turn is over at a limit, for this reason, and when that is reset is being asked.
    limited: Option<String>,
    /// What goes on in the background, by its ID.
    jobs: BTreeMap<String, Job>,
    /// The models that take from the allowance of OpenCode Go.
    go_models: Vec<Value>,
    using: Option<String>,
    spent: Option<Tokens>,
    /// How much each model can take, by its name here.
    limits: HashMap<String, u64>,
    /// How much of that the conversation took with the last answer.
    used: Option<u64>,
    /// As last told.
    context: Option<Context>,
    waiting: HashMap<String, Waiting>,
    /// Calls that are not over, by their conversation and ID.
    calls: HashMap<(String, String), Call>,
    /// It can go to other folders, so that a relative path may mean another place.
    moves: bool,
    /// Edits in the session's folder are allowed for the session.
    edits: bool,
    /// Actions that are allowed for the session, with the input of the call.
    allowed: Vec<(String, Value)>,
}

impl Talk {
    pub(super) fn new(launch: &Launch, host: &Host) -> Self {
        Self::with(Purpose::Talk(Box::new(Conversation {
            places: Places::new(host, launch.bot.as_ref(), SETTINGS),
            server: Server::of(launch, None),
            launch: launch.clone(),
            host: host.clone(),
        })))
    }

    pub(super) fn look() -> Self {
        Self::with(Purpose::Look { is_waiting: false })
    }

    pub(super) fn try_cut(cut: &Cut) -> Self {
        Self::with(Purpose::Try(cut.clone()))
    }

    pub(super) fn has_tools(&self) -> bool {
        self.server().is_some()
    }

    pub(super) fn server(&self) -> Option<&Server> {
        match &self.purpose {
            Purpose::Talk(talk) => talk.server.as_ref(),
            Purpose::Look { .. } | Purpose::Try(_) => None,
        }
    }

    fn server_mut(&mut self) -> Option<&mut Server> {
        match &mut self.purpose {
            Purpose::Talk(talk) => talk.server.as_mut(),
            Purpose::Look { .. } | Purpose::Try(_) => None,
        }
    }

    fn with(purpose: Purpose) -> Self {
        Self {
            purpose,
            stage: Stage::Opening,
            session: None,
            is_known: false,
            no_edits: false,
            requests: 0,
            sent: BTreeMap::new(),
            held: Vec::new(),
            queued: HashSet::new(),
            early: HashSet::new(),
            works: false,
            said: false,
            stopping: false,
            halted: false,
            agents: Vec::new(),
            given: BTreeMap::new(),
            others: BTreeMap::new(),
            waking: None,
            last: None,
            speaking: None,
            failure: None,
            retries: false,
            limited: None,
            jobs: BTreeMap::new(),
            go_models: Vec::new(),
            using: None,
            spent: None,
            limits: HashMap::new(),
            used: None,
            context: None,
            waiting: HashMap::new(),
            calls: HashMap::new(),
            moves: false,
            edits: false,
            allowed: Vec::new(),
        }
    }

    fn number(&mut self) -> u64 {
        self.requests += 1;
        self.requests
    }

    fn get(&mut self, sent: Sent, path: &str, output: &mut Output) {
        self.request(sent, Method::Get, path, &Value::Null, output);
    }

    fn request(
        &mut self,
        sent: Sent,
        method: Method,
        path: &str,
        body: &Value,
        output: &mut Output,
    ) {
        let id = self.number();
        self.sent.insert(id, sent);
        output.send.push(request(id, method, path, body));
    }

    fn breaks(&mut self, trouble: Trouble, output: &mut Output) {
        self.is_over();
        output.events.push(Event::Broken(trouble));
    }

    fn is_over(&mut self) {
        self.stage = Stage::Over;
        self.sent.clear();
        self.held.clear();
        self.queued.clear();
        self.given.clear();
    }

    fn answered(&mut self, id: u64, result: Result<Value, Refusal>, output: &mut Output) {
        let Some(sent) = self.sent.remove(&id) else {
            return;
        };
        let told = match result {
            Ok(told) => told,
            Err(refusal) => {
                self.refused(sent, refusal, output);
                return;
            }
        };
        match sent {
            Sent::Hello => self.greeted(&told, output),
            Sent::Models => self.listed(&told, output),
            Sent::Limits => {
                self.limits = limits(&told["data"]);
                self.tell_context(output);
                let models = told["data"].as_array().into_iter().flatten();
                let models = models.filter(|model| model["providerID"] == GO);
                self.go_models = models.cloned().collect();
                self.ask_for_allowance(output);
            }
            Sent::Allowance => self.allowance_told(&told["data"]["go"], output),
            Sent::Payers(windows) => {
                let models = self.go_models.iter();
                let names = models.filter_map(|model| Some(listed(model, &told)?.model.name));
                let pool = Pool {
                    models: Some(names.collect()),
                    windows,
                };
                output
                    .events
                    .push(Event::Usage(Usage { pools: vec![pool] }));
            }
            Sent::Providers(models) => {
                let models = models
                    .iter()
                    .filter_map(|model| listed(model, &told))
                    .collect();
                self.get(Sent::Default(models), "/api/model/default", output);
            }
            Sent::Default(models) => {
                let default = reference(&told["data"]);
                if matches!(self.purpose, Purpose::Look { .. }) {
                    self.tell(models, default.as_deref(), output);
                } else {
                    self.open(default.as_deref(), output);
                }
            }
            Sent::Agents { opens } => {
                self.agents = agents(&told["data"]);
                if opens {
                    self.choose_model(output);
                } else {
                    self.keep_rules(output);
                }
            }
            Sent::Open(rules) => self.opened(&told["data"], &rules, output),
            Sent::Trial => {
                self.is_over();
                output.events.push(Event::Ready { conversation: None });
            }
            Sent::Messages { next, model } => self.look_for_end(&told, next, model, output),
            Sent::Copy(model) => match told["data"]["id"].as_str() {
                Some(session) => self.go_on_in(session, model, output),
                None => self.breaks(Trouble::Refused("no session".to_owned()), output),
            },
            Sent::Prompt => self.taken(&told["data"], output),
            Sent::Stop if told["interrupted"] == false => self.nothing_ran(output),
            Sent::Rules(_)
            | Sent::Tools
            | Sent::Instructions
            | Sent::Model
            | Sent::Stop
            | Sent::Form(_)
            | Sent::Other => {}
        }
    }

    fn refused(&mut self, sent: Sent, refusal: Refusal, output: &mut Output) {
        let Refusal { status, message } = refusal;
        match sent {
            Sent::Allowance => self.end_at_limit(None, output),
            Sent::Limits | Sent::Payers(_) | Sent::Other => {}
            // A subagent that is gone does nothing any more.
            Sent::Rules(session) if status == NOT_FOUND && self.others.contains_key(&session) => {}
            Sent::Rules(_) | Sent::Prompt | Sent::Messages { .. } if status == NOT_FOUND => {
                self.breaks(Trouble::NoConversation, output);
            }
            Sent::Open(_) if status == NOT_FOUND && self.resumes() => {
                self.breaks(Trouble::NoConversation, output);
            }
            Sent::Prompt => {
                if self.works {
                    self.failure = Some(message);
                } else if !self.is_saying() {
                    let how = if self.stopping {
                        TurnEnd::Interrupted
                    } else {
                        TurnEnd::Failed(message)
                    };
                    self.end_turn(how, output);
                }
            }
            // An answer that does not fit. It waits on.
            Sent::Form(path) => self.close_form(&path, Some(NOT_ANSWERED), output),
            // Whatever it may do then, it is not what the user chose.
            _ => self.breaks(Trouble::Refused(message), output),
        }
    }

    fn resumes(&self) -> bool {
        matches!(&self.purpose, Purpose::Talk(talk) if talk.launch.resume)
    }

    fn greeted(&mut self, told: &Value, output: &mut Output) {
        let version = told["version"].as_str();
        let is_new = version
            .and_then(numbers)
            .is_some_and(|version| version >= OLDEST);
        if !is_new {
            let trouble = Trouble::TooOld {
                found: version.map(str::to_owned),
                needed: OLDEST_NAME,
            };
            self.breaks(trouble, output);
            return;
        }
        match &self.purpose {
            Purpose::Look { .. } => self.get(Sent::Models, "/api/model", output),
            Purpose::Try(Cut { conversation, at }) => {
                let path = self::at(conversation, &format!("/message/{}", escaped(at)));
                self.get(Sent::Trial, &path, output);
            }
            Purpose::Talk(_) => {
                self.give_tools(output);
                self.ask_for_agents(true, output);
            }
        }
    }

    /// They are there until the server ends, for all conversations on it; the rules keep them to
    /// the own one.
    fn give_tools(&mut self, output: &mut Output) {
        let Purpose::Talk(talk) = &self.purpose else {
            return;
        };
        let Some(server) = &talk.server else {
            return;
        };
        let arguments = relay_arguments(&talk.host);
        let arguments = arguments.as_array().into_iter().flatten().cloned();
        let command: Vec<Value> = [json!(talk.host.executable)]
            .into_iter()
            .chain(arguments)
            .collect();
        let body = json!({ "config": {
            "type": "local",
            "command": command,
            "environment": { RELAY_TOKEN: talk.host.token },
            "protocol": "legacy",
            // From within code the model would have to look for them first.
            "codemode": false,
            "timeout": { "execution": TOOL_TIMEOUT },
        } });
        let path = self.in_folder(&format!("/api/experimental/mcp/{}", escaped(&server.name)));
        self.request(Sent::Tools, Method::Put, &path, &body, output);
    }

    fn ask_for_agents(&mut self, opens: bool, output: &mut Output) {
        let path = self.in_folder("/api/agent");
        self.get(Sent::Agents { opens }, &path, output);
    }

    fn in_folder(&self, path: &str) -> String {
        let Purpose::Talk(talk) = &self.purpose else {
            return path.to_owned();
        };
        let folder = escaped(&talk.host.folder.to_string_lossy());
        format!("{path}?location%5Bdirectory%5D={folder}")
    }

    fn choose_model(&mut self, output: &mut Output) {
        let Purpose::Talk(talk) = &self.purpose else {
            return;
        };
        if talk.launch.model.is_none() && talk.launch.effort.is_some() {
            // How much it thinks can only be said with a model.
            let path = self.in_folder("/api/model/default");
            self.get(Sent::Default(Vec::new()), &path, output);
        } else {
            self.open(None, output);
        }
    }

    /// The models may come only some time after the server has started.
    fn listed(&mut self, told: &Value, output: &mut Output) {
        let models = told["data"].as_array().into_iter().flatten();
        let models: Vec<Value> = models
            .filter(|model| model["enabled"] != false)
            .cloned()
            .collect();
        if !models.is_empty() {
            self.get(Sent::Providers(models), "/api/provider", output);
        } else if let Purpose::Look { is_waiting } = &mut self.purpose
            && !std::mem::replace(is_waiting, true)
        {
            output.events.push(Event::Models(Vec::new()));
        }
    }

    fn tell(&mut self, models: Vec<Listed>, default: Option<&str>, output: &mut Output) {
        self.is_over();
        let all = models.iter().map(|listed| listed.model.clone()).collect();
        output.events.push(Event::Models(all));
        let default = models
            .iter()
            .find(|listed| Some(&*listed.model.id) == default);
        let efforts = default.map(|listed| listed.efforts.clone());
        output.events.extend(efforts.map(Event::Efforts));
        for Listed { model, efforts } in models {
            output.events.push(Event::Using(model.id));
            output.events.push(Event::Efforts(efforts));
        }
    }

    fn open(&mut self, default: Option<&str>, output: &mut Output) {
        let Purpose::Talk(talk) = &self.purpose else {
            return;
        };
        let launch = &talk.launch;
        let rules = self.rules_for(None, true);
        let model = match launch.model.as_deref().or(default) {
            Some(name) => {
                let Some(model) = named(name, launch.effort.as_deref()) else {
                    self.breaks(Trouble::NoModel(name.to_owned()), output);
                    return;
                };
                Some(model)
            }
            None => None,
        };
        if let Some(cut) = launch.cut.as_ref().filter(|_| !launch.resume) {
            let path = messages(&cut.conversation, None);
            self.get(Sent::Messages { next: None, model }, &path, output);
            return;
        }
        if !launch.resume {
            let mut body = json!({
                "location": { "directory": talk.host.folder },
                "permissions": rules,
            });
            if let Some(model) = model {
                body["model"] = model;
            }
            self.request(
                Sent::Open(rules),
                Method::Post,
                "/api/session",
                &body,
                output,
            );
            return;
        }
        let Some(session) = launch.conversation.clone() else {
            self.breaks(Trouble::NoConversation, output);
            return;
        };
        self.go_on_in(&session, model, output);
    }

    /// The copy has all that comes before the message after the one at which it is cut.
    fn look_for_end(
        &mut self,
        told: &Value,
        mut next: Option<String>,
        model: Option<Value>,
        output: &mut Output,
    ) {
        let Purpose::Talk(talk) = &self.purpose else {
            return;
        };
        let Some(cut) = &talk.launch.cut else {
            return;
        };
        let page = told["data"].as_array().into_iter().flatten();
        for id in page.filter_map(|message| message["id"].as_str()) {
            if id == cut.at {
                let body = next.map_or_else(|| json!({}), |next| json!({ "before": next }));
                let path = at(&cut.conversation, "/fork");
                self.request(Sent::Copy(model), Method::Post, &path, &body, output);
                return;
            }
            next = Some(id.to_owned());
        }
        let more = told["cursor"]["next"].as_str();
        let Some(more) = more.filter(|_| told["data"][0].is_object()) else {
            let problem = format!("message not found: {}", cut.at);
            self.breaks(Trouble::Refused(problem), output);
            return;
        };
        let path = messages(&cut.conversation, Some(more));
        self.get(Sent::Messages { next, model }, &path, output);
    }

    /// In a conversation that is there already, with what holds now.
    fn go_on_in(&mut self, session: &str, model: Option<Value>, output: &mut Output) {
        let rules = self.rules_for(None, true);
        self.give_rules(session, &rules, output);
        let path = at(session, "");
        if let Some(model) = model {
            let body = json!({ "model": model });
            let path = format!("{path}/model");
            self.request(Sent::Model, Method::Post, &path, &body, output);
        }
        self.get(Sent::Open(rules), &path, output);
    }

    /// What holds now for an agent of OpenCode, or for the default one. `is_own` is whether it works
    /// in the conversation of the user and not in that of a subagent.
    fn rules_for(&self, agent: Option<&str>, is_own: bool) -> Value {
        let Purpose::Talk(talk) = &self.purpose else {
            return Value::Null;
        };
        // OpenCode goes by the names that paths have, not by where links lead.
        let named = talk.launch.bot.iter().flat_map(|bot| &bot.locked);
        let locked = named.chain(talk.places.locked_folders());
        let fixed = Fixed {
            no_edits: self.no_edits,
            locked: locked.map(|folder| &**folder).collect(),
            tools: talk.server.as_ref().map(|server| (&*server.name, is_own)),
        };
        let named = self.agents.iter().find(|(id, _)| Some(&**id) == agent);
        let agent = named.or(self.agents.first());
        let of_agent = agent.map_or(&[][..], |(_, rules)| rules);
        rules(talk.launch.mode, of_agent, &fixed)
    }

    /// Has each conversation get the rules that it should have now.
    fn keep_rules(&mut self, output: &mut Output) {
        let mut changed = Vec::new();
        for (session, given) in &self.given {
            let is_own = self.session.as_ref() == Some(session);
            let rules = self.rules_for(given.agent.as_deref(), is_own);
            if rules != given.rules {
                changed.push((session.clone(), rules));
            }
        }
        for (session, rules) in changed {
            self.give_rules(&session, &rules, output);
            if let Some(given) = self.given.get_mut(&session) {
                given.rules = rules;
            }
        }
    }

    fn give_rules(&mut self, session: &str, rules: &Value, output: &mut Output) {
        let sent = Sent::Rules(session.to_owned());
        let body = json!({ "permissions": rules });
        self.request(sent, Method::Patch, &at(session, ""), &body, output);
    }

    fn opened(&mut self, told: &Value, rules: &Value, output: &mut Output) {
        let Some(session) = told["id"].as_str() else {
            self.breaks(Trouble::Refused("no session".to_owned()), output);
            return;
        };
        if told["permissions"] != *rules {
            let problem = format!("permissions: {}", told["permissions"]);
            self.breaks(Trouble::Refused(problem), output);
            return;
        }
        self.session = Some(session.to_owned());
        self.stage = Stage::Open;
        if !self.is_copy() {
            self.tell_it_began(output);
        }
        self.uses(&told["model"], output);
        self.has_rules(session, told, output);
        self.give_instructions(output);
        self.go_on(output);
        self.ask_for_limits(output);
    }

    /// The launch begins with a copy of another conversation.
    fn is_copy(&self) -> bool {
        let Purpose::Talk(talk) = &self.purpose else {
            return false;
        };
        talk.launch.cut.is_some() && !talk.launch.resume
    }

    fn tell_it_began(&mut self, output: &mut Output) {
        if !std::mem::replace(&mut self.is_known, true) {
            output.events.push(Event::Ready {
                conversation: self.session.clone(),
            });
        }
    }

    /// The conversation keeps them. The same ones again change nothing.
    fn give_instructions(&mut self, output: &mut Output) {
        let Purpose::Talk(talk) = &self.purpose else {
            return;
        };
        let introduction = talk.server.as_ref().and_then(Server::introduction);
        let all = [
            (INSTRUCTIONS, talk.launch.instructions(None)),
            (TOOLS, introduction),
        ];
        let is_new = !talk.launch.resume && !self.is_copy();
        for (key, text) in all {
            let (method, body) = match text {
                Some(text) => (Method::Put, json!({ "value": text })),
                None if is_new => continue,
                None => (Method::Delete, Value::Null),
            };
            let session = escaped(self.session.as_deref().unwrap_or_default());
            let path = format!("/api/experimental/session/{session}/instructions/entries/{key}");
            self.request(Sent::Instructions, method, &path, &body, output);
        }
    }

    /// The conversation does not tell them. Nothing waits for the answer.
    fn ask_for_limits(&mut self, output: &mut Output) {
        let path = self.in_folder("/api/model");
        self.get(Sent::Limits, &path, output);
    }

    /// Only if the model takes from it.
    fn ask_for_allowance(&mut self, output: &mut Output) {
        let provider = self.using.as_ref().and_then(|model| model.split_once('/'));
        if provider.is_some_and(|(provider, _)| provider == GO) {
            let path = self.in_folder("/api/experimental/usage/limits");
            self.get(Sent::Allowance, &path, output);
        }
    }

    fn allowance_told(&mut self, go: &Value, output: &mut Output) {
        self.end_at_limit(quota::opencode_go_reset(go), output);
        let windows = quota::opencode_go(go);
        if !windows.is_empty() {
            let path = self.in_folder("/api/provider");
            self.get(Sent::Payers(windows), &path, output);
        }
    }

    /// Ends the turn that waited for this, if one did.
    fn end_at_limit(&mut self, resets_at: Option<i64>, output: &mut Output) {
        let Some(text) = self.limited.take() else {
            return;
        };
        let how = match resets_at {
            _ if self.stopping => TurnEnd::Interrupted,
            Some(resets_at) => TurnEnd::Limited { resets_at, text },
            None => TurnEnd::Failed(text),
        };
        self.ends(how, output);
    }

    /// `at` is when it was told, in milliseconds.
    fn fails(&mut self, error: &Value, at: Option<i64>, output: &mut Output) {
        if !self.works {
            return;
        }
        let text = error["message"].as_str().unwrap_or("no reason").to_owned();
        let kind = error["type"].as_str().unwrap_or_default();
        if !LIMITS.contains(&kind) {
            self.ends(TurnEnd::Failed(text), output);
            return;
        }
        self.limited = Some(text);
        let wait = error["retryAfterMs"].as_i64();
        let reset = at.zip(wait).map(|(at, wait)| at.saturating_add(wait));
        if reset.is_none() && kind == "provider.go-limit" {
            self.ask_for_allowance(output);
            if self
                .sent
                .values()
                .any(|sent| matches!(sent, Sent::Allowance))
            {
                return;
            }
        }
        // Not before it: the limit would be met again.
        self.end_at_limit(reset.map(|at| at / 1000 + 1), output);
    }

    fn goes_on(&mut self, output: &mut Output) {
        if std::mem::take(&mut self.retries) {
            output.events.push(Event::Retries(None));
        }
    }

    fn tell_context(&mut self, output: &mut Output) {
        let limit = self.using.as_ref().and_then(|model| self.limits.get(model));
        let context = Context::of(self.used, limit.copied());
        if context.is_some() && self.context != context {
            self.context = context;
            output.events.extend(context.map(Event::Context));
        }
    }

    /// `told` has the agent and the rules of a conversation, as far as they are known.
    fn has_rules(&mut self, session: &str, told: &Value, output: &mut Output) {
        let given = Given {
            agent: told["agent"].as_str().map(str::to_owned),
            rules: told["permissions"].clone(),
        };
        self.given.insert(session.to_owned(), given);
        self.keep_rules(output);
    }

    fn uses(&mut self, model: &Value, output: &mut Output) {
        let model = reference(model);
        if model.is_some() && self.using != model {
            self.using.clone_from(&model);
            output.events.extend(model.map(Event::Using));
        }
    }

    fn own(&self, rest: &str) -> String {
        at(self.session.as_deref().unwrap_or_default(), rest)
    }

    /// Says what is held, if it can be said now.
    fn go_on(&mut self, output: &mut Output) {
        if self.stage != Stage::Open || self.stopping {
            return;
        }
        let path = self.own("/prompt");
        for body in std::mem::take(&mut self.held) {
            self.halted = false;
            self.waking = None;
            self.said = true;
            self.request(Sent::Prompt, Method::Post, &path, &body, output);
        }
    }

    /// The server has yet to say whether it takes a message.
    fn is_saying(&self) -> bool {
        self.sent.values().any(|sent| matches!(sent, Sent::Prompt))
    }

    fn taken(&mut self, told: &Value, output: &mut Output) {
        let id = told["id"].as_str().unwrap_or_default().to_owned();
        let is_heard = self.early.remove(&id);
        if !self.is_saying() {
            self.early.clear();
        }
        if self.stopping {
            if !is_heard {
                self.take_back(&id, output);
            }
            if !self.works && !self.is_saying() {
                self.stop(output);
            }
        } else if !is_heard {
            self.queued.insert(id);
        } else if !self.works && self.onward() == Onward::Nothing {
            self.settles(output);
        }
    }

    fn take_back(&mut self, message: &str, output: &mut Output) {
        let path = self.own(&format!("/inbox/{}", escaped(message)));
        self.request(Sent::Other, Method::Delete, &path, &Value::Null, output);
    }

    fn stop(&mut self, output: &mut Output) {
        let path = self.own("/interrupt");
        self.request(Sent::Stop, Method::Post, &path, &Value::Null, output);
    }

    /// There was nothing to stop. If a turn was known to run, its end is about to be told.
    fn nothing_ran(&mut self, output: &mut Output) {
        if self.stopping && !self.works && !self.is_saying() {
            self.end_turn(TurnEnd::Interrupted, output);
        }
    }

    fn begins(&mut self, output: &mut Output) {
        if std::mem::replace(&mut self.works, true) {
            return;
        }
        self.waking = None;
        self.last = None;
        self.said = true;
        self.tell_it_began(output);
        output.events.push(Event::TurnStarted);
        // Also what a subagent reports of the stop does not set it to work again.
        if self.stopping || self.halted {
            self.stopping = true;
            self.stop(output);
        }
    }

    fn ends(&mut self, how: TurnEnd, output: &mut Output) {
        if !self.works {
            return;
        }
        let how = match (self.failure.take(), how) {
            (Some(failure), TurnEnd::Done) => TurnEnd::Failed(failure),
            (_, how) => how,
        };
        self.forget_waiting(None, output);
        self.end_turn(how, output);
    }

    fn end_turn(&mut self, how: TurnEnd, output: &mut Output) {
        self.end_text(output);
        self.goes_on(output);
        self.works = false;
        for job in self.jobs.values_mut() {
            job.is_of_turn = false;
        }
        let last = Last::of(self.last.take(), self.said);
        self.said = self.is_saying() || !self.queued.is_empty();
        self.stopping = false;
        output.events.extend([
            Event::Spent(self.spent.take()),
            Event::TurnEnded { how, last },
        ]);
        self.ask_for_allowance(output);
        self.go_on(output);
    }

    fn settles(&mut self, output: &mut Output) {
        let spent = self.spent.take();
        output
            .events
            .extend(spent.map(|spent| Event::Spent(Some(spent))));
        output.events.push(Event::Settled);
    }

    fn end_text(&mut self, output: &mut Output) {
        if self.speaking.take().is_some() {
            output.events.push(Event::TextEnd);
        }
    }

    /// The server drops what a conversation asked when its turn ends. `None` is the own one.
    fn forget_waiting(&mut self, session: Option<&str>, output: &mut Output) {
        let session = session.or(self.session.as_deref()).map(str::to_owned);
        let gone = self
            .waiting
            .extract_if(|_, waiting| Some(&waiting.session) == session.as_ref());
        let gone = gone.map(|(id, _)| Event::Withdrawn { id });
        output.events.extend(gone);
    }

    /// A command or the like began, goes on or is over in the background.
    fn job(&mut self, told: &Value, output: &mut Output) {
        let (Some(id), Some(session)) = (told["id"].as_str(), told["sessionID"].as_str()) else {
            return;
        };
        // Those are told in their own conversations too.
        if told["kind"] == "subagent" {
            return;
        }
        if told["status"] != "running" {
            self.jobs.remove(id);
        } else if !self.jobs.contains_key(id) {
            let job = Job {
                session: session.to_owned(),
                is_of_turn: self.works,
            };
            self.jobs.insert(id.to_owned(), job);
            if self.stopping || self.halted {
                self.cancel(id, output);
            }
        }
    }

    /// Without `quiet` what came of it would begin another turn.
    fn cancel(&mut self, job: &str, output: &mut Output) {
        let path = format!("/api/experimental/job/{}/cancel?quiet=true", escaped(job));
        self.request(Sent::Other, Method::Post, &path, &Value::Null, output);
    }

    fn event(&mut self, kind: &str, data: &Value, at: Option<i64>, output: &mut Output) {
        if let Purpose::Look { is_waiting } = self.purpose {
            if kind == "model.updated" && is_waiting && self.sent.is_empty() {
                self.get(Sent::Models, "/api/model", output);
            }
            return;
        }
        if matches!(self.purpose, Purpose::Try(_)) {
            return;
        }
        match kind {
            "agent.updated" => return self.ask_for_agents(false, output),
            // Also some time after the server has started.
            "model.updated" if self.stage == Stage::Open => return self.ask_for_limits(output),
            "permission.asked" => return self.asked(data, output),
            "experimental.job.updated" => return self.job(&data["info"], output),
            "form.created" => return self.form(&data["form"], output),
            "permission.replied" => return self.withdraw(&data["requestID"], output),
            "form.replied" | "form.cancelled" => return self.withdraw(&data["id"], output),
            _ => {}
        }
        let Some(session) = data["sessionID"].as_str() else {
            return;
        };
        let is_own = self.session.as_deref() == Some(session);
        match kind {
            "session.step.ended" | "session.step.failed" => {
                let tokens = tokens(&data["tokens"]);
                self.spend(tokens);
                // The next request has all of these. One that failed early has none.
                let took = tokens.map(|tokens| tokens.fresh() + tokens.cache_read);
                let took = took.filter(|took| *took > 0);
                if is_own && took.is_some() {
                    self.used = took;
                    self.tell_context(output);
                }
            }
            "session.compaction.ended" | "session.compaction.failed" => {
                self.spend(tokens(&data["tokens"]));
                if is_own && kind == "session.compaction.ended" {
                    (self.used, self.context) = (None, None);
                    output.events.push(Event::Compacted);
                }
            }
            _ if kind.starts_with("session.tool.") => {
                self.call(kind, session, is_own, data, output);
            }
            _ if !is_own => self.other(kind, session, data, output),
            "session.execution.started" => self.begins(output),
            "session.execution.succeeded" => self.ends(TurnEnd::Done, output),
            "session.execution.interrupted" => self.ends(TurnEnd::Interrupted, output),
            "session.execution.failed" => self.fails(&data["error"], at, output),
            "session.retry.scheduled" => {
                if let Some(at) = data["at"].as_i64() {
                    let reason = data["error"]["message"].as_str().unwrap_or_default();
                    self.retries = true;
                    output.events.push(Event::Retries(Some(Retry {
                        at: at / 1000,
                        reason: reason.to_owned(),
                    })));
                }
            }
            "session.inbox.delivered" | "session.inbox.cancelled" => {
                let id = data["inboxID"].as_str().unwrap_or_default();
                if !self.queued.remove(id) {
                    if self.is_saying() {
                        self.early.insert(id.to_owned());
                    }
                } else if kind == "session.inbox.cancelled"
                    && !self.works
                    && self.onward() == Onward::Nothing
                {
                    self.settles(output);
                }
            }
            "session.step.started" => {
                self.goes_on(output);
                self.uses(&data["model"], output);
                self.last = data["assistantMessageID"].as_str().map(str::to_owned);
            }
            "session.text.delta" => {
                if let Some(text) = data["delta"].as_str() {
                    self.say(&piece(data), text, output);
                }
            }
            "session.text.ended" => {
                let (piece, text) = (piece(data), data["text"].as_str().unwrap_or_default());
                if self.speaking.as_ref() != Some(&piece) && !text.is_empty() {
                    self.say(&piece, text, output);
                }
                self.end_text(output);
            }
            "session.renamed" => {
                let title = data["title"].as_str().map(str::to_owned);
                output.events.extend(title.map(Event::Titled));
            }
            _ => {}
        }
    }

    fn say(&mut self, piece: &str, text: &str, output: &mut Output) {
        if self.speaking.as_deref().is_some_and(|other| other != piece) {
            self.end_text(output);
        }
        self.speaking = Some(piece.to_owned());
        output.events.push(Event::Text(text.to_owned()));
    }

    fn spend(&mut self, tokens: Option<Tokens>) {
        if let Some(tokens) = tokens {
            self.spent = Some(self.spent.unwrap_or_default() + tokens);
        }
    }

    fn call(&mut self, kind: &str, session: &str, is_own: bool, data: &Value, output: &mut Output) {
        let Some(id) = data["id"].as_str() else {
            return;
        };
        let key = (session.to_owned(), id.to_owned());
        match kind {
            "session.tool.input.started" => {
                let name = data["name"].as_str().unwrap_or_default().to_owned();
                // What comes of those arrives through the relay.
                if self.is_of_app(&name) {
                    return;
                }
                self.moves |= name == "cd";
                let call = Call {
                    name,
                    input: Value::Null,
                    is_shown: false,
                };
                self.calls.insert(key, call);
            }
            "session.tool.called" => {
                if let Some(call) = self.calls.get_mut(&key) {
                    call.input = data["input"].clone();
                }
                if is_own {
                    self.show(&key, output);
                }
            }
            "session.tool.success" | "session.tool.failed" => {
                if is_own {
                    self.show(&key, output);
                }
                let Some(call) = self.calls.remove(&key) else {
                    return;
                };
                let (failed, detail) = call.outcome(data);
                let edited_bot = self.edited_bot(&call, data);
                if is_own {
                    let id = key.1;
                    output
                        .events
                        .push(Event::ToolFinished { id, failed, detail });
                }
                if let Some(path) = edited_bot {
                    self.breaks(Trouble::EditedBot(path), output);
                }
            }
            _ => {}
        }
    }

    /// The call is of one of the app's tools.
    fn is_of_app(&self, tool: &str) -> bool {
        let rest = self
            .server()
            .and_then(|server| tool.strip_prefix(&*server.name));
        rest.is_some_and(|rest| rest.starts_with('_'))
    }

    /// A file of the bot that the call changed, although the rules keep it from that: a link may
    /// have led there.
    fn edited_bot(&self, call: &Call, told: &Value) -> Option<String> {
        let Purpose::Talk(talk) = &self.purpose else {
            return None;
        };
        if call.kind() != ToolKind::Edit || !told["error"].is_null() {
            return None;
        }
        let files = told["metadata"]["files"].as_array().into_iter().flatten();
        let named = files.filter_map(|file| file["file"].as_str());
        let paths: Vec<&Path> = named
            .chain(call.input["path"].as_str())
            .map(Path::new)
            .collect();
        talk.places.locked(&paths)
    }

    fn show(&mut self, key: &(String, String), output: &mut Output) {
        let Some(call) = self.calls.get_mut(key) else {
            return;
        };
        if std::mem::replace(&mut call.is_shown, true) {
            return;
        }
        let started = Event::ToolStarted {
            id: key.1.clone(),
            name: call.name.clone(),
            kind: call.kind(),
            detail: call.detail(),
        };
        self.end_text(output);
        output.events.push(started);
    }

    /// Something of a subagent. No other conversations run on this server.
    fn other(&mut self, kind: &str, session: &str, data: &Value, output: &mut Output) {
        match kind {
            "session.created" if data["parentID"].is_string() => {
                self.others.insert(session.to_owned(), false);
                self.has_rules(session, data, output);
            }
            "session.execution.started" => {
                // It may be from before this process, with the rules of then.
                self.others.insert(session.to_owned(), !self.halted);
                if !self.given.contains_key(session) {
                    self.has_rules(session, &Value::Null, output);
                }
                if self.halted {
                    self.stop_other(session, output);
                }
            }
            "session.execution.succeeded"
            | "session.execution.failed"
            | "session.execution.interrupted" => {
                self.forget_waiting(Some(session), output);
                let worked = self.others.insert(session.to_owned(), false) == Some(true);
                if worked && !self.works && self.onward() == Onward::Nothing {
                    self.waking = Some(self.number());
                }
            }
            _ => {}
        }
    }

    fn stop_other(&mut self, session: &str, output: &mut Output) {
        let path = at(session, "/interrupt");
        self.request(Sent::Other, Method::Post, &path, &Value::Null, output);
    }

    fn withdraw(&mut self, id: &Value, output: &mut Output) {
        let id = id.as_str().unwrap_or_default();
        if self.waiting.remove(id).is_some() {
            output.events.push(Event::Withdrawn { id: id.to_owned() });
        }
    }

    /// It waits for a permission. What cannot be shown to the user for what it is, is refused.
    fn asked(&mut self, told: &Value, output: &mut Output) {
        let Purpose::Talk(talk) = &self.purpose else {
            return;
        };
        let (Some(id), Some(session)) = (told["id"].as_str(), told["sessionID"].as_str()) else {
            return;
        };
        if self.stopping || self.halted {
            self.reply(session, id, Err(None), output);
            return;
        }
        let call = told["source"]["id"].as_str();
        let call = call.and_then(|call| self.calls.get(&(session.to_owned(), call.to_owned())));
        let Some(asks) = Request::read(told, call) else {
            self.reply(session, id, Err(Some(NOT_SHOWN)), output);
            return;
        };
        let paths: Vec<&Path> = asks.resources.iter().map(Path::new).collect();
        if asks.action == "edit" {
            // The rules may have come too late for this one.
            let refusal = if self.no_edits {
                Some(REFUSED)
            } else {
                talk.places.locked(&paths).map(|_| LOCKED)
            };
            if refusal.is_some() {
                self.reply(session, id, Err(refusal), output);
                return;
            }
        }
        let only_reads = call.is_some_and(Call::only_reads);
        if asks.action == "external_directory" && only_reads && !asks.is_required {
            let folders = asks
                .resources
                .iter()
                .map(|folder| Path::new(folder.strip_suffix("/*").unwrap_or(folder)));
            let folders: Vec<&Path> = folders.collect();
            if talk.places.are_readable(&folders) {
                self.reply(session, id, Ok(()), output);
                return;
            }
        }
        let always = if asks.is_required {
            None
        } else if asks.action == "edit" {
            // A colon can come after the name of another computer.
            let is_near = !self.moves && !asks.resources.iter().any(|path| path.contains(':'));
            (is_near && talk.places.are_open(&paths)).then_some(Always::Edits)
        } else {
            let command = call.filter(|call| call.kind() == ToolKind::Command);
            command.map(|call| Always::Same(asks.action.to_owned(), call.input.clone()))
        };
        let is_allowed = match &always {
            Some(Always::Edits) => self.edits || talk.launch.mode == Mode::AcceptEdits,
            Some(Always::Same(action, input)) => {
                let mut allowed = self.allowed.iter();
                allowed.any(|(known, before)| known == action && before == input)
            }
            None => false,
        };
        if is_allowed {
            self.reply(session, id, Ok(()), output);
            return;
        }
        let scope = always.as_ref().map(|always| match always {
            Always::Edits => Scope::Edits,
            Always::Same(..) => Scope::SameCommand,
        });
        output.events.push(Event::ApprovalRequested(Approval {
            id: id.to_owned(),
            tool: asks.action.to_owned(),
            kind: asks.kind,
            detail: asks.detail,
            text: asks.text,
            reason: asks.reason,
            session_scope: scope.into_iter().collect(),
        }));
        let waiting = Waiting {
            session: session.to_owned(),
            what: Asked::Permission { always },
        };
        self.waiting.insert(id.to_owned(), waiting);
    }

    /// Its own "always" would hold for the whole project and stay, so that is never answered.
    /// Without words a refusal stops the turn.
    fn reply(
        &mut self,
        session: &str,
        id: &str,
        verdict: Result<(), Option<&str>>,
        output: &mut Output,
    ) {
        let body = match verdict {
            Ok(()) => json!({ "decision": "once" }),
            Err(None) => json!({ "decision": "reject" }),
            Err(Some(words)) => json!({ "decision": "reject", "message": words }),
        };
        let path = at(session, &format!("/permission/{}/reply", escaped(id)));
        self.request(Sent::Other, Method::Post, &path, &body, output);
    }

    fn form(&mut self, told: &Value, output: &mut Output) {
        let (Some(id), Some(session)) = (told["id"].as_str(), told["sessionID"].as_str()) else {
            return;
        };
        let path = form_path(session, id);
        if self.stopping || self.halted {
            self.close_form(&path, None, output);
            return;
        }
        let Some((fields, questions)) = questions(told) else {
            self.close_form(&path, Some(NOT_ASKED), output);
            return;
        };
        let waiting = Waiting {
            session: session.to_owned(),
            what: Asked::Form(fields),
        };
        self.waiting.insert(id.to_owned(), waiting);
        let id = id.to_owned();
        output.events.push(Event::Asked(Inquiry { id, questions }));
    }

    /// Without words that stops the turn.
    fn close_form(&mut self, path: &str, words: Option<&str>, output: &mut Output) {
        let path = match words {
            Some(words) => format!("{path}?message={}", escaped(words)),
            None => path.to_owned(),
        };
        self.request(Sent::Other, Method::Delete, &path, &Value::Null, output);
    }
}

impl Connection for Talk {
    fn start(&mut self) -> Output {
        let mut output = Output::default();
        self.get(Sent::Hello, "/api/info", &mut output);
        output
    }

    fn handle(&mut self, message: &str) -> Output {
        let mut output = Output::default();
        if self.stage == Stage::Over {
            return output;
        }
        match heard(message) {
            Some(Heard::Answer { id, result }) => self.answered(id, result, &mut output),
            Some(Heard::Event { kind, data, at }) => self.event(&kind, &data, at, &mut output),
            None => {}
        }
        output
    }

    fn prompt(&mut self, material: Option<&str>, text: &str, images: &[Image]) -> Output {
        let mut output = Output::default();
        if self.stage == Stage::Over {
            return output;
        }
        let parts = material.into_iter().chain([text]);
        let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
        let files = images.iter().map(|image| {
            let uri = format!("data:{};base64,{}", image.kind, image.data);
            json!({ "uri": uri })
        });
        let files: Vec<Value> = files.collect();
        self.held.push(json!({
            "text": parts.join("\n\n"),
            "files": files,
            "delivery": "steer",
        }));
        self.go_on(&mut output);
        output
    }

    fn set_mode(&mut self, mode: Mode) -> Option<Output> {
        let mut output = Output::default();
        if let Purpose::Talk(talk) = &mut self.purpose {
            talk.launch.mode = mode;
        }
        self.keep_rules(&mut output);
        Some(output)
    }

    fn set_edits(&mut self, edits: Edits) -> Vec<String> {
        let mut output = Output::default();
        self.no_edits = edits == Edits::Refused;
        self.keep_rules(&mut output);
        output.send
    }

    fn onward(&self) -> Onward {
        let has_said = self.is_saying() || !self.queued.is_empty() || !self.held.is_empty();
        if self.works {
            Onward::Nothing
        } else if has_said || self.waking.is_some() {
            Onward::Turn
        } else if self.others.values().any(|works| *works) {
            Onward::Subagents
        } else {
            Onward::Nothing
        }
    }

    fn leaves_work(&self) -> bool {
        !self.jobs.is_empty()
    }

    fn is_as_before(&self) -> bool {
        !self.said
    }

    fn interrupt(&mut self) -> Output {
        let mut output = Output::default();
        self.held.clear();
        self.halted = true;
        self.waking = None;
        let waiting: Vec<(String, Waiting)> = self.waiting.drain().collect();
        for (id, Waiting { session, what }) in waiting {
            match what {
                Asked::Permission { .. } => self.reply(&session, &id, Err(None), &mut output),
                Asked::Form(_) => self.close_form(&form_path(&session, &id), None, &mut output),
            }
        }
        let queued = std::mem::take(&mut self.queued);
        for message in &queued {
            self.take_back(message, &mut output);
        }
        let of_others = |job: &Job| self.others.get(&job.session) == Some(&true);
        let jobs = self.jobs.iter();
        let jobs = jobs.filter(|(_, job)| job.is_of_turn || of_others(job));
        let jobs: Vec<String> = jobs.map(|(id, _)| id.clone()).collect();
        for job in jobs {
            self.cancel(&job, &mut output);
        }
        let others = self.others.iter_mut().filter(|(_, works)| **works);
        let others: Vec<String> = others
            .map(|(session, works)| {
                *works = false;
                session.clone()
            })
            .collect();
        for session in others {
            self.stop_other(&session, &mut output);
        }
        if self.works || !queued.is_empty() {
            self.stopping = true;
            self.stop(&mut output);
        } else if self.is_saying() {
            self.stopping = true;
        } else {
            self.end_turn(TurnEnd::Interrupted, &mut output);
        }
        output
    }

    fn answer(&mut self, id: &str, answer: &Answer) -> Output {
        let mut output = Output::default();
        let is_permission = |waiting: &Waiting| matches!(waiting.what, Asked::Permission { .. });
        if !self.waiting.get(id).is_some_and(is_permission) {
            return output;
        }
        let Some(Waiting { session, what }) = self.waiting.remove(id) else {
            return output;
        };
        if let (
            Answer::AllowForSession,
            Asked::Permission {
                always: Some(always),
            },
        ) = (answer, what)
        {
            match always {
                Always::Edits => self.edits = true,
                Always::Same(action, input) => self.allowed.push((action, input)),
            }
        }
        let verdict = match answer {
            Answer::Allow | Answer::AllowForSession => Ok(()),
            Answer::Deny => Err(Some(DENIED)),
        };
        self.reply(&session, id, verdict, &mut output);
        output
    }

    fn answer_questions(&mut self, id: &str, answers: Option<&[Reply]>) -> Output {
        let mut output = Output::default();
        let Some(Waiting { session, what }) = self.waiting.remove(id) else {
            return output;
        };
        let path = form_path(&session, id);
        match (what, answers) {
            (Asked::Form(fields), Some(answers)) => {
                let body = json!({ "answer": filled(&fields, answers) });
                let sent = Sent::Form(path.clone());
                let path = format!("{path}/reply");
                self.request(sent, Method::Post, &path, &body, &mut output);
            }
            (Asked::Form(_), None) => self.close_form(&path, Some(NOT_ANSWERED), &mut output),
            (Asked::Permission { .. }, _) => {
                self.reply(&session, id, Err(Some(DENIED)), &mut output);
            }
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
        if self.stage == Stage::Opening {
            let step = self.sent.keys().next().map(|step| (*step, STEP_LIMIT));
            let is_waiting = matches!(self.purpose, Purpose::Look { is_waiting: true });
            return step.or(is_waiting.then_some((MODELS, MODELS_LIMIT)));
        }
        let mut sent = self.sent.iter();
        let allowance = sent.find(|(_, sent)| matches!(sent, Sent::Allowance));
        let allowance = allowance.filter(|_| self.limited.is_some());
        let awaited = allowance.map(|(id, _)| *id).or(self.waking);
        awaited.map(|number| (number, PATIENCE))
    }

    fn give_up(&mut self, awaited: u64) -> Output {
        let mut output = Output::default();
        if self.awaits().is_none_or(|(now, _)| now != awaited) {
            return output;
        }
        if self.limited.is_some() {
            self.sent.remove(&awaited);
            self.end_at_limit(None, &mut output);
        } else if self.waking.take().is_some() {
            self.settles(&mut output);
        } else {
            self.breaks(Trouble::NoAnswer, &mut output);
        }
        output
    }
}

/// Each token is in one of the counts.
fn tokens(told: &Value) -> Option<Tokens> {
    let count = |value: &Value| value.as_u64().unwrap_or_default();
    told.is_object().then(|| Tokens {
        input: count(&told["input"]),
        cache_written: count(&told["cache"]["write"]),
        cache_read: count(&told["cache"]["read"]),
        output: count(&told["output"]) + count(&told["reasoning"]),
    })
}

/// Of a list of models. The window also holds the answer, so the limit for what goes in counts if
/// that is less. One that is not known is missing or 0.
fn limits(told: &Value) -> HashMap<String, u64> {
    let models = told.as_array().into_iter().flatten().filter_map(|model| {
        let limits = [&model["limit"]["input"], &model["limit"]["context"]];
        let known = limits.into_iter().filter_map(Value::as_u64);
        let least = known.filter(|limit| *limit > 0).min()?;
        Some((reference(model)?, least))
    });
    models.collect()
}

/// The IDs and rules of a list of `Agent.Info`.
fn agents(told: &Value) -> Vec<(String, Vec<Value>)> {
    let agents = told.as_array().into_iter().flatten().filter_map(|agent| {
        let rules = agent["permissions"].as_array().cloned();
        Some((agent["id"].as_str()?.to_owned(), rules.unwrap_or_default()))
    });
    agents.collect()
}

fn at(session: &str, rest: &str) -> String {
    format!("/api/session/{}{rest}", escaped(session))
}

/// A page of them, the last one first.
fn messages(session: &str, page: Option<&str>) -> String {
    let which = match page {
        // It says the order too.
        Some(page) => format!("cursor={}", escaped(page)),
        None => "order=desc".to_owned(),
    };
    at(session, &format!("/message?limit={PAGE}&{which}"))
}

fn form_path(session: &str, form: &str) -> String {
    at(session, &format!("/form/{}", escaped(form)))
}

/// Tells one piece of text from the others.
fn piece(data: &Value) -> String {
    format!("{} {}", data["assistantMessageID"], data["ordinal"])
}

/// How a model is named here: `provider/model`.
fn reference(model: &Value) -> Option<String> {
    let (provider, id) = (model["providerID"].as_str()?, model["id"].as_str()?);
    Some(format!("{provider}/{id}"))
}

/// A `Model.Ref`
fn named(name: &str, effort: Option<&str>) -> Option<Value> {
    let (provider, id) = name.split_once('/')?;
    let mut model = json!({ "providerID": provider, "id": id });
    if let Some(effort) = effort {
        model["variant"] = json!(effort);
    }
    Some(model)
}

/// The same model can come from several providers, for which the user pays in different ways.
fn listed(model: &Value, providers: &Value) -> Option<Listed> {
    let id = reference(model)?;
    let mut providers = providers["data"].as_array().into_iter().flatten();
    let provider = providers.find(|provider| provider["id"] == model["providerID"]);
    let provider = provider.and_then(|provider| provider["name"].as_str());
    let provider = provider.or(model["providerID"].as_str())?;
    let name = model["name"].as_str().unwrap_or(&id);
    let variants = model["variants"].as_array().into_iter().flatten();
    let efforts = variants.filter_map(|variant| {
        let id = variant["id"].as_str()?;
        Some(Effort {
            id: id.to_owned(),
            name: capitalized(id),
        })
    });
    Some(Listed {
        efforts: efforts.collect(),
        model: Model {
            name: format!("{name} ({provider})"),
            id,
        },
    })
}
