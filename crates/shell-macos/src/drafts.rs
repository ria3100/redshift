// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user is writing, as the screen has it. Typing never waits for the host: it is told now
//! and then, and once more after the connection broke off, until it says that it saved that.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use redshift_os::after;
use redshift_protocol::contract::{Action, Field, Writing};
use redshift_protocol::message::{FromScreen, Revision};

use crate::swift_ui::{defer_to_swift, is_queued};
use crate::{guard, link, views};

/// Between two messages about a text that is typed.
const PAUSE: Duration = Duration::from_millis(300);
/// The same for a long one, which goes as a whole.
const LONG_PAUSE: Duration = Duration::from_secs(2);
/// Bytes from which a text is long.
const LONG: usize = 64 * 1024;
/// Revisions that are listed at most while the host does not say that it saved one.
const MOST_UNSAVED: usize = 32;

type Key = (String, Field);

/// What the host has in a field.
#[derive(Debug, PartialEq)]
pub(crate) struct Came {
    pub(crate) writing: Writing,
    pub(crate) revision: String,
    /// What the user did here put text there, and they go on after it.
    pub(crate) goes_on: bool,
}

/// A field as the screen has it.
struct Copy {
    now: Writing,
    /// As it was when it got its last name.
    named: Writing,
    /// The last revision that the host is known to have saved; empty for a field that is new.
    saved: String,
    /// Those since.
    unsaved: Vec<String>,
    /// The last one that the host was told on this connection.
    told: Option<String>,
    told_at: Option<Instant>,
    /// What the host has, until the screen can show it.
    waiting: Option<Came>,
}

impl Copy {
    fn new(empty: Writing) -> Self {
        Self {
            now: empty.clone(),
            named: empty,
            saved: String::new(),
            unsaved: Vec::new(),
            told: None,
            told_at: None,
            waiting: None,
        }
    }

    fn is_changed(&self) -> bool {
        self.now != self.named
    }

    /// When the host is to be told of a change.
    fn due(&self) -> Option<Instant> {
        let pause = if length(&self.now) > LONG {
            LONG_PAUSE
        } else {
            PAUSE
        };
        Some(self.told_at? + pause)
    }

    /// Gives what it has a new name.
    fn name(&mut self, now: Instant) -> Revision {
        let mut after = vec![self.saved.clone()];
        after.extend(self.unsaved.iter().cloned());
        let revision = Revision::new(after);
        self.add_unsaved(revision.id.clone());
        self.named = self.now.clone();
        self.told = Some(revision.id.clone());
        self.told_at = Some(now);
        // It is about what was there before.
        self.waiting = None;
        revision
    }

    fn add_unsaved(&mut self, id: String) {
        self.unsaved.push(id);
        if self.unsaved.len() > MOST_UNSAVED {
            self.unsaved.remove(0);
        }
    }

    fn message(&mut self, session: &str, now: Instant) -> FromScreen {
        let revision = self.name(now);
        FromScreen::Write {
            session: session.to_owned(),
            writing: self.now.clone(),
            revision,
        }
    }
}

fn length(writing: &Writing) -> usize {
    match writing {
        Writing::Message { text, .. } | Writing::Again { text, .. } => text.len(),
        Writing::Comment { comment } => comment.as_ref().map_or(0, |comment| comment.text.len()),
        Writing::Answers { answers, .. } => answers.iter().map(|answer| answer.own.len()).sum(),
    }
}

/// Does nothing by itself: it says what the host is to hear, and what the screen is to show.
#[derive(Default)]
struct Drafts {
    copies: HashMap<Key, Copy>,
    /// What the host has not said to have.
    sent: Vec<(Action, Revision)>,
}

impl Drafts {
    fn copy(&mut self, session: &str, writing: &Writing) -> &mut Copy {
        self.copies
            .entry((session.to_owned(), writing.field()))
            .or_insert_with(|| Copy::new(writing.emptied()))
    }

    /// The user wrote.
    fn write(&mut self, session: &str, writing: Writing) {
        let copy = self.copy(session, &writing);
        copy.now = writing;
    }

    /// What the host is to be told by now, or of `all` that changed.
    fn news(&mut self, now: Instant, all: bool) -> Vec<FromScreen> {
        let copies = self.copies.iter_mut();
        let due = copies.filter(|(_, copy)| {
            copy.is_changed() && (all || copy.due().is_none_or(|due| due <= now))
        });
        due.map(|((session, _), copy)| copy.message(session, now))
            .collect()
    }

    /// Something still has to be told or shown.
    fn has_more(&self) -> bool {
        let mut copies = self.copies.values();
        copies.any(|copy| copy.is_changed() || copy.waiting.is_some())
    }

