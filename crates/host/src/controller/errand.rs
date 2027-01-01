// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the session's agent has bots do: it calls a tool, the bot works on that in a process and a
//! conversation of its own, and its last words are what comes of the call. One bot works at a time.
//!
//! An agent may stop waiting before the bot is done. The bot then goes on, the session counts as
//! working, and what comes of it goes with the user's next message, once.
//!
//! Workers run in the same way, but nobody waits for them; `delegation.rs` has what is theirs. The
//! ID of a conversation is the errand's for a bot, and the worker's for all errands of a worker.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use redshift_agent::{
    Agent, BotLaunch, Call, Event, Launch, Onward, Role, Trouble, TurnEnd, Wanted,
};
use redshift_core::agent::AgentId;
use redshift_core::delegation::Next;
use redshift_core::errand::{
    self, Called, Errand, Given, Helper, MAX_ERRANDS, MAX_MINUTES, MAYBE_KNOWN, Means, PROMPT,
    Record, WORK, Worker,
};
use redshift_core::id::new_id;
use redshift_core::schedule::BotRef;
use redshift_core::spent::Tokens;
use redshift_core::store::Whose;
use redshift_core::timeline::{AppEnd, Item, Notice, Reason, errands};
use redshift_core::workspace::{Activity, BotAgent, Mode, Outcome};
use redshift_os::{after, on_main};

use super::bots::{Asked, At, copy_of, launch_as, mode_for_bot};
use super::schedule::mode_by_itself;
use super::screen::{Screen, ScreenId, Visit};
use super::{
    Exchange, Live, Prompt, Running, State, go_on_soon, now, refresh_soon, report_error, with,
};
use crate::agent::{Heard, Site, explain};
use crate::bots::{self, Home, Problem, Read};
use crate::changes;
use crate::exchange::Taken;
use crate::process::Report;
use crate::snapshot::{self, Names};
use crate::work::spawn;
use redshift_protocol::contract::Action;
use redshift_protocol::contract::{ErrandItem, ErrandsSnapshot, SidePanel};

const LIMIT: Duration = Duration::from_secs(MAX_MINUTES * 60);
/// Between looks at whether the time is up while the bot waits for the user.
const RECHECK: Duration = Duration::from_secs(1);

/// For the agent.
const STILL_WORKS: &str = "The bot still works; this is no answer yet. Call `wait_for_bot` now to \
                           wait on, and do nothing else until it returns the answer.";
const NONE_WORKS: &str = "No bot works for you, and there is no answer that you did not get.";
const WORKER_WORKS: &str = "A worker is at work. Ask bots after it has reported.";
const ONE_WORKS: &str = "A bot works for you already, and only one can at a time.";

/// The errands of a session while the app runs.
#[derive(Default)]
pub(crate) struct Errands {
    /// What is said on those that go on or that the user looks at.
    pub(super) talks: HashMap<String, Talk>,
    /// Of one bot at most.
    runs: Vec<Run>,
    /// Those begun in this turn.
    count: usize,
    /// Those told with a message that the agent may not have got.
    pub(super) brought: Vec<String>,
    /// The turn that ended before the errand it began, and the tree of the folder before it.
    left: Option<(usize, String)>,
}

/// The conversation of a bot or a worker.
pub(super) struct Talk {
    pub(super) exchange: Exchange,
    request: String,
    /// `None` until it is known.
    given: Option<Given>,
    /// `None` for a bot that answers once.
    pub(super) own: Option<errand::Talk>,
}

/// What a bot or a worker is to do.
pub(super) struct Commission {
    pub(super) helper: Option<Helper>,
    pub(super) worker: Option<Worker>,
    /// With what comes before the request, unless a worker goes on in its conversation.
    pub(super) talk: Talk,
    /// What the agent waits for.
    pub(super) call: Option<Asked>,
    /// As in [`Errand`].
    pub(super) with: Option<Means>,
}

/// An errand that goes on.
struct Run {
    /// Of the errand.
    id: String,
    /// Of the conversation.
    talk: String,
    is_worker: bool,
    /// The agent hears nothing of its end: it does not want it any more, or was stopped with it.
    is_dismissed: bool,
    /// The request that it is for ended before it.
    is_left: bool,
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
    pub(super) fn of(record: Record) -> Self {
        Self {
            exchange: Exchange::of(record.items),
            request: record.request,
            given: Some(record.given),
            own: record.talk,
        }
    }

    /// One that begins with `request`.
    pub(super) fn new(request: String, own: Option<errand::Talk>) -> Self {
        Self {
            given: None,
            ..Self::of(Record {
                request,
                talk: own,
                ..Record::default()
            })
        }
    }

    /// What is said to begin the errand.
    fn prompt(&self) -> Prompt {
        let items = self.exchange.timeline.items();
        let told = items.iter().rev().find_map(|item| match item {
            Item::App { text, reason } => Some((text, *reason)),
            _ => None,
        });
        let (material, text) = match (&self.own, told) {
            (None, _) => (Some(self.record().briefing()), PROMPT),
            // At the limit before it heard anything.
            (Some(own), Some((_, Reason::Limit))) if !own.started => {
                (Some(self.record().task()), WORK)
            }
            (Some(_), None) => (Some(self.record().task()), WORK),
            (Some(_), Some((text, Reason::Errand))) => (Some(errand::further(text)), WORK),
            (Some(_), Some((text, _))) => (None, &**text),
        };
        Prompt {
            material,
            text: text.to_owned(),
            images: Vec::new(),
        }
    }

    fn record(&self) -> Record {
        Record {
            request: self.request.clone(),
            given: self.given.clone().unwrap_or_default(),
            items: self.exchange.timeline.items().to_vec(),
            talk: self.own.clone(),
        }
    }
}

impl Errands {
    pub(crate) fn is_running(&self) -> bool {
        !self.runs.is_empty()
    }

    /// The conversations that go on now, each with its errand.
    fn exchanges(&self) -> impl Iterator<Item = (&str, &Exchange)> {
        let talk = |run: &Run| Some(&self.talks.get(&run.talk)?.exchange);
        self.runs
            .iter()
            .filter_map(move |run| Some((&*run.id, talk(run)?)))
    }

    pub(crate) fn needs_user(&self) -> bool {
        self.exchanges().any(|(_, exchange)| exchange.needs_user())
    }

    pub(super) fn has_bot(&self) -> bool {
        self.runs.iter().any(|run| !run.is_worker)
    }

    pub(super) fn has_worker(&self) -> bool {
        self.runs.iter().any(|run| run.is_worker)
    }

    fn bot_mut(&mut self) -> Option<&mut Run> {
        self.runs.iter_mut().find(|run| !run.is_worker)
    }

    fn run(&self, talk: &str) -> Option<&Run> {
        self.runs.iter().find(|run| run.talk == talk)
    }

    pub(super) fn dismiss(&mut self, talk: &str) {
        if let Some(run) = self.runs.iter_mut().find(|run| run.talk == talk) {
            run.is_dismissed = true;
        }
    }

    /// The request is over. Returns whether some of its errands go on.
    pub(super) fn leave_behind(&mut self) -> bool {
        for run in &mut self.runs {
            run.is_left = true;
        }
        self.is_running()
    }

    /// Keeps the changes of the turn that ended at `turn` for when the bot is done, as it may still
    /// change files. Returns `before` if none works.
    pub(super) fn hold_turn(&mut self, turn: usize, before: String) -> Option<String> {
        if !self.has_bot() {
            return Some(before);
        }
        self.left = Some((turn, before));
        None
    }
}

/// What the agent is told of its errands with the next message.
#[derive(Debug, Default)]
pub(super) struct Reports {
    pub(super) ids: Vec<String>,
    /// `None` if a message has it already.
    pub(super) text: Option<String>,
}

impl Reports {
    pub(super) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub(super) fn add(&mut self, more: Self) {
        self.ids.extend(more.ids);
        self.text = self.text.take().or(more.text);
    }
}

