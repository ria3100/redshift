// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Deleting sessions and removing projects: what runs there is stopped, the project's cleanup
//! command runs in each worktree that goes, and only then the worktrees and the sessions go. Until
//! that nothing is lost, and the user can still leave it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use redshift_core::id::new_id;
use redshift_core::operation::Outcome;
use redshift_core::output::Output;
use redshift_core::text::visible;
use redshift_core::workspace::{Activity, Session, Worktree};
use redshift_git::Left;
use redshift_os::{after, on_main};

use super::looking::{Group, look};
use super::operation::result;
use super::question::About;
use super::screen::ScreenId;
use super::{State, now, refresh_soon, with, worktree_of};
use crate::operation::Stopping;
use crate::snapshot::{activity_of, with_tilde};
use crate::work::{self, Kept, Loss, inspect, loses_nothing};
use redshift_protocol::message::{Choice, Question, ToScreen};

/// Seconds after which the user is asked whether to wait longer for a cleanup command.
const LONG: f64 = 60.0;
/// Lines of its output that the question shows.
const SHOWN_LINES: usize = 200;

#[derive(Clone)]
enum Subject {
    Session {
        id: String,
        /// What the user was told would be lost.
        shown: Kept,
        /// Its worktree stays, as more would be lost with it than the user was told.
        leaves_worktree: bool,
    },
    Project {
        id: String,
        /// The sessions whose worktree goes, as the user was told.
        goes: Vec<String>,
    },
}

impl Subject {
    fn has(&self, session: &Session) -> bool {
        match self {
            Self::Session { id, .. } => session.id == *id,
            Self::Project { id, .. } => session.project == *id,
        }
    }
}

/// A session, with its worktree if it has one.
type Member = (String, Option<Worktree>);

/// A session that may go with others, with what its worktree has if there is one.
pub(super) type Tidied = (String, Option<Kept>);

/// What goes with a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Going {
    has: Has,
    /// What the worktrees that are there have, by session. `None` if that could not be told.
    looked: Vec<(String, Option<Left>)>,
}

/// What a project has that goes with it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Has {
    /// In the order of their IDs.
    sessions: Vec<Member>,
    schedules: usize,
}

impl Going {
    /// The sessions whose worktree goes. Of one that is not there, only Git still has to forget.
    fn worktrees(&self) -> Vec<String> {
        let stays = |id: &String| {
            let mut looked = self.looked.iter();
            looked.any(|(session, left)| session == id && !loses_nothing(left.as_ref()))
        };
        let with = (self.has.sessions.iter()).filter(|(_, worktree)| worktree.is_some());
        let goes = with.filter(|(session, _)| !stays(session));
        goes.map(|(session, _)| session.clone()).collect()
    }

    fn about_worktrees(&self) -> Vec<String> {
        let looked = self.looked.iter().map(|(_, left)| left.as_ref());
        about_worktrees(&looked.collect::<Vec<_>>())
    }
}

/// Which worktrees go, and which stay and why, by what each has.
fn about_worktrees(looked: &[Option<&Left>]) -> Vec<String> {
    let count = |is: &dyn Fn(Option<&Left>) -> bool| {
        let looked = looked.iter();
        looked.filter(|left| is(**left)).count()
    };
    let go = count(&loses_nothing);
    let unknown = count(&|left| left.is_none());
    let stay = looked.len() - go - unknown;
    let mut parts = Vec::new();
    if go > 0 {
        parts.push(tr!("removal-worktrees-go", count = go));
    }
    if stay > 0 {
        parts.push(tr!("removal-worktrees-stay", count = stay));
    }
    if unknown > 0 {
        parts.push(tr!("removal-worktrees-unknown", count = unknown));
    }
    parts
}

#[cfg(test)]
impl Removal {
    /// Of a session, with nothing done for it yet.
    pub(super) fn begun(session: &str) -> Self {
        Self {
            id: new_id(),
            at: ScreenId::WINDOW,
            subject: Subject::Session {
                id: session.to_owned(),
                shown: Kept::default(),
                leaves_worktree: false,
            },
            since: 1,
            then: Vec::new(),
            rest: Vec::new(),
            cleanup: None,
            asks: false,
            goes_on: false,
        }
    }
}

/// A removal that the user agreed to and that is not done yet.
pub(super) struct Removal {
    pub(super) id: String,
    /// The screen that the user agreed to it on.
    at: ScreenId,
    subject: Subject,
    /// Seconds since 1970.
    since: i64,
    /// Sessions that go one by one after this one.
    then: Vec<Tidied>,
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

