// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Deleting sessions and removing projects: what runs there is stopped, the project's cleanup
//! command runs in each worktree that goes, and only then the worktrees and the sessions go. Until
//! that nothing is lost, and the user can still leave it.

use std::path::Path;

use redshift_core::id::new_id;
use redshift_core::operation::Outcome;
use redshift_core::output::Output;
use redshift_core::schedule::Schedule;
use redshift_core::text::visible;
use redshift_core::workspace::{Session, Worktree};
use redshift_git::Left;

use objc2::MainThreadMarker;

use super::bots::with_schedules;
use super::operation::result;
use super::screen::ScreenId;
use super::{State, now, refresh_soon, with, worktree_of};
use crate::cocoa::{Choice, after, choose, confirm, on_main, tell};
use crate::snapshot::activity_of;
use crate::work::{self, Kept, inspect};

/// Seconds after which the user is asked whether to wait longer for a cleanup command.
const LONG: f64 = 60.0;
/// Lines of its output that the question shows.
const SHOWN_LINES: usize = 200;

#[derive(Clone, PartialEq, Eq)]
enum Subject {
    Session(String),
    Project(String),
}

/// A removal that the user agreed to and that is not done yet.
pub(super) struct Removal {
    id: String,
    subject: Subject,
    /// Seconds since 1970.
    since: i64,
    /// What the user was told would be lost.
    shown: Kept,
    /// Sessions that go one by one after this one.
    then: Vec<(String, Kept)>,
    /// Sessions whose worktree still has to be cleaned up.
    rest: Vec<String>,
    /// The run that does so now.
    cleanup: Option<String>,
    /// The user is being asked about it.
    asks: bool,
    /// The user said to go on whatever comes of it.
    goes_on: bool,
}

impl State {
    pub(super) fn is_removing(&self, session: &str) -> bool {
        self.removing_since(session).is_some()
    }

    /// Since when the session, or only its worktree, is being deleted.
    pub(super) fn removing_since(&self, session: &str) -> Option<i64> {
        if let Some(since) = self.clearing_since(session) {
            return Some(since);
        }
        let project = self.workspace.session(session).map(|entry| &entry.project);
        let removal = self
            .removals
            .iter()
            .find(|removal| match &removal.subject {
                Subject::Session(id) => id == session,
                Subject::Project(id) => Some(id) == project,
            })?;
        Some(removal.since)
    }

    /// Whether a session of a schedule may be deleted with the others.
    pub(super) fn can_tidy(&self, session: &Session) -> bool {
        self.workspace
            .can_be_tidied(session, activity_of(&self.lives, &session.id))
            && !self.screens.is_shown(&session.id)
            && self.is_at_rest(&session.id)
    }

    /// Whether nothing goes on in a session, and the user prepares nothing there.
    pub(super) fn is_at_rest(&self, id: &str) -> bool {
        self.lives.get(id).is_none_or(|live| {
            live.preparing.is_none()
                && live.redo.is_none()
                && !live.judges
                && live.attachments.is_empty()
                && live.attaching == 0
                && live.unheard.is_empty()
        }) && !self.screens.is_drafted(id)
            && !self.operations.of(id).any(|entry| entry.run.is_active())
            && !self.is_removing(id)
    }

    fn removal(&mut self, id: &str) -> Option<&mut Removal> {
        self.removals.iter_mut().find(|removal| removal.id == id)
    }

    /// The sessions that go, with their worktrees.
    fn going(&self, subject: &Subject) -> Vec<(String, Option<Worktree>)> {
        let sessions = self.workspace.sessions.iter();
        sessions
            .filter(|session| match subject {
                Subject::Session(id) => session.id == *id,
                Subject::Project(id) => session.project == *id,
            })
            .map(|session| (session.id.clone(), worktree_of(&session.place)))
            .collect()
    }
}

