// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! When the worktree of a session is deleted by itself, and what is kept to make it again.

use serde::{Deserialize, Serialize};

use crate::workspace::{Activity, Place, Session, Workspace, Worktree};

const DAY: i64 = 24 * 3600;
/// How long a session is archived before its worktree goes.
const PATIENCE: i64 = 14 * DAY;
/// The same for a schedule's run that did nothing in its worktree.
const PATIENCE_WITH_RUNS: i64 = DAY;
/// Until it is tried again after something kept a worktree.
const RETRY: i64 = 14 * DAY;
/// Between two looks for worktrees that can go.
const INTERVAL: i64 = DAY;

/// A worktree that was deleted and is made again when the session goes on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cleared {
    /// As it was. Its folder is made again at the same path: agents find a conversation by that.
    pub worktree: Worktree,
    /// The branch that was checked out.
    pub branch: String,
    /// The commit that the branch was at.
    pub head: String,
    /// The branch was deleted too, as nothing came of it.
    pub without_branch: bool,
    /// Seconds since 1970.
    pub at: i64,
}

impl Cleared {
    /// The branch was made with the worktree and nothing was committed to it, so it can be made
    /// again.
    pub fn is_unused(&self) -> bool {
        self.branch == self.worktree.branch && self.head == self.worktree.base
    }
}

/// Why a worktree that could have gone is still there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hindrance {
    CleanupFailed,
    CleanupTookLong,
    /// The cleanup command changed files that Git knows.
    CleanupChanged,
    /// Git did not delete it.
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hindered {
    pub why: Hindrance,
    /// Seconds since 1970.
    pub at: i64,
    /// The project's cleanup command then.
    pub cleanup: String,
}

/// Which worktrees may go by now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// One in which there is nothing that is not committed.
    Committed,
    /// Only one that is as it was made.
    Unused,
}

/// Whether it is time to look, `last` being the last time.
pub fn is_time(last: Option<i64>, now: i64) -> bool {
    last.is_none_or(|last| !(last..last + INTERVAL).contains(&now))
}

impl Session {
    /// Which state of its worktree lets that go, as far as time tells.
    fn due(&self, now: i64) -> Option<Due> {
        let archived = now - self.archived_at.filter(|_| self.archived)?;
        if archived >= PATIENCE {
            Some(Due::Committed)
        } else if self.schedule.is_some() && archived >= PATIENCE_WITH_RUNS {
            Some(Due::Unused)
        } else {
            None
        }
    }

    /// Something kept its worktree a while ago, and would again.
    fn is_hindered(&self, cleanup: &str, now: i64) -> bool {
        self.hindered.as_ref().is_some_and(|hindered| {
            hindered.cleanup == cleanup && (hindered.at..hindered.at + RETRY).contains(&now)
        })
    }
}

impl Workspace {
    /// The command that cleans up the session's worktree, to be run now. Whatever comes of it, a
    /// worktree that stays has to be set up again. `None` if the project has no such command.
    pub fn begin_cleanup(&mut self, session: &str) -> Option<String> {
        let project = &self.session(session)?.project;
        let command = self.project(project)?.cleanup.clone();
        if command.is_empty() {
            return None;
        }
        self.session_mut(session)?.setup_owed = true;
        Some(command)
    }

    /// The worktrees that were deleted and may be made again.
    pub fn cleared(&self) -> impl Iterator<Item = &Cleared> {
        self.sessions
            .iter()
            .filter_map(|session| match &session.place {
                Place::Cleared(cleared) => Some(cleared),
                _ => None,
            })
    }

    /// Counts from `now` for archived sessions of which it is not known since when they are, or that
    /// are said to be since a time to come. Returns whether there were any.
    pub fn date_archived(&mut self, now: i64) -> bool {
        let mut changed = false;
        for session in self.sessions.iter_mut().filter(|session| session.archived) {
            if session.archived_at.is_none_or(|at| at > now) {
                session.archived_at = Some(now);
                changed = true;
            }
        }
        changed
    }

    /// Whether the worktree of a session may go, and in which state, as far as the session tells.
    pub fn clearing(&self, session: &Session, activity: Activity, now: i64) -> Option<Due> {
        session
            .due(now)
            .filter(|_| self.can_be_tidied(session, activity) && self.can_be_cleared(session, now))
    }