    /// The one rule for it, which the menus go by too.
    pub(super) fn can_delete(&self, session: &str) -> bool {
        !self.is_rewinding(session) && !self.is_removing(session) && !self.is_written(session)
    }

    pub(super) fn can_remove(&self, project: &str) -> bool {
        let mut sessions = self.workspace.sessions_of(project);
        sessions.all(|session| self.can_delete(&session.id))
    }

    /// Since when the session, or only its worktree, is being deleted.
    pub(super) fn removing_since(&self, session: &str) -> Option<i64> {
        if let Some(since) = self.clearing_since(session) {
            return Some(since);
        }
        let session = self.workspace.session(session)?;
        let mut removals = self.removals.iter();
        Some(removals.find(|removal| removal.subject.has(session))?.since)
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
                && live.attaching.is_empty()
                && live.unheard.is_empty()
        }) && !self.drafts.has_any(id)
            && !self.operations.of(id).any(|entry| entry.run.is_active())
            && !self.shells.are_open(id)
            && !self.is_removing(id)
            && !self.is_written(id)
    }

    pub(super) fn may_tidy(&self, session: &str) -> bool {
        let session = self.workspace.session(session);
        session.is_some_and(|session| self.can_tidy(session))
    }

    pub(super) fn is_removal(&self, id: &str) -> bool {
        self.removals.iter().any(|removal| removal.id == id)
    }

    fn removal(&mut self, id: &str) -> Option<&mut Removal> {
        self.removals.iter_mut().find(|removal| removal.id == id)
    }

    /// The sessions that go, with their worktrees.
    fn going(&self, subject: &Subject) -> Vec<Member> {
        let sessions = self.workspace.sessions.iter();
        sessions
            .filter(|session| subject.has(session))
            .map(member)
            .collect()
    }

    /// What goes with the project now. `None` if it cannot be removed.
    fn goes_with(&self, project: &str) -> Option<Has> {
        self.workspace.project(project)?;
        if !self.can_remove(project) {
            return None;
        }
        let mut sessions: Vec<_> = self.workspace.sessions_of(project).map(member).collect();
        sessions.sort_by(|(one, _), (other, _)| one.cmp(other));
        Some(Has {
            sessions,
            schedules: self.count_schedules(|schedule| schedule.plan.project == project),
        })
    }

    /// `None` if something else goes by now than was looked at.
    pub(super) fn question_of_project(&self, project: &str, going: &Going) -> Option<Question> {
        if self.goes_with(project)? != going.has {
            return None;
        }
        let sessions = going.has.sessions.iter().map(|(session, _)| &**session);
        let mut parts = vec![tr!("dialog-remove-project-message", count = sessions.len())];
        parts.extend(going.about_worktrees());
        parts.extend(self.about_stopping(sessions));
        if going.has.schedules > 0 {
            parts.push(tr!("schedules-go-too", count = going.has.schedules));
        }
        let name = self.workspace.project(project)?.name.clone();
        Some(Question::Confirm {
            title: tr!("dialog-remove-project-title", name = name),
            message: parts.join("\n\n"),
            button: tr!("dialog-remove-project-button"),
        })
    }

    /// What goes on in the sessions and is stopped when they go.
    pub(super) fn about_stopping<'a>(
        &self,
        sessions: impl Iterator<Item = &'a str>,
    ) -> Vec<String> {
        let (mut agents, mut commands, mut programs) = (0, 0, Vec::new());
        for session in sessions {
            agents += usize::from(activity_of(&self.lives, session) != Activity::Idle);
            commands += self.active_runs(session).len();
            programs.extend(self.shells.programs(session));
        }
        let mut parts = Vec::new();
        if agents > 0 {
            parts.push(tr!("removal-stops-agents", count = agents));
        }
        if commands > 0 {
            parts.push(tr!("removal-stops-commands", count = commands));
        }
        if !programs.is_empty() {
            parts.push(tr!("removal-stops-programs", names = programs.join(", ")));
        }
        parts
    }
}

fn member(session: &Session) -> Member {
    (session.id.clone(), worktree_of(&session.place))
}

