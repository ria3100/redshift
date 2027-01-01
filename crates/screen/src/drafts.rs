// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user is writing, as the screen has it. Typing never waits for the host: it is told now
//! and then, and once more after the connection broke off, until it says that it saved that.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use redshift_protocol::contract::{Action, BotMention, Field, Writing, WrittenComment};
use redshift_protocol::message::{FromScreen, Revision};

/// Between two messages about a text that is typed.
pub const PAUSE: Duration = Duration::from_millis(300);
/// The same for a long one, which goes as a whole.
const LONG_PAUSE: Duration = Duration::from_secs(2);
/// Bytes from which a text is long.
const LONG: usize = 64 * 1024;
/// Revisions that are listed at most while the host does not say that it saved one.
const MOST_UNSAVED: usize = 32;

/// A field of a session.
pub type Key = (String, Field);

/// What the host has in a field.
#[derive(Debug, PartialEq)]
pub struct Came {
    pub writing: Writing,
    pub revision: String,
    /// What the user did here put text there, and they go on after it.
    pub goes_on: bool,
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
    /// What was sent and refused, until the screen can show it again.
    returned: Option<Writing>,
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
            returned: None,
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

    /// What is to show in place of what does, and whether the user goes on after it.
    fn to_show(&self) -> Option<(Writing, bool)> {
        if let Some(returned) = &self.returned {
            return Some((joined(returned, &self.now), true));
        }
        let came = self.waiting.as_ref().filter(|_| !self.is_changed())?;
        Some((came.writing.clone(), came.goes_on))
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

/// `later` as a paragraph after `first`, both of the same field.
fn joined(first: &Writing, later: &Writing) -> Writing {
    match (first, later) {
        (
            Writing::Message { text, mentions },
            Writing::Message {
                text: later,
                mentions: others,
            },
        ) => {
            let (text, mentions) = paragraphs((text, mentions), (later, others));
            Writing::Message { text, mentions }
        }
        (
            Writing::Comment {
                comment: Some(first),
                ..
            },
            Writing::Comment {
                place,
                comment: Some(later),
            },
        ) => {
            let said = (&*first.text, &*first.mentions);
            let (text, mentions) = paragraphs(said, (&later.text, &later.mentions));
            Writing::Comment {
                place: place.clone(),
                comment: Some(WrittenComment {
                    text,
                    mentions,
                    ..later.clone()
                }),
            }
        }
        (first, Writing::Comment { comment: None, .. }) => first.clone(),
        (_, later) => later.clone(),
    }
}

/// Two texts with the bots that each points at, as one.
fn paragraphs(
    (first, mentions): (&str, &[BotMention]),
    (later, others): (&str, &[BotMention]),
) -> (String, Vec<BotMention>) {
    let mut text = first.to_owned();
    if !text.is_empty() && !later.is_empty() {
        while !text.ends_with("\n\n") {
            text.push('\n');
        }
    }
    let before = u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX);
    text.push_str(later);
    let moved = others.iter().map(|mention| BotMention {
        at: mention.at.saturating_add(before),
        ..mention.clone()
    });
    (text, mentions.iter().cloned().chain(moved).collect())
}

/// What an action took out of its field. One to start over with stays there.
fn taken(action: &Action) -> Option<Writing> {
    let (_, field) = action.sends()?;
    match action.clone() {
        Action::Send { text, mentions, .. } | Action::Queue { text, mentions, .. } => {
            Some(Writing::Message { text, mentions })
        }
        Action::SaveComment {
            id,
            path,
            side,
            first,
            last,
            text,
            mentions,
            ..
        } => {
            let Field::Comment { place } = field else {
                return None;
            };
            let comment = WrittenComment {
                id,
                path,
                side,
                first,
                last,
                text,
                mentions,
            };
            Some(Writing::Comment {
                place,
                comment: Some(comment),
            })
        }
        _ => None,
    }
}

fn length(writing: &Writing) -> usize {
    match writing {
        Writing::Message { text, .. }
        | Writing::Again { text, .. }
        | Writing::Reply { text, .. } => text.len(),
        Writing::Comment { comment, .. } => {
            comment.as_ref().map_or(0, |comment| comment.text.len())
        }
        Writing::Answers { answers, .. } => answers.iter().map(|answer| answer.own.len()).sum(),
    }
}

/// Whether an action changes the field, or sends what is in it.
pub fn is_about(action: &Action, key: &Key) -> bool {
    match action {
        Action::Write { session, writing } => (session, &writing.field()) == (&key.0, &key.1),
        other => other.sends().as_ref() == Some(key),
    }
}

/// What the host has not said to have.
#[derive(Debug, PartialEq)]
struct Sent {
    /// That of the action on this connection.
    number: u32,
    action: Action,
    revision: Revision,
}

/// Does nothing by itself: it says what the host is to hear, and what the screen is to show.
#[derive(Default)]
pub struct Drafts {
    copies: HashMap<Key, Copy>,
    sent: Vec<Sent>,
}

impl Drafts {
    fn copy(&mut self, session: &str, writing: &Writing) -> &mut Copy {
        self.copies
            .entry((session.to_owned(), writing.field()))
            .or_insert_with(|| Copy::new(writing.emptied()))
    }

