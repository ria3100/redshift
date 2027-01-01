// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a session was like before the user archived or snoozed it, to have it so again. What that
//! stopped stays stopped.

use crate::limit::Limit;
use crate::watch::News;
use crate::workspace::{Outcome, Session};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutAway {
    session: String,
    how: How,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum How {
    Archived { at: i64, before: Box<Before> },
    Snoozed { until: i64, before: Option<i64> },
}

/// What archiving a session clears.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a field of the session"
)]
struct Before {
    unarchived: bool,
    snoozed_until: Option<i64>,
    limit: Option<Limit>,
    unseen: Option<Outcome>,
    marked_unread: bool,
    cut_off: bool,
    returned: bool,
    operation_failed: bool,
    news: Option<News>,
}

impl PutAway {
    /// For `session` as it is right before it is archived at `at`.
    pub fn archives(session: &Session, at: i64) -> Self {
        let before = Before {
            unarchived: session.unarchived,
            snoozed_until: session.snoozed_until,
            limit: session.limit,
            unseen: session.unseen,
            marked_unread: session.marked_unread,
            cut_off: session.cut_off,
            returned: session.returned,
            operation_failed: session.operation_failed,
            news: session.watch.as_ref().and_then(|watch| watch.news),
        };
        Self {
            session: session.id.clone(),
            how: How::Archived {
                at,
                before: Box::new(before),
            },
        }
    }

    /// For `session` as it is right before it is snoozed.
    pub fn snoozes(session: &Session, until: i64) -> Self {
        Self {
            session: session.id.clone(),
            how: How::Snoozed {
                until,
                before: session.snoozed_until,
            },
        }
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    /// The session is still as that left it.
    pub fn is_current(&self, session: &Session) -> bool {
        session.id == self.session
            && match &self.how {
                How::Archived { at, before } => {
                    session.archived
                        && session.archived_at == Some(*at)
                        && session.unarchived == before.unarchived
                }
                How::Snoozed { until, .. } => {
                    !session.archived && session.snoozed_until == Some(*until)
                }
            }
    }

    /// Returns whether it was undone: not if the session [is another way](Self::is_current) by now.
    pub fn undo(self, session: &mut Session) -> bool {
        if !self.is_current(session) {
            return false;
        }
        match self.how {
            How::Snoozed { before, .. } => session.snoozed_until = before,
            How::Archived { before, .. } => {
                session.archived = false;
                session.archived_at = None;
                session.snoozed_until = before.snoozed_until;
                session.limit = before.limit;
                session.unseen = before.unseen;
                session.marked_unread = before.marked_unread;
                session.cut_off = before.cut_off;
                session.returned = before.returned;
                session.operation_failed |= before.operation_failed;
                if let Some(watch) = &mut session.watch {
                    watch.news = watch.news.or(before.news);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::limit::Stage;
    use crate::workspace::{Place, Workspace};

    /// With all that the user can lose by archiving it.
    fn session() -> Session {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/shop"));
        let id = workspace.begin(&project, None, Place::Folder, 1).unwrap();
        let mut session = workspace.session(&id).unwrap().clone();
        session.snoozed_until = Some(90);
        session.limit = Some(Limit {
            resets_at: 10,
            stage: Stage::Booked { at: 20 },
            refused: 1,
            for_watch: false,
            frees_queue: true,
        });
        session.unseen = Some(Outcome::Failed);
        session.marked_unread = true;
        (session.cut_off, session.returned) = (true, true);
        session.operation_failed = true;
        session
    }

    #[test]
    fn an_archived_session_is_as_before() {
        for unarchived in [false, true] {
            let mut before = session();
            before.unarchived = unarchived;
            let mut session = before.clone();
            let put_away = PutAway::archives(&session, 5);
            assert!(!put_away.is_current(&session));
            session.archive(5);
            assert_ne!(session, before);
            assert!(put_away.undo(&mut session));
            assert_eq!(session, before);
        }
    }

    #[test]
    fn a_snooze_ends_or_goes_back_to_the_one_before() {
        for until in [None, Some(7)] {
            let mut before = session();
            before.snoozed_until = until;
            let mut session = before.clone();
            let put_away = PutAway::snoozes(&session, 50);
            session.snoozed_until = Some(50);
            // Its agent goes on meanwhile.
            session.unseen = None;
            before.unseen = None;
            assert!(put_away.undo(&mut session));
            assert_eq!(session, before);
        }
    }

    #[test]
    fn what_changed_since_is_left_alone() {
        type Change = fn(&mut Session);
        let archived: [Change; 3] = [
            Session::unarchive,
            |session| session.archived_at = Some(6),
            |session| {
                session.unarchive();
                session.archive(5);
            },
        ];
        let snoozed: [Change; 3] = [
            |session| session.snoozed_until = None,
            |session| session.snoozed_until = Some(51),
            |session| session.archive(5),
        ];
        let begin = |archives: bool| {
            let mut session = session();
            let put_away = if archives {
                let put_away = PutAway::archives(&session, 5);
                session.archive(5);
                put_away
            } else {
                let put_away = PutAway::snoozes(&session, 50);
                session.snoozed_until = Some(50);
                put_away
            };
            (session, put_away)
        };
        for (archives, changes) in [(true, archived), (false, snoozed)] {
            for (index, change) in changes.into_iter().enumerate() {
                let (mut session, put_away) = begin(archives);
                change(&mut session);
                let changed = session.clone();
                assert!(!put_away.undo(&mut session), "{archives} {index}");
                assert_eq!(session, changed);
            }
        }
    }
}
