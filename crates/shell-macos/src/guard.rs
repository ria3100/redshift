// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Keeps a press that was meant for something else from answering an approval: one that comes up
//! takes no answer at first, and a message denies only what the user could know of when they began to
//! write it.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use redshift_os::after;
use redshift_protocol::contract::{
    Action, ApprovalKey, Asker, ComposePlace, Decision, GuardState, SendNote, Writing,
};
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::swift_ui::defer_to_swift;
use crate::views;

/// How long something is there before a press can be about it.
const DELAY: Duration = Duration::from_millis(600);

/// The part of a `ChatSnapshot` that this is about.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Chat {
    session: Option<Header>,
    approvals: Vec<Item>,
    inquiries: Vec<Item>,
    comments: u32,
    attachments: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
struct Header {
    id: String,
}

#[derive(Deserialize)]
struct Item {
    id: String,
    asker: Option<Asker>,
}

/// Something that waits for the user in the selected session.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    /// `None` if the session's own agent asks.
    errand: Option<String>,
    id: String,
    is_question: bool,
}

impl Key {
    fn is_own_approval(&self) -> bool {
        self.errand.is_none() && !self.is_question
    }
}

/// A field of a session.
type Spot = (String, ComposePlace);

#[derive(Default)]
struct Guard {
    session: Option<String>,
    waiting: Vec<Key>,
    /// By session, since when the user could know of what waits there. Kept while they are elsewhere.
    known: HashMap<String, HashMap<Key, Instant>>,
    /// Since when the answers to an approval are in view.
    in_view: HashMap<Key, Instant>,
    /// When the user began to write there. None if nothing is written.
    begun: HashMap<Spot, Instant>,
    /// Where there is a text.
    written: HashSet<Spot>,
    /// Where an input method composes one, which does not count as written yet.
    composed: Option<Spot>,
    /// By session, when the user began with an answer in their own words to a question that waits.
    answered: HashMap<String, Instant>,
    /// By session, when the user began with a comment that is on its way to the host.
    commented: HashMap<String, Instant>,
    /// By session, since when there are files or comments to send. They count only without a text.
    added: HashMap<String, Instant>,
}

impl Guard {
    fn show(&mut self, chat: Chat, now: Instant) {
        let session = chat.session.map(|session| session.id);
        if session != self.session {
            self.in_view.clear();
        }
        let key = |item: Item, is_question| Key {
            errand: item.asker.map(|asker| asker.errand),
            id: item.id,
            is_question,
        };
        let approvals = chat.approvals.into_iter().map(|item| key(item, false));
        let inquiries = chat.inquiries.into_iter().map(|item| key(item, true));
        self.waiting = approvals.chain(inquiries).collect();
        self.in_view.retain(|key, _| self.waiting.contains(key));
        if let Some(session) = &session {
            let known = self.known.entry(session.clone()).or_default();
            known.retain(|key, _| self.waiting.contains(key));
            for key in &self.waiting {
                known.entry(key.clone()).or_insert(now);
            }
            if !self.waiting.iter().any(|key| key.is_question) {
                self.answered.remove(session);
            }
            if chat.comments == 0 && chat.attachments.is_empty() {
                self.added.remove(session);
            } else {
                let begun = self.commented.remove(session).unwrap_or(now);
                self.added.entry(session.clone()).or_insert(begun);
            }
        }
        self.session = session;
    }

    fn see(&mut self, session: &str, approval: ApprovalKey, is_in_view: bool, now: Instant) {
        let key = Key {
            errand: approval.errand,
            id: approval.approval,
            is_question: false,
        };
        if self.session.as_deref() != Some(session) || !self.waiting.contains(&key) {
            return;
        }
        if is_in_view {
            self.in_view.entry(key).or_insert(now);
        } else {
            self.in_view.remove(&key);
        }
    }

    fn write(&mut self, spot: Spot, text: &str, now: Instant) {
        if text.is_empty() {
            self.written.remove(&spot);
        } else {
            self.written.insert(spot.clone());
        }
        self.begin_or_end(spot, now);
    }

    /// The host put `text` into the message. It may be the answer to a question that went away.
    fn came(&mut self, session: &str, text: &str, now: Instant) {
        let begun = self.answered.get(session).copied().unwrap_or(now);
        self.write((session.to_owned(), ComposePlace::Message), text, begun);
    }

