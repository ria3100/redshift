// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user is writing, by session. Each screen has a copy to type into. It tells the host what
//! changed in that, and is told what changed here, and by [`ToScreen::Kept`] what a crash does not
//! lose any more.

use std::collections::{HashMap, HashSet};

use redshift_core::draft::{Drafts, Filled, Inquiry, Remark, RemarkPlace, Remarking, Waiting};
use redshift_core::errand::{Errand, Said};
use redshift_core::id::new_id;
use redshift_core::log;
use redshift_core::pull::PullRef;
use redshift_core::quote::keep;
use redshift_core::recall::Recalled;
use redshift_core::said::Letter;
use redshift_core::saving::Failing;
use redshift_core::store::{Saved, Store};
use redshift_core::text::visible;
use redshift_core::workspace::{Comment, Side, Workspace};

use super::mention::{Outgoing, Then, mention};
use super::reply::place_of;
use super::screen::ScreenId;
use super::{SAVE_INTERVAL, State, When, discard, refresh_soon, report_error, with};
use crate::changes::{Begun, Changes};
use crate::snapshot;
use crate::snapshot::pull::post_to;
use redshift_os::after;
use redshift_protocol::contract::{
    Action, BotMention, CommentPlace, Field, LineSide, Writing, WrittenAnswer, WrittenComment,
};
use redshift_protocol::message::{Revision, ToScreen};

#[derive(Default)]
struct Entry {
    drafts: Drafts,
    is_save_due: bool,
    /// Revisions that are told of once they are saved.
    unsaved: Vec<(ScreenId, String)>,
    /// What the user brought back into the message.
    recalled: Option<Recalled>,
}

/// By session.
#[derive(Default)]
pub(super) struct Drafting(HashMap<String, Entry>);

/// What a screen has of a field.
#[derive(Default)]
struct Copy {
    /// The revision that it has; empty as long as nothing was written.
    has: String,
    /// The last one that it wrote on this connection.
    heard: Option<String>,
    /// The user did something there that put text into the field.
    goes_on: bool,
}

#[derive(Default)]
pub(super) struct Copies(HashMap<(String, Field), Copy>);

impl Copies {
    /// Everything is sent again. The screen still wrote what it wrote.
    pub(super) fn doubt(&mut self) {
        for copy in self.0.values_mut() {
            copy.has.clear();
        }
    }

    /// The app connects again, or it is another one.
    pub(super) fn forget_all(&mut self) {
        self.0.clear();
    }

    pub(super) fn forget(&mut self, session: &str) {
        self.0.retain(|(of, _), _| of != session);
    }

    fn of(&mut self, session: &str, field: Field) -> &mut Copy {
        self.0.entry((session.to_owned(), field)).or_default()
    }
}

/// The screen changed something that it writes.
pub fn write(at: ScreenId, session: &str, writing: Writing, revision: &Revision) {
    with(|state| state.write(at, session, writing, revision));
    refresh_soon();
}

/// Does what sends something that the user wrote, once.
pub(super) fn send(at: ScreenId, action: Action, sent: &Revision) {
    with(|state| state.send_written(at, action, sent));
    super::settle();
}

/// Puts what was sent with a connection that broke off back into its field, if it did not arrive.
pub(super) fn give_back(at: ScreenId, action: Action, sent: &Revision) {
    with(|state| state.give_written_back(at, action, sent));
    refresh_soon();
}

/// Saves all that is being written now, then goes on.
pub fn once_drafts_saved(then: impl FnOnce() + Send + 'static) {
    with(|state| state.part_once_saved(then));
}

impl Drafting {
    pub(super) fn load(store: &Store, workspace: &mut Workspace) -> Self {
        let mut all = Self::default();
        let mut has_moved = false;
        for session in &mut workspace.sessions {
            let read = report_error(
                "read what was being written",
                store.load_drafts(&session.id),
            );
            if let Some(drafts) = read.flatten() {
                let items = if drafts.is_saying() {
                    let items = store.load_items(&session.id);
                    report_error("read a conversation", items).flatten()
                } else {
                    None
                };
                let items = items.unwrap_or_default();
                let (drafts, quotes) = drafts.restored(&items, session.queue.items());
                has_moved |= !quotes.is_empty();
                keep(&mut session.quotes, quotes);
                let entry = Entry {
                    drafts,
                    ..Entry::default()
                };
                all.0.insert(session.id.clone(), entry);
            }
        }
        if has_moved {
            // Before the drafts, which go on without them.
            report_error("save the workspace", store.save_workspace(workspace));
        }
        all
    }

    pub(super) fn sessions(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    pub(super) fn get(&self, session: &str) -> Option<&Drafts> {
        Some(&self.0.get(session)?.drafts)
    }

    /// The user prepares something there.
    pub(super) fn has_any(&self, session: &str) -> bool {
        self.get(session).is_some_and(Drafts::has_any)
    }

    pub(super) fn has_message(&self, session: &str) -> bool {
        self.get(session).is_some_and(Drafts::has_message)
    }

    /// A message there was sent and is not said yet, as the user has to agree to something first.
    pub(super) fn awaits_saying(&self, session: &str) -> bool {
        self.get(session).is_some_and(Drafts::awaits_saying)
    }

    pub(super) fn forget(&mut self, session: &str) {
        self.0.remove(session);
    }

    fn remarks(&self, session: &str) -> impl Iterator<Item = (&RemarkPlace, Begun)> {
        let all = self.get(session).map_or(&[][..], |drafts| &drafts.remarks);
        all.iter().filter_map(|Remarking { place, remark }| {
            let begun = Begun::of(&place.path, place.side, remark.value().as_ref()?)?;
            Some((place, begun))
        })
    }

    /// What the comments being written there are about.
    pub(super) fn begun(&self, session: &str) -> Vec<Begun> {
        self.remarks(session).map(|(_, begun)| begun).collect()
    }

    /// The comments being written whose lines are others now than when they were begun.
    pub(super) fn outdated(&self, changes: &Changes) -> Vec<CommentPlace> {
        let session = changes.session.as_deref().unwrap_or_default();
        let remarks = self.remarks(session);
        let outdated = remarks.filter(|(_, begun)| changes.is_outdated(begun));
        outdated.map(|(place, _)| comment_place(place)).collect()
    }
}

fn said(text: String, mentions: Vec<BotMention>) -> Said {
    Said::marked(text, mentions.into_iter().map(mention).collect())
}

fn side(side: LineSide) -> Side {
    match side {
        LineSide::Old => Side::Old,
        LineSide::New => Side::New,
    }
}

fn remark_place(place: CommentPlace) -> RemarkPlace {
    RemarkPlace {
        id: place.id,
        path: place.path,
        side: side(place.side),
        line: place.line,
    }
}

fn comment_place(place: &RemarkPlace) -> CommentPlace {
    CommentPlace {
        id: place.id.clone(),
        path: place.path.clone(),
        side: match place.side {
            Side::Old => LineSide::Old,
            Side::New => LineSide::New,
        },
        line: place.line,
    }
}

fn remark(
    (first, last): (u32, u32),
    code: Option<String>,
    text: String,
    mentions: Vec<BotMention>,
) -> Remark {
    let Said { text, mentions } = said(text, mentions);
    Remark {
        first,
        last,
        code,
        text,
        mentions,
    }
}

fn written_comment(remark: &Remark) -> WrittenComment {
    WrittenComment {
        first: remark.first,
        last: remark.last,
        code: remark.code.clone(),
        text: remark.text.clone(),
        mentions: snapshot::mentions(&remark.mentions),
    }
}

fn filled(answer: WrittenAnswer) -> Filled {
    Filled {
        choices: answer.choices,
        own: answer.own,
        uses_own: answer.uses_own,
    }
}

fn written_answer(filled: &Filled) -> WrittenAnswer {
    WrittenAnswer {
        choices: filled.choices.clone(),
        own: filled.own.clone(),
        uses_own: filled.uses_own,
    }
}

/// The fields of the session, with the revision that each has.
fn fields(drafts: &Drafts) -> Vec<(Field, &str)> {
    let mut all = vec![(Field::Message, drafts.message.revision())];
    for Remarking { place, remark } in &drafts.remarks {
        let place = comment_place(place);
        all.push((Field::Comment { place }, remark.revision()));
    }
    if let Some(again) = &drafts.again {
        let redo = again.redo.clone();
        all.push((Field::Again { redo }, again.said.revision()));
    }
    for answers in &drafts.answers {
        let Inquiry { errand, id } = answers.to.clone();
        let field = Field::Answers {
            errand,
            inquiry: id,
        };
        all.push((field, answers.filled.revision()));
    }
    for reply in &drafts.replies {
        let field = Field::Reply {
            pull: reply.pull.clone(),
            to: post_to(&reply.to),
        };
        all.push((field, reply.text.revision()));
    }
    all
}

fn writing(drafts: &Drafts, field: &Field) -> Option<Writing> {
    Some(match field {
        Field::Message => {
            let said = drafts.message.value();
            Writing::Message {
                text: said.text.clone(),
                mentions: snapshot::mentions(&said.mentions),
            }
        }
        Field::Again { redo } => {
            let said = drafts.again.as_ref()?.said.value();
            Writing::Again {
                redo: redo.clone(),
                text: said.text.clone(),
                mentions: snapshot::mentions(&said.mentions),
            }
        }
        Field::Comment { place } => {
            let mut all = drafts.remarks.iter();
            let written = all.find(|other| comment_place(&other.place) == *place)?;
            let remark = written.remark.value().as_ref();
            Writing::Comment {
                place: place.clone(),
                comment: remark.map(written_comment),
            }
        }
        Field::Answers { errand, inquiry } => {
            let mut all = drafts.answers.iter();
            let answers = all.find(|other| other.to.errand == *errand && other.to.id == *inquiry);
            Writing::Answers {
                errand: errand.clone(),
                inquiry: inquiry.clone(),
                answers: (answers?.filled.value().iter())
                    .map(written_answer)
                    .collect(),
            }
        }
        Field::Reply { pull, to } => {
            let mut all = drafts.replies.iter();
            let reply = all.find(|other| other.pull == *pull && post_to(&other.to) == *to)?;
            Writing::Reply {
                pull: pull.clone(),
                to: to.clone(),
                text: reply.text.value().clone(),
            }
        }
    })
}

impl State {
    /// Changes what is being written, and saves it soon.
    pub(super) fn change_drafts<R>(
        &mut self,
        session: &str,
        change: impl FnOnce(&mut Drafts) -> R,
    ) -> R {
        let entry = self.drafts.0.entry(session.to_owned()).or_default();
        let result = change(&mut entry.drafts);
        if !std::mem::replace(&mut entry.is_save_due, true) {
            let session = session.to_owned();
            after(SAVE_INTERVAL, move || {
                with(|state| {
                    let entry = state.drafts.0.get(&session);
                    if entry.is_some_and(|entry| entry.is_save_due) {
                        state.save_drafts(&session);
                    }
                });
            });
        }
        result
    }

