// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the session's agent has bots do: it calls a tool, the bot works on that in a process and a
//! conversation of its own, and its last words are what comes of the call. One bot works at a time.
//!
//! An agent may stop waiting before the bot is done. The bot then goes on, the session counts as
//! working, and what comes of it goes with the user's next message, once.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use redshift_agent::{Agent, Call, Event, Launch, Role, TurnEnd, Wanted};
use redshift_core::errand::{
    self, Errand, Given, Helper, MAX_ERRANDS, MAX_MINUTES, PROMPT, Record, pointed_at,
};
use redshift_core::id::new_id;
use redshift_core::schedule::BotRef;
use redshift_core::store::Whose;
use redshift_core::timeline::{Item, Notice, errands};
use redshift_core::workspace::{Activity, Mode, Outcome};

use super::bots::{Asked, At, copy_of, launch_as, refuses_auto};
use super::{
    Exchange, Live, Prompt, Running, State, go_on_soon, now, refresh_soon, report_error, with,
};
use crate::agent::{Heard, explain};
use crate::bots::{self, Home, Problem, Read};
use crate::changes;
use crate::cocoa::{after, on_main, short_time};
use crate::exchange::Taken;
use crate::process::Report;
use crate::snapshot;
use crate::swift_ui::Action;
use crate::swift_ui::contract::{ErrandsSnapshot, SidePanel};
use crate::work::spawn;

const LIMIT: Duration = Duration::from_secs(MAX_MINUTES * 60);
/// Between looks at whether the time is up while the bot waits for the user.
const RECHECK: Duration = Duration::from_secs(1);

/// For the agent.
const STILL_WORKS: &str = "The bot still works; this is no answer yet. Call `wait_for_bot` now to \
                           wait on, and do nothing else until it returns the answer.";
const NONE_WORKS: &str = "No bot works for you, and there is no answer that you did not get.";
const ONE_WORKS: &str = "A bot works for you already, and only one can at a time.";

/// The errands of a session while the app runs.
#[derive(Default)]
pub(crate) struct Errands {
    /// What is said on those that go on or that the user looks at.
    talks: HashMap<String, Talk>,
    run: Option<Run>,
    /// Those begun in this turn.
    count: usize,
    /// The one that the user chose to look at.
    chosen: Option<String>,
    /// Those told with a message that the agent may not have got.
    brought: Vec<String>,
    /// The turn that ended before the errand it began, and the tree of the folder before it.
    left: Option<(usize, String)>,
}

/// A bot's conversation.
struct Talk {
    exchange: Exchange,
    request: String,
    /// `None` until it is known.
    given: Option<Given>,
    /// The user looks at `given`.
    is_given_open: bool,
}

/// The errand that goes on.
struct Run {
    id: String,
    /// What the agent waits for.
    call: Option<Asked>,
    mode: Mode,
    began: Instant,
    /// How long it waited for the user, and since when it does again.
    waited: Duration,
    waits: Option<Instant>,
}

impl Run {
    fn worked(&self) -> Duration {
        let waits = self.waits.map_or(Duration::ZERO, |since| since.elapsed());
        self.began.elapsed().saturating_sub(self.waited + waits)
    }

    fn wait(&mut self, waits: bool) {
        if waits {
            self.waits.get_or_insert_with(Instant::now);
        } else if let Some(since) = self.waits.take() {
            self.waited += since.elapsed();
        }
    }
}

impl Talk {
    fn of(record: Record) -> Self {
        Self {
            exchange: Exchange::of(record.items),
            request: record.request,
            given: Some(record.given),
            is_given_open: false,
        }
    }

    fn record(&self) -> Record {
        Record {
            request: self.request.clone(),
            given: self.given.clone().unwrap_or_default(),
            items: self.exchange.timeline.items().to_vec(),
            talk: None,
        }
    }
}

impl Errands {
    pub(crate) fn is_running(&self) -> bool {
        self.run.is_some()
    }

