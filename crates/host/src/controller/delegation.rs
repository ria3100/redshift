// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user, a watch or a schedule asked for goes on across turns of the session's agent while
//! workers are at it. What follows from its end, such as the next message of the queue, waits for
//! that.

use redshift_agent::{Agent, Onward, Wanted};
use redshift_core::attention::Alert;
use redshift_core::delegation::{
    Delegation, Doing, EDITS_AGAIN, MOST_WORKERS, Next, limited, reports,
};
use redshift_core::errand::{
    self, Errand, Helper, Means, REPORTED, STOPPED, Worker, new_title, pointed_at, reported,
    workers,
};
use redshift_core::id::new_id;
use redshift_core::limit::Stage;
use redshift_core::spent::Tally;
use redshift_core::timeline::{Item, Notice, Reason};
use redshift_core::workspace::{Outcome, Session};

use super::bots::Asked;
use super::errand::{Commission, Reports, Talk};
use super::limit::RESUME;
use super::{From, Live, Message, State, edits, go_on_soon, now};
use crate::agent::Running;
use redshift_protocol::contract::Action;

/// For the agent.
const NONE_WANTED: &str = "The user does not want workers in this session now.";
const NO_WORK: &str = "The work is empty.";
const BARRED: &str = "The user stopped a worker, so no worker goes on before the user's next message. \
                      Say briefly what is done and what is not.";
const BOT_WORKS: &str = "A bot is at work for you. Wait for its answer first.";
const ONE_WORKS: &str = "A worker is at work already, and only one can be at a time. End your turn; \
                         you get its report when it is done.";
const HAS_REPORTED: &str = "That worker is done already. End your turn to get its report, and tell it more \
                            after that.";
const NOT_AT_WORK: &str = "That worker is not at work.";
const FORGOTTEN: &str = "That worker cannot go on, as its conversation is gone. Start a new worker \
                         and tell it all it has to know.";
const STARTED: &str = "It is at work. End your turn now; you get its report when it is done.";

/// The last turn of a request that may go on.
pub(super) struct Ended {
    /// Its position in the conversation.
    pub(super) turn: usize,
    /// When that was, in seconds since 1970.
    pub(super) at: i64,
    /// `None` if the user stopped it or the app ended.
    pub(super) outcome: Option<Outcome>,
}

impl Live {
    /// What comes next of the request. Nothing without one: what is still to be told then goes with
    /// the user's next message.
    pub(super) fn next(&self) -> Next {
        if self.working_since.is_none() && self.ended.is_none() {
            return Next::Over;
        }
        self.request.next(self.doing())
    }

    pub(crate) fn asks_to_go_on(&self) -> bool {
        self.next() == Next::Asks
    }

    /// Where the last turn ended, while what was asked for goes on after it.
    pub(crate) fn turn_before_more(&self) -> Option<usize> {
        let turn = self.ended.as_ref()?.turn;
        let goes_on = self.next() != Next::Over && !self.exchange.timeline.ends_request(turn);
        goes_on.then_some(turn)
    }

    /// Seconds since 1970, if the agent goes on by itself after a turn that ended then.
    pub(crate) fn goes_on_since(&self) -> Option<i64> {
        let ended = self.ended.as_ref().filter(|_| self.working_since.is_none());
        let onward = self.exchange.onward() != Onward::Nothing;
        ended.filter(|_| onward).map(|ended| ended.at)
    }

    /// Only the agent's subagents work.
    pub(crate) fn waits_for_subagents(&self) -> bool {
        self.goes_on_since().is_some() && self.exchange.onward() == Onward::Subagents
    }

    /// What the agent would go on with ends as a turn does.
    pub(super) fn take_up(&mut self) {
        if self.goes_on_since().is_some() {
            self.working_since = Some(now());
        }
    }

    /// Nothing works that began with the choice there is.
    pub(crate) fn can_choose_delegation(&self) -> bool {
        self.next() == Next::Over && !self.errands.is_running()
    }

