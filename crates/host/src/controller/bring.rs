// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is to go with a message and is not here yet: files that are read, and images that come from
//! a screen in portions. A message waits for those of its own screen that were begun before it. If
//! one of them does not come, the message goes back into its field, as the agent is not to get it
//! without.

use redshift_core::draft::{Lack, Missing};
use redshift_core::id::new_id;
use redshift_protocol::contract::{ComingItem, HeldItem, MissingItem};
use redshift_protocol::message::{Bytes, ToScreen};

use super::mention::Held;
use super::screen::ScreenId;
use super::{Live, State, discard, refresh_soon, report_error, with};
use crate::attach::{self, Attached, Source};

/// The most bytes of one that comes from a screen.
const MOST: u64 = 50_000_000;
const MEGABYTE: u64 = 1_000_000;

/// Something that is to go with a message.
#[derive(Debug)]
pub(super) struct Coming {
    id: String,
    /// Where the user added it.
    from: ScreenId,
    /// What came by now of one that the screen sends.
    came: Option<Vec<u8>>,
}

impl Coming {
    /// Files of this Mac are read.
    pub(super) fn files(id: String, from: ScreenId) -> Self {
        Self {
            id,
            from,
            came: None,
        }
    }
}

impl Live {
    /// The IDs of what comes from the screen.
    pub(super) fn coming_from(&self, at: ScreenId) -> Vec<String> {
        let from_there = self.attaching.iter().filter(|coming| coming.from == at);
        from_there.map(|coming| coming.id.clone()).collect()
    }

    fn is_coming(&self, id: &str) -> bool {
        self.attaching.iter().any(|coming| coming.id == id)
    }

    pub(super) fn awaits(&self, ids: &[String]) -> bool {
        ids.iter().any(|id| self.is_coming(id))
    }

    fn take_coming(&mut self, id: &str) -> Option<Coming> {
        let index = self.attaching.iter().position(|coming| coming.id == id)?;
        Some(self.attaching.remove(index))
    }
}

/// Bytes of what the screen brings came.
pub fn take_portion(at: ScreenId, id: &str, from: u64, of: u64, data: Bytes) {
    with(|state| state.take_portion(at, id, (from, of), data));
}

impl State {
    /// The screen sends an image, maybe again.
    pub(super) fn bring(&mut self, at: ScreenId, session: &str, id: String) {
        self.open(session);
        let was_here = self.change_drafts(session, |drafts| {
            drafts.missing.retain(|missing| missing.id != id);
            drafts.has_taken(&id)
        });
        let has_room = !was_here && self.room_to_attach(at, session, 1) > 0;
        match self.lives.get_mut(session) {
            Some(live) if live.is_coming(&id) => {}
            Some(live) if has_room => live.attaching.push(Coming {
                id,
                from: at,
                came: Some(Vec::new()),
            }),
            _ => self.send_to(at, ToScreen::Brought { id }),
        }
    }

    fn take_portion(&mut self, at: ScreenId, id: &str, (from, of): (u64, u64), Bytes(data): Bytes) {
        let found = self.lives.iter_mut().find_map(|(session, live)| {
            let mut all = live.attaching.iter_mut();
            let coming = all.find(|coming| coming.from == at && coming.id == id)?;
            Some((session.clone(), coming.came.as_mut()?))
        });
        // It may have been on its way when that ended.
        let Some((session, came)) = found else {
            return;
        };
        let here = count(came);
        let then = here + count(&data);
        if of > MOST {
            return self.did_not_come(&session, id, Lack::TooLarge);
        }
        if from != here || then > of || (data.is_empty() && then < of) {
            return self.did_not_come(&session, id, Lack::Lost);
        }
        came.extend(data);
        if then < of {
            return;
        }
        let image = Source::Image(std::mem::take(came));
        let (owner, name) = (session.clone(), id.to_owned());
        let begun = self.store.files_folder(&session).and_then(|folder| {
            attach::read(vec![image], folder, move |attached| {
                with(|state| state.attached(at, &owner, &name, attached));
                refresh_soon();
            })
        });
        if report_error("attach an image", begun).is_none() {
            self.did_not_come(&session, id, Lack::Lost);
        }
    }