    /// The bot that works now, if it has begun.
    pub(crate) fn exchange(&self) -> Option<(&str, &Exchange)> {
        let id = &*self.run.as_ref()?.id;
        Some((id, &self.talks.get(id)?.exchange))
    }

    pub(crate) fn needs_user(&self) -> bool {
        self.exchange()
            .is_some_and(|(_, exchange)| exchange.needs_user())
    }

    /// Keeps the changes of the turn that ended at `turn` for when the bot is done, as it may still
    /// change files. Returns `before` if none works.
    pub(super) fn hold_turn(&mut self, turn: usize, before: String) -> Option<String> {
        if self.run.is_none() {
            return Some(before);
        }
        self.left = Some((turn, before));
        None
    }
}

impl State {
    pub(super) fn perform_errand(&mut self, action: Action) {
        match action {
            Action::ShowErrand { session, errand } => {
                if let Some(live) = self.lives.get_mut(&session) {
                    live.errands.chosen = Some(errand);
                }
            }
            Action::ShowGiven {
                session,
                errand,
                on,
            } => {
                let live = self.lives.get_mut(&session);
                if let Some(talk) = live.and_then(|live| live.errands.talks.get_mut(&errand)) {
                    talk.is_given_open = on;
                }
            }
            _ => {}
        }
    }

    pub(super) fn errand(&self, session: &str, id: &str) -> Option<&Errand> {
        let live = self.lives.get(session)?;
        live.exchange
            .timeline
            .errands()
            .find(|errand| errand.id == id)
    }

    /// The conversation of the session's agent, or of the bot on an errand.
    pub(super) fn exchange_mut(
        &mut self,
        session: &str,
        errand: Option<&str>,
    ) -> Option<&mut Exchange> {
        let live = self.lives.get_mut(session)?;
        match errand {
            Some(id) => Some(&mut live.errands.talks.get_mut(id)?.exchange),
            None => Some(&mut live.exchange),
        }
    }

    /// The agent uses `ask_bot`.
    pub(super) fn ask_bot(&mut self, session: &str, call: String, bot: &str, request: String) {
        let Some(call) = self.asked(session, call) else {
            return;
        };
        match self.can_ask(session, bot, &request) {
            Ok(helper) => self.begin_errand(session, call, helper, request),
            Err(reason) => self.answer_call(&call, Err(&reason)),
        }
    }

    fn asked(&self, session: &str, call: String) -> Option<Asked> {
        let agent = self.lives.get(session)?.exchange.agent.as_ref()?;
        Some(Asked {
            session: session.to_owned(),
            errand: None,
            serial: agent.serial,
            call,
        })
    }

    /// The bot that is meant, or why it cannot be asked, for the agent.
    fn can_ask(&self, session: &str, bot: &str, request: &str) -> Result<Helper, String> {
        let live = self.lives.get(session).ok_or(NONE_WORKS)?;
        let known = pointed_at(live.exchange.timeline.items());
        let named = bot.trim().trim_start_matches('@');
        let Some((_, helper)) = known.iter().find(|(name, _)| name == named) else {
            let quoted: Vec<String> = known
                .iter()
                .map(|(name, _)| format!("\"{name}\""))
                .collect();
            let all = if quoted.is_empty() {
                "none".to_owned()
            } else {
                quoted.join(", ")
            };
            return Err(format!(
                "You can only ask bots that the user pointed at with @ in this conversation, and \
                 \"{named}\" is none of them. They are: {all}."
            ));
        };
        if request.trim().is_empty() {
            return Err("The request is empty.".to_owned());
        }
        if live.errands.is_running() {
            return Err(ONE_WORKS.to_owned());
        }
        if live.errands.count >= MAX_ERRANDS {
            return Err(format!(
                "You asked bots {MAX_ERRANDS} times in this turn, which is as often as you can. \
                 Go on without them, or let the user decide."
            ));
        }
        Ok((*helper).clone())
    }

