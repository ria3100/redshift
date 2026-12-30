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

use super::{State, app_is_active, now, refresh_soon, with};
use crate::check;
use crate::snapshot::seconds;
use crate::swift_ui::contract::{UsageItem, UsageSpan, UsageWindow};

/// Seconds after which an agent that can be asked is asked again when its session is shown.
pub(super) const STALE: i64 = 5 * 60;
/// As that, after a turn and when the user looks closer.
pub(super) const RECENT: i64 = 60;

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
    let known = offers.map_or(&[][..], |offers| &offers.models);
    // Allowances go by the names of models.
    let name = model.map(|id| {
        let model = known.iter().find(|model| model.id == id);
        model.map_or(id, |model| &model.name)
    });
    let pool = reading.usage.of(name)?;
    let mut windows: Vec<_> = pool.windows.iter().collect();
    windows.sort_by_key(|window| window.span);
    let windows: Vec<UsageWindow> = windows
        .into_iter()
        .map(|window| {
            let holds = reading.holds(window, now);
            UsageWindow {
                span: match window.span {
                    Span::FiveHours => UsageSpan::FiveHours,
                    Span::Week => UsageSpan::Week,
                },
                used: holds.then_some(window.used),
                resets_at: window.resets_at.filter(|_| holds).map(seconds),
            }
        })
        .collect();
    let used = windows.iter().filter_map(|window| window.used);
    Some(UsageItem {
        used: used.reduce(f64::max)?,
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

    fn keep_usage(&mut self, agent: AgentId, usage: Usage) {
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
        if is_recent || !app_is_active() || !self.allowances.asks.insert(id.clone()) {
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
    use redshift_agent::Model;
    use redshift_core::usage::{Pool, Window};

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
        let used = |item: Option<UsageItem>| item.map(|item| item.used);
        assert_eq!(used(at(Some("a"), 50)), Some(0.9));
        let later = at(Some("a"), 100).unwrap();
        assert_eq!(later.used, 0.3);
        assert_eq!(later.windows[0].used, None);
        assert_eq!(later.windows[0].resets_at, None);
        assert_eq!(at(Some("a"), 200), None);
        assert_eq!(at(Some("b"), 50), None);
        assert_eq!(at(None, 50), None);
    }
}