    /// Files were read, or an image that the screen brought.
    pub(super) fn attached(&mut self, at: ScreenId, session: &str, id: &str, attached: Attached) {
        let Some(live) = self.lives.get_mut(session) else {
            // The session is gone, and the folder with it unless a copy was made since.
            if self.workspace.session(session).is_none() {
                report_error("remove images", self.store.remove_session(session));
            }
            return;
        };
        let Some(coming) = live.attaching.iter().find(|coming| coming.id == id) else {
            attached.files.into_iter().for_each(discard);
            return;
        };
        let is_brought = coming.came.is_some();
        if is_brought && !attached.failed.is_empty() {
            return self.did_not_come(session, id, Lack::Lost);
        }
        live.take_coming(id);
        self.change_drafts(session, |drafts| {
            drafts.attachments_mut().extend(attached.files);
            if is_brought {
                drafts.took(id);
            }
        });
        if is_brought {
            self.save_drafts(session);
            self.send_to(at, ToScreen::Brought { id: id.to_owned() });
        }
        self.tell_not_attached(at, &attached.failed);
        self.go_on_with_held(session);
    }

    /// The user does not want it, or saw that it is missing.
    pub(super) fn stop_bringing(&mut self, session: &str, id: &str) {
        if self.workspace.session(session).is_none() {
            return;
        }
        self.change_drafts(session, |drafts| {
            drafts.missing.retain(|missing| missing.id != id);
        });
        self.save_drafts(session);
        let live = self.lives.get_mut(session);
        if live.and_then(|live| live.take_coming(id)).is_some() {
            self.go_on_with_held(session);
        }
    }

    /// The connection of the screen ended. Its app sends all again with the next one.
    pub(super) fn break_off_brings(&mut self, at: ScreenId) {
        let all = self.lives.iter().flat_map(|(session, live)| {
            let brought = live.attaching.iter().filter(|coming| coming.came.is_some());
            let brought = brought.filter(|coming| coming.from == at);
            brought.map(|coming| (session.clone(), coming.id.clone()))
        });
        for (session, id) in all.collect::<Vec<_>>() {
            self.did_not_come(&session, &id, Lack::Lost);
        }
    }

    /// The session goes, and what comes for it is not needed.
    pub(super) fn end_brings(&mut self, session: &str) {
        let live = self.lives.get_mut(session);
        let all = live.map_or_default(|live| std::mem::take(&mut live.attaching));
        for coming in all.into_iter().filter(|coming| coming.came.is_some()) {
            self.send_to(coming.from, ToScreen::Brought { id: coming.id });
        }
    }

    fn did_not_come(&mut self, session: &str, id: &str, why: Lack) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let Some(coming) = live.take_coming(id) else {
            return;
        };
        if let Some(redo) = &mut live.redo {
            redo.let_go_of(id);
        }
        let waits = |held: &mut Held| held.awaits.iter().any(|other| other == id);
        let back: Vec<_> = live.held.extract_if(.., waits).collect();
        self.change_drafts(session, |drafts| {
            drafts.missing.push(Missing {
                id: id.to_owned(),
                name: tr!("attach-pasted"),
                why,
            });
            for held in &back {
                drafts.give_back(&held.waiting);
            }
        });
        for held in back {
            self.goes_on_writing(held.at, session);
        }
        self.save_drafts(session);
        self.send_to(coming.from, ToScreen::Brought { id: coming.id });
        refresh_soon();
    }

    /// Says what waited for nothing else.
    fn go_on_with_held(&mut self, session: &str) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let all = std::mem::take(&mut live.held);
        let (waits, ready): (Vec<_>, _) =
            (all.into_iter()).partition(|held| live.awaits(&held.awaits));
        live.held = waits;
        for held in ready {
            self.send_held(session, held);
        }
        self.go_on_with_redo(session);
    }

    /// Puts a message that waits back into the field. Returns whether there is one.
    pub(super) fn take_held_back(&mut self, at: ScreenId, session: &str, id: &str) -> bool {
        let held = self.lives.get_mut(session).and_then(|live| {
            let index = live.held.iter().position(|held| held.waiting.id == id)?;
            Some(live.held.remove(index))
        });
        let Some(held) = held else {
            return false;
        };
        self.change_drafts(session, |drafts| drafts.give_back(&held.waiting));
        self.goes_on_writing(at, session);
        self.save_drafts(session);
        true
    }

    pub(super) fn is_held_back(&self, session: &str, id: &str) -> bool {
        let live = self.lives.get(session);
        live.is_some_and(|live| live.held.iter().any(|held| held.waiting.id == id))
    }

    /// Files of this Mac are to be read. Returns their ID.
    pub(super) fn begin_reading(&mut self, at: ScreenId, session: &str) -> String {
        let id = new_id();
        if let Some(live) = self.lives.get_mut(session) {
            live.attaching.push(Coming::files(id.clone(), at));
        }
        id
    }
}

