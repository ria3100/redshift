// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is known of the agents: whether each can be used, what it offers, and what new sessions
//! begin with.

use std::collections::HashMap;

use redshift_agent::{Agent, Health, Offers, Standing, agent};
use redshift_core::agent::AgentId;
use redshift_core::carry_over::carry_over;
use redshift_core::schedule::BotRef;
use redshift_core::settings::{Defaults, Settings};
use redshift_core::store::Store;
use redshift_core::workspace::{BotAgent, Mode, Session};
use redshift_os::after;

use super::question::About;
use super::schedule::bot_problem;
use super::screen::ScreenId;
use super::{Live, State, refresh_soon, report_error, with};
use crate::check;
use crate::snapshot::{agent_name, models};
use redshift_protocol::contract::{Action, BotAgentItem, NotificationSetting};
use redshift_protocol::message::FoundAgent;

/// Seconds after which an agent that has not answered counts as one that cannot be told about. Its
/// answer still counts when it comes.
const PATIENCE: f64 = 10.0;

#[derive(Default)]
pub(crate) struct Agents {
    known: HashMap<AgentId, Known>,
    /// Told by the agents themselves. [`Agents::offers_of`] has the models of all.
    pub(crate) offers: HashMap<AgentId, Offers>,
    pub(crate) settings: Settings,
    /// The settings could be read, so they can be written without a loss.
    is_read: bool,
    serial: u64,
}

/// What was found out about an agent.
#[derive(Clone)]
pub(crate) enum Found {
    Missing,
    There(Health),
}

#[derive(Default)]
struct Known {
    found: Option<Found>,
    /// The check whose answer is waited for.
    awaited: Option<u64>,
    /// A thread asks for its health.
    asks: bool,
    /// A thread asks for what it offers.
    lists: bool,
}

impl Found {
    pub(crate) fn standing(&self) -> Option<Standing> {
        match self {
            Self::Missing => None,
            Self::There(health) => Some(health.standing),
        }
    }

    /// The user has to do something before it can be used.
    pub(crate) fn needs_setup(&self) -> bool {
        !matches!(self.standing(), Some(Standing::Usable | Standing::Unclear))
    }
}

impl Agents {
    pub(super) fn load(store: &Store) -> Self {
        let settings = report_error("read the settings", store.load_settings());
        let is_read = settings.is_some();
        let offers = report_error("read what agents offer", store.load_offers());
        Self {
            settings: settings.flatten().unwrap_or_default(),
            offers: offers.flatten().unwrap_or_default(),
            is_read,
            ..Self::default()
        }
    }

    pub(super) fn carry_over(&mut self, store: &Store, sessions: &[Session]) {
        if self.is_read && carry_over(&mut self.settings, sessions) {
            report_error("save the settings", store.save_settings(&self.settings));
        }
    }

    /// `None` before the first answer.
    pub(crate) fn found(&self, agent: &AgentId) -> Option<&Found> {
        self.known.get(agent)?.found.as_ref()
    }

    /// All of them, for a report of a problem.
    pub(super) fn report(&self) -> Vec<FoundAgent> {
        let one = |id: AgentId| {
            let found = self.found(&id);
            Some(FoundAgent {
                name: agent(&id)?.name().to_owned(),
                version: match found {
                    Some(Found::There(health)) => health.version.clone(),
                    _ => None,
                },
                is_missing: matches!(found, Some(Found::Missing)),
            })
        };
        AgentId::KNOWN.into_iter().filter_map(one).collect()
    }

    pub(crate) fn is_checked(&self, agent: &AgentId) -> bool {
        let known = self.known.get(agent);
        known.is_some_and(|known| known.awaited.is_some())
    }

    pub(crate) fn needs_setup(&self, agent: &AgentId) -> bool {
        self.found(agent).is_some_and(Found::needs_setup)
    }

    /// The agent of new sessions.
    pub(crate) fn first(&self) -> AgentId {
        self.settings.first_agent(|agent| !self.needs_setup(agent))
    }

    /// The agent of new sessions with a bot: the same, unless it cannot work as one.
    pub(crate) fn first_bot(&self) -> AgentId {
        let first = self.first();
        if can_be_bot(&first) {
            return first;
        }
        let able = || AgentId::KNOWN.into_iter().filter(can_be_bot);
        let ready = able().find(|agent| !self.needs_setup(agent));
        ready.or_else(|| able().next()).unwrap_or(first)
    }

    /// What can be chosen for an agent, as far as it is known.
    pub(crate) fn offers_of(&self, id: &AgentId) -> Offers {
        let mut offers = self.offers.get(id).cloned().unwrap_or_default();
        if let Some(models) = agent(id).and_then(Agent::models) {
            offers.models = models;
        }
        offers
    }

