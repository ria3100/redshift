// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the end of the app cut off, whether it quit or crashed, and going on with it.

use redshift_core::store::Saved;
use redshift_core::timeline::{AppEnd, Item, Notice, Reason};
use redshift_core::watch::Watch;
use redshift_core::workspace::{Activity, AtWork, Session};

use super::{From, Live, Message, State, now};

/// Told to the agent, in the name of the user.
const CONTINUE: &str = "The app ended while you worked, which cut you off. Continue where you left \
                        off. Your last step may not have been finished, and files may have changed \
                        in the meantime, so look at that first.";
/// The same after messages that it did not hear before.
const BEGIN: &str = "The app ended before you heard what is above. Do it now.";

/// The watch asks again by itself.
fn goes_on_with_watch(session: &Session, last: Option<Reason>) -> bool {
    let watches = |watch: &Watch| watch.is_on() && !watch.paused;
    last == Some(Reason::Watch) && session.watch.as_ref().is_some_and(watches)
}

impl Live {
    /// What a crash now would cut off. Starting over has a record of its own.
    pub(super) fn at_work(&self) -> Option<AtWork> {
        let starts_over = self.redo.as_ref().is_some_and(|redo| redo.runs);
        let works = self.activity() != Activity::Idle && !starts_over;
        works.then(|| AtWork {
            unheard: if self.preparing.is_some() && !self.begins {
                self.waiting.len()
            } else {
                0
            },
            stopped: self.is_given_up(),
        })
    }
}

impl State {
    /// Keeps with each session whether something goes on there.
    pub(super) fn note_work(&mut self) {
        for session in &mut self.workspace.sessions {
            let Some(live) = self.lives.get_mut(&session.id) else {
                continue;
            };
            let work = live.at_work();
            live.noted = work.or(live.noted);
            session.at_work = work;
            // What is on record of the conversation is older, so it lacks how that ended.
            if self.store.is_unsaved(Saved::Items(&session.id)) {
                session.at_work = live.noted;
                session.saying = live.said_last.clone().or(session.saying.take());
            } else if live.said_last.is_some() {
                session.saying = None;
            }
        }
    }

    /// Whether the record says what goes on in the session.
    pub(super) fn is_work_noted(&self, session: &str) -> bool {
        let noted = self.workspace.session(session);
        noted.and_then(|entry| entry.at_work) == self.lives.get(session).and_then(Live::at_work)
    }

    /// Finds what went on when the app crashed.
    pub(super) fn find_cut_off(&mut self) {
        let sessions = self.workspace.sessions.iter_mut();
        let found: Vec<(String, AtWork)> = sessions
            .filter_map(|session| Some((session.id.clone(), session.at_work.take()?)))
            .collect();
        for (session, work) in &found {
            self.open(session);
            let live = self.lives.get(session);
            if live.is_some_and(|live| !live.exchange.timeline.is_over()) {
                self.cut_off(session, AppEnd::Crash, *work);
                self.hear_later(session);
            }
        }
        if !found.is_empty() {
            self.save_workspace();
        }
    }