    /// Tells the screens what is saved, once it is. What cannot be is saved again when something can.
    pub(super) fn save_drafts(&mut self, session: &str) {
        let Some(entry) = self.drafts.0.get_mut(session) else {
            return;
        };
        entry.is_save_due = false;
        let saved = self.store.save_drafts(session, &entry.drafts);
        if let Err(error) = &saved {
            log::could_not("save what is being written", error);
        }
        let count = entry.unsaved.len();
        if count == 0 {
            return;
        }
        let last = entry.unsaved[count - 1].1.clone();
        let owner = session.to_owned();
        let files = [Saved::Drafts(session)];
        self.tell_once_saved(saved, &files, Failing::Wait, move |state, saved| {
            if saved.is_ok() {
                state.tell_kept(&owner, Some(&last));
            }
        });
    }

    /// Tells of the revisions up to `last`, or of all.
    fn tell_kept(&mut self, session: &str, last: Option<&str>) {
        let Some(entry) = self.drafts.0.get_mut(session) else {
            return;
        };
        let end = match last {
            Some(last) => {
                let mut all = entry.unsaved.iter();
                all.rposition(|(_, revision)| revision == last)
                    .map_or(0, |last| last + 1)
            }
            None => entry.unsaved.len(),
        };
        let kept: Vec<_> = entry.unsaved.drain(..end).collect();
        for (at, revision) in kept {
            self.send_to(at, ToScreen::Kept { revision });
        }
    }

    /// Those that a screen still waits for.
    pub(super) fn save_unsaved_drafts(&mut self) {
        let all = self.drafts.0.iter();
        let unsaved: Vec<String> = all
            .filter(|(_, entry)| !entry.unsaved.is_empty())
            .map(|(session, _)| session.clone())
            .collect();
        for session in unsaved {
            self.save_drafts(&session);
        }
    }

    /// Nothing is being saved any more.
    pub(super) fn tell_kept_drafts(&mut self) {
        for session in self.drafts.sessions() {
            if !self.store.is_unsaved(Saved::Drafts(&session)) {
                self.tell_kept(&session, None);
            }
        }
    }

    pub(super) fn save_all_drafts(&mut self) {
        for session in self.drafts.sessions() {
            self.save_drafts(&session);
        }
    }

    /// The screen wrote the revision, and is told once that is saved.
    fn heard(&mut self, at: ScreenId, session: &str, field: Field, revision: &str) {
        if let Some(screen) = self.screens.get_mut(at) {
            let copy = screen.copies.of(session, field);
            revision.clone_into(&mut copy.has);
            copy.heard = Some(revision.to_owned());
        }
        if let Some(entry) = self.drafts.0.get_mut(session) {
            entry.unsaved.push((at, revision.to_owned()));
        }
    }

    /// Puts a quotation after what the user is writing, for them to go on.
    pub(super) fn quote(&mut self, at: ScreenId, session: &str, text: &str) {
        let said = Said {
            text: format!("{text}\n\n"),
            mentions: Vec::new(),
        };
        self.change_drafts(session, |drafts| drafts.add(&said));
        self.goes_on_writing(at, session);
    }

    /// What the user did on the screen put text into the message, or into what they start over with.
    pub(super) fn goes_on_writing(&mut self, at: ScreenId, session: &str) {
        let again = self.drafts.get(session).and_then(|drafts| {
            let redo = drafts.again.as_ref()?.redo.clone();
            Some(Field::Again { redo })
        });
        if let Some(screen) = self.screens.get_mut(at) {
            let field = again.unwrap_or(Field::Message);
            screen.copies.of(session, field).goes_on = true;
        }
    }

    /// Whether only words can be in the message, and they go to the agent as one.
    fn can_recall(&self, session: &str) -> bool {
        let is_plain = self
            .drafts
            .get(session)
            .is_none_or(|drafts| drafts.again.is_none() && drafts.attachments.is_empty());
        let entry = self.workspace.session(session);
        let live = self.lives.get(session);
        is_plain
            && entry.is_some_and(|entry| !entry.adds_to_message())
            && live
                .is_some_and(|live| live.attaching.is_empty() && live.exchange.inquiries.is_empty())
            && !self.is_removing(session)
    }

    /// What was brought back, as long as the user changes nothing in it.
    pub(super) fn recalled(&self, session: &str) -> Option<&Recalled> {
        let entry = self.drafts.0.get(session)?;
        let text = &entry.drafts.message.value().text;
        let recalled = entry.recalled.as_ref()?;
        let items = self.lives.get(session)?.exchange.timeline.items();
        let is_there = recalled.said.text == *text && recalled.is_in(items);
        (is_there && self.can_recall(session)).then_some(recalled)
    }

    /// Goes through what the user said in the session, from an empty message on and back to it.
    pub(super) fn bring_back(&mut self, at: ScreenId, session: &str, earlier: bool) {
        self.open(session);
        if !self.can_recall(session) {
            return;
        }
        let drafts = self.drafts.get(session);
        let is_empty = drafts.is_none_or(|drafts| drafts.message.value().text.is_empty());
        let items = self.lives.get(session);
        let items = items.map_or(&[][..], |live| live.exchange.timeline.items());
        let next = match self.recalled(session) {
            // After the last one the message is empty again.
            Some(now) if !earlier => Some(now.later(items)),
            Some(now) => now.earlier(items).map(Some),
            None if earlier && is_empty => Recalled::last(items).map(Some),
            None => None,
        };
        let Some(next) = next else {
            return;
        };
        let said = next.as_ref().map(|next| next.said.clone());
        self.change_drafts(session, |drafts| {
            drafts.message.change(said.unwrap_or_default());
        });
        if let Some(entry) = self.drafts.0.get_mut(session) {
            entry.recalled = next;
        }
        self.goes_on_writing(at, session);
    }

    /// Whether there is nothing to write in. The screen is not to ask again for that.
    fn is_gone(&mut self, at: ScreenId, session: &str, revision: &str) -> bool {
        self.open(session);
        let is_gone = !self.lives.contains_key(session);
        if is_gone {
            self.send_to(
                at,
                ToScreen::Kept {
                    revision: revision.to_owned(),
                },
            );
        }
        is_gone
    }

    pub(super) fn write(
        &mut self,
        at: ScreenId,
        session: &str,
        writing: Writing,
        revision: &Revision,
    ) {
        if self.is_gone(at, session, &revision.id) {
            return;
        }
        let field = writing.field();
        let (id, after) = (&*revision.id, &*revision.after);
        match writing {
            Writing::Message { text, mentions } => {
                let said = said(text, mentions);
                self.change_drafts(session, |drafts| drafts.message.write(id, after, said));
            }
            Writing::Again {
                redo,
                text,
                mentions,
            } => {
                let said = said(text, mentions);
                self.change_drafts(session, |drafts| drafts.write_again(&redo, id, after, said));
            }
            Writing::Comment { place, comment } => {
                let place = remark_place(place);
                let remark = comment.map(|comment| {
                    let lines = (comment.first, comment.last);
                    remark(lines, comment.code, comment.text, comment.mentions)
                });
                let before = self.drafts.begun(session);
                self.change_drafts(session, |drafts| {
                    drafts.write_remark(place, (id, after), remark);
                });
                let now = self.drafts.begun(session);
                if now != before {
                    self.screens.mark_changes(session);
                }
                if now.iter().any(|begun| !before.contains(begun)) {
                    // The lines may have changed before the first letter.
                    self.read_changes_of(session);
                }
            }
            Writing::Answers {
                errand,
                inquiry,
                answers,
            } => {
                let to = Inquiry {
                    errand,
                    id: inquiry,
                };
                let questions = self.questions(session, &to);
                let filled = answers.into_iter().map(filled).collect();
                self.change_drafts(session, |drafts| {
                    drafts.write_answers(to, questions, (id, after), filled);
                });
            }
            Writing::Reply { pull, to, text } => {
                let place = (pull, place_of(to));
                self.change_drafts(session, |drafts| {
                    drafts.write_reply(place, (id, after), text);
                });
            }
        }
        self.heard(at, session, field, &revision.id);
    }

    /// GitHub has these, whichever session they were written in.
    pub(super) fn end_replies(&mut self, pull: &PullRef, letters: &[Letter]) {
        if letters.is_empty() {
            return;
        }
        let pull = pull.url();
        for session in self.drafts.sessions() {
            self.change_drafts(&session, |drafts| {
                for letter in letters {
                    drafts.end_reply(&pull, &letter.to, &letter.text);
                }
            });
            self.save_drafts(&session);
        }
    }

