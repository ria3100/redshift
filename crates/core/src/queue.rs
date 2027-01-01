// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Messages that wait until the agent is done with what it does.

use serde::{Deserialize, Serialize};

use crate::errand::Mention;
use crate::quote::{Sent, read_sent};
use crate::timeline::{Attachment, Item};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queued {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<Mention>,
    pub attachments: Vec<Attachment>,
    /// Those that are at the end of the text.
    #[serde(
        default,
        deserialize_with = "read_sent",
        skip_serializing_if = "Option::is_none"
    )]
    pub quotes: Option<Box<Sent>>,
    /// The button that it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<Asks>,
}

/// What a button asks the agent for about its branch. Whether that still makes sense shows only when
/// it is about to be said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asks {
    pub goal: Goal,
    /// The branch that was checked out when the user pressed it.
    pub branch: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Goal {
    Commit,
    CommitAndPush,
    CommitAndCreatePull,
    CreatePull,
}

/// A message that went from the queue to the conversation. That is on record before the conversation
/// has it, as the two are saved one after the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saying {
    pub message: Queued,
    /// How long the conversation was then.
    pub at: usize,
}

impl Saying {
    fn is_in(&self, items: &[Item]) -> bool {
        let is_it = |item: &Item| match item {
            Item::User { text, .. } => *text == self.message.text,
            _ => false,
        };
        items.iter().skip(self.at).any(is_it)
    }
}

/// A saved queue is on hold when it is read: nothing is sent unasked after a restart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<Queued>", into = "Vec<Queued>")]
pub struct Queue {
    items: Vec<Queued>,
    /// The user has to say when to go on. Never so while the queue is empty.
    on_hold: bool,
}

impl From<Vec<Queued>> for Queue {
    fn from(items: Vec<Queued>) -> Self {
        Self {
            on_hold: !items.is_empty(),
            items,
        }
    }
}

impl From<Queue> for Vec<Queued> {
    fn from(queue: Queue) -> Self {
        queue.items
    }
}

/// What the messages of a session wait for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueState {
    /// The end of what the agent does.
    Goes,
    /// The user has to say when to go on.
    OnHold,
    /// The same, but nothing can go on before the usage limit is reset.
    AtLimit,
    /// They go on after the usage limit is reset.
    AfterReset,
    /// The user has to go on in a new conversation.
    Lost,
}

impl Queue {
    pub fn items(&self) -> &[Queued] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn is_on_hold(&self) -> bool {
        self.on_hold
    }

    pub fn asks_for(&self, goal: Goal) -> bool {
        let mut asks = self.items.iter().filter_map(|item| item.asks.as_ref());
        asks.any(|asks| asks.goal == goal)
    }

    /// The next message is sent without being asked for.
    pub fn goes_on(&self) -> bool {
        !self.on_hold && !self.items.is_empty()
    }

    pub fn push(&mut self, message: Queued) {
        self.items.push(message);
    }

    /// Puts a message before all others.
    pub fn push_first(&mut self, message: Queued) {
        self.items.insert(0, message);
    }

    /// Takes a message out, to send, change or drop it.
    pub fn take(&mut self, id: &str) -> Option<Queued> {
        let index = self.items.iter().position(|item| item.id == id)?;
        let message = self.items.remove(index);
        self.on_hold &= !self.items.is_empty();
        Some(message)
    }

    /// What `take_next` would take.
    pub fn next(&self) -> Option<&Queued> {
        self.items.first().filter(|_| !self.on_hold)
    }

    /// The message to send now that the agent is done, unless the queue is on hold.
    pub fn take_next(&mut self) -> Option<Queued> {
        self.goes_on().then(|| self.items.remove(0))
    }

    /// After a turn that was stopped or failed.
    pub fn hold(&mut self) {
        self.on_hold = !self.items.is_empty();
    }

    /// As a host finds it that was started: what the conversation does not have is still to be said.
    pub fn restore(&mut self, saying: Saying, items: &[Item]) {
        if !saying.is_in(items) {
            self.push_first(saying.message);
            self.hold();
        }
    }

    pub fn resume(&mut self) {
        self.on_hold = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(ids: &[&str]) -> Queue {
        let mut queue = Queue::default();
        for id in ids {
            queue.push(Queued {
                id: (*id).into(),
                text: format!("do {id}"),
                mentions: Vec::new(),
                attachments: Vec::new(),
                quotes: None,
                asks: None,
            });
        }
        queue
    }

    #[test]
    fn one_message_goes_at_a_time_in_order() {
        let mut queue = queue(&["a", "b", "c"]);
        assert_eq!(queue.take_next().unwrap().id, "a");
        assert_eq!(queue.take("c").unwrap().id, "c");
        assert_eq!(queue.take("c"), None);
        assert_eq!(queue.take_next().unwrap().id, "b");
        assert_eq!(queue.take_next(), None);
    }

    #[test]
    fn what_the_agent_could_not_hear_goes_before_the_rest() {
        let mut queue = queue(&["a"]);
        queue.push_first(Queued {
            id: "now".into(),
            text: "do it".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        });
        assert_eq!(queue.take_next().unwrap().id, "now");
        assert_eq!(queue.take_next().unwrap().id, "a");
    }

    #[test]
    fn a_held_queue_waits_for_the_user() {
        let mut queue = queue(&["a", "b"]);
        queue.hold();
        assert_eq!(queue.take_next(), None);
        assert!(queue.take("a").is_some(), "the user can still take one");
        assert!(queue.is_on_hold());
        queue.resume();
        assert_eq!(queue.take_next().unwrap().id, "b");
        queue.hold();
        assert!(!queue.is_on_hold(), "nothing to hold");
    }

    #[test]
    fn what_was_being_said_is_in_one_of_both() {
        let saying = || Saying {
            message: queue(&["a"]).take("a").unwrap(),
            at: 1,
        };
        let same = Item::user("do a");
        let mut queue = queue(&["b"]);
        queue.restore(saying(), &[same.clone(), same.clone()]);
        assert_eq!(queue.items().len(), 1, "it was said");
        queue.restore(saying(), &[same]);
        assert_eq!(queue.items()[0].id, "a", "the same was said before");
        let mut empty = Queue::default();
        empty.restore(saying(), &[]);
        assert!(empty.is_on_hold());
    }

    #[test]
    fn a_saved_queue_is_read_on_hold() {
        let json = serde_json::to_string(&queue(&["a"])).unwrap();
        let read: Queue = serde_json::from_str(&json).unwrap();
        assert!(read.is_on_hold());
        assert_eq!(read.items().len(), 1);
        let empty: Queue = serde_json::from_str("[]").unwrap();
        assert!(!empty.is_on_hold());
    }
}
