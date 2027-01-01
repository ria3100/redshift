// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What waits until something is saved, and what is done when that cannot be. A thread saves, so
//! nothing here holds up the main thread.

use std::io;

use redshift_core::log;
use redshift_core::pull::Pulls;
use redshift_core::saving::{Failing, Trouble};
use redshift_core::store::{Saved, Store};
use redshift_core::workspace::Session;
use redshift_os::on_main;

use super::{State, refresh_soon, report_error, with};
use redshift_protocol::place;

#[derive(Default)]
pub(super) struct Saving {
    /// How many times the screens wait until something is saved.
    holds: usize,
    /// How many things go on once something is saved.
    waits: usize,
    trouble: Option<Trouble>,
}

impl Saving {
    /// What the user is told while something cannot be saved.
    pub(super) fn problem(&self) -> Option<String> {
        Some(match self.trouble? {
            Trouble::DiskFull => tr!("host-unsaved-full"),
            Trouble::Other => tr!("host-unsaved"),
        })
    }

    pub(super) fn holds_screens(&self) -> bool {
        self.holds > 0
    }

    /// What cannot be saved now would be lost if the host ended.
    pub(super) fn is_troubled(&self) -> bool {
        self.trouble.is_some()
    }

    /// Something begins as soon as it is on record.
    pub(super) fn is_awaited(&self) -> bool {
        self.waits > 0
    }
}

/// One that saves on a thread of its own, if there can be one.
pub(super) fn store() -> Store {
    let heard = |trouble| on_main(move || heard(trouble));
    Store::in_line(place::data(), Box::new(heard)).unwrap_or_else(|error| {
        log::could_not("start a thread that saves", &error);
        place::store()
    })
}

/// What can be saved changed.
fn heard(trouble: Option<Trouble>) {
    with(|state| state.save_what_can_be(trouble));
    refresh_soon();
}

impl State {
    /// The workspace is saved again before all else that waits, as it depends on what cannot be.
    fn save_what_can_be(&mut self, trouble: Option<Trouble>) {
        self.saving.trouble = trouble;
        self.save_workspace();
        self.store.go_on();
        self.save_unsaved_drafts();
    }