    /// The effort that an agent is started with: none if its model is known not to have it, as the
    /// agent may take another one without a word.
    pub(crate) fn effort_for(
        &self,
        id: &AgentId,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Option<String> {
        let offers = self.offers_of(id);
        effort
            .filter(|effort| !offers.lacks_effort(model, effort))
            .map(str::to_owned)
    }

    /// What a new session of the agent begins with, everywhere.
    pub(crate) fn defaults(&self, id: AgentId) -> Defaults {
        let modes = agent(&id).map_or(&[][..], |agent| agent.abilities().modes);
        let offers = self.offers_of(&id);
        self.settings.defaults(id, modes, &offers)
    }

    /// What a new session of a bot begins with that the user chose an agent for. A model that the
    /// agent does not have any more counts as none.
    pub(crate) fn defaults_of_bot(&self, with: &BotAgent) -> Defaults {
        let defaults = self.defaults(with.agent.clone());
        let offers = self.offers_of(&with.agent);
        let model = with.model.clone();
        let model = model.filter(|model| !offers.lacks_model(model));
        if model.is_none() || model == defaults.model {
            return defaults;
        }
        // How much to think is chosen for a model.
        Defaults {
            model,
            effort: None,
            ..defaults
        }
    }
}

/// `mode`, or the strictest one for an agent that lacks it.
fn mode_in(able: &[Mode], mode: Mode) -> Mode {
    if able.contains(&mode) {
        mode
    } else {
        Mode::Ask
    }
}

pub(crate) fn can_be_bot(id: &AgentId) -> bool {
    #[cfg(test)]
    if testing::NO_BOT.with_borrow(|no_bot| no_bot.as_ref() == Some(id)) {
        return false;
    }
    agent(id).is_some_and(|agent| agent.abilities().instructions)
}

/// Nothing was said in the session yet, and nothing brings back a conversation it had.
pub(crate) fn can_choose_agent(session: &Session, live: Option<&Live>) -> bool {
    session.agent.is_known()
        && !session.started
        && session.title.is_empty()
        && live.is_none_or(|live| {
            live.exchange.timeline.is_empty()
                && live.rewind.is_none()
                && live.working_since.is_none()
        })
}

impl State {
    pub(super) fn perform_agents(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::SetAgent { session, agent } => self.set_agent(&session, agent.into()),
            Action::CheckAgent { agent } => self.check_agent(&agent.into()),
            Action::SetDefaultAgent { agent } => {
                let agent = AgentId::from(agent);
                if agent.is_known() && !self.agents.needs_setup(&agent) {
                    self.agents.settings.agent = Some(agent);
                    self.save_settings();
                }
            }
            Action::SetDefaultMode { mode } => match mode.into() {
                Mode::Full if self.agents.settings.mode != Some(Mode::Full) => {
                    self.ask_user(at, About::FullByDefault);
                }
                mode => self.set_default_mode(mode),
            },
            Action::SetDefaultModel { agent, model } => {
                let agent = AgentId::from(agent);
                let offers = self.agents.offers_of(&agent);
                if agent.is_known() && offers.has_model(model.as_deref()) {
                    self.agents.settings.choose(agent, |choice| {
                        choice.model = model;
                        choice.effort = (choice.effort.take())
                            .filter(|effort| !offers.lacks_effort(choice.model.as_deref(), effort));
                    });
                    self.save_settings();
                }
            }
            Action::SetDefaultEffort { agent, effort } => {
                let agent = AgentId::from(agent);
                let offers = self.agents.offers_of(&agent);
                let choice = self.agents.settings.choices.get(&agent);
                let model = choice.and_then(|choice| choice.model.as_deref());
                if agent.is_known() && offers.has_effort(model, effort.as_deref()) {
                    (self.agents.settings).choose(agent, |choice| choice.effort = effort);
                    self.save_settings();
                }
            }
            Action::SetDefaultDelegation { delegation } => {
                self.agents.settings.delegation = delegation.into();
                self.save_settings();
            }
            Action::SetWorkerModel { agent, model } => {
                let agent = AgentId::from(agent);
                let offers = self.agents.offers_of(&agent);
                if agent.is_known() && offers.has_model(model.as_deref()) {
                    let models = &mut self.agents.settings.worker_models;
                    match model {
                        Some(model) => models.insert(agent, model),
                        None => models.remove(&agent),
                    };
                    self.save_settings();
                }
            }
            Action::SetClearsWorktrees { on } => {
                self.agents.settings.keep_worktrees = !on;
                self.save_settings();
            }
            Action::SetKeepsAwake { on } => {
                self.agents.settings.keeps_awake = on;
                self.save_settings();
            }
            Action::SetNotifications { setting, on } => {
                let notifications = &mut self.agents.settings.notifications;
                *match setting {
                    NotificationSetting::Answers => &mut notifications.answers,
                    NotificationSetting::Done => &mut notifications.done,
                    NotificationSetting::Failures => &mut notifications.failures,
                    NotificationSetting::Sound => &mut notifications.sound,
                } = on;
                self.save_settings();
            }
            Action::SetOptionIsMeta { on } => {
                self.agents.settings.option_is_meta = on;
                self.save_settings();
            }
            Action::SetAutoPushByDefault { on } => {
                self.agents.settings.auto_push = on;
                self.save_settings();
            }
            _ => {}
        }
    }

    pub(super) fn set_default_mode(&mut self, mode: Mode) {
        self.agents.settings.mode = Some(mode);
        self.save_settings();
    }

    pub(super) fn save_settings(&self) {
        let saved = self.store.save_settings(&self.agents.settings);
        report_error("save the settings", saved);
    }

    fn set_agent(&mut self, session: &str, id: AgentId) {
        let has_bot = self
            .workspace
            .session(session)
            .is_some_and(Session::has_bot);
        if self.agents.needs_setup(&id) || (has_bot && !can_be_bot(&id)) {
            return;
        }
        self.change_agent(session, id);
    }

    /// A session that got another bot than it had `before` takes what the user chose for that bot, or
    /// at least an agent that can work as one. That is no choice for the session, so it does not stay when the session comes up as a new one
    /// without the bot.
    pub(super) fn find_agent_for_bot(&mut self, session: &str, before: Option<&BotRef>) {
        let Some(entry) = self.workspace.session(session) else {
            return;
        };
        let Some(bot) = entry.bot_ref() else { return };
        let chosen = |bot: &BotRef| self.workspace.agent_of_bot(&entry.project, bot);
        let is_other = before != Some(&bot);
        // What the last bot brought, and nobody changed.
        let is_of_last = before.and_then(chosen).is_some()
            && entry.began_with.as_ref().is_some_and(|began| {
                (&began.agent, &began.model, &began.effort)
                    == (&entry.agent, &entry.model, &entry.effort)
            });
        let defaults = match chosen(&bot) {
            Some(with) if is_other => self.agents.defaults_of_bot(with),
            None if !can_be_bot(&entry.agent) || (is_other && is_of_last) => {
                self.agents.defaults(self.agents.first_bot())
            }
            _ => return,
        };
        let began = defaults.clone();
        if self.take_on(session, defaults)
            && let Some(entry) = self.workspace.session_mut(session)
            && let Some(kept) = &mut entry.began_with
        {
            kept.agent = began.agent;
        }
    }