    fn doing(&self) -> Doing {
        let timeline = &self.exchange.timeline;
        let works =
            |errand: &&Errand| errand.worker.is_some() && errand.state == errand::State::Running;
        Doing {
            turn: self.working_since.is_some(),
            workers: timeline.errands().filter(works).count(),
            reports: reports(timeline.items()).count(),
            onward: self.exchange.onward() != Onward::Nothing,
        }
    }
}

/// Whether the session's agent can leave work to workers, and does.
pub(super) fn delegation_of(agent: &dyn Agent, entry: &Session) -> Delegation {
    if can_have_workers(agent) {
        entry.delegation
    } else {
        Delegation::Off
    }
}

pub(crate) fn can_have_workers(agent: &dyn Agent) -> bool {
    agent.abilities().workers
}

impl State {
    pub(super) fn perform_delegation(&mut self, action: Action) {
        match action {
            Action::SetDelegation {
                session,
                delegation,
            } => {
                let live = self.lives.get(&session);
                if live.is_none_or(Live::can_choose_delegation)
                    && let Some(entry) = self.workspace.session_mut(&session)
                {
                    let delegation = delegation.into();
                    entry.delegation_news |= entry.started && entry.delegation != delegation;
                    entry.delegation = delegation;
                }
            }
            Action::ContinueRequest { session } => {
                if let Some(live) = self.lives.get_mut(&session)
                    && live.next() == Next::Asks
                {
                    live.request.go_on();
                    self.settle_request(&session);
                }
            }
            _ => {}
        }
    }

    /// Something new is asked for. Returns what the agent has to hear with it.
    pub(super) fn renew_request(&mut self, session: &str) -> Option<String> {
        let agent = self.agent_of(session)?;
        let entry = self.workspace.session_mut(session)?;
        let live = self.lives.get_mut(session)?;
        if live.next() == Next::Over {
            // Of a request that is over.
            (live.began, live.ended, live.before) = (None, None, None);
            live.spent = Tally::default();
        }
        let agent_now = live.exchange.agent.as_ref();
        let lacks_workers = agent_now.is_some_and(Running::lacks_workers);
        let delegation = if lacks_workers {
            Delegation::Off
        } else {
            delegation_of(agent, entry)
        };
        let can_edit_again = live.request.renew(delegation, live.doing());
        let edits = edits(&live.request);
        if let Some(agent) = &mut live.exchange.agent {
            agent.set_edits(edits);
        }
        if lacks_workers {
            // It knows that it has none. The next one hears the rest.
            return None;
        }
        // In the middle of a turn the agent has the tools that it began with.
        if live.working_since.is_none() && std::mem::take(&mut entry.delegation_news) {
            return Some(delegation.news());
        }
        can_edit_again.then(|| EDITS_AGAIN.to_owned())
    }

    /// The agent uses a tool for workers.
    pub(super) fn wants_worker(&mut self, session: &str, call: String, wanted: Wanted) {
        let Some(call) = self.asked(session, call) else {
            return;
        };
        // Whoever acts on a message has it.
        self.reports_arrived(session);
        let commission = match wanted {
            Wanted::StartWorker { title, work, bot } => {
                self.new_worker(session, &title, work, bot.as_deref())
            }
            Wanted::TellWorker { worker, work } => self.known_worker(session, &worker, &work),
            Wanted::StopWorker { worker } => return self.dismiss_worker(session, &worker, &call),
            _ => return,
        };
        match commission {
            Ok(commission) => {
                let title = commission.worker.as_ref();
                let title = title.map_or_else(String::new, |worker| worker.title.clone());
                if let Some(live) = self.lives.get_mut(session) {
                    live.request.delegate();
                    let edits = edits(&live.request);
                    if let Some(agent) = &mut live.exchange.agent {
                        agent.set_edits(edits);
                    }
                }
                self.begin_errand(session, commission);
                self.answer_call(&call, Ok(&format!("The worker is \"{title}\". {STARTED}")));
            }
            Err(reason) => self.answer_call(&call, Err(&reason)),
        }
    }

