// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What happened in a conversation, in order, and the rows it is shown as.

use std::ops::Range;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::errand::{self, Errand, Mention};
use crate::quote::{QuotePart, Sent, read_sent, split_message};
use crate::rewind::Point;
use crate::spent::Tokens;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolKind {
    Command,
    Edit,
    Read,
    Search,
    /// The bot remembers something.
    Memory,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolStatus {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub id: String,
    pub kind: ToolKind,
    /// The tool's own name.
    pub name: String,
    /// What it acts on: the command, the file, the pattern.
    pub detail: String,
    pub status: ToolStatus,
}

/// How the app ended while something went on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppEnd {
    Quit,
    /// It crashed or was killed, which the next launch finds out.
    Crash,
}

/// Something the app says in the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "notice", rename_all = "camelCase")]
pub enum Notice {
    /// The user stopped the turn.
    Interrupted,
    /// The app ended before what was asked for was done.
    CutOff {
        by: AppEnd,
        /// How many of the last things that the agent was to be told it did not hear.
        #[serde(default, skip_serializing_if = "is_zero")]
        unheard: usize,
    },
    /// The turn failed, in the agent's words.
    Failed {
        text: String,
        /// The agent has to be installed, updated or signed in to first.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        needs_setup: bool,
        /// The agent reached its usage limit.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        at_limit: bool,
        /// The usage limit is the reason, which is reset then, in seconds since 1970. There is no
        /// `text`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resets_at: Option<i64>,
    },
    /// The agent did not begin, as its folder or something else it needs was not ready.
    Unprepared { text: String },
    /// The agent has no record of the conversation any more.
    Lost,
    /// A new conversation goes on, and was told this of the one before.
    Renewed { text: String, turns: usize },
    /// The bot will know this in later sessions.
    Remembered { note: String, file: Option<String> },
    /// It wanted to, but this is why it does not.
    NotRemembered { note: String, reason: String },
    /// The user started over from here.
    Redone,
    /// The agent put a summary in the place of what it heard and said before.
    Compacted,
    /// What a button asked for waited in the queue, and was not said to the agent in the end.
    NotAsked { why: NotAsked },
    /// The session should have workers, but its agent goes on without them.
    NoWorkers { why: NoWorkers },
}

/// The app cannot hold back the agent's edits, so both could work in the same folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoWorkers {
    /// The agent is older than this version.
    TooOld { needed: String },
    /// It does not run the app's hook.
    NoHook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotAsked {
    /// There was nothing left to do.
    Done,
    /// Another branch was checked out.
    OtherBranch,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde calls it with a reference"
)]
fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl Notice {
    pub fn failed(text: String) -> Self {
        Self::Failed {
            text,
            needs_setup: false,
            at_limit: false,
            resets_at: None,
        }
    }
}

/// A file that goes with a message of the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    /// For an image, the copy the app made to send.
    pub path: PathBuf,
    pub is_image: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Item {
    User {
        text: String,
        /// The bots that the user pointed at in it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<Mention>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
        /// Those that are at the end of the text.
        #[serde(
            default,
            deserialize_with = "read_sent",
            skip_serializing_if = "Option::is_none"
        )]
        quotes: Option<Box<Sent>>,
        /// Where starting over from it leads. `None` if that is not known, as for a message said
        /// while the agent worked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        point: Option<Box<Point>>,
    },
    /// What the app itself asked of the agent.
    App {
        text: String,
        reason: Reason,
    },
    Assistant {
        text: String,
    },
    Tool(Tool),
    /// The agent had a bot or a worker do something.
    Errand(Errand),
    Notice(Notice),
    TurnEnd {
        seconds: u64,
        /// How long what was asked for took, with all its turns and workers. Only its last turn has it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request: Option<u64>,
        /// The agent was to go on by itself.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        onward: bool,
        /// What the whole request took. Only its last turn has it, and only if all of it is known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spent: Option<Tokens>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        changes: Option<TurnChanges>,
    },
    /// Saved in a form that this version does not know.
    Unreadable {
        json: String,
    },
}

/// Why the app asks something of the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// Something happened to the pull request it watches.
    Watch,
    /// A usage limit was reset, and the agent goes on with what it did.
    Limit,
    /// The app ended while the agent worked, and the user has it go on.
    CutOff,
    Schedule,
    /// Workers have reported.
    Workers,
    /// In a worker's conversation: the agent it works for has more for it.
    Errand,
}