/// Looks at its worktrees first, to say which go. Asks, unless nothing goes with it.
pub(super) fn remove_project(at: ScreenId, project: String) {
    let has = with(|state| state.goes_with(&project)).flatten();
    let Some(has) = has else {
        return;
    };
    let worktrees: Vec<(String, Worktree)> = (has.sessions.iter())
        .filter_map(|(session, worktree)| Some((session.clone(), worktree.clone()?)))
        .collect();
    if worktrees.is_empty() {
        ask_about_project(at, project, has, Vec::new());
        return;
    }
    look(
        Group::Project(project.clone()),
        move || work::look_at_all(worktrees, work::left),
        move |looked| ask_about_project(at, project, has, looked),
    );
}

fn ask_about_project(at: ScreenId, project: String, has: Has, looked: Vec<(String, Option<Left>)>) {
    let going = Going { has, looked };
    if going.has.sessions.is_empty() && going.has.schedules == 0 {
        begin_project(at, project, &going);
    } else {
        with(|state| state.ask_user(at, About::RemoveProject { project, going }));
    }
}

pub(super) fn begin_project(at: ScreenId, project: String, going: &Going) {
    let goes = going.worktrees();
    begin(at, Subject::Project { id: project, goes }, Vec::new());
}

/// Looks at the session's worktree first, to say what would be lost.
pub(super) fn delete_session(at: ScreenId, session: &str) {
    let place = with(|state| {
        let can_go = state.can_delete(session);
        let entry = state.workspace.session(session).filter(|_| can_go)?;
        Some(worktree_of(&entry.place))
    });
    let Some(worktree) = place.flatten() else {
        return;
    };
    let session = session.to_owned();
    let Some(worktree) = worktree else {
        delete_after_asking(at, session, None);
        return;
    };
    work::spawn(move || {
        let kept = inspect(worktree);
        on_main(move || delete_after_asking(at, session, Some(kept)));
    });
}

fn delete_after_asking(at: ScreenId, session: String, kept: Option<Kept>) {
    let title = with(|state| Some(state.workspace.session(&session)?.title.clone()));
    let Some(title) = title.flatten() else {
        return;
    };
    // Nothing is lost with a session that nothing was said in.
    if title.is_empty() {
        begin_session(at, session, kept);
    } else {
        with(|state| state.ask_user(at, About::DeleteSession { session, kept }));
    }
}

pub(super) fn begin_session(at: ScreenId, session: String, kept: Option<Kept>) {
    begin_one(at, session, kept, Vec::new());
}

fn begin_one(at: ScreenId, id: String, kept: Option<Kept>, then: Vec<Tidied>) {
    let subject = Subject::Session {
        id,
        shown: kept.unwrap_or_default(),
        leaves_worktree: false,
    };
    begin(at, subject, then);
}

/// Looks at all their worktrees first. Those with which something would be lost stay.
pub(super) fn delete_sessions(at: ScreenId, mut sessions: Vec<String>) {
    if let [session] = &sessions[..] {
        return delete_session(at, session);
    }
    let found = with(|state| {
        sessions.retain(|session| state.workspace.session(session).is_some());
        let all = sessions.len();
        sessions.retain(|session| state.can_delete(session));
        let members = sessions
            .iter()
            .filter_map(|session| state.workspace.session(session));
        (
            members.map(member).collect::<Vec<_>>(),
            all - sessions.len(),
        )
    });
    let Some((members, busy)) = found.filter(|(members, _)| !members.is_empty()) else {
        return;
    };
    work::spawn(move || {
        let worktrees = (members.iter())
            .filter_map(|(session, worktree)| Some((session.clone(), worktree.clone()?)));
        let mut looked: HashMap<_, _> = work::look_at_all(worktrees.collect(), inspect)
            .into_iter()
            .collect();
        // Of a worktree that is not there nothing was found, and only Git has to forget it.
        let goes = members.into_iter().map(|(session, _)| {
            let kept = looked.remove(&session);
            (session, kept)
        });
        let goes = goes.collect();
        on_main(move || {
            with(|state| state.ask_user(at, About::DeleteSessions { goes, busy }));
        });
    });
}

/// Each by itself, so that one that cannot be deleted does not keep the others.
pub(super) fn begin_sessions(at: ScreenId, goes: Vec<Tidied>) {
    for (id, kept) in goes {
        let subject = Subject::Session {
            id,
            leaves_worktree: kept.as_ref().is_some_and(|kept| !kept.loses_nothing()),
            shown: kept.unwrap_or_default(),
        };
        begin(at, subject, Vec::new());
    }
}

