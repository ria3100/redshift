// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The commands of a project that run in its sessions' folders: starting and stopping them, what
//! their output shows, and editing them.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use redshift_core::attention::Alert;
use redshift_core::id::new_id;
use redshift_core::launched::LaunchedGroup;
use redshift_core::operation::{Exit, Kind, Operation, Outcome, Phase, port_for, tidy};
use redshift_core::rewind::overlap;
use redshift_core::text::visible;
use redshift_core::workspace::{Project, Session};

use super::question::About;
use super::screen::{Screen, ScreenId};
use super::terminal::ShellTab;
use super::{State, clearing, now, removal, with};
use crate::operation::{Order, Run, Stopping, is_free};
use crate::snapshot::{self, seconds};
use redshift_protocol::contract::Action;
use redshift_protocol::contract::{
    CommandSheet, OperationDraft, OperationItem, OperationKind, OperationMark, OperationMarkState,
    RunItem, RunState,
};
use redshift_protocol::message::{Named, Question, ToScreen};
use serde::{Deserialize, Serialize};

/// The last run of an operation in a session.
pub(crate) struct Entry {
    pub(super) id: String,
    pub(super) session: String,
    operation: Operation,
    /// All of the folder it may change.
    ground: PathBuf,
    pub(super) run: Run,
    /// Among the tabs of all sessions.
    pub(super) place: u64,
    /// Seconds since 1970.
    pub(super) since: i64,
    stage: Stage,
    /// The screen that has it begin again once it has ended.
    again: Option<ScreenId>,
    /// Its tab goes once it has ended.
    closes: bool,
    is_cleanup: bool,
}

/// What was done about how a run goes on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Goes,
    /// The user knows what came of it.
    Settled,
    /// The user knows that it cannot be stopped.
    Stuck,
    Over,
}

#[derive(Default)]
pub(crate) struct Operations {
    runs: Vec<Entry>,
}

/// The commands of a project while the user edits them.
pub(super) struct Sheet {
    id: String,
    project: String,
    /// As they were when it was opened.
    shown: Commands,
    /// Why they were not saved.
    problem: Option<String>,
}

/// A sheet for the next host.
#[derive(Serialize, Deserialize)]
pub(super) struct Kept {
    id: String,
    project: String,
    shown: Commands,
}

impl Sheet {
    pub(super) fn kept(&self) -> Kept {
        Kept {
            id: self.id.clone(),
            project: self.project.clone(),
            shown: self.shown.clone(),
        }
    }
}

