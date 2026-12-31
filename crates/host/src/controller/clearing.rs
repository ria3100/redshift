// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Deleting the worktrees of sessions that were archived a while ago, one by one and without asking.
//! Whatever is not certain keeps a worktree. A session gets its worktree back when it goes on.

use std::path::{Path, PathBuf};

use redshift_core::clearing::{Cleared, Due, Hindered, Hindrance, is_time};
use redshift_core::operation::{Outcome, Phase};
use redshift_core::saving::Failing;
use redshift_core::store::Saved;
use redshift_core::workspace::{Place, Session, Worktree};
use redshift_os::{after, on_main};

use super::{State, now, refresh_soon, report_error, with, worktree_of};
use crate::leftovers;
use crate::snapshot::activity_of;
use crate::work::{self, Kept, inspect};

/// Seconds after launch, when what the user came for is done.
const FIRST_LOOK: f64 = 30.0;
/// Seconds between asking whether a day has passed: a timer stands still while the Mac sleeps.
const TICK: f64 = 3600.0;
/// Seconds that a cleanup command may take.
const LONG: f64 = 60.0;

/// The worktree that is being deleted.
pub(super) struct Clearing {
    session: String,
    /// Seconds since 1970.
    since: i64,
    /// Sessions to look at after this one.
    then: Vec<String>,
    /// How the worktree was before anything was done.
    before: Kept,
    /// The run that cleans up.
    cleanup: Option<String>,
    /// The cleanup command was done.
    cleaned: bool,
    took_long: bool,
}

pub(super) fn start() {
    after(FIRST_LOOK, tick);
}

fn tick() {
    let begins = with(|state| {
        let begins = !state.agents.settings.keep_worktrees
            && state.clearing.is_none()
            && !state.is_departing()
            && is_time(state.cleared_at, now());
        if begins {
            state.cleared_at = Some(now());
        }
        begins
    });
    if begins == Some(true) {
        put_right();
    }
    after(TICK, tick);
}

/// Before looking for more: gives sessions their worktree back whose deletion was cut off.
fn put_right() {
    let cut_off = with(|state| state.maybe_cut_off()).unwrap_or_default();
    work::spawn(move || {
        leftovers::wait();
        let mended: Vec<_> = cut_off
            .into_iter()
            .filter(|(_, _, cleared)| cleared.worktree.root.exists())
            .filter_map(|(session, project, cleared)| {
                let repository = work::repository(&project)?;
                work::bring_back(&repository, &cleared).ok()?;
                Some((session, cleared))
            })
            .collect();
        on_main(move || {
            let found = with(|state| {
                state.put_back(mended);
                state.may_go()
            });
            next(found.unwrap_or_default());
        });
    });
}

/// Begins with the first that may still go.
fn next(mut sessions: Vec<String>) {
    let begun = with(|state| {
        state.clearing = None;
        if state.is_departing() && !sessions.is_empty() {
            // They are looked for again after that.
            state.cleared_at = None;
            return None;
        }
        while !sessions.is_empty() {
            let id = sessions.remove(0);
            let entry = state.workspace.session(&id);
            if let Some(entry) = entry.filter(|entry| state.due(entry).is_some())
                && let Some(worktree) = worktree_of(&entry.place)
            {
                state.clearing = Some(Clearing {
                    session: id,
                    since: now(),
                    then: sessions,
                    before: Kept::default(),
                    cleanup: None,
                    cleaned: false,
                    took_long: false,
                });
                return Some(worktree);
            }
        }
        None
    });
    refresh_soon();
    if let Some(worktree) = begun.flatten() {
        work::spawn(move || {
            let kept = inspect(worktree);
            on_main(move || looked(kept));
        });
    }
}

/// Goes on with the next one; `why` is what kept this one, if that is to be told.
fn leave(why: Option<Hindrance>) {
    let then = with(|state| {
        let clearing = state.clearing.take()?;
        if let Some(why) = why {
            state.hinder(&clearing.session, why);
        }
        // What the user said meanwhile was kept in the queue.
        let entry = state.workspace.session(&clearing.session);
        if entry.is_some_and(|entry| !entry.queue.is_empty()) {
            state.go_on(&clearing.session);
        }
        Some(clearing.then)
    });
    next(then.flatten().unwrap_or_default());
}

