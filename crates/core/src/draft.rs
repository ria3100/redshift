// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user is writing in a session and has not sent. The host keeps it, and each screen has a
//! copy to type into, so a screen may write over something that it has not seen. Then both are put
//! together, and no text is lost.

use std::collections::VecDeque;

use serde::{Deserialize, Deserializer, Serialize};

use crate::errand::{Mention, Said};
use crate::id::new_id;
use crate::pull::ReplyTo;
use crate::queue::Queued;
use crate::quote::Quote;
use crate::timeline::{Attachment, Item};
use crate::workspace::Side;

/// Earlier states of a field that are kept to compare with.
const PAST: usize = 16;
/// Messages and comments that are remembered as taken.
const SENT: usize = 16;
/// Things to write in that ended and are remembered.
const CLOSED: usize = 16;
const PARAGRAPH: &str = "\n\n";

/// What can be written on two screens at once.
pub trait Merge: Clone + PartialEq + Default {
    /// `theirs` with what was done in `mine`; both come from `base`, if that is known.
    #[must_use]
    fn merge(base: Option<&Self>, theirs: &Self, mine: &Self) -> Self;
}

/// Something that the user writes in. Whoever changes it gives it a new `revision`, a random name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field<T> {
    value: T,
    revision: String,
    #[serde(skip)]
    past: VecDeque<(String, T)>,
}

impl<T: Merge> Field<T> {
    pub fn of(value: T) -> Self {
        let mut field = Self::default();
        field.change(value);
        field
    }

    pub fn value(&self) -> &T {
        &self.value
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// The host changes it.
    pub fn change(&mut self, value: T) {
        if value != self.value {
            self.set(new_id(), value);
        }
    }

    /// A screen wrote `value`, and calls that `revision`. It has what was in the revisions `after`,
    /// the last of them at last.
    pub fn write(&mut self, revision: &str, after: &[String], value: T) {
        if self.revision == revision || self.past.iter().any(|(name, _)| name == revision) {
            return;
        }
        if after.contains(&self.revision) {
            return self.set(revision.to_owned(), value);
        }
        let known = |name: &String| self.past.iter().find(|(other, _)| other == name);
        let base = after.iter().rev().find_map(known).map(|(_, value)| value);
        let merged = T::merge(base, &self.value, &value);
        // What the screen writes next comes from this.
        self.remember(revision.to_owned(), value.clone());
        let is_mine = merged == value;
        self.set(
            if is_mine {
                revision.to_owned()
            } else {
                new_id()
            },
            merged,
        );
    }

    fn set(&mut self, revision: String, value: T) {
        let before = std::mem::replace(&mut self.value, value);
        let name = std::mem::replace(&mut self.revision, revision);
        self.remember(name, before);
    }

    fn remember(&mut self, revision: String, value: T) {
        self.past.push_back((revision, value));
        if self.past.len() > PAST {
            self.past.pop_front();
        }
    }
}

/// What one side did to a text: `start..end` of it became `start..new_end` of the new one, all in
/// UTF-16 units.
#[derive(Clone, Copy)]
struct Splice {
    start: usize,
    end: usize,
    new_end: usize,
}

impl Splice {
    fn between(old: &[u16], new: &[u16]) -> Self {
        let same = |(a, b): &(&u16, &u16)| a == b;
        let mut start = old.iter().zip(new).take_while(same).count();
        // A character of two units stays whole.
        if start > 0 && is_first_half(old[start - 1]) {
            start -= 1;
        }
        let ends = old[start..].iter().rev().zip(new[start..].iter().rev());
        let mut same_end = ends.take_while(same).count();
        if same_end > 0 && is_second_half(old[old.len() - same_end]) {
            same_end -= 1;
        }
        Self {
            start,
            end: old.len() - same_end,
            new_end: new.len() - same_end,
        }
    }

    fn only_adds(self) -> bool {
        self.start == self.end
    }

    /// Where a position outside of `start..end` is afterwards.
    fn moved(self, at: usize) -> Option<usize> {
        if at >= self.end {
            Some(at - self.end + self.new_end)
        } else {
            (at < self.start).then_some(at)
        }
    }