impl From<Kept> for Sheet {
    fn from(kept: Kept) -> Self {
        Self {
            id: kept.id,
            project: kept.project,
            shown: kept.shown,
            problem: None,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Commands {
    setup: String,
    cleanup: String,
    operations: Vec<Operation>,
}

impl Commands {
    fn of(project: &Project) -> Self {
        Self {
            setup: project.setup.clone(),
            cleanup: project.cleanup.clone(),
            operations: project.operations.clone(),
        }
    }

    fn wanted(setup: &str, cleanup: &str, operations: Vec<OperationDraft>) -> Result<Self, String> {
        let operations = operations.into_iter().map(operation).collect();
        let operations = tidy(operations).map_err(|names| {
            let names: Vec<_> = names.iter().map(|name| visible(name)).collect();
            tr!("operation-edit-missing", names = names.join(", "))
        })?;
        Ok(Self {
            setup: setup.trim().to_owned(),
            cleanup: cleanup.trim().to_owned(),
            operations,
        })
    }

    fn save(self, project: &mut Project) {
        project.setup = self.setup;
        project.cleanup = self.cleanup;
        project.operations = self.operations;
    }
}

impl Operations {
    pub(super) fn entry(&self, id: &str) -> Option<&Entry> {
        self.runs.iter().find(|entry| entry.id == id)
    }

    pub(super) fn of<'a>(&'a self, session: &'a str) -> impl DoubleEndedIterator<Item = &'a Entry> {
        self.runs
            .iter()
            .filter(move |entry| entry.session == session)
    }

    pub(super) fn run(&self, id: &str) -> Option<&Run> {
        Some(&self.entry(id)?.run)
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &Run> {
        self.runs.iter().map(|entry| &entry.run)
    }

    /// The names of those that end by themselves.
    pub(super) fn active_that_end(&self) -> Vec<String> {
        self.names(Kind::Ends)
    }

    /// The names of those that do not.
    pub(super) fn active_that_stay(&self) -> Vec<String> {
        self.names(Kind::Stays)
    }

    fn names(&self, kind: Kind) -> Vec<String> {
        let active = self.active(kind);
        active.map(|entry| entry.operation.name.clone()).collect()
    }

    fn active(&self, kind: Kind) -> impl Iterator<Item = &Entry> {
        let active = self.runs.iter().filter(|entry| entry.run.is_active());
        active.filter(move |entry| entry.operation.kind == kind)
    }

    /// Those that may change something in `ground`.
    fn active_at<'a>(&'a self, ground: &'a Path) -> impl Iterator<Item = &'a Entry> {
        self.runs
            .iter()
            .filter(move |entry| entry.run.is_active() && overlap(&entry.ground, ground))
    }

    pub(super) fn remove(&mut self, run: &str) {
        self.runs.retain(|entry| entry.id != run);
    }

    pub(super) fn forget(&mut self, session: &str) {
        self.runs.retain(|entry| entry.session != session);
    }
}

/// Tells of operations of an earlier launch that were left alone.
pub(super) fn tell_unclear(groups: &[LaunchedGroup]) {
    let name = |group: &LaunchedGroup| {
        tr!(
            "operation-unclear-item",
            name = if group.in_terminal {
                tr!("terminal-name")
            } else {
                visible(&group.name).into_owned()
            },
            group = group.group.to_string()
        )
    };
    let words = || {
        let names: Vec<String> = groups.iter().map(name).collect();
        let message = tr!("operation-unclear-message", names = names.join("\n"));
        (tr!("operation-unclear-title"), message)
    };
    with(|state| state.tell_user(None, words));
}

/// Tells that what `name` names cannot be stopped.
pub(super) fn stuck_words(name: String) -> (String, String) {
    let title = tr!("operation-stuck-title", name = name);
    (title, tr!("operation-stuck-message"))
}

/// The run `id` went on.
fn changed(id: &str) {
    with(|state| state.run_changed(id));
    super::refresh_soon();
    removal::run_changed(id);
    clearing::run_changed(id);
}

impl State {
    /// The runs of the session that go on.
    pub(super) fn active_runs(&self, session: &str) -> Vec<String> {
        let active = (self.operations.of(session)).filter(|entry| entry.run.is_active());
        active.map(|entry| entry.id.clone()).collect()
    }

    pub(super) fn runs_to_stop(&self, session: &str) -> Vec<String> {
        let runs = self.operations.of(session).filter(|entry| entry.can_stop());
        runs.map(|entry| entry.id.clone()).collect()
    }

    pub(super) fn runs_again(&self, session: &str) -> Vec<Named> {
        if self.cannot_run(session).is_some() {
            return Vec::new();
        }
        let runs = self.operations.of(session);
        named(runs.filter(|entry| !entry.is_cleanup))
    }

    pub(super) fn runs_to_quote(&self, session: &str) -> Vec<Named> {
        let runs = self.operations.of(session);
        named(runs.filter(|entry| {
            let outcome = entry.run.state().course.outcome();
            entry.can_quote(outcome)
        }))
    }

    pub(super) fn perform_operation(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::RunOperation { session, operation } => {
                if self.run_operation(at, &session, &operation) {
                    self.send_to(at, ToScreen::ShowTerminal { shell: None });
                }
            }
            Action::RunAgain { session, run } => self.run_again(at, &session, &run),
            Action::OpenAddress {
                session,
                run,
                address,
            } => {
                let is_known = self.operations.entry(&run).is_some_and(|entry| {
                    let addresses = entry.run.state().output.addresses();
                    entry.session == session && addresses.contains(&address)
                });
                if is_known {
                    self.send_to(at, ToScreen::OpenUrl { url: address });
                }
            }
            Action::StopRun { session, run } => {
                let entry = self.entry_mut(&session, &run);
                if let Some(entry) = entry.filter(|entry| entry.can_stop()) {
                    entry.again = None;
                    entry.run.stop();
                }
            }
            Action::QuoteRun { session, run } => {
                if let Some(entry) = self.operations.entry(&run)
                    && entry.session == session
                    && let Some(text) = entry.quotation()
                {
                    self.quote(at, &session, &text);
                }
            }
            Action::EditCommands { project } => {
                self.reveal_sheets(at);
                if let Some(shown) = self.workspace.project(&project).map(Commands::of)
                    && let Some(screen) = self.screens.get_mut(at)
                {
                    screen.command_sheet = Some(Sheet {
                        id: new_id(),
                        project,
                        shown,
                        problem: None,
                    });
                }
            }
            Action::CloseCommands { sheet } => {
                self.take_command_sheet(at, &sheet);
            }
            Action::SaveCommands {
                sheet,
                setup,
                cleanup,
                operations,
            } => {
                let Some(mut open) = self.take_command_sheet(at, &sheet) else {
                    return;
                };
                let Some(project) = self.workspace.project_mut(&open.project) else {
                    return;
                };
                let saved = Commands::wanted(&setup, &cleanup, operations).and_then(|wanted| {
                    let now = Commands::of(project);
                    // The host may have ended right after it saved them.
                    if now != open.shown && now != wanted {
                        return Err(tr!("operation-edit-changed"));
                    }
                    wanted.save(project);
                    Ok(())
                });
                if let Err(problem) = saved
                    && let Some(screen) = self.screens.get_mut(at)
                {
                    open.problem = Some(problem);
                    screen.command_sheet = Some(open);
                }
            }
            other => self.perform_tab(at, other),
        }
    }

    fn take_command_sheet(&mut self, at: ScreenId, sheet: &str) -> Option<Sheet> {
        let open = &mut self.screens.get_mut(at)?.command_sheet;
        open.take_if(|open| open.id == sheet)
    }

    /// Its result is not waited for.
    fn can_close(&self, entry: &Entry) -> bool {
        !entry.is_cleanup || !self.is_removing(&entry.session)
    }

    /// The user is asked first if it runs.
    pub(super) fn ask_to_close_run(&mut self, at: ScreenId, session: &str, run: String) {
        match self.entry_mut(session, &run) {
            Some(entry) if entry.run.is_active() => self.ask_user(at, About::CloseRun { run }),
            Some(_) => self.close_run(&run),
            None => {}
        }
    }

    /// `None` if it does not run, or is not to be closed.
    pub(super) fn question_of_run(&self, run: &str) -> Option<Question> {
        let entry = self.operations.entry(run)?;
        (entry.run.is_active() && self.can_close(entry)).then(|| Question::Confirm {
            title: tr!(
                "operation-close-title",
                name = visible(&entry.operation.name).into_owned()
            ),
            message: tr!("operation-close-message"),
            button: tr!("operation-close-button"),
        })
    }

    /// Lets go of the run and its output, once it has ended.
    pub(super) fn close_run(&mut self, run: &str) {
        let Some(entry) = self.operations.entry(run) else {
            return;
        };
        if !self.can_close(entry) {
            return;
        }
        if !entry.run.is_active() {
            return self.drop_tab(run);
        }
        let mut runs = self.operations.runs.iter_mut();
        if let Some(entry) = runs.find(|entry| entry.id == run) {
            entry.again = None;
            entry.closes = true;
            entry.run.stop();
        }
    }

    fn entry_mut(&mut self, session: &str, run: &str) -> Option<&mut Entry> {
        let mut runs = self.operations.runs.iter_mut();
        runs.find(|entry| entry.id == run && entry.session == session)
    }

    /// Why no operation can run in the session now.
    pub(super) fn cannot_run(&self, session: &str) -> Option<String> {
        let entry = self.workspace.session(session)?;
        if self.is_clearing(session) {
            return Some(tr!("clearing-runs"));
        }
        if self.is_removing(session) {
            return Some(tr!("operation-not-removing"));
        }
        if self.workspace.ground_of(entry).is_none() {
            let live = self.lives.get(session);
            return Some(if live.is_some_and(super::Live::prepares) {
                tr!("operation-not-prepared")
            } else if self.is_cleared(session) {
                tr!("clearing-no-commands")
            } else {
                tr!("operation-no-worktree")
            });
        }
        let is_moving = self.is_rewinding(session)
            || self.workspace.is_halfway_at(session)
            || self.is_written(session);
        is_moving.then(|| tr!("operation-not-rewinding"))
    }

    /// The other sessions that may change something where the session works.
    pub(super) fn sharing<'a>(&'a self, session: &'a str) -> impl Iterator<Item = &'a Session> {
        let ground = self.ground(session).into_iter();
        ground
            .flat_map(|ground| self.sharing_ground(ground))
            .filter(move |other| other.id != session)
    }

    /// The sessions that may change something in `ground`.
    fn sharing_ground<'a>(&'a self, ground: &'a Path) -> impl Iterator<Item = &'a Session> {
        let shares = move |other: &&Session| {
            let there = self.workspace.ground_of(other);
            there.is_some_and(|there| overlap(there, ground))
        };
        self.workspace.sessions.iter().filter(shares)
    }

    /// Returns whether there is something to show.
    fn run_operation(&mut self, at: ScreenId, session: &str, operation: &str) -> bool {
        let Some(entry) = self.workspace.session(session) else {
            return false;
        };
        let project = self.workspace.project(&entry.project);
        let mut operations = project.into_iter().flat_map(|project| &project.operations);
        let Some(operation) = operations.find(|other| other.id == operation).cloned() else {
            return false;
        };
        let active = self
            .operations
            .of(session)
            .find(|entry| entry.operation.id == operation.id && entry.run.is_active())
            .map(|entry| entry.id.clone());
        if let Some(active) = active {
            self.show_tab(at, session, active);
            return true;
        }
        if self.cannot_run(session).is_some() {
            return false;
        }
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.unarchive();
        }
        let run = self.start_run(session, operation, false);
        let has_begun = run.is_some();
        if let Some(run) = run {
            self.show_tab(at, session, run);
        }
        has_begun
    }

    fn run_again(&mut self, at: ScreenId, session: &str, run: &str) {
        let Some(entry) = self
            .entry_mut(session, run)
            .filter(|entry| !entry.is_cleanup)
        else {
            return;
        };
        if entry.run.is_active() {
            entry.again = Some(at);
            entry.closes = false;
            entry.run.stop();
            return;
        }
        entry.again = None;
        let old = entry.operation.clone();
        let project = self.workspace.session(session).map(|entry| &entry.project);
        let project = project.and_then(|project| self.workspace.project(project));
        let mut operations = project.into_iter().flat_map(|project| &project.operations);
        // As it is defined now, if it still is.
        let operation = operations.find(|other| other.id == old.id).cloned();
        if self.cannot_run(session).is_none()
            && let Some(run) = self.start_run(session, operation.unwrap_or(old), false)
        {
            self.show_tab(at, session, run);
        }
    }

    pub(super) fn start_cleanup(&mut self, session: &str) -> Option<String> {
        let command = self.workspace.begin_cleanup(session)?;
        self.save_workspace();
        let operation = Operation {
            id: String::new(),
            name: tr!("operation-cleanup"),
            command,
            kind: Kind::Ends,
        };
        let run = self.start_run(session, operation, true)?;
        for at in self.screens.ids() {
            self.show_tab(at, session, run.clone());
        }
        Some(run)
    }

    fn start_run(
        &mut self,
        session: &str,
        operation: Operation,
        is_cleanup: bool,
    ) -> Option<String> {
        let port = self.port(session);
        let entry = self.workspace.session(session)?;
        let ground = self.workspace.ground_of(entry)?.to_path_buf();
        let order = Order {
            session: session.to_owned(),
            name: operation.name.clone(),
            command: operation.command.clone(),
            kind: operation.kind,
            folder: self.workspace.folder_of(entry)?.to_path_buf(),
            project: self.workspace.project(&entry.project)?.path.clone(),
            port,
        };
        self.mark_operated(&ground);
        let id = new_id();
        let report = {
            let id = id.clone();
            move || changed(&id)
        };
        let entry = Entry {
            id: id.clone(),
            session: session.to_owned(),
            operation,
            ground,
            run: Run::start(order, report),
            place: self.shells.next_place(),
            since: now(),
            stage: Stage::Goes,
            again: None,
            closes: false,
            is_cleanup,
        };
        // A command keeps its tab.
        let runs = &mut self.operations.runs;
        let last = runs
            .iter_mut()
            .find(|other| other.session == session && other.operation.id == entry.operation.id);
        match last {
            Some(last) => {
                *last = Entry {
                    place: last.place,
                    ..entry
                };
            }
            None => runs.push(entry),
        }
        Some(id)
    }

    /// The first port for what the session runs. It stays the same while a command or an agent runs
    /// or a shell is open, as each of them was told.
    pub(super) fn port(&mut self, session: &str) -> Option<u16> {
        let before = self.workspace.session(session)?.port;
        let runs = self
            .operations
            .of(session)
            .any(|entry| entry.run.is_active());
        let has_agent = self.lives.get(session).is_some_and(|live| {
            let mut exchanges = live.exchanges();
            exchanges.any(|(_, exchange)| exchange.agent.is_some())
        });
        if before.is_some() && (runs || has_agent || self.shells.are_open(session)) {
            return before;
        }
        let others = (self.workspace.sessions.iter()).filter(|other| other.id != session);
        let taken: Vec<u16> = others.filter_map(|other| other.port).collect();
        let port = port_for(session, before, &taken, is_free);
        self.workspace.session_mut(session)?.port = port;
        port
    }

    /// What a turn of a watch commits in `ground` may be of an operation from now on.
    pub(super) fn mark_operated(&mut self, ground: &Path) {
        let sessions: Vec<String> = self
            .sharing_ground(ground)
            .map(|session| session.id.clone())
            .collect();
        for session in sessions {
            self.stir(&session);
            if let Some(live) = self.lives.get_mut(&session)
                && let Some(turn) = &mut live.watch_turn
            {
                turn.operated = true;
            }
        }
    }

    /// Whether an operation or a program in a shell may change something where the session works.
    pub(super) fn is_operated(&self, session: &str) -> bool {
        !self.operations_around(session).is_empty() || !self.shells_around(session).is_empty()
    }

    /// Whether the user worked there in a shell since `moment`.
    pub(super) fn was_typed_around(&self, session: &str, moment: Instant) -> bool {
        let ground = self.ground(session);
        ground.is_some_and(|ground| self.shells.were_typed_in(ground, moment))
    }

    fn ground(&self, session: &str) -> Option<&Path> {
        let session = self.workspace.session(session)?;
        self.workspace.ground_of(session)
    }

    /// The shells in which something runs that may change something where the session works.
    fn shells_around(&self, session: &str) -> Vec<&ShellTab> {
        self.ground(session)
            .map_or_else(Vec::new, |ground| self.shells.active_at(ground).collect())
    }

    /// The operations that may change something where the session works.
    fn operations_around(&self, session: &str) -> Vec<&Entry> {
        self.ground(session).map_or_else(Vec::new, |ground| {
            self.operations.active_at(ground).collect()
        })
    }

    /// Names of what starting over with the session's files stops.
    pub(super) fn stops(&self, session: &str) -> Vec<String> {
        let operations = self.operations_around(session).into_iter();
        let shells = self.shells_around(session).into_iter();
        operations
            .map(|entry| visible(&entry.operation.name).into_owned())
            .chain(shells.flat_map(ShellTab::programs))
            .collect()
    }

    /// Tells the operations and shells that may change something where the session works to stop. A
    /// shell that waits for a command goes on.
    pub(super) fn stop_around(&mut self, session: &str) -> Vec<Stopping> {
        let shells = self.shells_around(session).into_iter();
        let shells: Vec<Stopping> = shells.map(ShellTab::close).collect();
        let around = self.operations_around(session).into_iter();
        let runs: Vec<Run> = around.map(|entry| entry.run.clone()).collect();
        for run in &runs {
            run.stop();
        }
        for entry in &mut self.operations.runs {
            entry
                .again
                .take_if(|_| entry.run.state().course.is_active());
        }
        let runs = runs.into_iter().map(Stopping::Run);
        runs.chain(shells).collect()
    }

    /// Tells the session's operations to stop.
    pub(super) fn stop_operations(&mut self, session: &str) -> Vec<Stopping> {
        let mut runs = Vec::new();
        for entry in &mut self.operations.runs {
            if entry.session == session && entry.run.is_active() {
                entry.again = None;
                entry.run.stop();
                runs.push(Stopping::Run(entry.run.clone()));
            }
        }
        runs
    }

    fn run_changed(&mut self, id: &str) {
        let Some(entry) = self.operations.runs.iter_mut().find(|entry| entry.id == id) else {
            return;
        };
        let course = entry.run.state().course;
        let session = entry.session.clone();
        let mut stuck = None;
        let mut stage = entry.stage;
        let is_new = stage == Stage::Goes;
        if is_new && course.outcome().is_some() {
            stage = Stage::Settled;
        }
        if course.phase() == Phase::Stuck && stage != Stage::Stuck {
            stage = Stage::Stuck;
            entry.closes = false;
            stuck = Some(visible(&entry.operation.name).into_owned());
        }
        let has_ended = !course.is_active() && stage != Stage::Over;
        if has_ended {
            stage = Stage::Over;
        }
        entry.stage = stage;
        let failed = is_new && course.outcome() == Some(Outcome::Failed) && !entry.is_cleanup;
        let again = entry.again.take_if(|_| has_ended);
        let closes = has_ended && entry.closes;
        if let Some(name) = stuck {
            self.tell_user(None, || stuck_words(name.clone()));
        }
        if failed {
            let seen = self.sees(&session);
            if let Some(entry) = self.workspace.session_mut(&session)
                && entry.note_failed_operation(seen)
            {
                self.notify(&session, Alert::Operation);
            }
        }
        if has_ended {
            self.stir(&session);
            self.read_publish(&session);
            self.read_changes_of(&session);
        }
        if let Some(at) = again {
            self.run_again(at, &session, id);
        }
        if closes {
            self.drop_tab(id);
        }
    }

    pub(super) fn operation_mark(&self, session: &str) -> Option<OperationMark> {
        let (state, names) = if self.is_removing(session) && !self.is_clearing(session) {
            (OperationMarkState::Removing, String::new())
        } else {
            let names = |entries: Vec<&Entry>| -> String {
                let names = entries.iter().map(|entry| visible(&entry.operation.name));
                names.collect::<Vec<_>>().join(", ")
            };
            let of = || self.operations.of(session);
            let active: Vec<&Entry> = of().filter(|entry| entry.run.is_active()).collect();
            let failed = || of().filter(|entry| entry.has_failed()).collect();
            if self.workspace.session(session)?.operation_failed {
                (OperationMarkState::Failed, names(failed()))
            } else if active.is_empty() {
                return None;
            } else {
                (OperationMarkState::Runs, names(active))
            }
        };
        Some(OperationMark { state, names })
    }

    /// The operations of the session's project, and why they cannot run now.
    pub(super) fn operation_items(&self, session: &str) -> (Vec<OperationItem>, Option<String>) {
        let project = self
            .workspace
            .session(session)
            .and_then(|entry| self.workspace.project(&entry.project));
        let items = project.into_iter().flat_map(|project| &project.operations);
        let items = items.map(|operation| {
            let mut runs = self.operations.of(session);
            let last = runs.find(|entry| entry.operation.id == operation.id);
            let active = last.filter(|entry| entry.run.is_active());
            OperationItem {
                id: operation.id.clone(),
                name: visible(&operation.name).into_owned(),
                command: visible(&operation.command).into_owned(),
                run: active.map(|entry| entry.id.clone()),
                can_stop: active.is_some_and(Entry::can_stop),
                has_failed: last.is_some_and(Entry::has_failed),
            }
        });
        (items.collect(), self.cannot_run(session))
    }

    pub(super) fn commands_shown(&self, screen: &Screen) -> Option<CommandSheet> {
        let sheet = screen.command_sheet.as_ref()?;
        let project = self.workspace.project(&sheet.project)?;
        Some(CommandSheet {
            id: sheet.id.clone(),
            project: project.name.clone(),
            setup: sheet.shown.setup.clone(),
            cleanup: sheet.shown.cleanup.clone(),
            operations: sheet.shown.operations.iter().map(draft).collect(),
            problem: sheet.problem.clone(),
        })
    }

    pub(super) fn run_item(&self, entry: &Entry) -> RunItem {
        // It looks at the state too, which is locked from here on.
        let can_stop = entry.can_stop();
        let state = entry.run.state();
        let course = &state.course;
        let outcome = course.outcome();
        let run = match (course.phase(), outcome) {
            (Phase::Runs, _) => RunState::Runs,
            (Phase::Lingers, _) => RunState::Lingers,
            (Phase::Stops, _) => RunState::Stops,
            (Phase::Stuck, _) => RunState::Stuck,
            (Phase::Over, Some(Outcome::Done)) => RunState::Done,
            (Phase::Over, Some(Outcome::Stopped)) => RunState::Stopped,
            (Phase::Over, Some(Outcome::Failed) | None) => RunState::Failed,
        };
        RunItem {
            id: entry.id.clone(),
            name: visible(&entry.operation.name).into_owned(),
            command: visible(&entry.operation.command).into_owned(),
            meaning: snapshot::operation_meaning(&run),
            state: run,
            // That it was stopped says it all.
            result: result(&state).filter(|_| outcome != Some(Outcome::Stopped)),
            since: seconds(entry.since),
            took: state.took.as_ref().map(Duration::as_secs_f64),
            addresses: if course.is_active() {
                state.output.addresses()
            } else {
                Vec::new()
            },
            can_quote: entry.can_quote(outcome),
            can_stop,
            can_run_again: !entry.is_cleanup && self.cannot_run(&entry.session).is_none(),
            can_close: self.can_close(entry),
        }
    }
}

/// The last one first.
fn named<'a>(runs: impl DoubleEndedIterator<Item = &'a Entry>) -> Vec<Named> {
    runs.rev()
        .map(|entry| Named {
            id: entry.id.clone(),
            name: visible(&entry.operation.name).into_owned(),
        })
        .collect()
}

impl Entry {
    /// The user can stop it, or keep it from beginning again once it has ended.
    fn can_stop(&self) -> bool {
        self.again.is_some() || self.run.state().course.can_stop()
    }