    /// Why no worker can begin anything now, for the agent.
    fn can_delegate(&self, session: &str, work: &str) -> Result<&Live, String> {
        let agent = self.agent_of(session).ok_or(NONE_WANTED)?;
        let entry = self.workspace.session(session).ok_or(NONE_WANTED)?;
        let live = self.lives.get(session).ok_or(NONE_WANTED)?;
        let reason = match () {
            () if delegation_of(agent, entry) == Delegation::Off => NONE_WANTED,
            () if work.trim().is_empty() => NO_WORK,
            () if live.request.is_barred() => BARRED,
            () if live.doing().workers >= MOST_WORKERS => ONE_WORKS,
            () if live.errands.has_bot() => BOT_WORKS,
            () => return Ok(live),
        };
        Err(reason.to_owned())
    }

    pub(super) fn new_worker(
        &self,
        session: &str,
        title: &str,
        work: String,
        bot: Option<&str>,
    ) -> Result<Commission, String> {
        let live = self.can_delegate(session, &work)?;
        let entry = self.workspace.session(session).ok_or(NONE_WANTED)?;
        let items = live.exchange.timeline.items();
        let title = match title.trim() {
            "" => return Err("The title is empty.".to_owned()),
            title => new_title(title, items),
        };
        let helper = match bot.map(str::trim).filter(|bot| !bot.is_empty()) {
            Some(bot) => Some(meant(bot, items)?),
            None => None,
        };
        let chosen = (helper.as_ref()).and_then(|helper| self.chosen_for_helper(session, helper));
        let agent = chosen.as_ref().map_or(&entry.agent, |chosen| &chosen.agent);
        let of_bot = chosen.as_ref().and_then(|chosen| chosen.model.as_ref());
        let of_workers = || self.agents.settings.worker_models.get(agent);
        let usual = if *agent == entry.agent {
            (entry.model.clone(), entry.effort.clone())
        } else {
            let defaults = self.agents.defaults(agent.clone());
            (defaults.model, defaults.effort)
        };
        let model = of_bot.or_else(of_workers).or(usual.0.as_ref()).cloned();
        // How much to think is chosen for a model.
        let effort = usual.1.as_deref().filter(|_| model == usual.0);
        let effort = (self.agents).effort_for(agent, model.as_deref(), effort);
        let is_other =
            *agent != entry.agent || (of_bot.is_some() && of_bot != entry.model.as_ref());
        let with = is_other.then(|| Means {
            agent: agent.clone(),
            model: model.clone(),
            effort: effort.clone(),
        });
        let own = errand::Talk {
            agent: agent.clone(),
            model,
            effort,
            conversation: agent.new_conversation(),
            started: false,
            errand: String::new(),
        };
        Ok(Commission {
            helper,
            worker: Some(Worker {
                id: new_id(),
                title,
            }),
            talk: Talk::new(work, Some(own)),
            call: None,
            with,
        })
    }

    fn known_worker(&self, session: &str, name: &str, work: &str) -> Result<Commission, String> {
        let live = self.can_delegate(session, work)?;
        let worker = named(name, live.exchange.timeline.items())?;
        let last = self.errand(session, &worker.id);
        if last.is_some_and(|errand| errand.is_owed) {
            return Err(HAS_REPORTED.to_owned());
        }
        let mut talk = Talk::of(self.saved_errand(session, &worker.id));
        let items = live.exchange.timeline.items();
        if !talk.own.as_ref().is_some_and(|own| own.goes_on_in(items)) {
            return Err(FORGOTTEN.to_owned());
        }
        talk.exchange.timeline.push(Item::App {
            text: work.to_owned(),
            reason: Reason::Errand,
        });
        Ok(Commission {
            helper: last.and_then(|errand| errand.helper.clone()),
            worker: Some(worker),
            talk,
            call: None,
            with: last.and_then(|errand| errand.with.clone()),
        })
    }