    /// The same change in a text that `first`, which is before it, was done to.
    fn after(self, first: Self) -> Self {
        let moved = |at: usize| at - first.end + first.new_end;
        Self {
            start: moved(self.start),
            end: moved(self.end),
            new_end: moved(self.new_end),
        }
    }
}

fn is_first_half(unit: u16) -> bool {
    (0xD800..0xDC00).contains(&unit)
}

fn is_second_half(unit: u16) -> bool {
    (0xDC00..0xE000).contains(&unit)
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Both changes to `base`, unless they are about the same place.
fn both(base: &Said, theirs: &Said, mine: &Said) -> Option<Said> {
    let (old, a, b) = (units(&base.text), units(&theirs.text), units(&mine.text));
    let (of_a, of_b) = (Splice::between(&old, &a), Splice::between(&old, &b));
    let begins =
        |text: &[u16], of: Splice| text[of.start..of.new_end].starts_with(&units(PARAGRAPH));
    let is_same_place = of_a.start == of_b.start && of_a.only_adds() && of_b.only_adds();
    let is_mine_first = if is_same_place {
        // A paragraph that was added goes after what was typed before it.
        match (begins(&a, of_a), begins(&b, of_b)) {
            (true, _) => true,
            (false, true) => false,
            (false, false) => return None,
        }
    } else if of_b.end <= of_a.start {
        true
    } else if of_a.end <= of_b.start {
        false
    } else {
        return None;
    };
    let ((first, x, of_x), (second, y, of_y)) = if is_mine_first {
        ((mine, &b, of_b), (theirs, &a, of_a))
    } else {
        ((theirs, &a, of_a), (mine, &b, of_b))
    };
    let text = [
        &x[..of_x.new_end],
        &old[of_x.end..of_y.start],
        &y[of_y.start..],
    ]
    .concat();
    let marks = |said: &Said, other: Splice| {
        let mentions = said.mentions.iter();
        let moved = mentions.filter_map(move |mention| {
            let at = other.moved(mention.at)?;
            Some(Mention {
                at,
                helper: mention.helper.clone(),
            })
        });
        moved.collect::<Vec<_>>()
    };
    let mut mentions = marks(first, of_y.after(of_x));
    mentions.extend(marks(second, of_x));
    Some(Said::marked(String::from_utf16(&text).ok()?, mentions))
}

impl Merge for Said {
    fn merge(base: Option<&Self>, theirs: &Self, mine: &Self) -> Self {
        if theirs == mine || base == Some(mine) {
            return theirs.clone();
        }
        if base == Some(theirs) {
            return mine.clone();
        }
        if let Some(said) = base.and_then(|base| both(base, theirs, mine)) {
            return said;
        }
        if theirs.text.contains(&mine.text) {
            theirs.clone()
        } else if mine.text.contains(&theirs.text) {
            mine.clone()
        } else {
            theirs.followed_by(mine)
        }
    }
}

fn merge_text(base: Option<&str>, theirs: &str, mine: &str) -> String {
    let said = |text: &str| Said {
        text: text.to_owned(),
        mentions: Vec::new(),
    };
    Said::merge(base.map(said).as_ref(), &said(theirs), &said(mine)).text
}

impl Merge for String {
    fn merge(base: Option<&Self>, theirs: &Self, mine: &Self) -> Self {
        merge_text(base.map(|base| &**base), theirs, mine)
    }
}

/// What the user is going to say on GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// The address of the pull request.
    pub pull: String,
    pub to: ReplyTo,
    pub text: Field<String>,
}

/// Where a comment on a file is begun.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemarkPlace {
    /// The comment that it changes.
    pub id: Option<String>,
    pub path: String,
    pub side: Side,
    /// It stays when other lines are taken in.
    pub line: u32,
}

/// What the user is going to say about a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remarking {
    pub place: RemarkPlace,
    pub remark: Field<Option<Remark>>,
}

/// A comment on lines of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remark {
    pub first: u32,
    pub last: u32,
    pub text: String,
    /// In `text`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<Mention>,
}

impl Remark {
    fn said(&self) -> Said {
        Said {
            text: self.text.clone(),
            mentions: self.mentions.clone(),
        }
    }

    fn saying(self, Said { text, mentions }: Said) -> Self {
        Self {
            text,
            mentions,
            ..self
        }
    }
}

/// Reads the comments also from where there could be only one, which named its place itself.
fn remarks<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Remarking>, D::Error> {
    #[derive(Deserialize)]
    struct Only {
        value: Option<Placed>,
    }
    #[derive(Deserialize)]
    struct Placed {
        id: Option<String>,
        path: String,
        side: Side,
        #[serde(flatten)]
        remark: Remark,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        All(Vec<Remarking>),
        Only(Only),
    }
    Ok(match Saved::deserialize(from)? {
        Saved::All(all) => all,
        Saved::Only(Only { value }) => value
            .into_iter()
            .map(|placed| {
                let Placed {
                    id,
                    path,
                    side,
                    remark,
                } = placed;
                let line = if id.is_some() {
                    remark.last
                } else {
                    remark.first
                };
                Remarking {
                    place: RemarkPlace {
                        id,
                        path,
                        side,
                        line,
                    },
                    remark: Field::of(Some(remark)),
                }
            })
            .collect(),
    })
}

impl Merge for Option<Remark> {
    fn merge(base: Option<&Self>, theirs: &Self, mine: &Self) -> Self {
        if base == Some(mine) {
            return theirs.clone();
        }
        if base == Some(theirs) {
            return mine.clone();
        }
        let (Some(other), Some(own)) = (theirs, mine) else {
            // One ended it while the other went on.
            return theirs.clone().or_else(|| mine.clone());
        };
        let base = base.and_then(Option::as_ref).map(Remark::said);
        let said = Said::merge(base.as_ref(), &other.said(), &own.said());
        Some(own.clone().saying(said))
    }
}

/// What is filled in for one question.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filled {
    /// Positions of the choices taken.
    pub choices: Vec<u32>,
    pub own: String,
    /// `own` is part of the answer.
    pub uses_own: bool,
}

impl Merge for Vec<Filled> {
    fn merge(base: Option<&Self>, theirs: &Self, mine: &Self) -> Self {
        let none = Filled::default();
        let one = |index: usize| {
            let base = base.map(|base| base.get(index).unwrap_or(&none));
            let other = theirs.get(index).unwrap_or(&none);
            let own = mine.get(index).unwrap_or(&none);
            if base == Some(own) || (base.is_none() && *own == none) {
                return other.clone();
            }
            Filled {
                own: merge_text(base.map(|base| &*base.own), &other.own, &own.own),
                ..own.clone()
            }
        };
        (0..theirs.len().max(mine.len())).map(one).collect()
    }
}

/// What the session starts over with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Again {
    /// Which time of starting over it is for.
    pub redo: String,
    /// As the message was.
    before: String,
    pub said: Field<Said>,
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quotes: Vec<Quote>,
    /// The IDs of those that the message had.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    quoted: Vec<String>,
}