    /// What the screen has in a field.
    pub fn written(&self, key: &Key) -> Option<&Writing> {
        self.copies.get(key).map(|copy| &copy.now)
    }

    /// The user wrote.
    pub fn write(&mut self, session: &str, writing: Writing) {
        let copy = self.copy(session, &writing);
        copy.now = writing;
    }

    /// What the host is to be told by now, or of `all` that changed.
    pub fn news(&mut self, now: Instant, all: bool) -> Vec<FromScreen> {
        let copies = self.copies.iter_mut();
        let due = copies.filter(|(_, copy)| {
            copy.is_changed() && (all || copy.due().is_none_or(|due| due <= now))
        });
        due.map(|((session, _), copy)| copy.message(session, now))
            .collect()
    }

    /// Something still has to be told or shown.
    pub fn has_more(&self) -> bool {
        let mut copies = self.copies.values();
        copies.any(|copy| copy.is_changed() || copy.to_show().is_some())
    }

    /// The user sends what is in a field. It is empty from then on, unless the session starts over
    /// with it, which may turn out to be impossible.
    pub fn send(&mut self, number: u32, action: &Action, now: Instant) -> Option<Revision> {
        let (session, field) = action.sends()?;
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
            _ => match field {
                Field::Comment { place } => Writing::Comment {
                    place,
                    comment: None,
                },
                _ => Writing::Message {
                    text: String::new(),
                    mentions: Vec::new(),
                },
            },
        };
        let copy = self.copy(&session, &writing);
        copy.now = writing;
        let revision = copy.name(now);
        self.sent.push(Sent {
            number,
            action: action.clone(),
            revision: revision.clone(),
        });
        Some(revision)
    }

    /// The action is not done, so what it sent goes back into its field, before what the
    /// user wrote since. Returns whether there is something to show.
    pub fn refused(&mut self, number: u32) -> bool {
        let Some(index) = self.sent.iter().rposition(|sent| sent.number == number) else {
            return false;
        };
        let action = self.sent.remove(index).action;
        let copy = action.sends().and_then(|key| self.copies.get_mut(&key));
        let (Some(copy), Some(back)) = (copy, taken(&action)) else {
            return false;
        };
        copy.returned = Some(match copy.returned.take() {
            Some(before) => joined(&before, &back),
            None => back,
        });
        true
    }

    /// The host saved the revision.
    pub fn kept(&mut self, id: &str) {
        self.sent.retain(|sent| sent.revision.id != id);
        for copy in self.copies.values_mut() {
            if let Some(index) = copy.unsaved.iter().position(|other| other == id) {
                copy.unsaved.drain(..=index);
                id.clone_into(&mut copy.saved);
            }
        }
    }

    /// The host has something else than the screen, or did before it heard of something newer.
    pub fn came(&mut self, session: &str, mut came: Came, heard: Option<&str>) {
        let copy = self.copy(session, &came.writing);
        if copy.told.as_deref() == heard && !copy.is_changed() {
            came.goes_on |= copy.waiting.as_ref().is_some_and(|before| before.goes_on);
            copy.waiting = Some(came);
        }
    }