impl State {
    pub(super) fn perform_errand(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::ShowErrand { session, errand } => {
                if self.lives.contains_key(&session)
                    && let Some(screen) = self.screens.get_mut(at)
                {
                    screen.visit_mut(&session).errand = Some(errand);
                }
            }
            Action::ShowGiven {
                session,
                errand,
                on,
            } => {
                let Some(talk) = self.talk_of(&session, Some(errand)) else {
                    return;
                };
                if self.exchange_mut(&session, Some(&talk)).is_some()
                    && let Some(screen) = self.screens.get_mut(at)
                {
                    screen.visit_mut(&session).opened_mut(Some(&talk)).given = on;
                }
            }
            Action::StopErrand { session, errand } => self.stop_errand(&session, &errand),
            _ => {}
        }
    }

    /// The one rule for it, which the screens go by too.
    pub(super) fn can_stop_errand(&self, session: &str, errand: &Errand) -> bool {
        errand.state == errand::State::Running && !self.is_removing(session)
    }

    /// The last one that can be, for the menu.
    pub(super) fn errand_to_stop(&self, session: &str) -> Option<&Errand> {
        let mut errands = self.lives.get(session)?.exchange.timeline.errands().rev();
        errands.find(|errand| self.can_stop_errand(session, errand))
    }

    /// Says of `items`, which are errands of the session, whether they can be stopped, and what they
    /// are done with if that is not what the session works with.
    pub(super) fn complete_errands<'a>(
        &self,
        session: &str,
        items: impl Iterator<Item = &'a mut ErrandItem>,
    ) {
        for item in items {
            let errand = self.errand(session, &item.id);
            item.can_stop = errand.is_some_and(|errand| self.can_stop_errand(session, errand));
            let with = errand.and_then(|errand| errand.with.as_ref());
            item.with = with.map(|with| self.means_named(session, with));
        }
    }

    /// The agent, unless it is the session's, and the model that was chosen.
    fn means_named(&self, session: &str, with: &Means) -> String {
        let entry = self.workspace.session(session);
        let is_other = entry.is_none_or(|entry| entry.agent != with.agent);
        let agent = is_other.then(|| snapshot::agent_name(&with.agent));
        let model = with.model.as_ref().map(|id| {
            let offers = self.agents.offers.get(&with.agent);
            let models = snapshot::models(redshift_agent::agent(&with.agent), offers);
            let known = models.into_iter().find(|model| model.id == *id);
            known.map_or_else(|| snapshot::shown(id), |model| model.name)
        });
        let names: Vec<String> = agent.into_iter().chain(model).collect();
        names.join(" · ")
    }

    /// What the user chose for the bot. A model that its agent does not have any more counts as none.
    pub(super) fn chosen_for_helper(&self, session: &str, helper: &Helper) -> Option<BotAgent> {
        let entry = self.workspace.session(session)?;
        let chosen = self.workspace.agent_of_bot(&entry.project, &helper.bot)?;
        let mut chosen = chosen.clone();
        let offers = self.agents.offers_of(&chosen.agent);
        chosen.model.take_if(|model| offers.lacks_model(model));
        Some(chosen)
    }

    /// What the bot answers with, unless that is what the session works with.
    fn means_of_bot(&self, session: &str, helper: &Helper) -> Option<Means> {
        let chosen = self.chosen_for_helper(session, helper)?;
        let entry = self.workspace.session(session)?;
        let is_same =
            chosen.agent == entry.agent && (chosen.model.is_none() || chosen.model == entry.model);
        (!is_same).then(|| {
            let defaults = self.agents.defaults_of_bot(&chosen);
            Means {
                agent: defaults.agent,
                model: defaults.model,
                effort: defaults.effort,
            }
        })
    }

    /// The agent that works in the conversation `of` of a bot or a worker.
    fn agent_on(&self, session: &str, of: &str) -> Option<AgentId> {
        let talk = self.lives.get(session)?.errands.talks.get(of);
        let own = talk.and_then(|talk| talk.own.as_ref());
        if let Some(own) = own {
            return Some(own.agent.clone());
        }
        let with = self
            .errand(session, of)
            .and_then(|errand| errand.with.as_ref());
        match with {
            Some(with) => Some(with.agent.clone()),
            None => Some(self.workspace.session(session)?.agent.clone()),
        }
    }

    /// Ends one bot or worker. The agent goes on and hears of it.
    fn stop_errand(&mut self, session: &str, id: &str) {
        let errand = self.errand(session, id);
        let Some(errand) = errand.filter(|errand| self.can_stop_errand(session, errand)) else {
            return;
        };
        let (talk, is_worker) = (errand.talk().to_owned(), errand.worker.is_some());
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if is_worker {
            live.request.bar();
        }
        let notice = Some(Notice::Interrupted);
        self.end_errand(session, &talk, errand::State::Stopped, notice);
    }

    /// The errand `id`, or the last one in the conversation of that ID.
    pub(super) fn errand(&self, session: &str, id: &str) -> Option<&Errand> {
        let timeline = &self.lives.get(session)?.exchange.timeline;
        let mut errands = timeline.errands().rev();
        errands.find(|errand| errand.id == id || errand.talk() == id)
    }

    /// The ID of the conversation that `errand` is in. `None` is the session's agent.
    pub(super) fn talk_of(&self, session: &str, errand: Option<String>) -> Option<String> {
        let id = errand?;
        let found = self.errand(session, &id);
        Some(found.map(|errand| errand.talk().to_owned()).unwrap_or(id))
    }

    /// The conversation of the session's agent, or the one `errand` of a bot or a worker.
    pub(super) fn exchange(&self, session: &str, errand: Option<&str>) -> Option<&Exchange> {
        let live = self.lives.get(session)?;
        match errand {
            Some(id) => Some(&live.errands.talks.get(id)?.exchange),
            None => Some(&live.exchange),
        }
    }

    /// The same, to change it.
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
            Ok(helper) => {
                let commission = Commission {
                    with: self.means_of_bot(session, &helper),
                    helper: Some(helper),
                    worker: None,
                    talk: Talk::new(request, None),
                    call: Some(call),
                };
                if let Some(live) = self.lives.get_mut(session) {
                    live.errands.count += 1;
                }
                self.begin_errand(session, commission);
            }
            Err(reason) => self.answer_call(&call, Err(&reason)),
        }
    }

    pub(super) fn asked(&self, session: &str, call: String) -> Option<Asked> {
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
        let helper = Called::in_items(live.exchange.timeline.items()).find(bot)?;
        if request.trim().is_empty() {
            return Err("The request is empty.".to_owned());
        }
        if live.errands.has_worker() {
            return Err(WORKER_WORKS.to_owned());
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
        Ok(helper.clone())
    }

    /// Puts the errand into the conversation and has it begin.
    pub(super) fn begin_errand(&mut self, session: &str, commission: Commission) {
        let Commission {
            helper,
            worker,
            mut talk,
            call,
            with,
        } = commission;
        let id = new_id();
        let errand = Errand {
            id: id.clone(),
            helper,
            worker,
            state: errand::State::Running,
            began: now(),
            seconds: 0,
            remembered: 0,
            is_owed: false,
            is_sent: false,
            with,
        };
        if let Some(own) = &mut talk.own {
            own.errand.clone_from(&id);
        }
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let of = errand.talk().to_owned();
        live.exchange.timeline.push(Item::Errand(errand));
        live.errands.talks.insert(of.clone(), talk);
        self.screens.close_talks(session, |talk| talk != of);
        self.run_errand(session, &of);
        if let Some(call) = call {
            self.wait_for(session, call);
        }
        self.save_items(session);
        self.save_errand(session, &of);
    }

    /// Has the last errand in the conversation `of` go on.
    pub(super) fn run_errand(&mut self, session: &str, of: &str) {
        let mode = self.errand_mode(session, of);
        let known = self.known(session);
        let (Some(errand), Some(entry)) =
            (self.errand(session, of), self.workspace.session(session))
        else {
            return;
        };
        let Some(folder) = self.folder(session) else {
            // It would seem to run for ever.
            let id = errand.id.clone();
            return self.mark_errands(session, &[id], |errand| {
                errand.state = errand::State::Failed;
                errand.is_owed = true;
            });
        };
        let home = match errand.helper.as_ref().map(|helper| &helper.bot) {
            None | Some(BotRef::Own(_)) => None,
            Some(BotRef::Project(bot)) => {
                let project = self.workspace.project(&entry.project);
                project.map(|project| (Home::Project(project.path.clone()), bot.clone()))
            }
        };
        let run = Run {
            id: errand.id.clone(),
            talk: of.to_owned(),
            is_worker: errand.worker.is_some(),
            is_dismissed: false,
            is_left: false,
            call: None,
            mode,
            began: Instant::now(),
            waited: Duration::ZERO,
            waits: None,
        };
        if !run.is_worker {
            watch_time(session.to_owned(), of.to_owned(), LIMIT);
        }
        let id = run.id.clone();
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.errands.runs.push(run);
        let talk = live.errands.talks.get(of);
        let needs_given = talk.is_some_and(|talk| talk.given.is_none());
        let (owner, of) = (session.to_owned(), of.to_owned());
        spawn(move || {
            let read = home.map(|(home, bot)| bots::read(&home, &bot));
            let given = needs_given.then(|| changes::given(&folder, &known));
            on_main(move || {
                with(|state| state.errand_ready(&owner, &of, &id, read, given));
                refresh_soon();
            });
        });
    }

    /// The agent waits for the bot, as long as it can.
    fn wait_for(&mut self, session: &str, call: Asked) {
        let agent = self.agent_of(session);
        let patience = agent.and_then(|agent| agent.abilities().tool_patience);
        let live = self.lives.get_mut(session);
        let Some(run) = live.and_then(|live| live.errands.bot_mut()) else {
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
        let run = run.and_then(|live| live.errands.bot_mut());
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
        if live.errands.has_bot() {
            self.wait_for(session, call);
            return;
        }
        let owed = live
            .exchange
            .timeline
            .errands()
            .find(|errand| errand.is_owed && errand.worker.is_none());
        match owed.map(|errand| errand.id.clone()) {
            Some(id) => self.tell_result(session, &id, &call),
            None => self.answer_call(&call, Err(NONE_WORKS)),
        }
    }

    /// The agent waits no more for what comes of the call.
    pub(super) fn withdraw_errand_call(&mut self, session: &str, call: &str) {
        let live = self.lives.get_mut(session);
        if let Some(run) = live.and_then(|live| live.errands.bot_mut()) {
            run.call.take_if(|waits| waits.call == call);
        }
    }

    /// As the session, but never without limits, as nobody watches the bot. What the agent that works
    /// in the conversation `of` lacks, or refuses in the folder, becomes stricter.
    fn errand_mode(&self, session: &str, of: &str) -> Mode {
        let mode = self.workspace.session(session).map(|entry| entry.mode);
        let able = |agent: &dyn Agent| agent.abilities().modes;
        let mode = mode.unwrap_or(Mode::Ask).min(Mode::Auto);
        let agent = self.agent_on(session, of);
        let agent = agent.and_then(|id| redshift_agent::agent(&id));
        let (Some(agent), Some(folder)) = (agent, self.folder(session)) else {
            return Mode::Ask;
        };
        mode_by_itself(mode_for_bot(agent, mode, &folder), able(agent))
    }

    /// A stricter mode of the session holds for the others at once, a looser one from the next errand
    /// on.
    pub(super) fn tighten_errand(&mut self, session: &str) {
        let Some(live) = self.lives.get(session) else {
            return;
        };
        let runs = live.errands.runs.iter();
        let stricter: Vec<(String, Mode)> = runs
            .map(|run| (run, self.errand_mode(session, &run.talk)))
            .filter(|(run, mode)| *mode < run.mode)
            .map(|(run, mode)| (run.talk.clone(), mode))
            .collect();
        for (talk, mode) in stricter {
            let live = self.lives.get_mut(session);
            let mut runs = live.into_iter().flat_map(|live| &mut live.errands.runs);
            if let Some(run) = runs.find(|run| run.talk == talk) {
                run.mode = mode;
            }
            self.tell_agent(session, Some(&talk), |agent| agent.set_mode(mode));
        }
    }

    fn runs(&self, session: &str, talk: &str) -> bool {
        let live = self.lives.get(session);
        live.is_some_and(|live| live.errands.run(talk).is_some())
    }

    fn runs_worker(&self, session: &str, talk: &str) -> bool {
        let live = self.lives.get(session);
        let run = live.and_then(|live| live.errands.run(talk));
        run.is_some_and(|run| run.is_worker)
    }

    fn errand_ready(
        &mut self,
        session: &str,
        of: &str,
        id: &str,
        read: Option<Result<Read, Problem>>,
        given: Option<Given>,
    ) {
        let live = self.lives.get_mut(session);
        let Some(live) = live.filter(|live| live.errands.run(of).is_some_and(|run| run.id == id))
        else {
            return;
        };
        if let Some(talk) = live.errands.talks.get_mut(of)
            && given.is_some()
        {
            talk.given = given;
        }
        if let Err(error) = self.start_errand(session, of, read) {
            let notice = Notice::failed(error.to_string());
            self.end_errand(session, of, errand::State::Failed, Some(notice));
        }
        self.save_errand(session, of);
    }

    fn start_errand(
        &mut self,
        session: &str,
        id: &str,
        read: Option<Result<Read, Problem>>,
    ) -> std::io::Result<()> {
        let gone = || std::io::Error::other("the session is gone");
        let works = self.agent_on(session, id).ok_or_else(gone)?;
        let errand = self.errand(session, id).ok_or_else(gone)?;
        let with_other = errand.with.clone();
        if with_other.is_some()
            && let Some(problem) = self.cannot_be_bot(&works)
        {
            return Err(std::io::Error::other(problem));
        }
        let agent = redshift_agent::agent(&works).ok_or_else(gone)?;
        let bot = self.errand_bot(session, id, agent, read)?;
        let entry = self.workspace.session(session).ok_or_else(gone)?;
        let folder = self.folder(session).ok_or_else(gone)?;
        let live = self.lives.get(session).ok_or_else(gone)?;
        let mode = live.errands.run(id).ok_or_else(gone)?.mode;
        let talk = live.errands.talks.get(id).ok_or_else(gone)?;
        let (model, effort) = match (&talk.own, &with_other) {
            (Some(own), _) => (&own.model, &own.effort),
            (None, Some(with)) => (&with.model, &with.effort),
            (None, None) => (&entry.model, &entry.effort),
        };
        let own = talk.own.as_ref();
        let launch = Launch {
            conversation: own
                .map_or_else(|| works.new_conversation(), |own| own.conversation.clone()),
            resume: own.is_some_and(|own| own.started),
            cut: None,
            mode,
            model: model.clone(),
            effort: (self.agents).effort_for(&works, model.as_deref(), effort.as_deref()),
            bot,
            role: if own.is_some() {
                Role::Worker
            } else {
                Role::Errand
            },
        };
        let prompt = talk.prompt();
        let log = self.store.log_file(Whose::Errand { session, id })?;
        let port = self.port(session);
        let exchange = self.exchange_mut(session, Some(id));
        let after = exchange.and_then(Exchange::take_ending);
        self.next_serial += 1;
        let serial = self.next_serial;
        let (owner, errand) = (session.to_owned(), id.to_owned());
        let (running, events) = Running::start(
            agent,
            serial,
            launch,
            Site {
                session: session.to_owned(),
                folder,
                port,
                log,
                after,
            },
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

    /// What the errand's bot gets, if it has one.
    fn errand_bot(
        &self,
        session: &str,
        id: &str,
        agent: &dyn Agent,
        read: Option<Result<Read, Problem>>,
    ) -> std::io::Result<Option<BotLaunch>> {
        let gone = || std::io::Error::other("the session is gone");
        let entry = self.workspace.session(session).ok_or_else(gone)?;
        let errand = self.errand(session, id).ok_or_else(gone)?;
        let Some(helper) = &errand.helper else {
            return Ok(None);
        };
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
        Ok(Some(bot))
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
                let notice = Notice::failed(reason);
                self.end_errand(session, id, errand::State::Failed, Some(notice));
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
            Taken::Tool(done) => self.tool_ended(session, Some(id), done.as_ref()),
            Taken::Waits(alert) => self.call_user(session, alert),
            Taken::Not(event) => self.settle_errand(session, id, event),
        }
    }

    /// The time that the bot waits for the user does not count.
    pub(super) fn time_errand(&mut self, session: &str) {
        if let Some(live) = self.lives.get_mut(session) {
            let waits = live.errands.needs_user();
            if let Some(run) = live.errands.bot_mut() {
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
            Event::Ready { conversation } => self.worker_began(session, id, conversation),
            Event::Usage(usage) => {
                if let Some(agent) = self.agent_on(session, id) {
                    self.keep_usage(agent, usage);
                }
            }
            Event::Spent(spent) => self.errand_spent(session, id, spent),
            Event::Broken(trouble) => {
                let agent = self.agent_on(session, id);
                let agent = agent.and_then(|id| redshift_agent::agent(&id));
                let text = agent.map_or_default(|agent| explain(agent, &trouble));
                if trouble == Trouble::NoConversation {
                    self.forget_worker(session, id);
                }
                self.end_errand(
                    session,
                    id,
                    errand::State::Failed,
                    Some(Notice::failed(text)),
                );
            }
            // It answers once more to what its subagents found.
            Event::TurnEnded {
                how: TurnEnd::Done, ..
            } if self.goes_on(session, id) => {}
            Event::Settled => {
                self.end_errand(session, id, errand::State::Done, None);
            }
            Event::TurnEnded { how, .. } => {
                let (state, notice) = match how {
                    TurnEnd::Done => (errand::State::Done, None),
                    TurnEnd::Interrupted => (errand::State::Stopped, Some(Notice::Interrupted)),
                    TurnEnd::Failed(text) => (errand::State::Failed, Some(Notice::failed(text))),
                    TurnEnd::Limited { resets_at, .. } => {
                        let is_worker = self.runs_worker(session, id);
                        let at_limit = !is_worker || self.worker_at_limit(session, id, resets_at);
                        let notice = Notice::Failed {
                            text: String::new(),
                            needs_setup: false,
                            at_limit,
                            resets_at: Some(resets_at),
                        };
                        let state = if at_limit {
                            errand::State::Limited
                        } else {
                            errand::State::Failed
                        };
                        (state, Some(notice))
                    }
                };
                self.end_errand(session, id, state, notice);
            }
            _ => {}
        }
    }

    /// Counts for the request that the errand is for, if that goes on.
    fn errand_spent(&mut self, session: &str, id: &str, spent: Option<Tokens>) {
        if let Some(live) = self.lives.get_mut(session)
            && let Some(run) = live.errands.runs.iter().find(|run| run.talk == id)
            && !run.is_left
        {
            live.spent.add(spent);
        }
    }

    fn goes_on(&self, session: &str, id: &str) -> bool {
        let live = self.lives.get(session);
        let talk = live.and_then(|live| live.errands.talks.get(id));
        talk.is_some_and(|talk| talk.exchange.onward() != Onward::Nothing)
    }

    /// Ends what the bot does, if one works, as the agent that asked it is stopped.
    pub(super) fn stop_bot(&mut self, session: &str) {
        let live = self.lives.get_mut(session);
        let bot = live.and_then(|live| live.errands.bot_mut());
        if let Some(bot) = bot {
            bot.is_dismissed = true;
            let (talk, notice) = (bot.talk.clone(), Some(Notice::Interrupted));
            self.end_errand(session, &talk, errand::State::Stopped, notice);
        }
    }

    /// Ends what the bot and the workers do, because the user stopped them or the app quits. Nothing
    /// follows from that by itself.
    pub(super) fn end_errands(&mut self, session: &str, state: errand::State) {
        let notice = if state == errand::State::CutOff {
            Notice::CutOff {
                by: AppEnd::Quit,
                unheard: 0,
            }
        } else {
            Notice::Interrupted
        };
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.request.halt();
        if let Some(ended) = &mut live.ended {
            ended.outcome = None;
        }
        if state == errand::State::Stopped
            && let Some(bot) = live.errands.bot_mut()
        {
            bot.is_dismissed = true;
        }
        let runs = live.errands.runs.iter();
        let talks: Vec<String> = runs.map(|run| run.talk.clone()).collect();
        for talk in talks {
            self.end_errand(session, &talk, state, Some(notice.clone()));
        }
    }

    /// Ends the errand that goes on in the conversation `of`, and tells the agent what came of it if
    /// it waits.
    pub(super) fn end_errand(
        &mut self,
        session: &str,
        of: &str,
        state: errand::State,
        notice: Option<Notice>,
    ) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let Some(at) = live.errands.runs.iter().position(|run| run.talk == of) else {
            return;
        };
        let Run {
            id,
            call,
            began,
            is_worker,
            is_dismissed,
            is_left,
            ..
        } = live.errands.runs.remove(at);
        if state != errand::State::Done && !is_left {
            live.spent.add(None);
        }
        let seconds = began.elapsed().as_secs();
        if let Some(Talk { exchange, .. }) = live.errands.talks.get_mut(of) {
            exchange.settle();
            exchange.timeline.end_turn(seconds, notice);
            if state == errand::State::Stopped {
                // What it runs is not to go on, also if it leaves that.
                exchange.force_end_agent();
            } else {
                exchange.end_agent();
            }
        }
        if let Some(errand) = live.exchange.timeline.errand_mut(&id) {
            errand.state = state;
            errand.seconds += seconds;
            errand.is_owed = !is_dismissed;
        }
        // Otherwise the end of the turn sees to it.
        let live_rests = live.working_since.is_none();
        self.save_errand(session, of);
        let whose = Whose::Errand { session, id: of };
        report_error("remove a bot's copy", self.store.save_bot_files(whose, &[]));
        self.save_items(session);
        if let Some(call) = call.filter(|_| !is_dismissed) {
            self.tell_result(session, &id, &call);
        }
        if is_worker {
            self.settle_request(session);
        } else if let Some((turn, before)) = self
            .lives
            .get_mut(session)
            .and_then(|live| live.errands.left.take())
        {
            self.capture(session, turn, before);
        } else if live_rests {
            go_on_soon(session);
        }
        self.read_branches();
        self.read_publish(session);
        self.read_changes_of(session);
        self.look_back(session);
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

    pub(super) fn report(&self, session: &str, id: &str) -> Option<Result<String, String>> {
        let errand = self.errand(session, id)?;
        let talk = self.lives.get(session)?.errands.talks.get(errand.talk());
        let record = talk.map_or_else(|| self.saved_errand(session, errand.talk()), Talk::record);
        Some(errand.report(&record, self.folder(session).as_deref()))
    }

    pub(super) fn saved_errand(&self, session: &str, id: &str) -> Record {
        report_error("read an errand", self.store.load_errand(session, id))
            .flatten()
            .unwrap_or_default()
    }

    /// What the agent does not know of its errands, to go with the user's message.
    pub(super) fn bring_reports(&mut self, session: &str) -> Reports {
        let Some(live) = self.lives.get(session) else {
            return Reports::default();
        };
        let owed = live.exchange.timeline.errands();
        let owed: Vec<String> = owed
            .filter(|errand| errand.is_owed && errand.state != errand::State::Running)
            .map(|errand| errand.id.clone())
            .collect();
        let texts = self.send_reports(session, &owed);
        if texts.is_empty() {
            return Reports::default();
        }
        Reports {
            text: Some(errand::late(&texts)),
            ids: owed,
        }
    }

    /// What the agent is told of the errands `ids`. That has to be on record before it is said. After a crash
    /// what a bot answered is not told again; what a worker reported is, as one that may be known.
    pub(super) fn send_reports(&mut self, session: &str, ids: &[String]) -> Vec<String> {
        let reports: Vec<String> = ids
            .iter()
            .filter_map(|id| {
                let (Ok(text) | Err(text)) = self.report(session, id)?;
                let was_sent = self.errand(session, id)?.is_sent;
                Some(if was_sent {
                    format!("{MAYBE_KNOWN}\n{text}")
                } else {
                    text
                })
            })
            .collect();
        if reports.is_empty() {
            return reports;
        }
        self.mark_errands(session, ids, |errand| {
            errand.is_sent = errand.worker.is_some();
            errand.is_owed = errand.is_sent;
        });
        reports
    }

    fn mark_errands(&mut self, session: &str, ids: &[String], mark: impl Fn(&mut Errand)) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        for id in ids {
            if let Some(errand) = live.exchange.timeline.errand_mut(id) {
                mark(errand);
            }
        }
    }

    /// The agent did not get what it was told of them.
    pub(super) fn owe(&mut self, session: &str, ids: &[String]) {
        self.mark_errands(session, ids, |errand| {
            errand.is_owed = true;
            errand.is_sent = false;
        });
    }

    /// The agent has begun to answer, so it has what it was told.
    pub(super) fn reports_arrived(&mut self, session: &str) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let brought = std::mem::take(&mut live.errands.brought);
        if !brought.is_empty() {
            self.mark_errands(session, &brought, |errand| {
                errand.is_owed = false;
                errand.is_sent = false;
            });
            self.save_items(session);
        }
    }

    /// The turn of the agent is over. What it did not get waits for the next message.
    pub(super) fn end_errands_of_turn(&mut self, session: &str, outcome: Option<Outcome>) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.errands.count = 0;
        let untold = std::mem::take(&mut live.reports).ids;
        if let Some(run) = live.errands.bot_mut() {
            run.call = None;
            // The bot may still change files.
            self.mix(session);
        }
        self.owe(session, &untold);
        if outcome == Some(Outcome::Done) {
            self.reports_arrived(session);
        } else if let Some(live) = self.lives.get_mut(session) {
            let brought = std::mem::take(&mut live.errands.brought);
            self.owe(session, &brought);
        }
    }

    pub(super) fn count_memo(&mut self, session: &str, talk: &str) {
        let Some(id) = self.errand(session, talk).map(|errand| errand.id.clone()) else {
            return;
        };
        if let Some(live) = self.lives.get_mut(session)
            && let Some(errand) = live.exchange.timeline.errand_mut(&id)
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
        let live = self.lives.get(session);
        let Some(run) = live.and_then(|live| live.errands.run(id)) else {
            return;
        };
        let worked = run.worked();
        if worked < LIMIT {
            let left = LIMIT.saturating_sub(worked).max(RECHECK);
            watch_time(session.to_owned(), id.to_owned(), left);
            return;
        }
        let notice = Notice::failed(tr!("errand-timed-out", minutes = MAX_MINUTES));
        self.end_errand(session, id, errand::State::TimedOut, Some(notice));
    }

    /// Removes the errands that were in a part of the conversation that is gone for good.
    pub(super) fn drop_errands(&mut self, session: &str) {
        let Some(live) = self.lives.get(session) else {
            return;
        };
        let undone = live.rewind.iter().flat_map(|rewind| errands(&rewind.items));
        let used = live.exchange.timeline.errands().chain(undone);
        let used: HashSet<&str> = used.map(Errand::talk).collect();
        let kept = self.store.keep_errands(session, &used);
        report_error("remove errands", kept);
    }

    /// Reads the errands that the panels show, and lets go of those that nobody looks at.
    pub(super) fn follow_errands(&mut self) {
        let mut shown: HashSet<(String, String)> = HashSet::new();
        for screen in self.screens.iter() {
            if screen.panel == Some(SidePanel::Errand)
                && let Some(session) = &screen.selected
                && let Some(live) = self.lives.get(session)
                && let Some(errand) = live.shown_errand(screen.visit(session))
            {
                shown.insert((session.clone(), errand.talk().to_owned()));
            }
        }
        for (session, live) in &mut self.lives {
            let Errands { talks, runs, .. } = &mut live.errands;
            let before = talks.len();
            talks.retain(|id, talk| {
                talk.exchange.is_save_due
                    || shown.contains(&(session.clone(), id.clone()))
                    || runs.iter().any(|run| run.talk == *id)
            });
            if talks.len() < before {
                self.screens
                    .close_talks(session, |talk| talks.contains_key(talk));
            }
        }
        for (session, id) in shown {
            let live = self.lives.get(&session);
            if live.is_some_and(|live| !live.errands.talks.contains_key(&id)) {
                let talk = Talk::of(self.saved_errand(&session, &id));
                if let Some(live) = self.lives.get_mut(&session) {
                    live.errands.talks.insert(id, talk);
                }
            }
        }
    }

    /// What the panel of the screen shows.
    pub(super) fn errands_shown(&self, screen: &Screen) -> ErrandsSnapshot {
        let session = screen.selected.as_deref();
        let live = session.and_then(|session| self.lives.get(session));
        let visit = session.and_then(|session| screen.visit(session));
        let shown = live.and_then(|live| live.shown_errand(visit));
        let opened = visit
            .zip(shown)
            .and_then(|(visit, errand)| visit.opened(Some(errand.talk())));
        let talk = live
            .zip(shown)
            .and_then(|(live, errand)| live.errands.talks.get(errand.talk()));
        let folder: Option<PathBuf> = session.and_then(|session| self.folder(session));
        let mut errands: Vec<ErrandItem> =
            live.zip(session).map_or_else(Vec::new, |(live, session)| {
                let errands = live.exchange.timeline.errands();
                let last = errands.filter(|errand| live.last_of(errand).id == errand.id);
                let names = Names::new(live, &self.workspace, session);
                last.map(|errand| snapshot::errand(errand, &names))
                    .collect()
            });
        if let Some(session) = session {
            self.complete_errands(session, errands.iter_mut());
        }
        ErrandsSnapshot {
            session: session.map(str::to_owned),
            errands,
            shown: shown.map(|errand| errand.id.clone()),
            meaning: shown.map(|errand| {
                let needs_user = talk.is_some_and(|talk| talk.exchange.needs_user());
                snapshot::errand_meaning(errand.state, needs_user)
            }),
            can_show_files: !screen.id.is_far(),
            request: talk.map_or_else(String::new, |talk| snapshot::shown(&talk.request)),
            given: talk.and_then(|talk| {
                let given = talk.given.as_ref()?;
                Some(snapshot::given(
                    given,
                    opened.is_some_and(|opened| opened.given),
                ))
            }),
            keep: 0,
            grows: None,
            keep_end: 0,
            rows: talk.map_or_else(Vec::new, |talk| {
                snapshot::rows(
                    &talk.exchange,
                    opened,
                    folder.as_deref(),
                    None,
                    &Names::default(),
                )
            }),
        }
    }
}