    /// The app ended while `work` went on in the session.
    pub(super) fn cut_off(&mut self, session: &str, by: AppEnd, work: AtWork) {
        if work.stopped {
            return self.stopped_with_app(session);
        }
        let notice = Notice::CutOff {
            by,
            unheard: work.unheard,
        };
        self.end_turn(session, Some(notice), None);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        // No turn may have run whose end would tell.
        live.exchange.timeline.cut_off(by, work.unheard);
        let last = live.exchange.timeline.last_reason();
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.cut_off = !goes_on_with_watch(entry, last);
            entry.ended = None;
        }
        self.save_items(session);
    }

    /// The app ended while the agent was being stopped, so nothing is to go on.
    fn stopped_with_app(&mut self, session: &str) {
        let runs = self
            .lives
            .get(session)
            .is_some_and(|live| live.working_since.is_some());
        self.end_turn(session, Some(Notice::Interrupted), None);
        if !runs && let Some(live) = self.lives.get_mut(session) {
            live.exchange
                .timeline
                .push(Item::Notice(Notice::Interrupted));
        }
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.queue.hold();
        }
        self.save_items(session);
    }

    /// What the agent did not hear before the app ended goes with the next message.
    pub(super) fn hear_later(&mut self, session: &str) {
        let Some(live) = self.lives.get(session) else {
            return;
        };
        let timeline = &live.exchange.timeline;
        // The watch looks again at what there is to do.
        if timeline.last_reason() == Some(Reason::Watch) {
            return;
        }
        let messages = self.messages_in(session, timeline.unheard());
        if let Some(live) = self.lives.get_mut(session) {
            live.keep_unheard(messages);
        }
    }

    /// The user can have the agent go on with what was cut off.
    pub(super) fn can_continue(&self, session: &str) -> bool {
        let (Some(live), Some(entry)) = (self.lives.get(session), self.workspace.session(session))
        else {
            return false;
        };
        let timeline = &live.exchange.timeline;
        timeline.cut_off_at().is_some()
            && live.activity() == Activity::Idle
            && live.redo.is_none()
            && live.attaching.is_empty()
            && live.held.is_empty()
            // Going on after that is asked about already.
            && entry.limit.is_none()
            && !goes_on_with_watch(entry, timeline.last_reason())
            && self.can_hear(session)
    }

    pub(super) fn continue_cut_off(&mut self, session: &str) {
        self.open(session);
        let Some(agent) = self
            .agent_of(session)
            .filter(|_| self.can_continue(session))
        else {
            return;
        };
        self.mix(session);
        let material = self.renew_request(session);
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.updated_at = now();
            entry.settle();
            entry.bring_back();
        }
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.working_since = Some(now());
        live.waiting = std::mem::take(&mut live.unheard);
        let text = if live.waiting.is_empty() {
            CONTINUE
        } else {
            BEGIN
        };
        live.waiting.push(Message {
            material,
            ..Message::new(From::Resume, agent, text, &[])
        });
        live.exchange.timeline.push(Item::App {
            text: text.to_owned(),
            reason: Reason::CutOff,
        });
        self.prepare(session);
        self.save_items(session);
    }
}

#[cfg(test)]
mod tests {
    use redshift_core::errand::{self, Errand};
    use redshift_core::watch::Watch;

    use super::super::testing::with_sessions;
    use super::*;
    use redshift_protocol::contract::{ChatRow, Interruption};

    fn said(state: &mut State, item: Item) {
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.push(item);
    }

    fn works(state: &mut State) {
        state.lives.get_mut("a").unwrap().working_since = Some(now());
    }

    /// Reads what was saved, as the next launch does after a crash.
    fn launch_again(state: &mut State) {
        state.save_at_last();
        state.workspace = state.store.load_workspace().unwrap().unwrap();
        state.lives.clear();
        state.find_cut_off();
    }

    fn end_of(state: &State) -> Option<AppEnd> {
        let timeline = &state.lives["a"].exchange.timeline;
        match timeline.items().get(timeline.cut_off_at()?)? {
            Item::Notice(Notice::CutOff { by, .. }) => Some(*by),
            _ => None,
        }
    }

    fn marked(state: &State) -> bool {
        state.workspace.session("a").unwrap().cut_off
    }

