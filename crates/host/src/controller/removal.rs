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
use redshift_core::text::visible;
use redshift_core::workspace::{Session, Worktree};
use redshift_git::Left;

use super::operation::result;
use super::question::About;
use super::screen::ScreenId;
use super::{State, now, refresh_soon, with, worktree_of};
use crate::contract::SidePanel;
use crate::macos::{after, on_main};
use crate::message::{Choice, Question, ToScreen};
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
    pub(super) id: String,
    /// The screen that the user agreed to it on.
    at: ScreenId,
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

/// Asks first, unless nothing goes with it.
pub(super) fn remove_project(at: ScreenId, project: String) {
    let has_something = with(|state| {
        state.workspace.project(&project)?;
        Some(state.has_something(&project))
    });
    match has_something.flatten() {
        Some(true) => {
            with(|state| state.ask_user(at, About::RemoveProject { project }));
        }
        Some(false) => begin_project(at, project),
        None => {}
    }
}

pub(super) fn begin_project(at: ScreenId, project: String) {
    begin(at, Subject::Project(project), Kept::default(), Vec::new());
}

/// Looks at the session's worktree first, to say what would be lost.
pub(super) fn delete_session(at: ScreenId, session: &str) {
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
    let subject = Subject::Session(session);
    begin(at, subject, kept.unwrap_or_default(), Vec::new());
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
fn begin(at: ScreenId, subject: Subject, shown: Kept, then: Vec<(String, Kept)>) {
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
            at,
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
                leave(&id, Some(|| tr!("removal-not-stopped")));
            }
        });
    });
}

/// Nothing is removed; `problem` says why if it was not the user who left it.
fn leave(id: &str, problem: Option<fn() -> String>) {
    with(|state| {
        let removal = state.removals.iter().position(|removal| removal.id == id);
        let Some(removal) = removal.map(|at| state.removals.remove(at)) else {
            return;
        };
        if let Some(problem) = problem {
            state.tell_user(Some(removal.at), || (tr!("removal-left-title"), problem()));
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
            state.send_to(at, ToScreen::ShowPanel(SidePanel::Output));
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

/// Whether all that was done in a worktree is on a branch. Not if that could not be told.
fn has_no_changes(left: Option<&Left>) -> bool {
    left.is_some_and(|left| left.files == 0 && left.loose == 0)
}

/// Deletes the sessions of a schedule that have no changes left in their worktree, if the user agrees.
pub(super) fn tidy(at: ScreenId, schedule: &str) {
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
        on_main(move || tidy_after_asking(at, goes));
    });
}

fn tidy_after_asking(at: ScreenId, goes: Vec<(String, Kept)>) {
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
pub(super) fn tidy_next(at: ScreenId, mut goes: Vec<(String, Kept)>) {
    while !goes.is_empty() {
        let (session, kept) = goes.remove(0);
        if with(|state| state.may_tidy(&session)) == Some(true) {
            begin(at, Subject::Session(session), kept, goes);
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
        (Some(Subject::Project(project)), _) => {
            leave(id, None);
            drop_project(&project);
        }
        (Some(Subject::Session(_)), Some((session, Some(worktree)))) => {
            let id = id.to_owned();
            work::spawn(move || {
                let kept = inspect(worktree);
                on_main(move || {
                    delete_unless_changed(&id, session, kept, then);
                });
            });
        }
        (Some(Subject::Session(session)), _) => {
            leave(id, None);
            drop_session(at, &session, false);
            tidy_next(at, then);
        }
        (None, _) => {}
    }
}

fn delete_unless_changed(id: &str, session: String, kept: Kept, then: Vec<(String, Kept)>) {
    let found = with(|state| {
        let removal = state.removal(id)?;
        Some((removal.at, removal.shown == kept))
    });
    match found.flatten() {
        Some((at, true)) => {
            end_changed(at, id, Some((&session, &kept)));
            tidy_next(at, then);
        }
        Some((at, false)) => {
            let about = About::Changed {
                removal: id.to_owned(),
                session,
                kept,
                then,
            };
            with(|state| state.ask_user(at, about));
        }
        None => {}
    }
}

/// Ends a removal, with the session if it still goes.
pub(super) fn end_changed(at: ScreenId, id: &str, goes: Option<(&str, &Kept)>) {
    leave(id, None);
    if let Some((session, kept)) = goes {
        let discard = kept.left.as_ref().is_some_and(|left| left.files > 0);
        drop_session(at, session, discard);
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
fn drop_session(at: ScreenId, session: &str, discard: bool) {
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
            work::remove(project, worktree, discard, move |root, reason| {
                tell_kept(at, &root, &reason);
            });
        }
    });
}

fn tell_kept(at: ScreenId, root: &Path, reason: &str) {
    let words = || {
        let message = tr!(
            "dialog-worktree-kept-message",
            folder = root.display().to_string(),
            reason = visible(reason).into_owned()
        );
        (tr!("dialog-worktree-kept-title"), message)
    };
    with(|state| state.tell_user(Some(at), words));
}

impl State {
    /// What to ask about the cleanup command `run`. `None` if it ended since, or if it is not
    /// waited for any more.
    pub(super) fn question_of_cleanup(&self, id: &str, run: &str, runs: bool) -> Option<Question> {
        let state = self.operations.run(run)?.state();
        if !self.is_removal(id) || state.course.is_active() != runs {
            return None;
        }
        let go_on_anyway = Choice::Destructive(tr!("removal-go-on"));
        let output = end_of(&state.output);
        Some(if runs {
            Question::Choose {
                title: tr!("removal-long-title"),
                message: tr!("removal-long-message"),
                output,
                choices: vec![
                    Choice::Safe(tr!("removal-wait")),
                    go_on_anyway,
                    // Not `Cancel`: that could be taken for waiting as well.
                    Choice::Safe(tr!("removal-leave")),
                ],
            }
        } else {
            let result = result(&state).unwrap_or_default();
            Question::Choose {
                title: tr!("removal-failed-title"),
                message: tr!("removal-failed-message", result = result),
                output,
                choices: vec![Choice::Cancel(tr!("removal-leave")), go_on_anyway],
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
    use std::path::PathBuf;

    use redshift_core::workspace::Place;

    use super::super::STATE;
    use super::super::question::answered;
    use super::super::shown;
    use super::super::testing::with_sessions;
    use super::*;
    use crate::message::Answer;
    use crate::operation::Run;

    const AT: ScreenId = ScreenId::WINDOW;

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
        let cancels = |choice: &Choice| matches!(choice, Choice::Cancel(_));
        assert!(!choices.iter().any(cancels), "Esc decides nothing");
        cleaning.wait();
        run_changed(&cleaning.run);
        assert!(is_there(), "the dialog is open");
        // To wait longer.
        answered(AT, &id, Answer::Chosen(0));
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
        answered(AT, &id, Answer::Chosen(0));
        let (id, choices) = asked().unwrap();
        let [Choice::Cancel(_), Choice::Destructive(_)] = &choices[..] else {
            panic!("it failed, and Esc leaves the worktree: {choices:?}");
        };
        answered(AT, &id, Answer::Chosen(0));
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