impl Again {
    pub fn new(redo: String, said: Said, attachments: Vec<Attachment>, quotes: Vec<Quote>) -> Self {
        Self {
            redo,
            before: said.text.clone(),
            said: Field::of(said),
            attachments,
            quoted: quotes.iter().map(|quote| quote.id.clone()).collect(),
            quotes,
        }
    }

    /// The user wrote or quoted something that the message did not have.
    fn is_changed(&self) -> bool {
        let is_new = |quote: &Quote| !self.quoted.contains(&quote.id);
        self.said.value().text != self.before || self.quotes.iter().any(is_new)
    }
}

/// What went with a message that the session does not start over with.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// Nothing has them any more.
    pub files: Vec<Attachment>,
    /// They go with the next message, as the text and the files of that one do.
    pub quotes: Vec<Quote>,
}

/// Which questions something is an answer to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inquiry {
    pub errand: Option<String>,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answers {
    pub to: Inquiry,
    /// The text of each.
    pub questions: Vec<String>,
    pub filled: Field<Vec<Filled>>,
}

/// A message that the user sent and that is neither in the conversation nor in the queue yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub id: String,
    pub said: Said,
    /// Of the message, once it goes into the conversation or the queue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<Attachment>,
    /// How long the conversation was then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    goes_after: Option<usize>,
}

impl Waiting {
    pub fn new(id: String, said: Said) -> Self {
        Self {
            id,
            said,
            attachments: Vec::new(),
            goes_after: None,
        }
    }

    /// Whether it arrived there before the app could note that.
    fn is_in(&self, items: &[Item], queue: &[Queued]) -> bool {
        let Some(from) = self.goes_after else {
            return false;
        };
        let is_it = |item: &Item| match item {
            Item::User { text, .. } => text.starts_with(&self.said.text),
            _ => false,
        };
        queue.iter().any(|queued| queued.id == self.id) || items.iter().skip(from).any(is_it)
    }
}

/// What something was written for that is not there any more.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Gone {
    Redo(String),
    Inquiry(Inquiry),
}

/// Text for something that is gone, which went to the message. A screen may still have more of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Moved {
    of: Gone,
    questions: Vec<String>,
    /// The message without it.
    before: Said,
    said: Said,
}

/// What was to go with the message and did not come.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    pub id: String,
    pub name: String,
    pub why: Lack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Lack {
    /// It could not be read, or the connection broke off.
    Lost,
    TooLarge,
}

/// All that is being written in a session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drafts {
    pub message: Field<Said>,
    /// Go with the message.
    pub attachments: Vec<Attachment>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<Missing>,
    pub again: Option<Again>,
    #[serde(alias = "remark", deserialize_with = "remarks")]
    pub remarks: Vec<Remarking>,
    pub answers: Vec<Answers>,
    pub replies: Vec<Reply>,
    waiting: Vec<Waiting>,
    /// The IDs of what was sent last.
    sent: VecDeque<String>,
    #[serde(skip)]
    moved: Vec<Moved>,
    /// What ended while the host runs. Nothing is written in these any more.
    #[serde(skip)]
    closed: VecDeque<Gone>,
}

/// The user's own words among the answers, each after its question.
fn words(questions: &[String], filled: &[Filled]) -> Said {
    let own = filled.iter().enumerate().filter_map(|(index, filled)| {
        let own = filled.own.trim();
        if own.is_empty() {
            return None;
        }
        Some(match questions.get(index) {
            Some(question) => format!("{question}\n{own}"),
            None => own.to_owned(),
        })
    });
    Said {
        text: own.collect::<Vec<_>>().join(PARAGRAPH),
        mentions: Vec::new(),
    }
}

impl Drafts {
    /// As a host finds them that was started: what a message, questions or files are for that the
    /// last one waited with are gone, and their text goes to the message.
    /// `items` and `queue` tell whether what it was about to say was said. Also returns the quotes
    /// that go with that message.
    #[must_use]
    pub fn restored(mut self, items: &[Item], queue: &[Queued]) -> (Self, Vec<Quote>) {
        let Left { quotes, .. } = self.lose_again();
        for waiting in std::mem::take(&mut self.waiting) {
            if !waiting.is_in(items, queue) {
                self.add(&waiting.said);
                self.attachments.extend(waiting.attachments);
            }
        }
        for answers in std::mem::take(&mut self.answers) {
            self.let_go(answers);
        }
        self.replies.retain(|reply| !reply.text.value().is_empty());
        self.remarks.retain(|other| other.remark.value().is_some());
        (self, quotes)
    }

    /// Whether there is nothing to save.
    pub fn is_empty(&self) -> bool {
        !self.has_any() && self.sent.is_empty() && self.missing.is_empty()
    }

    /// Whether something would be lost with the session.
    pub fn has_any(&self) -> bool {
        self.has_message()
            || !self.attachments.is_empty()
            || self.again.is_some()
            || !self.waiting.is_empty()
            || !self.answers.is_empty()
            || (self.replies.iter()).any(|reply| !reply.text.value().trim().is_empty())
            || (self
                .remarks
                .iter()
                .filter_map(|other| other.remark.value().as_ref()))
            .any(|remark| !remark.text.trim().is_empty())
    }

    /// The user has begun a message, also to start over with.
    pub fn has_message(&self) -> bool {
        let is_text = |said: &Field<Said>| !said.value().text.trim().is_empty();
        is_text(&self.message)
            || self
                .again
                .as_ref()
                .is_some_and(|again| is_text(&again.said))
    }

