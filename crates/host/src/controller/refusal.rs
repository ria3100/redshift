// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Why an action from a screen is not done. Screens offer only what can be done, so this happens
//! when things changed while the action was on its way.

use redshift_core::log;
use redshift_protocol::contract::Action;
use redshift_protocol::message::{Refusal, Revision, ToScreen};

use super::draft::{give_back, send};
use super::merge::method_of;
use super::reply::place_of;
use super::{ScreenId, State, perform, with};

/// Does what the user did on a screen, or tells the screen why not. With `sent` it leaves its field,
/// where the screen puts it back if it is refused.
pub fn act(at: ScreenId, number: u32, action: Action, sent: Option<&Revision>) {
    if with(|state| state.allows(at, number, &action)) != Some(true) {
        return;
    }
    if let Some(sent) = sent {
        send(at, action, sent);
        return;
    }
    with(|state| state.acting = number);
    perform(at, action);
    with(|state| state.acting = 0);
}

/// [`give_back`], unless nobody here knows what the action sends.
pub fn take_back(at: ScreenId, number: u32, action: Action, sent: &Revision) {
    if action != Action::Unknown || with(|state| state.allows(at, number, &action)) == Some(true) {
        give_back(at, action, sent);
    }
}

impl State {
    /// If not, the screen is told why.
    fn allows(&mut self, at: ScreenId, number: u32, action: &Action) -> bool {
        let why = self.refusal(at, action);
        if let Some(why) = why {
            log::refused(
                "an action",
                Some(why.word()),
                format_args!("a screen: {why:?}"),
            );
            self.send_to(at, ToScreen::Refused { number, why });
        }
        why.is_none()
    }

    pub(super) fn refusal(&self, at: ScreenId, action: &Action) -> Option<Refusal> {
        match action {
            Action::Unknown => Some(Refusal::Unknown),
            action if at.is_far() && is_only_for_this_mac(action) => Some(Refusal::Elsewhere),
            Action::Decide {
                session,
                errand,
                approval,
                ..
            } => {
                let talk = self.talk_of(session, errand.clone());
                let exchange = self.exchange(session, talk.as_deref());
                if !exchange.is_some_and(|it| it.approvals.iter().any(|one| one.id == *approval)) {
                    Some(Refusal::Gone)
                } else if !self.has_seen(at, session, errand.as_deref(), approval) {
                    Some(Refusal::NotShown)
                } else {
                    None
                }
            }
            Action::SendQueued { session, id, .. } => self
                .without_queued(session, id)
                .or_else(|| busy_unless(self.can_send_queued(session))),
            Action::Bring { session, .. } => self.without_session(session),
            Action::EditQueued { session, id } if self.is_held_back(session, id) => None,
            Action::EditQueued { session, id } | Action::RemoveQueued { session, id } => {
                self.without_queued(session, id)
            }
            Action::QuoteTalk { session, talk } => self.without_quote(session, talk),
            Action::ShowAttachment { .. } | Action::ShowFile { .. } => {
                self.file_to_show(action)?.err()
            }
            Action::DeleteSession { session } => self
                .without_session(session)
                .or_else(|| busy_unless(self.can_delete(session))),
            Action::Snooze { session, .. } => self
                .without_session(session)
                .or_else(|| busy_unless(self.can_snooze(session))),
            Action::DoToSessions { sessions, what } => {
                let is_gone = |session: &String| self.workspace.session(session).is_none();
                if sessions.iter().all(is_gone) {
                    return Some(Refusal::Gone);
                }
                busy_unless(sessions.iter().any(|session| self.can(session, what)))
            }
            Action::BeginUndo { session } => self
                .without_session(session)
                .or_else(|| busy_unless(!self.is_rewinding(session) && !self.is_removing(session))),
            Action::MergePull {
                session,
                number,
                method,
            } => self
                .without_session(session)
                .or_else(|| busy_unless(self.can_merge(session, *number, method_of(*method)))),
            Action::EndDraft { session, number } => self
                .without_session(session)
                .or_else(|| busy_unless(self.can_end_draft(session, *number))),
            Action::RerunCheck {
                session,
                number,
                page,
            } => self
                .without_session(session)
                .or_else(|| busy_unless(self.can_rerun(session, *number, page))),
            Action::PostToPull {
                session,
                number,
                to,
                text,
            } => self
                .without_session(session)
                .or_else(|| self.without_post(session, *number, &place_of(to.clone()), text)),
            Action::SettleTalk {
                session,
                number,
                talk,
                resolved,
            } => self
                .without_session(session)
                .or_else(|| self.without_settling(session, *number, talk, *resolved)),
            _ => None,
        }
    }

    fn without_session(&self, session: &str) -> Option<Refusal> {
        let is_gone = self.workspace.session(session).is_none();
        is_gone.then_some(Refusal::Gone)
    }

    fn without_queued(&self, session: &str, id: &str) -> Option<Refusal> {
        let session = self.workspace.session(session);
        let is_there = session.is_some_and(|it| it.queue.items().iter().any(|item| item.id == id));
        (!is_there).then_some(Refusal::Gone)
    }
}

fn busy_unless(can: bool) -> Option<Refusal> {
    (!can).then_some(Refusal::Busy)
}

/// Whether the action only works on the Mac that the host runs on, such as one that chooses or shows
/// files.
fn is_only_for_this_mac(action: &Action) -> bool {
    matches!(
        action,
        Action::AddProject
            | Action::ChooseProjectFolder { .. }
            | Action::ChooseFiles { .. }
            | Action::Attach { .. }
            | Action::ShowAttachment { .. }
            | Action::ShowFile { .. }
            | Action::RevealProject { .. }
            | Action::RevealSession { .. }
            | Action::RevealBot { .. }
            | Action::OpenLoginItems
    )
}

#[cfg(test)]
mod tests {
    use redshift_core::queue::Queued;
    use redshift_core::rewind::Halfway;
    use redshift_protocol::contract::SnoozeUntil;

    use super::super::testing::with_sessions;
    use super::*;

    const AT: ScreenId = ScreenId::WINDOW;

    #[test]
    fn what_cannot_be_done_is_refused_with_the_reason() {
        let (mut state, data) = with_sessions();
        let queue = &mut state.workspace.session_mut("a").unwrap().queue;
        queue.push(Queued {
            id: "q".into(),
            text: "next".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        });
        let remove = |session: &str, id: &str| Action::RemoveQueued {
            session: session.into(),
            id: id.into(),
        };
        let snooze = |session: &str| Action::Snooze {
            session: session.into(),
            until: SnoozeUntil::Hour,
        };
        let delete = |session: &str| Action::DeleteSession {
            session: session.into(),
        };
        let send = Action::SendQueued {
            session: "a".into(),
            id: "q".into(),
            denies: Vec::new(),
        };
        for (action, why) in [
            (Action::Unknown, Some(Refusal::Unknown)),
            (Action::NextWaiting, None),
            (remove("a", "q"), None),
            (remove("a", "p"), Some(Refusal::Gone)),
            (remove("z", "q"), Some(Refusal::Gone)),
            (snooze("z"), Some(Refusal::Gone)),
            (delete("z"), Some(Refusal::Gone)),
            (delete("a"), None),
            (send.clone(), None),
        ] {
            assert_eq!(state.refusal(AT, &action), why, "{action:?}");
        }
        // It cannot hear anything until the user said what to do about that.
        let entry = state.workspace.session_mut("a").unwrap();
        entry.halfway = Some(Halfway::Unreadable);
        assert_eq!(state.refusal(AT, &send), Some(Refusal::Busy));
        std::fs::remove_dir_all(data).unwrap();
    }
}
