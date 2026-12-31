// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! When the agent has no record of a conversation any more, and going on in a new one.

use redshift_core::lost::past;
use redshift_core::timeline::{Item, Notice, Reason};
use redshift_core::workspace::{Activity, Session};

use super::rewind::Purpose;
use super::{From, Message, State, now};

impl State {
    /// Nothing is said in the session any more until the user wants a new conversation.
    pub(super) fn lose_talk(&mut self, session: &str) {
        let (Some(live), Some(entry)) =
            (self.lives.get(session), self.workspace.session_mut(session))
        else {
            return;
        };
        let end = live.exchange.timeline.items().len();
        let is_stopped = live.own_activity() == Activity::Idle;
        // The watch asks by itself again.
        let for_watch = live.watch_turn.as_ref().is_some_and(|turn| !turn.mixed);
        entry.lose_talk(if is_stopped || for_watch {
            end
        } else {
            live.said_from
        });
        // What the user prepares may need that conversation.
        let is_in_vain = live.redo.as_ref().is_some_and(|redo| match &redo.purpose {
            Purpose::Again { item } => {
                let point = live.exchange.timeline.point(*item);
                !redo.runs && !point.is_some_and(|point| entry.can_start_over(point))
            }
            Purpose::Undo => false,
        });
        if is_in_vain {
            self.lose_redo(session);
        }
        self.save_workspace();
    }

    /// Begins a new conversation with what the agent did not hear, or with what was queued.
    pub(super) fn renew_talk(&mut self, session: &str) {
        self.open(session);
        let is_idle = (self.lives.get(session))
            .is_some_and(|live| live.activity() == Activity::Idle && live.attaching == 0);
        if !is_idle || self.agent_of(session).is_none() || self.is_closed(session) {
            return;
        }
        let entry = self.workspace.session_mut(session);
        let Some(from) = entry.and_then(Session::renew_talk) else {
            return;
        };
        self.lose_redo(session);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.exchange.timeline.forget_points();
        let items = self.lives.get(session);
        let items = items.map_or(&[][..], |live| live.exchange.timeline.items());
        let messages = self.messages_in(session, items.get(from..).unwrap_or_default());
        if messages.is_empty() {
            self.go_on(session);
        } else {
            self.mix(session);
            if let Some(entry) = self.workspace.session_mut(session) {
                entry.updated_at = now();
                entry.settle();
                entry.bring_back();
            }
            if let Some(live) = self.lives.get_mut(session) {
                live.working_since = Some(now());
                live.waiting = messages;
            }
            self.prepare(session);
        }
        self.save_items(session);
        self.save_workspace();
    }

    /// What was said to the agent in `items`, to be said again as it did not hear it.
    pub(super) fn messages_in(&self, session: &str, items: &[Item]) -> Vec<Message> {
        let Some(agent) = self.agent_of(session) else {
            return Vec::new();
        };
        let messages = items.iter().filter_map(|item| match item {
            Item::User {
                text,
                mentions,
                attachments,
                ..
            } => Some(Message {
                material: self.introduce(session, mentions),
                ..Message::new(From::User, agent, text, attachments)
            }),
            // Reports go with the user's next message.
            Item::App {
                reason: Reason::Workers,
                ..
            } => None,
            Item::App { text, .. } => Some(Message::new(From::App, agent, text, &[])),
            _ => None,
        });
        messages.collect()
    }

    /// Notes where what the agent hears now begins, and tells a new conversation what was before.
    pub(super) fn recall(&mut self, session: &str, messages: &mut [Message]) {
        let (Some(live), Some(entry)) =
            (self.lives.get_mut(session), self.workspace.session(session))
        else {
            return;
        };
        let timeline = &mut live.exchange.timeline;
        live.said_from = timeline.told_last(messages.len());
        if entry.is_renewed()
            && let Some(first) = messages.first_mut()
            && let Some(past) = past(&timeline.items()[..live.said_from])
        {
            let material = [Some(past.text.clone()), first.material.take()];
            let material: Vec<String> = material.into_iter().flatten().collect();
            first.material = Some(material.join("\n\n"));
            timeline.push(Item::Notice(Notice::Renewed {
                text: past.text,
                turns: past.turns,
            }));
            live.exchange.context = None;
        }
    }
}