    #[test]
    fn a_crash_is_found_at_the_next_launch_and_told_once() {
        let (mut state, data) = with_sessions();
        said(&mut state, Item::user("Fix it"));
        works(&mut state);
        launch_again(&mut state);
        assert_eq!(end_of(&state), Some(AppEnd::Crash));
        assert!(marked(&state) && state.can_continue("a"));
        assert_eq!(state.lives.len(), 1, "no other conversation is read");
        let attention = state.workspace.attention(|_| Activity::Idle);
        assert_eq!(attention.len(), 1);

        state.workspace.session_mut("a").unwrap().settle();
        launch_again(&mut state);
        assert!(!marked(&state), "the user saw it");
        state.open("a");
        assert!(state.can_continue("a"), "it is still offered");
        let items = state.lives["a"].exchange.timeline.items().len();
        assert_eq!(items, 2);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn quitting_is_told_apart_from_the_user_who_stops_the_agent() {
        let (mut state, data) = with_sessions();
        said(&mut state, Item::user("Fix it"));
        works(&mut state);
        let work = state.lives["a"].at_work().unwrap();
        state.cut_off("a", AppEnd::Quit, work);
        assert_eq!(end_of(&state), Some(AppEnd::Quit));
        assert!(marked(&state));
        launch_again(&mut state);
        state.open("a");
        assert_eq!(end_of(&state), Some(AppEnd::Quit), "and not a crash");
        assert!(marked(&state) && state.can_continue("a"));
        let screen = state.screens.get(super::super::ScreenId::WINDOW).unwrap();
        let row = state
            .chat(screen)
            .rows
            .into_iter()
            .find_map(|row| match row {
                ChatRow::Interrupted {
                    by, can_continue, ..
                } => Some((by, can_continue)),
                _ => None,
            });
        assert_eq!(row, Some((Interruption::Quit, true)));

        said(&mut state, Item::user("Again"));
        works(&mut state);
        state.end_turn("a", Some(Notice::Interrupted), None);
        state.workspace.session_mut("a").unwrap().settle();
        launch_again(&mut state);
        state.open("a");
        assert_eq!(end_of(&state), None);
        assert!(!marked(&state) && !state.can_continue("a"));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_worker_that_was_at_work_alone_counts_too() {
        let (mut state, data) = with_sessions();
        said(&mut state, Item::user("Fix it"));
        said(
            &mut state,
            Item::Errand(Errand {
                id: "e".into(),
                helper: None,
                worker: Some(errand::Worker {
                    id: "w".into(),
                    title: "Fix".into(),
                }),
                state: errand::State::Running,
                began: 0,
                seconds: 0,
                remembered: 0,
                is_owed: false,
                is_sent: false,
                with: None,
            }),
        );
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.end_turn(1, None);
        live.ended = Some(super::super::delegation::Ended {
            turn: 2,
            at: 0,
            outcome: None,
        });
        launch_again(&mut state);
        assert_eq!(end_of(&state), Some(AppEnd::Crash));
        assert!(state.can_continue("a"));
        let errand = state.lives["a"].exchange.timeline.errands().next().unwrap();
        assert_eq!(
            (errand.state, errand.is_owed),
            (errand::State::CutOff, true)
        );
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_the_agent_did_not_hear_is_kept_for_it() {
        let (mut state, data) = with_sessions();
        said(&mut state, Item::user("Fix it"));
        state.cut_off(
            "a",
            AppEnd::Quit,
            AtWork {
                unheard: 1,
                stopped: false,
            },
        );
        launch_again(&mut state);
        state.open("a");
        let texts = |state: &State| -> Vec<String> {
            let unheard = state.lives["a"].unheard.iter();
            unheard.map(|message| message.text.clone()).collect()
        };
        assert_eq!(texts(&state), ["Fix it"]);

        said(&mut state, Item::user("Never mind"));
        launch_again(&mut state);
        state.open("a");
        assert!(texts(&state).is_empty(), "something else was asked for");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_the_watch_began_is_left_to_it() {
        let (mut state, data) = with_sessions();
        let watch = Watch::new(1, ("github.com", "me/shop"), "work", "work");
        state.workspace.session_mut("a").unwrap().watch = Some(watch);
        let asked = Item::App {
            text: "Fix the checks".into(),
            reason: Reason::Watch,
        };
        said(&mut state, asked);
        works(&mut state);
        launch_again(&mut state);
        assert_eq!(end_of(&state), Some(AppEnd::Crash), "it is said");
        assert!(!marked(&state) && !state.can_continue("a"));
        let watch = &mut state.workspace.session_mut("a").unwrap().watch;
        watch.as_mut().unwrap().paused = true;
        assert!(state.can_continue("a"), "nobody else goes on with it");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn it_is_offered_only_when_the_agent_can_hear_it() {
        let (mut state, data) = with_sessions();
        said(&mut state, Item::user("Fix it"));
        state.cut_off(
            "a",
            AppEnd::Quit,
            AtWork {
                unheard: 0,
                stopped: false,
            },
        );
        assert!(state.can_continue("a"));
        state.workspace.session_mut("a").unwrap().lose_talk(0);
        assert!(!state.can_continue("a"), "only in a new conversation");
        state.workspace.session_mut("a").unwrap().lost = None;
        works(&mut state);
        assert!(!state.can_continue("a"), "it works");
        std::fs::remove_dir_all(data).unwrap();
    }
}
