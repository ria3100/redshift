// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Stopping the agent of a session, and ending it if it does not answer that.

use redshift_agent::Onward;
use redshift_core::errand::State as ErrandState;
use redshift_core::timeline::Notice;
use redshift_core::workspace::Activity;
use redshift_os::after;

use super::{Live, Message, State, now, refresh_soon, with};
use crate::agent::Running;
use redshift_protocol::contract::StopItem;

/// Seconds that an agent gets to end its turn before the user can force that.
const PATIENCE: f64 = 10.0;

/// The user stopped the turn that runs, and it has not ended.
pub(super) struct Stopping {
    /// Tells it from another stop.
    serial: u64,
    /// The user can end the agent by force.
    is_late: bool,
    /// What the user said since.
    said: Vec<Message>,
}

impl Live {
    pub(crate) fn is_stopping(&self) -> bool {
        self.stopping.is_some()
    }

    pub(crate) fn can_force_stop(&self) -> bool {
        self.stopping.as_ref().is_some_and(|stop| stop.is_late)
    }

    /// The user wants nothing more of what goes on.
    pub(super) fn is_given_up(&self) -> bool {
        let stopping = self.stopping.as_ref();
        stopping.is_some_and(|stop| stop.said.is_empty())
    }

    /// Keeps what an agent that is stopped is told, as it may not hear that.
    pub(super) fn keep_said(&mut self, message: &Message) {
        if let Some(stop) = &mut self.stopping {
            stop.said.push(message.clone());
        }
    }
}

impl State {
    pub(super) fn stop(&mut self, session: &str) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if live.activity() == Activity::Idle || live.stopping.is_some() {
            return;
        }
        if live.preparing.take().is_some() {
            let waiting = std::mem::take(&mut live.waiting);
            live.keep_unheard(waiting);
            if live.exchange.onward() != Onward::Nothing {
                self.tell_agent(session, None, Running::interrupt);
            }
            self.end_errands(session, ErrandState::Stopped);
            self.end_turn(session, Some(Notice::Interrupted), None);
            return;
        }
        live.exchange.settle();
        let goes_on = live.goes_on_since().is_some();
        live.take_up();
        // An idle agent would take the stop for one of its next turn.
        let is_working = live.own_activity() != Activity::Idle;
        if live.leaves_errand()
            && let Some(entry) = self.workspace.session_mut(session)
        {
            entry.queue.hold();
        }
        self.end_errands(session, ErrandState::Stopped);
        if is_working {
            if !goes_on {
                self.await_stop(session);
            }
            self.tell_agent(session, None, Running::interrupt);
            if goes_on {
                // No turn runs whose end would tell.
                self.end_turn(session, Some(Notice::Interrupted), None);
            }
        } else {
            // It may have waited for the user to let it go on.
            self.settle_request(session);
        }
    }

    pub(super) fn stop_item(&self, session: &str) -> Option<StopItem> {
        let live = self.lives.get(session)?;
        if self.is_removing(session) {
            return None;
        }
        live.busy_since()?;
        Some(if live.can_force_stop() {
            StopItem::Force
        } else if live.is_stopping() {
            StopItem::Stopping
        } else {
            StopItem::Stop
        })
    }

    fn await_stop(&mut self, session: &str) {
        self.next_serial += 1;
        let serial = self.next_serial;
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.stopping = Some(Stopping {
            serial,
            is_late: false,
            said: Vec::new(),
        });
        let session = session.to_owned();
        after(PATIENCE, move || {
            with(|state| state.stop_is_late(&session, serial));
            refresh_soon();
        });
    }

    pub(super) fn stop_is_late(&mut self, session: &str, serial: u64) {
        let live = self.lives.get_mut(session);
        let stopping = live.and_then(|live| live.stopping.as_mut());
        if let Some(stopping) = stopping.filter(|stop| stop.serial == serial) {
            stopping.is_late = true;
        }
    }

    /// Ends an agent that did not answer the stop, with all that it runs. Does nothing if that turn
    /// is over by now.
    pub(super) fn force_stop(&mut self, session: &str) {
        let live = self.lives.get_mut(session);
        let Some(live) = live.filter(|live| live.can_force_stop()) else {
            return;
        };
        live.exchange.force_end_agent();
        self.stop_ended(session);
    }

    /// The agent that was stopped is gone. What it was told since is said to the next one.
    pub(super) fn stop_ended(&mut self, session: &str) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.exchange.end_agent();
        let said = live.stopping.take().map_or_default(|stop| stop.said);
        self.end_turn(session, Some(Notice::Interrupted), None);
        if !said.is_empty() {
            self.say_again(session, said);
        }
    }

    /// Begins a turn with what was said to an agent that did not hear it.
    fn say_again(&mut self, session: &str, mut said: Vec<Message>) {
        let news = self.renew_request(session);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if let Some(first) = said.first_mut()
            && first.material.is_none()
        {
            first.material = news;
        }
        live.working_since = Some(now());
        live.waiting = std::mem::take(&mut live.unheard);
        live.waiting.append(&mut said);
        self.prepare(session);
        self.save_items(session);
    }
}

#[cfg(test)]
mod tests {
    use redshift_agent::TurnEnd;
    use redshift_core::queue::{QueueState, Queued};
    use redshift_core::timeline::Item;

    use super::super::removal::Removal;
    use super::super::testing::with_sessions;
    use super::super::{From, ScreenId};
    use super::*;
    use crate::snapshot::sidebar::row;
    use redshift_protocol::contract::{ChatRow, Interruption, SessionProgress, SessionStatus};

    /// The session "a" works, and does not hear anything: it has no agent.
    fn working() -> (State, std::path::PathBuf) {
        let (mut state, data) = with_sessions();
        work(&mut state);
        (state, data)
    }