    /// The agent stops a worker, so it needs no report.
    fn dismiss_worker(&mut self, session: &str, name: &str, call: &Asked) {
        let items = self.lives.get(session);
        let items = items.map_or(&[][..], |live| live.exchange.timeline.items());
        let worker = match named(name, items) {
            Ok(worker) => worker,
            Err(reason) => return self.answer_call(call, Err(&reason)),
        };
        let works = self.errand(session, &worker.id);
        if works.is_none_or(|errand| errand.state != errand::State::Running) {
            return self.answer_call(call, Err(NOT_AT_WORK));
        }
        if let Some(live) = self.lives.get_mut(session) {
            live.errands.dismiss(&worker.id);
        }
        let notice = Some(Notice::Interrupted);
        self.end_errand(session, &worker.id, errand::State::Stopped, notice);
        let text = "It is stopped. What it changed so far stays; look at the changes.";
        self.answer_call(call, Ok(text));
    }

    /// The worker's agent has the conversation, so it can be resumed.
    pub(super) fn worker_began(&mut self, session: &str, id: &str, conversation: Option<String>) {
        let live = self.lives.get_mut(session);
        let talk = live.and_then(|live| live.errands.talks.get_mut(id));
        if let Some(own) = talk.and_then(|talk| talk.own.as_mut()) {
            if conversation.is_some() {
                own.conversation = conversation;
            }
            own.started = true;
            self.save_errand(session, id);
        }
    }

    /// The worker's agent has the conversation no more.
    pub(super) fn forget_worker(&mut self, session: &str, id: &str) {
        let live = self.lives.get_mut(session);
        if let Some(talk) = live.and_then(|live| live.errands.talks.get_mut(id)) {
            talk.own = None;
        }
    }

    /// Goes on with the request after a turn or a worker of it ended.
    pub(super) fn settle_request(&mut self, session: &str) {
        match self.lives.get(session).map(Live::next) {
            Some(Next::Over) => self.end_request(session),
            Some(Next::Report) => self.begin_report(session),
            Some(Next::Asks) => self.call_user(session, Some(Alert::Question)),
            Some(Next::Waits) | None => {}
        }
    }

    /// Whether a worker can go on that reached the usage limit. If it cannot, it has failed.
    pub(super) fn has_limited_worker(&mut self, session: &str) -> bool {
        let Some(live) = self.lives.get(session) else {
            return false;
        };
        let items = live.exchange.timeline.items();
        let Some(errand) = limited(items) else {
            return false;
        };
        let id = errand.id.clone();
        let own = self.saved_errand(session, errand.talk()).talk;
        let can_go_on = own.is_some_and(|own| own.goes_on_in(items));
        if !can_go_on
            && let Some(live) = self.lives.get_mut(session)
            && let Some(errand) = live.exchange.timeline.errand_mut(&id)
        {
            errand.state = errand::State::Failed;
        }
        can_go_on
    }