    /// Those that wait for an answer.
    fn questions(&self, session: &str, to: &Inquiry) -> Option<Vec<String>> {
        let mut exchanges = self.lives.get(session)?.exchanges();
        exchanges.find_map(|(asker, talk)| {
            if asker.map(Errand::talk) != to.errand.as_deref() {
                return None;
            }
            let inquiry = talk.inquiries.iter().find(|other| other.id == to.id)?;
            let questions = inquiry.questions.iter();
            Some(questions.map(|question| question.text.clone()).collect())
        })
    }

    /// Without `sent` from a screen, what is in the field stays there.
    pub(super) fn send_by_itself(&mut self, at: ScreenId, action: Action) {
        self.send_written(at, action, &Revision::new(Vec::new()));
    }

    fn send_written(&mut self, at: ScreenId, action: Action, sent: &Revision) {
        let Some((session, field)) = action.sends() else {
            return self.perform(at, action);
        };
        if self.is_gone(at, &session, &sent.id) {
            return;
        }
        if self.take_written(at, &session, field, &action, sent) {
            self.do_written(at, &session, action, &sent.id);
        }
        // Last, so that a crash rather leaves the text in both places than in none.
        self.save_workspace();
        self.save_drafts(&session);
    }

    /// The field is as the screen has it once that is sent: empty, but one that the session starts
    /// over with keeps its text until that is done. Returns `false` for what arrived before.
    fn take_written(
        &mut self,
        at: ScreenId,
        session: &str,
        field: Field,
        action: &Action,
        sent: &Revision,
    ) -> bool {
        let (id, after) = (&*sent.id, &*sent.after);
        let is_new = self.change_drafts(session, |drafts| {
            if drafts.has_taken(id) {
                return false;
            }
            drafts.took(id);
            match (action, &field) {
                (_, Field::Comment { place }) => {
                    drafts.write_remark(remark_place(place.clone()), (id, after), None);
                }
                (
                    Action::Redo {
                        redo,
                        text,
                        mentions,
                        ..
                    },
                    _,
                ) => {
                    let said = said(text.clone(), mentions.clone());
                    drafts.write_again(redo, id, after, said);
                }
                _ => drafts.message.write(id, after, Said::default()),
            }
            true
        });
        self.heard(at, session, field, id);
        is_new
    }

    fn do_written(&mut self, at: ScreenId, session: &str, action: Action, id: &str) {
        let (text, mentions, then) = match action {
            Action::Send {
                text,
                mentions,
                denies,
                ..
            } => {
                let denies = self.seen(at, session, denies);
                (text, mentions, Then::Say(When::Now(denies)))
            }
            Action::Queue { text, mentions, .. } => (text, mentions, Then::Say(When::Done)),
            Action::Redo {
                redo,
                text,
                mentions,
                ..
            } => {
                if !self.prepares(session, &redo) {
                    return;
                }
                (text, mentions, Then::Redo)
            }
            other => return self.add_comment(at, session, other),
        };
        let waiting = Waiting::new(id.to_owned(), self.said(session, &text, mentions));
        if matches!(then, Then::Say(_)) {
            self.change_drafts(session, |drafts| drafts.wait_with(waiting.clone()));
        }
        self.say_if_agreed(at, Outgoing::new(session, waiting, then));
    }

    fn add_comment(&mut self, at: ScreenId, session: &str, action: Action) {
        let Action::SaveComment {
            place,
            first,
            last,
            code,
            text,
            mentions,
            ..
        } = action
        else {
            return;
        };
        let CommentPlace { id, path, side, .. } = place;
        let side = self::side(side);
        let begun = remark((first, last), code, String::new(), Vec::new());
        let (now, is_outdated) = self.screens.get(at).map_or_default(|screen| {
            let changes = &screen.changes;
            let about = Begun::of(&path, side, &begun);
            (
                changes.excerpt(&path, side, first, last),
                about.is_some_and(|about| changes.is_outdated(&about)),
            )
        });
        // What shows has codes for hidden characters. The agent gets the lines themselves if they
        // are still there.
        let excerpt = begun.code.filter(|code| visible(&now) != *code);
        let Said { text, mentions } = self.said(session, &text, mentions);
        let comment = Comment {
            id: id.unwrap_or_else(new_id),
            path,
            side,
            first,
            last,
            excerpt: excerpt.unwrap_or(now),
            is_outdated,
            text,
            mentions,
        };
        self.save_comment(session, comment);
    }

    fn give_written_back(&mut self, at: ScreenId, action: Action, sent: &Revision) {
        let Some((session, field)) = action.sends() else {
            return;
        };
        if self.is_gone(at, &session, &sent.id) {
            return;
        }
        if self.take_written(at, &session, field.clone(), &action, sent) {
            if let Some(screen) = self.screens.get_mut(at) {
                screen.copies.of(&session, field.clone()).goes_on = true;
            }
            self.change_drafts(&session, |drafts| match action {
                Action::Send { text, mentions, .. } | Action::Queue { text, mentions, .. } => {
                    drafts.give_back(&Waiting::new(sent.id.clone(), said(text, mentions)));
                }
                Action::SaveComment {
                    first,
                    last,
                    code,
                    text,
                    mentions,
                    ..
                } => {
                    if let Field::Comment { place } = field {
                        let remark = remark((first, last), code, text, mentions);
                        drafts.add_remark(remark_place(place), remark);
                    }
                }
                // To start over with; it stayed in its field.
                _ => {}
            });
            self.screens.mark_changes(&session);
        }
        self.save_drafts(&session);
    }

    /// Sends the screen what differs from what it has in the session that is selected there.
    pub(super) fn refresh_drafts(&mut self, at: ScreenId) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let Some(session) = screen.selected.clone() else {
            return;
        };
        let Some(entry) = self.drafts.0.get_mut(&session) else {
            return;
        };
        let mut new = Vec::new();
        for (field, revision) in fields(&entry.drafts) {
            let copy = screen.copies.of(&session, field.clone());
            if copy.has == revision {
                continue;
            }
            let Some(writing) = writing(&entry.drafts, &field) else {
                continue;
            };
            revision.clone_into(&mut copy.has);
            new.push(ToScreen::Draft {
                session: session.clone(),
                writing,
                revision: revision.to_owned(),
                heard: copy.heard.clone(),
                goes_on: std::mem::take(&mut copy.goes_on),
            });
            let kept = revision.to_owned();
            if entry.is_save_due {
                entry.unsaved.push((at, kept));
            } else {
                new.push(ToScreen::Kept { revision: kept });
            }
        }
        for what in new {
            self.send_to(at, what);
        }
    }

    /// Questions can go away with the agent, or as the user says something else instead.
    pub(super) fn let_go_of_answers(&mut self) {
        let mut gone: Vec<(String, Inquiry)> = Vec::new();
        for (session, entry) in &self.drafts.0 {
            for answers in &entry.drafts.answers {
                if self.questions(session, &answers.to).is_none() {
                    gone.push((session.clone(), answers.to.clone()));
                }
            }
        }
        for (session, to) in gone {
            self.change_drafts(&session, |drafts| drafts.lose_answers(&to));
        }
    }

    /// The user answered the questions, or closed them.
    pub(super) fn end_answers(&mut self, session: &str, errand: Option<String>, inquiry: String) {
        let to = Inquiry {
            errand,
            id: inquiry,
        };
        if self.questions(session, &to).is_none() {
            self.change_drafts(session, |drafts| drafts.end_answers(&to));
        }
    }