    /// The new agent has its own models and efforts, so those are what its new sessions begin with.
    fn change_agent(&mut self, session: &str, id: AgentId) {
        let entry = self.workspace.session(session);
        if entry.is_some_and(|entry| entry.agent != id) {
            self.take_on(session, self.agents.defaults(id));
        }
    }

    /// Gives a session in which nothing was said the agent, the model and how much that thinks.
    fn take_on(&mut self, session: &str, defaults: Defaults) -> bool {
        let Defaults {
            agent: id,
            model,
            effort,
            ..
        } = defaults;
        let Some(agent) = agent(&id) else {
            return false;
        };
        let live = self.lives.get(session);
        let Some(entry) = self
            .workspace
            .session_mut(session)
            .filter(|entry| can_choose_agent(entry, live))
        else {
            return false;
        };
        if let Some(began) = &mut entry.began_with {
            began.model.clone_from(&model);
            began.effort.clone_from(&effort);
        }
        entry.model = model;
        entry.effort = effort;
        if entry.agent != id {
            entry.conversation = id.new_conversation();
            entry.agent = id;
            entry.mode = mode_in(agent.abilities().modes, entry.mode);
            // The commands offered are the other's.
            self.screens.offer_nothing(session);
        }
        self.save_workspace();
        true
    }

    /// What can be chosen for a bot.
    pub(super) fn bot_agents(&self) -> Vec<BotAgentItem> {
        let known = AgentId::KNOWN.into_iter();
        known
            .filter_map(|id| {
                let agent = agent(&id)?;
                Some(BotAgentItem {
                    name: agent.name().to_owned(),
                    problem: bot_problem(&id).or_else(|| self.agent_problem(&id)),
                    models: models(Some(agent), self.agents.offers.get(&id)),
                    id: id.into(),
                })
            })
            .collect()
    }

    /// Why no bot can work with the agent now.
    pub(super) fn cannot_be_bot(&self, id: &AgentId) -> Option<String> {
        if !id.is_known() {
            return Some(tr!("schedules-unknown-agent", agent = agent_name(id)));
        }
        bot_problem(id).or_else(|| self.agent_problem(id))
    }

    /// Why a bot cannot be given `new` in place of `old`. What was chosen before can stay.
    pub(super) fn refuses_for_bot(
        &self,
        old: Option<&BotAgent>,
        new: Option<&BotAgent>,
    ) -> Option<String> {
        let new = new.filter(|new| old != Some(*new))?;
        let name = agent_name(&new.agent);
        if old.is_none_or(|old| old.agent != new.agent)
            && let Some(problem) = self.cannot_be_bot(&new.agent)
        {
            return Some(problem);
        }
        let model = new.model.as_ref()?;
        let offers = self.agents.offers_of(&new.agent);
        (!offers.has_model(Some(model)))
            .then(|| tr!("bots-no-model", agent = name, model = model.clone()))
    }

    pub(super) fn check_agents(&mut self) {
        for agent in AgentId::KNOWN {
            self.check_agent(&agent);
        }
    }

    /// Looks again at those that the user may have set up meanwhile.
    pub(super) fn check_agents_to_set_up(&mut self) {
        for agent in AgentId::KNOWN {
            if self.agents.needs_setup(&agent) {
                self.check_agent(&agent);
            }
        }
    }

    pub(super) fn check_agent(&mut self, id: &AgentId) {
        let Some(agent) = agent(id) else { return };
        self.agents.serial += 1;
        let serial = self.agents.serial;
        let known = self.agents.known.entry(id.clone()).or_default();
        known.awaited = Some(serial);
        let owner = id.clone();
        after(PATIENCE, move || {
            with(|state| state.stop_awaiting(&owner, serial));
            refresh_soon();
        });
        if std::mem::replace(&mut known.asks, true) {
            return;
        }
        let owner = id.clone();
        check::health(agent, move |health| {
            with(|state| state.answered(agent, &owner, health));
            refresh_soon();
        });
    }

    fn stop_awaiting(&mut self, id: &AgentId, serial: u64) {
        if let Some(known) = self.agents.known.get_mut(id)
            && known.awaited == Some(serial)
        {
            known.awaited = None;
            known.found = Some(Found::There(Health {
                version: None,
                standing: Standing::Unclear,
            }));
        }
    }

    fn answered(&mut self, agent: &'static dyn Agent, id: &AgentId, health: Option<Health>) {
        let known = self.agents.known.entry(id.clone()).or_default();
        known.asks = false;
        known.awaited = None;
        let found = health.map_or(Found::Missing, Found::There);
        let is_usable = found.standing() == Some(Standing::Usable);
        known.found = Some(found);
        let lists = is_usable && !std::mem::replace(&mut known.lists, true);
        if is_usable {
            self.look_at_usage(super::usage::STALE);
        }
        if lists {
            let owner = id.clone();
            check::offers(agent, move |offers| {
                with(|state| {
                    if let Some(known) = state.agents.known.get_mut(&owner) {
                        known.lists = false;
                    }
                    if let Some(new) = offers {
                        state.change_offers(owner, |offers| offers.renew(new));
                    }
                });
                refresh_soon();
            });
        }
    }

    /// What an agent offers is kept for the time before it tells it again.
    pub(super) fn change_offers(&mut self, agent: AgentId, change: impl FnOnce(&mut Offers)) {
        let offers = self.agents.offers.entry(agent).or_default();
        let before = offers.clone();
        change(offers);
        if *offers != before {
            let saved = self.store.save_offers(&self.agents.offers);
            report_error("save what an agent offers", saved);
        }
    }
}