    /// Has the worker go on, now that the session's folder is ready.
    pub(super) fn resume_worker(&mut self, session: &str) {
        let Some(live) = self.lives.get(session) else {
            return;
        };
        let items = live.exchange.timeline.items();
        let Some(errand) = limited(items) else {
            return self.end_turn(session, None, Some(Outcome::Done));
        };
        let (id, of) = (errand.id.clone(), errand.talk().to_owned());
        let turn = items
            .iter()
            .rposition(|item| matches!(item, Item::TurnEnd { .. }));
        // The request is one, also in what it changed.
        let changes = turn.and_then(|turn| live.exchange.timeline.changes(turn));
        let before = changes.map(|changes| changes.before.clone());
        let mut talk = Talk::of(self.saved_errand(session, &of));
        talk.exchange.timeline.push(Item::App {
            text: RESUME.to_owned(),
            reason: Reason::Limit,
        });
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.working_since = None;
        live.request.resume();
        // The part before the limit is not known any more.
        live.spent.add(None);
        live.request.delegate();
        live.began = Some(now());
        live.before = before.or(live.before.take());
        live.ended = Some(Ended {
            turn: turn.unwrap_or_default(),
            at: now(),
            outcome: None,
        });
        if let Some(errand) = live.exchange.timeline.errand_mut(&id) {
            errand.state = errand::State::Running;
            errand.is_owed = false;
        }
        live.errands.talks.insert(of.clone(), talk);
        self.screens.close_talks(session, |talk| talk != of);
        self.run_errand(session, &of);
        self.save_items(session);
        self.save_errand(session, &of);
        let live = self.lives.get(session);
        if live.is_some_and(|live| !live.errands.is_running()) {
            // It could not begin, and no turn runs whose end would tell.
            self.settle_request(session);
        }
    }

    /// Begins a turn in which the agent hears of its workers.
    fn begin_report(&mut self, session: &str) {
        let agent = self
            .agent_of(session)
            .filter(|_| self.can_hear(session) && !self.is_rewinding(session));
        let (Some(agent), Some(live)) = (agent, self.lives.get(session)) else {
            return self.keep_reports(session);
        };
        let errands: Vec<&Errand> = reports(live.exchange.timeline.items()).collect();
        let is_stopped = |errand: &&Errand| errand.state == errand::State::Stopped;
        let text = if errands.iter().any(is_stopped) {
            STOPPED
        } else {
            REPORTED
        };
        let limit = self
            .workspace
            .session(session)
            .and_then(|entry| entry.limit);
        let goes_on = limit.is_some_and(|limit| limit.stage == Stage::Resuming)
            && was_at_limit(live.exchange.timeline.items());
        let text = if goes_on {
            format!("{RESUME} {text}")
        } else {
            text.to_owned()
        };
        let ids: Vec<String> = errands.iter().map(|errand| errand.id.clone()).collect();
        let told = self.send_reports(session, &ids);
        if told.is_empty() {
            return self.keep_reports(session);
        }
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.reports = Reports { ids, text: None };
        live.request.begin_turn();
        live.stirs += 1;
        live.working_since = Some(now());
        live.waiting = std::mem::take(&mut live.unheard);
        live.waiting.push(Message {
            material: Some(reported(&told)),
            ..Message::new(From::Workers, agent, &text, &[])
        });
        live.exchange.timeline.push(Item::App {
            text,
            reason: Reason::Workers,
        });
        self.prepare(session);
        self.save_items(session);
    }

    /// The agent cannot hear them now, so they go with the user's next message.
    fn keep_reports(&mut self, session: &str) {
        if let Some(live) = self.lives.get_mut(session) {
            live.request.halt();
        }
        self.end_request(session);
    }

    fn end_request(&mut self, session: &str) {
        let limit = self
            .workspace
            .session(session)
            .and_then(|entry| entry.limit);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let began = live.began.take();
        let before = live.before.take();
        let Some(Ended { turn, outcome, .. }) = live.ended.take() else {
            return;
        };
        let began = began.unwrap_or_else(now);
        let seconds = u64::try_from(now() - began).unwrap_or_default();
        let mut spent = std::mem::take(&mut live.spent);
        if live.errands.leave_behind() || outcome != Some(Outcome::Done) {
            spent.add(None);
        }
        live.exchange
            .timeline
            .end_request(turn, seconds, spent.total());
        let was_stopped = std::mem::take(&mut live.met_limit);
        let limit =
            limit.filter(|_| was_stopped || limited(live.exchange.timeline.items()).is_some());
        let outcome = match limit.map(|limit| limit.stage) {
            // Nothing waits for the reset.
            None => outcome,
            // One that goes on by itself needs nobody.
            Some(Stage::Booked { .. }) => None,
            Some(_) => Some(Outcome::Failed),
        };
        match before.and_then(|before| live.errands.hold_turn(turn, before)) {
            Some(before) => self.capture(session, turn, before),
            None => go_on_soon(session),
        }
        self.save_items(session);
        self.settle_limit(session, outcome);
        self.end_run(session, outcome, began);
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.ended = outcome;
        }
        let is_told = self.end_watch_turn(session, outcome);
        let seen = self.sees(session);
        if let Some(entry) = self.workspace.session_mut(session)
            && !is_told
            && let Some(alert) = entry.end_turn(outcome, seen)
        {
            self.notify(session, alert);
        }
    }
}