    fn begin_errand(&mut self, session: &str, call: Asked, helper: Helper, request: String) {
        let mode = self.errand_mode(session);
        let known = self.known(session);
        let (Some(folder), Some(entry)) = (self.folder(session), self.workspace.session(session))
        else {
            return;
        };
        let home = match &helper.bot {
            BotRef::Own(_) => None,
            BotRef::Project(bot) => {
                let project = self.workspace.project(&entry.project);
                project.map(|project| (Home::Project(project.path.clone()), bot.clone()))
            }
        };
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let id = new_id();
        live.exchange.timeline.push(Item::Errand(Errand {
            id: id.clone(),
            helper: Some(helper),
            worker: None,
            state: errand::State::Running,
            began: now(),
            seconds: 0,
            remembered: 0,
            is_owed: false,
            is_sent: false,
        }));
        live.errands.count += 1;
        live.errands.talks.insert(
            id.clone(),
            Talk {
                given: None,
                ..Talk::of(Record {
                    request,
                    ..Record::default()
                })
            },
        );
        live.errands.run = Some(Run {
            id: id.clone(),
            call: None,
            mode,
            began: Instant::now(),
            waited: Duration::ZERO,
            waits: None,
        });
        self.wait_for(session, call);
        self.save_items(session);
        self.save_errand(session, &id);
        watch_time(session.to_owned(), id.clone(), LIMIT);
        let owner = session.to_owned();
        spawn(move || {
            let read = home.map(|(home, bot)| bots::read(&home, &bot));
            let given = changes::given(&folder, &known);
            on_main(move || {
                with(|state| state.errand_ready(&owner, &id, read, given));
                refresh_soon();
            });
        });
    }

    /// The agent waits for the bot, as long as it can.
    fn wait_for(&mut self, session: &str, call: Asked) {
        let agent = self.agent_of(session);
        let patience = agent.and_then(|agent| agent.abilities().tool_patience);
        let live = self.lives.get_mut(session);
        let Some(run) = live.and_then(|live| live.errands.run.as_mut()) else {
            return;
        };
        let (owner, id) = (session.to_owned(), call.call.clone());
        let before = run.call.replace(call);
        if let Some(patience) = patience {
            after(patience.as_secs_f64(), move || {
                with(|state| state.wait_no_longer(&owner, &id));
            });
        }
        if let Some(before) = before {
            self.answer_call(&before, Ok(STILL_WORKS));
        }
    }

    fn wait_no_longer(&mut self, session: &str, call: &str) {
        let run = self.lives.get_mut(session);
        let run = run.and_then(|live| live.errands.run.as_mut());
        let call = run.and_then(|run| run.call.take_if(|waits| waits.call == call));
        if let Some(call) = call {
            self.answer_call(&call, Ok(STILL_WORKS));
        }
    }

    /// The agent uses `wait_for_bot`.
    pub(super) fn wait_for_bot(&mut self, session: &str, call: String) {
        let Some(call) = self.asked(session, call) else {
            return;
        };
        let Some(live) = self.lives.get(session) else {
            return;
        };
        if live.errands.is_running() {
            self.wait_for(session, call);
            return;
        }
        let owed = live
            .exchange
            .timeline
            .errands()
            .find(|errand| errand.is_owed);
        match owed.map(|errand| errand.id.clone()) {
            Some(id) => self.tell_result(session, &id, &call),
            None => self.answer_call(&call, Err(NONE_WORKS)),
        }
    }

    /// The agent waits no more for what comes of the call.
    pub(super) fn withdraw_errand_call(&mut self, session: &str, call: &str) {
        let live = self.lives.get_mut(session);
        if let Some(run) = live.and_then(|live| live.errands.run.as_mut()) {
            run.call.take_if(|waits| waits.call == call);
        }
    }