    /// The same if its schedule has as many worktrees as it may have. The user may not have seen
    /// what came of the run: the conversation stays, and still counts as new.
    pub fn making_room(&self, session: &Session, activity: Activity, now: i64) -> Option<Due> {
        let may_go = session.schedule.is_some()
            && session.is_at_an_end(activity)
            && self.can_be_cleared(session, now);
        may_go.then_some(Due::Unused)
    }

    fn can_be_cleared(&self, session: &Session, now: i64) -> bool {
        let project = self.project(&session.project);
        matches!(session.place, Place::Worktree(_))
            && session.snoozed_until.is_none()
            && project.is_some_and(|project| !session.is_hindered(&project.cleanup, now))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::limit::{Limit, Stage};
    use crate::queue::Queued;
    use crate::workspace::Outcome;

    const NOW: i64 = 1000 * DAY;

    fn workspace() -> Workspace {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/shop"));
        let id = workspace.begin(&project, None, Place::Folder, 0).unwrap();
        let session = workspace.session_mut(&id).unwrap();
        "Work".clone_into(&mut session.title);
        session.place = Place::Worktree(worktree());
        workspace
    }

    fn worktree() -> Worktree {
        Worktree {
            root: "/w/fix".into(),
            folder: "/w/fix/app".into(),
            branch: "fix".into(),
            base: "b".into(),
            base_branch: None,
        }
    }

    fn due(workspace: &Workspace, now: i64) -> Option<Due> {
        workspace.clearing(&workspace.sessions[0], Activity::Idle, now)
    }

    #[test]
    fn a_worktree_goes_two_weeks_after_its_session_was_archived() {
        let mut workspace = workspace();
        assert_eq!(due(&workspace, NOW + PATIENCE), None, "not archived");
        workspace.sessions[0].archive(NOW);
        assert_eq!(due(&workspace, NOW + PATIENCE - 1), None);
        assert_eq!(due(&workspace, NOW + PATIENCE), Some(Due::Committed));
        workspace.sessions[0].bring_back();
        workspace.sessions[0].archive(NOW + DAY);
        assert_eq!(due(&workspace, NOW + PATIENCE), None, "counted anew");
        workspace.sessions[0].place = Place::Folder;
        assert_eq!(due(&workspace, NOW + 9 * PATIENCE), None, "the project's");
    }

    #[test]
    fn one_of_a_schedule_goes_after_a_day_if_it_was_not_used() {
        let mut workspace = workspace();
        workspace.sessions[0].schedule = Some("k".into());
        workspace.sessions[0].archive(NOW);
        assert_eq!(due(&workspace, NOW + DAY - 1), None);
        assert_eq!(due(&workspace, NOW + DAY), Some(Due::Unused));
        assert_eq!(due(&workspace, NOW + PATIENCE), Some(Due::Committed));
    }

    #[test]
    fn a_run_nobody_looked_at_makes_room_if_it_is_at_an_end() {
        let mut workspace = workspace();
        let goes = |workspace: &Workspace, activity| {
            workspace.making_room(&workspace.sessions[0], activity, NOW)
        };
        assert_eq!(goes(&workspace, Activity::Idle), None, "the user's own");
        let session = &mut workspace.sessions[0];
        session.schedule = Some("k".into());
        session.unseen = Some(Outcome::Done);
        assert_eq!(goes(&workspace, Activity::Idle), Some(Due::Unused));
        assert_eq!(due(&workspace, NOW), None, "only to make room");
        for activity in [Activity::Working, Activity::NeedsApproval] {
            assert_eq!(goes(&workspace, activity), None);
        }
        let keeps = |change: fn(&mut Session)| {
            let mut workspace = workspace.clone();
            change(&mut workspace.sessions[0]);
            goes(&workspace, Activity::Idle).is_none()
        };
        assert!(keeps(|session| session.cut_off = true));
        assert!(keeps(|session| session.snoozed_until = Some(NOW + DAY)));
        assert!(keeps(|session| session.place = Place::Folder));
        assert!(keeps(|session| {
            session.limit = Some(Limit {
                resets_at: NOW,
                stage: Stage::Asks,
                refused: 0,
                for_watch: false,
                frees_queue: false,
            });
        }));
        assert!(keeps(|session| {
            session.hindered = Some(Hindered {
                why: Hindrance::CleanupFailed,
                at: NOW,
                cleanup: String::new(),
            });
        }));
        workspace.sessions[0].archive(NOW);
        assert_eq!(goes(&workspace, Activity::Idle), Some(Due::Unused));
    }

    #[test]
    fn what_was_archived_before_counts_from_now() {
        let mut workspace = workspace();
        workspace.sessions[0].archived = true;
        assert_eq!(due(&workspace, NOW), None);
        assert!(workspace.date_archived(NOW));
        assert!(!workspace.date_archived(NOW + 1), "only once");
        assert_eq!(workspace.sessions[0].archived_at, Some(NOW));
        assert!(workspace.date_archived(NOW - DAY), "the clock was set back");
        assert_eq!(workspace.sessions[0].archived_at, Some(NOW - DAY));
    }

    #[test]
    fn a_session_that_is_in_use_keeps_its_worktree() {
        let mut workspace = workspace();
        workspace.sessions[0].archive(NOW);
        let later = NOW + PATIENCE;
        let works = workspace.clearing(&workspace.sessions[0], Activity::Working, later);
        assert_eq!(works, None);
        let mut queued = workspace.clone();
        queued.sessions[0].queue.push(Queued {
            id: "q".into(),
            text: "Go on".into(),
            mentions: Vec::new(),
            attachments: Vec::new(),
            quotes: None,
            asks: None,
        });
        assert_eq!(due(&queued, later), None);
    }

    #[test]
    fn what_kept_a_worktree_is_not_tried_every_day() {
        let mut workspace = workspace();
        workspace.sessions[0].archive(NOW);
        let later = NOW + PATIENCE;
        workspace.sessions[0].hindered = Some(Hindered {
            why: Hindrance::CleanupFailed,
            at: later,
            cleanup: String::new(),
        });
        assert_eq!(due(&workspace, later + DAY), None);
        assert_eq!(due(&workspace, later + RETRY), Some(Due::Committed));
        "make clean".clone_into(&mut workspace.projects[0].cleanup);
        assert_eq!(
            due(&workspace, later + DAY),
            Some(Due::Committed),
            "another command"
        );
        workspace.sessions[0].bring_back();
        assert_eq!(workspace.sessions[0].hindered, None);
    }

    #[test]
    fn a_worktree_that_was_cleaned_up_is_set_up_again() {
        let mut workspace = workspace();
        let id = workspace.sessions[0].id.clone();
        assert_eq!(workspace.begin_cleanup(&id), None);
        assert!(!workspace.sessions[0].setup_owed, "nothing was run");
        "make clean".clone_into(&mut workspace.projects[0].cleanup);
        assert_eq!(workspace.begin_cleanup(&id).as_deref(), Some("make clean"));
        let saved = serde_json::to_string(&workspace).unwrap();
        let read: Workspace = serde_json::from_str(&saved).unwrap();
        assert!(read.sessions[0].setup_owed, "also after a restart");
    }

    #[test]
    fn worktrees_are_looked_for_once_a_day() {
        assert!(is_time(None, NOW));
        assert!(!is_time(Some(NOW), NOW + DAY - 1));
        assert!(is_time(Some(NOW), NOW + DAY));
        assert!(is_time(Some(NOW), NOW - 1), "the clock was set back");
    }

    #[test]
    fn a_worktree_that_is_gone_is_no_folder_to_work_in() {
        let mut workspace = workspace();
        workspace.sessions[0].place = Place::Cleared(Cleared {
            worktree: worktree(),
            branch: "fix".into(),
            head: "h".into(),
            without_branch: false,
            at: NOW,
        });
        let session = &workspace.sessions[0];
        assert_eq!(workspace.folder_of(session), None);
        assert_eq!(workspace.ground_of(session), None);
        assert!(!session.place.is_open());
        let saved = serde_json::to_string(&workspace).unwrap();
        assert_eq!(
            serde_json::from_str::<Workspace>(&saved).unwrap(),
            workspace
        );
    }
}