    /// What the screen is to show.
    pub fn waiting(&self) -> Vec<(Key, Writing, bool)> {
        let copies = self.copies.iter();
        copies
            .filter_map(|(key, copy)| {
                let (writing, goes_on) = copy.to_show()?;
                Some((key.clone(), writing, goes_on))
            })
            .collect()
    }

    /// The screen shows what waited for that.
    pub fn shown(&mut self, key: &Key) {
        let Some(copy) = self.copies.get_mut(key) else {
            return;
        };
        if let Some(returned) = copy.returned.take() {
            // The host is told of it as if the user wrote it.
            copy.now = joined(&returned, &copy.now);
        } else if let Some(Came {
            writing, revision, ..
        }) = copy.waiting.take()
        {
            copy.now = writing.clone();
            copy.named = writing;
            copy.add_unsaved(revision);
        }
    }

    /// What a host is told that lets this app in: it may have missed the last, or be another one.
    /// `next` numbers what is an action.
    pub fn again(&mut self, now: Instant, mut next: impl FnMut() -> u32) -> Vec<FromScreen> {
        for copy in self.copies.values_mut() {
            (copy.told, copy.waiting) = (None, None);
        }
        let mut news = Vec::new();
        for sent in &mut self.sent {
            sent.number = next();
            let copy = sent
                .action
                .sends()
                .and_then(|key| self.copies.get_mut(&key));
            if let Some(copy) = copy {
                copy.told = Some(sent.revision.id.clone());
            }
            news.push(FromScreen::GiveBack {
                number: sent.number,
                action: Box::new(sent.action.clone()),
                sent: sent.revision.clone(),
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

    /// What the screen has, for a check without the window.
    pub fn debug(&self) -> String {
        let shown = |(session, _): &Key, copy: &Copy| {
            let writing = serde_json::to_value(&copy.now).unwrap_or_default();
            let is_saved = copy.unsaved.is_empty() && !copy.is_changed();
            serde_json::json!({ "session": session, "writing": writing, "saved": is_saved })
        };
        let copies = self.copies.iter().map(|(key, copy)| shown(key, copy));
        serde_json::Value::Array(copies.collect()).to_string()
    }
}

#[cfg(test)]
mod tests {
    use redshift_protocol::contract::{BotItem, BotSymbol, CommentPlace, LineSide, PointedBot};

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

    fn tell_again(drafts: &mut Drafts, now: Instant) -> Vec<FromScreen> {
        let mut last = 0;
        drafts.again(now, || {
            last += 1;
            last
        })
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
        let (text, again) = only(written(tell_again(&mut drafts, now)));
        assert_eq!((&*text, &again.id), ("ab", &second.id));
        assert_eq!(again.after, std::slice::from_ref(&first.id));
        // Typed without a connection.
        drafts.write("a", message("abc"));
        let (text, last) = only(written(tell_again(&mut drafts, now)));
        assert_eq!((&*text, last.after), ("abc", vec![first.id, second.id]));
        drafts.kept(&last.id);
        assert_eq!(tell_again(&mut drafts, now), []);
    }

    #[test]
    fn what_was_sent_is_told_of_until_it_is_kept() {
        let mut drafts = Drafts::default();
        let now = Instant::now();
        drafts.write("a", message("one"));
        let sent = drafts.send(1, &says("one"), now).unwrap();
        assert_eq!(text(&drafts), "");
        assert_eq!(drafts.news(now, true), [], "that says it");
        drafts.write("a", message("two"));
        let news = tell_again(&mut drafts, now);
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
        let sent = drafts.send(1, &says("two"), now).unwrap();
        assert_eq!(tell_again(&mut drafts, now).len(), 1);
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
        let (text, again) = only(written(tell_again(&mut drafts, Instant::now())));
        assert_eq!((&*text, &*again.id), ("other", "x"));
        drafts.kept("x");
        assert_eq!(tell_again(&mut drafts, Instant::now()), []);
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
        drafts.send(1, &action, Instant::now()).unwrap();
        let key = ("a".into(), Field::Again { redo: "r".into() });
        assert_eq!(length(&drafts.copies[&key].now), 3);
        assert!(
            drafts
                .send(1, &Action::NextWaiting, Instant::now())
                .is_none()
        );
    }

    #[test]
    fn what_was_refused_goes_back_before_what_was_written_since() {
        let mut drafts = Drafts::default();
        let now = Instant::now();
        drafts.write("a", message("one"));
        drafts.send(1, &says("one"), now).unwrap();
        drafts.write("a", message("two"));
        drafts.send(2, &says("two"), now).unwrap();
        drafts.write("a", message("three"));
        assert!(!drafts.refused(3), "that sent nothing");
        assert!(drafts.refused(1) && drafts.refused(2) && !drafts.refused(1));
        // While the field cannot show it, the user writes on.
        drafts.write("a", message("three!"));
        assert!(drafts.has_more());
        show(&mut drafts);
        assert_eq!(text(&drafts), "one\n\ntwo\n\nthree!");
        assert_eq!((drafts.waiting(), &drafts.sent), (vec![], &vec![]));
        let (told, _) = only(written(drafts.news(now, true)));
        assert_eq!(told, text(&drafts), "the host hears of it");
    }

    #[test]
    fn what_is_refused_on_a_new_connection_goes_back_too() {
        let mut drafts = Drafts::default();
        let now = Instant::now();
        drafts.send(7, &says("one"), now).unwrap();
        assert_eq!(tell_again(&mut drafts, now).len(), 1);
        assert!(!drafts.refused(7), "it has another number");
        assert!(drafts.refused(1));
        show(&mut drafts);
        assert_eq!(text(&drafts), "one");
    }

    fn begun(line: u32) -> CommentPlace {
        CommentPlace {
            id: None,
            path: "a.txt".into(),
            side: LineSide::New,
            line,
        }
    }

    #[test]
    fn a_comment_that_was_refused_goes_back() {
        let mut drafts = Drafts::default();
        let comment = Action::SaveComment {
            session: "a".into(),
            id: None,
            path: "a.txt".into(),
            side: LineSide::New,
            line: 2,
            first: 1,
            last: 2,
            text: "why".into(),
            mentions: Vec::new(),
        };
        drafts.send(1, &comment, Instant::now()).unwrap();
        assert!(drafts.refused(1));
        let (key, writing, _) = only(drafts.waiting());
        assert_eq!(key.1, Field::Comment { place: begun(2) });
        assert_eq!(Some(writing), taken(&comment));
    }

    #[test]
    fn marks_in_a_comment_stay_with_their_names() {
        let marked = |text: &str, at| Writing::Comment {
            place: begun(1),
            comment: Some(WrittenComment {
                id: None,
                path: "a.txt".into(),
                side: LineSide::New,
                first: 1,
                last: 2,
                text: text.into(),
                mentions: vec![BotMention {
                    at,
                    bot: PointedBot {
                        bot: BotItem {
                            id: "b".into(),
                            name: "b".into(),
                            symbol: BotSymbol::Beacon,
                        },
                        of_project: false,
                    },
                }],
            }),
        };
        let Writing::Comment {
            comment: Some(all), ..
        } = joined(&marked("\u{1f600}@b", 2), &marked("to @b", 3))
        else {
            panic!("no comment");
        };
        assert_eq!(all.text, "\u{1f600}@b\n\nto @b");
        let places: Vec<u32> = all.mentions.iter().map(|mention| mention.at).collect();
        assert_eq!(places, [2, 9]);
    }

    #[test]
    fn marks_of_bots_stay_with_their_names() {
        let marked = |text: &str, at| Writing::Message {
            text: text.into(),
            mentions: vec![BotMention {
                at,
                bot: PointedBot {
                    bot: BotItem {
                        id: "b".into(),
                        name: "b".into(),
                        symbol: BotSymbol::Beacon,
                    },
                    of_project: false,
                },
            }],
        };
        let all = joined(&marked("\u{1f600}@b", 2), &marked("to @b", 3));
        let Writing::Message { text, mentions } = all else {
            panic!("{all:?}");
        };
        assert_eq!(text, "\u{1f600}@b\n\nto @b");
        assert_eq!(mentions.iter().map(|it| it.at).collect::<Vec<_>>(), [2, 9]);
    }
}