    /// As the session, but never without limits, as nobody watches the bot.
    fn errand_mode(&self, session: &str) -> Mode {
        let mode = self.workspace.session(session).map(|entry| entry.mode);
        let mode = mode.unwrap_or(Mode::Ask).min(Mode::Auto);
        let refuses = |agent: &dyn Agent| {
            let folder = self.folder(session);
            folder.is_some_and(|folder| refuses_auto(agent, &folder))
        };
        if mode == Mode::Auto && self.agent_of(session).is_some_and(refuses) {
            return Mode::AcceptEdits;
        }
        mode
    }

    /// A stricter mode of the session holds for the bot at once, a looser one from the next errand
    /// on.
    pub(super) fn tighten_errand(&mut self, session: &str) {
        let mode = self.errand_mode(session);
        let live = self.lives.get_mut(session);
        let Some(run) = live.and_then(|live| live.errands.run.as_mut()) else {
            return;
        };
        if mode < run.mode {
            run.mode = mode;
            let id = run.id.clone();
            self.tell_agent(session, Some(&id), |agent| agent.set_mode(mode));
        }
    }

    fn runs(&self, session: &str, id: &str) -> bool {
        let run = self.lives.get(session);
        let run = run.and_then(|live| live.errands.run.as_ref());
        run.is_some_and(|run| run.id == id)
    }

    fn errand_ready(
        &mut self,
        session: &str,
        id: &str,
        read: Option<Result<Read, Problem>>,
        given: Given,
    ) {
        if !self.runs(session, id) {
            return;
        }
        let live = self.lives.get_mut(session);
        if let Some(talk) = live.and_then(|live| live.errands.talks.get_mut(id)) {
            talk.given = Some(given);
        }
        if let Err(error) = self.start_errand(session, id, read) {
            let notice = Notice::failed(error.to_string());
            self.end_errand(session, errand::State::Failed, Some(notice));
        }
        self.save_errand(session, id);
    }

    fn start_errand(
        &mut self,
        session: &str,
        id: &str,
        read: Option<Result<Read, Problem>>,
    ) -> std::io::Result<()> {
        let gone = || std::io::Error::other("the session is gone");
        let agent = self.agent_of(session).ok_or_else(gone)?;
        let entry = self.workspace.session(session).ok_or_else(gone)?;
        let folder = self.folder(session).ok_or_else(gone)?;
        let live = self.lives.get(session).ok_or_else(gone)?;
        let run = live.errands.run.as_ref().ok_or_else(gone)?;
        let talk = live.errands.talks.get(id).ok_or_else(gone)?;
        let errand = self.errand(session, id).ok_or_else(gone)?;
        let helper = errand.helper.as_ref().ok_or_else(gone)?;
        let whose = Whose::Errand { session, id };
        let copy;
        let bot = match &helper.bot {
            BotRef::Own(bot) => At::Own(bot),
            BotRef::Project(bot) => {
                let read = read.ok_or_else(gone)?;
                let read = read.map_err(|problem| std::io::Error::other(problem.text()))?;
                let project = self.workspace.project(&entry.project).ok_or_else(gone)?;
                let agreed = project.bots.get(bot).and_then(|bot| bot.agreed.as_ref());
                if agreed != Some(&read.mark) {
                    let reason = tr!("errand-changed", bot = helper.name.clone());
                    return Err(std::io::Error::other(reason));
                }
                self.store.save_bot_files(whose, read.skill_files())?;
                copy = copy_of(bot, &read, &helper.look);
                At::Project {
                    bot: &copy,
                    copy: self.store.bot_folder(whose)?,
                    project: &project.path,
                }
            }
        };
        let Some(bot) = launch_as(agent, &bot)? else {
            let reason = tr!("errand-no-bot", bot = helper.name.clone());
            return Err(std::io::Error::other(reason));
        };
        let launch = Launch {
            conversation: entry.agent.new_conversation(),
            resume: false,
            cut: None,
            mode: run.mode,
            model: entry.model.clone(),
            effort: entry.effort.clone(),
            bot: Some(bot),
            role: Role::Errand,
        };
        let prompt = Prompt {
            material: Some(talk.record().briefing()),
            text: PROMPT.to_owned(),
            images: Vec::new(),
        };
        let log = self.store.log_file(whose)?;
        self.next_serial += 1;
        let serial = self.next_serial;
        let (owner, errand) = (session.to_owned(), id.to_owned());
        let (running, events) = Running::start(
            agent,
            serial,
            launch,
            session.to_owned(),
            folder,
            log,
            move |report| {
                with(|state| state.errand_reported(&owner, &errand, serial, report));
                refresh_soon();
            },
        )?;
        self.exchange_mut(session, Some(id)).ok_or_else(gone)?.agent = Some(running);
        for event in events {
            self.happened_on_errand(session, id, event);
        }
        self.tell_agent(session, Some(id), |agent| agent.say(&[prompt]));
        Ok(())
    }