    /// The user sends what is in a field. It is empty from then on, unless the session starts over
    /// with it, which may turn out to be impossible.
    fn send(&mut self, action: &Action, now: Instant) -> Option<Revision> {
        let (session, _) = action.sends()?;
        let writing = match action {
            Action::Redo {
                redo,
                text,
                mentions,
                ..
            } => Writing::Again {
                redo: redo.clone(),
                text: text.clone(),
                mentions: mentions.clone(),
            },
            Action::SaveComment { .. } => Writing::Comment { comment: None },
            _ => Writing::Message {
                text: String::new(),
                mentions: Vec::new(),
            },
        };
        let copy = self.copy(&session, &writing);
        copy.now = writing;
        let revision = copy.name(now);
        self.sent.push((action.clone(), revision.clone()));
        Some(revision)
    }

    /// The host saved the revision.
    fn kept(&mut self, id: &str) {
        self.sent.retain(|(_, sent)| sent.id != id);
        for copy in self.copies.values_mut() {
            if let Some(index) = copy.unsaved.iter().position(|other| other == id) {
                copy.unsaved.drain(..=index);
                id.clone_into(&mut copy.saved);
            }
        }
    }

    /// The host has something else than the screen, or did before it heard of something newer.
    fn came(&mut self, session: &str, mut came: Came, heard: Option<&str>) {
        let copy = self.copy(session, &came.writing);
        if copy.told.as_deref() == heard && !copy.is_changed() {
            came.goes_on |= copy.waiting.as_ref().is_some_and(|before| before.goes_on);
            copy.waiting = Some(came);
        }
    }

    /// What the screen is to show.
    fn waiting(&self) -> Vec<(Key, Writing, bool)> {
        let copies = self.copies.iter();
        let waiting = copies.filter(|(_, copy)| !copy.is_changed());
        waiting
            .filter_map(|(key, copy)| {
                let came = copy.waiting.as_ref()?;
                Some((key.clone(), came.writing.clone(), came.goes_on))
            })
            .collect()
    }

    /// The screen shows what waited for that.
    fn shown(&mut self, key: &Key) {
        if let Some(copy) = self.copies.get_mut(key)
            && let Some(Came {
                writing, revision, ..
            }) = copy.waiting.take()
        {
            copy.now = writing.clone();
            copy.named = writing;
            copy.add_unsaved(revision);
        }
    }

    /// What a host is told that lets this app in: it may have missed the last, or be another one.
    fn again(&mut self, now: Instant) -> Vec<FromScreen> {
        for copy in self.copies.values_mut() {
            (copy.told, copy.waiting) = (None, None);
        }
        let mut news = Vec::new();
        for (action, sent) in &self.sent {
            let copy = action.sends().and_then(|key| self.copies.get_mut(&key));
            if let Some(copy) = copy {
                copy.told = Some(sent.id.clone());
            }
            news.push(FromScreen::GiveBack {
                action: Box::new(action.clone()),
                sent: sent.clone(),
            });
        }
        for ((session, _), copy) in &mut self.copies {
            if copy.is_changed() {
                news.push(copy.message(session, now));
                continue;
            }
            // What was sent is told of above.
            if let Some((last, before)) = copy.unsaved.split_last()
                && copy.told.as_ref() != Some(last)
            {
                let mut after = vec![copy.saved.clone()];
                after.extend_from_slice(before);
                news.push(FromScreen::Write {
                    session: session.clone(),
                    writing: copy.now.clone(),
                    revision: Revision {
                        id: last.clone(),
                        after,
                    },
                });
                copy.told = Some(last.clone());
            }
        }
        news
    }
}

thread_local! {
    static DRAFTS: RefCell<Drafts> = RefCell::default();
    static LOOKS: Cell<bool> = const { Cell::new(false) };
}

fn with<R>(f: impl FnOnce(&mut Drafts) -> R) -> R {
    DRAFTS.with_borrow_mut(f)
}

/// The user changed something that they are writing.
pub(crate) fn write(session: &str, writing: Writing) {
    guard::write(session, &writing);
    with(|drafts| drafts.write(session, writing));
    look_soon();
}

fn look_soon() {
    if !with(|drafts| drafts.has_more()) || LOOKS.replace(true) {
        return;
    }
    after(PAUSE.as_secs_f64(), || {
        // In order with what the user does.
        defer_to_swift(|| {
            LOOKS.set(false);
            tell(false);
            show();
            look_soon();
        });
    });
}

/// Tells the host of all that changed.
pub(crate) fn tell_all() {
    tell(true);
}

fn tell(all: bool) {
    if link::is_welcome() {
        for message in with(|drafts| drafts.news(Instant::now(), all)) {
            link::send(message);
        }
    }
}