/// Ends the agent that waits there, if the worktree may go as it is.
fn looked(kept: Kept) {
    let ends = with(|state| {
        let session = state.clearing.as_ref()?.session.clone();
        state.fits(&session, &kept)?;
        state.clearing.as_mut()?.before = kept;
        let live = state.lives.get_mut(&session);
        let agent = live.and_then(|live| live.exchange.agent.take());
        Some((session, agent.and_then(crate::agent::Running::force_end)))
    });
    let Some((session, agent)) = ends.flatten() else {
        leave(None);
        return;
    };
    work::spawn(move || {
        let agents: Vec<_> = agent.into_iter().collect();
        let has_ended = crate::rewind::has_ended(&agents, &session);
        on_main(move || if has_ended { clean_up() } else { leave(None) });
    });
}

fn clean_up() {
    let run = with(|state| {
        let session = state.clearing.as_ref()?.session.clone();
        let project = &state.workspace.session(&session)?.project;
        if state.workspace.project(project)?.cleanup.is_empty() {
            return Some(None);
        }
        let run = state.start_cleanup(&session)?;
        state.clearing.as_mut()?.cleanup = Some(run.clone());
        Some(Some(run))
    });
    refresh_soon();
    match run.flatten() {
        Some(Some(run)) => after(LONG, move || stop_long(&run)),
        Some(None) => look_again(),
        None => leave(None),
    }
}

fn stop_long(run: &str) {
    with(|state| {
        let clearing = state.clearing.as_mut()?;
        let cleanup = state.operations.run(run)?;
        if clearing.cleanup.as_deref() == Some(run) && cleanup.is_active() {
            clearing.took_long = true;
            cleanup.stop();
        }
        Some(())
    });
}

/// The run `run` went on; it may be the cleanup that is waited for.
pub(super) fn run_changed(run: &str) {
    let found = with(|state| {
        let clearing = state.clearing.as_mut()?;
        if clearing.cleanup.as_deref() != Some(run) {
            return None;
        }
        let course = state.operations.run(run)?.state().course;
        let is_over = !course.is_active() || course.phase() == Phase::Stuck;
        if is_over {
            clearing.cleanup = None;
            clearing.cleaned = true;
        }
        is_over.then(|| (clearing.took_long, course.outcome()))
    });
    match found.flatten() {
        None => {}
        Some((true, _)) => leave(Some(Hindrance::CleanupTookLong)),
        Some((false, Some(Outcome::Done))) => look_again(),
        Some((false, _)) => leave(Some(Hindrance::CleanupFailed)),
    }
}

/// The cleanup command, or the user in another app, may have changed something.
fn look_again() {
    let worktree = with(|state| {
        let session = &state.clearing.as_ref()?.session;
        worktree_of(&state.workspace.session(session)?.place)
    });
    let Some(worktree) = worktree.flatten() else {
        leave(None);
        return;
    };
    work::spawn(move || {
        let kept = inspect(worktree);
        on_main(move || delete(&kept));
    });
}

/// Saves that the worktree is gone before it goes: what is cut off after that can be put right.
fn delete(kept: &Kept) {
    let looked = with(|state| {
        let clearing = state.clearing.as_ref()?;
        Some((clearing.before == *kept, clearing.cleaned))
    });
    if let Some(Some((false, cleaned))) = looked {
        leave(cleaned.then_some(Hindrance::CleanupChanged));
        return;
    }
    let begun = with(|state| {
        let session = state.clearing.as_ref()?.session.clone();
        let (worktree, branch, head) = state.fits(&session, kept)?;
        let project = &state.workspace.session(&session)?.project;
        let project = state.workspace.project(project)?.path.clone();
        let live = state.lives.get(&session);
        let has_pull = live.is_some_and(|live| live.publish.pull.is_some());
        let cleared = Cleared {
            worktree,
            branch,
            head,
            without_branch: false,
            at: now(),
        };
        let before = {
            let entry = state.workspace.session_mut(&session)?;
            entry.hindered = None;
            entry.setup_owed = false;
            std::mem::replace(&mut entry.place, Place::Cleared(cleared.clone()))
        };
        let saved = state.try_save_workspace();
        let files = [Saved::Workspace];
        state.once_saved(saved, &files, Failing::Drop, move |state, saved| {
            if report_error("save the workspace", saved).is_some() {
                work::spawn(move || {
                    let end = remove(&project, &cleared, !has_pull);
                    on_main(move || deleted(cleared, &end));
                });
                return;
            }
            if let Some(entry) = state.workspace.session_mut(&session) {
                entry.place = before;
            }
            state.save_workspace();
            on_main(|| leave(None));
        });
        Some(())
    });
    if begun.flatten().is_none() {
        leave(None);
    }
    refresh_soon();
}