    fn answer(&mut self, session: &str, is_written: bool, now: Instant) {
        if is_written {
            self.answered.entry(session.to_owned()).or_insert(now);
        } else {
            self.answered.remove(session);
        }
    }

    fn add_comment(&mut self, session: &str, now: Instant) {
        let spot = (session.to_owned(), ComposePlace::Comment);
        let begun = self.begun.get(&spot).copied().unwrap_or(now);
        self.commented.insert(session.to_owned(), begun);
    }

    fn compose(&mut self, spot: Spot, on: bool, now: Instant) {
        let ended = if on {
            self.composed.replace(spot.clone())
        } else {
            self.composed.take_if(|composed| *composed == spot)
        };
        if let Some(ended) = ended {
            self.begin_or_end(ended, now);
        }
        self.begin_or_end(spot, now);
    }

    fn begin_or_end(&mut self, spot: Spot, now: Instant) {
        if self.written.contains(&spot) || self.composed.as_ref() == Some(&spot) {
            self.begun.entry(spot).or_insert(now);
        } else {
            self.begun.remove(&spot);
        }
    }

    /// When the user began with what they would send now.
    fn begun(&self) -> Option<Instant> {
        let session = self.session.as_ref()?;
        let message = (session.clone(), ComposePlace::Message);
        let begun = self.begun.get(&message);
        let begun = begun.or_else(|| self.added.get(session));
        begun.copied()
    }

    /// Since when the user could know of it.
    fn known_since(&self, key: &Key) -> Option<Instant> {
        let session = self.session.as_ref()?;
        self.known.get(session)?.get(key).copied()
    }

    fn state(&self, now: Instant) -> GuardState {
        let is_known_at = |key: &Key, at: Instant| {
            let known = self.known_since(key);
            known.is_some_and(|known| known + DELAY <= at)
        };
        let begun = self.begun();
        let own: Vec<&Key> = self
            .waiting
            .iter()
            .filter(|key| key.errand.is_none())
            .collect();
        let known_at = |at| {
            let known = own.iter().filter(move |key| is_known_at(key, at));
            known.map(|key| key.id.clone()).collect::<Vec<_>>()
        };
        let denies = known_at(begun.unwrap_or(now));
        let answerable = self
            .waiting
            .iter()
            .filter(|key| self.is_answerable(key, now));
        GuardState {
            session: self.session.clone(),
            answerable: answerable.map(approval_key).collect(),
            settled: known_at(now),
            out_of_view: self.oldest(self.out_of_view()).map(approval_key),
            note: if begun.is_some() {
                note_on_sending(&own, &denies)
            } else {
                self.note_on_view()
            },
            denies,
        }
    }

    fn is_answerable(&self, key: &Key, now: Instant) -> bool {
        let since = self.in_view.get(key);
        since.is_some_and(|since| *since + DELAY <= now)
    }

    fn note_on_view(&self) -> Option<SendNote> {
        let count = count(self.out_of_view());
        (count > 0).then_some(SendNote::OutOfView { count })
    }

    /// When the state changes by itself.
    fn next_change(&self, now: Instant) -> Option<Instant> {
        let known = self.waiting.iter().filter_map(|key| self.known_since(key));
        let changes = known.chain(self.in_view.values().copied());
        changes
            .map(|since| since + DELAY)
            .filter(|at| *at > now)
            .min()
    }

    fn approvals(&self) -> impl Iterator<Item = &Key> {
        self.waiting.iter().filter(|key| !key.is_question)
    }

    fn out_of_view(&self) -> impl Iterator<Item = &Key> {
        self.approvals()
            .filter(|key| !self.in_view.contains_key(key))
    }

    fn oldest<'a>(&self, keys: impl Iterator<Item = &'a Key>) -> Option<&'a Key> {
        keys.min_by_key(|key| self.known_since(key))
    }

    /// The approval that waits the longest, if the user can read it and had the time to.
    fn oldest_answerable(&self, now: Instant) -> Option<Target> {
        let key = self
            .oldest(self.approvals())
            .filter(|key| self.is_answerable(key, now))?;
        Some(Target {
            session: self.session.clone()?,
            approval: approval_key(key),
        })
    }
}