    fn has_failed(&self) -> bool {
        self.run.state().course.outcome() == Some(Outcome::Failed) && !self.is_cleanup
    }

    /// Whether the user may want to ask the agent about it: it goes on or has failed.
    fn can_quote(&self, outcome: Option<Outcome>) -> bool {
        matches!(outcome, None | Some(Outcome::Failed)) && !self.is_cleanup
    }

    /// The end of what it wrote, marked as a quotation.
    fn quotation(&self) -> Option<String> {
        let state = self.run.state();
        let outcome = state.course.outcome();
        if !self.can_quote(outcome) {
            return None;
        }
        let name = visible(&self.operation.name).into_owned();
        let quoted = state.output.quoted_end();
        let intro = match (outcome, quoted.is_empty()) {
            (None, false) => tr!("operation-quote-running", name = name),
            (None, true) => tr!("operation-quote-running-empty", name = name),
            (Some(_), is_empty) => {
                let result = result(&state).unwrap_or_default();
                if is_empty {
                    tr!("operation-quote-empty", name = name, result = result)
                } else {
                    tr!("operation-quote", name = name, result = result)
                }
            }
        };
        Some(if quoted.is_empty() {
            intro
        } else {
            format!("{intro}\n\n{quoted}")
        })
    }
}

/// How a command ended, or why it did not start.
pub(super) fn result(state: &crate::operation::State) -> Option<String> {
    if let Some(problem) = &state.problem {
        return Some(tr!("operation-not-started", reason = problem.clone()));
    }
    state.course.exit().map(|exit| match exit {
        Exit::Code(code) => tr!("operation-exit", code = code.to_string()),
        Exit::Signal(signal) => tr!("operation-signal", signal = signal.to_string()),
    })
}

fn operation(draft: OperationDraft) -> Operation {
    Operation {
        id: draft.id,
        name: draft.name,
        command: draft.command,
        kind: match draft.kind {
            OperationKind::Stays => Kind::Stays,
            OperationKind::Ends => Kind::Ends,
        },
    }
}

fn draft(operation: &Operation) -> OperationDraft {
    OperationDraft {
        id: operation.id.clone(),
        name: operation.name.clone(),
        command: operation.command.clone(),
        kind: match operation.kind {
            Kind::Stays => OperationKind::Stays,
            Kind::Ends => OperationKind::Ends,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, TcpListener};
    use std::time::Instant;

    use super::super::testing::{take, with_sessions};
    use super::super::{STATE, perform};
    use super::*;
    use crate::agent::testing::caller;
    use crate::controller::question::answered;
    use crate::process::testing::idle;
    use redshift_core::errand::Said;
    use redshift_protocol::contract::{TabItem, TerminalSnapshot};
    use redshift_protocol::message::Answer;

    const AT: ScreenId = ScreenId::WINDOW;
    const PATIENCE: Duration = Duration::from_secs(20);

    /// The session "a" of a project with commands named as they are.
    struct App(PathBuf);

    impl App {
        fn new(commands: &[&str]) -> Self {
            let (mut state, data) = with_sessions();
            state.workspace.projects[0].operations = commands
                .iter()
                .map(|command| Operation {
                    id: (*command).into(),
                    name: (*command).into(),
                    command: (*command).into(),
                    kind: Kind::Ends,
                })
                .collect();
            STATE.set(Some(state));
            Self(data)
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let runs = on(|state| state.stop_operations("a"));
            for run in runs {
                run.wait();
            }
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    fn start(command: &str) {
        let (session, operation) = ("a".into(), command.into());
        perform(AT, Action::RunOperation { session, operation });
    }

    fn terminal() -> TerminalSnapshot {
        on(|state| state.first_output(state.screens.get(AT).unwrap()))
    }

    fn runs() -> impl Iterator<Item = RunItem> {
        terminal().tabs.into_iter().map(|tab| match tab {
            TabItem::Run { run } => run,
            TabItem::Shell { .. } => panic!("no shell was opened"),
        })
    }

    fn tabs() -> Vec<String> {
        runs().map(|run| run.name).collect()
    }

    /// The name of the tab that is shown.
    fn shown() -> Option<String> {
        let shown = terminal().shown?;
        Some(runs().find(|run| run.id == shown)?.name)
    }

    fn id(command: &str) -> String {
        runs().find(|run| run.name == command).unwrap().id
    }

    fn close(command: &str) {
        let (session, tab) = ("a".into(), id(command));
        perform(AT, Action::CloseTab { session, tab });
    }

    /// The ID of the one question that was asked since the last time.
    fn asked() -> Option<String> {
        crate::controller::shown(AT, u64::MAX);
        on(|state| {
            let mut asked = take(state, AT).into_iter().filter_map(|what| match what {
                ToScreen::Ask { id, .. } => Some(id),
                _ => None,
            });
            let id = asked.next();
            assert!(asked.next().is_none());
            id
        })
    }

    /// Waits until it has ended, and tells the controller, as the run does on the main thread.
    fn end(command: &str) {
        let (id, start) = (id(command), Instant::now());
        let is_active = || on(|state| state.operations.run(&id).is_some_and(Run::is_active));
        while is_active() {
            assert!(start.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(10));
        }
        changed(&id);
    }

    #[test]
    fn what_archiving_stopped_is_told_before_it_can_be_undone() {
        let _app = App::new(&["sleep 60"]);
        start("sleep 60");
        for (session, stopped) in [("b", false), ("a", true)] {
            let session = session.to_owned();
            perform(AT, Action::SetArchived { session, on: true });
            let menus = on(|state| state.menus(state.screens.get(AT).unwrap()));
            assert_eq!(menus.put_away.unwrap().stopped, stopped);
        }
    }

    #[test]
    fn a_command_keeps_its_tab() {
        let _app = App::new(&["true", "echo b", "echo c"]);
        for command in ["true", "echo b", "echo c"] {
            start(command);
            assert_eq!(shown().as_deref(), Some(command));
        }
        end("true");
        let before = id("true");
        start("true");
        assert_ne!(id("true"), before);
        assert_eq!(tabs(), ["true", "echo b", "echo c"]);
        assert_eq!(shown().as_deref(), Some("true"));
    }

    #[test]
    fn a_tab_that_is_closed_makes_room_for_the_one_beside_it() {
        let _app = App::new(&["true", "echo b", "echo c"]);
        for command in ["true", "echo b", "echo c"] {
            start(command);
            end(command);
        }
        let (session, tab) = ("a".into(), id("echo b"));
        perform(AT, Action::ShowTab { session, tab });
        close("echo b");
        assert_eq!(shown().as_deref(), Some("echo c"));
        close("echo c");
        assert_eq!(shown().as_deref(), Some("true"));
        close("true");
        assert_eq!((shown(), tabs()), (None, Vec::new()));
        assert_eq!(asked(), None, "nothing ran");
    }

    #[test]
    fn a_command_that_runs_is_stopped_before_its_tab_goes() {
        let _app = App::new(&["sleep 60"]);
        start("sleep 60");
        close("sleep 60");
        answered(AT, &asked().unwrap(), Answer::Cancelled);
        assert!(on(|state| state.operations.all().all(Run::is_active)));
        close("sleep 60");
        answered(AT, &asked().unwrap(), Answer::Confirmed);
        assert_eq!(tabs(), ["sleep 60"], "it has not ended yet");
        end("sleep 60");
        assert_eq!(tabs(), Vec::<String>::new());
    }

    #[test]
    fn a_command_can_end_while_the_user_is_asked() {
        for (answer, left) in [(Answer::Confirmed, 0), (Answer::Cancelled, 1)] {
            let _app = App::new(&["sleep 1"]);
            start("sleep 1");
            close("sleep 1");
            let question = asked().unwrap();
            end("sleep 1");
            assert_eq!(tabs(), ["sleep 1"]);
            answered(AT, &question, answer);
            assert_eq!(tabs().len(), left);
        }
    }

    #[test]
    fn the_tab_of_a_command_that_cannot_be_stopped_stays() {
        let _app = App::new(&["sleep 60"]);
        start("sleep 60");
        let id = id("sleep 60");
        on(|state| {
            state.close_run(&id);
            let run = state.operations.run(&id).unwrap();
            run.state().course.gave_up();
            state.run_changed(&id);
        });
        assert!(asked().is_some(), "the user is told");
        end("sleep 60");
        assert_eq!(tabs(), ["sleep 60"]);
    }

    #[test]
    fn a_command_can_be_stopped_until_it_was() {
        let _app = App::new(&["sleep 60"]);
        start("sleep 60");
        let id = id("sleep 60");
        let run = || {
            let run = runs().next().unwrap();
            let menus = on(|state| {
                let screen = state.screens.get(AT).unwrap();
                let in_menu = !state.menus(screen).selected.unwrap().runs.is_empty();
                (in_menu, state.operation_items("a").0[0].can_stop)
            });
            assert_eq!(menus, (run.can_stop, run.can_stop), "all go by the same");
            run
        };
        let stop = || {
            let (session, run) = ("a".into(), id.clone());
            perform(AT, Action::StopRun { session, run });
        };
        assert!(run().can_stop);
        on(|state| {
            let run = state.operations.run(&id).unwrap();
            run.state().course.gave_up();
        });
        assert!(run().can_stop, "it did not end");
        stop();
        assert!(!run().can_stop);
        end("sleep 60");
        let ended = run();
        assert!(!ended.can_stop);
        stop();
        assert_eq!(run(), ended);
    }

    #[test]
    fn a_command_can_be_kept_from_beginning_again() {
        for stops in [true, false] {
            let _app = App::new(&["sleep 60"]);
            start("sleep 60");
            let run = || runs().next().unwrap();
            let (session, before) = ("a".to_owned(), run().id);
            let again = Action::RunAgain {
                session: session.clone(),
                run: before.clone(),
            };
            perform(AT, again);
            assert!(run().can_stop, "it is to begin again");
            if stops {
                let run = before.clone();
                perform(AT, Action::StopRun { session, run });
            }
            assert_eq!(run().can_stop, !stops);
            end("sleep 60");
            assert_eq!(run().id == before, stops);
        }
    }

    #[test]
    fn only_a_command_that_ends_by_itself_is_waited_for() {
        let _app = App::new(&["sleep 30", "sleep 31"]);
        on(|state| state.workspace.projects[0].operations[1].kind = Kind::Stays);
        start("sleep 31");
        let work = on(|state| state.work());
        assert_eq!(
            (&work.stays[..], work.goes_on()),
            (&["sleep 31".to_owned()][..], false)
        );
        start("sleep 30");
        let work = on(|state| state.work());
        assert_eq!(
            (&work.runs[..], work.goes_on()),
            (&["sleep 30".to_owned()][..], true)
        );
    }
    #[test]
    fn a_command_can_be_quoted_while_it_runs_and_after_it_failed() {
        let runs_on = "echo one; sleep 60";
        let _app = App::new(&[runs_on, "sleep 61", "echo two; exit 3", "echo three"]);
        let quoted = |command: &str| {
            let run = runs().find(|run| run.name == command).unwrap();
            let (session, id) = ("a".into(), run.id);
            perform(AT, Action::QuoteRun { session, run: id });
            let message = on(|state| {
                state.change_drafts("a", |drafts| {
                    let text = drafts.message.value().text.clone();
                    drafts.message.change(Said::default());
                    text
                })
            });
            assert_eq!(run.can_quote, !message.is_empty(), "{command}");
            message.trim_end().to_owned()
        };
        start(runs_on);
        let begun = Instant::now();
        while !quoted(runs_on).ends_with("\n\n> one") {
            assert!(begun.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(10));
        }
        let running = tr!("operation-quote-running", name = runs_on);
        assert!(quoted(runs_on).starts_with(&running));
        start("sleep 61");
        let silent = tr!("operation-quote-running-empty", name = "sleep 61");
        assert_eq!(quoted("sleep 61"), silent);
        for command in ["echo two; exit 3", "echo three"] {
            start(command);
            end(command);
        }
        assert!(quoted("echo two; exit 3").ends_with("\n\n> two"));
        assert_eq!(quoted("echo three"), "", "it went well");

        let selected = on(|state| {
            let screen = state.screens.get(AT).unwrap();
            state.menus(screen).selected.unwrap()
        });
        let of_menu = |runs: Vec<Named>| runs.into_iter().map(|run| run.id).collect::<Vec<_>>();
        let shown = |is_listed: fn(&RunItem) -> bool| {
            let mut shown: Vec<_> = runs().filter(is_listed).map(|run| run.id).collect();
            shown.reverse();
            shown
        };
        assert_eq!(of_menu(selected.runs_to_quote), shown(|run| run.can_quote));
        assert_eq!(of_menu(selected.runs_again), shown(|run| run.can_run_again));
    }

    #[test]
    fn a_port_stays_while_an_agent_was_told_it() {
        let _app = App::new(&[]);
        on(|state| {
            // Another test may be faster to take it.
            let (port, used) = loop {
                let port = state.port("a").unwrap();
                if let Ok(used) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                    break (port, used);
                }
            };
            let (agent, _heard) = caller(idle());
            state.lives.get_mut("a").unwrap().exchange.agent = Some(agent);
            assert_eq!(state.port("a"), Some(port));
            state.lives.get_mut("a").unwrap().exchange.agent = None;
            assert_ne!(state.port("a"), Some(port));
            drop(used);
        });
    }
}