enum End {
    Gone {
        without_branch: bool,
    },
    /// Git did not delete it, and it is as it was.
    Stays,
    /// Only a part of it is there.
    InPart,
}

fn remove(project: &Path, cleared: &Cleared, drops_branch: bool) -> End {
    let Some(repository) = work::repository(project) else {
        return End::Stays;
    };
    match work::clear(&repository, cleared, drops_branch) {
        Ok(without_branch) => End::Gone { without_branch },
        Err(error) => {
            eprintln!("redshift: could not delete a worktree: {error:?}");
            if work::is_worktree(&cleared.worktree, &cleared.branch) {
                End::Stays
            } else {
                End::InPart
            }
        }
    }
}

fn deleted(cleared: Cleared, end: &End) {
    let hindrance = with(|state| {
        let session = state.clearing.as_ref()?.session.clone();
        let entry = state.workspace.session_mut(&session)?;
        let hindrance = match end {
            End::Gone { without_branch } => {
                entry.place = Place::Cleared(Cleared {
                    without_branch: *without_branch,
                    ..cleared
                });
                None
            }
            End::InPart => None,
            End::Stays => {
                entry.place = Place::Worktree(cleared.worktree);
                entry.setup_owed = true;
                Some(Hindrance::Refused)
            }
        };
        if let Some(live) = state.lives.get_mut(&session) {
            live.note = None;
        }
        state.save_workspace();
        state.read_branches();
        state.read_changes_of(&session);
        hindrance
    });
    leave(hindrance.flatten());
}

impl State {
    pub(super) fn is_clearing(&self, session: &str) -> bool {
        self.clearing_since(session).is_some()
    }

    pub(super) fn clearing_since(&self, session: &str) -> Option<i64> {
        let clearing = self.clearing.as_ref();
        Some(
            clearing
                .filter(|clearing| clearing.session == session)?
                .since,
        )
    }

    pub(super) fn is_cleared(&self, session: &str) -> bool {
        let session = self.workspace.session(session);
        session.is_some_and(|session| matches!(session.place, Place::Cleared(_)))
    }

    /// Sessions without a worktree, with the folder of their project.
    fn maybe_cut_off(&self) -> Vec<(String, PathBuf, Cleared)> {
        let sessions = self.workspace.sessions.iter();
        sessions
            .filter_map(|session| match &session.place {
                Place::Cleared(cleared) => {
                    let project = self.workspace.project(&session.project)?;
                    Some((session.id.clone(), project.path.clone(), cleared.clone()))
                }
                _ => None,
            })
            .collect()
    }

    fn put_back(&mut self, mended: Vec<(String, Cleared)>) {
        let mut changed = false;
        for (id, cleared) in mended {
            let prepares = self.lives.get(&id).is_some_and(super::Live::prepares);
            if let Some(session) = self.workspace.session_mut(&id)
                && !prepares
                && matches!(&session.place, Place::Cleared(now) if *now == cleared)
            {
                session.place = Place::Worktree(cleared.worktree);
                session.setup_owed = true;
                changed = true;
            }
        }
        if changed {
            self.save_workspace();
            self.read_branches();
        }
    }

    fn may_go(&self) -> Vec<String> {
        let sessions = self.workspace.sessions.iter();
        let due = sessions.filter(|session| self.due(session).is_some());
        due.map(|session| session.id.clone()).collect()
    }