fn approval_key(key: &Key) -> ApprovalKey {
    ApprovalKey {
        errand: key.errand.clone(),
        approval: key.id.clone(),
    }
}

/// What a message does that denies and closes `denies` of the agent's `own`.
fn note_on_sending(own: &[&Key], denies: &[String]) -> Option<SendNote> {
    let approvals = || own.iter().copied().filter(|key| key.is_own_approval());
    let refused = count(approvals().filter(|key| denies.contains(&key.id)));
    let left = count(approvals()) - refused;
    let questions = own.len() - approvals().count();
    let closed = own
        .iter()
        .any(|key| key.is_question && denies.contains(&key.id));
    if refused > 0 {
        Some(SendNote::Denies {
            count: refused,
            others: left,
        })
    } else if closed {
        Some(SendNote::Answers)
    } else if left > 0 {
        Some(SendNote::LeavesApprovals { count: left })
    } else {
        (questions > 0).then_some(SendNote::LeavesQuestions)
    }
}

fn count<T>(all: impl Iterator<Item = T>) -> u32 {
    u32::try_from(all.count()).unwrap_or(u32::MAX)
}

/// An approval that a menu is about.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Target {
    session: String,
    approval: ApprovalKey,
}

impl Target {
    pub(crate) fn decide(self, decision: Decision) -> Action {
        Action::Decide {
            session: self.session,
            errand: self.approval.errand,
            approval: self.approval.approval,
            decision,
        }
    }
}

thread_local! {
    static GUARD: RefCell<Guard> = RefCell::default();
    /// What the chat shows of it.
    static SHOWN: RefCell<Option<GuardState>> = const { RefCell::new(None) };
    static LOOKS: Cell<bool> = const { Cell::new(false) };
}

/// The chat shows the snapshot `json`. This and the functions up to [`look`] are only for what
/// [`defer_to_swift`] runs.
pub(crate) fn show(json: &str) {
    match serde_json::from_str(json) {
        Ok(chat) => GUARD.with_borrow_mut(|guard| guard.show(chat, Instant::now())),
        Err(error) => eprintln!("redshift: could not read what waits for the user: {error}"),
    }
    look();
}

/// The answers to an approval came into view or went out of it.
pub(crate) fn see(session: &str, approval: ApprovalKey, is_in_view: bool) {
    GUARD.with_borrow_mut(|guard| guard.see(session, approval, is_in_view, Instant::now()));
    look();
}

/// The user changed a field to this.
pub(crate) fn write(session: &str, writing: &Writing) {
    let now = Instant::now();
    let spot = |place| (session.to_owned(), place);
    GUARD.with_borrow_mut(|guard| match writing {
        Writing::Message { text, .. } => guard.write(spot(ComposePlace::Message), text, now),
        Writing::Comment { comment } => {
            let text = comment.as_ref().map_or("", |comment| &comment.text);
            guard.write(spot(ComposePlace::Comment), text, now);
        }
        Writing::Answers { answers, .. } => {
            let is_written = answers.iter().any(|answer| !answer.own.is_empty());
            guard.answer(session, is_written, now);
        }
        Writing::Again { .. } => {}
    });
    look();
}

/// The host changed a field to this.
pub(crate) fn came(session: &str, writing: &Writing) {
    if let Writing::Message { text, .. } = writing {
        GUARD.with_borrow_mut(|guard| guard.came(session, text, Instant::now()));
        look();
    } else {
        write(session, writing);
    }
}

/// The comment that the user wrote goes to the host.
pub(crate) fn add_comment(session: &str) {
    GUARD.with_borrow_mut(|guard| guard.add_comment(session, Instant::now()));
}

/// An input method began to compose a text there, or ended that.
pub(crate) fn compose(session: &str, place: ComposePlace, on: bool) {
    let spot = (session.to_owned(), place);
    GUARD.with_borrow_mut(|guard| guard.compose(spot, on, Instant::now()));
    look();
}

/// Has the chat show what is so now, and looks again when that changes.
pub(crate) fn look() {
    let now = Instant::now();
    let (state, next) = GUARD.with_borrow(|guard| (guard.state(now), guard.next_change(now)));
    if SHOWN.with_borrow(|shown| shown.as_ref() != Some(&state)) && views::show_guard(&state) {
        SHOWN.set(Some(state));
    }
    if let Some(next) = next
        && !LOOKS.replace(true)
    {
        after(next.duration_since(now).as_secs_f64(), || {
            defer_to_swift(|| {
                LOOKS.set(false);
                look();
            });
        });
    }
}

