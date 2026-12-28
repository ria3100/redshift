// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! When the agent has no record of a conversation any more, and going on in a new one.

use redshift_core::lost::past;
use redshift_core::timeline::{Item, Notice, Reason};
use redshift_core::workspace::{Activity, Session};

use super::rewind::Purpose;
use super::{From, Message, State, now, with};

/// Whether only a new conversation can go on, for the menu.
pub(crate) fn is_lost(session: &str) -> bool {
    with(|state| {
        state
            .workspace
            .session(session)
            .is_some_and(Session::is_lost)
    })
    .unwrap_or_default()
}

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
            Purpose::Again { item, .. } => {
                let point = live.exchange.timeline.point(*item);
                !redo.runs && !point.is_some_and(|point| entry.can_start_over(point))
            }
            Purpose::Undo => false,
        });
        if is_in_vain {
            self.leave_redo(session);
        }
        self.save_workspace();
    }

    /// Begins a new conversation with what the agent did not hear, or with what was queued.
    pub(super) fn renew_talk(&mut self, session: &str) {
        self.open(session);
        let is_idle = (self.lives.get(session))
            .is_some_and(|live| live.activity() == Activity::Idle && live.attaching == 0);
        let Some(agent) = self.agent_of(session).filter(|_| is_idle) else {
            return;
        };
        if self.is_closed(session) {
            return;
        }
        let entry = self.workspace.session_mut(session);
        let Some(from) = entry.and_then(Session::renew_talk) else {
            return;
        };
        self.leave_redo(session);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        live.exchange.timeline.forget_points();
        let unheard: Vec<Item> = (live.exchange.timeline.items().iter().skip(from))
            .cloned()
            .collect();
        let messages: Vec<Message> = unheard
            .iter()
            .filter_map(|item| match item {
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
            })
            .collect();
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
        }
    }
}