    /// In which state the worktree of a session may go now, as far as it is known without looking
    /// at that.
    fn due(&self, session: &Session) -> Option<Due> {
        let around = self.around(&session.id);
        let is_free = !self.agents.settings.keep_worktrees
            && !self.screens.is_shown(&session.id)
            && self.is_at_rest(&session.id)
            && !self.is_rewinding(&session.id)
            && !around.shared
            && !around.leftover
            && !around.pushing;
        let activity = activity_of(&self.lives, &session.id);
        (self.workspace)
            .clearing(session, activity, now())
            .filter(|_| is_free)
    }

    /// The worktree of the session that is being cleared with its branch and commit, if that may
    /// still go and is as it has to be.
    fn fits(&mut self, id: &str, kept: &Kept) -> Option<(Worktree, String, String)> {
        // It is not in the way of itself.
        let clearing = self.clearing.take();
        let session = self.workspace.session(id);
        let due = session.and_then(|session| self.due(session));
        self.clearing = clearing;
        let worktree = worktree_of(&self.workspace.session(id)?.place)?;
        let (branch, head) = committed(due?, &worktree, kept)?;
        Some((worktree, branch, head))
    }

    fn hinder(&mut self, id: &str, why: Hindrance) {
        let Some(session) = self.workspace.session(id) else {
            return;
        };
        let project = self.workspace.project(&session.project);
        let cleanup = project.map(|project| project.cleanup.clone());
        if let Some(session) = self.workspace.session_mut(id)
            && session.archived
        {
            session.hindered = Some(Hindered {
                why,
                at: now(),
                cleanup: cleanup.unwrap_or_default(),
            });
        }
        self.save_workspace();
    }
}

/// The branch and the commit that a worktree is at, if all that is in it can be had again. Not if
/// that could not be told.
fn committed(due: Due, worktree: &Worktree, kept: &Kept) -> Option<(String, String)> {
    let moment = kept.moment.as_ref()?;
    let branch = moment.branch.as_ref()?;
    let is_unused = *branch == worktree.branch && moment.head == worktree.base;
    let fits = kept.loses_nothing() && (due == Due::Committed || is_unused);
    fits.then(|| (branch.clone(), moment.head.clone()))
}

#[cfg(test)]
mod tests {
    use redshift_core::rewind::Moment;
    use redshift_git::Left;

    use super::*;

    fn worktree() -> Worktree {
        Worktree {
            root: "/w/fix".into(),
            folder: "/w/fix".into(),
            branch: "fix".into(),
            base: "b".into(),
            base_branch: None,
        }
    }

    fn kept(files: usize, loose: usize, branch: Option<&str>, head: &str) -> Kept {
        Kept {
            left: Some(Left {
                files,
                branch: None,
                loose,
            }),
            moment: Some(Moment {
                head: head.into(),
                branch: branch.map(str::to_owned),
                index: String::new(),
                tree: String::new(),
                rules: String::new(),
            }),
        }
    }

    #[test]
    fn only_a_worktree_with_nothing_to_lose_goes() {
        let goes = |due, kept: &Kept| committed(due, &worktree(), kept).is_some();
        assert!(goes(Due::Committed, &kept(0, 0, Some("fix"), "c")));
        assert!(goes(Due::Committed, &kept(0, 0, Some("other"), "c")));
        assert!(!goes(Due::Committed, &kept(1, 0, Some("fix"), "c")));
        assert!(!goes(Due::Committed, &kept(0, 1, Some("fix"), "c")));
        assert!(!goes(Due::Committed, &kept(0, 0, None, "c")), "no branch");
        assert!(!goes(Due::Committed, &Kept::default()), "not known");
    }

    #[test]
    fn a_run_that_did_something_waits_longer() {
        let goes = |kept: &Kept| committed(Due::Unused, &worktree(), kept).is_some();
        assert!(goes(&kept(0, 0, Some("fix"), "b")));
        assert!(!goes(&kept(0, 0, Some("fix"), "c")));
        assert!(!goes(&kept(0, 0, Some("other"), "b")));
    }
}