    /// Removes copies of images that nothing has any more.
    pub(super) fn discard_unsent(&self, session: &str, files: Vec<super::Attachment>) {
        let used: HashSet<_> = (self.drafts.get(session).into_iter())
            .flat_map(Drafts::files)
            .map(|file| &file.path)
            .collect();
        for file in files {
            let live = self.lives.get(session);
            if !used.contains(&file.path) && !live.is_some_and(|live| live.has_sent(&file.path)) {
                discard(file);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_agent::{Event, Question as Asked};
    use redshift_core::agent::AgentId;
    use redshift_core::queue::Queued;
    use redshift_core::quote::{Quote, QuoteKind, Quoted, split_message};
    use redshift_core::rewind::{Origin, Point, Rewind, Stage};
    use redshift_core::timeline::{Attachment, Item, Timeline};
    use redshift_core::workspace::{Look, message_with};
    use redshift_git::{Change, DiffLine, FileDiff, Hunk, LineKind};

    use super::super::bring::Coming;
    use super::super::mention::{Asking, Outgoing};
    use super::super::refusal::{act, take_back};
    use super::super::removal::Removal;
    use super::super::testing::{open, take, with_sessions};
    use super::super::{STATE, close_screen, lost, open_screen, shown};
    use super::*;
    use crate::attach::Attached;
    use crate::bots::{FOLDER, Found, Head};
    use crate::profile;
    use crate::work::{self, Preparing};
    use redshift_protocol::contract::{ChangesScope, ChatRow, PointedBot, SidePanel};
    use redshift_protocol::message::RedoKind;

    const AT: ScreenId = ScreenId::WINDOW;

    /// The state of [`with_sessions`] in its place.
    struct App {
        data: PathBuf,
        /// Shows "a", as the window does.
        other: ScreenId,
    }

    impl App {
        fn new() -> Self {
            let (mut state, data) = with_sessions();
            let other = state.screens.add(state.workspace.selected.clone());
            open(&mut state, other);
            STATE.set(Some(state));
            Self { data, other }
        }

        /// Gives the project a bot. Returns the mark for its name at `at`.
        fn bot(&self, id: &str, name: &str, at: u32) -> BotMention {
            let folder = self.data.join("shop").join(FOLDER).join(id);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("SOUL.md"), format!("# {name}\n\nReviews.")).unwrap();
            let bot = PointedBot {
                bot: snapshot::bot(id, name, &Look::default()),
                of_project: true,
            };
            BotMention { at, bot }
        }

        /// As after a host was killed: what is on disk is all there is.
        fn start_again(&self) {
            let store = || Store::new(self.data.join("data"));
            on(|state| {
                state.lives.clear();
                state.drafts = Drafting::load(&store(), &mut state.workspace);
                for session in ["a", "b", "c"] {
                    state.open(session);
                }
            });
            for at in [AT, self.other] {
                open_screen(at, "en", None);
            }
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            drop(STATE.take());
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    /// Files are read that the user added on the screen.
    fn reads(state: &mut State, at: ScreenId) {
        let files = Coming::files("f".into(), at);
        state.lives.get_mut("a").unwrap().attaching.push(files);
    }

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    fn message(text: &str) -> Writing {
        Writing::Message {
            text: text.into(),
            mentions: Vec::new(),
        }
    }

    fn revision(id: &str, after: &[&str]) -> Revision {
        Revision {
            id: id.into(),
            after: after.iter().map(|name| (*name).to_owned()).collect(),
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

    fn drafts<R>(f: impl FnOnce(&Drafts) -> R) -> R {
        on(|state| f(state.drafts.get("a").unwrap()))
    }

    fn text() -> String {
        drafts(|drafts| drafts.message.value().text.clone())
    }

    /// What the screen is told of drafts: the texts with the revision heard, and what is kept.
    fn told(at: ScreenId) -> (Vec<(String, Option<String>)>, Vec<String>) {
        let (mut texts, mut kept) = (Vec::new(), Vec::new());
        for _ in 0..2 {
            on(State::refresh);
            shown(at, u64::MAX);
        }
        for what in on(|state| take(state, at)) {
            match what {
                ToScreen::Draft { writing, heard, .. } => {
                    let text = match writing {
                        Writing::Message { text, .. }
                        | Writing::Again { text, .. }
                        | Writing::Reply { text, .. } => text,
                        Writing::Comment { comment, .. } => {
                            comment.map_or_else(String::new, |comment| comment.text)
                        }
                        Writing::Answers { answers, .. } => answers[0].own.clone(),
                    };
                    texts.push((text, heard));
                }
                ToScreen::Kept { revision: id } => kept.push(id),
                _ => {}
            }
        }
        (texts, kept)
    }

    fn save() {
        on(|state| state.save_drafts("a"));
    }

    /// Texts that the user said, in the conversation or the queue.
    fn said_by_user() -> Vec<String> {
        on(|state| {
            let items = state.lives["a"].exchange.timeline.items().iter();
            let said = items.filter_map(|item| match item {
                Item::User { text, .. } => Some(text.clone()),
                _ => None,
            });
            let queue = state.workspace.session("a").unwrap().queue.items();
            said.chain(queue.iter().map(|queued| queued.text.clone()))
                .collect()
        })
    }

    fn hold_messages() {
        // Sent messages wait in the queue rather than start an agent.
        on(|state| state.lives.get_mut("a").unwrap().working_since = Some(1));
    }

    fn queues(text: &str) -> Action {
        Action::Queue {
            session: "a".into(),
            text: text.into(),
            mentions: Vec::new(),
        }
    }

    #[test]
    fn what_is_written_is_told_of_once_it_is_saved() {
        let app = App::new();
        on(|state| state.write(AT, "a", message("one"), &revision("1", &[""])));
        assert_eq!(told(AT), (vec![], vec![]), "not saved, and it has it");
        let texts = vec![("one".into(), None)];
        assert_eq!(told(app.other), (texts, vec![]));
        save();
        assert_eq!(told(AT), (vec![], vec!["1".into()]));
        assert_eq!(told(app.other), (vec![], vec!["1".into()]));
        app.start_again();
        assert_eq!(text(), "one");
        let expected = (vec![("one".into(), None)], vec!["1".into()]);
        assert_eq!(told(AT), expected);
    }

    #[test]
    fn two_screens_write_the_same_message() {
        let app = App::new();
        on(|state| {
            state.write(AT, "a", message("one two"), &revision("1", &[""]));
            state.refresh();
            state.write(AT, "a", message("zero one two"), &revision("2", &["1"]));
            state.write(app.other, "a", message("one two!"), &revision("x", &["1"]));
        });
        assert_eq!(text(), "zero one two!");
        let (texts, _) = told(AT);
        assert_eq!(texts, [("zero one two!".into(), Some("2".into()))]);
        let (texts, _) = told(app.other);
        let last = texts.last().unwrap();
        assert_eq!(last, &("zero one two!".into(), Some("x".into())));
    }

    #[test]
    fn a_message_is_sent_once() {
        let app = App::new();
        hold_messages();
        on(|state| {
            state.write(AT, "a", message("he"), &revision("1", &[""]));
            state.write(
                app.other,
                "a",
                message("he\n\nmore"),
                &revision("x", &["1"]),
            );
            let sent = revision("2", &["1"]);
            state.send_written(AT, queues("hello"), &sent);
            state.send_written(AT, queues("hello"), &sent);
            state.give_written_back(AT, queues("hello"), &sent);
        });
        assert_eq!(said_by_user(), ["hello"]);
        assert_eq!(text(), "\n\nmore", "that of the other screen stays");
        assert!(told(AT).1.contains(&"2".to_owned()));
        app.start_again();
        on(|state| state.give_written_back(AT, queues("hello"), &revision("2", &["1"])));
        assert_eq!(text(), "\n\nmore", "nor after a restart");
    }

    #[test]
    fn what_did_not_arrive_goes_back_and_is_not_sent() {
        let app = App::new();
        on(|state| {
            state.write(AT, "a", message("hel"), &revision("1", &[""]));
            state.save_drafts("a");
        });
        app.start_again();
        let sent = revision("2", &["1"]);
        on(|state| {
            state.give_written_back(AT, says("hello"), &sent);
            state.give_written_back(AT, says("hello"), &sent);
        });
        assert_eq!((text(), said_by_user().len()), ("hello".into(), 0));
        // What the user wrote since does not take its place.
        on(|state| state.write(AT, "a", message("next"), &revision("3", &["1", "2"])));
        assert_eq!(text(), "hello\n\nnext");
        let (texts, _) = told(AT);
        let last = ("hello\n\nnext".into(), Some("3".into()));
        assert_eq!(texts.last(), Some(&last));
        save();
        app.start_again();
        assert_eq!(text(), "hello\n\nnext");
    }

    #[test]
    fn what_was_refused_and_put_back_is_there_once_and_sent_once() {
        let _app = App::new();
        hold_messages();
        on(|state| state.write(AT, "a", message("hel"), &revision("1", &[""])));
        let sent = revision("2", &["1"]);
        act(AT, 1, Action::Unknown, Some(&sent));
        // The connection broke off before the screen heard that.
        take_back(AT, 1, Action::Unknown, &sent);
        assert_eq!((text(), said_by_user().len()), ("hel".into(), 0));
        let back = revision("3", &["1", "2"]);
        on(|state| state.write(AT, "a", message("hello"), &back));
        assert_eq!((text(), said_by_user().len()), ("hello".into(), 0));
        act(AT, 2, queues("hello"), Some(&revision("4", &["3"])));
        assert_eq!(
            (text(), said_by_user()),
            (String::new(), vec!["hello".into()])
        );
    }

    fn recall(at: ScreenId, earlier: bool) -> (String, bool) {
        let session = "a".into();
        on(|state| state.perform(at, Action::Recall { session, earlier }));
        let is_recalled = on(|state| state.chat(state.screens.get(at).unwrap()).is_recalled);
        let text = on(|state| {
            let drafts = state.drafts.get("a");
            drafts.map_or_default(|drafts| drafts.message.value().text.clone())
        });
        (text, is_recalled)
    }

    fn say(texts: &[&str]) {
        on(|state| {
            let timeline = &mut state.lives.get_mut("a").unwrap().exchange.timeline;
            for text in texts {
                timeline.push(Item::user(*text));
            }
        });
    }

    #[test]
    fn what_was_said_before_comes_back_into_an_empty_message() {
        let _app = App::new();
        assert_eq!(recall(AT, true), (String::new(), false), "nothing was said");
        say(&["one", "two"]);
        assert_eq!(recall(AT, false), (String::new(), false));
        assert_eq!(recall(AT, true), ("two".into(), true));
        assert_eq!(goes_on(AT).last(), Some(&true));
        assert_eq!(recall(AT, true), ("one".into(), true));
        assert_eq!(recall(AT, true), ("one".into(), true), "the first");
        assert_eq!(recall(AT, false), ("two".into(), true));
        assert_eq!(recall(AT, false), (String::new(), false));
    }

    #[test]
    fn what_the_user_writes_is_never_replaced_by_what_they_said() {
        let _app = App::new();
        say(&["one", "two"]);
        on(|state| state.write(AT, "a", message("new"), &revision("1", &[""])));
        for earlier in [true, false] {
            assert_eq!(recall(AT, earlier), ("new".into(), false));
        }
        on(|state| state.write(AT, "a", message(""), &revision("2", &["1"])));
        assert_eq!(recall(AT, true), ("two".into(), true));
        let has = drafts(|drafts| drafts.message.revision().to_owned());
        on(|state| state.write(AT, "a", message("two!"), &revision("3", &[&has])));
        for earlier in [true, false] {
            assert_eq!(recall(AT, earlier), ("two!".into(), false));
        }
        // Typed while the message was on its way to the screen.
        on(|state| state.write(AT, "a", message(""), &revision("4", &["3"])));
        recall(AT, true);
        on(|state| state.write(AT, "a", message("x"), &revision("5", &["4"])));
        assert_eq!(text(), "two\n\nx");
    }

    #[test]
    fn nothing_comes_back_beside_what_goes_with_the_message() {
        let app = App::new();
        say(&["one"]);
        let file = image(&app, "own.png");
        on(|state| state.change_drafts("a", |drafts| drafts.attachments.push(file)));
        assert_eq!(recall(AT, true), (String::new(), false));
        on(|state| state.change_drafts("a", |drafts| drafts.attachments.clear()));
        assert_eq!(recall(AT, true), ("one".into(), true));
        on(|state| state.removals.push(Removal::begun("a")));
        assert_eq!(recall(AT, false), ("one".into(), false));
    }

    #[test]
    fn a_message_that_was_brought_back_and_is_gone_from_the_conversation_stays() {
        let _app = App::new();
        say(&["one"]);
        assert_eq!(recall(AT, true), ("one".into(), true));
        on(|state| state.lives.get_mut("a").unwrap().exchange.timeline = Timeline::default());
        for earlier in [true, false] {
            assert_eq!(recall(AT, earlier), ("one".into(), false));
        }
    }

    #[test]
    fn a_message_that_waits_for_files_survives() {
        let app = App::new();
        hold_messages();
        on(|state| {
            reads(state, AT);
            state.write(AT, "a", message("one"), &revision("1", &[""]));
            state.send_written(AT, queues("one"), &revision("2", &["1"]));
        });
        assert_eq!((text(), said_by_user().len()), (String::new(), 0));
        assert!(!on(|state| state.is_at_rest("a")));
        assert_eq!(told(AT).1.last().unwrap(), "2", "the app can forget it");
        app.start_again();
        assert_eq!(text(), "one");
        app.start_again();
        assert_eq!(text(), "one", "once");
    }

    #[test]
    fn a_message_that_a_bot_was_refused_for_goes_back() {
        for screen_closes in [true, false] {
            let app = App::new();
            on(|state| {
                state.write(AT, "a", message("later"), &revision("1", &[""]));
                let waiting = Waiting::new("s".into(), Said::new("@bot do", Vec::new()));
                state.change_drafts("a", |drafts| drafts.wait_with(waiting.clone()));
                let then = Then::Say(When::Now(Vec::new()));
                let asking = Asking {
                    outgoing: Outgoing::new("a", waiting, then),
                    sheet: "sheet".into(),
                };
                state.screens.get_mut(app.other).unwrap().asking = Some(asking);
            });
            if screen_closes {
                close_screen(app.other);
            } else {
                on(|state| state.give_up_asking(app.other, "sheet"));
            }
            assert_eq!(text(), "later\n\n@bot do");
            save();
            app.start_again();
            assert_eq!(text(), "later\n\n@bot do", "once");
        }
    }

    #[test]
    fn a_host_that_is_killed_while_it_says_something_has_it_once() {
        for is_said in [true, false] {
            let app = App::new();
            on(|state| {
                let waiting = Waiting::new("s".into(), Said::new("one", Vec::new()));
                state.change_drafts("a", |drafts| {
                    drafts.wait_with(waiting);
                    drafts.begin_to_say("s", 0);
                });
                state.save_drafts("a");
                if is_said {
                    let live = state.lives.get_mut("a").unwrap();
                    live.exchange.timeline.push(Item::User {
                        text: "one".into(),
                        mentions: Vec::new(),
                        attachments: Vec::new(),
                        quotes: None,
                        point: None,
                    });
                    state.save_items("a");
                }
            });
            app.start_again();
            let expected = if is_said { "" } else { "one" };
            assert_eq!(
                (text(), said_by_user().len()),
                (expected.into(), usize::from(is_said))
            );
        }
    }

    fn begin_redo() -> String {
        on(|state| {
            let timeline = &mut state.lives.get_mut("a").unwrap().exchange.timeline;
            timeline.push(Item::User {
                text: "old".into(),
                mentions: Vec::new(),
                attachments: Vec::new(),
                quotes: None,
                point: None,
            });
            let (origin, moment) = (Origin::Start, None);
            timeline.set_point(0, Point { origin, moment });
            let (session, row) = ("a".into(), 0);
            state.perform(AT, Action::BeginRedo { session, row });
            state.lives["a"].redo.as_ref().unwrap().id.clone()
        })
    }

    #[test]
    fn a_message_to_start_over_with_has_a_field_of_its_own() {
        for is_replaced in [true, false] {
            let app = App::new();
            on(|state| state.write(AT, "a", message("own"), &revision("1", &[""])));
            told(AT);
            let redo = begin_redo();
            assert_eq!(told(AT).0, [("old".into(), None)]);
            let writing = Writing::Again {
                redo,
                text: "new".into(),
                mentions: Vec::new(),
            };
            let last = drafts(|drafts| {
                let again = drafts.again.as_ref().unwrap();
                again.said.revision().to_owned()
            });
            let can_leave = || {
                on(|state| {
                    let screen = state.screens.get(AT).unwrap();
                    state.menus(screen).selected.unwrap().redo
                })
            };
            assert_eq!(can_leave(), Some(RedoKind::Message));
            on(|state| {
                state.write(AT, "a", writing, &revision("2", &[&last]));
                if is_replaced {
                    state.leave_redo("a");
                } else {
                    let session = "a".into();
                    state.perform(AT, Action::CancelRedo { session });
                }
            });
            assert_eq!(can_leave(), None);
            let expected = if is_replaced { "own" } else { "own\n\nnew" };
            assert_eq!(text(), expected);
            save();
            app.start_again();
            assert_eq!(text(), expected);
        }
    }

    #[test]
    fn a_message_to_start_over_with_stays_if_that_cannot_be_done() {
        let app = App::new();
        let redo = begin_redo();
        on(|state| {
            reads(state, AT);
            state.removals.push(Removal::begun("a"));
            let again = state.drafts.get("a").unwrap().again.as_ref().unwrap();
            let sent = revision("1", &[again.said.revision()]);
            let action = Action::Redo {
                session: "a".into(),
                redo: redo.clone(),
                text: "new".into(),
                mentions: Vec::new(),
            };
            state.send_written(AT, action, &sent);
            // The files are read now, and the session stays after all.
            state.removals.clear();
            state.lives.get_mut("a").unwrap().attaching.clear();
            state.go_on_with_redo("a");
            assert!(!state.is_rewinding("a"), "the user did not ask again");
        });
        let again = || drafts(|drafts| drafts.again.as_ref().unwrap().said.value().text.clone());
        assert_eq!(again(), "new");
        assert_eq!(said_by_user(), ["old"]);
        save();
        app.start_again();
        assert_eq!(text(), "new", "also after a restart");
    }

    #[test]
    fn a_message_to_start_over_with_waits_for_an_image_and_stays_without_it() {
        for comes in [true, false] {
            let app = App::new();
            let redo = begin_redo();
            on(|state| {
                let session = || "a".to_owned();
                for (at, id) in [(AT, "1"), (app.other, "2")] {
                    let (session, id) = (session(), id.into());
                    state.perform(at, Action::Bring { session, id });
                }
                let (text, mentions) = ("new".into(), Vec::new());
                let session = session();
                let action = Action::Redo {
                    session,
                    redo,
                    text,
                    mentions,
                };
                let again = state.drafts.get("a").unwrap().again.as_ref().unwrap();
                let sent = revision("1", &[again.said.revision()]);
                state.send_written(AT, action, &sent);
                assert!(!state.is_rewinding("a"));
                if comes {
                    state.attached(AT, "a", "1", Attached::default());
                } else {
                    state.break_off_brings(AT);
                }
                assert_eq!(state.is_rewinding("a"), comes);
                state.attached(app.other, "a", "2", Attached::default());
                assert_eq!(state.is_rewinding("a"), comes);
            });
            let again = drafts(|drafts| drafts.again.as_ref().unwrap().said.value().text.clone());
            assert_eq!(again, "new");
        }
    }

    fn image(app: &App, name: &str) -> Attachment {
        let store = Store::new(app.data.join("data"));
        let folder = store.files_folder("a").unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, "x").unwrap();
        Attachment {
            name: name.into(),
            path,
            is_image: true,
        }
    }

    #[test]
    fn files_are_kept_as_long_as_something_has_them() {
        let app = App::new();
        let (own, left) = (image(&app, "own.png"), image(&app, "left.png"));
        on(|state| {
            state.save_items("a");
            state.change_drafts("a", |drafts| drafts.attachments.push(own.clone()));
            state.save_drafts("a");
        });
        app.start_again();
        assert!(own.path.exists() && !left.path.exists());
        let shown = on(|state| state.chat(state.screens.get(AT).unwrap()).attachments);
        assert_eq!(shown.len(), 1);
        on(|state| state.remove_attachment("a", &own.path));
        assert!(!own.path.exists());
    }

    #[test]
    fn a_queued_message_is_edited_in_the_field() {
        let app = App::new();
        let file = image(&app, "own.png");
        on(|state| {
            state.write(AT, "a", message("one"), &revision("1", &[""]));
            let queue = &mut state.workspace.session_mut("a").unwrap().queue;
            queue.push(Queued {
                id: "q".into(),
                text: "two".into(),
                mentions: Vec::new(),
                attachments: vec![file.clone()],
                quotes: None,
                asks: None,
            });
            let (session, id) = ("a".into(), "q".into());
            state.perform(AT, Action::EditQueued { session, id });
        });
        assert_eq!(text(), "one\n\ntwo");
        assert!(drafts(|drafts| drafts.attachments == [file]));
        assert_eq!(told(AT).0, [("one\n\ntwo".into(), Some("1".into()))]);
    }

    /// For each time that the screen is told of a draft, whether the user goes on after it.
    fn goes_on(at: ScreenId) -> Vec<bool> {
        on(State::refresh);
        let told = on(|state| take(state, at)).into_iter();
        let told = told.filter_map(|what| match what {
            ToScreen::Draft { goes_on, .. } => Some(goes_on),
            _ => None,
        });
        let told = told.collect();
        shown(at, u64::MAX);
        told
    }

    #[test]
    fn the_user_goes_on_after_what_they_put_into_the_field_themselves() {
        let app = App::new();
        let queued = |id: &str| Queued {
            id: id.into(),
            text: id.into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        };
        on(|state| {
            let queue = &mut state.workspace.session_mut("a").unwrap().queue;
            queue.push(queued("q"));
            let (session, id) = ("a".into(), "q".into());
            state.perform(AT, Action::EditQueued { session, id });
        });
        assert_eq!(goes_on(AT), [true]);
        assert_eq!(goes_on(app.other), [false], "it was done elsewhere");
        on(|state| state.write(app.other, "a", message("q r"), &revision("1", &[""])));
        assert_eq!(goes_on(AT), [false], "that was done elsewhere too");
        // What could not be sent.
        give_back(AT, says("lost"), &revision("2", &[""]));
        assert_eq!(goes_on(AT), [true]);
        assert_eq!(goes_on(app.other), [false]);
    }

    #[test]
    fn a_message_to_an_agent_that_is_not_known_waits() {
        let _app = App::new();
        on(|state| {
            let entry = state.workspace.session_mut("a").unwrap();
            entry.agent = AgentId::Unknown("other".into());
            state.send_by_itself(AT, says("one"));
            let queue = &state.workspace.session("a").unwrap().queue;
            assert_eq!(queue.items().len(), 1);
            // Nothing takes it from there.
            let (session, id) = ("a".into(), queue.items()[0].id.clone());
            let denies = Vec::new();
            state.perform(
                AT,
                Action::SendQueued {
                    session,
                    id,
                    denies,
                },
            );
            state.go_on("a");
        });
        assert_eq!(said_by_user(), ["one"]);
    }

    fn begun(line: u32) -> CommentPlace {
        CommentPlace {
            id: None,
            path: "f".into(),
            side: LineSide::New,
            line,
        }
    }

    fn comment(text: &str) -> WrittenComment {
        WrittenComment {
            first: 1,
            last: 2,
            code: None,
            text: text.into(),
            mentions: Vec::new(),
        }
    }

    #[test]
    fn a_comment_is_kept_until_it_is_saved() {
        let app = App::new();
        let written = |text| Writing::Comment {
            place: begun(1),
            comment: Some(comment(text)),
        };
        let other = || Writing::Comment {
            place: begun(2),
            comment: Some(comment("other")),
        };
        on(|state| {
            state.write(AT, "a", written("wh"), &revision("1", &[""]));
            state.write(AT, "a", other(), &revision("o", &[""]));
            state.save_drafts("a");
        });
        app.start_again();
        assert_eq!(told(AT).0, [("wh".into(), None), ("other".into(), None)]);
        let save = |text: &str| Action::SaveComment {
            session: "a".into(),
            place: begun(1),
            first: 1,
            last: 2,
            code: None,
            text: text.into(),
            mentions: Vec::new(),
        };
        on(|state| state.give_written_back(AT, save("why"), &revision("2", &["1"])));
        assert_eq!(told(AT).0, [("why".into(), Some("2".into()))]);
        let last = drafts(|drafts| drafts.remarks[0].remark.revision().to_owned());
        on(|state| state.send_written(AT, save("why?"), &revision("3", &[&last])));
        assert!(drafts(|drafts| drafts.remarks[0].remark.value().is_none()));
        let left = drafts(|drafts| drafts.remarks[1].remark.value().clone());
        assert_eq!(left.unwrap().text, "other", "it is for another line");
        let texts = on(|state| {
            let comments = &state.workspace.session("a").unwrap().comments;
            comments.iter().map(|c| c.text.clone()).collect::<Vec<_>>()
        });
        assert_eq!(texts, ["why?"]);
    }

    #[test]
    fn a_comment_quotes_the_lines_that_it_was_begun_at() {
        let _app = App::new();
        let show = |lines: &str| {
            on(|state| {
                let screen = state.screens.get_mut(AT).unwrap();
                screen.changes.session = Some("a".into());
                screen.panel = Some(SidePanel::Changes);
                // So that nothing is read from the disk.
                screen.changes.reading = Some(("a".into(), ChangesScope::Uncommitted));
                screen.changes.loaded.files = vec![FileDiff {
                    path: "f".into(),
                    old_path: None,
                    change: Change::Added,
                    added: 2,
                    removed: 0,
                    binary: false,
                    cut: false,
                    hunks: vec![Hunk {
                        context: String::new(),
                        lines: (1..)
                            .zip(lines.lines())
                            .map(|(number, text)| DiffLine {
                                kind: LineKind::Added,
                                old: None,
                                new: Some(number),
                                text: text.into(),
                            })
                            .collect(),
                    }],
                }];
            });
        };
        let outdated = || {
            on(|state| {
                let screen = state.screens.get(AT).unwrap();
                state.changes(screen).outdated
            })
        };
        let code = || Some("a⟨U+202E⟩\nb".to_owned());
        let write = |id: &str, after: &str| {
            let writing = Writing::Comment {
                place: begun(1),
                comment: Some(WrittenComment {
                    code: code(),
                    ..comment("why")
                }),
            };
            on(|state| state.write(AT, "a", writing, &revision(id, &[after])));
        };
        let save = |id: &str, after: &str, code: Option<String>| {
            let Action::SaveComment {
                session,
                place,
                first,
                last,
                text,
                mentions,
                ..
            } = saves("why", Vec::new())
            else {
                unreachable!()
            };
            let action = Action::SaveComment {
                session,
                place,
                first,
                last,
                code,
                text,
                mentions,
            };
            on(|state| {
                state.send_written(AT, action, &revision(id, &[after]));
                let comments = &mut state.workspace.session_mut("a").unwrap().comments;
                let comment = comments.pop().unwrap();
                (comment.excerpt, comment.is_outdated)
            })
        };

        show("a\u{202e}\nb");
        write("1", "");
        assert_eq!(outdated(), []);
        assert_eq!(save("2", "1", code()), ("a\u{202e}\nb".into(), false));

        write("3", "2");
        show("a\nother");
        assert_eq!(outdated(), [begun(1)]);
        assert_eq!(save("4", "3", code()), (code().unwrap(), true));
        assert_eq!(outdated(), []);

        write("5", "4");
        on(|state| {
            let screen = state.screens.get_mut(AT).unwrap();
            screen.changes.loaded.files.clear();
        });
        assert_eq!(
            save("6", "5", code()).0,
            code().unwrap(),
            "the file is gone"
        );
        show("a\nother");
        let unknown = save("7", "6", None);
        assert_eq!(unknown, ("a\nother".into(), false), "of an older draft");
    }

    fn saves(text: &str, mentions: Vec<BotMention>) -> Action {
        Action::SaveComment {
            session: "a".into(),
            place: begun(1),
            first: 1,
            last: 2,
            code: None,
            text: text.into(),
            mentions,
        }
    }

    /// The names that the comments of "a" have marks on.
    fn marked_in_comments() -> Vec<String> {
        on(|state| {
            let comments = state.workspace.session("a").unwrap().comments.iter();
            let marks = comments.flat_map(|comment| &comment.mentions);
            marks.map(|mark| mark.helper.name.clone()).collect()
        })
    }

    #[test]
    fn a_bot_that_only_a_comment_names_is_agreed_to_before_the_message_goes() {
        let app = App::new();
        hold_messages();
        let mark = app.bot("r", "Reviewer", 4);
        on(|state| {
            state.send_written(
                AT,
                saves(" \u{1f600} @Reviewer ", vec![mark]),
                &revision("1", &[""]),
            );
        });
        assert_eq!(marked_in_comments(), ["Reviewer"]);
        let send = |id| {
            let last = drafts(|drafts| drafts.message.revision().to_owned());
            on(|state| state.send_written(AT, queues("Fix"), &revision(id, &[&last])));
            assert!(work::go_on());
        };
        for id in ["2", "3"] {
            send(id);
            let sheet = sheet().expect("it asks each time");
            assert_eq!(said_by_user(), [""; 0]);
            on(|state| state.perform(AT, Action::CloseBotSheet { sheet }));
            assert_eq!(text(), "Fix");
            assert_eq!(marked_in_comments(), ["Reviewer"]);
        }
        send("4");
        let sheet = sheet().unwrap();
        on(|state| state.perform(AT, Action::AgreeToBot { sheet }));
        assert!(work::go_on());
        assert_eq!(said_by_user(), ["Fix\n\nf:1-2\n\n\u{1f600} @Reviewer"]);
        assert_eq!(marked_in_comments(), [""; 0]);
        let marks = on(|state| {
            let queue = &state.workspace.session("a").unwrap().queue;
            queue.items()[0].mentions.clone()
        });
        let [mark] = &marks[..] else {
            panic!("{marks:?}")
        };
        assert_eq!((mark.at, &*mark.helper.name), (15, "Reviewer"));
    }

    /// What asks the user to agree to a bot.
    fn sheet() -> Option<String> {
        on(|state| {
            let sheet = state.screens.get(AT).unwrap().bot_sheet.as_ref();
            sheet.map(|sheet| sheet.item().id)
        })
    }

    fn agree() {
        let sheet = sheet().expect("it asks");
        on(|state| state.perform(AT, Action::AgreeToBot { sheet }));
        assert!(work::go_on());
    }

    #[test]
    fn a_bot_in_a_comment_that_comes_while_files_are_read_is_agreed_to_as_well() {
        let app = App::new();
        hold_messages();
        let (first, second) = (app.bot("r", "Reviewer", 0), app.bot("c", "Critic", 0));
        let files_are_here = || {
            on(|state| state.attached(AT, "a", "f", Attached::default()));
        };
        let send = |id, mark: &BotMention| {
            on(|state| {
                reads(state, AT);
                let Action::Queue { session, text, .. } = queues("@Reviewer") else {
                    unreachable!()
                };
                let mentions = vec![mark.clone()];
                let action = Action::Queue {
                    session,
                    text,
                    mentions,
                };
                let last = state.drafts.get("a").unwrap().message.revision().to_owned();
                state.send_written(AT, action, &revision(id, &[&last]));
            });
            assert!(work::go_on());
        };
        on(|state| state.write(AT, "a", message(""), &revision("0", &[""])));
        send("1", &first);
        agree();
        assert_eq!((sheet(), said_by_user().len()), (None, 0), "it waits");
        on(|state| {
            let comment = saves("@Critic", vec![second]);
            state.send_written(AT, comment, &revision("2", &[""]));
        });
        files_are_here();
        assert!(work::go_on());
        let id = sheet().expect("it asks for the other one");
        assert_eq!(said_by_user(), [""; 0]);
        on(|state| state.perform(AT, Action::CloseBotSheet { sheet: id }));
        assert_eq!(text(), "@Reviewer");
        assert_eq!(marked_in_comments(), ["Critic"]);

        send("3", &first);
        agree();
        files_are_here();
        assert_eq!(said_by_user(), ["@Reviewer\n\nf:1-2\n\n@Critic"]);
        assert!(!work::go_on(), "nothing new, so nothing is read again");
    }

    #[test]
    fn a_bot_in_a_comment_that_comes_while_others_are_looked_at_is_agreed_to_as_well() {
        let app = App::new();
        hold_messages();
        let (first, second) = (app.bot("r", "Reviewer", 0), app.bot("c", "Critic", 0));
        on(|state| {
            let comment = saves("@Reviewer", vec![first]);
            state.send_written(AT, comment, &revision("1", &[""]));
            state.send_written(AT, queues("Fix"), &revision("2", &[""]));
        });
        assert!(work::go_on());
        let sheet = sheet().expect("it asks");
        on(|state| {
            state.perform(AT, Action::AgreeToBot { sheet });
            let comment = saves("@Critic", vec![second]);
            state.send_written(AT, comment, &revision("3", &["1"]));
        });
        assert!(work::go_on());
        assert_eq!(said_by_user(), [""; 0]);
        assert!(work::go_on());
        agree();
        assert_eq!(said_by_user().len(), 1);
    }

    #[test]
    fn a_name_in_a_quote_is_no_bot_when_the_message_is_taken_back() {
        takes_back_a_message_with(QuoteKind::Talk, "docs/ @Reviewer /a.rs:3");
        takes_back_a_message_with(QuoteKind::Issue, "Issue #97");
    }

    fn takes_back_a_message_with(kind: QuoteKind, place: &str) {
        let _app = App::new();
        hold_messages();
        let folder = format!("reviewer-{}", new_id());
        let path = profile::bots().join(&folder);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("SOUL.md"), "# Reviewer\n\nReviews.").unwrap();
        on(|state| {
            state.bots.own.push(Found {
                folder,
                bot: Ok(Head {
                    name: "Reviewer".into(),
                    description: String::new(),
                }),
            });
            let remark = Quoted {
                id: "1".into(),
                author: "eve".into(),
                url: None,
                text: "@Reviewer\n\n@Reviewer".into(),
                is_cut: false,
                is_confirmed: false,
            };
            let quote = Quote {
                id: "t".into(),
                place: Some(place.into()),
                remarks: vec![remark],
                is_cut: false,
                left_out: false,
                kind,
            };
            state.workspace.session_mut("a").unwrap().quotes.push(quote);
            state.send_written(AT, queues("@Reviewer, look"), &revision("1", &[""]));
        });
        assert!(work::go_on());
        let queued = || {
            on(|state| {
                let queue = &state.workspace.session("a").unwrap().queue;
                let queued = queue.items()[0].clone();
                let marks: Vec<usize> = queued.mentions.iter().map(|mark| mark.at).collect();
                (queued.id, queued.text, marks)
            })
        };
        let (id, sent, marks) = queued();
        assert_eq!(marks, [0]);
        let quotes = waiting_quotes();
        on(|state| {
            let session = "a".into();
            state.perform(AT, Action::EditQueued { session, id });
        });
        assert_eq!(quotes, Vec::<Quote>::new());
        let (own, back) = (text(), waiting_quotes());
        assert_eq!((&*own, back.len()), ("@Reviewer, look", 1));
        let last = drafts(|drafts| drafts.message.revision().to_owned());
        on(|state| state.send_written(AT, queues(&own), &revision("2", &[&last])));
        assert!(work::go_on());
        let (_, again, marks) = queued();
        assert_eq!((again, marks), (sent.clone(), vec![0]));

        // The user may also take the head away and leave the rest.
        let (_, rest) = sent.rsplit_once("\n\n").unwrap();
        let only_quoted = rest.split_once('\n').unwrap().1;
        on(|state| assert_eq!(state.said("a", only_quoted, Vec::new()).mentions, []));
        let _ = std::fs::remove_dir_all(path);
    }

    fn quote(id: &str, text: &str) -> Quote {
        let remark = Quoted {
            id: format!("{id}1"),
            author: "eve".into(),
            url: None,
            text: text.into(),
            is_cut: false,
            is_confirmed: true,
        };
        Quote {
            id: id.into(),
            place: None,
            remarks: vec![remark],
            is_cut: false,
            left_out: false,
            kind: QuoteKind::Talk,
        }
    }

    fn waits_with(quotes: &[Quote]) {
        on(|state| state.workspace.session_mut("a").unwrap().quotes = quotes.to_vec());
    }

    /// Those that go with the next message.
    fn waiting_quotes() -> Vec<Quote> {
        on(|state| state.workspace.session("a").unwrap().quotes.clone())
    }

    fn cards() -> Vec<String> {
        on(|state| {
            let chat = state.chat(state.screens.get(AT).unwrap());
            chat.quotes.into_iter().map(|quote| quote.id).collect()
        })
    }

    /// As after a host was killed, which also had the workspace only on disk.
    fn start_all_again(app: &App) {
        let store = Store::new(app.data.join("data"));
        on(|state| state.workspace = store.load_workspace().unwrap().unwrap());
        app.start_again();
    }

    fn edit_queued() {
        on(|state| {
            let queue = &state.workspace.session("a").unwrap().queue;
            let (session, id) = ("a".into(), queue.items()[0].id.clone());
            state.perform(AT, Action::EditQueued { session, id });
            state.save_workspace();
        });
    }

    #[test]
    fn a_message_of_the_queue_keeps_its_quotes_and_gives_them_back() {
        let app = App::new();
        hold_messages();
        let old = quote("t", "As it was");
        waits_with(&[old.clone(), quote("u", "Two")]);
        on(|state| state.send_written(AT, queues("Fix"), &revision("1", &[""])));
        on(State::save_workspace);
        let sent = said_by_user();
        assert!(sent[0].starts_with("Fix\n\nQuoted from GitHub."));
        assert!(sent[0].contains(&old.text()));
        assert_eq!(cards(), Vec::<String>::new());

        start_all_again(&app);
        assert_eq!(said_by_user(), sent);
        let new = quote("t", "As it is now");
        waits_with(std::slice::from_ref(&new));
        assert_eq!(said_by_user(), sent, "nothing is read again");
        edit_queued();
        for _ in 0..2 {
            assert_eq!(text(), "Fix");
            let quotes = waiting_quotes();
            assert_eq!(
                quotes,
                [new.clone(), quote("u", "Two")],
                "that of the field stays"
            );
            assert_eq!(cards(), ["t", "u"]);
            assert_eq!(said_by_user(), Vec::<String>::new());
            start_all_again(&app);
        }

        // Unchanged, it is the same message again.
        hold_messages();
        waits_with(&[old, quote("u", "Two")]);
        let last = drafts(|drafts| drafts.message.revision().to_owned());
        on(|state| state.send_written(AT, queues("Fix"), &revision("2", &[&last])));
        assert_eq!(said_by_user(), sent);
    }

    #[test]
    fn a_message_of_an_older_queue_comes_back_whole() {
        let _app = App::new();
        hold_messages();
        waits_with(&[quote("t", "Why?")]);
        on(|state| state.send_written(AT, queues("Fix"), &revision("1", &[""])));
        on(|state| {
            let queue = &mut state.workspace.session_mut("a").unwrap().queue;
            let id = queue.items()[0].id.clone();
            let mut saved = serde_json::to_value(queue.take(&id).unwrap()).unwrap();
            assert!(saved.as_object_mut().unwrap().remove("quotes").is_some());
            queue.push(serde_json::from_value(saved).unwrap());
        });
        let sent = said_by_user();
        edit_queued();
        assert_eq!((text(), cards()), (sent[0].clone(), Vec::new()));
    }

    /// The session has said "old" with the quote "t", and a message waits with one of its own.
    fn begin_redo_with_quotes() -> (String, String) {
        waits_with(&[quote("own", "Mine")]);
        on(|state| state.write(AT, "a", message("own"), &revision("1", &[""])));
        let (said, quotes) = message_with(
            Said::new("old", Vec::new()),
            &[],
            &[quote("t", "One"), quote("u", "Two")],
        );
        let redo = on(|state| {
            let timeline = &mut state.lives.get_mut("a").unwrap().exchange.timeline;
            timeline.push(Item::User {
                text: said.text.clone(),
                mentions: Vec::new(),
                attachments: Vec::new(),
                quotes,
                point: None,
            });
            let (origin, moment) = (Origin::Start, None);
            timeline.set_point(0, Point { origin, moment });
            let (session, row) = ("a".into(), 0);
            state.perform(AT, Action::BeginRedo { session, row });
            state.save_items("a");
            state.save_workspace();
            state.save_drafts("a");
            state.lives["a"].redo.as_ref().unwrap().id.clone()
        });
        (redo, said.text)
    }

    #[test]
    fn what_is_on_record_of_quotes_changes_nothing_that_an_agent_gets() {
        let _app = App::new();
        let (_, sent) = begin_redo_with_quotes();
        on(|state| {
            let with = state.lives["a"].exchange.timeline.items().to_vec();
            let mut without = with.clone();
            for item in &mut without {
                if let Item::User { quotes, .. } = item {
                    assert!(quotes.take().is_some());
                }
            }
            for id in [AgentId::ClaudeCode, AgentId::Codex, AgentId::Antigravity] {
                state.workspace.session_mut("a").unwrap().agent = id.clone();
                for items in [&without, &with] {
                    let live = state.lives.get_mut("a").unwrap();
                    live.exchange.timeline.replace_from(0, items.clone());
                    let messages = state.messages_in("a", 0..items.len());
                    let told: Vec<_> = messages
                        .into_iter()
                        .map(|it| (it.text, it.material))
                        .collect();
                    assert_eq!(told, [(sent.clone(), None)], "{id:?}");
                }
            }
            let past = |items: &[Item]| redshift_core::lost::past(items).unwrap().text;
            assert_eq!(past(&with), past(&without), "in a new conversation");
        });
    }

    #[test]
    fn a_message_shows_its_quotes_apart_as_the_agent_got_them() {
        let _app = App::new();
        let (_, sent) = begin_redo_with_quotes();
        let shown = || {
            on(|state| {
                let chat = state.chat(state.screens.get(AT).unwrap());
                let Some(ChatRow::User { text, quotes, .. }) = chat.rows.into_iter().next() else {
                    panic!("no message");
                };
                let quotes: Vec<String> = quotes.into_iter().map(|quote| quote.text).collect();
                (text, quotes)
            })
        };
        let (text, quotes) = shown();
        assert_eq!((&*text, quotes.len()), ("old", 2));
        assert!(sent.ends_with(&quotes.join("\n\n")));
        let finds = |text: &str| {
            on(|state| {
                let (session, text, near) = ("a".into(), text.into(), 9);
                state.perform(
                    AT,
                    Action::Find {
                        session,
                        text,
                        near,
                    },
                );
                let mut chat = state.chat(state.screens.get(AT).unwrap());
                state.screens.get_mut(AT).unwrap().find_in(&mut chat);
                let at = chat.find.unwrap().at;
                at.map(|at| (at.number, at.nth))
            })
        };
        assert_eq!(finds("old"), Some((1, 0)));
        assert_eq!(finds("Two"), Some((1, 0)), "in a quote");
        assert_eq!(finds("eve"), Some((2, 1)), "the last one");

        // A record that does not fit it: one text, and nothing looks quoted.
        on(|state| {
            let timeline = &mut state.lives.get_mut("a").unwrap().exchange.timeline;
            let mut items = timeline.items().to_vec();
            if let Item::User { text, .. } = &mut items[0] {
                text.push('!');
            }
            timeline.replace_from(0, items);
        });
        assert_eq!(shown(), (format!("{sent}!"), Vec::new()));
    }

    fn remove_card(quote: &str) {
        let (session, quote) = ("a".into(), quote.into());
        on(|state| state.perform(AT, Action::RemoveQuote { session, quote }));
    }

    fn again_text() -> Option<String> {
        drafts(|drafts| Some(drafts.again.as_ref()?.said.value().text.clone()))
    }

    #[test]
    fn leaving_what_to_start_over_with_gives_back_the_message_and_its_quotes() {
        for is_killed in [false, true] {
            let app = App::new();
            let (_, sent) = begin_redo_with_quotes();
            assert_eq!(again_text().unwrap(), "old", "without the quotes");
            assert_eq!(cards(), ["t", "u"]);
            remove_card("t");
            remove_card("own");
            assert_eq!(cards(), ["u"]);
            save();
            if is_killed {
                start_all_again(&app);
            } else {
                let session = "a".into();
                on(|state| state.perform(AT, Action::CancelRedo { session }));
            }
            for _ in 0..2 {
                assert_eq!((again_text(), text()), (None, "own".into()));
                assert_eq!(waiting_quotes(), [quote("own", "Mine")]);
                assert_eq!(cards(), ["own"]);
                assert_eq!(said_by_user(), [&*sent]);
                save();
                start_all_again(&app);
            }
        }
    }

    #[test]
    fn what_the_user_changed_to_start_over_with_is_not_lost() {
        for is_killed in [false, true] {
            let app = App::new();
            let (redo, _) = begin_redo_with_quotes();
            let last = drafts(|drafts| drafts.again.as_ref().unwrap().said.revision().to_owned());
            let writing = Writing::Again {
                redo,
                text: "new".into(),
                mentions: Vec::new(),
            };
            on(|state| state.write(AT, "a", writing, &revision("2", &[&last])));
            remove_card("t");
            save();
            if is_killed {
                start_all_again(&app);
            } else {
                on(|state| state.lose_redo("a"));
            }
            for _ in 0..2 {
                assert_eq!(text(), "own\n\nnew");
                assert_eq!(cards(), ["own", "u"]);
                save();
                start_all_again(&app);
            }
        }
    }

    #[test]
    fn a_session_starts_over_with_the_quotes_that_are_left() {
        for own in ["new", ""] {
            let _app = App::new();
            begin_redo_with_quotes();
            remove_card("t");
            on(|state| {
                let live = state.lives.get_mut("a").unwrap();
                live.preparing = Some(Preparing::idle(1));
                let record = Rewind {
                    stage: Stage::Begun,
                    at: 0,
                    items: live.exchange.timeline.items().to_vec(),
                    talk: state.workspace.session("a").unwrap().talk(),
                    moment: None,
                    files: false,
                    kept: None,
                };
                state.follow("a", record, None, Said::new(own, Vec::new()));
            });
            let (expected, _) = message_with(Said::new(own, Vec::new()), &[], &[quote("u", "Two")]);
            assert_eq!(said_by_user(), [expected.text]);
            on(|state| {
                let items = state.lives["a"].exchange.timeline.items();
                let Some(Item::User { text, quotes, .. }) = items.last() else {
                    panic!("{items:?}");
                };
                let (before, quotes) = split_message(text, quotes.as_deref());
                let quotes: Vec<_> = quotes.into_iter().map(|(quote, _)| quote.clone()).collect();
                assert_eq!((before, quotes), (own, vec![quote("u", "Two")]));
                let heard = &state.lives["a"].waiting.last().unwrap().text;
                assert!(heard.contains(text), "the agent hears the same");
            });
            assert_eq!(cards(), ["own"], "they wait for the next message");
        }
    }

    #[test]
    fn a_bot_whose_name_is_written_in_a_comment_is_meant() {
        let _app = App::new();
        on(|state| {
            state.bots.own.push(Found {
                folder: "r".into(),
                bot: Ok(Head {
                    name: "Reviewer".into(),
                    description: String::new(),
                }),
            });
            let text = "@Reviewer, as in\n\na.rs:3\n> @Reviewer";
            state.send_written(AT, saves(text, Vec::new()), &revision("1", &[""]));
        });
        assert_eq!(marked_in_comments(), ["Reviewer"]);
    }

    fn ask(state: &mut State) {
        let question = Asked {
            text: "Which?".into(),
            header: String::new(),
            choices: Vec::new(),
            multiple: false,
        };
        let inquiry = redshift_agent::Inquiry {
            id: "q".into(),
            questions: vec![question],
        };
        state.happened("a", Event::Asked(inquiry));
    }

    fn answers(own: &str) -> Writing {
        Writing::Answers {
            errand: None,
            inquiry: "q".into(),
            answers: vec![WrittenAnswer {
                choices: vec![0],
                own: own.into(),
                uses_own: true,
            }],
        }
    }

    #[test]
    fn answers_go_to_the_message_when_nobody_can_get_them() {
        for host_ends in [true, false] {
            let app = App::new();
            on(|state| {
                ask(state);
                state.write(AT, "a", answers("this"), &revision("1", &[""]));
                state.save_drafts("a");
            });
            assert_eq!(told(app.other).0, [("this".into(), None)]);
            assert_eq!(text(), "");
            if host_ends {
                app.start_again();
            } else {
                on(|state| {
                    state.lives.get_mut("a").unwrap().exchange.settle();
                    state.refresh();
                });
            }
            assert_eq!(text(), "Which?\nthis");
            // The app had more than the host.
            on(|state| state.write(AT, "a", answers("this one"), &revision("2", &["1"])));
            assert_eq!(text(), "Which?\nthis one");
        }
    }

    #[test]
    fn answers_that_are_given_leave_nothing() {
        let _app = App::new();
        on(|state| {
            ask(state);
            state.write(AT, "a", answers("this"), &revision("1", &[""]));
            let action = Action::AnswerQuestions {
                session: "a".into(),
                errand: None,
                inquiry: "q".into(),
                answers: None,
            };
            state.perform(AT, action);
            state.refresh();
            state.write(AT, "a", answers("late"), &revision("2", &["1"]));
        });
        assert!(!drafts(Drafts::has_any));
    }

    #[test]
    fn what_is_written_for_a_session_that_is_gone_is_not_asked_for_again() {
        let _app = App::new();
        on(|state| state.write(AT, "gone", message("x"), &revision("1", &[""])));
        assert_eq!(told(AT).1, ["1"]);
        assert!(on(|state| state.drafts.get("gone").is_none()));
        on(|state| state.write(AT, "a", message("x"), &revision("2", &[""])));
        on(|state| {
            state.workspace.remove_session("a");
            state.forget("a");
            state.write(AT, "a", message("xy"), &revision("3", &["2"]));
        });
        assert!(on(|state| state.drafts.get("a").is_none()));
    }

    #[test]
    fn a_screen_that_lost_something_gets_the_draft_again() {
        let app = App::new();
        on(|state| {
            state.write(AT, "a", message("one"), &revision("1", &[""]));
            state.write(app.other, "a", message("one two"), &revision("x", &["1"]));
        });
        let expected = [("one two".into(), Some("1".into()))];
        assert_eq!(told(AT).0, expected);
        lost(AT);
        assert_eq!(told(AT).0, expected, "it still wrote what it wrote");
        assert_eq!(told(AT).0, []);
    }
}