/// The approval that a menu answers which opens now.
pub(crate) fn target() -> Option<Target> {
    GUARD.with_borrow(|guard| guard.oldest_answerable(Instant::now()))
}

/// Whether an approval or a question waits in the selected session.
pub(crate) fn has_waiting() -> bool {
    GUARD.with_borrow(|guard| !guard.waiting.is_empty())
}

/// What the chat was given, for a check without the window.
pub(crate) fn debug() -> String {
    SHOWN.with_borrow(|shown| serde_json::to_string(shown).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(session: &str, approvals: &[&str], questions: &[&str]) -> Chat {
        let items = |ids: &[&str]| {
            let item = |id: &&str| match id.split_once('/') {
                Some((errand, id)) => Item {
                    id: id.into(),
                    asker: Some(Asker {
                        errand: errand.into(),
                        name: "Bot".into(),
                        is_worker: false,
                    }),
                },
                None => Item {
                    id: (*id).into(),
                    asker: None,
                },
            };
            ids.iter().map(item).collect()
        };
        Chat {
            session: Some(Header { id: session.into() }),
            approvals: items(approvals),
            inquiries: items(questions),
            comments: 0,
            attachments: Vec::new(),
        }
    }

    fn key(id: &str) -> ApprovalKey {
        let (errand, approval) = match id.split_once('/') {
            Some((errand, id)) => (Some(errand.to_owned()), id.to_owned()),
            None => (None, id.to_owned()),
        };
        ApprovalKey { errand, approval }
    }

    /// A guard, and the time so many milliseconds after it began.
    fn begin() -> (Guard, impl Fn(u64) -> Instant) {
        let start = Instant::now();
        let at = move |millis| start + Duration::from_millis(millis);
        (Guard::default(), at)
    }

    fn message(session: &str) -> Spot {
        (session.to_owned(), ComposePlace::Message)
    }

    #[test]
    fn a_message_denies_what_was_there_before_it() {
        for (begins, is_denied) in [(599, false), (600, true)] {
            let (mut guard, at) = begin();
            guard.show(chat("a", &["x"], &[]), at(0));
            guard.write(message("a"), "n", at(begins));
            // However long it takes.
            let state = guard.state(at(60_000));
            let expected: &[&str] = if is_denied { &["x"] } else { &[] };
            assert_eq!(state.denies, expected);
            assert_eq!(state.settled, ["x"], "if the user says so");
            assert_eq!(
                state.note,
                Some(if is_denied {
                    SendNote::Denies {
                        count: 1,
                        others: 0,
                    }
                } else {
                    SendNote::LeavesApprovals { count: 1 }
                })
            );
        }
    }

    #[test]
    fn what_comes_while_the_user_writes_goes_on_waiting() {
        let (mut guard, at) = begin();
        guard.show(chat("a", &["x"], &[]), at(0));
        guard.write(message("a"), "n", at(1000));
        guard.write(message("a"), "no", at(5000));
        guard.show(chat("a", &["x", "y"], &["q"]), at(2000));
        assert_eq!(
            guard.state(at(2599)).settled,
            ["x"],
            "too new for any press"
        );
        let state = guard.state(at(9000));
        assert_eq!(state.settled, ["x", "y", "q"]);
        assert_eq!(state.denies, ["x"]);
        assert_eq!(
            state.note,
            Some(SendNote::Denies {
                count: 1,
                others: 1
            })
        );
        guard.show(chat("a", &["y"], &["q"]), at(9000));
        let note = guard.state(at(9000)).note;
        assert_eq!(note, Some(SendNote::LeavesApprovals { count: 1 }));
        guard.show(chat("a", &[], &["q"]), at(9000));
        let state = guard.state(at(9000));
        assert_eq!(
            (state.denies.len(), state.note),
            (0, Some(SendNote::LeavesQuestions))
        );
        // A new message is about all of it.
        guard.write(message("a"), "", at(9000));
        guard.write(message("a"), "n", at(9001));
        let state = guard.state(at(9001));
        assert_eq!(state.denies, ["q"]);
        assert_eq!(state.note, Some(SendNote::Answers));
    }

    #[test]
    fn a_message_without_text_goes_by_when_it_is_sent() {
        let (mut guard, at) = begin();
        guard.show(chat("a", &["x"], &[]), at(0));
        assert_eq!(guard.state(at(599)).denies.len(), 0);
        assert_eq!(guard.state(at(600)).denies, ["x"]);
        guard.write(message("a"), "n", at(100));
        let state = guard.state(at(600));
        assert_eq!(state.denies.len(), 0);
        assert_eq!(state.settled, ["x"], "that was not begun");
    }

    #[test]
    fn composing_a_text_is_writing() {
        let (mut guard, at) = begin();
        guard.compose(message("a"), true, at(0));
        guard.show(chat("a", &["x"], &[]), at(1000));
        let left = Some(SendNote::LeavesApprovals { count: 1 });
        assert_eq!(guard.state(at(5000)).note, left);
        guard.write(message("a"), "n", at(5000));
        guard.compose(message("a"), false, at(5000));
        let state = guard.state(at(5000));
        assert_eq!((state.denies.len(), state.note), (0, left));
        // Given up without a text, the next one is new.
        guard.write(message("a"), "", at(6000));
        guard.compose(message("a"), true, at(6000));
        guard.compose(message("a"), false, at(6100));
        assert_eq!(
            guard.state(at(6100)).note,
            Some(SendNote::OutOfView { count: 1 })
        );
        guard.compose(message("a"), true, at(6200));
        assert_eq!(guard.state(at(6200)).denies, ["x"]);
    }

    #[test]
    fn composing_elsewhere_ends_it_before() {
        let (mut guard, at) = begin();
        guard.compose(message("a"), true, at(0));
        guard.compose(message("b"), true, at(1000));
        guard.show(chat("a", &["x"], &[]), at(2000));
        guard.write(message("a"), "n", at(5000));
        assert_eq!(guard.state(at(5000)).denies, ["x"], "it began just now");
        // An end that comes late is not about the other.
        guard.compose(message("a"), false, at(5000));
        guard.show(chat("b", &["y"], &[]), at(6000));
        guard.write(message("b"), "n", at(9000));
        assert_eq!(guard.state(at(9000)).denies.len(), 0);
    }

    #[test]
    fn a_comment_begins_with_its_first_letter() {
        let comment = || ("a".to_owned(), ComposePlace::Comment);
        for is_composed in [false, true] {
            let (mut guard, at) = begin();
            guard.show(chat("a", &[], &[]), at(0));
            if is_composed {
                guard.compose(comment(), true, at(0));
            } else {
                guard.write(comment(), "w", at(0));
            }
            guard.show(chat("a", &["x"], &[]), at(1000));
            assert_eq!(guard.state(at(5000)).denies, ["x"], "nothing to send yet");
            guard.write(comment(), "why", at(5000));
            guard.compose(comment(), false, at(5000));
            guard.add_comment("a", at(6000));
            guard.write(comment(), "", at(6000));
            // One that was made before the host had the comment.
            guard.show(chat("a", &["x"], &[]), at(6001));
            let with_comment = |approvals: &[&str]| Chat {
                comments: 1,
                ..chat("a", approvals, &[])
            };
            guard.show(with_comment(&["x"]), at(6100));
            let state = guard.state(at(9000));
            let left = Some(SendNote::LeavesApprovals { count: 1 });
            assert_eq!((state.denies.len(), state.note), (0, left));
        }
    }

    #[test]
    fn an_answer_that_becomes_the_message_began_as_an_answer() {
        let (mut guard, at) = begin();
        guard.show(chat("a", &[], &["q"]), at(0));
        guard.answer("a", true, at(1000));
        guard.show(chat("a", &["x"], &["q"]), at(2000));
        guard.came("a", "green", at(5000));
        guard.show(chat("a", &["x"], &[]), at(5000));
        let left = Some(SendNote::LeavesApprovals { count: 1 });
        assert_eq!(guard.state(at(5000)).note, left);
        // What the host puts there later has nothing to do with it.
        guard.write(message("a"), "", at(6000));
        guard.came("a", "queued", at(7000));
        assert_eq!(guard.state(at(7000)).denies, ["x"]);
    }

    #[test]
    fn files_and_comments_can_be_sent_without_a_text() {
        let (mut guard, at) = begin();
        let with_comments = |approvals: &[&str]| Chat {
            comments: 1,
            ..chat("a", approvals, &[])
        };
        guard.show(with_comments(&[]), at(0));
        guard.show(with_comments(&["x"]), at(1000));
        let state = guard.state(at(9000));
        assert_eq!(state.denies.len(), 0);
        assert_eq!(state.note, Some(SendNote::LeavesApprovals { count: 1 }));
        // What the user writes now is about what they see now.
        guard.write(message("a"), "n", at(9000));
        assert_eq!(guard.state(at(9000)).denies, ["x"]);
        guard.write(message("a"), "", at(9000));
        guard.show(chat("a", &["x"], &[]), at(9000));
        guard.show(with_comments(&["x"]), at(9001));
        let state = guard.state(at(9001));
        assert_eq!(
            state.note,
            Some(SendNote::Denies {
                count: 1,
                others: 0
            })
        );
    }

    #[test]
    fn others_than_the_agent_are_not_answered_by_a_message() {
        let (mut guard, at) = begin();
        guard.show(chat("a", &["e/x"], &["e/q"]), at(0));
        guard.write(message("a"), "n", at(1000));
        let state = guard.state(at(1000));
        assert_eq!((state.denies.len(), state.settled.len()), (0, 0));
        assert_eq!(state.note, None);
    }

    #[test]
    fn a_session_that_was_left_is_as_before() {
        let (mut guard, at) = begin();
        guard.show(chat("a", &["x"], &[]), at(0));
        guard.see("a", key("x"), true, at(0));
        guard.write(message("a"), "n", at(700));
        guard.show(chat("b", &["x"], &[]), at(1000));
        let state = guard.state(at(1000));
        assert_eq!((state.denies.len(), state.answerable.len()), (0, 0));
        guard.see("a", key("x"), true, at(1000));
        assert!(guard.in_view.is_empty(), "that is of the other session");
        guard.show(chat("a", &["x", "y"], &[]), at(2000));
        let state = guard.state(at(2100));
        assert_eq!(state.denies, ["x"]);
        assert!(state.answerable.is_empty(), "it has just come up again");
    }

    #[test]
    fn an_approval_takes_an_answer_once_it_was_in_view_for_a_while() {
        let (mut guard, at) = begin();
        guard.show(chat("a", &["x", "e/x"], &[]), at(0));
        assert_eq!(
            guard.state(at(0)).note,
            Some(SendNote::OutOfView { count: 2 })
        );
        guard.see("a", key("x"), true, at(1000));
        guard.see("a", key("x"), true, at(1500));
        assert_eq!(guard.next_change(at(1000)), Some(at(1600)));
        assert_eq!(guard.state(at(1599)).answerable.len(), 0);
        let state = guard.state(at(1600));
        assert_eq!(state.answerable, [key("x")]);
        assert_eq!(state.note, Some(SendNote::OutOfView { count: 1 }));
        assert_eq!(state.out_of_view, Some(key("e/x")));
        assert_eq!(guard.next_change(at(1600)), None);
        guard.see("a", key("x"), false, at(1700));
        assert_eq!(guard.state(at(1700)).answerable.len(), 0);
        guard.see("a", key("gone"), true, at(1700));
        assert_eq!(guard.in_view.len(), 0);
    }

    #[test]
    fn a_menu_is_about_the_oldest() {
        let (mut guard, at) = begin();
        guard.show(chat("a", &["e/x"], &[]), at(0));
        guard.show(chat("a", &["y", "e/x"], &[]), at(100));
        guard.see("a", key("y"), true, at(100));
        assert_eq!(guard.oldest_answerable(at(1000)), None, "not in view");
        guard.see("a", key("e/x"), true, at(1000));
        let target = guard.oldest_answerable(at(1600)).unwrap();
        assert_eq!(target.approval, key("e/x"));
        let Action::Decide { errand, .. } = target.decide(Decision::Deny) else {
            panic!("a decision");
        };
        assert_eq!(errand.as_deref(), Some("e"));
    }
}