/// The bot that is to be the worker, or why it cannot be, for the agent.
fn meant(name: &str, items: &[Item]) -> Result<Helper, String> {
    let known = pointed_at(items);
    let named = name.trim_start_matches('@');
    let found = known.iter().find(|(name, _)| name == named);
    found.map(|(_, helper)| (*helper).clone()).ok_or_else(|| {
        format!(
            "Only a bot that the user pointed at with @ in this conversation can be a worker, and \
             \"{named}\" is none. Leave the bot out."
        )
    })
}

/// The worker of that title, or why there is none, for the agent.
fn named(name: &str, items: &[Item]) -> Result<Worker, String> {
    let known = workers(items);
    let found = known.iter().find(|worker| worker.title == name.trim());
    found.map(|worker| (*worker).clone()).ok_or_else(|| {
        let titles: Vec<String> = known
            .iter()
            .map(|worker| format!("\"{}\"", worker.title))
            .collect();
        match &titles[..] {
            [] => "You have no worker yet. Use `start_worker`.".to_owned(),
            titles => format!("There is no such worker. Yours are: {}.", titles.join(", ")),
        }
    })
}

/// The usage limit ended the agent's last turn.
fn was_at_limit(items: &[Item]) -> bool {
    let end = items
        .iter()
        .rposition(|item| matches!(item, Item::TurnEnd { .. }));
    let before = end.and_then(|end| items.get(end.checked_sub(1)?));
    matches!(
        before,
        Some(Item::Notice(Notice::Failed { at_limit: true, .. }))
    )
}

#[cfg(test)]
mod tests {
    use redshift_core::timeline::Timeline;

    use super::super::testing::with_sessions;
    use super::*;
    use crate::agent::testing::caller;
    use crate::process::testing::idle;

    fn errand(title: &str, state: errand::State) -> Item {
        Item::Errand(Errand {
            id: format!("{title}-1"),
            helper: None,
            worker: Some(Worker {
                id: title.to_lowercase(),
                title: title.to_owned(),
            }),
            state,
            began: 0,
            seconds: 0,
            remembered: 0,
            is_owed: state != errand::State::Running,
            is_sent: false,
            with: None,
        })
    }

    fn live(items: Vec<Item>) -> Live {
        let mut live = Live::default();
        live.exchange.timeline = Timeline::restore(items);
        live
    }