#[cfg(test)]
pub(super) mod testing {
    use std::cell::RefCell;

    use super::AgentId;

    thread_local! {
        pub(super) static NO_BOT: RefCell<Option<AgentId>> = const { RefCell::new(None) };
    }

    /// As long as it is there, the agent cannot work as a bot.
    pub(in crate::controller) struct NoBot;

    impl NoBot {
        pub(in crate::controller) fn new(agent: AgentId) -> Self {
            NO_BOT.set(Some(agent));
            Self
        }
    }

    impl Drop for NoBot {
        fn drop(&mut self) {
            NO_BOT.set(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_core::agent::{Effort, Model};
    use redshift_core::draft::Waiting;
    use redshift_core::errand::Said;
    use redshift_core::workspace::{Bot, KnownBot, Look, Place, Worker};

    use super::super::bots::refuses;
    use super::super::question::answered;
    use super::super::testing::with_sessions;
    use super::super::{STATE, perform, shown};
    use super::testing::NoBot;
    use super::*;
    use redshift_protocol::contract::{AcceptedWork, AgentMode, ProgramItem};
    use redshift_protocol::message::{Answer, ToScreen};

    const AT: ScreenId = ScreenId::WINDOW;

    /// The sessions "a", "b" and "c", of which "a" is on the screen.
    struct App(PathBuf);

    impl App {
        fn new() -> Self {
            let (state, data) = with_sessions();
            STATE.set(Some(state));
            Self(data)
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            drop(STATE.take());
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    #[test]
    fn a_report_tells_which_agents_there_are() {
        let _app = App::new();
        let of = |id| agent(&id).unwrap().name();
        let (claude, codex) = (of(AgentId::ClaudeCode), of(AgentId::Codex));
        let told = || {
            let agents = on(|state| state.agents.report());
            let brief = |one: FoundAgent| (one.name, one.version, one.is_missing);
            agents.into_iter().map(brief).collect::<Vec<_>>()
        };
        assert_eq!(told().len(), AgentId::KNOWN.len());
        assert!(told().contains(&(claude.into(), None, false)));
        on(|state| {
            let known = &mut state.agents.known;
            known.entry(AgentId::Codex).or_default().found = Some(Found::Missing);
            let there = Found::There(Health {
                version: Some("2.1.0".into()),
                standing: Standing::Usable,
            });
            known.entry(AgentId::ClaudeCode).or_default().found = Some(there);
        });
        assert!(told().contains(&(claude.into(), Some("2.1.0".into()), false)));
        assert!(told().contains(&(codex.into(), None, true)));
    }

    fn new() -> String {
        new_on(AT, true)
    }

    fn new_on(at: ScreenId, in_folder: bool) -> String {
        let (project, bot) = (None, None);
        perform(
            at,
            Action::NewSession {
                project,
                bot,
                in_folder,
            },
        );
        on(|state| state.screens.selected(at).unwrap().to_owned())
    }

    fn select(session: &str) {
        on(|state| state.select(AT, session));
    }

    fn of(session: &str) -> Session {
        on(|state| state.workspace.session(session).unwrap().clone())
    }

    fn settle(f: impl FnOnce(&mut Settings)) {
        on(|state| f(&mut state.agents.settings));
    }

    fn choose(mode: AgentMode) {
        perform(AT, Action::SetDefaultMode { mode });
    }

    fn mode() -> Option<Mode> {
        on(|state| state.agents.settings.mode)
    }

    /// The IDs of the questions that were sent since the last time.
    fn asked() -> Vec<String> {
        shown(AT, u64::MAX);
        on(|state| {
            let all = std::mem::take(&mut state.for_screens).into_iter();
            all.filter_map(|(_, what)| match what {
                ToScreen::Ask { id, .. } => Some(id),
                _ => None,
            })
            .collect()
        })
    }

    #[test]
    fn an_agent_is_not_started_with_an_effort_that_its_model_lacks() {
        let _app = App::new();
        let id = AgentId::ClaudeCode;
        let with = |model, effort| on(|state| state.agents.effort_for(&id, model, Some(effort)));
        assert_eq!(with(None, "max").as_deref(), Some("max"), "nothing is told");
        on(|state| {
            let level = |id: &str| Effort {
                id: id.to_owned(),
                name: id.to_owned(),
            };
            let offers = state.agents.offers.entry(id.clone()).or_default();
            offers.set_efforts(Some("opus"), vec![level("low"), level("max")]);
            offers.set_efforts(Some("haiku"), Vec::new());
            offers.set_efforts(None, vec![level("low")]);
        });
        assert_eq!(with(Some("opus"), "max").as_deref(), Some("max"));
        assert_eq!(with(Some("opus"), "xhigh"), None);
        assert_eq!(with(Some("haiku"), "low"), None);
        assert_eq!(with(None, "max"), None);
    }

    #[test]
    fn a_new_session_takes_nothing_from_the_one_before() {
        let _app = App::new();
        on(|state| {
            let session = state.workspace.session_mut("a").unwrap();
            session.mode = Mode::Full;
            session.model = Some("m".into());
            session.effort = Some("high".into());
        });
        settle(|settings| settings.mode = Some(Mode::AcceptEdits));
        let session = of(&new());
        assert_eq!(session.mode, Mode::AcceptEdits);
        assert_eq!((session.model, session.effort), (None, None));
    }

    #[test]
    fn a_blank_session_stays_as_it_is_only_on_the_screen() {
        let _app = App::new();
        let blank = new();
        on(|state| state.workspace.session_mut(&blank).unwrap().mode = Mode::Full);
        assert_eq!(new(), blank);
        assert_eq!(of(&blank).mode, Mode::Full);
        select("b");
        assert_eq!(new(), blank);
        assert_eq!(of(&blank).mode, Mode::Auto);
    }

    #[test]
    fn a_blank_session_on_a_screen_keeps_its_bot_its_place_and_what_is_written() {
        let _app = App::new();
        let other = on(|state| state.screens.add(Some("b".into())));
        let blank = new();
        let bot = Bot {
            id: "x".into(),
            name: "x".into(),
            instructions: String::new(),
            symbol: redshift_core::workspace::Symbol::Hammer,
            skills: Vec::new(),
        };
        on(|state| {
            state.workspace.session_mut(&blank).unwrap().project_bot = Some(bot.clone());
            let said = Said::new("half a", Vec::new());
            state.change_drafts(&blank, |drafts| drafts.message.change(said));
        });
        let written = || {
            on(|state| {
                state
                    .drafts
                    .get(&blank)
                    .unwrap()
                    .message
                    .value()
                    .text
                    .clone()
            })
        };
        for at in [AT, other] {
            assert_eq!(new_on(at, false), blank);
            let session = of(&blank);
            assert_eq!(session.project_bot.as_ref(), Some(&bot));
            assert_eq!(session.place, Place::Folder);
            assert_eq!(written(), "half a");
        }
        on(|state| state.workspace.session_mut(&blank).unwrap().place = Place::NewWorktree);
        assert_eq!(new_on(other, true), blank);
        let session = of(&blank);
        assert_eq!(session.place, Place::Folder, "that was named");
        assert_eq!(session.project_bot, Some(bot));
        for at in [AT, other] {
            on(|state| state.select(at, "b"));
        }
        assert_eq!(new_on(AT, false), blank);
        let session = of(&blank);
        assert_eq!(
            (session.project_bot, session.place),
            (None, Place::NewWorktree)
        );
        assert_eq!(written(), "half a");
    }

    #[test]
    fn a_session_with_a_message_that_is_not_said_yet_is_not_used_again() {
        let _app = App::new();
        let blank = new();
        let waiting = Waiting::new("s".into(), Said::new("do", Vec::new()));
        on(|state| state.change_drafts(&blank, |drafts| drafts.wait_with(waiting)));
        assert_ne!(new(), blank);
    }

    #[test]
    fn another_agent_brings_what_its_sessions_begin_with() {
        let _app = App::new();
        settle(|settings| {
            settings.choose(AgentId::Antigravity, |choice| {
                choice.model = Some("g".into());
                choice.effort = Some("low".into());
            });
        });
        let blank = new();
        let agent = String::from(AgentId::Antigravity);
        let session = blank.clone();
        perform(AT, Action::SetAgent { session, agent });
        let session = of(&blank);
        assert_eq!(session.agent, AgentId::Antigravity);
        assert_eq!(session.model.as_deref(), Some("g"));
        assert_eq!(session.effort.as_deref(), Some("low"));
        assert_eq!(session.mode, Mode::Auto);
    }

    #[test]
    fn a_session_offers_only_what_its_agent_can_do() {
        let _app = App::new();
        let session = new();
        let shown = |id: AgentId| {
            let agent = String::from(id);
            let session = session.clone();
            perform(AT, Action::SetAgent { session, agent });
            let chat = on(|state| state.chat(state.screens.get(AT).unwrap()));
            let header = chat.session.unwrap();
            (header.accepts, header.delegation.is_some())
        };
        assert_eq!(shown(AgentId::Codex), (AcceptedWork::Sandboxed, true));
        assert_eq!(shown(AgentId::ClaudeCode), (AcceptedWork::Edits, true));
        let folder = (AcceptedWork::EditsInFolder, true);
        assert_eq!(shown(AgentId::Antigravity), folder);
    }

    #[test]
    fn every_known_agent_can_work_as_a_bot() {
        assert!(AgentId::KNOWN.iter().all(can_be_bot));
    }

    #[test]
    fn a_bot_gets_only_an_agent_that_can_work_as_one() {
        let (_app, _no_bot) = (App::new(), NoBot::new(AgentId::Codex));
        let set = |session: &str, id: AgentId| {
            let (session, agent) = (session.to_owned(), String::from(id));
            perform(AT, Action::SetAgent { session, agent });
        };
        let begin = |bot: Option<&str>| {
            let worker = bot.map(|bot| Worker::Bot(bot.into()));
            on(|state| state.new_session(AT, None, worker, None).unwrap())
        };
        let refused = || {
            let chat = on(|state| state.chat(state.screens.get(AT).unwrap()));
            let refused = chat.agents.into_iter().filter(|it| it.refusal.is_some());
            refused.map(|it| it.id).collect::<Vec<_>>()
        };
        settle(|settings| settings.agent = Some(AgentId::Codex));
        let session = begin(None);
        assert_eq!(of(&session).agent, AgentId::Codex);
        assert_eq!(refused(), [""; 0], "no bot is there");

        // The session is on the screen, and gets the bot as it is.
        assert_eq!(begin(Some("checker")), session);
        assert_eq!(of(&session).agent, AgentId::ClaudeCode);
        assert_eq!(refused(), [String::from(AgentId::Codex)]);
        set(&session, AgentId::Codex);
        assert_eq!(of(&session).agent, AgentId::ClaudeCode, "refused");
        set(&session, AgentId::Antigravity);
        assert_eq!(of(&session).agent, AgentId::Antigravity);
        set(&session, AgentId::ClaudeCode);

        select("a");
        assert_eq!(begin(None), session, "used again");
        assert_eq!(of(&session).agent, AgentId::Codex, "the user's choice");
        select("a");
        assert_eq!(begin(Some("checker")), session);
        assert_eq!(of(&session).agent, AgentId::ClaudeCode);
    }

    fn with_model(agent: AgentId, model: Option<&str>) -> BotAgent {
        let model = model.map(str::to_owned);
        BotAgent { agent, model }
    }

    /// The bot "gravity" has an agent and a model, "free" has none.
    fn with_bots() -> App {
        let app = App::new();
        settle(|settings| {
            settings.agent = Some(AgentId::ClaudeCode);
            for (agent, model) in [
                (AgentId::ClaudeCode, "opus"),
                (AgentId::Antigravity, "usual"),
            ] {
                settings.choose(agent, |choice| {
                    choice.model = Some(model.into());
                    choice.effort = Some("low".into());
                });
            }
        });
        on(|state| {
            let gravity = Some(with_model(AgentId::Antigravity, Some("g")));
            let workspace = &mut state.workspace;
            workspace.keep_bot("gravity", Look::default(), gravity);
            workspace.keep_bot("free", Look::default(), None);
        });
        app
    }

    fn begin(bot: Option<&str>) -> String {
        let worker = bot.map(|bot| Worker::Bot(bot.into()));
        on(|state| state.new_session(AT, None, worker, None).unwrap())
    }

    /// The agent, the model and how much it thinks.
    fn works_with(session: &str) -> (AgentId, Option<String>, Option<String>) {
        let session = of(session);
        (session.agent, session.model, session.effort)
    }

    fn usual(agent: AgentId) -> (AgentId, Option<String>, Option<String>) {
        let is_claude = agent == AgentId::ClaudeCode;
        let model = if is_claude { "opus" } else { "usual" };
        (agent, Some(model.into()), Some("low".into()))
    }

    #[test]
    fn a_session_begins_with_what_was_chosen_for_its_bot() {
        let _app = with_bots();
        let chosen = (AgentId::Antigravity, Some("g".into()), None);
        let session = begin(Some("gravity"));
        assert_eq!(works_with(&session), chosen);

        // On the screen it gets other bots as it is.
        assert_eq!(begin(Some("free")), session);
        assert_eq!(works_with(&session), usual(AgentId::ClaudeCode));
        assert_eq!(begin(Some("gravity")), session);
        assert_eq!(works_with(&session), chosen);

        // It comes up as a new one.
        for (bot, expected) in [
            (None, usual(AgentId::ClaudeCode)),
            (Some("gravity"), chosen.clone()),
            (Some("free"), usual(AgentId::ClaudeCode)),
        ] {
            select("a");
            assert_eq!(begin(bot), session);
            assert_eq!(works_with(&session), expected, "{bot:?}");
        }

        let choose = |with: Option<BotAgent>| {
            on(|state| {
                let workspace = &mut state.workspace;
                workspace.keep_bot("gravity", Look::default(), with);
            });
            select("a");
            works_with(&begin(Some("gravity")))
        };
        let only_agent = Some(with_model(AgentId::Antigravity, None));
        assert_eq!(choose(only_agent), usual(AgentId::Antigravity));
        on(|state| {
            let offers = state.agents.offers.entry(AgentId::Antigravity);
            offers.or_default().models = ["usual", "g"]
                .map(|id| Model {
                    id: id.into(),
                    name: id.into(),
                })
                .into();
        });
        let gone = Some(with_model(AgentId::Antigravity, Some("gone")));
        assert_eq!(choose(gone), usual(AgentId::Antigravity));
    }

    #[test]
    fn what_the_user_chooses_in_the_session_goes_before_what_its_bot_has() {
        let _app = with_bots();
        let session = begin(Some("gravity"));
        let (of, agent) = (session.clone(), AgentId::ClaudeCode.into());
        perform(AT, Action::SetAgent { session: of, agent });
        assert_eq!(begin(Some("gravity")), session);
        assert_eq!(works_with(&session), usual(AgentId::ClaudeCode));
        select("a");
        assert_eq!(begin(Some("gravity")), session, "used again");
        assert_eq!(works_with(&session), usual(AgentId::ClaudeCode));
    }

    #[test]
    fn a_bot_of_a_project_has_what_was_chosen_on_this_mac() {
        let _app = with_bots();
        on(|state| {
            let known = KnownBot {
                agent: Some(with_model(AgentId::Antigravity, Some("g"))),
                ..KnownBot::default()
            };
            let bots = &mut state.workspace.projects[0].bots;
            bots.insert("free".into(), known);
            let bot = Bot {
                id: "free".into(),
                name: "Free".into(),
                instructions: String::new(),
                symbol: redshift_core::workspace::Symbol::Hammer,
                skills: Vec::new(),
            };
            let worker = Some(Worker::ProjectBot(bot));
            state.new_session(AT, None, worker, None).unwrap();
        });
        let session = on(|state| state.screens.selected(AT).unwrap().to_owned());
        assert_eq!(works_with(&session).0, AgentId::Antigravity);
        assert_eq!(begin(Some("free")), session, "the user's own");
        assert_eq!(works_with(&session).0, AgentId::ClaudeCode);
    }

    #[test]
    fn a_bot_changes_nothing_about_what_goes_without_asking() {
        let _app = with_bots();
        for mode in [Mode::Ask, Mode::AcceptEdits, Mode::Auto] {
            settle(|settings| settings.mode = Some(mode));
            select("a");
            assert_eq!(of(&begin(Some("gravity"))).mode, mode);
        }
        let session = begin(None);
        on(|state| state.workspace.session_mut(&session).unwrap().mode = Mode::Ask);
        assert_eq!(begin(Some("gravity")), session);
        assert_eq!(of(&session).mode, Mode::Ask);
    }

    #[test]
    fn a_mode_that_the_new_agent_lacks_becomes_asking() {
        let able = [Mode::Ask, Mode::AcceptEdits, Mode::Full];
        for (mode, expected) in [
            (Mode::Ask, Mode::Ask),
            (Mode::AcceptEdits, Mode::AcceptEdits),
            (Mode::Auto, Mode::Ask),
            (Mode::Full, Mode::Full),
        ] {
            assert_eq!(mode_in(&able, mode), expected);
        }
    }

    #[test]
    fn a_session_whose_bot_brings_another_agent_has_the_limits_of_that_one() {
        let _app = with_bots();
        let beside = crate::profile::bots().parent().unwrap().to_owned();
        settle(|settings| settings.mode = Some(Mode::AcceptEdits));
        for (agent, is_refused) in [(AgentId::Codex, true), (AgentId::ClaudeCode, false)] {
            on(|state| {
                let workspace = &mut state.workspace;
                workspace.projects[0].path.clone_from(&beside);
                let chosen = Some(with_model(agent.clone(), None));
                workspace.keep_bot("free", Look::default(), chosen);
            });
            select("a");
            let worker = Some(Worker::Bot("free".into()));
            let place = Some(Place::Folder);
            let session = on(|state| state.new_session(AT, None, worker, place).unwrap());
            assert_eq!(works_with(&session).0, agent);
            on(|state| {
                let mode = state.workspace.session(&session).unwrap().mode;
                let folder = state.folder(&session).unwrap();
                let works = state.agent_of(&session).unwrap();
                assert_eq!(mode, Mode::AcceptEdits);
                assert_eq!(refuses(works, mode, &folder), is_refused, "{agent:?}");
            });
        }
    }

    #[test]
    fn an_agent_that_cannot_be_used_is_not_exchanged_for_another() {
        let _app = with_bots();
        on(|state| {
            let known = state.agents.known.entry(AgentId::Antigravity);
            known.or_default().found = Some(Found::Missing);
        });
        let session = begin(Some("gravity"));
        assert_eq!(works_with(&session).0, AgentId::Antigravity);
        select("a");
        on(|state| {
            let later = Some(with_model(AgentId::Unknown("later".into()), None));
            let workspace = &mut state.workspace;
            workspace.keep_bot("free", Look::default(), later);
            let worker = Some(Worker::Bot("free".into()));
            assert_eq!(state.new_session(AT, None, worker, None), None);
        });
        assert_eq!(asked().len(), 1, "the user is told");
        assert_eq!(
            on(|state| state.screens.selected(AT).unwrap().to_owned()),
            "a"
        );
    }

    #[test]
    fn a_bot_is_given_only_what_can_be_chosen() {
        let (_app, _no_bot) = (with_bots(), NoBot::new(AgentId::Codex));
        on(|state| {
            let refused = |old: &Option<BotAgent>, new: &Option<BotAgent>| {
                state.refuses_for_bot(old.as_ref(), new.as_ref()).is_some()
            };
            let later = Some(with_model(AgentId::Unknown("later".into()), Some("m")));
            let gone = Some(with_model(AgentId::ClaudeCode, Some("gone")));
            for (old, new, expected) in [
                (
                    &None,
                    &Some(with_model(AgentId::ClaudeCode, Some("opus"))),
                    false,
                ),
                (&None, &Some(with_model(AgentId::ClaudeCode, None)), false),
                (&None, &gone, true),
                (&None, &Some(with_model(AgentId::Codex, None)), true),
                (&None, &later, true),
                (&later, &later, false),
                (&gone, &gone, false),
                (&gone, &None, false),
                (
                    &gone,
                    &Some(with_model(AgentId::Antigravity, Some("gone"))),
                    true,
                ),
            ] {
                assert_eq!(refused(old, new), expected, "{old:?} {new:?}");
            }
        });
        let codex = redshift_protocol::contract::BotAgent {
            agent: AgentId::Codex.into(),
            model: None,
        };
        let save = Action::SaveBot {
            draft: "d".into(),
            project: None,
            bot: None,
            mark: None,
            name: "New".into(),
            body: String::new(),
            symbol: redshift_protocol::contract::BotSymbol::Hammer,
            agent: Some(codex),
        };
        perform(AT, save);
        let saved = on(|state| state.screens.get(AT).unwrap().bot_saved.clone());
        assert!(saved.unwrap().problem.is_some());
    }

    #[test]
    fn an_agent_that_needs_something_first_does_not_become_the_default() {
        let _app = App::new();
        let find = |id: AgentId, standing| {
            let version = None;
            let found = Found::There(Health { version, standing });
            on(|state| state.agents.known.entry(id).or_default().found = Some(found));
        };
        let default = |id: AgentId| {
            let agent = id.into();
            perform(AT, Action::SetDefaultAgent { agent });
            on(|state| state.agents.settings.agent.clone())
        };
        assert_eq!(default(AgentId::Codex), Some(AgentId::Codex), "not known");
        find(AgentId::Antigravity, Standing::SignedOut);
        assert_eq!(default(AgentId::Antigravity), Some(AgentId::Codex));
        find(AgentId::Antigravity, Standing::Unclear);
        assert_eq!(default(AgentId::Antigravity), Some(AgentId::Antigravity));

        // The choice stays, and the settings say what is wrong with it.
        find(AgentId::Antigravity, Standing::SignedOut);
        let settings = on(|state| state.settings(state.screens.get(AT).unwrap()));
        assert_eq!(settings.default_agent, String::from(AgentId::Antigravity));
        let mut agents = settings.agents.iter();
        assert!(agents.any(|agent| agent.id == settings.default_agent && agent.needs_setup));
    }

    #[test]
    fn a_bot_begins_with_the_first_agent_that_is_ready() {
        let (_app, _no_bot) = (App::new(), NoBot::new(AgentId::Codex));
        let first = || on(|state| state.agents.first_bot());
        settle(|settings| settings.agent = Some(AgentId::Antigravity));
        assert_eq!(first(), AgentId::Antigravity);
        settle(|settings| settings.agent = Some(AgentId::Codex));
        on(|state| {
            let known = &mut state.agents.known;
            known.entry(AgentId::ClaudeCode).or_default().found = Some(Found::Missing);
        });
        assert_eq!(first(), AgentId::Antigravity);
        on(|state| {
            let known = &mut state.agents.known;
            known.entry(AgentId::Antigravity).or_default().found = Some(Found::Missing);
        });
        assert_eq!(first(), AgentId::ClaudeCode, "it says what it needs");
    }

    #[test]
    fn a_model_that_cannot_think_so_much_goes_back_to_its_default() {
        let _app = App::new();
        on(|state| {
            let offers = state.agents.offers.entry(AgentId::Antigravity).or_default();
            let named = |id: &str| (id.to_owned(), id.to_owned());
            offers.models = ["g", "h"]
                .map(|id| {
                    let (id, name) = named(id);
                    Model { id, name }
                })
                .to_vec();
            let (id, name) = named("high");
            offers.set_efforts(Some("g"), vec![Effort { id, name }]);
            offers.set_efforts(Some("h"), Vec::new());
        });
        let agent = || String::from(AgentId::Antigravity);
        let model = |id: &str| Action::SetDefaultModel {
            agent: agent(),
            model: Some(id.into()),
        };
        perform(AT, model("g"));
        let effort = |id: &str| Action::SetDefaultEffort {
            agent: agent(),
            effort: Some(id.into()),
        };
        perform(AT, effort("high"));
        let chosen = || on(|state| state.agents.settings.choices[&AgentId::Antigravity].clone());
        assert_eq!(chosen().effort.as_deref(), Some("high"));
        perform(AT, effort("much"));
        perform(AT, model("other"));
        let (now, before) = (chosen(), (Some("g"), Some("high")));
        assert_eq!((now.model.as_deref(), now.effort.as_deref()), before);
        perform(AT, model("h"));
        perform(AT, effort("high"));
        assert_eq!(
            (chosen().model.as_deref(), chosen().effort),
            (Some("h"), None)
        );
    }

    #[test]
    fn workers_get_only_a_model_that_is_offered() {
        let _app = App::new();
        let choose = |model: Option<&str>| {
            let (agent, model) = (AgentId::ClaudeCode.into(), model.map(str::to_owned));
            perform(AT, Action::SetWorkerModel { agent, model });
            on(|state| {
                let models = &state.agents.settings.worker_models;
                models.get(&AgentId::ClaudeCode).cloned()
            })
        };
        assert_eq!(choose(Some("opus")).as_deref(), Some("opus"));
        assert_eq!(choose(Some("other")).as_deref(), Some("opus"));
        assert_eq!(choose(None), None);
    }

    #[test]
    fn full_access_for_all_new_sessions_is_asked_about() {
        let _app = App::new();
        choose(AgentMode::Ask);
        assert_eq!(mode(), Some(Mode::Ask));
        assert_eq!(asked().len(), 0);
        choose(AgentMode::Full);
        let first = asked().remove(0);
        answered(AT, &first, Answer::Cancelled);
        assert_eq!(mode(), Some(Mode::Ask));
        choose(AgentMode::Full);
        let second = asked().remove(0);
        assert_eq!(mode(), Some(Mode::Ask), "not before the answer");
        answered(AT, &second, Answer::Confirmed);
        assert_eq!(mode(), Some(Mode::Full));
        assert_eq!(of(&new()).mode, Mode::Full);
        choose(AgentMode::Full);
        assert_eq!(asked().len(), 0, "it is so already");
    }

    #[test]
    fn a_new_schedule_never_begins_with_full_access() {
        let _app = App::new();
        for (settled, expected) in [(Mode::Full, AgentMode::Auto), (Mode::Ask, AgentMode::Ask)] {
            settle(|settings| settings.mode = Some(settled));
            let agents = on(|state| state.schedule_agents());
            assert_eq!(agents.len(), AgentId::KNOWN.len());
            assert!(agents.iter().all(|agent| agent.mode == expected));
        }
    }

    #[test]
    fn an_agent_that_needs_setup_cannot_be_chosen_for_a_schedule_with_or_without_a_bot() {
        let (mut state, _data) = with_sessions();
        let _no_bot = NoBot::new(AgentId::Codex);
        let signed_out = Found::There(Health {
            version: None,
            standing: Standing::SignedOut,
        });
        let known = state.agents.known.entry(AgentId::Codex).or_default();
        known.found = Some(signed_out);
        let agents = state.schedule_agents().into_iter();
        let barred: Vec<_> = agents.filter(|agent| agent.problem.is_some()).collect();
        let [codex] = &*barred else {
            panic!("{barred:?}");
        };
        assert_eq!(codex.id, String::from(AgentId::Codex));
        assert!(codex.bot_problem.is_some() && codex.problem != codex.bot_problem);
    }

    #[test]
    fn steps_show_if_no_agent_can_be_used_or_the_user_asked_for_them() {
        let (mut state, data) = with_sessions();
        let [first, second, third] = AgentId::KNOWN;
        let mut show = |missing: &[&AgentId], guides: Option<&AgentId>| {
            for id in [&first, &second, &third] {
                let there = Found::There(Health {
                    version: None,
                    standing: Standing::Usable,
                });
                let is_missing = missing.contains(&id);
                let found = if is_missing { Found::Missing } else { there };
                state.agents.known.entry(id.clone()).or_default().found = Some(found);
            }
            state.screens.get_mut(AT).unwrap().guides = guides.cloned();
            let screen = state.screens.get(AT).unwrap();
            let shows = |agents: Vec<ProgramItem>| -> Vec<bool> {
                agents.iter().map(|agent| agent.shows_steps).collect()
            };
            let settings = shows(state.settings(screen).agents);
            (settings, shows(state.chat(screen).agents))
        };
        let (none, all) = (vec![false; 3], vec![true; 3]);
        assert_eq!(show(&[], None), (none.clone(), none.clone()));
        assert_eq!(show(&[&second], None), (none.clone(), none.clone()));
        assert_eq!(show(&[&first, &second, &third], None), (all.clone(), all));
        let asked = show(&[&second], Some(&second));
        assert_eq!(asked, (vec![false, true, false], none));
        std::fs::remove_dir_all(data).unwrap();
    }
}