impl Live {
    /// The errand that the panel is about: the one that the user chose, or else the last one.
    fn shown_errand(&self, visit: Option<&Visit>) -> Option<&Errand> {
        let mut errands = self.exchange.timeline.errands();
        let last = self.exchange.timeline.errands().next_back();
        let chosen = visit.and_then(|visit| visit.errand.as_ref());
        let found = errands.find(|errand| Some(&errand.id) == chosen);
        found.map(|errand| self.last_of(errand)).or(last)
    }

    /// The last one in the conversation that `errand` is in: a worker goes on in its own.
    pub(super) fn last_of<'a>(&'a self, errand: &'a Errand) -> &'a Errand {
        let mut errands = self.exchange.timeline.errands().rev();
        let last = errands.find(|other| other.talk() == errand.talk());
        last.unwrap_or(errand)
    }

    /// The conversations that can wait for the user: the agent's, and those of the bot and the workers
    /// that work.
    pub(crate) fn exchanges(&self) -> impl Iterator<Item = (Option<&Errand>, &Exchange)> {
        let others = self.errands.exchanges().map(|(id, exchange)| {
            let mut errands = self.exchange.timeline.errands().rev();
            (errands.find(|errand| errand.id == id), exchange)
        });
        std::iter::once((None, &self.exchange)).chain(others)
    }