    fn work(state: &mut State) {
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.push(Item::user("Fix it"));
        live.working_since = Some(now());
    }

    fn queued() -> Queued {
        Queued {
            id: "q".into(),
            text: "Next".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        }
    }

    fn serial(state: &State) -> u64 {
        state.lives["a"].stopping.as_ref().unwrap().serial
    }

    fn looks(state: &State) -> (SessionProgress, SessionStatus, [bool; 3]) {
        let screen = state.screens.get(ScreenId::WINDOW).unwrap();
        let chat = state.chat(screen);
        assert_eq!(chat.stop, state.stop_item("a"));
        let sidebar = state.sidebar(screen);
        let menus = state.menus(screen).selected.unwrap();
        (
            chat.progress,
            row(&sidebar, "a").status.clone(),
            [menus.is_working, menus.is_stopping, menus.can_force_stop],
        )
    }

    /// How often the conversation says that the user stopped it, and nothing else that ended it.
    fn stops(state: &State) -> usize {
        let screen = state.screens.get(ScreenId::WINDOW).unwrap();
        let rows = state.chat(screen).rows;
        let mut stops = 0;
        for row in rows {
            match row {
                ChatRow::Interrupted { by, .. } => {
                    assert_eq!(by, Interruption::User);
                    stops += 1;
                }
                ChatRow::Failed { .. } => panic!("it did not fail"),
                _ => {}
            }
        }
        stops
    }

    #[test]
    fn what_can_be_stopped_is_offered() {
        let (mut state, data) = with_sessions();
        assert_eq!(state.stop_item("a"), None);
        work(&mut state);
        assert_eq!(state.stop_item("a"), Some(StopItem::Stop));
        state.stop("a");
        assert_eq!(state.stop_item("a"), Some(StopItem::Stopping));
        state.stop_is_late("a", serial(&state));
        assert_eq!(state.stop_item("a"), Some(StopItem::Force));
        state.removals.push(Removal::begun("a"));
        assert_eq!(state.stop_item("a"), None, "it goes anyway");
        assert!(!looks(&state).2[0], "nor in the menu");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn an_agent_that_does_not_answer_is_ended_when_the_user_says_so() {
        let (mut state, data) = working();
        let entry = state.workspace.session_mut("a").unwrap();
        entry.queue.push(queued());

        state.stop("a");
        let (progress, status) = (SessionProgress::Stopping, SessionStatus::Stopping);
        assert_eq!(
            looks(&state),
            (progress, status.clone(), [true, true, false])
        );
        state.force_stop("a");
        assert!(state.lives["a"].is_stopping(), "it has time to answer");
        let first = serial(&state);
        state.stop("a");
        assert_eq!(serial(&state), first, "pressed again");

        state.stop_is_late("a", first);
        assert_eq!(
            looks(&state),
            (SessionProgress::StopIsLate, status, [true; 3])
        );
        assert_eq!(stops(&state), 0, "never by itself");
        state.force_stop("a");
        assert_eq!(
            looks(&state),
            (SessionProgress::Agent, SessionStatus::Idle, [false; 3])
        );
        assert_eq!(stops(&state), 1);
        let entry = state.workspace.session("a").unwrap();
        assert_eq!(entry.queue_state(now()), QueueState::OnHold);
        assert_eq!(entry.unseen, None, "not failed");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_late_answer_ends_it_as_an_early_one() {
        let (mut state, data) = working();
        state.stop("a");
        state.stop_is_late("a", serial(&state));
        state.turn_ended("a", TurnEnd::Interrupted);
        assert_eq!(state.lives["a"].activity(), Activity::Idle);
        assert!(!state.lives["a"].is_stopping());
        assert_eq!(stops(&state), 1);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn force_is_not_for_a_turn_that_began_since() {
        let (mut state, data) = working();
        state.stop("a");
        let first = serial(&state);
        state.stop_is_late("a", first);
        state.turn_ended("a", TurnEnd::Interrupted);
        state.force_stop("a");
        assert_eq!(stops(&state), 1, "it is over");

        work(&mut state);
        state.force_stop("a");
        assert_eq!(state.lives["a"].activity(), Activity::Working);
        state.stop("a");
        state.stop_is_late("a", first);
        state.force_stop("a");
        assert!(state.lives["a"].is_stopping(), "the time of the first");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_was_said_meanwhile_is_said_again() {
        let (mut state, data) = working();
        state.stop("a");
        let agent = state.agent_of("a").unwrap();
        let live = state.lives.get_mut("a").unwrap();
        live.keep_said(&Message::new(From::User, agent, "Do that", &[]));
        assert!(!live.is_given_up());
        state.stop_is_late("a", serial(&state));
        state.force_stop("a");
        let live = &state.lives["a"];
        assert_eq!(live.activity(), Activity::Working);
        assert!(live.prepares() && !live.is_stopping());
        assert_eq!(live.waiting.len(), 1);
        assert_eq!(live.waiting[0].text, "Do that");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn one_that_is_stopped_as_the_app_ends_was_stopped_by_the_user() {
        for crashes in [true, false] {
            let (mut state, data) = working();
            state.stop("a");
            if crashes {
                state.save_at_last();
                state.workspace = state.store.load_workspace().unwrap().unwrap();
                state.lives.clear();
                state.find_cut_off();
            } else {
                let work = state.lives["a"].at_work().unwrap();
                state.cut_off("a", redshift_core::timeline::AppEnd::Quit, work);
            }
            assert_eq!(stops(&state), 1);
            assert!(!state.can_continue("a"));
            assert!(!state.workspace.session("a").unwrap().cut_off);
            assert_eq!(state.lives["a"].activity(), Activity::Idle);
            std::fs::remove_dir_all(data).unwrap();
        }
    }
}