    /// All files that go with something.
    pub fn files(&self) -> impl Iterator<Item = &Attachment> {
        let again = self.again.iter().flat_map(|again| &again.attachments);
        let waiting = self.waiting.iter().flat_map(|waiting| &waiting.attachments);
        self.attachments.iter().chain(again).chain(waiting)
    }

    /// Those that go with what the user is writing now.
    pub fn attachments(&self) -> &Vec<Attachment> {
        (self.again.as_ref()).map_or(&self.attachments, |again| &again.attachments)
    }

    pub fn attachments_mut(&mut self) -> &mut Vec<Attachment> {
        match &mut self.again {
            Some(again) => &mut again.attachments,
            None => &mut self.attachments,
        }
    }

    /// Puts text after what the user is writing now.
    pub fn add(&mut self, said: &Said) {
        let field = match &mut self.again {
            Some(again) => &mut again.said,
            None => &mut self.message,
        };
        let value = field.value().followed_by(said);
        field.change(value);
    }

    /// What is written at a place of a file.
    fn remark_at(&mut self, place: RemarkPlace) -> &mut Field<Option<Remark>> {
        let index = self.remarks.iter().position(|other| other.place == place);
        let index = index.unwrap_or_else(|| {
            self.remarks.push(Remarking {
                place,
                remark: Field::default(),
            });
            self.remarks.len() - 1
        });
        &mut self.remarks[index].remark
    }

    /// A screen wrote a comment, or ended it.
    pub fn write_remark(
        &mut self,
        place: RemarkPlace,
        (revision, after): (&str, &[String]),
        remark: Option<Remark>,
    ) {
        self.remark_at(place).write(revision, after, remark);
    }

    /// Puts text into the comment that is written at a place, or begins one with it.
    pub fn add_remark(&mut self, place: RemarkPlace, remark: Remark) {
        let field = self.remark_at(place);
        let value = match field.value() {
            Some(other) => {
                let said = Said::merge(None, &other.said(), &remark.said());
                other.clone().saying(said)
            }
            None => remark,
        };
        field.change(Some(value));
    }

    /// A screen wrote what is to be said at a place of a pull request.
    pub fn write_reply(
        &mut self,
        (pull, to): (String, ReplyTo),
        (revision, after): (&str, &[String]),
        text: String,
    ) {
        let mut all = self.replies.iter();
        let index = all.position(|reply| reply.pull == pull && reply.to == to);
        let index = index.unwrap_or_else(|| {
            self.replies.push(Reply {
                pull,
                to,
                text: Field::default(),
            });
            self.replies.len() - 1
        });
        self.replies[index].text.write(revision, after, text);
    }

    /// GitHub has `text`, so it goes. What the user wrote after it stays.
    pub fn end_reply(&mut self, pull: &str, to: &ReplyTo, text: &str) {
        let mut all = self.replies.iter_mut();
        if let Some(reply) = all.find(|reply| reply.pull == pull && reply.to == *to) {
            let left = merge_text(Some(text), reply.text.value(), "");
            reply.text.change(left.trim_start().to_owned());
        }
    }

    /// A screen wrote in the message to start over with.
    pub fn write_again(&mut self, redo: &str, revision: &str, after: &[String], said: Said) {
        match &mut self.again {
            Some(again) if again.redo == redo => again.said.write(revision, after, said),
            _ => self.write_gone(Gone::Redo(redo.to_owned()), said),
        }
    }

    /// A screen filled in answers. `questions` are those that are asked, if they still are.
    pub fn write_answers(
        &mut self,
        to: Inquiry,
        questions: Option<Vec<String>>,
        (revision, after): (&str, &[String]),
        filled: Vec<Filled>,
    ) {
        let Some(questions) = questions else {
            let known = self.moved.iter();
            let mut known = known.filter(|moved| moved.of == Gone::Inquiry(to.clone()));
            let questions = known.next().map(|moved| moved.questions.clone());
            let said = words(&questions.unwrap_or_default(), &filled);
            return self.write_gone(Gone::Inquiry(to), said);
        };
        let index = self.answers.iter().position(|answers| answers.to == to);
        let index = index.unwrap_or_else(|| {
            self.answers.push(Answers {
                to,
                questions,
                filled: Field::default(),
            });
            self.answers.len() - 1
        });
        self.answers[index].filled.write(revision, after, filled);
    }

    /// The questions were answered or passed over.
    pub fn end_answers(&mut self, to: &Inquiry) {
        self.answers.retain(|answers| answers.to != *to);
        self.close(Gone::Inquiry(to.clone()));
    }

    /// The questions went away although nobody answered them, as with the agent. The user's words go
    /// to the message.
    pub fn lose_answers(&mut self, to: &Inquiry) {
        if let Some(index) = self.answers.iter().position(|answers| answers.to == *to) {
            let answers = self.answers.remove(index);
            self.let_go(answers);
        }
    }

    fn let_go(&mut self, answers: Answers) {
        let said = words(&answers.questions, answers.filled.value());
        let is_known = |moved: &Moved| moved.of == Gone::Inquiry(answers.to.clone());
        if !self.moved.iter().any(is_known) {
            self.moved.push(Moved {
                of: Gone::Inquiry(answers.to.clone()),
                questions: answers.questions,
                before: self.message.value().clone(),
                said: Said::default(),
            });
        }
        self.write_gone(Gone::Inquiry(answers.to), said);
    }

    /// Ends what was written to start over, and returns it.
    pub fn end_again(&mut self) -> Option<Again> {
        let again = self.again.take()?;
        self.close(Gone::Redo(again.redo.clone()));
        Some(again)
    }