/// For an action that sends what the user wrote. It is given back if it does not arrive.
pub(crate) fn send(action: &Action) -> Option<Revision> {
    let sent = with(|drafts| drafts.send(action, Instant::now()));
    if let Some((session, Field::Comment)) = action.sends() {
        guard::add_comment(&session);
    }
    if let Some((session, Field::Message)) = action.sends() {
        let nothing = Writing::Message {
            text: String::new(),
            mentions: Vec::new(),
        };
        guard::write(&session, &nothing);
    }
    sent
}

pub(crate) fn kept(id: &str) {
    with(|drafts| drafts.kept(id));
}

pub(crate) fn came(session: &str, came: Came, heard: Option<&str>) {
    with(|drafts| drafts.came(session, came, heard));
    show();
    look_soon();
}

/// Has the screen show what waits for that. Only for what [`defer_to_swift`] runs.
pub(crate) fn show() {
    for (key, writing, goes_on) in with(|drafts| drafts.waiting()) {
        let is_same = |action: &Action| match action {
            Action::Write { session, writing } => (session, &writing.field()) == (&key.0, &key.1),
            other => other.sends().as_ref() == Some(&key),
        };
        // The user has already changed it.
        if !is_queued(is_same) && views::show_draft(&key.0, writing.clone(), goes_on) {
            guard::came(&key.0, &writing);
            with(|drafts| drafts.shown(&key));
        }
    }
}

/// A host lets this app in.
pub(crate) fn welcomed() {
    for message in with(|drafts| drafts.again(Instant::now())) {
        link::send(message);
    }
    look_soon();
}