fn count(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

/// What the screen brings.
pub(super) fn coming_items(live: &Live, at: ScreenId) -> Vec<ComingItem> {
    let brought = live.attaching.iter().filter(|coming| coming.came.is_some());
    let brought = brought.filter(|coming| coming.from == at);
    brought
        .map(|coming| ComingItem {
            id: coming.id.clone(),
            name: tr!("attach-pasted"),
        })
        .collect()
}

pub(super) fn held_items(live: &Live) -> Vec<HeldItem> {
    let item = |held: &Held| HeldItem {
        id: held.waiting.id.clone(),
        text: held.waiting.said.text.clone(),
    };
    live.held.iter().map(item).collect()
}

pub(super) fn missing_item(missing: &Missing) -> MissingItem {
    let name = missing.name.clone();
    MissingItem {
        id: missing.id.clone(),
        text: match missing.why {
            Lack::Lost => tr!("attach-lost", name = name),
            Lack::TooLarge => tr!("attach-too-large", name = name, count = MOST / MEGABYTE),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use redshift_core::draft::Drafts;
    use redshift_core::timeline::Attachment;
    use redshift_protocol::contract::Action;
    use redshift_protocol::message::Refusal;

    use super::super::testing::{open, take, with_sessions};
    use super::*;

    const AT: ScreenId = ScreenId::WINDOW;

    struct App {
        state: State,
        data: PathBuf,
        other: ScreenId,
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    impl App {
        fn new() -> Self {
            let (mut state, data) = with_sessions();
            let other = state.screens.add(Some("a".into()));
            open(&mut state, other);
            // What is sent goes to the queue rather than to an agent.
            state.lives.get_mut("a").unwrap().working_since = Some(1);
            Self { state, data, other }
        }

        fn bring(&mut self, at: ScreenId, id: &str) {
            let (session, id) = ("a".into(), id.into());
            self.state.perform(at, Action::Bring { session, id });
        }

        fn portion(&mut self, at: ScreenId, id: &str, (from, of): (u64, u64), data: &[u8]) {
            let data = Bytes(data.into());
            self.state.take_portion(at, id, (from, of), data);
        }

        fn send(&mut self, at: ScreenId, text: &str) {
            let action = Action::Queue {
                session: "a".into(),
                text: text.into(),
                mentions: Vec::new(),
            };
            self.state.perform(at, action);
        }

        /// The image was read. Returns its copy.
        fn read(&mut self, at: ScreenId, id: &str) -> PathBuf {
            let folder = self.state.store.files_folder("a").unwrap();
            let path = folder.join(format!("{id}.png"));
            std::fs::write(&path, "x").unwrap();
            let file = Attachment {
                name: id.into(),
                path: path.clone(),
                is_image: true,
            };
            let attached = Attached {
                files: vec![file],
                failed: Vec::new(),
            };
            self.state.attached(at, "a", id, attached);
            path
        }

        fn text(&self) -> String {
            let drafts = self.state.drafts.get("a");
            drafts.map_or_else(String::new, |it| it.message.value().text.clone())
        }

        fn missing(&self) -> Vec<(&str, Lack)> {
            let missing = self.state.drafts.get("a").into_iter();
            let missing = missing.flat_map(|drafts| &drafts.missing);
            missing.map(|it| (&*it.id, it.why)).collect()
        }

        fn attachments(&self) -> Vec<&str> {
            let drafts = self.state.drafts.get("a").into_iter();
            let files = drafts.flat_map(Drafts::attachments);
            files.map(|file| &*file.name).collect()
        }

        /// The messages that were said, each with the names of its images.
        fn said(&self) -> Vec<(String, Vec<String>)> {
            let queue = self.state.workspace.session("a").unwrap().queue.items();
            let names = |files: &[Attachment]| files.iter().map(|it| it.name.clone()).collect();
            let said = queue.iter();
            said.map(|it| (it.text.clone(), names(&it.attachments)))
                .collect()
        }

        /// What the screen hears to have ended.
        fn ended(&mut self, at: ScreenId) -> Vec<String> {
            let all = take(&mut self.state, at).into_iter();
            all.filter_map(|what| match what {
                ToScreen::Brought { id } => Some(id),
                _ => None,
            })
            .collect()
        }
    }

    fn said(text: &str, images: &[&str]) -> (String, Vec<String>) {
        let images = images.iter().map(|name| (*name).to_owned());
        (text.into(), images.collect())
    }

    #[test]
    fn a_message_waits_for_what_its_own_screen_brought_before_it() {
        let mut app = App::new();
        app.bring(AT, "1");
        app.portion(AT, "1", (0, 2), b"a");
        app.send(AT, "one");
        app.bring(AT, "2");
        app.send(app.other, "other");
        assert_eq!(app.said(), [said("other", &[])], "that one does not wait");
        let chat = app.state.chat(app.state.screens.get(AT).unwrap());
        assert_eq!((chat.held.len(), chat.coming.len()), (1, 2));
        let chat = app.state.chat(app.state.screens.get(app.other).unwrap());
        assert_eq!((chat.held.len(), chat.coming.len()), (1, 0));
        app.portion(AT, "1", (1, 2), b"b");
        assert_eq!(app.said().len(), 1, "it is read first");
        app.read(AT, "1");
        let expected = [said("other", &[]), said("one", &["1"])];
        assert_eq!(app.said(), expected);
        assert_eq!(app.ended(AT), ["1"]);
        app.read(AT, "2");
        assert_eq!(app.said(), expected, "once");
        assert_eq!(app.attachments(), ["2"], "it is for the next one");
    }

    #[test]
    fn nothing_is_lost_or_there_twice_when_the_connection_breaks_off() {
        for (of, is_read) in [(2, false), (1, false), (1, true)] {
            let mut app = App::new();
            app.bring(AT, "1");
            app.portion(AT, "1", (0, of), b"a");
            app.send(AT, "one");
            let mut expected = vec![];
            if is_read {
                app.read(AT, "1");
                expected = vec![said("one", &["1"])];
            }
            app.state.close_screen(AT);
            app.state.close_screen(AT);
            assert_eq!(app.said(), expected);
            assert_eq!(app.text(), if is_read { "" } else { "one" });
            assert_eq!(app.missing().len(), usize::from(!is_read));
            if !is_read && of == 1 {
                let copy = app.read(AT, "1");
                assert!(!copy.exists(), "it was read too late");
                assert_eq!(app.attachments(), [""; 0]);
            }
            app.ended(AT);
            app.bring(AT, "1");
            assert_eq!(app.missing(), []);
            if is_read {
                assert_eq!(app.ended(AT), ["1"], "it has it");
            } else {
                app.portion(AT, "1", (0, of), b"a");
                app.read(AT, "1");
                assert_eq!(app.attachments(), ["1"]);
            }
            assert_eq!(app.said(), expected, "nothing is sent by itself");
        }
    }

    #[test]
    fn what_does_not_fit_ends_that_image_alone() {
        let cases: [(&[_], _); 7] = [
            (&[((1, 2), &b"a"[..])], Lack::Lost),
            (&[((0, 1), b"ab")], Lack::Lost),
            (&[((0, 3), b"a"), ((0, 3), b"a")], Lack::Lost),
            (&[((0, 3), b"a"), ((2, 3), b"a")], Lack::Lost),
            (&[((0, 3), b"")], Lack::Lost),
            (&[((0, MOST + 1), b"a")], Lack::TooLarge),
            (&[((u64::MAX, 3), b"a")], Lack::Lost),
        ];
        for (portions, why) in cases {
            let mut app = App::new();
            app.bring(AT, "1");
            app.bring(AT, "2");
            app.send(AT, "one");
            for (place, data) in portions {
                app.portion(AT, "1", *place, data);
            }
            assert_eq!(app.missing(), [("1", why)], "{portions:?}");
            assert_eq!((app.text(), app.said()), ("one".into(), vec![]));
            assert_eq!(app.ended(AT), ["1"]);
            app.portion(AT, "1", (0, 1), b"a");
            app.read(AT, "2");
            assert_eq!(app.attachments(), ["2"]);
            let (session, id) = ("a".into(), "1".into());
            let seen = Action::StopBringing { session, id };
            app.state.perform(AT, seen);
            assert_eq!(app.missing(), []);
        }
    }

    #[test]
    fn what_nobody_told_of_or_another_screen_brings_is_dropped() {
        let mut app = App::new();
        app.bring(AT, "1");
        app.portion(AT, "?", (0, 1), b"a");
        app.portion(app.other, "1", (0, 9), b"a");
        assert_eq!(app.state.lives["a"].attaching[0].came, Some(vec![]));
        assert_eq!(app.ended(AT), [""; 0]);
        assert_eq!(app.missing(), []);
        app.state.close_screen(app.other);
        assert_eq!(app.state.lives["a"].attaching.len(), 1);
    }

    #[test]
    fn an_image_that_cannot_be_read_gives_the_message_back() {
        let mut app = App::new();
        app.bring(AT, "1");
        app.send(AT, "one");
        let attached = Attached {
            files: Vec::new(),
            failed: vec!["1".into()],
        };
        app.state.attached(AT, "a", "1", attached);
        assert_eq!(app.missing(), [("1", Lack::Lost)]);
        assert_eq!((app.text(), app.said()), ("one".into(), vec![]));
    }

    #[test]
    fn without_an_image_that_the_user_takes_back_the_message_goes_on() {
        let mut app = App::new();
        app.bring(AT, "1");
        app.bring(AT, "2");
        app.send(AT, "one");
        let stop = |id: &str| {
            let (session, id) = ("a".into(), id.into());
            Action::StopBringing { session, id }
        };
        app.state.perform(AT, stop("1"));
        assert_eq!(app.said(), []);
        app.read(AT, "2");
        assert_eq!(app.said(), [said("one", &["2"])]);
        assert!(!app.read(AT, "1").exists());
        assert_eq!(app.missing(), []);
    }

    #[test]
    fn a_message_that_waits_can_be_put_back() {
        let mut app = App::new();
        app.bring(AT, "1");
        app.send(AT, "one");
        let id = app.state.lives["a"].held[0].waiting.id.clone();
        let edit = Action::EditQueued {
            session: "a".into(),
            id,
        };
        assert_eq!(app.state.refusal(AT, &edit), None);
        app.state.perform(AT, edit.clone());
        assert_eq!(app.text(), "one");
        assert_eq!(app.state.refusal(AT, &edit), Some(Refusal::Gone));
        app.read(AT, "1");
        assert_eq!((app.said(), app.attachments()), (vec![], vec!["1"]));
    }

    #[test]
    fn only_so_many_can_go_with_a_message() {
        let mut app = App::new();
        for id in 0..=super::super::MAX_ATTACHMENTS {
            app.bring(AT, &id.to_string());
        }
        assert_eq!(app.ended(AT), ["10"]);
        assert_eq!(app.state.lives["a"].attaching.len(), 10);
    }

    #[test]
    fn a_session_that_goes_ends_what_comes_for_it() {
        let mut app = App::new();
        app.bring(AT, "1");
        app.state.remove_session("a");
        app.state.forget("a");
        assert_eq!(app.ended(AT), ["1"]);
        app.portion(AT, "1", (0, 1), b"a");
        let (session, id) = ("a".into(), "2".into());
        let bring = Action::Bring { session, id };
        assert_eq!(app.state.refusal(AT, &bring), Some(Refusal::Gone));
        assert!(!app.state.lives.contains_key("a"));
    }

    #[test]
    fn a_folder_that_cannot_be_written_in_gives_the_message_back() {
        let mut app = App::new();
        app.bring(AT, "1");
        app.send(AT, "one");
        let files = app.state.store.files_folder("a").unwrap();
        std::fs::remove_dir_all(&files).unwrap();
        std::fs::write(Path::new(&files), "in the way").unwrap();
        app.portion(AT, "1", (0, 1), b"a");
        assert_eq!(app.missing(), [("1", Lack::Lost)]);
        assert_eq!(app.text(), "one");
    }
}