/// What a turn changed in the session's folder, as the Git trees before and after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnChanges {
    pub before: String,
    pub after: String,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

/// A row of the chat. `id` is the position of its first item. Items are only appended, except when
/// the user starts over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row<'a> {
    User {
        id: usize,
        text: &'a str,
        mentions: &'a [Mention],
        attachments: &'a [Attachment],
        /// They are not in `text`.
        quotes: Vec<QuotePart<'a>>,
        /// The user can start over from it.
        has_point: bool,
    },
    App {
        id: usize,
        text: &'a str,
        reason: Reason,
    },
    Assistant {
        id: usize,
        text: &'a str,
        streaming: bool,
    },
    /// Tool calls with nothing said between them.
    Work {
        id: usize,
        tools: Vec<&'a Tool>,
    },
    Errand {
        id: usize,
        errand: &'a Errand,
    },
    Notice {
        id: usize,
        notice: &'a Notice,
    },
    TurnEnd {
        id: usize,
        seconds: u64,
        spent: Option<Tokens>,
        changes: Option<&'a TurnChanges>,
        has_answer: bool,
    },
    Unreadable {
        id: usize,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Timeline {
    items: Vec<Item>,
    /// The position of the assistant text that is still arriving. What the user says meanwhile
    /// comes after it and does not cut it.
    streaming: Option<usize>,
}

impl Item {
    /// Something the user said.
    pub fn user(text: impl Into<String>) -> Self {
        Self::User {
            text: text.into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            point: None,
        }
    }
}

impl Timeline {
    /// A saved conversation. What was running when it was saved never finished.
    pub fn restore(mut items: Vec<Item>) -> Self {
        for item in &mut items {
            match item {
                Item::Tool(tool) if tool.status == ToolStatus::Running => {
                    tool.status = ToolStatus::Failed;
                }
                Item::Errand(errand) if errand.state == errand::State::Running => {
                    // The agent does not know that nothing comes of it.
                    errand.is_owed = true;
                    errand.state = errand::State::CutOff;
                }
                _ => {}
            }
        }
        if let Some(Item::TurnEnd { onward, .. }) = items.last_mut() {
            // The subagents that it waited for ended with the app.
            *onward = false;
        }
        Self {
            items,
            streaming: None,
        }
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn push(&mut self, item: Item) {
        if !matches!(item, Item::User { .. }) {
            self.end_text();
        }
        self.items.push(item);
    }

    /// Adds streamed text to the current message, or starts one.
    pub fn text(&mut self, delta: &str) {
        if let Some(index) = self.streaming
            && let Some(Item::Assistant { text }) = self.items.get_mut(index)
        {
            text.push_str(delta);
            return;
        }
        // Models often open a block with line breaks; a message of only those is no message.
        let delta = delta.trim_start_matches('\n');
        if delta.is_empty() {
            return;
        }
        self.streaming = Some(self.items.len());
        self.items.push(Item::Assistant {
            text: delta.to_owned(),
        });
    }

    pub fn end_text(&mut self) {
        self.streaming = None;
    }

    pub fn finish_tool(&mut self, id: &str, failed: bool) {
        let found = self.items.iter_mut().rev().find_map(|item| match item {
            Item::Tool(tool) if tool.id == id => Some(tool),
            _ => None,
        });
        if let Some(tool) = found {
            tool.status = if failed {
                ToolStatus::Failed
            } else {
                ToolStatus::Done
            };
        }
    }

    /// Ends a turn: nothing in it runs any more. Returns the position of its end.
    pub fn end_turn(&mut self, seconds: u64, notice: Option<Notice>) -> usize {
        self.end_text();
        for item in &mut self.items {
            if let Item::Tool(tool) = item
                && tool.status == ToolStatus::Running
            {
                tool.status = ToolStatus::Failed;
            }
        }
        if let Some(notice) = notice {
            self.items.push(Item::Notice(notice));
        }
        self.items.push(Item::TurnEnd {
            seconds,
            request: None,
            onward: false,
            spent: None,
            changes: None,
        });
        self.items.len() - 1
    }

    /// The agent goes on by itself after the turn that ended at `index`.
    pub fn go_on(&mut self, index: usize) {
        if let Some(Item::TurnEnd { onward, .. }) = self.items.get_mut(index) {
            *onward = true;
        }
    }

    /// Whether what was asked for last is over.
    pub fn is_over(&self) -> bool {
        let last = self.items.iter().rev();
        let last = last.filter(|item| !matches!(item, Item::Notice(_) | Item::Unreadable { .. }));
        last.take(1)
            .all(|item| matches!(item, Item::TurnEnd { request, .. } if request.is_some()))
    }

    /// Notes that the app ended before what was asked for was done, unless that is there.
    pub fn cut_off(&mut self, by: AppEnd, unheard: usize) {
        if self.cut_off_at().is_none() {
            self.push(Item::Notice(Notice::CutOff { by, unheard }));
        }
    }

    /// Where it says that the app ended before what was asked for last was done.
    pub fn cut_off_at(&self) -> Option<usize> {
        let items = self.items.iter().enumerate().rev();
        items
            .take_while(|(_, item)| !matches!(item, Item::User { .. } | Item::App { .. }))
            .find(|(_, item)| matches!(item, Item::Notice(Notice::CutOff { .. })))
            .map(|(index, _)| index)
    }

    /// What the agent did not hear before the app ended, and what came after it.
    pub fn unheard(&self) -> Range<usize> {
        let notice = self.cut_off_at().and_then(|index| self.items.get(index));
        match notice {
            Some(Item::Notice(Notice::CutOff { unheard, .. })) => {
                self.told_last(*unheard)..self.items.len()
            }
            _ => 0..0,
        }
    }

    /// Why the app told the agent the last thing. `None` if the user did.
    pub fn last_reason(&self) -> Option<Reason> {
        let mut told = self.items.iter().rev().filter_map(|item| match item {
            Item::User { .. } => Some(None),
            Item::App { reason, .. } => Some(Some(*reason)),
            _ => None,
        });
        told.next().flatten()
    }

    pub fn errands(&self) -> impl DoubleEndedIterator<Item = &Errand> {
        errands(&self.items)
    }

    pub fn errand_mut(&mut self, id: &str) -> Option<&mut Errand> {
        self.items.iter_mut().rev().find_map(|item| match item {
            Item::Errand(errand) if errand.id == id => Some(errand),
            _ => None,
        })
    }

    /// What was asked for is over with the turn that ended at `index`. It may have been over there
    /// before and gone on after a usage limit.
    pub fn end_request(&mut self, index: usize, seconds: u64, spent: Option<Tokens>) {
        if let Some(Item::TurnEnd {
            request,
            spent: all,
            ..
        }) = self.items.get_mut(index)
        {
            *all = spent;
            *request = Some(request.unwrap_or_default() + seconds);
        }
    }

    /// Whether the same request went on after the turn that ended at `index`: the agent heard of its
    /// workers, or it went on by itself.
    pub fn goes_on_after(&self, index: usize) -> bool {
        let Some(&Item::TurnEnd {
            request: None,
            onward,
            ..
        }) = self.items.get(index)
        else {
            return false;
        };
        let mut later = self.items[index + 1..].iter();
        if onward {
            return later.any(|item| matches!(item, Item::TurnEnd { .. }));
        }
        let next = later.find_map(|item| match item {
            Item::App { reason, .. } => Some(*reason == Reason::Workers),
            Item::User { .. } => Some(false),
            _ => None,
        });
        next == Some(true)
    }

    /// Whether what was asked for ended with the turn that ended at `index`.
    pub fn ends_request(&self, index: usize) -> bool {
        matches!(
            self.items.get(index),
            Some(Item::TurnEnd {
                request: Some(_),
                ..
            })
        )
    }

    /// Adds what the turn that ended at `index` changed.
    pub fn set_changes(&mut self, index: usize, new: TurnChanges) {
        if let Some(Item::TurnEnd { changes, .. }) = self.items.get_mut(index) {
            *changes = Some(new);
        }
    }

    /// Tells where starting over from the message at `index` leads.
    pub fn set_point(&mut self, index: usize, new: Point) {
        if let Some(Item::User { point, .. }) = self.items.get_mut(index) {
            *point = Some(Box::new(new));
        }
    }

    pub fn point(&self, index: usize) -> Option<&Point> {
        match self.items.get(index)? {
            Item::User { point, .. } => point.as_deref(),
            _ => None,
        }
    }

    /// None of the messages can be started over from any more.
    pub fn forget_points(&mut self) {
        for item in &mut self.items {
            if let Item::User { point, .. } = item {
                *point = None;
            }
        }
    }

    /// The position of the first of the last `count` things that the agent was told.
    pub fn told_last(&self, count: usize) -> usize {
        let is_told = |item: &Item| matches!(item, Item::User { .. } | Item::App { .. });
        let items = self.items.iter().enumerate();
        let mut told = items.filter(|(_, item)| is_told(item));
        let first = count
            .checked_sub(1)
            .and_then(|before| told.nth_back(before));
        first.map_or(self.items.len(), |(index, _)| index)
    }

    /// Where the conversation is cut to start over from the message at `index`.
    pub fn cut_for(&self, index: usize) -> usize {
        match index
            .checked_sub(1)
            .and_then(|before| self.items.get(before))
        {
            Some(Item::Notice(Notice::Redone)) => index - 1,
            _ => index,
        }
    }

    /// Replaces all from `at` on with `items`, and returns what was there.
    pub fn replace_from(&mut self, at: usize, items: Vec<Item>) -> Vec<Item> {
        self.end_text();
        let old = self.items.split_off(at.min(self.items.len()));
        self.items.extend(items);
        old
    }

    /// The last place the user started over from.
    pub fn last_redone(&self) -> Option<usize> {
        self.items
            .iter()
            .rposition(|item| matches!(item, Item::Notice(Notice::Redone)))
    }

    /// What the agent said after the last of its work in the turn that ended at `index`, as it wrote
    /// it. `None` if that is nothing.
    pub fn answer(&self, index: usize) -> Option<String> {
        let mut texts: Vec<&str> = self.answer_texts(index).collect();
        texts.reverse();
        (!texts.is_empty()).then(|| texts.join("\n\n"))
    }

    /// The last one first.
    fn answer_texts(&self, index: usize) -> impl Iterator<Item = &str> {
        let ended = matches!(self.items.get(index), Some(Item::TurnEnd { .. }));
        let before = self.items.get(..index).filter(|_| ended);
        before
            .unwrap_or_default()
            .iter()
            .rev()
            .take_while(|item| {
                matches!(
                    item,
                    Item::Assistant { .. } | Item::Notice(_) | Item::Unreadable { .. }
                )
            })
            .filter_map(|item| match item {
                Item::Assistant { text } => Some(text.trim()),
                _ => None,
            })
            .filter(|text| !text.is_empty())
    }

    /// What the turn that ended at `index` changed.
    pub fn changes(&self, index: usize) -> Option<&TurnChanges> {
        match self.items.get(index)? {
            Item::TurnEnd { changes, .. } => changes.as_ref(),
            _ => None,
        }
    }

    /// The end of the last turn that changed something.
    pub fn last_changes(&self) -> Option<usize> {
        (0..self.items.len())
            .rev()
            .find(|index| self.changes(*index).is_some())
    }

    /// The tool calls of the row `row`.
    pub fn tools_in(&self, row: usize) -> impl Iterator<Item = &Tool> {
        self.items.iter().skip(row).map_while(|item| match item {
            Item::Tool(tool) => Some(tool),
            _ => None,
        })
    }

    /// The row that shows the tool call `id`.
    pub fn row_of(&self, id: &str) -> Option<usize> {
        let is_tool = |item: &Item| matches!(item, Item::Tool(_));
        let index = self
            .items
            .iter()
            .rposition(|item| matches!(item, Item::Tool(tool) if tool.id == id))?;
        Some(
            self.items[..index]
                .iter()
                .rposition(|item| !is_tool(item))
                .map_or(0, |before| before + 1),
        )
    }

    pub fn rows(&self) -> Vec<Row<'_>> {
        let mut rows: Vec<Row<'_>> = Vec::new();
        for (id, item) in self.items.iter().enumerate() {
            match item {
                Item::User {
                    text,
                    mentions,
                    attachments,
                    quotes,
                    point,
                } => {
                    let (text, quotes) = split_message(text, quotes.as_deref());
                    rows.push(Row::User {
                        id,
                        text,
                        mentions,
                        attachments,
                        quotes,
                        has_point: point.is_some(),
                    });
                }
                Item::App { text, reason } => rows.push(Row::App {
                    id,
                    text,
                    reason: *reason,
                }),
                Item::Assistant { text } => rows.push(Row::Assistant {
                    id,
                    text,
                    streaming: self.streaming == Some(id),
                }),
                Item::Tool(tool) => {
                    if let Some(Row::Work { tools, .. }) = rows.last_mut() {
                        tools.push(tool);
                    } else {
                        rows.push(Row::Work {
                            id,
                            tools: vec![tool],
                        });
                    }
                }
                Item::Errand(errand) => rows.push(Row::Errand { id, errand }),
                Item::Notice(notice) => rows.push(Row::Notice { id, notice }),
                Item::TurnEnd { .. } if self.goes_on_after(id) => {}
                Item::TurnEnd {
                    seconds,
                    request,
                    spent,
                    changes,
                    ..
                } => rows.push(Row::TurnEnd {
                    id,
                    seconds: request.unwrap_or(*seconds),
                    spent: *spent,
                    changes: changes.as_ref(),
                    has_answer: self.answer_texts(id).next().is_some(),
                }),
                Item::Unreadable { .. } => rows.push(Row::Unreadable { id }),
            }
        }
        rows
    }
}

pub fn errands(items: &[Item]) -> impl DoubleEndedIterator<Item = &Errand> {
    items.iter().filter_map(|item| match item {
        Item::Errand(errand) => Some(errand),
        _ => None,
    })
}

/// What a run of tool calls did, for its one-line summary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkCounts {
    pub commands: usize,
    /// Different files, however often each was edited. An edit that waits, was denied or failed
    /// changed none.
    pub files_changed: usize,
    pub files_read: usize,
    pub searches: usize,
    pub others: usize,
}