/// What the screen has, for a check without the window.
pub(crate) fn debug() -> String {
    with(|drafts| {
        let shown = |(session, _): &Key, copy: &Copy| {
            let writing = serde_json::to_value(&copy.now).unwrap_or_default();
            let is_saved = copy.unsaved.is_empty() && !copy.is_changed();
            serde_json::json!({ "session": session, "writing": writing, "saved": is_saved })
        };
        let copies = drafts.copies.iter().map(|(key, copy)| shown(key, copy));
        serde_json::Value::Array(copies.collect()).to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str) -> Writing {
        Writing::Message {
            text: text.into(),
            mentions: Vec::new(),
        }
    }

    fn came(text: &str, revision: &str) -> Came {
        Came {
            writing: message(text),
            revision: revision.into(),
            goes_on: false,
        }
    }

    fn says(text: &str) -> Action {
        Action::Send {
            session: "a".into(),
            text: text.into(),
            mentions: Vec::new(),
            denies: Vec::new(),
        }
    }

    /// The texts and names of what the host is told.
    fn written(news: Vec<FromScreen>) -> Vec<(String, Revision)> {
        let news = news.into_iter().map(|message| match message {
            FromScreen::Write {
                writing: Writing::Message { text, .. },
                revision,
                ..
            } => (text, revision),
            other => panic!("{other:?}"),
        });
        news.collect()
    }

    fn only<T>(mut all: Vec<T>) -> T {
        assert_eq!(all.len(), 1);
        all.remove(0)
    }

    fn text(drafts: &Drafts) -> &str {
        match &drafts.copies[&("a".into(), Field::Message)].now {
            Writing::Message { text, .. } => text,
            other => panic!("{other:?}"),
        }
    }

    fn show(drafts: &mut Drafts) {
        for (key, ..) in drafts.waiting() {
            drafts.shown(&key);
        }
    }

    #[test]
    fn the_user_goes_on_after_what_waits_to_be_shown() {
        let mut drafts = Drafts::default();
        let own = Came {
            goes_on: true,
            ..came("queued", "x")
        };
        drafts.came("a", own, None);
        drafts.came("a", came("queued and more", "y"), None);
        let (_, writing, goes_on) = only(drafts.waiting());
        assert_eq!((writing, goes_on), (message("queued and more"), true));
        show(&mut drafts);
        drafts.came("a", came("other", "z"), None);
        assert!(!only(drafts.waiting()).2);
    }

    #[test]
    fn typing_is_told_now_and_then_and_once_after_it() {
        let mut drafts = Drafts::default();
        let start = Instant::now();
        drafts.write("a", message("a"));
        let (text, first) = only(written(drafts.news(start, false)));
        assert_eq!((&*text, &*first.after), ("a", &[String::new()][..]));
        drafts.write("a", message("ab"));
        assert_eq!(drafts.news(start + PAUSE / 2, false), []);
        assert!(drafts.has_more());
        let (text, second) = only(written(drafts.news(start + PAUSE, false)));
        assert_eq!(
            (&*text, second.after),
            ("ab", vec![String::new(), first.id])
        );
        assert!(!drafts.has_more());
        drafts.kept(&second.id);
        drafts.write("a", message(&"x".repeat(LONG + 1)));
        assert_eq!(drafts.news(start + PAUSE * 3, false), []);
        assert_eq!(drafts.news(start + PAUSE + LONG_PAUSE, false).len(), 1);
        drafts.write("a", message("b"));
        let (_, last) = only(written(drafts.news(start, true)));
        assert_eq!(last.after[0], second.id);
    }

    #[test]
    fn what_is_not_kept_is_told_again() {
        let mut drafts = Drafts::default();
        let now = Instant::now();
        drafts.write("a", message("a"));
        let (_, first) = only(written(drafts.news(now, true)));
        drafts.write("a", message("ab"));
        let (_, second) = only(written(drafts.news(now, true)));
        drafts.kept(&first.id);
        let (text, again) = only(written(drafts.again(now)));
        assert_eq!((&*text, &again.id), ("ab", &second.id));
        assert_eq!(again.after, std::slice::from_ref(&first.id));
        // Typed without a connection.
        drafts.write("a", message("abc"));
        let (text, last) = only(written(drafts.again(now)));
        assert_eq!((&*text, last.after), ("abc", vec![first.id, second.id]));
        drafts.kept(&last.id);
        assert_eq!(drafts.again(now), []);
    }

    #[test]
    fn what_was_sent_is_told_of_until_it_is_kept() {
        let mut drafts = Drafts::default();
        let now = Instant::now();
        drafts.write("a", message("one"));
        let sent = drafts.send(&says("one"), now).unwrap();
        assert_eq!(text(&drafts), "");
        assert_eq!(drafts.news(now, true), [], "that says it");
        drafts.write("a", message("two"));
        let news = drafts.again(now);
        let [
            FromScreen::GiveBack { sent: back, .. },
            FromScreen::Write { revision, .. },
        ] = &news[..]
        else {
            panic!("{news:?}");
        };
        assert_eq!(back, &sent);
        assert_eq!(revision.after, [String::new(), sent.id.clone()]);
        drafts.kept(&sent.id);
        assert_eq!(drafts.sent, []);
        // Nothing was written since.
        let sent = drafts.send(&says("two"), now).unwrap();
        assert_eq!(drafts.again(now).len(), 1);
        drafts.came("a", came("two", "x"), Some(&sent.id));
        show(&mut drafts);
        assert_eq!(text(&drafts), "two", "it did not arrive");
    }

    #[test]
    fn what_comes_does_not_take_the_place_of_what_is_typed() {
        let mut drafts = Drafts::default();
        let now = Instant::now();
        drafts.came("a", came("other", "x"), None);
        show(&mut drafts);
        assert_eq!(text(&drafts), "other");
        drafts.write("a", message("other one"));
        drafts.came("a", came("others", "y"), None);
        show(&mut drafts);
        assert_eq!(text(&drafts), "other one");
        let (_, own) = only(written(drafts.news(now, true)));
        assert_eq!(own.after, ["", "x"]);
        // The host had not heard of that.
        drafts.came("a", came("others", "y"), None);
        show(&mut drafts);
        assert_eq!(text(&drafts), "other one");
        drafts.came("a", came("others one", "z"), Some(&own.id));
        show(&mut drafts);
        assert_eq!(text(&drafts), "others one");
        assert!(!drafts.has_more());
    }

    #[test]
    fn what_comes_waits_while_the_screen_cannot_show_it() {
        let mut drafts = Drafts::default();
        let now = Instant::now();
        drafts.came("a", came("other", "x"), None);
        assert!(drafts.has_more());
        // The user composed something, and the host puts both together.
        drafts.write("a", message("か"));
        assert_eq!(drafts.waiting(), []);
        let (text, own) = only(written(drafts.news(now, true)));
        assert_eq!((&*text, own.after), ("か", vec![String::new()]));
        assert!(!drafts.has_more());
    }

    #[test]
    fn a_text_that_came_is_told_to_a_host_that_did_not_save_it() {
        let mut drafts = Drafts::default();
        drafts.came("a", came("other", "x"), None);
        show(&mut drafts);
        let (text, again) = only(written(drafts.again(Instant::now())));
        assert_eq!((&*text, &*again.id), ("other", "x"));
        drafts.kept("x");
        assert_eq!(drafts.again(Instant::now()), []);
    }

    #[test]
    fn a_message_to_start_over_with_stays() {
        let mut drafts = Drafts::default();
        let action = Action::Redo {
            session: "a".into(),
            redo: "r".into(),
            text: "one".into(),
            mentions: Vec::new(),
        };
        drafts.send(&action, Instant::now()).unwrap();
        let key = ("a".into(), Field::Again { redo: "r".into() });
        assert_eq!(length(&drafts.copies[&key].now), 3);
        assert!(drafts.send(&Action::NextWaiting, Instant::now()).is_none());
    }
}