pub(super) fn remove_project(project: &str) {
    let Some(Some((name, sessions))) = with(|state| {
        let name = state.workspace.project(project)?.name.clone();
        let sessions: Vec<_> = state.workspace.sessions_of(project).collect();
        let is_busy = |id: &str| state.is_rewinding(id) || state.is_removing(id);
        let is_free = !sessions.iter().any(|session| is_busy(&session.id));
        is_free.then_some((name, sessions.len()))
    }) else {
        return;
    };
    let is_its = |schedule: &Schedule| schedule.plan.project == project;
    let schedules = with(|state| state.count_schedules(is_its)).unwrap_or_default();
    let sure = (sessions == 0 && schedules == 0)
        || MainThreadMarker::new().is_some_and(|mtm| {
            let message = tr!("dialog-remove-project-message", count = sessions);
            confirm(
                mtm,
                &tr!("dialog-remove-project-title", name = name),
                &with_schedules(message, is_its),
                &tr!("dialog-remove-project-button"),
            )
        });
    if sure {
        begin(
            Subject::Project(project.to_owned()),
            Kept::default(),
            Vec::new(),
        );
    }
}

/// Looks at the session's worktree first, to say what would be lost.
pub(super) fn delete_session(session: &str) {
    let place = with(|state| {
        let is_busy = state.is_rewinding(session) || state.is_removing(session);
        let entry = state.workspace.session(session).filter(|_| !is_busy)?;
        Some(worktree_of(&entry.place))
    });
    let Some(worktree) = place.flatten() else {
        return;
    };
    let session = session.to_owned();
    let Some(worktree) = worktree else {
        delete_after_asking(&session, None);
        return;
    };
    work::spawn(move || {
        let kept = inspect(worktree);
        on_main(move || delete_after_asking(&session, Some(kept)));
    });
}

fn delete_after_asking(session: &str, worktree: Option<Kept>) {
    let (Some(Some(title)), Some(mtm)) = (
        with(|state| Some(state.workspace.session(session)?.title.clone())),
        MainThreadMarker::new(),
    ) else {
        return;
    };
    let message = match &worktree {
        None => tr!("dialog-delete-session-message"),
        Some(kept) => losses(tr!("dialog-delete-worktree-message"), kept.left.as_ref()),
    };
    // Nothing is lost with a session that nothing was said in.
    let sure = title.is_empty()
        || confirm(
            mtm,
            &tr!("dialog-delete-session-title", title = title),
            &message,
            &tr!("dialog-delete-button"),
        );
    if sure {
        let subject = Subject::Session(session.to_owned());
        begin(subject, worktree.unwrap_or_default(), Vec::new());
    }
}

/// `intro`, and what goes with a worktree.
fn losses(intro: String, left: Option<&Left>) -> String {
    let mut parts = vec![intro];
    if let Some(left) = left {
        if left.files > 0 {
            parts.push(tr!("dialog-delete-worktree-files", count = left.files));
        }
        if let Some(branch) = &left.branch {
            parts.push(tr!(
                "dialog-delete-worktree-commits",
                branch = branch.clone()
            ));
        }
        if left.loose > 0 {
            parts.push(tr!("dialog-delete-worktree-loose", count = left.loose));
        }
    }
    parts.join("\n\n")
}

/// Stops all that runs there and waits for its end.
fn begin(subject: Subject, shown: Kept, then: Vec<(String, Kept)>) {
    let id = new_id();
    let begun = with(|state| {
        let going = state.going(&subject);
        let is_busy = |id: &String| state.is_rewinding(id) || state.is_removing(id);
        if going.iter().any(|(session, _)| is_busy(session)) {
            return None;
        }
        let (mut agents, mut runs) = (Vec::new(), Vec::new());
        for (session, _) in &going {
            agents.push((session.clone(), state.halt(session)));
            runs.extend(state.stop_operations(session));
        }
        let looks = matches!(subject, Subject::Project(_));
        state.removals.push(Removal {
            id: id.clone(),
            subject,
            since: now(),
            shown,
            then,
            rest: Vec::new(),
            cleanup: None,
            asks: false,
            goes_on: false,
        });
        Some((going, agents, runs, looks))
    });
    refresh_soon();
    let Some((going, agents, runs, looks)) = begun.flatten() else {
        return;
    };
    work::spawn(move || {
        let has_ended = agents
            .iter()
            .all(|(session, agents)| crate::rewind::has_ended(agents, session))
            && runs.iter().all(crate::operation::Run::wait);
        let rest = going.into_iter().filter_map(|(session, worktree)| {
            let worktree = worktree.filter(|worktree| worktree.folder.is_dir())?;
            // Those of a project that have changes stay, as the user was told.
            let goes = !looks || inspect(worktree).left.is_some_and(|left| left.files == 0);
            goes.then_some(session)
        });
        let rest = if has_ended {
            rest.collect()
        } else {
            Vec::new()
        };
        on_main(move || {
            if has_ended {
                with(|state| {
                    if let Some(removal) = state.removal(&id) {
                        removal.rest = rest;
                    }
                });
                go_on(&id);
            } else {
                leave(&id, Some(tr!("removal-not-stopped")));
            }
        });
    });
}

