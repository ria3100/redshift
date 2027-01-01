// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How much of the agents' allowances is used. The sessions of an agent share what one of them
//! heard. It is not saved: by the next launch the user may be signed in as someone else.

use std::collections::{HashMap, HashSet};

use redshift_agent::{Offers, Standing};
use redshift_core::agent::AgentId;
use redshift_core::text::visible;
use redshift_core::usage::{Reading, Span, Usage};

use super::{State, now, refresh_soon, with};
use crate::check;
use crate::snapshot::seconds;
use redshift_protocol::contract::{UsageItem, UsageSpan, UsageWindow};

/// Seconds after which an agent that can be asked is asked again when its session is shown.
pub(super) const STALE: i64 = 5 * 60;
/// As that, after a turn and when the user looks closer.
pub(super) const RECENT: i64 = 60;
/// From this part on, an allowance is nearly used up.
const HIGH: f64 = 0.9;

#[derive(Default)]
pub(super) struct Allowances {
    readings: HashMap<AgentId, Reading>,
    /// When each agent was asked last, also without an answer.
    asked: HashMap<AgentId, i64>,
    asks: HashSet<AgentId>,
}

impl Allowances {
    /// When the next value does not hold any more.
    pub(super) fn next(&self, now: i64) -> Option<i64> {
        let readings = self.readings.values();
        readings.filter_map(|reading| reading.next(now)).min()
    }
}

/// `model` is the ID of the one that the session works with, if that is known.
fn item(
    reading: &Reading,
    model: Option<&str>,
    offers: Option<&Offers>,
    now: i64,
) -> Option<UsageItem> {
    // Allowances go by the names of models.
    let name = model.map(|id| offers.map_or(id, |offers| offers.name_of(id)));
    let pool = reading.usage.of(name)?;
    let mut windows: Vec<_> = pool.windows.iter().collect();
    windows.sort_by_key(|window| window.span);
    let windows: Vec<UsageWindow> = windows
        .into_iter()
        .map(|window| {
            let holds = reading.holds(window, now);
            let used = holds.then_some(window.used);
            UsageWindow {
                span: match window.span {
                    Span::FiveHours => UsageSpan::FiveHours,
                    Span::Week => UsageSpan::Week,
                    Span::Month => UsageSpan::Month,
                },
                used,
                is_high: used.is_some_and(|used| used >= HIGH),
                resets_at: window.resets_at.filter(|_| holds).map(seconds),
            }
        })
        .collect();
    let used = windows.iter().filter_map(|window| window.used);
    let used = used.reduce(f64::max)?;
    Some(UsageItem {
        used,
        is_high: used >= HIGH,
        windows,
        models: pool
            .models
            .as_ref()
            .map(|names| visible(&names.join(", ")).into_owned()),
        at: seconds(reading.at),
    })
}

impl State {
    pub(super) fn learn_usage(&mut self, session: &str, usage: Usage) {
        if let Some(entry) = self.workspace.session(session) {
            let agent = entry.agent.clone();
            self.keep_usage(agent, usage);
        }
    }

    pub(super) fn keep_usage(&mut self, agent: AgentId, usage: Usage) {
        let reading = Reading { usage, at: now() };
        self.allowances.readings.insert(agent, reading);
        self.await_times();
    }

    pub(super) fn usage_item(&self, session: &str) -> Option<UsageItem> {
        let entry = self.workspace.session(session)?;
        let using = self
            .lives
            .get(session)
            .and_then(|live| live.using.as_deref());
        item(
            self.allowances.readings.get(&entry.agent)?,
            entry.model.as_deref().or(using),
            self.agents.offers.get(&entry.agent),
            now(),
        )
    }

    /// Asks the agents of the selected sessions, unless they were asked in the last `age` seconds.
    pub(super) fn look_at_usage(&mut self, age: i64) {
        for selected in self.screens.all_selected() {
            if let Some(entry) = self.workspace.session(&selected) {
                self.ask_for_usage(entry.agent.clone(), age);
            }
        }
    }