    fn errand_reported(&mut self, session: &str, id: &str, serial: u64, report: Report) {
        let exchange = self.exchange_mut(session, Some(id));
        let agent = exchange.and_then(|exchange| exchange.agent.as_mut());
        let Some(agent) = agent.filter(|agent| agent.serial == serial) else {
            return;
        };
        match agent.hear(report) {
            Heard::Events(events) => {
                for event in events {
                    self.happened_on_errand(session, id, event);
                }
            }
            Heard::Gone(reason) | Heard::Unstarted(reason) => {
                self.end_errand(session, errand::State::Failed, Some(Notice::failed(reason)));
            }
        }
    }

    pub(super) fn happened_on_errand(&mut self, session: &str, id: &str, event: Event) {
        // What still comes after its end is of no interest.
        if !self.runs(session, id) {
            return;
        }
        let Some(exchange) = self.exchange_mut(session, Some(id)) else {
            return;
        };
        let taken = exchange.take(event);
        self.time_errand(session);
        self.save_talk_soon(session, Some(id));
        match taken {
            Taken::Quietly => {}
            Taken::Tool(kept) => {
                let whose = Whose::Errand { session, id };
                self.tool_ended(session, whose, kept);
            }
            Taken::Waits(alert) => self.call_user(session, alert),
            Taken::Not(event) => self.settle_errand(session, id, event),
        }
    }

    /// The time that the bot waits for the user does not count.
    pub(super) fn time_errand(&mut self, session: &str) {
        if let Some(live) = self.lives.get_mut(session) {
            let waits = live.errands.needs_user();
            if let Some(run) = &mut live.errands.run {
                run.wait(waits);
            }
        }
    }

    /// What is not about the bot's conversation.
    fn settle_errand(&mut self, session: &str, id: &str, event: Event) {
        match event {
            Event::Called(Call {
                id: call,
                wanted: Wanted::Remember(memo),
            }) => self.remember(session, Some(id), call, &memo),
            Event::Usage(usage) => self.learn_usage(session, usage),
            Event::Broken(trouble) => {
                let agent = self.agent_of(session);
                let text = agent.map_or_default(|agent| explain(agent, &trouble));
                self.end_errand(session, errand::State::Failed, Some(Notice::failed(text)));
            }
            Event::TurnEnded { how, .. } => {
                let (state, notice) = match how {
                    TurnEnd::Done => (errand::State::Done, None),
                    TurnEnd::Interrupted => (errand::State::Stopped, Some(Notice::Interrupted)),
                    TurnEnd::Failed(text) => (errand::State::Failed, Some(Notice::failed(text))),
                    TurnEnd::Limited { resets_at, .. } => (
                        errand::State::Limited,
                        Some(Notice::Failed {
                            text: tr!("errand-limit", time = short_time(resets_at)),
                            needs_setup: false,
                            at_limit: true,
                        }),
                    ),
                };
                self.end_errand(session, state, notice);
            }
            _ => {}
        }
    }