/// Nothing is removed; `problem` says why if it was not the user who left it.
fn leave(id: &str, problem: Option<String>) {
    let was_there = with(|state| {
        let before = state.removals.len();
        state.removals.retain(|removal| removal.id != id);
        state.removals.len() < before
    });
    refresh_soon();
    if was_there == Some(true)
        && let (Some(problem), Some(mtm)) = (problem, MainThreadMarker::new())
    {
        tell(mtm, &tr!("removal-left-title"), &problem);
    }
}

/// Cleans up the next worktree, or removes all if there is none.
fn go_on(id: &str) {
    let next = with(|state| {
        let rest = &mut state.removal(id)?.rest;
        let next = (!rest.is_empty()).then(|| rest.remove(0));
        let Some(session) = next else {
            return Some(None);
        };
        let project = &state.workspace.session(&session)?.project;
        if state.workspace.project(project)?.cleanup.is_empty() {
            return Some(None);
        }
        let run = state.start_cleanup(&session)?;
        let removal = state.removal(id)?;
        removal.goes_on = false;
        removal.cleanup = Some(run.clone());
        let is_seen = state.screens.selected(ScreenId::WINDOW) == Some(&*session);
        Some(Some((run, is_seen)))
    });
    refresh_soon();
    match next.flatten() {
        Some(Some((run, is_seen))) => {
            if is_seen {
                crate::app::show_output();
            }
            ask_later(id.to_owned(), run);
        }
        Some(None) => finish(id),
        None => leave(id, None),
    }
}

fn ask_later(id: String, run: String) {
    after(LONG, move || {
        let waits = with(|state| {
            let runs = state.operations.run(&run)?.is_active();
            let removal = state.removal(&id)?;
            Some(runs && !removal.goes_on && removal.cleanup.as_ref() == Some(&run))
        });
        if waits.flatten() == Some(true) {
            ask(&id, &run);
        }
    });
}

/// The run `run` went on; it may be the cleanup that a removal waits for.
pub(super) fn run_changed(run: &str) {
    let found = with(|state| {
        let removal = (state.removals.iter())
            .find(|removal| removal.cleanup.as_deref() == Some(run) && !removal.asks)?;
        let (id, goes_on) = (removal.id.clone(), removal.goes_on);
        let course = state.operations.run(run)?.state().course;
        Some((id, goes_on, course))
    });
    let Some((id, goes_on, course)) = found.flatten() else {
        return;
    };
    if course.phase() == redshift_core::operation::Phase::Stuck {
        leave(&id, Some(tr!("removal-not-stopped")));
    } else if course.is_active() {
        // Its end is still to come.
    } else if goes_on || course.outcome() == Some(Outcome::Done) {
        cleaned_up(&id);
    } else {
        ask(&id, run);
    }
}

fn cleaned_up(id: &str) {
    with(|state| {
        if let Some(removal) = state.removal(id) {
            removal.cleanup = None;
        }
    });
    go_on(id);
}