    /// Goes on with `then` once `files` are saved, or cannot be. `saved` is what saving them returned.
    /// Meanwhile anything may have changed.
    pub(super) fn once_saved(
        &mut self,
        saved: io::Result<()>,
        files: &[Saved<'_>],
        failing: Failing,
        then: impl FnOnce(&mut Self, io::Result<()>) + Send + 'static,
    ) {
        self.saving.waits += 1;
        self.tell_once_saved(saved, files, failing, |state, saved| {
            state.saving.waits -= 1;
            then(state, saved);
        });
    }

    /// As [`Self::once_saved`], for what is no work of its own.
    pub(super) fn tell_once_saved(
        &mut self,
        saved: io::Result<()>,
        files: &[Saved<'_>],
        failing: Failing,
        then: impl FnOnce(&mut Self, io::Result<()>) + Send + 'static,
    ) {
        if saved.is_err() || self.store.is_direct() {
            return then(self, saved);
        }
        let told = move |saved| {
            on_main(move || {
                with(|state| then(state, saved));
                refresh_soon();
            });
        };
        self.store.once_saved(files, failing, Box::new(told));
    }

    /// The screens show what the user stopped or narrowed only once that is on record: after a crash
    /// it would be as before.
    pub(super) fn show_once_saved(&mut self) {
        let saved = self.try_save_workspace();
        self.saving.holds += 1;
        let files = [Saved::Workspace, Saved::Schedules, Saved::Settings];
        self.tell_once_saved(saved, &files, Failing::Tell, |state, _| {
            state.saving.holds -= 1;
            state.refresh();
        });
    }

    pub(super) fn try_save_workspace(&mut self) -> io::Result<()> {
        self.note_work();
        self.forget_said();
        self.store.save_workspace(&self.workspace)
    }

    /// Forgets what the user said about pull requests that no session goes by any more.
    fn forget_said(&mut self) {
        let followed = self.workspace.sessions.iter().map(Session::known_pulls);
        let followed: Vec<_> = followed.collect();
        let live = self.lives.values();
        let shown: Vec<_> = live.filter_map(|live| live.publish.pull_ref()).collect();
        let views = &self.pull_views;
        self.workspace.said.keep(|pull| {
            let has = |pulls: &Pulls| pulls.has(&pull.host, &pull.repository, pull.number);
            views.is_busy(pull)
                || followed.iter().any(has)
                || shown.iter().any(|shown| shown.is_same(pull))
        });
    }

    pub(super) fn save_workspace(&mut self) {
        report_error("save the workspace", self.try_save_workspace());
    }

    pub(super) fn try_save_items(&self, session: &str) -> io::Result<()> {
        self.lives.get(session).map_or(Ok(()), |live| {
            let items = live.exchange.timeline.items();
            self.store.save_items(session, items)
        })
    }

    pub(super) fn save_items(&self, session: &str) {
        report_error("save a conversation", self.try_save_items(session));
    }

    /// Saves everything before the host ends, and waits for that.
    pub(super) fn save_at_last(&mut self) {
        self.begin_last_save();
        self.store.end();
        // It is to say what conversations that could not be saved lack.
        self.save_workspace();
        self.tell_kept_drafts();
    }

    /// Has everything saved as it is now, without waiting for that.
    pub(super) fn begin_last_save(&mut self) {
        for (session, live) in &self.lives {
            if !live.exchange.timeline.is_empty() {
                self.save_items(session);
            }
        }
        self.save_workspace();
        self.save_all_drafts();
    }

    /// The screen may part once what is being written is saved, or cannot be.
    pub(super) fn part_once_saved(&mut self, then: impl FnOnce() + Send + 'static) {
        self.save_all_drafts();
        let sessions = self.drafts.sessions();
        let files: Vec<Saved<'_>> = sessions.iter().map(|id| Saved::Drafts(id)).collect();
        self.store
            .once_saved(&files, Failing::Wait, Box::new(move |_| on_main(then)));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::{Duration, Instant};

    use redshift_core::queue::Queued;
    use redshift_core::timeline::Item;
    use redshift_core::workspace::Mode;

    use super::super::ScreenId;
    use super::super::now;
    use super::super::testing::{take, with_sessions};
    use super::*;
    use redshift_protocol::contract::{Departure, DepartureStage};
    use redshift_protocol::message::{ToScreen, Wish};

    const LONG: Duration = Duration::from_secs(20);

    /// The conversation of "a" cannot be written until its file is removed, which is a folder.
    fn unwritable() -> (State, PathBuf, Receiver<Option<Trouble>>, PathBuf) {
        let (mut state, data) = with_sessions();
        let (tell, heard) = channel();
        let root = data.join("data");
        let tell = move |trouble| {
            let _ = tell.send(trouble);
        };
        state.store = Store::in_line(&root, Box::new(tell)).unwrap();
        let talk = root.join("sessions/a.json");
        std::fs::create_dir_all(talk.join("x")).unwrap();
        (state, data, heard, talk)
    }

    fn on_disk(state: &State) -> redshift_core::workspace::Session {
        state
            .store
            .wait_for(Saved::Workspace, Failing::Tell)
            .unwrap();
        let saved = state.store.load_workspace().unwrap().unwrap();
        saved.session("a").unwrap().clone()
    }

    #[test]
    fn the_app_does_not_quit_by_itself_with_something_unsaved() {
        let (mut state, data, heard, talk) = unwritable();
        state.depart(Wish {
            purpose: Departure::Quit,
            agreed: Vec::new(),
        });
        let begun = Instant::now();
        let after = |seconds| begun + Duration::from_secs(seconds);
        let is_told = |state: &mut State| {
            let sent = take(state, ScreenId::WINDOW);
            sent.contains(&ToScreen::Done)
        };
        state.once_saved(Ok(()), &[Saved::Items("a")], Failing::Drop, |_, _| {});
        assert!(state.work().goes_on(), "that begins once it is saved");
        state.saving.waits = 0;
        assert!(!state.work().goes_on());

        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.push(Item::user("do it"));
        state.save_items("a");
        let trouble = heard.recv_timeout(LONG).unwrap();
        state.save_what_can_be(trouble);
        state.look_at_departure(after(0));
        state.look_at_departure(after(60));
        assert!(!is_told(&mut state));
        assert!(!state.work().goes_on(), "logging out is not held up");
        assert!(state.work().needs_consent());
        let waits_for = |state: &State| {
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            state.departure_item(screen).unwrap().stage
        };
        assert_eq!(waits_for(&state), DepartureStage::Unsaved);
        state.lives.get_mut("b").unwrap().working_since = Some(1);
        assert_eq!(waits_for(&state), DepartureStage::Works);
        state.lives.get_mut("b").unwrap().working_since = None;

        std::fs::remove_dir_all(&talk).unwrap();
        let trouble = heard.recv_timeout(LONG).unwrap();
        state.save_what_can_be(trouble);
        assert!(!state.work().needs_consent());
        state.look_at_departure(after(61));
        state.look_at_departure(after(80));
        assert!(is_told(&mut state));
        state.store.end();
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_host_ends_at_once_although_nothing_can_be_saved() {
        let (mut state, data, _heard, _talk) = unwritable();
        let root = data.join("data");
        for id in ["b", "c"] {
            std::fs::create_dir_all(root.join(format!("sessions/{id}.json/x"))).unwrap();
        }
        let _ = std::fs::remove_file(root.join("workspace.json"));
        std::fs::create_dir_all(root.join("workspace.json/x")).unwrap();
        for live in state.lives.values_mut() {
            live.exchange.timeline.push(Item::user("do it"));
        }
        let begun = Instant::now();
        state.save_at_last();
        assert!(begun.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_conversation_that_cannot_be_saved_keeps_what_tells_of_it() {
        let (mut state, data, heard, talk) = unwritable();
        state
            .workspace
            .session_mut("a")
            .unwrap()
            .queue
            .push(Queued {
                id: "q".into(),
                text: "do it".into(),
                mentions: Vec::new(),
                attachments: Vec::new(),
                quotes: None,
                asks: None,
            });
        let live = state.lives.get_mut("a").unwrap();
        live.working_since = Some(now());
        state.save_workspace();
        let message = state.take_queued("a", "q").unwrap();
        state.say_queued("a", message, &[]);
        state.save_workspace();
        state.lives.get_mut("a").unwrap().working_since = None;
        state.save_items("a");
        state.save_workspace();
        assert_eq!(state.workspace.session("a").unwrap().at_work, None);
        assert_eq!(state.workspace.session("a").unwrap().saying, None);

        let trouble = heard.recv_timeout(LONG).unwrap();
        assert_eq!(trouble, Some(Trouble::Other));
        state.save_what_can_be(trouble);
        assert_eq!(state.saving.problem(), Some(tr!("host-unsaved")));
        let saved = on_disk(&state);
        assert!(saved.at_work.is_some(), "a crash now is still found");
        assert_eq!(saved.saying.unwrap().message.text, "do it");
        assert!(saved.queue.is_empty());

        std::fs::remove_dir_all(&talk).unwrap();
        let trouble = heard.recv_timeout(LONG).unwrap();
        state.save_what_can_be(trouble);
        assert_eq!(state.saving.problem(), None);
        let saved = on_disk(&state);
        assert_eq!((saved.at_work, saved.saying), (None, None));
        let items = state.store.load_items("a").unwrap().unwrap();
        let is_it = |item: &Item| matches!(item, Item::User { text, .. } if text == "do it");
        assert!(items.iter().any(is_it));
        state.store.end();
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_was_written_stays_until_the_conversation_has_it() {
        let (mut state, data, heard, talk) = unwritable();
        let said = |text: &str| redshift_core::errand::Said {
            text: text.into(),
            mentions: Vec::new(),
        };
        state.change_drafts("a", |drafts| drafts.add(&said("do it")));
        state.save_drafts("a");
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.push(Item::user("do it"));
        state.save_items("a");
        state.change_drafts("a", |drafts| {
            *drafts = redshift_core::draft::Drafts::default();
        });
        state.save_drafts("a");
        let trouble = heard.recv_timeout(LONG).unwrap();
        state.save_what_can_be(trouble);
        on_disk(&state);
        let direct = Store::new(data.join("data"));
        let kept = direct.load_drafts("a").unwrap().unwrap();
        assert_eq!(kept.message.value().text, "do it");

        std::fs::remove_dir_all(&talk).unwrap();
        assert_eq!(heard.recv_timeout(LONG).unwrap(), None);
        assert_eq!(direct.load_drafts("a").unwrap(), None);
        assert!(direct.load_items("a").unwrap().is_some());
        state.store.end();
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn screens_wait_only_for_what_narrows() {
        let (mut state, data, _heard, _talk) = unwritable();
        state.workspace.session_mut("a").unwrap().mode = Mode::AcceptEdits;
        state.set_mode("a", Mode::Auto);
        assert!(!state.saving.holds_screens());
        state.set_mode("a", Mode::Ask);
        assert!(state.saving.holds_screens());
        assert!(!state.may_send(ScreenId::WINDOW));
        state.store.end();
        state.store = Store::new(data.join("data"));
        state.saving.holds = 0;
        state.set_mode("a", Mode::Auto);
        state.set_mode("a", Mode::Ask);
        assert!(!state.saving.holds_screens(), "it is saved already");
        std::fs::remove_dir_all(data).unwrap();
    }
}