    /// Ends the errand that goes on, if one does, and tells the agent what came of it if it waits.
    /// Returns the thread that waits for the end of the bot's process.
    pub(super) fn end_errand(
        &mut self,
        session: &str,
        state: errand::State,
        notice: Option<Notice>,
    ) -> Option<JoinHandle<()>> {
        let live = self.lives.get_mut(session)?;
        let Run {
            id, call, began, ..
        } = live.errands.run.take()?;
        let seconds = began.elapsed().as_secs();
        let mut ended = None;
        if let Some(Talk { exchange, .. }) = live.errands.talks.get_mut(&id) {
            exchange.settle();
            exchange.timeline.end_turn(seconds, notice);
            ended = exchange.agent.take().and_then(Running::end);
        }
        if let Some(errand) = live.exchange.timeline.errand_mut(&id) {
            errand.state = state;
            errand.seconds = seconds;
            // The user who stops it does not want it to go on.
            errand.is_owed = state != errand::State::Stopped;
        }
        let left = live.errands.left.take();
        // Otherwise the end of the turn sees to it.
        let live_rests = live.working_since.is_none();
        self.save_errand(session, &id);
        let whose = Whose::Errand { session, id: &id };
        report_error("remove a bot's copy", self.store.save_bot_files(whose, &[]));
        self.save_items(session);
        if let Some(call) = call.filter(|_| state != errand::State::Stopped) {
            self.tell_result(session, &id, &call);
        }
        if let Some((turn, before)) = left {
            self.capture(session, turn, before);
        } else if live_rests {
            go_on_soon(session);
        }
        self.read_branches();
        self.read_publish(session);
        if self.workspace.selected.as_deref() == Some(session) {
            self.read_changes();
        }
        self.look_back(session);
        ended
    }

    /// Returns to the agent what came of the errand, unless it is another process by now.
    fn tell_result(&mut self, session: &str, id: &str, call: &Asked) {
        let agent = self.lives.get(session);
        let agent = agent.and_then(|live| live.exchange.agent.as_ref());
        if agent.is_none_or(|agent| agent.serial != call.serial) {
            return;
        }
        let Some(report) = self.report(session, id) else {
            return;
        };
        if let Some(errand) = self
            .lives
            .get_mut(session)
            .and_then(|live| live.exchange.timeline.errand_mut(id))
        {
            errand.is_owed = false;
        }
        self.save_items(session);
        self.answer_call(call, report.as_deref().map_err(|text| &**text));
    }

    fn report(&self, session: &str, id: &str) -> Option<Result<String, String>> {
        let errand = self.errand(session, id)?;
        let talk = self.lives.get(session)?.errands.talks.get(id);
        let record = talk.map_or_else(|| self.saved_errand(session, id), Talk::record);
        Some(errand.report(&record, self.folder(session).as_deref()))
    }

    fn saved_errand(&self, session: &str, id: &str) -> Record {
        report_error("read an errand", self.store.load_errand(session, id))
            .flatten()
            .unwrap_or_default()
    }

    /// What the agent does not know of its errands, to go with the user's message. That is on record
    /// before it is said, so it is never told twice.
    pub(super) fn bring_reports(&mut self, session: &str) -> Option<String> {
        let live = self.lives.get(session)?;
        let owed = live.exchange.timeline.errands();
        let owed: Vec<String> = owed
            .filter(|errand| errand.is_owed)
            .map(|errand| errand.id.clone())
            .collect();
        let reports: Vec<String> = owed
            .iter()
            .filter_map(|id| self.report(session, id))
            .map(|(Ok(text) | Err(text))| text)
            .collect();
        if reports.is_empty() {
            return None;
        }
        self.owe(session, &owed, false);
        let live = self.lives.get_mut(session)?;
        if let Err(error) = self
            .store
            .save_items(session, live.exchange.timeline.items())
        {
            eprintln!("redshift: what bots answered waits, as it could not be saved: {error}");
            self.owe(session, &owed, true);
            return None;
        }
        live.errands.brought = owed;
        Some(errand::late(&reports))
    }