/// `intro`, and what goes with a worktree.
pub(super) fn losses(intro: String, left: Option<&Left>) -> String {
    let mut parts = vec![intro];
    if let Some(left) = left {
        if left.files > 0 {
            parts.push(tr!("dialog-delete-worktree-files", count = left.files));
        }
        if let Some(branch) = &left.branch {
            parts.push(tr!(
                "dialog-delete-worktree-commits",
                branch = visible(branch).into_owned()
            ));
        }
        if left.loose > 0 {
            parts.push(tr!("dialog-delete-worktree-loose", count = left.loose));
        }
    }
    parts.join("\n\n")
}

/// Stops all that runs there and waits for its end.
fn begin(at: ScreenId, subject: Subject, then: Vec<Tidied>) {
    let id = new_id();
    let begun = with(|state| {
        let going = state.going(&subject);
        let is_busy = |id: &String| !state.can_delete(id);
        if going.iter().any(|(session, _)| is_busy(session)) {
            return None;
        }
        let (mut agents, mut runs) = (Vec::new(), Vec::new());
        for (session, _) in &going {
            agents.push((session.clone(), state.halt(session)));
            runs.extend(state.stop_operations(session));
            runs.extend(state.close_shells(session));
        }
        let goes = match &subject {
            Subject::Session {
                leaves_worktree: true,
                ..
            } => Some(Vec::new()),
            Subject::Session { .. } => None,
            Subject::Project { goes, .. } => Some(goes.clone()),
        };
        state.removals.push(Removal {
            id: id.clone(),
            at,
            subject,
            since: now(),
            then,
            rest: Vec::new(),
            cleanup: None,
            asks: false,
            goes_on: false,
        });
        Some((going, agents, runs, goes))
    });
    refresh_soon();
    let Some((going, agents, runs, goes)) = begun.flatten() else {
        return;
    };
    work::spawn(move || {
        let has_ended = agents
            .iter()
            .all(|(session, agents)| crate::rewind::has_ended(agents, session))
            && runs.iter().all(Stopping::wait);
        let rest = if has_ended {
            to_clean_up(going, goes.as_deref())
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
                leave(&id, Some(|| tr!("removal-not-stopped")));
            }
        });
    });
}

/// The sessions whose worktree is there and goes. Of a project these are among `goes`, if still
/// nothing is lost.
fn to_clean_up(going: Vec<Member>, goes: Option<&[String]>) -> Vec<String> {
    let there = going.into_iter().filter_map(|(session, worktree)| {
        let worktree = worktree.filter(|worktree| worktree.folder.is_dir())?;
        Some((session, worktree))
    });
    let Some(goes) = goes else {
        return there.map(|(session, _)| session).collect();
    };
    let among = there.filter(|(session, _)| goes.contains(session));
    let looked = work::look_at_all(among.collect(), work::left);
    let free = looked
        .into_iter()
        .filter(|(_, left)| loses_nothing(left.as_ref()));
    free.map(|(session, _)| session).collect()
}

/// Nothing is removed; `problem` says why if it was not the user who left it.
fn leave(id: &str, problem: Option<fn() -> String>) {
    with(|state| {
        let title = state.told_apart(id, tr!("removal-left-title"));
        let removal = state.removals.iter().position(|removal| removal.id == id);
        let Some(removal) = removal.map(|at| state.removals.remove(at)) else {
            return;
        };
        if let Some(problem) = problem {
            state.tell_user(Some(removal.at), || (title.clone(), problem()));
        }
    });
    refresh_soon();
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
        let at = removal.at;
        if state.screens.selected(at) == Some(&*session) {
            state.send_to(at, ToScreen::ShowTerminal { shell: None });
        }
        Some(Some(run))
    });
    refresh_soon();
    match next.flatten() {
        Some(Some(run)) => ask_later(id.to_owned(), run),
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
        leave(&id, Some(|| tr!("removal-not-stopped")));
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
    with(|state| {
        let runs = state.operations.run(run)?.is_active();
        let removal = state.removal(id)?;
        removal.asks = true;
        let at = removal.at;
        let about = About::Cleanup {
            removal: id.to_owned(),
            run: run.to_owned(),
            runs,
        };
        state.ask_user(at, about);
        Some(())
    });
}

/// The user was not asked about the cleanup command: it went on before they could be.
pub(super) fn look_again(id: &str, run: &str) {
    with(|state| {
        if let Some(removal) = state.removal(id) {
            removal.asks = false;
        }
    });
    run_changed(run);
}

