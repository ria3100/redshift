// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is known of the agents: whether each can be used, what it offers, and which one begins in a
//! new project.

use std::collections::HashMap;

use redshift_agent::{Agent, Health, Offers, Standing, agent};
use redshift_core::agent::AgentId;
use redshift_core::settings::Settings;
use redshift_core::store::Store;
use redshift_core::workspace::{Mode, Session};

use super::{Live, State, refresh_soon, report_error, with};
use crate::check;
use crate::cocoa::after;
use crate::swift_ui::Action;

/// Seconds after which an agent that has not answered counts as one that cannot be told about. Its
/// answer still counts when it comes.
const PATIENCE: f64 = 10.0;

#[derive(Default)]
pub(crate) struct Agents {
    known: HashMap<AgentId, Known>,
    pub(crate) offers: HashMap<AgentId, Offers>,
    pub(crate) settings: Settings,
    /// The agent whose commands the settings show, as something went wrong with it.
    pub(crate) guides: Option<AgentId>,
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
        let offers = report_error("read what agents offer", store.load_offers());
        Self {
            settings: settings.flatten().unwrap_or_default(),
            offers: offers.flatten().unwrap_or_default(),
            ..Self::default()
        }
    }

    /// `None` before the first answer.
    pub(crate) fn found(&self, agent: &AgentId) -> Option<&Found> {
        self.known.get(agent)?.found.as_ref()
    }

    pub(crate) fn is_checked(&self, agent: &AgentId) -> bool {
        let known = self.known.get(agent);
        known.is_some_and(|known| known.awaited.is_some())
    }

    fn needs_setup(&self, agent: &AgentId) -> bool {
        self.found(agent).is_some_and(Found::needs_setup)
    }

    /// The agent of a project's first session.
    pub(crate) fn first(&self) -> AgentId {
        self.settings.first_agent(|agent| !self.needs_setup(agent))
    }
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
    pub(super) fn perform_agents(&mut self, action: Action) {
        match action {
            Action::SetAgent { session, agent } => self.set_agent(&session, agent.into()),
            Action::CheckAgent { agent } => self.check_agent(&agent.into()),
            Action::SetDefaultAgent { agent } => {
                let agent = AgentId::from(agent);
                if agent.is_known() {
                    self.agents.settings.agent = Some(agent);
                    self.save_settings();
                }
            }
            Action::SetDefaultDelegation { delegation } => {
                self.agents.settings.delegation = delegation.into();
                self.save_settings();
            }
            Action::SetWorkerModel { agent, model } => {
                let agent = AgentId::from(agent);
                if agent.is_known() {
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
            Action::SetAutoPushByDefault { on } => {
                self.agents.settings.auto_push = on;
                self.save_settings();
            }
            _ => {}
        }
    }

    pub(super) fn save_settings(&self) {
        let saved = self.store.save_settings(&self.agents.settings);
        report_error("save the settings", saved);
    }

    /// The new agent has its own models and efforts, so those go back to its defaults.
    fn set_agent(&mut self, session: &str, id: AgentId) {
        let Some(agent) = agent(&id) else { return };
        if self.agents.needs_setup(&id) {
            return;
        }
        let live = self.lives.get_mut(session);
        let Some(entry) = self
            .workspace
            .session_mut(session)
            .filter(|entry| entry.agent != id && can_choose_agent(entry, live.as_deref()))
        else {
            return;
        };
        entry.conversation = id.new_conversation();
        entry.agent = id;
        entry.model = None;
        entry.effort = None;
        if !agent.abilities().modes.contains(&entry.mode) {
            entry.mode = Mode::Ask;
        }
        if let Some(live) = live {
            // The commands offered are the other's.
            live.completion = None;
            live.completing = None;
        }
        self.save_workspace();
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