    /// The session started over with `said`. Returns the files and the quotes that went with that.
    /// What another screen wrote since goes to the message.
    pub fn end_again_with(&mut self, said: &Said) -> (Vec<Attachment>, Vec<Quote>) {
        let Some(again) = self.end_again() else {
            return Default::default();
        };
        let last = again.said.value();
        if last.text.trim() != said.text.trim() {
            self.message.change(self.message.value().followed_by(last));
        }
        (again.attachments, again.quotes)
    }

    /// Nobody can start over with it any more. What the user changed goes to the message.
    pub fn lose_again(&mut self) -> Left {
        let Some(again) = self.again.take() else {
            return Left::default();
        };
        if !again.is_changed() {
            return Left {
                files: again.attachments,
                quotes: Vec::new(),
            };
        }
        self.attachments.extend(again.attachments);
        let said = again.said.value().clone();
        self.write_gone(Gone::Redo(again.redo), said);
        Left {
            files: Vec::new(),
            quotes: again.quotes,
        }
    }

    fn close(&mut self, gone: Gone) {
        self.closed.push_back(gone);
        if self.closed.len() > CLOSED {
            self.closed.pop_front();
        }
    }

    /// Text for something that a host before this one knew: it takes the place of what is in the
    /// message of that.
    fn write_gone(&mut self, of: Gone, said: Said) {
        if self.closed.contains(&of) {
            return;
        }
        let index = self.moved.iter().position(|moved| moved.of == of);
        let index = index.unwrap_or_else(|| {
            self.moved.push(Moved {
                of,
                questions: Vec::new(),
                before: self.message.value().clone(),
                said: Said::default(),
            });
            self.moved.len() - 1
        });
        let moved = &mut self.moved[index];
        let base = moved.before.followed_by(&moved.said);
        let mine = moved.before.followed_by(&said);
        moved.said = said;
        let merged = Said::merge(Some(&base), self.message.value(), &mine);
        self.message.change(merged);
    }

    /// Whether what was sent with this ID arrived already.
    pub fn has_taken(&self, id: &str) -> bool {
        self.sent.iter().any(|sent| sent == id)
    }

    /// What was sent with the ID `id` arrived.
    pub fn took(&mut self, id: &str) {
        self.sent.push_back(id.to_owned());
        if self.sent.len() > SENT {
            self.sent.pop_front();
        }
    }

    pub fn wait_with(&mut self, waiting: Waiting) {
        self.waiting.push(waiting);
    }