    #[test]
    fn a_worker_thinks_as_much_as_the_session_if_it_has_the_same_model() {
        let (mut state, data) = with_sessions();
        let session = state.workspace.session_mut("a").unwrap();
        session.delegation = Delegation::Auto;
        session.effort = Some("high".into());
        let agent = session.agent.clone();
        let worker = |state: &mut State, of_session: Option<&str>, of_workers: Option<&str>| {
            state.workspace.session_mut("a").unwrap().model = of_session.map(str::to_owned);
            let models = &mut state.agents.settings.worker_models;
            models.clear();
            models.extend(of_workers.map(|model| (agent.clone(), model.to_owned())));
            let commission = state.new_worker("a", "Tests", "Write tests".into(), None);
            let own = commission.unwrap().talk.own.unwrap();
            (own.model, own.effort)
        };
        let is = |model: Option<&str>, effort: Option<&str>| {
            (model.map(str::to_owned), effort.map(str::to_owned))
        };
        let (opus, haiku, high) = (Some("opus"), Some("haiku"), Some("high"));
        assert_eq!(worker(&mut state, None, None), is(None, high));
        assert_eq!(worker(&mut state, opus, None), is(opus, high));
        assert_eq!(
            worker(&mut state, opus, opus),
            is(opus, high),
            "chosen, but the same"
        );
        assert_eq!(worker(&mut state, opus, haiku), is(haiku, None));
        assert_eq!(worker(&mut state, None, haiku), is(haiku, None));

        let offers = state.agents.offers.entry(agent.clone()).or_default();
        offers.set_efforts(opus, Vec::new());
        assert_eq!(
            worker(&mut state, opus, opus),
            is(opus, None),
            "it has none"
        );
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_worker_is_named_by_its_title() {
        let items = [errand("Parser", errand::State::Done)];
        assert_eq!(named(" Parser ", &items).unwrap().id, "parser");
        assert!(named("Lexer", &items).unwrap_err().contains("\"Parser\""));
        assert!(named("Lexer", &[]).unwrap_err().contains("start_worker"));
        assert!(meant("@Reviewer", &items).is_err(), "nobody pointed at it");
    }

    #[test]
    fn nothing_goes_on_by_itself_after_a_launch() {
        let mut live = live(vec![errand("Parser", errand::State::Running)]);
        assert_eq!(live.doing().reports, 1, "it was cut off");
        assert_eq!(live.next(), Next::Over);
        live.working_since = Some(1);
        assert_eq!(live.next(), Next::Waits);
        live.working_since = None;
        live.ended = Some(Ended {
            turn: 0,
            at: 0,
            outcome: Some(Outcome::Done),
        });
        assert_eq!(live.next(), Next::Report);
        assert!(live.works_alone(), "the agent is about to hear of it");
        live.request.halt();
        assert_eq!(live.next(), Next::Over);
        assert!(!live.works_alone());
    }

    #[test]
    fn a_turn_that_ended_with_nothing_to_come_is_not_gone_on_with() {
        let mut live = live(Vec::new());
        live.ended = Some(Ended {
            turn: 0,
            at: 5,
            outcome: Some(Outcome::Done),
        });
        assert_eq!(live.goes_on_since(), None);
        live.take_up();
        assert_eq!(live.working_since, None);
    }

    #[test]
    fn only_the_end_of_the_last_turn_tells_of_the_limit() {
        let limit = || {
            Item::Notice(Notice::Failed {
                text: String::new(),
                needs_setup: false,
                at_limit: true,
                resets_at: None,
            })
        };
        let end = || Item::TurnEnd {
            seconds: 0,
            request: None,
            onward: false,
            spent: None,
            changes: None,
        };
        assert!(was_at_limit(&[
            limit(),
            end(),
            errand("a", errand::State::Done)
        ]));
        assert!(!was_at_limit(&[limit(), end(), end()]));
        assert!(!was_at_limit(&[end()]));
        assert!(!was_at_limit(&[]));
    }

    #[test]
    fn an_agent_that_goes_on_without_workers_is_told_nothing_of_them() {
        let (mut state, data) = with_sessions();
        let entry = state.workspace.session_mut("a").unwrap();
        (entry.delegation, entry.delegation_news) = (Delegation::Always, true);
        let (mut agent, _heard) = caller(idle());
        agent.lose_workers();
        let live = state.lives.entry("a".into()).or_default();
        live.exchange.agent = Some(agent);
        live.request.renew(Delegation::Always, Doing::default());
        assert!(live.request.refuses_edits());
        assert_eq!(state.renew_request("a"), None);
        assert!(!state.lives["a"].request.refuses_edits());
        let entry = state.workspace.session("a").unwrap();
        assert!(entry.delegation_news, "the next agent hears of it");
        state.lives.clear();
        std::fs::remove_dir_all(data).unwrap();
    }
}