    fn owe(&mut self, session: &str, ids: &[String], is_owed: bool) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        for id in ids {
            if let Some(errand) = live.exchange.timeline.errand_mut(id) {
                errand.is_owed = is_owed;
            }
        }
    }

    /// The agent has begun to answer, so it has what it was told.
    pub(super) fn reports_arrived(&mut self, session: &str) {
        if let Some(live) = self.lives.get_mut(session) {
            live.errands.brought.clear();
        }
    }

    /// The turn of the agent is over. What it did not get waits for the next message.
    pub(super) fn end_errands_of_turn(&mut self, session: &str, outcome: Option<Outcome>) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.errands.count = 0;
        let brought = std::mem::take(&mut live.errands.brought);
        if let Some(run) = &mut live.errands.run {
            run.call = None;
            // The bot may still change files.
            self.mix(session);
        }
        if outcome != Some(Outcome::Done) {
            self.owe(session, &brought, true);
        }
    }

    pub(super) fn count_memo(&mut self, session: &str, id: &str) {
        if let Some(live) = self.lives.get_mut(session)
            && let Some(errand) = live.exchange.timeline.errand_mut(id)
        {
            errand.remembered += 1;
            self.save_items(session);
        }
    }

    pub(super) fn save_errand(&self, session: &str, id: &str) {
        let live = self.lives.get(session);
        if let Some(talk) = live.and_then(|live| live.errands.talks.get(id)) {
            let saved = self.store.save_errand(session, id, &talk.record());
            report_error("save an errand", saved);
        }
    }

    fn check_time(&mut self, session: &str, id: &str) {
        if !self.runs(session, id) {
            return;
        }
        let run = self.lives.get(session);
        let run = run.and_then(|live| live.errands.run.as_ref());
        let worked = run.map_or(LIMIT, Run::worked);
        if worked < LIMIT {
            let left = LIMIT.saturating_sub(worked).max(RECHECK);
            watch_time(session.to_owned(), id.to_owned(), left);
            return;
        }
        let notice = Notice::failed(tr!("errand-timed-out", minutes = MAX_MINUTES));
        self.end_errand(session, errand::State::TimedOut, Some(notice));
    }

    /// Removes the errands that were in a part of the conversation that is gone for good.
    pub(super) fn drop_errands(&mut self, session: &str) {
        let Some(live) = self.lives.get(session) else {
            return;
        };
        let undone = live.rewind.iter().flat_map(|rewind| errands(&rewind.items));
        let used = live.exchange.timeline.errands().chain(undone);
        let used: HashSet<&str> = used.map(|errand| &*errand.id).collect();
        let kept = self.store.keep_errands(session, &used);
        report_error("remove errands", kept);
    }

    /// Reads the errand that the panel shows, and lets go of those that nobody looks at.
    pub(super) fn follow_errand(&mut self) {
        let selected = self.workspace.selected.clone();
        let shown = selected.filter(|_| self.panel == Some(SidePanel::Errand));
        for (session, live) in &mut self.lives {
            let shown = live
                .shown_errand()
                .filter(|_| shown.as_ref() == Some(session));
            let shown = shown.map(str::to_owned);
            let Errands { talks, run, .. } = &mut live.errands;
            talks.retain(|id, talk| {
                talk.exchange.is_save_due
                    || shown.as_ref() == Some(id)
                    || run.as_ref().is_some_and(|run| run.id == *id)
            });
        }
        let live = shown.as_ref().and_then(|session| self.lives.get(session));
        if let Some(session) = &shown
            && let Some(live) = live
            && let Some(id) = live.shown_errand().map(str::to_owned)
            && !live.errands.talks.contains_key(&id)
        {
            let talk = Talk::of(self.saved_errand(session, &id));
            if let Some(live) = self.lives.get_mut(session) {
                live.errands.talks.insert(id, talk);
            }
        }
    }

    /// What the panel shows.
    pub(super) fn errands_shown(&self) -> ErrandsSnapshot {
        let session = self.workspace.selected.as_deref();
        let live = session.and_then(|session| self.lives.get(session));
        let shown = live.and_then(Live::shown_errand);
        let talk = live
            .zip(shown)
            .and_then(|(live, id)| live.errands.talks.get(id));
        let folder: Option<PathBuf> = session.and_then(|session| self.folder(session));
        ErrandsSnapshot {
            session: session.map(str::to_owned),
            errands: live.map_or_else(Vec::new, |live| {
                let errands = live.exchange.timeline.errands();
                errands.map(snapshot::errand).collect()
            }),
            shown: shown.map(str::to_owned),
            needs_user: talk.is_some_and(|talk| talk.exchange.needs_user()),
            request: talk.map_or_else(String::new, |talk| snapshot::shown(&talk.request)),
            given: talk.and_then(|talk| {
                let given = talk.given.as_ref()?;
                Some(snapshot::given(given, talk.is_given_open))
            }),
            keep: 0,
            rows: talk.map_or_else(Vec::new, |talk| {
                snapshot::rows(&talk.exchange, folder.as_deref(), None)
            }),
        }
    }
}