    /// Whether a message was sent that is not said yet.
    pub fn awaits_saying(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Whether it is known only from [`Drafts::restored`] whether a message was said.
    pub fn is_saying(&self) -> bool {
        self.waiting
            .iter()
            .any(|waiting| waiting.goes_after.is_some())
    }

    /// The message goes into the conversation, which has `length` items, or into the queue. Returns
    /// the files that go with it.
    pub fn begin_to_say(&mut self, id: &str, length: usize) -> Vec<Attachment> {
        let attachments = std::mem::take(&mut self.attachments);
        self.missing.clear();
        if let Some(waiting) = self.waiting.iter_mut().find(|waiting| waiting.id == id) {
            waiting.goes_after = Some(length);
            waiting.attachments.clone_from(&attachments);
        }
        attachments
    }

    /// It is there now, and that is saved.
    pub fn end_wait(&mut self, id: &str) {
        self.waiting.retain(|waiting| waiting.id != id);
    }

    /// Puts what was sent as a message back, unless the message has it.
    pub fn give_back(&mut self, sent: &Waiting) {
        self.end_wait(&sent.id);
        let value = Said::merge(None, self.message.value(), &sent.said);
        self.message.change(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errand::Helper;
    use crate::schedule::BotRef;
    use crate::workspace::Look;

    fn said(text: &str) -> Said {
        Said {
            text: text.into(),
            mentions: Vec::new(),
        }
    }

    /// With a mark wherever `@bot` stands.
    fn marked(text: &str) -> Said {
        let helper = Helper {
            bot: BotRef::Own("b".into()),
            name: "bot".into(),
            look: Look::default(),
        };
        let mentions = text.match_indices("@bot").map(|(at, _)| Mention {
            at: text[..at].encode_utf16().count(),
            helper: helper.clone(),
        });
        Said {
            text: text.into(),
            mentions: mentions.collect(),
        }
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[track_caller]
    fn merges(base: &str, theirs: &str, mine: &str, expected: &str) {
        let (base, theirs, mine) = (marked(base), marked(theirs), marked(mine));
        let merged = Said::merge(Some(&base), &theirs, &mine);
        assert_eq!(merged, marked(expected));
    }

    #[test]
    fn changes_at_different_places_are_both_kept() {
        merges(
            "one two",
            "one two three",
            "zero one two",
            "zero one two three",
        );
        merges(
            "one two",
            "zero one two",
            "one two three",
            "zero one two three",
        );
        merges("one two three", "one three", "one two three!", "one three!");
        merges("one", "one", "one two", "one two");
        merges("one", "one two", "one", "one two");
        // What was sent goes, and what came to it meanwhile stays.
        merges("one", "one two", "", " two");
        merges("ab", "a1b", "ab2", "a1b2");
    }

    #[test]
    fn a_paragraph_that_is_added_goes_after_what_is_typed() {
        merges("wor", "wor\n\noutput", "world", "world\n\noutput");
        merges("wor", "world", "wor\n\noutput", "world\n\noutput");
        merges("", "\n\noutput", "world", "world\n\noutput");
    }

    #[test]
    fn nothing_is_lost_where_both_changed_the_same() {
        merges("one", "one two", "one three", "one two\n\none three");
        merges("one two", "one 2", "one zwei", "one 2\n\none zwei");
        merges("one", "one tw", "one two", "one two");
        merges("one", "one two", "one tw", "one two");
        let merged = Said::merge(None, &said("one"), &said("two"));
        assert_eq!(merged.text, "one\n\ntwo");
        assert_eq!(Said::merge(None, &said("on"), &said("one")).text, "one");
        assert_eq!(Said::merge(None, &said(""), &said("one")).text, "one");
    }

    #[test]
    fn marks_move_with_their_names() {
        merges(
            "ask @bot",
            "ask @bot now",
            "please ask @bot",
            "please ask @bot now",
        );
        merges(
            "ask @bot",
            "日本 ask @bot",
            "ask @bot 語",
            "日本 ask @bot 語",
        );
        merges("a b", "a @bot b", "a b @bot", "a @bot b @bot");
        merges("a b", "a b @bot", "a @bot b", "a @bot b @bot");
        merges("a", "a @bot", "a 😀", "a @bot\n\na 😀");
        merges("ask @bot", "ask", "ask @bot!", "ask!");
    }

    #[test]
    fn characters_stay_whole() {
        // The halves of these have something in common.
        merges("😀", "😁", "😀!", "😁!");
        merges("x😀", "x😁", "y😀", "y😁");
        merges("日本", "日本語", "新日本", "新日本語");
        merges("😀", "😁", "😂", "😁\n\n😂");
    }

    #[test]
    fn a_screen_writes_over_what_it_has_seen() {
        let mut field = Field::default();
        field.write("1", &names(&[""]), said("a"));
        field.write("2", &names(&["", "1"]), said("ab"));
        assert_eq!((field.value(), field.revision()), (&said("ab"), "2"));
        // The answer to the last one is still on its way.
        field.write("3", &names(&["1", "2"]), said("b"));
        assert_eq!((field.value(), field.revision()), (&said("b"), "3"));
        // Sent once more.
        field.write("2", &names(&["", "1"]), said("ab"));
        assert_eq!((field.value(), field.revision()), (&said("b"), "3"));
    }

    #[test]
    fn two_screens_do_not_write_over_each_other() {
        let mut field = Field::of(said("one two"));
        let first = field.revision().to_owned();
        field.write("a1", std::slice::from_ref(&first), said("zero one two"));
        field.write("b1", std::slice::from_ref(&first), said("one two three"));
        assert_eq!(field.value().text, "zero one two three");
        assert!(!["a1", "b1"].contains(&field.revision()), "neither has it");
        // Both go on before they see that.
        field.write("b2", &names(&[&first, "b1"]), said("one two three."));
        field.write("a2", &names(&[&first, "a1"]), said("Zero one two"));
        assert_eq!(field.value().text, "Zero one two three.");
        let last = field.revision().to_owned();
        field.write("b3", &[last], said("done"));
        assert_eq!((&*field.value().text, field.revision()), ("done", "b3"));
    }

    #[test]
    fn a_screen_goes_on_with_a_host_that_was_started_again() {
        let mut field = Field::default();
        field.write("1", &names(&[""]), said("a"));
        let json = serde_json::to_string(&field).unwrap();
        let mut field: Field<Said> = serde_json::from_str(&json).unwrap();
        field.write("3", &names(&["1", "2"]), said("abc"));
        assert_eq!((&*field.value().text, field.revision()), ("abc", "3"));
    }

    fn at(id: Option<&str>, line: u32) -> RemarkPlace {
        RemarkPlace {
            id: id.map(str::to_owned),
            path: "f".into(),
            side: Side::New,
            line,
        }
    }

    fn remark(text: &str) -> Remark {
        Remark {
            first: 1,
            last: 2,
            text: text.into(),
            mentions: Vec::new(),
        }
    }

    #[test]
    fn a_comment_that_one_ends_stays_where_the_other_went_on() {
        let merge = |base: &Option<Remark>, theirs, mine| Merge::merge(Some(base), &theirs, &mine);
        let remark = |text| Some(remark(text));
        let base = remark("a");
        assert_eq!(merge(&base, None, remark("a")), None);
        assert_eq!(merge(&base, None, remark("ab")), remark("ab"));
        assert_eq!(merge(&base, remark("ab"), None), remark("ab"));
        assert_eq!(merge(&base, remark("ab"), remark("ca")), remark("cab"));
    }

    #[test]
    fn marks_in_a_comment_stay_with_their_names() {
        let marked = |text: &str| {
            let said = marked(text);
            remark("").saying(said)
        };
        let base = Some(marked("a @bot"));
        let merged = Merge::merge(
            Some(&base),
            &Some(marked("\u{1f600} a @bot")),
            &Some(marked("a @bot と @bot")),
        );
        assert_eq!(merged, Some(marked("\u{1f600} a @bot と @bot")));
        let mut drafts = Drafts::default();
        drafts.add_remark(at(None, 1), marked("\u{1f600} @bot"));
        drafts.add_remark(at(None, 1), marked("日本 @bot"));
        let joined = marked("\u{1f600} @bot\n\n日本 @bot");
        assert_eq!(drafts.remarks[0].remark.value(), &Some(joined));
    }

    #[test]
    fn a_comment_written_before_it_could_have_marks_is_read() {
        let mut drafts = Drafts::default();
        drafts.add_remark(at(None, 1), remark("@bot"));
        let saved = serde_json::to_value(&drafts).unwrap();
        // As it was saved then.
        assert!(
            !saved["remarks"].to_string().contains("mentions"),
            "{saved}"
        );
        let read: Drafts = serde_json::from_value(saved).unwrap();
        assert_eq!(read.remarks[0].remark.value(), &Some(remark("@bot")));
    }

    #[test]
    fn a_comment_written_when_there_could_be_only_one_is_read() {
        let read = |id: Option<&str>| {
            let saved = serde_json::json!({
                "message": {"value": {"text": "Fix", "mentions": []}, "revision": "1"},
                "remark": {
                    "value": {"id": id, "path": "f", "side": "new", "first": 1, "last": 2, "text": "why"},
                    "revision": "2",
                },
            });
            serde_json::from_value::<Drafts>(saved).unwrap()
        };
        for (id, line) in [(None, 1), (Some("c"), 2)] {
            let drafts = read(id).restored(&[], &[]).0;
            assert_eq!(drafts.message.value().text, "Fix");
            let [only] = &drafts.remarks[..] else {
                panic!("{:?}", drafts.remarks)
            };
            assert_eq!(only.place, at(id, line));
            assert_eq!(only.remark.value(), &Some(remark("why")));
            let saved = serde_json::to_string(&drafts).unwrap();
            let again: Drafts = serde_json::from_str(&saved).unwrap();
            assert_eq!(serde_json::to_string(&again).unwrap(), saved);
        }
        let none = r#"{"remark": {"value": null, "revision": "3"}}"#;
        assert_eq!(serde_json::from_str::<Drafts>(none).unwrap().remarks, []);
    }

    #[test]
    fn each_line_and_each_comment_has_a_text_of_its_own() {
        let mut drafts = Drafts::default();
        let places = || [at(None, 1), at(None, 2), at(Some("c"), 2)];
        for (place, text) in places().into_iter().zip(["a", "b", "c"]) {
            drafts.write_remark(place, (text, &[String::new()]), Some(remark(text)));
        }
        assert!(drafts.has_any() && !drafts.has_message());
        // The lines that it is about changed, but not where it was begun.
        let longer = Remark {
            last: 5,
            ..remark("ab")
        };
        drafts.write_remark(at(None, 1), ("d", &names(&["a"])), Some(longer.clone()));
        drafts.write_remark(at(None, 2), ("e", &names(&["b"])), None);
        let values = drafts.remarks.iter().map(|other| other.remark.value());
        let values: Vec<_> = values.cloned().collect();
        assert_eq!(values, [Some(longer), None, Some(remark("c"))]);
        let left = drafts.restored(&[], &[]).0.remarks;
        let left: Vec<_> = left.into_iter().map(|other| other.place).collect();
        assert_eq!(left, [at(None, 1), at(Some("c"), 2)]);
    }

    #[test]
    fn a_comment_that_comes_back_joins_the_one_being_written() {
        let mut drafts = Drafts::default();
        drafts.add_remark(at(None, 1), remark("a"));
        drafts.add_remark(at(None, 1), remark("b"));
        assert_eq!(drafts.remarks.len(), 1);
        assert_eq!(drafts.remarks[0].remark.value(), &Some(remark("a\n\nb")));
    }

    fn own(text: &str) -> Filled {
        Filled {
            own: text.into(),
            uses_own: true,
            ..Filled::default()
        }
    }

    #[test]
    fn answers_are_put_together_by_question() {
        let taken = |choice| Filled {
            choices: vec![choice],
            ..Filled::default()
        };
        let base = vec![Filled::default(); 2];
        let merge = |base, theirs: &[Filled], mine: &[Filled]| {
            Merge::merge(base, &theirs.to_vec(), &mine.to_vec())
        };
        let (theirs, mine) = ([taken(1), Filled::default()], [Filled::default(), own("x")]);
        assert_eq!(merge(Some(&base), &theirs, &mine), [taken(1), own("x")]);
        assert_eq!(merge(None, &theirs, &mine), [taken(1), own("x")]);
        assert_eq!(merge(Some(&base), &[taken(1)], &[taken(2)]), [taken(2)]);
    }

    fn inquiry() -> Inquiry {
        Inquiry {
            errand: None,
            id: "q".into(),
        }
    }

    fn saved(drafts: &Drafts) -> Drafts {
        serde_json::from_str(&serde_json::to_string(drafts).unwrap()).unwrap()
    }

    #[test]
    fn text_without_a_place_goes_to_the_message_after_a_restart() {
        let mut drafts = Drafts::default();
        drafts.message.change(said("message"));
        let mut again = Again::new("r".into(), said("old"), Vec::new(), Vec::new());
        again
            .said
            .write("1", &[again.said.revision().into()], said("new"));
        drafts.again = Some(again);
        drafts.took("w");
        drafts.wait_with(Waiting::new("w".into(), said("waits")));
        let questions = Some(names(&["Which?", "Why?"]));
        let filled = vec![Filled::default(), own(" because ")];
        drafts.write_answers(inquiry(), questions, ("2", &names(&[""])), filled);
        let mut drafts = saved(&drafts).restored(&[], &[]).0;
        let all = "message\n\nnew\n\nwaits\n\nWhy?\nbecause";
        assert_eq!(drafts.message.value().text, all);
        assert!(drafts.again.is_none() && drafts.answers.is_empty());
        assert!(drafts.has_taken("w"), "so nobody puts it there again");

        // The screen has more than was saved.
        drafts.write_again("r", "3", &names(&["1"]), said("newer"));
        let filled = vec![Filled::default(), own("because of it")];
        drafts.write_answers(inquiry(), None, ("4", &names(&["2"])), filled);
        let all = "message\n\nnewer\n\nwaits\n\nWhy?\nbecause of it";
        assert_eq!(drafts.message.value().text, all);
        assert_eq!(
            saved(&drafts).restored(&[], &[]).0.message.value().text,
            all,
            "once"
        );
    }

    #[test]
    fn a_message_that_was_being_said_is_in_one_place() {
        let file = Attachment {
            name: "f".into(),
            path: "/f".into(),
            is_image: false,
        };
        let mut drafts = Drafts {
            attachments: vec![file.clone()],
            ..Drafts::default()
        };
        drafts.wait_with(Waiting::new("w".into(), said("one")));
        assert!(!drafts.is_saying());
        assert_eq!(drafts.begin_to_say("w", 1).len(), 1);
        assert!(drafts.is_saying());
        assert_eq!(drafts.files().count(), 1);
        let user = |text: &str| Item::User {
            text: text.into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            point: None,
        };
        let queued = |id: &str| Queued {
            id: id.into(),
            text: "one".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        };
        let restored = |items: &[Item], queue: &[Queued]| saved(&drafts).restored(items, queue).0;
        let not_said = restored(&[user("one")], &[queued("other")]);
        assert_eq!(not_said.message.value(), &said("one"), "that was before");
        assert_eq!(not_said.attachments, [file]);
        assert!(!restored(&[user("one"), user("one\n\ncomment")], &[]).has_any());
        assert!(!restored(&[], &[queued("w")]).has_any());
    }

    #[test]
    fn a_message_to_start_over_with_goes_only_if_it_was_changed() {
        let drafts = Drafts {
            again: Some(Again::new("r".into(), said("old"), Vec::new(), Vec::new())),
            ..Drafts::default()
        };
        assert!(drafts.has_any());
        let mut drafts = drafts.restored(&[], &[]).0;
        assert!(drafts.is_empty());
        drafts.write_again("r", "1", &[], said("changed"));
        assert_eq!(
            drafts.message.value().text,
            "changed",
            "after the last save"
        );
    }

    #[test]
    fn what_ended_is_not_written_in_any_more() {
        let mut drafts = Drafts {
            again: Some(Again::new("r".into(), said("old"), Vec::new(), Vec::new())),
            ..Drafts::default()
        };
        drafts.add(&said("quoted"));
        assert_eq!(drafts.message.value(), &said(""));
        let again = drafts.end_again().unwrap();
        assert_eq!(again.said.value().text, "old\n\nquoted");
        drafts.write_again("r", "1", &[], said("late"));
        let questions = Some(names(&["Which?"]));
        drafts.write_answers(inquiry(), questions, ("1", &[]), vec![own("x")]);
        drafts.end_answers(&inquiry());
        drafts.write_answers(inquiry(), None, ("2", &[]), vec![own("late")]);
        assert!(!drafts.has_any());
    }

    #[test]
    fn a_reply_stays_until_github_has_it() {
        let mut drafts = Drafts::default();
        let to = || ReplyTo::Thread("t".to_owned());
        let write = |drafts: &mut Drafts, to: ReplyTo, name: &str, after: &str, text: &str| {
            let place = ("p".to_owned(), to);
            drafts.write_reply(place, (name, &[after.to_owned()]), text.to_owned());
        };
        let text = |drafts: &Drafts, index: usize| drafts.replies[index].text.value().clone();
        write(&mut drafts, to(), "1", "", "Yes");
        write(&mut drafts, ReplyTo::Pull, "2", "", "Thanks");
        write(&mut drafts, to(), "3", "1", "Yes, done");
        assert_eq!(drafts.replies.len(), 2, "one for each place");
        assert!(drafts.has_any() && !drafts.has_message());
        let saved = serde_json::to_string(&drafts).unwrap();
        let mut drafts: Drafts = serde_json::from_str(&saved).unwrap();
        drafts = drafts.restored(&[], &[]).0;
        assert_eq!(text(&drafts, 0), "Yes, done");

        drafts.end_reply("q", &to(), "Yes, done");
        drafts.end_reply("p", &to(), "Something else");
        assert_eq!(text(&drafts, 0), "Yes, done", "that is not it");
        write(&mut drafts, to(), "4", "3", "Yes, done\n\nAlso");
        drafts.end_reply("p", &to(), "Yes, done");
        assert_eq!(text(&drafts, 0), "Also", "written since");
        drafts.end_reply("p", &to(), "Also");
        assert_eq!(text(&drafts, 0), "");
        assert_eq!(text(&drafts, 1), "Thanks");
        assert_eq!(drafts.restored(&[], &[]).0.replies.len(), 1);
    }

    #[test]
    fn what_to_start_over_with_is_read_without_quotes() {
        let old = Again::new("r".into(), said("old"), Vec::new(), Vec::new());
        let json = serde_json::to_string(&old).unwrap();
        assert!(!json.contains("quote"), "as it was saved before: {json}");
        let read: Again = serde_json::from_str(&json).unwrap();
        assert_eq!((read.quotes.len(), read.is_changed()), (0, false));
    }

    #[test]
    fn quotes_are_kept_if_something_was_added_to_what_to_start_over_with() {
        let quote = |id| crate::quote::tests::quote(id, "Why?");
        let left = |quotes: Vec<Quote>| {
            let mut again = Again::new("r".into(), said("old"), Vec::new(), vec![quote("t")]);
            again.quotes = quotes;
            let mut drafts = Drafts {
                again: Some(again),
                ..Drafts::default()
            };
            let quotes = drafts.lose_again().quotes;
            (drafts.message.value().text.clone(), quotes.len())
        };
        assert_eq!(left(vec![quote("t")]), (String::new(), 0));
        assert_eq!(left(Vec::new()), (String::new(), 0));
        assert_eq!(left(vec![quote("t"), quote("u")]), ("old".to_owned(), 2));
    }
}