/// Asks what to do about a cleanup command that failed, or takes long.
fn ask(id: &str, run: &str) {
    let found = with(|state| {
        let (runs, result, output) = {
            let state = state.operations.run(run)?.state();
            let result = result(&state).unwrap_or_default();
            (state.course.is_active(), result, end_of(&state.output))
        };
        state.removal(id)?.asks = true;
        Some((runs, result, output))
    });
    let (Some((runs, result, output)), Some(mtm)) = (found.flatten(), MainThreadMarker::new())
    else {
        return;
    };
    let leave_it = Choice::Safe(tr!("removal-leave"));
    let go_on_anyway = Choice::Destructive(tr!("removal-go-on"));
    let (title, message, choices) = if runs {
        (
            tr!("removal-long-title"),
            tr!("removal-long-message"),
            vec![Choice::Safe(tr!("removal-wait")), go_on_anyway, leave_it],
        )
    } else {
        (
            tr!("removal-failed-title"),
            tr!("removal-failed-message", result = result),
            vec![leave_it, go_on_anyway],
        )
    };
    let chosen = choose(mtm, &title, &message, &output, &choices);
    let is_active = with(|state| {
        let is_active = state.operations.run(run)?.is_active();
        state.removal(id)?.asks = false;
        Some(is_active)
    });
    let Some(is_active) = is_active.flatten() else {
        return;
    };
    let stop = |goes_on| {
        with(|state| {
            if let Some(run) = state.operations.run(run) {
                run.stop();
            }
            if let Some(removal) = state.removal(id) {
                removal.goes_on = goes_on;
            }
        });
    };
    match (chosen, runs) {
        (1, _) if is_active => stop(true),
        (1, _) => cleaned_up(id),
        (0, true) if is_active => ask_later(id.to_owned(), run.to_owned()),
        // It ended while the user was asked.
        (0, true) => run_changed(run),
        _ => {
            if is_active {
                stop(false);
            }
            leave(id, None);
        }
    }
}

/// Whether all that was done in a worktree is on a branch. Not if that could not be told.
fn has_no_changes(left: Option<&Left>) -> bool {
    left.is_some_and(|left| left.files == 0 && left.loose == 0)
}