impl Live {
    /// The errand that the panel is about: the one that the user chose, or else the last one.
    fn shown_errand(&self) -> Option<&str> {
        let mut last = None;
        for errand in self.exchange.timeline.errands() {
            if self.errands.chosen.as_ref() == Some(&errand.id) {
                return Some(&errand.id);
            }
            last = Some(&*errand.id);
        }
        last
    }

    /// The conversations that can wait for the user: the agent's, and that of the bot that works.
    pub(crate) fn exchanges(&self) -> impl Iterator<Item = (Option<&Errand>, &Exchange)> {
        let bot = self.errands.exchange().map(|(id, exchange)| {
            let mut errands = self.exchange.timeline.errands().rev();
            (errands.find(|errand| errand.id == id), exchange)
        });
        std::iter::once((None, &self.exchange)).chain(bot)
    }

    /// Seconds since 1970, if the agent or a bot works.
    pub(crate) fn busy_since(&self) -> Option<i64> {
        let mut errands = self.exchange.timeline.errands().rev();
        let bot = errands.find(|errand| errand.state == errand::State::Running);
        self.working_since.or(bot.map(|errand| errand.began))
    }

    /// The agent's turn is over, but a bot still works for it.
    pub(super) fn leaves_errand(&self) -> bool {
        self.working_since.is_none() && self.errands.is_running()
    }

    /// What the agent itself does, whatever a bot does.
    pub(super) fn own_activity(&self) -> Activity {
        if self.exchange.needs_user() {
            Activity::NeedsApproval
        } else if self.working_since.is_some() {
            Activity::Working
        } else {
            Activity::Idle
        }
    }
}

/// Ends the errand when its time is up, which is not before `wait` is over.
fn watch_time(session: String, id: String, wait: Duration) {
    after(wait.as_secs_f64(), move || {
        with(|state| state.check_time(&session, &id));
        refresh_soon();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_for_the_user_is_no_work() {
        let ago = |seconds| Instant::now().checked_sub(Duration::from_secs(seconds));
        let mut run = Run {
            id: String::new(),
            call: None,
            mode: Mode::Ask,
            began: ago(100).unwrap(),
            waited: Duration::from_secs(20),
            waits: ago(30),
        };
        assert_eq!(run.worked().as_secs(), 50);
        run.wait(true);
        run.wait(false);
        assert_eq!((run.waited.as_secs(), run.waits), (50, None));
        assert_eq!(run.worked().as_secs(), 50);
    }
}