impl WorkCounts {
    pub fn of(tools: &[&Tool]) -> Self {
        let files = |counts: fn(&Tool) -> bool| {
            let mut files: Vec<&str> = tools
                .iter()
                .filter(|tool| counts(tool))
                .map(|tool| tool.detail.as_str())
                .collect();
            files.sort_unstable();
            files.dedup();
            files.len()
        };
        let count = |kind: ToolKind| tools.iter().filter(|tool| tool.kind == kind).count();
        Self {
            commands: count(ToolKind::Command),
            files_changed: files(|tool| {
                tool.kind == ToolKind::Edit && tool.status == ToolStatus::Done
            }),
            files_read: files(|tool| tool.kind == ToolKind::Read),
            searches: count(ToolKind::Search),
            others: count(ToolKind::Other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(id: &str, kind: ToolKind, detail: &str) -> Item {
        Item::Tool(Tool {
            id: id.into(),
            kind,
            name: "T".into(),
            detail: detail.into(),
            status: ToolStatus::Running,
        })
    }

    #[test]
    fn starting_over_cuts_and_puts_back() {
        let point = Point {
            origin: crate::rewind::Origin::Start,
            moment: None,
        };
        let mut timeline = Timeline::default();
        for text in ["a", "b", "c"] {
            timeline.push(Item::user(text));
        }
        timeline.set_point(1, point.clone());
        assert_eq!(timeline.point(1), Some(&point));
        assert_eq!(timeline.point(2), None);
        let whole = timeline.items().to_vec();
        let at = timeline.cut_for(1);
        let old = timeline.replace_from(at, vec![Item::Notice(Notice::Redone)]);
        assert_eq!((at, old.len()), (1, 2));
        timeline.push(Item::user("b again"));
        assert_eq!(timeline.cut_for(2), 1, "the notice goes too");
        assert_eq!(timeline.last_redone(), Some(1));
        timeline.replace_from(at, old);
        assert_eq!(timeline.items(), whole);
    }

    #[test]
    fn streamed_text_joins_until_it_ends() {
        let mut timeline = Timeline::default();
        timeline.text("\n\n");
        assert!(timeline.is_empty(), "line breaks alone are no message");
        timeline.text("Hel");
        timeline.text("lo");
        assert_eq!(
            timeline.rows(),
            [Row::Assistant {
                id: 0,
                text: "Hello",
                streaming: true
            }]
        );
        timeline.end_text();
        timeline.text("Next");
        assert_eq!(timeline.items().len(), 2, "a new block is a new message");
        timeline.push(Item::user("wait"));
        timeline.text(" one");
        assert_eq!(
            timeline.items()[1],
            Item::Assistant {
                text: "Next one".into()
            },
            "a message from the user does not cut the text that is arriving"
        );
    }

    #[test]
    fn neighbouring_tools_share_a_row() {
        let mut timeline = Timeline::default();
        timeline.push(tool("a", ToolKind::Command, "ls"));
        timeline.push(tool("b", ToolKind::Edit, "x.rs"));
        timeline.text("Done");
        timeline.push(tool("c", ToolKind::Edit, "x.rs"));
        let rows = timeline.rows();
        assert_eq!(rows.len(), 3, "work, text, work");
        assert!(
            matches!(&rows[0], Row::Work { id: 0, tools } if tools.len() == 2),
            "two tools in the first row"
        );
        assert!(matches!(rows[2], Row::Work { id: 3, .. }), "position as ID");
        assert_eq!(timeline.tools_in(0).count(), 2);
        let row = |id: &str| timeline.row_of(id);
        assert_eq!((row("b"), row("c"), row("x")), (Some(0), Some(3), None));
    }

    #[test]
    fn a_turn_leaves_nothing_running() {
        let mut timeline = Timeline::default();
        timeline.push(tool("a", ToolKind::Command, "ls"));
        timeline.push(tool("b", ToolKind::Command, "sleep"));
        timeline.finish_tool("a", false);
        timeline.end_turn(3, Some(Notice::Interrupted));
        let statuses: Vec<_> = timeline
            .items()
            .iter()
            .filter_map(|item| match item {
                Item::Tool(tool) => Some(tool.status),
                _ => None,
            })
            .collect();
        assert_eq!(statuses, [ToolStatus::Done, ToolStatus::Failed]);
        assert_eq!(
            timeline.items().last(),
            Some(&Item::TurnEnd {
                seconds: 3,
                request: None,
                onward: false,
                spent: None,
                changes: None
            })
        );
    }

    #[test]
    fn the_answer_is_what_was_said_after_the_work() {
        let say = |text: &str| Item::Assistant { text: text.into() };
        let end = |items: Vec<Item>, notice| {
            let mut timeline = Timeline::default();
            for item in items {
                timeline.push(item);
            }
            let end = timeline.end_turn(1, notice);
            let Some(Row::TurnEnd { has_answer, .. }) = timeline.rows().pop() else {
                panic!("no end");
            };
            let answer = timeline.answer(end);
            assert_eq!(has_answer, answer.is_some());
            assert_eq!(timeline.answer(0), None, "no turn ended there");
            answer
        };
        let user = || Item::user("a");
        let work = || tool("t", ToolKind::Command, "ls");
        let first = vec![
            user(),
            say("I look."),
            work(),
            say("**Done.**\n"),
            say("Next?"),
        ];
        assert_eq!(end(first, None).as_deref(), Some("**Done.**\n\nNext?"));
        assert_eq!(end(vec![user(), say("Yes")], None).as_deref(), Some("Yes"));
        assert_eq!(end(vec![user(), say("I look."), work()], None), None);
        assert_eq!(end(vec![user(), say("Old"), user()], None), None);
        assert_eq!(end(vec![user(), work(), say(" ")], None), None);
        let stopped = end(
            vec![user(), work(), say("So far")],
            Some(Notice::Interrupted),
        );
        assert_eq!(stopped.as_deref(), Some("So far"));
    }

    #[test]
    fn a_request_shows_only_its_last_end() {
        let mut timeline = Timeline::default();
        let report = || Item::App {
            text: "Done.".into(),
            reason: Reason::Workers,
        };
        let ends = |timeline: &Timeline| -> Vec<(usize, u64)> {
            let rows = timeline.rows().into_iter();
            rows.filter_map(|row| match row {
                Row::TurnEnd { id, seconds, .. } => Some((id, seconds)),
                _ => None,
            })
            .collect()
        };
        timeline.push(Item::user("a"));
        timeline.end_turn(1, None);
        timeline.push(report());
        let end = timeline.end_turn(2, None);
        assert_eq!(
            ends(&timeline),
            [(3, 2)],
            "saved before requests had a time"
        );
        timeline.end_request(end, 60, None);
        assert_eq!(ends(&timeline), [(3, 60)]);

        // After a usage limit a worker went on, and the agent heard of it.
        timeline.push(report());
        timeline.end_turn(4, Some(Notice::Interrupted));
        assert_eq!(ends(&timeline), [(3, 60), (6, 4)]);
        timeline.push(Item::user("b"));
        timeline.end_turn(5, None);
        timeline.push(Item::App {
            text: "Look.".into(),
            reason: Reason::Watch,
        });
        assert_eq!(ends(&timeline), [(3, 60), (6, 4), (8, 5)]);
    }

    #[test]
    fn a_request_that_waited_for_subagents_shows_one_end() {
        let ends = |timeline: &Timeline| {
            let rows = timeline.rows().into_iter();
            rows.filter_map(|row| match row {
                Row::TurnEnd { seconds, .. } => Some(seconds),
                _ => None,
            })
            .collect::<Vec<_>>()
        };
        let mut timeline = Timeline::default();
        timeline.push(Item::user("a"));
        let first = timeline.end_turn(1, None);
        timeline.go_on(first);
        assert_eq!(ends(&timeline), [1], "nothing came yet");
        let waits = timeline.items().to_vec();
        timeline.push(Item::user("b"));
        timeline.text("Found it");
        let last = timeline.end_turn(2, None);
        timeline.end_request(last, 30, None);
        assert_eq!(ends(&timeline), [30]);

        let mut cut = Timeline::restore(waits);
        assert!(!cut.is_over(), "the app ended meanwhile");
        cut.cut_off(AppEnd::Crash, 0);
        let [
            _,
            Item::TurnEnd { onward: false, .. },
            Item::Notice(Notice::CutOff { .. }),
        ] = cut.items()
        else {
            panic!("{:?}", cut.items());
        };
        assert_eq!(Timeline::restore(cut.items().to_vec()).items(), cut.items());
        let whole = timeline.items().to_vec();
        assert_eq!(Timeline::restore(whole.clone()).items(), whole);
    }

    #[test]
    fn an_end_of_a_turn_from_before_can_be_read() {
        let read: Item = serde_json::from_str(r#"{"type":"turnEnd","seconds":7}"#).unwrap();
        let timeline = Timeline::restore(vec![read]);
        assert!(matches!(
            timeline.rows()[..],
            [Row::TurnEnd {
                seconds: 7,
                spent: None,
                ..
            }]
        ));
    }

    #[test]
    fn what_a_request_spent_is_at_its_end_unless_it_went_on() {
        let spent = Some(Tokens {
            output: 5,
            ..Tokens::default()
        });
        let shown = |timeline: &Timeline| -> Vec<Option<Tokens>> {
            let rows = timeline.rows().into_iter();
            rows.filter_map(|row| match row {
                Row::TurnEnd { spent, .. } => Some(spent),
                _ => None,
            })
            .collect()
        };
        let mut timeline = Timeline::default();
        timeline.push(Item::user("a"));
        let end = timeline.end_turn(1, None);
        assert_eq!(shown(&timeline), [None]);
        timeline.end_request(end, 1, spent);
        assert_eq!(shown(&timeline), [spent]);
        // It went on after a usage limit, and only the rest was counted.
        timeline.end_request(end, 1, None);
        assert_eq!(shown(&timeline), [None]);
    }

    #[test]
    fn what_was_told_last_is_found() {
        let mut timeline = Timeline::default();
        timeline.push(Item::user("a"));
        timeline.end_turn(1, Some(Notice::failed("no".into())));
        timeline.push(Item::App {
            text: "b".into(),
            reason: Reason::Watch,
        });
        timeline.push(Item::user("c"));
        let last = |count| timeline.told_last(count);
        assert_eq!([last(0), last(1), last(2), last(3)], [5, 4, 3, 0]);
    }

    #[test]
    fn counts_files_once() {
        let mut timeline = Timeline::default();
        for item in [
            tool("a", ToolKind::Edit, "x"),
            tool("b", ToolKind::Edit, "x"),
            tool("c", ToolKind::Command, "ls"),
            tool("d", ToolKind::Command, "ls"),
            tool("e", ToolKind::Edit, "y"),
        ] {
            timeline.push(item);
        }
        let counts = |timeline: &Timeline| {
            let tools = timeline.items().iter().filter_map(|item| match item {
                Item::Tool(tool) => Some(tool),
                _ => None,
            });
            let counts = WorkCounts::of(&tools.collect::<Vec<_>>());
            (counts.commands, counts.files_changed)
        };
        assert_eq!(counts(&timeline), (2, 0), "nothing is done yet");
        timeline.finish_tool("a", false);
        timeline.finish_tool("b", false);
        assert_eq!(counts(&timeline), (2, 1));
        timeline.finish_tool("e", true);
        assert_eq!(counts(&timeline), (2, 1), "denied or failed");
    }

    #[test]
    fn an_errand_that_the_end_of_the_app_cut_off_is_told() {
        let running = |worker| {
            Item::Errand(Errand {
                id: "e".into(),
                helper: None,
                worker,
                state: errand::State::Running,
                began: 0,
                seconds: 0,
                remembered: 0,
                is_owed: false,
                is_sent: false,
                with: None,
            })
        };
        let worker = errand::Worker {
            id: "w".into(),
            title: "Fix".into(),
        };
        let restored = Timeline::restore(vec![running(None), running(Some(worker))]);
        let ends: Vec<_> = restored
            .errands()
            .map(|errand| (errand.state, errand.is_owed))
            .collect();
        assert_eq!(ends, [(errand::State::CutOff, true); 2]);
    }

    #[test]
    fn what_the_app_cut_off_is_known_until_something_else_is_asked() {
        let mut timeline = Timeline::default();
        assert!(timeline.is_over(), "nothing was asked for");
        timeline.push(Item::user("a"));
        assert!(!timeline.is_over());
        let end = timeline.end_turn(1, Some(Notice::Interrupted));
        assert!(!timeline.is_over(), "a worker may be at it");
        timeline.end_request(end, 1, None);
        assert!(timeline.is_over());
        assert_eq!(timeline.cut_off_at(), None, "the user stopped it");
        timeline.push(Item::Notice(Notice::Lost));
        assert!(timeline.is_over(), "said while nothing went on");

        timeline.push(Item::user("b"));
        timeline.text("I will");
        timeline.cut_off(AppEnd::Crash, 0);
        timeline.cut_off(AppEnd::Quit, 1);
        assert_eq!(timeline.cut_off_at(), Some(6));
        assert_eq!(timeline.items().len(), 7, "it is said once");
        assert_eq!(timeline.unheard().len(), 0);

        timeline.push(Item::App {
            text: "Go on".into(),
            reason: Reason::CutOff,
        });
        assert_eq!(timeline.cut_off_at(), None);
        assert_eq!(timeline.last_reason(), Some(Reason::CutOff));
        let end = timeline.end_turn(
            1,
            Some(Notice::CutOff {
                by: AppEnd::Quit,
                unheard: 1,
            }),
        );
        timeline.end_request(end, 1, None);
        assert_eq!(timeline.cut_off_at(), Some(8), "again, before the end");
    }

    #[test]
    fn what_the_agent_did_not_hear_before_the_end_of_the_app_is_found() {
        let mut timeline = Timeline::default();
        timeline.push(Item::user("a"));
        timeline.end_turn(1, None);
        timeline.push(Item::user("b"));
        timeline.push(Item::user("c"));
        timeline.cut_off(AppEnd::Quit, 2);
        let read = serde_json::to_string(timeline.items()).unwrap();
        let read = Timeline::restore(serde_json::from_str(&read).unwrap());
        assert_eq!(
            read.items()[read.unheard()][..2],
            [Item::user("b"), Item::user("c")]
        );
        assert_eq!(read.last_reason(), None);
    }

    #[test]
    fn items_survive_saving() {
        let items = vec![
            Item::user("hi"),
            tool("a", ToolKind::Command, "ls"),
            Item::Notice(Notice::failed("no".into())),
            Item::Notice(Notice::Failed {
                text: String::new(),
                needs_setup: false,
                at_limit: true,
                resets_at: Some(5),
            }),
            Item::TurnEnd {
                seconds: 1,
                request: Some(9),
                onward: false,
                spent: Some(Tokens {
                    input: 1,
                    ..Tokens::default()
                }),
                changes: None,
            },
        ];
        let json = serde_json::to_string(&items).unwrap();
        let read: Vec<Item> = serde_json::from_str(&json).unwrap();
        assert_eq!(read, items);
        let restored = Timeline::restore(read);
        assert!(
            matches!(&restored.items()[1], Item::Tool(tool) if tool.status == ToolStatus::Failed),
            "a tool that was running did not finish"
        );
    }

    #[test]
    fn a_message_is_read_whatever_is_on_record_of_its_quotes() {
        let old = r#"{"type":"user","text":"Fix\n\nQuoted"}"#;
        let item: Item = serde_json::from_str(old).unwrap();
        assert_eq!(item, Item::user("Fix\n\nQuoted"));
        assert_eq!(serde_json::to_string(&item).unwrap(), old);
        for broken in [
            "3",
            "null",
            "{}",
            r#"{"from":-1,"quotes":[]}"#,
            r#"[{"at":"x"}]"#,
        ] {
            let saved = format!(r#"{{"type":"user","text":"Fix","quotes":{broken}}}"#);
            let item: Item = serde_json::from_str(&saved).unwrap();
            assert_eq!(item, Item::user("Fix"), "{broken}");
        }
    }
}