/// The user chose what to do about a cleanup command, which ran on (`runs`) when they were asked.
pub(super) fn decide(id: &str, run: &str, chosen: usize, runs: bool) {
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

/// Deletes the sessions of a schedule that have no changes left, if the user agrees. Those without a
/// worktree have none, be it that it was deleted by itself.
pub(super) fn tidy(at: ScreenId, schedule: &str) {
    let found = with(|state| {
        let sessions = state.workspace.begun_by(schedule);
        let free = sessions.filter(|session| state.can_tidy(session));
        free.map(member).collect::<Vec<_>>()
    })
    .unwrap_or_default();
    look(
        Group::Schedule(schedule.to_owned()),
        move || with_nothing_to_lose(found),
        move |goes| tidy_after_asking(at, goes),
    );
}

fn with_nothing_to_lose(sessions: Vec<Member>) -> Vec<Tidied> {
    let with = sessions.iter();
    let with = with.filter_map(|(session, worktree)| Some((session.clone(), worktree.clone()?)));
    let mut looked: HashMap<_, _> = work::look_at_all(with.collect(), inspect)
        .into_iter()
        .collect();
    let goes = sessions.into_iter().filter_map(|(session, worktree)| {
        if worktree.is_none() {
            return Some((session, None));
        }
        let kept = looked.remove(&session).filter(Kept::loses_nothing)?;
        Some((session, Some(kept)))
    });
    goes.collect()
}

fn tidy_after_asking(at: ScreenId, goes: Vec<Tidied>) {
    with(|state| {
        if goes.is_empty() {
            let words = || (tr!("schedules-tidy-none-title"), tr!("schedules-tidy-none"));
            state.tell_user(Some(at), words);
        } else {
            state.ask_user(at, About::Tidy { goes });
        }
    });
}

/// Begins with the first that may still go.
pub(super) fn tidy_next(at: ScreenId, mut goes: Vec<Tidied>) {
    while !goes.is_empty() {
        let (session, kept) = goes.remove(0);
        if with(|state| state.may_tidy(&session)) == Some(true) {
            begin_one(at, session, kept, goes);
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
    let rest = with(|state| {
        let removal = state.removal(id)?;
        Some((removal.at, std::mem::take(&mut removal.then)))
    });
    let Some((at, then)) = rest.flatten() else {
        return;
    };
    match (subject, going) {
        (Some(Subject::Project { id: project, goes }), _) => {
            leave(id, None);
            drop_project(at, &project, &goes);
        }
        (
            Some(Subject::Session {
                id: session,
                leaves_worktree: true,
                ..
            }),
            _,
        ) => {
            leave(id, None);
            drop_session(at, &session, None);
            tidy_next(at, then);
        }
        (Some(Subject::Session { shown, .. }), Some((session, Some(worktree)))) => {
            let id = id.to_owned();
            work::spawn(move || {
                let kept = inspect(worktree);
                on_main(move || {
                    delete_unless_changed(&id, session, &shown, kept, then);
                });
            });
        }
        (Some(Subject::Session { id: session, .. }), _) => {
            leave(id, None);
            drop_session(at, &session, Some(Loss::Nothing));
            tidy_next(at, then);
        }
        (None, _) => {}
    }
}

fn delete_unless_changed(id: &str, session: String, shown: &Kept, kept: Kept, then: Vec<Tidied>) {
    let Some(at) = with(|state| Some(state.removal(id)?.at)).flatten() else {
        return;
    };
    if *shown == kept {
        end_changed(at, id, Some((&session, kept)));
        tidy_next(at, then);
        return;
    }
    let about = About::Changed {
        removal: id.to_owned(),
        session,
        kept,
        then,
    };
    with(|state| state.ask_user(at, about));
}

/// Ends a removal, with the session if it still goes.
pub(super) fn end_changed(at: ScreenId, id: &str, goes: Option<(&str, Kept)>) {
    leave(id, None);
    if let Some((session, kept)) = goes {
        drop_session(at, session, Some(Loss::Agreed(kept)));
    }
}

/// The worktrees of the sessions in `goes` go too, but none with which something would be lost.
fn drop_project(at: ScreenId, project: &str, goes: &[String]) {
    with(|state| {
        let folder = state.workspace.project(project).map(|p| p.path.clone());
        let worktrees: Vec<Worktree> = state
            .workspace
            .sessions_of(project)
            .filter(|session| goes.contains(&session.id))
            .filter_map(|session| worktree_of(&session.place))
            .collect();
        for session in state.workspace.remove_project(project) {
            if let Some(folder) = folder.clone() {
                crate::rewind::release(folder, session.clone(), true);
            }
            state.screens.deselect(&session);
            state.screens.forget(&session);
            state.forget(&session);
        }
        state.drop_schedules(|schedule| schedule.plan.project == project);
        state.look_for_icons();
        state.show_what_is_left();
        if let Some(folder) = folder {
            for worktree in worktrees {
                let told = move |root: PathBuf, reason: String| tell_kept(at, &root, &reason);
                work::remove(folder.clone(), worktree, Loss::Nothing, told);
            }
        }
    });
}

/// A worktree with which more than `loss` would be lost stays, and the user is told. Without `loss` it
/// stays as it is.
fn drop_session(at: ScreenId, session: &str, loss: Option<Loss>) {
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
        if let (Some(project), Some(worktree), Some(loss)) = (project, worktree, loss) {
            work::remove(project, worktree, loss, move |root, reason| {
                tell_kept(at, &root, &reason);
            });
        }
    });
}

fn tell_kept(at: ScreenId, root: &Path, reason: &str) {
    let words = || {
        let message = tr!(
            "dialog-worktree-kept-message",
            folder = with_tilde(root),
            reason = reason
        );
        (tr!("dialog-worktree-kept-title"), message)
    };
    with(|state| state.tell_user(Some(at), words));
}

impl State {
    /// `title`, and of which session, while several are being deleted.
    fn told_apart(&self, id: &str, title: String) -> String {
        let subject = self.removals.iter().find(|removal| removal.id == id);
        let session = match subject.map(|removal| &removal.subject) {
            Some(Subject::Session { id, .. }) if self.removals.len() > 1 => {
                self.workspace.session(id)
            }
            _ => None,
        };
        match session.map(Session::name).filter(|name| !name.is_empty()) {
            Some(name) => tr!(
                "removal-of-session",
                session = name.to_owned(),
                what = title
            ),
            None => title,
        }
    }

    pub(super) fn question_of_sessions(&self, goes: &[Tidied], busy: usize) -> Option<Question> {
        let goes: Vec<_> = (goes.iter())
            .filter(|(session, _)| {
                self.workspace.session(session).is_some() && self.can_delete(session)
            })
            .collect();
        let worktrees = goes.iter().filter_map(|(_, kept)| kept.as_ref());
        let looked: Vec<_> = worktrees.map(|kept| kept.left.as_ref()).collect();
        let mut parts = vec![tr!("dialog-delete-sessions-message")];
        parts.extend(about_worktrees(&looked));
        parts.extend(self.about_stopping(goes.iter().map(|(session, _)| &**session)));
        if busy > 0 {
            parts.push(tr!("removal-sessions-busy", count = busy));
        }
        (!goes.is_empty()).then(|| Question::Confirm {
            title: tr!("dialog-delete-sessions-title", count = goes.len()),
            message: parts.join("\n\n"),
            button: tr!("dialog-delete-button"),
        })
    }

    pub(super) fn question_of_change(&self, id: &str, kept: &Kept) -> Question {
        Question::Confirm {
            title: self.told_apart(id, tr!("removal-changed-title")),
            message: losses(tr!("removal-changed-message"), kept.left.as_ref()),
            button: tr!("dialog-delete-button"),
        }
    }

    /// What to ask about the cleanup command `run`. `None` if it ended since, or if it is not
    /// waited for any more.
    pub(super) fn question_of_cleanup(&self, id: &str, run: &str, runs: bool) -> Option<Question> {
        let state = self.operations.run(run)?.state();
        if !self.is_removal(id) || state.course.is_active() != runs {
            return None;
        }
        let go_on_anyway = Choice::Destructive {
            label: tr!("removal-go-on"),
        };
        let output = end_of(&state.output);
        Some(if runs {
            Question::Choose {
                title: self.told_apart(id, tr!("removal-long-title")),
                message: tr!("removal-long-message"),
                output,
                choices: vec![
                    Choice::Safe {
                        label: tr!("removal-wait"),
                    },
                    go_on_anyway,
                    // Not `Cancel`: that could be taken for waiting as well.
                    Choice::Safe {
                        label: tr!("removal-leave"),
                    },
                ],
            }
        } else {
            let result = result(&state).unwrap_or_default();
            Question::Choose {
                title: self.told_apart(id, tr!("removal-failed-title")),
                message: tr!("removal-failed-message", result = result),
                output,
                choices: vec![
                    Choice::Cancel {
                        label: tr!("removal-leave"),
                    },
                    go_on_anyway,
                ],
            }
        })
    }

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
    use redshift_core::workspace::Place;

    use super::super::STATE;
    use super::super::question::answered;
    use super::super::shown;
    use super::super::testing::with_sessions;
    use super::*;
    use crate::operation::Run;
    use redshift_protocol::message::Answer;

    const AT: ScreenId = ScreenId::WINDOW;

    #[test]
    fn the_branch_that_is_lost_hides_nothing() {
        let left = Left {
            branch: Some("work\u{202E}".into()),
            ..Left::default()
        };
        let text = losses(String::new(), Some(&left));
        assert!(text.contains("work⟨U+202E⟩"), "{text}");
    }

    #[test]
    fn a_worktree_that_was_kept_is_told_of_in_one_line() {
        let (state, data) = with_sessions();
        STATE.set(Some(state));
        tell_kept(AT, Path::new("/w/a\n\u{202E}b"), "busy");
        let message = on(|state| {
            state
                .for_screens
                .drain(..)
                .find_map(|(_, what)| match what {
                    ToScreen::Ask {
                        question: Question::Notice { message, .. },
                        ..
                    } => Some(message),
                    _ => None,
                })
        });
        let message = message.unwrap();
        assert!(message.contains("/w/a⟨U+000A⟩⟨U+202E⟩b"), "{message}");
        std::fs::remove_dir_all(data).unwrap();
    }

    /// A state in which the session "a" is being deleted and `command` cleans up; with its removal
    /// and that run.
    struct Cleaning {
        data: PathBuf,
        removal: String,
        run: String,
    }

    impl Cleaning {
        fn new(command: &str) -> Self {
            let (mut state, data) = with_sessions();
            state.workspace.projects[0].cleanup = command.into();
            state.workspace.session_mut("a").unwrap().place = Place::Worktree(Worktree {
                root: data.clone(),
                folder: data.clone(),
                branch: "fix".into(),
                base: "b".into(),
                base_branch: None,
            });
            STATE.set(Some(state));
            begin_session(AT, "a".into(), None);
            let removal = on(|state| state.removals[0].id.clone());
            on(|state| state.removal(&removal).unwrap().rest = vec!["a".into()]);
            go_on(&removal);
            let run = on(|state| state.removals[0].cleanup.clone().unwrap());
            Self { data, removal, run }
        }

        fn wait(&self) {
            let run = on(|state| state.operations.run(&self.run).unwrap().clone());
            for _ in 0..1000 {
                if !run.is_active() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("the command did not end");
        }
    }

    impl Drop for Cleaning {
        fn drop(&mut self) {
            on(|state| state.operations.all().for_each(Run::stop));
            self.wait();
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    /// The question that was sent last, with its choices.
    fn asked() -> Option<(String, Vec<Choice>)> {
        shown(AT, u64::MAX);
        on(|state| {
            let sent = std::mem::take(&mut state.for_screens);
            sent.into_iter().rev().find_map(|(_, what)| match what {
                ToScreen::Ask {
                    id,
                    question: Question::Choose { choices, .. },
                } => Some((id, choices)),
                _ => None,
            })
        })
    }

    fn is_there() -> bool {
        on(|state| state.workspace.session("a").is_some())
    }

    #[test]
    fn a_cleanup_that_ends_while_the_user_is_asked_counts() {
        let cleaning = Cleaning::new("sleep 0.3");
        ask(&cleaning.removal, &cleaning.run);
        let (id, choices) = asked().unwrap();
        assert_eq!(choices.len(), 3, "it still runs");
        let cancels = |choice: &Choice| matches!(choice, Choice::Cancel { .. });
        assert!(!choices.iter().any(cancels), "Esc decides nothing");
        cleaning.wait();
        run_changed(&cleaning.run);
        assert!(is_there(), "the dialog is open");
        // To wait longer.
        answered(AT, &id, Answer::Chosen { index: 0 });
        assert!(
            on(|state| state.removals[0].cleanup.is_none()),
            "it is done"
        );
        assert!(asked().is_none());
    }

    #[test]
    fn a_cleanup_that_fails_while_the_user_is_asked_is_asked_about() {
        let cleaning = Cleaning::new("sleep 0.3; false");
        ask(&cleaning.removal, &cleaning.run);
        let (id, _) = asked().unwrap();
        cleaning.wait();
        run_changed(&cleaning.run);
        answered(AT, &id, Answer::Chosen { index: 0 });
        let (id, choices) = asked().unwrap();
        let [Choice::Cancel { .. }, Choice::Destructive { .. }] = &choices[..] else {
            panic!("it failed, and Esc leaves the worktree: {choices:?}");
        };
        answered(AT, &id, Answer::Chosen { index: 0 });
        assert!(is_there());
        assert!(on(|state| state.removals.is_empty()), "it was left");
    }

    #[test]
    fn a_cleanup_that_ends_before_its_question_opens_is_not_asked_about() {
        let cleaning = Cleaning::new("sleep 0.3");
        on(|state| state.tell_user(Some(AT), || ("t".into(), "m".into())));
        let notice = on(|state| match state.for_screens.pop_back() {
            Some((_, ToScreen::Ask { id, .. })) => id,
            other => panic!("{other:?}"),
        });
        ask(&cleaning.removal, &cleaning.run);
        cleaning.wait();
        run_changed(&cleaning.run);
        answered(AT, &notice, Answer::Cancelled);
        assert!(asked().is_none());
        look_again(&cleaning.removal, &cleaning.run);
        assert!(
            on(|state| state.removals[0].cleanup.is_none()),
            "it is done"
        );
    }

    fn left(files: usize, loose: usize) -> Left {
        Left {
            files,
            branch: Some("work".into()),
            loose,
        }
    }

    #[test]
    fn only_a_worktree_with_nothing_to_lose_goes_with_others() {
        let goes = |files, loose| loses_nothing(Some(&left(files, loose)));
        assert!(goes(0, 0), "the branch stays");
        assert!(!goes(1, 0));
        assert!(!goes(0, 1));
        assert!(!loses_nothing(None), "it could not be told");
    }

    /// Of sessions that all have a worktree.
    fn going(looked: &[(&str, Option<Left>)]) -> Going {
        let worktree = Worktree {
            root: "/w".into(),
            folder: "/w".into(),
            branch: "fix".into(),
            base: "b".into(),
            base_branch: None,
        };
        let sessions = ["a", "b", "c", "d"].map(|id| (id.to_owned(), Some(worktree.clone())));
        let looked = looked.iter();
        Going {
            has: Has {
                sessions: sessions.to_vec(),
                schedules: 0,
            },
            looked: looked
                .map(|(id, left)| ((*id).to_owned(), left.clone()))
                .collect(),
        }
    }

    #[test]
    fn a_session_whose_worktree_was_cleared_goes_with_others() {
        let gone = going(&[]).has.sessions.remove(0);
        let goes = with_nothing_to_lose(vec![gone, ("cleared".into(), None)]);
        let goes: Vec<_> = goes.into_iter().map(|(session, _)| session).collect();
        assert_eq!(goes, ["cleared"], "the other cannot be looked at");
    }

    #[test]
    fn a_project_leaves_worktrees_that_something_would_be_lost_with() {
        let all = going(&[
            ("a", Some(left(0, 0))),
            ("b", Some(left(1, 0))),
            ("c", Some(left(0, 1))),
            ("d", None),
        ]);
        assert_eq!(all.worktrees(), ["a"]);
        assert_eq!(all.about_worktrees().len(), 3, "it says which and why");
        let clean = going(&[("a", Some(left(0, 0)))]);
        assert_eq!(
            clean.worktrees().len(),
            4,
            "Git forgets those that are gone"
        );
        assert_eq!(clean.about_worktrees().len(), 1);
    }

    #[test]
    fn what_is_being_deleted_cannot_be_deleted_again() {
        let cleaning = Cleaning::new("sleep 0.1");
        let can = || {
            on(|state| {
                let screen = state.screens.get(AT).unwrap();
                let sidebar = state.sidebar(screen);
                let sessions: Vec<_> = (sidebar.sessions.iter())
                    .map(|it| it.item.can_delete)
                    .collect();
                let project = &sidebar.projects[0];
                let menus = state.menus(screen);
                assert_eq!(menus.projects[0].can_be_removed, project.can_remove);
                let selected = menus.selected.unwrap().can_delete;
                (
                    sessions,
                    selected,
                    project.can_remove,
                    state.work().goes_on(),
                )
            })
        };
        assert_eq!(can(), (vec![false, true, true], false, false, true));
        cleaning.wait();
        on(|state| state.removals.clear());
        assert_eq!(can(), (vec![true; 3], true, true, false));
    }
}