    fn ask_for_usage(&mut self, id: AgentId, age: i64) {
        let found = self.agents.found(&id);
        let Some(agent) = redshift_agent::agent(&id).filter(|agent| {
            agent.tells_usage()
                && found.is_some_and(|found| found.standing() == Some(Standing::Usable))
        }) else {
            return;
        };
        let now = now();
        let asked = self.allowances.asked.get(&id);
        // The clock may have been set back.
        let is_recent = asked.is_some_and(|asked| (0..age).contains(&(now - asked)));
        if is_recent || !self.screens.is_any_active() || !self.allowances.asks.insert(id.clone()) {
            return;
        }
        self.allowances.asked.insert(id.clone(), now);
        check::usage(agent, move |usage| {
            with(|state| {
                state.allowances.asks.remove(&id);
                if let Some(usage) = usage {
                    state.keep_usage(id, usage);
                }
            });
            refresh_soon();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use redshift_agent::{Context, Event, Model, Retry, Trouble};
    use redshift_core::timeline::{Item, Notice};
    use redshift_core::usage::{Pool, Window};
    use redshift_protocol::contract::Action;

    use super::super::ScreenId;
    use super::super::testing::with_sessions;

    const AT: ScreenId = ScreenId::WINDOW;

    #[test]
    fn what_was_reset_since_is_not_shown_as_used() {
        let window = |span, used, resets_at| Window {
            span,
            used,
            resets_at: Some(resets_at),
        };
        let reading = Reading {
            usage: Usage {
                pools: vec![Pool {
                    models: Some(vec!["Model A".into()]),
                    windows: vec![
                        window(Span::Week, 0.3, 200),
                        window(Span::FiveHours, 0.9, 100),
                    ],
                }],
            },
            at: 10,
        };
        let offers = Offers {
            models: vec![Model {
                id: "a".into(),
                name: "Model A".into(),
            }],
            ..Offers::default()
        };
        let at = |model, now| item(&reading, model, Some(&offers), now);
        let before = at(Some("a"), 50).unwrap();
        assert_eq!((before.used, before.is_high), (0.9, true));
        assert!(before.windows[0].is_high && !before.windows[1].is_high);
        let later = at(Some("a"), 100).unwrap();
        assert_eq!((later.used, later.is_high), (0.3, false));
        assert_eq!(later.windows[0].used, None);
        assert!(!later.windows[0].is_high, "it was reset");
        assert_eq!(later.windows[0].resets_at, None);
        assert_eq!(at(Some("a"), 200), None);
        assert_eq!(at(Some("b"), 50), None);
        assert_eq!(at(None, 50), None);
    }

    #[test]
    fn an_allowance_is_nearly_used_up_from_nine_tenths_on() {
        for (used, is_high) in [(0.89, false), (0.9, true), (1.2, true)] {
            let window = Window {
                span: Span::Week,
                used,
                resets_at: None,
            };
            let pool = Pool {
                models: None,
                windows: vec![window],
            };
            let usage = Usage { pools: vec![pool] };
            let item = item(&Reading { usage, at: 10 }, None, None, 50).unwrap();
            assert_eq!((item.is_high, item.windows[0].is_high), (is_high, is_high));
        }
    }

    #[test]
    fn a_conversation_that_fills_up_says_so_until_it_is_summarized() {
        let (mut state, folder) = with_sessions();
        let shown = |state: &State| {
            let session = state.chat(state.screens.get(AT).unwrap()).session.unwrap();
            session.context.map(|context| context.used)
        };
        let full = |used| {
            Event::Context(Context {
                used,
                limit: 1000,
                compacts_at: None,
            })
        };
        let choose = || Action::SetModel {
            session: "a".into(),
            model: Some("opus".into()),
        };
        state.happened("a", full(700));
        assert_eq!(shown(&state), None, "there is room");
        state.happened("a", full(850));
        assert_eq!(shown(&state), Some(850));
        state.happened("a", Event::Compacted);
        assert_eq!(shown(&state), None);
        let summarized = Item::Notice(Notice::Compacted);
        state.save_items("a");
        let saved = state.store.load_items("a").unwrap().unwrap();
        assert_eq!(saved.last(), Some(&summarized), "it is saved");
        state.happened("a", full(850));
        state.set_up(choose());
        assert_eq!(shown(&state), None, "another model has other limits");
        state.happened("a", full(850));
        state.set_up(choose());
        assert_eq!(shown(&state), Some(850), "it is the same");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_chat_says_when_the_model_is_asked_again() {
        let (mut state, folder) = with_sessions();
        let shown = |state: &State| {
            let chat = state.chat(state.screens.get(AT).unwrap());
            chat.retry.map(|retry| (retry.at, retry.reason))
        };
        let waits = |at| {
            let reason = "Too many\u{202E} requests".into();
            Event::Retries(Some(Retry { at, reason }))
        };
        state.happened("a", Event::TurnStarted);
        state.happened("a", waits(5));
        state.happened("a", waits(9));
        let (at, reason) = shown(&state).unwrap();
        assert!((at - 9.0).abs() < f64::EPSILON);
        assert!(!reason.contains('\u{202E}'));
        state.happened("a", Event::Retries(None));
        assert_eq!(shown(&state), None);
        state.happened("a", waits(5));
        state.happened("a", Event::Broken(Trouble::NoAnswer));
        assert_eq!(shown(&state), None, "nobody asks any more");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_default_model_says_which_it_is() {
        let (mut state, folder) = with_sessions();
        let shown = |state: &State| {
            let session = state.chat(state.screens.get(AT).unwrap()).session.unwrap();
            session.model_name
        };
        let set = |model: Option<&str>| Action::SetModel {
            session: "a".into(),
            model: model.map(str::to_owned),
        };
        state.set_up(set(None));
        assert_eq!(shown(&state), "Default");
        state.happened("a", Event::Using("claude-haiku-5-5".into()));
        assert_eq!(shown(&state), "Default (claude-haiku-5-5)", "not known");
        let agent = state.workspace.session("a").unwrap().agent.clone();
        state.agents.offers.entry(agent).or_default().names = vec![Model {
            id: "claude-haiku-5-5".into(),
            name: "Haiku 5.5".into(),
        }];
        assert_eq!(shown(&state), "Default (Haiku 5.5)");
        state.set_up(set(Some("opus")));
        assert_eq!(shown(&state), "Opus");
        // The agent offered it before.
        state.workspace.session_mut("a").unwrap().model = Some("gone".into());
        assert_eq!(shown(&state), "gone");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