/// Deletes the sessions of a schedule that have no changes left in their worktree, if the user agrees.
pub(super) fn tidy(schedule: &str) {
    let found = with(|state| {
        let sessions = state.workspace.worktrees_of(schedule);
        let free = sessions.filter(|session| state.can_tidy(session));
        free.filter_map(|session| Some((session.id.clone(), worktree_of(&session.place)?)))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    work::spawn(move || {
        let looked = found
            .into_iter()
            .map(|(session, worktree)| (session, inspect(worktree)));
        let goes: Vec<_> = looked
            .filter(|(_, kept)| has_no_changes(kept.left.as_ref()))
            .collect();
        on_main(move || tidy_after_asking(goes));
    });
}

fn tidy_after_asking(goes: Vec<(String, Kept)>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if goes.is_empty() {
        tell(
            mtm,
            &tr!("schedules-tidy-none-title"),
            &tr!("schedules-tidy-none"),
        );
    } else if confirm(
        mtm,
        &tr!("schedules-tidy-title", count = goes.len()),
        &tr!("schedules-tidy-message"),
        &tr!("dialog-delete-button"),
    ) {
        tidy_next(goes);
    }
}

/// Begins with the first that may still go.
fn tidy_next(mut goes: Vec<(String, Kept)>) {
    while !goes.is_empty() {
        let (session, kept) = goes.remove(0);
        let may_go = with(|state| {
            let entry = state.workspace.session(&session);
            entry.is_some_and(|entry| state.can_tidy(entry))
        });
        if may_go == Some(true) {
            begin(Subject::Session(session), kept, goes);
            return;
        }
    }
    with(State::examine_schedules);
}

fn end_of(output: &Output) -> String {
    let lines = output.lines_from(output.end().saturating_sub(SHOWN_LINES as u64));
    lines.join("\n")
}

/// Removes all, after a last look at a session's worktree: it may not be as the user was told.
fn finish(id: &str) {
    let subject = with(|state| Some(state.removal(id)?.subject.clone())).flatten();
    let going = with(|state| state.going(subject.as_ref()?).pop()).flatten();
    let then = with(|state| Some(std::mem::take(&mut state.removal(id)?.then)));
    let then = then.flatten().unwrap_or_default();
    match (subject, going) {
        (Some(Subject::Project(project)), _) => {
            leave(id, None);
            drop_project(&project);
        }
        (Some(Subject::Session(_)), Some((session, Some(worktree)))) => {
            let id = id.to_owned();
            work::spawn(move || {
                let kept = inspect(worktree);
                on_main(move || {
                    delete_unless_changed(&id, &session, &kept);
                    tidy_next(then);
                });
            });
        }
        (Some(Subject::Session(session)), _) => {
            leave(id, None);
            drop_session(&session, false);
            tidy_next(then);
        }
        (None, _) => {}
    }
}

fn delete_unless_changed(id: &str, session: &str, kept: &Kept) {
    let Some(is_same) = with(|state| Some(state.removal(id)?.shown == *kept)).flatten() else {
        return;
    };
    let sure = is_same
        || MainThreadMarker::new().is_some_and(|mtm| {
            confirm(
                mtm,
                &tr!("removal-changed-title"),
                &losses(tr!("removal-changed-message"), kept.left.as_ref()),
                &tr!("dialog-delete-button"),
            )
        });
    leave(id, None);
    if sure {
        let discard = kept.left.as_ref().is_some_and(|left| left.files > 0);
        drop_session(session, discard);
    }
}

fn drop_project(project: &str) {
    with(|state| {
        let folder = state.workspace.project(project).map(|p| p.path.clone());
        let worktrees: Vec<Worktree> = state
            .workspace
            .sessions_of(project)
            .filter_map(|session| worktree_of(&session.place))
            .collect();
        for session in state.workspace.remove_project(project) {
            if let Some(folder) = folder.clone() {
                crate::rewind::release(folder, session.clone(), true);
            }
            state.screens.forget(&session, None);
            state.forget(&session);
        }
        state.drop_schedules(|schedule| schedule.plan.project == project);
        state.show_what_is_left();
        // Those with changes that are not committed stay, as the user was told.
        if let Some(folder) = folder {
            for worktree in worktrees {
                work::remove(folder.clone(), worktree, false, |_, _| {});
            }
        }
    });
}

/// Without `discard`, changes made since the question keep the worktree.
fn drop_session(session: &str, discard: bool) {
    with(|state| {
        let (project, worktree) = match state.workspace.session(session) {
            Some(entry) => (
                (state.workspace.project(&entry.project)).map(|project| project.path.clone()),
                worktree_of(&entry.place),
            ),
            None => return,
        };
        state.remove_session(session);
        state.forget(session);
        if let Some(project) = project.clone() {
            crate::rewind::release(project, session.to_owned(), true);
        }
        state.show_what_is_left();
        if let (Some(project), Some(worktree)) = (project, worktree) {
            work::remove(project, worktree, discard, |root, reason| {
                tell_kept(&root, &reason);
            });
        }
    });
}

fn tell_kept(root: &Path, reason: &str) {
    if let Some(mtm) = MainThreadMarker::new() {
        tell(
            mtm,
            &tr!("dialog-worktree-kept-title"),
            &tr!(
                "dialog-worktree-kept-message",
                folder = root.display().to_string(),
                reason = visible(reason).into_owned()
            ),
        );
    }
}

impl State {
    fn show_what_is_left(&mut self) {
        self.open_selected();
        self.read_branches();
        self.save_workspace();
        self.follow_selection();
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_worktrees_without_changes_are_tidied() {
        let left = |files, loose| Left {
            files,
            branch: Some("work".into()),
            loose,
        };
        assert!(has_no_changes(Some(&left(0, 0))), "the branch stays");
        assert!(!has_no_changes(Some(&left(1, 0))));
        assert!(!has_no_changes(Some(&left(0, 1))));
        assert!(!has_no_changes(None), "it could not be told");
    }
}