    /// Seconds since 1970, if the agent, one of its subagents or a bot works.
    pub(crate) fn busy_since(&self) -> Option<i64> {
        let mut errands = self.exchange.timeline.errands().rev();
        let bot = errands.find(|errand| errand.state == errand::State::Running);
        let bot = bot.map(|errand| errand.began);
        self.working_since.or(bot).or_else(|| self.goes_on_since())
    }

    pub(crate) fn workers(&self) -> usize {
        self.errands.runs.iter().filter(|run| run.is_worker).count()
    }

    /// The agent's turn is over, but a bot still works for it.
    pub(super) fn leaves_errand(&self) -> bool {
        self.working_since.is_none() && self.errands.has_bot()
    }

    /// Whether anything goes on that the user need not decide about: the agent, what it left working,
    /// a worker or a bot, or what follows from them. Unlike [`Self::activity`], one that waits for
    /// the user does not hide the others.
    pub(super) fn works_alone(&self) -> bool {
        let errands = &self.errands;
        let asks = errands.needs_user();
        // The agent waits for a bot, but not for a worker.
        let bot_asks = asks && errands.has_bot();
        let next = self.next();
        let left_working = self.exchange.onward() != Onward::Nothing;
        errands
            .exchanges()
            .any(|(_, exchange)| !exchange.needs_user())
            || (left_working && matches!(next, Next::Waits | Next::Report))
            || match self.own_activity() {
                Activity::NeedsApproval => false,
                Activity::Working => !bot_asks,
                Activity::Idle => match next {
                    Next::Report => true,
                    Next::Waits => !asks,
                    Next::Asks | Next::Over => false,
                },
            }
    }

    /// Has what the agents run looked at while they work.
    pub(super) fn watch_agents(&self) {
        let tell = |exchange: &Exchange, works| {
            if let Some(agent) = &exchange.agent {
                agent.set_working(works);
            }
        };
        let goes_on = self.exchange.onward() != Onward::Nothing;
        let works = goes_on || self.own_activity() != Activity::Idle;
        tell(&self.exchange, works);
        for (id, talk) in &self.errands.talks {
            let works = self.errands.runs.iter().any(|run| run.talk == *id);
            tell(&talk.exchange, works);
        }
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
    use std::sync::mpsc::Receiver;

    use redshift_agent::{Approval, Last};
    use redshift_core::store::Store;
    use redshift_core::timeline::ToolKind;
    use redshift_core::workspace::Look;

    use super::super::agents::testing::NoBot;
    use super::super::removal::Removal;
    use super::super::testing::with_sessions;
    use super::super::{From, Message};
    use super::*;
    use crate::agent::testing::caller;
    use crate::process::testing::{idle, ids, process, until_gone};
    use crate::process::{Process, settle};
    use redshift_protocol::contract::{ChatRow, SessionProgress, StopItem};

    fn approval() -> Approval {
        Approval {
            id: "x".into(),
            tool: "Bash".into(),
            kind: ToolKind::Command,
            detail: String::new(),
            text: String::new(),
            reason: None,
            session_scope: Vec::new(),
        }
    }

    fn goes_on(live: &mut Live, id: &str, is_worker: bool, approvals: Vec<Approval>) {
        let exchange = Exchange {
            approvals,
            ..Exchange::default()
        };
        let talk = Talk {
            exchange,
            request: String::new(),
            given: None,
            own: None,
        };
        live.errands.talks.insert(id.to_owned(), talk);
        live.errands.runs.push(Run {
            id: id.to_owned(),
            talk: id.to_owned(),
            is_worker,
            is_dismissed: false,
            is_left: false,
            call: None,
            mode: Mode::Ask,
            began: Instant::now(),
            waited: Duration::ZERO,
            waits: None,
        });
    }

    #[test]
    fn work_goes_on_unless_all_of_it_waits_for_the_user() {
        let mut live = Live::default();
        assert!(!live.works_alone());
        live.working_since = Some(1);
        assert!(live.works_alone(), "the agent");
        live.exchange.approvals.push(approval());
        assert!(!live.works_alone(), "the agent asks");
        goes_on(&mut live, "a", true, Vec::new());
        assert!(live.works_alone(), "the agent asks, but a worker works");

        let mut live = Live::default();
        goes_on(&mut live, "a", true, vec![approval()]);
        assert!(!live.works_alone(), "the only worker asks");
        goes_on(&mut live, "b", true, Vec::new());
        assert!(live.works_alone(), "one of two workers asks");

        let mut live = Live::default();
        goes_on(&mut live, "a", false, Vec::new());
        assert!(live.works_alone(), "a bot that the agent left");
        let mut live = Live {
            working_since: Some(1),
            ..Live::default()
        };
        goes_on(&mut live, "a", false, vec![approval()]);
        assert!(!live.works_alone(), "the agent waits for a bot that asks");
    }

    #[test]
    fn a_worker_that_works_alone_can_be_stopped() {
        let (mut state, data) = with_sessions();
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.push(Item::Errand(Errand {
            id: "e".into(),
            helper: None,
            worker: Some(errand::Worker {
                id: "e".into(),
                title: "Fix it".into(),
            }),
            state: errand::State::Running,
            began: 1,
            seconds: 0,
            remembered: 0,
            is_owed: false,
            is_sent: false,
            with: None,
        }));
        goes_on(live, "e", true, Vec::new());
        assert_eq!(live.own_activity(), Activity::Idle);
        let shown = |state: &State| {
            let chat = state.chat(state.screens.get(ScreenId::WINDOW).unwrap());
            (chat.stop, chat.progress)
        };
        assert_eq!(
            shown(&state),
            (Some(StopItem::Stop), SessionProgress::Workers)
        );
        state.stop("a");
        assert_eq!(shown(&state).0, None);
        let errand = state.errand("a", "e").unwrap();
        assert_eq!(errand.state, errand::State::Stopped);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_limit_is_told_with_the_time_it_is_reset() {
        let later = now() + 3600;
        for (is_worker, resets_at, at_limit) in
            [(true, later, true), (true, 7, false), (false, later, true)]
        {
            let (mut state, data) = with_sessions();
            let live = state.lives.get_mut("a").unwrap();
            goes_on(live, "e", is_worker, Vec::new());
            let how = TurnEnd::Limited {
                resets_at,
                text: "limit".into(),
            };
            state.settle_errand(
                "a",
                "e",
                Event::TurnEnded {
                    how,
                    last: Last::Unknown,
                },
            );
            let items = state.lives["a"].errands.talks["e"]
                .exchange
                .timeline
                .items();
            let notice = items.iter().find_map(|item| match item {
                Item::Notice(notice) => Some(notice),
                _ => None,
            });
            let expected = Notice::Failed {
                text: String::new(),
                needs_setup: false,
                at_limit,
                resets_at: Some(resets_at),
            };
            assert_eq!(notice, Some(&expected));
            std::fs::remove_dir_all(data).unwrap();
        }
    }

    #[test]
    fn an_answer_that_waits_to_be_told_is_not_lost_with_the_turn() {
        let (mut state, data) = with_sessions();
        // What goes on once that is saved does not run in a test.
        state.store = Store::in_line(data.join("data"), Box::new(|_| {})).unwrap();
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.push(Item::user("do it"));
        live.exchange.timeline.push(Item::Errand(Errand {
            id: "e".into(),
            helper: None,
            worker: None,
            state: errand::State::Done,
            began: 0,
            seconds: 0,
            remembered: 0,
            is_owed: true,
            is_sent: false,
            with: None,
        }));
        live.working_since = Some(1);
        let is_owed = |state: &State| state.errand("a", "e").unwrap().is_owed;
        let agent = state.agent_of("a").unwrap();
        state.say_at_work("a", Message::new(From::User, agent, "and that", &[]));
        assert!(!is_owed(&state));
        state.end_turn("a", Some(Notice::Interrupted), None);
        assert!(is_owed(&state));
        state.store.end();
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_worker_is_told_what_fits_its_conversation() {
        let own = errand::Talk {
            agent: redshift_core::agent::AgentId::ClaudeCode,
            model: None,
            effort: None,
            conversation: None,
            started: false,
            errand: String::new(),
        };
        let mut talk = Talk::new("Do it".into(), Some(own));
        let app = |text: &str, reason| Item::App {
            text: text.into(),
            reason,
        };
        let told = |talk: &Talk| {
            let prompt = talk.prompt();
            (prompt.material.unwrap_or_default(), prompt.text)
        };
        assert!(told(&talk).0.contains("> Do it"));
        assert_eq!(told(&talk).1, WORK);

        talk.exchange.timeline.push(app("Go on", Reason::Limit));
        assert!(told(&talk).0.contains("> Do it"), "it heard nothing yet");
        if let Some(own) = &mut talk.own {
            own.started = true;
        }
        assert_eq!(told(&talk), (String::new(), "Go on".into()));

        talk.exchange.timeline.push(app("Do more", Reason::Errand));
        assert!(told(&talk).0.contains("> Do more"));
        assert!(!told(&talk).0.contains("> Do it"));
        assert_eq!(told(&talk).1, WORK);

        let bot = Talk::new("Look".into(), None);
        assert_eq!(told(&bot).1, PROMPT);
    }

    /// A bot of the user's own, for which they chose `agent` and `model`.
    fn bot_with(state: &mut State, agent: AgentId, model: Option<&str>) -> Helper {
        let model = model.map(str::to_owned);
        let chosen = BotAgent { agent, model };
        let look = Look::default();
        state.workspace.keep_bot("x", look.clone(), Some(chosen));
        Helper {
            bot: BotRef::Own("x".into()),
            name: "X".into(),
            look,
        }
    }

    /// The bot works for the session "a".
    fn works(state: &mut State, helper: Helper) {
        let with = state.means_of_bot("a", &helper);
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.push(Item::Errand(Errand {
            id: "e".into(),
            helper: Some(helper),
            worker: None,
            state: errand::State::Running,
            began: now(),
            seconds: 0,
            remembered: 0,
            is_owed: false,
            is_sent: false,
            with,
        }));
        goes_on(live, "e", false, Vec::new());
    }

    #[test]
    fn a_bot_is_asked_only_by_a_name_that_no_other_has() {
        let (mut state, data) = with_sessions();
        state.workspace.session_mut("a").unwrap().delegation =
            redshift_core::delegation::Delegation::Auto;
        let own = BotRef::Own("r".into());
        let project = BotRef::Project("r".into());
        for bot in [&own, &project] {
            let helper = Helper {
                bot: bot.clone(),
                name: "Review".into(),
                look: Look::default(),
            };
            let live = state.lives.get_mut("a").unwrap();
            live.exchange.timeline.push(Item::User {
                text: "@Review".into(),
                mentions: vec![errand::Mention { at: 0, helper }],
                attachments: Vec::new(),
                quotes: None,
                point: None,
            });
        }
        for (name, expected) in [
            ("Review", None),
            ("Lint", None),
            ("Review (user)", Some(&own)),
            ("@Review (project)", Some(&project)),
        ] {
            let asked = state.can_ask("a", name, "Look");
            let asked = asked.map(|helper| helper.bot);
            assert_eq!(asked.as_ref().ok(), expected, "{name}");
            let worker = state.new_worker("a", "Look", "Look".into(), Some(name));
            let worker = worker.map(|worker| worker.helper.unwrap().bot);
            assert_eq!(worker, asked, "a worker is found in the same way");
        }
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_bot_answers_with_what_was_chosen_for_it_or_with_what_the_session_has() {
        let (mut state, data) = with_sessions();
        let entry = state.workspace.session_mut("a").unwrap();
        entry.agent = AgentId::ClaudeCode;
        entry.model = Some("opus".into());
        entry.effort = Some("high".into());
        state.agents.settings.choose(AgentId::Codex, |choice| {
            choice.model = Some("usual".into());
            choice.effort = Some("low".into());
        });
        let text = |text: &str| Some(text.to_owned());
        let claude = || AgentId::ClaudeCode;
        for (agent, model, expected) in [
            (claude(), None, None),
            (claude(), Some("opus"), None),
            (claude(), Some("gone"), None),
            (
                claude(),
                Some("haiku"),
                Some((claude(), text("haiku"), None)),
            ),
            (
                AgentId::Codex,
                None,
                Some((AgentId::Codex, text("usual"), text("low"))),
            ),
            (
                AgentId::Codex,
                Some("other"),
                Some((AgentId::Codex, text("other"), None)),
            ),
        ] {
            let helper = bot_with(&mut state, agent.clone(), model);
            let means = state.means_of_bot("a", &helper);
            let means = means.map(|means| (means.agent, means.model, means.effort));
            assert_eq!(means, expected, "{agent:?} {model:?}");
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_agent_that_works_decides_how_strict_its_mode_is() {
        use AgentId::{Antigravity, ClaudeCode, Codex};
        use Mode::{AcceptEdits, Ask, Auto, Full};
        let beside = super::super::bots::testing::beside_own();
        for (of_session, of_bot, is_beside, mode, expected) in [
            (ClaudeCode, ClaudeCode, true, Auto, Auto),
            (ClaudeCode, Codex, true, Ask, Ask),
            (ClaudeCode, Codex, true, AcceptEdits, Ask),
            (ClaudeCode, Codex, true, Auto, Ask),
            (ClaudeCode, Codex, true, Full, Ask),
            (ClaudeCode, Antigravity, true, AcceptEdits, AcceptEdits),
            (ClaudeCode, Antigravity, true, Auto, AcceptEdits),
            (ClaudeCode, Antigravity, true, Full, AcceptEdits),
            // What the session's agent refuses is nothing to another.
            (Codex, ClaudeCode, true, Auto, Auto),
            (ClaudeCode, Codex, false, AcceptEdits, AcceptEdits),
            (ClaudeCode, Codex, false, Full, Auto),
            (ClaudeCode, ClaudeCode, false, Full, Auto),
        ] {
            let (mut state, data) = with_sessions();
            if is_beside {
                state.workspace.projects[0].path = beside.clone();
            }
            let entry = state.workspace.session_mut("a").unwrap();
            (entry.agent, entry.mode) = (of_session.clone(), mode);
            let helper = bot_with(&mut state, of_bot.clone(), None);
            works(&mut state, helper);
            let case = format!("{of_bot:?} for {of_session:?}, {mode:?}, {is_beside}");
            assert_eq!(state.errand_mode("a", "e"), expected, "{case}");

            // A worker goes by its own agent in the same way.
            let commission = worker_with_bot(&mut state);
            let live = state.lives.get_mut("a").unwrap();
            live.errands.talks.insert("w".into(), commission.talk);
            assert_eq!(state.errand_mode("a", "w"), expected, "worker, {case}");
            std::fs::remove_dir_all(data).unwrap();
        }
    }

    /// What a new worker gets that is the bot "x".
    fn worker_with_bot(state: &mut State) -> Commission {
        let live = state.lives.get_mut("a").unwrap();
        let runs = std::mem::take(&mut live.errands.runs);
        let helper = live.exchange.timeline.errands().next();
        let helper = helper.and_then(|errand| errand.helper.clone()).unwrap();
        live.exchange.timeline.push(Item::User {
            text: "@X".into(),
            mentions: vec![errand::Mention { at: 0, helper }],
            attachments: Vec::new(),
            quotes: None,
            point: None,
        });
        state.workspace.session_mut("a").unwrap().delegation =
            redshift_core::delegation::Delegation::Auto;
        let commission = state.new_worker("a", "Tests", "Do it".into(), Some("X"));
        state.lives.get_mut("a").unwrap().errands.runs = runs;
        commission.unwrap()
    }

    #[test]
    fn a_worker_that_is_a_bot_works_with_what_was_chosen_for_that() {
        let (mut state, data) = with_sessions();
        let entry = state.workspace.session_mut("a").unwrap();
        (entry.agent, entry.model) = (AgentId::ClaudeCode, Some("opus".into()));
        let models = &mut state.agents.settings.worker_models;
        models.insert(AgentId::ClaudeCode, "haiku".into());
        let helper = bot_with(&mut state, AgentId::ClaudeCode, None);
        works(&mut state, helper);
        for (agent, model, expected, is_named) in [
            (AgentId::ClaudeCode, None, Some("haiku"), false),
            (AgentId::ClaudeCode, Some("opus"), Some("opus"), false),
            (AgentId::ClaudeCode, Some("sonnet"), Some("sonnet"), true),
            (AgentId::Codex, None, None, true),
            (AgentId::Codex, Some("m"), Some("m"), true),
        ] {
            bot_with(&mut state, agent.clone(), model);
            let Commission { talk, with, .. } = worker_with_bot(&mut state);
            let own = talk.own.unwrap();
            assert_eq!(own.agent, agent);
            assert_eq!(own.model.as_deref(), expected, "{agent:?} {model:?}");
            assert_eq!(with.is_some(), is_named, "{agent:?} {model:?}");
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_stricter_mode_of_the_session_holds_for_a_bot_with_another_agent() {
        let (mut state, data) = with_sessions();
        state.workspace.session_mut("a").unwrap().mode = Mode::Auto;
        let helper = bot_with(&mut state, AgentId::Codex, None);
        works(&mut state, helper);
        let mode = |state: &State| state.lives["a"].errands.runs[0].mode;
        state.lives.get_mut("a").unwrap().errands.runs[0].mode = Mode::AcceptEdits;
        state.tighten_errand("a");
        assert_eq!(mode(&state), Mode::AcceptEdits, "no looser");
        state.workspace.session_mut("a").unwrap().mode = Mode::Ask;
        state.tighten_errand("a");
        assert_eq!(mode(&state), Mode::Ask);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_bot_whose_agent_cannot_be_used_says_why_and_does_not_begin() {
        let (mut state, data) = with_sessions();
        let _no_bot = NoBot::new(AgentId::Antigravity);
        for agent in [AgentId::Unknown("later".into()), AgentId::Antigravity] {
            let helper = bot_with(&mut state, agent.clone(), None);
            works(&mut state, helper);
            let why = state.cannot_be_bot(&agent).unwrap();
            let error = state.start_errand("a", "e", None).unwrap_err();
            assert_eq!(error.to_string(), why);
            state.errand_ready("a", "e", "e", None, None);
            let ended = state.errand("a", "e").unwrap();
            assert_eq!((ended.state, ended.is_owed), (errand::State::Failed, true));
            let live = state.lives.get_mut("a").unwrap();
            live.exchange.timeline = redshift_core::timeline::Timeline::default();
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_row_names_what_is_not_the_sessions() {
        let (mut state, data) = with_sessions();
        for (agent, model, expected) in [
            (AgentId::ClaudeCode, None, None),
            (AgentId::ClaudeCode, Some("opus"), Some("Opus")),
            (AgentId::Codex, None, Some("Codex")),
            (AgentId::Codex, Some("m"), Some("Codex · m")),
        ] {
            let helper = bot_with(&mut state, agent, model);
            works(&mut state, helper);
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            let rows = state.chat(screen).rows;
            let row = rows.iter().rev().find_map(|row| match row {
                ChatRow::Errand { errand, .. } => Some(errand.with.clone()),
                _ => None,
            });
            assert_eq!(row.unwrap().as_deref(), expected);
            let live = state.lives.get_mut("a").unwrap();
            live.exchange.timeline = redshift_core::timeline::Timeline::default();
            live.errands.runs.clear();
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    /// Ends at once, and leaves what it runs.
    const LEAVES: &str = "/bin/sleep 60 & echo $!; wait";
    /// Tells what it runs to end, which does not listen, and ends at once.
    const LEAVES_DEAF: &str = "trap 'kill $!; exit' TERM; \
        (trap '' TERM; exec /bin/sleep 60) & echo $!; wait";

    /// A bot that runs a program, and the IDs of both.
    fn with_program(script: &str) -> (Process, [i32; 2]) {
        let (process, child) = process(script);
        let ids = ids(&process, child);
        (process, ids)
    }

    /// The agent of the session "a" asked a bot that runs as `bot`. Returns what the agent hears of
    /// its call.
    fn asked(state: &mut State, bot: Process) -> Receiver<(String, Result<String, String>)> {
        let (agent, heard) = caller(idle());
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.agent = Some(agent);
        live.working_since = Some(now());
        live.exchange.timeline.push(Item::user("Look"));
        live.exchange.timeline.push(Item::Errand(Errand {
            id: "e".into(),
            helper: None,
            worker: None,
            state: errand::State::Running,
            began: now(),
            seconds: 0,
            remembered: 0,
            is_owed: false,
            is_sent: false,
            with: None,
        }));
        goes_on(live, "e", false, Vec::new());
        live.errands.talks.get_mut("e").unwrap().exchange.agent = Some(caller(bot).0);
        live.errands.bot_mut().unwrap().call = Some(Asked {
            session: "a".into(),
            errand: None,
            serial: 1,
            call: "c".into(),
        });
        heard
    }

    fn stop_alone(state: &mut State) {
        let (session, errand) = ("a".into(), "e".into());
        state.perform_errand(ScreenId::WINDOW, Action::StopErrand { session, errand });
    }

    /// What the menu can stop, and whether that is a worker.
    fn in_menu(state: &State) -> Option<(String, bool)> {
        let screen = state.screens.get(ScreenId::WINDOW).unwrap();
        let errand = state.menus(screen).selected.unwrap().errand?;
        Some((errand.id, errand.is_worker))
    }

    /// As the row in the conversation and the panel say.
    fn can_stop(state: &State) -> [bool; 2] {
        let screen = state.screens.get(ScreenId::WINDOW).unwrap();
        let rows = state.chat(screen).rows;
        let mut errands = rows.iter().filter_map(|row| match row {
            ChatRow::Errand { errand, .. } => Some(errand.can_stop),
            _ => None,
        });
        let row = errands.next().unwrap();
        assert_eq!(in_menu(state).is_some(), row, "the menu goes by the same");
        let panel = state.errands_shown(screen).errands;
        [row, panel[0].can_stop]
    }

    #[test]
    fn a_bot_is_stopped_alone_with_what_it_runs_and_the_agent_hears_of_it() {
        let (mut state, data) = with_sessions();
        let (bot, ids) = with_program(LEAVES);
        let heard = asked(&mut state, bot);
        assert_eq!(can_stop(&state), [true; 2]);
        assert_eq!(in_menu(&state), Some(("e".into(), false)));
        stop_alone(&mut state);
        until_gone(ids, "a bot that is stopped");
        assert_eq!(can_stop(&state), [false; 2]);

        let (call, result) = heard.try_recv().unwrap();
        assert_eq!(call, "c");
        assert!(result.unwrap_err().starts_with("The user stopped the bot"));
        let ended = state.errand("a", "e").unwrap();
        assert_eq!(ended.state, errand::State::Stopped);
        assert!(!ended.is_owed, "it is told once");
        let live = &state.lives["a"];
        assert!(live.working_since.is_some() && !live.is_stopping());
        assert!(live.exchange.agent.is_some(), "the agent goes on");
        stop_alone(&mut state);
        assert!(heard.try_recv().is_err(), "it is over");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn an_agent_that_waits_no_more_hears_with_the_next_message_that_its_bot_was_stopped() {
        let (mut state, data) = with_sessions();
        let (bot, ids) = with_program(LEAVES);
        let heard = asked(&mut state, bot);
        state.withdraw_errand_call("a", "c");
        stop_alone(&mut state);
        until_gone(ids, "a bot that nobody waits for");
        assert!(heard.try_recv().is_err());
        let brought = state.bring_reports("a");
        assert_eq!(brought.ids, ["e"]);
        assert!(brought.text.unwrap().contains("The user stopped the bot"));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_bot_that_is_stopped_with_its_agent_is_not_told_to_it() {
        let (mut state, data) = with_sessions();
        let heard = asked(&mut state, idle());
        state.stop("a");
        assert!(heard.try_recv().is_err());
        let ended = state.errand("a", "e").unwrap();
        assert_eq!(
            (ended.state, ended.is_owed),
            (errand::State::Stopped, false)
        );
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn nothing_that_a_bot_runs_goes_on_once_it_is_stopped() {
        for script in [LEAVES, LEAVES_DEAF] {
            for stop in [stop_alone, |state: &mut State| state.stop("a")] {
                let (mut state, data) = with_sessions();
                let (bot, ids) = with_program(script);
                let _heard = asked(&mut state, bot);
                stop(&mut state);
                settle();
                until_gone(ids, script);
                std::fs::remove_dir_all(data).unwrap();
            }
        }
    }

    #[test]
    fn what_agents_run_is_looked_at_while_they_work() {
        let (mut state, data) = with_sessions();
        let _heard = asked(&mut state, idle());
        let work = |state: &mut State| {
            state.refresh();
            let live = &state.lives["a"];
            let bot = live.errands.talks.get("e");
            let bot = bot.and_then(|talk| talk.exchange.agent.as_ref());
            let agent = live.exchange.agent.as_ref();
            [agent, bot].map(|agent| agent.is_some_and(Running::is_working))
        };
        assert_eq!(work(&mut state), [true, true]);
        state.lives.get_mut("a").unwrap().working_since = None;
        assert_eq!(work(&mut state), [false, true]);
        state.lives.get_mut("a").unwrap().errands.runs.clear();
        assert_eq!(work(&mut state), [false, false]);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn nothing_that_an_agent_leaves_goes_on_however_it_ends() {
        use errand::State::{CutOff, Done, Failed, TimedOut};
        for ending in [Done, Failed, TimedOut, CutOff] {
            let (mut state, data) = with_sessions();
            let (bot, ids) = with_program(LEAVES);
            let _heard = asked(&mut state, bot);
            if ending == CutOff {
                state.end_errands("a", ending);
            } else {
                state.end_errand("a", "e", ending, None);
            }
            settle();
            until_gone(ids, "a bot");
            std::fs::remove_dir_all(data).unwrap();
        }
        let (mut state, data) = with_sessions();
        let (process, ids) = with_program(LEAVES);
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.agent = Some(caller(process).0);
        // As before another one of the session begins.
        live.exchange.end_agent();
        settle();
        until_gone(ids, "the session's agent");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_bot_of_a_session_that_is_deleted_is_not_stopped_alone() {
        let (mut state, data) = with_sessions();
        let _heard = asked(&mut state, idle());
        state.removals.push(Removal::begun("a"));
        assert_eq!(can_stop(&state), [false; 2]);
        stop_alone(&mut state);
        assert_eq!(
            state.errand("a", "e").unwrap().state,
            errand::State::Running
        );
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_worker_that_is_stopped_alone_is_owed_to_the_agent_which_gives_out_no_more_work() {
        let (mut state, data) = with_sessions();
        let live = state.lives.get_mut("a").unwrap();
        live.working_since = Some(now());
        live.exchange.timeline.push(Item::Errand(Errand {
            id: "e".into(),
            helper: None,
            worker: Some(Worker {
                id: "w".into(),
                title: "Tests".into(),
            }),
            state: errand::State::Running,
            began: now(),
            seconds: 0,
            remembered: 0,
            is_owed: false,
            is_sent: false,
            with: None,
        }));
        goes_on(live, "w", true, Vec::new());
        live.errands.runs[0].id = "e".into();
        assert_eq!(can_stop(&state), [true; 2]);
        assert_eq!(in_menu(&state), Some(("e".into(), true)));
        stop_alone(&mut state);
        let ended = state.errand("a", "e").unwrap();
        assert_eq!((ended.state, ended.is_owed), (errand::State::Stopped, true));
        assert!(state.lives["a"].request.is_barred());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn waiting_for_the_user_is_no_work() {
        let ago = |seconds| Instant::now().checked_sub(Duration::from_secs(seconds));
        let mut run = Run {
            id: String::new(),
            talk: String::new(),
            is_worker: false,
            is_dismissed: false,
            is_left: false,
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
