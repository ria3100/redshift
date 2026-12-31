// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The tabs of the terminal: the commands of a session and its shells, in the order that they were
//! opened in.

use redshift_core::id::new_id;
use redshift_core::text::visible;
use redshift_os::group::Exit;
use redshift_os::shell::own_shell;

use super::operation::{Entry, stuck_words};
use super::screen::{Screen, ScreenId};
use super::{State, now, with};
use crate::contract::{Action, ShellItem, ShellStage, TabItem, TerminalSnapshot};
use crate::message::ToScreen;
use crate::shell::{self, Phase, Shell};
use crate::shells;

/// What a screen has of the terminal.
pub(super) struct SentOutput {
    /// Without lines.
    rest: TerminalSnapshot,
    end: u64,
    /// The line that was not complete.
    open: Vec<String>,
}

/// A shell that the user types into.
pub(super) struct ShellTab {
    /// No other shell ever has it.
    id: String,
    session: String,
    /// Among the tabs of all sessions.
    place: u64,
    /// Seconds since 1970.
    since: i64,
    shell: Shell,
    /// The user knows that it cannot be stopped.
    is_known_stuck: bool,
}

#[derive(Default)]
pub(crate) struct Shells {
    tabs: Vec<ShellTab>,
    places: u64,
}

impl Shells {
    pub(super) fn next_place(&mut self) -> u64 {
        self.places += 1;
        self.places
    }

    fn of<'a>(&'a self, session: &'a str) -> impl Iterator<Item = &'a ShellTab> {
        self.tabs.iter().filter(move |tab| tab.session == session)
    }

    fn tab(&self, id: &str) -> Option<&ShellTab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    /// Whether the session has one that did not end.
    pub(super) fn are_open(&self, session: &str) -> bool {
        self.of(session)
            .any(|tab| tab.shell.state().phase != Phase::Over)
    }

    /// Ends those of a session that is gone.
    pub(super) fn forget(&mut self, session: &str) {
        for tab in self.tabs.extract_if(.., |tab| tab.session == session) {
            tab.let_go();
        }
    }
}

impl ShellTab {
    /// Ends it if it runs, and has nobody see it any more.
    fn let_go(self) {
        self.shell.close();
        shells::close(&self.id);
    }

    /// Of the program in front, or else of the shell.
    fn name(&self) -> String {
        let front = self.shell.state().ran.first().cloned();
        let name = front.unwrap_or_else(|| shell::name_of(&own_shell()));
        visible(&name).into_owned()
    }

    fn item(&self) -> ShellItem {
        let name = self.name();
        let shell = self.shell.state();
        let reason = match (&shell.problem, shell.failure) {
            (Some(problem), _) => Some(tr!(
                "terminal-not-started",
                reason = visible(problem).into_owned()
            )),
            (None, Some(Exit::Code(code))) => Some(tr!("terminal-ended", code = code.to_string())),
            (None, Some(Exit::Signal(signal))) => {
                Some(tr!("terminal-ended-by-signal", signal = signal.to_string()))
            }
            (None, None) => None,
        };
        let stage = match (reason, shell.phase) {
            (Some(reason), Phase::Over) => ShellStage::Ended { reason },
            (_, Phase::Ends) => ShellStage::Stops,
            (_, Phase::Stuck) => ShellStage::Stuck,
            _ => ShellStage::Goes,
        };
        ShellItem {
            id: self.id.clone(),
            name,
            stage,
        }
    }
}

enum Tab<'a> {
    Run(&'a Entry),
    Shell(&'a ShellTab),
}

impl Tab<'_> {
    fn id(&self) -> &str {
        match self {
            Self::Run(entry) => &entry.id,
            Self::Shell(tab) => &tab.id,
        }
    }

    fn place(&self) -> u64 {
        match self {
            Self::Run(entry) => entry.place,
            Self::Shell(tab) => tab.place,
        }
    }

    fn since(&self) -> i64 {
        match self {
            Self::Run(entry) => entry.since,
            Self::Shell(tab) => tab.since,
        }
    }
}

/// The shell `id` went on.
fn changed(id: &str) {
    with(|state| state.shell_changed(id));
    super::refresh_soon();
}

impl State {
    pub(super) fn perform_tab(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::NewShell { session } => self.new_shell(at, &session),
            Action::ShowTab { session, tab } => {
                if self.tabs(&session).iter().any(|other| other.id() == tab) {
                    self.show_tab(at, &session, tab);
                }
            }
            Action::CloseTab { session, tab } => {
                if self.shells.of(&session).any(|other| other.id == tab) {
                    self.close_shell(&tab);
                } else {
                    self.ask_to_close_run(at, &session, tab);
                }
            }
            // The others are done before they get here.
            _ => {}
        }
    }

    fn new_shell(&mut self, at: ScreenId, session: &str) {
        if self.cannot_run(session).is_some() {
            return;
        }
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.unarchive();
        }
        let port = self.port(session);
        let command = self.workspace.session(session).and_then(|entry| {
            let folder = self.workspace.folder_of(entry)?;
            let project = self.workspace.project(&entry.project)?;
            Some(shell::command(folder, &project.path, port))
        });
        let Some(command) = command else {
            return;
        };
        let id = new_id();
        let report = {
            let id = id.clone();
            move || changed(&id)
        };
        let shell = match Shell::new(command, report) {
            Ok(shell) => shell,
            Err(error) => {
                let reason = error.to_string();
                return self.tell_user(Some(at), || {
                    let title = tr!("terminal-not-started", reason = reason.clone());
                    (title, String::new())
                });
            }
        };
        // Before a screen hears of it and asks for what it shows.
        shells::open(id.clone(), shell.line().clone());
        let place = self.shells.next_place();
        self.shells.tabs.push(ShellTab {
            id: id.clone(),
            session: session.to_owned(),
            place,
            since: now(),
            shell,
            is_known_stuck: false,
        });
        self.show_tab(at, session, id.clone());
        self.send_to(at, ToScreen::ShowTerminal { shell: Some(id) });
    }

    /// Its tab goes once all that was started there has ended.
    fn close_shell(&mut self, id: &str) {
        let Some(tab) = self.shells.tab(id) else {
            return;
        };
        if tab.shell.is_active() {
            tab.shell.close();
        } else {
            self.drop_tab(id);
        }
    }

    fn shell_changed(&mut self, id: &str) {
        let Some(tab) = self.shells.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        let (phase, went_well) = {
            let state = tab.shell.state();
            let went_well = state.problem.is_none() && state.failure.is_none();
            (state.phase, went_well)
        };
        let is_stuck = phase == Phase::Stuck;
        let is_news = is_stuck && !tab.is_known_stuck;
        tab.is_known_stuck = is_stuck;
        if is_news {
            let name = tab.name();
            self.tell_user(None, || stuck_words(name.clone()));
        }
        // What went wrong is to be seen.
        if phase == Phase::Over && went_well {
            self.drop_tab(id);
        }
    }

    /// Those of the session, in their order.
    fn tabs<'a>(&'a self, session: &'a str) -> Vec<Tab<'a>> {
        let runs = self.operations.of(session).map(Tab::Run);
        let mut tabs: Vec<Tab<'_>> = runs
            .chain(self.shells.of(session).map(Tab::Shell))
            .collect();
        tabs.sort_by_key(Tab::place);
        tabs
    }

    pub(super) fn show_tab(&mut self, at: ScreenId, session: &str, tab: String) {
        if let Some(screen) = self.screens.get_mut(at) {
            screen.visit_mut(session).tab = Some(tab);
        }
    }

    /// The one that the user chose, or else the last that began.
    fn shown_tab<'a>(&'a self, screen: &Screen, session: &'a str) -> Option<Tab<'a>> {
        let chosen = screen.visit(session).and_then(|visit| visit.tab.as_deref());
        let mut tabs = self.tabs(session);
        let at = chosen
            .and_then(|chosen| tabs.iter().position(|tab| tab.id() == chosen))
            .or_else(|| {
                let all = tabs.iter().enumerate();
                let last = all.max_by_key(|(_, tab)| (tab.since(), tab.place()));
                last.map(|(at, _)| at)
            })?;
        Some(tabs.swap_remove(at))
    }

    /// Screens that showed it go to the tab after it, or else the one before.
    pub(super) fn drop_tab(&mut self, id: &str) {
        let session = (self.operations.entry(id).map(|entry| &entry.session))
            .or_else(|| Some(&self.shells.tab(id)?.session));
        let Some(session) = session.cloned() else {
            return;
        };
        let tabs = self.tabs(&session);
        let next = tabs.iter().position(|tab| tab.id() == id).and_then(|at| {
            let before = at.checked_sub(1);
            tabs.get(at + 1).or_else(|| tabs.get(before?))
        });
        let next = next.map(|tab| tab.id().to_owned());
        for at in self.screens.ids() {
            let showed = (self.screens.get(at))
                .and_then(|screen| self.shown_tab(screen, &session))
                .is_some_and(|tab| tab.id() == id);
            if showed && let Some(screen) = self.screens.get_mut(at) {
                screen.visit_mut(&session).tab.clone_from(&next);
            }
        }
        self.operations.remove(id);
        for tab in self.shells.tabs.extract_if(.., |tab| tab.id == id) {
            tab.let_go();
        }
    }

    fn tab_item(&self, tab: &Tab<'_>) -> TabItem {
        match tab {
            Tab::Run(entry) => TabItem::Run {
                run: self.run_item(entry),
            },
            Tab::Shell(tab) => TabItem::Shell { shell: tab.item() },
        }
    }

    pub(super) fn first_output(&self, screen: &Screen) -> TerminalSnapshot {
        self.output(screen, None).0
    }

    /// What the terminal shows, as far as the screen does not have it.
    pub(super) fn new_output(&mut self, at: ScreenId) -> Option<TerminalSnapshot> {
        let made = self.made_for(at, |screen| {
            let is_shown = screen.terminal_shown;
            is_shown.then(|| self.output(screen, screen.feed.sent_output()))
        });
        let (snapshot, end) = made.flatten()?;
        let screen = self.screens.get(at)?;
        let rest = TerminalSnapshot {
            lines: Vec::new(),
            from: 0,
            ..snapshot.clone()
        };
        if let Some(sent) = screen.feed.sent_output()
            && sent.rest == rest
            && sent.end == end
            && sent.open == snapshot.lines
        {
            return None;
        }
        let complete = usize::try_from(end - snapshot.from).unwrap_or_default();
        let open = snapshot.lines.get(complete..).unwrap_or_default().to_vec();
        let sent = SentOutput { rest, end, open };
        self.screens.get_mut(at)?.feed.set_sent_output(sent);
        Some(snapshot)
    }

    /// The snapshot, and the number after its last complete line.
    fn output(&self, screen: &Screen, sent: Option<&SentOutput>) -> (TerminalSnapshot, u64) {
        let session = screen.selected.as_deref();
        let project = session
            .and_then(|session| self.workspace.session(session))
            .and_then(|entry| self.workspace.project(&entry.project));
        let tabs = session.map_or_else(Vec::new, |id| self.tabs(id));
        let shown = session.and_then(|session| self.shown_tab(screen, session));
        let mut snapshot = TerminalSnapshot {
            sidebar: screen.sidebar_shown,
            session: session.map(str::to_owned),
            tabs: tabs.iter().map(|tab| self.tab_item(tab)).collect(),
            shown: shown.as_ref().map(|tab| tab.id().to_owned()),
            shell_obstacle: session.and_then(|session| self.cannot_run(session)),
            first: 0,
            from: 0,
            lines: Vec::new(),
            project: project.map(|project| project.id.clone()),
            has_operations: project.is_some_and(|project| !project.operations.is_empty()),
            option_is_meta: self.agents.settings.option_is_meta,
        };
        let Some(Tab::Run(entry)) = shown else {
            return (snapshot, 0);
        };
        let state = entry.run.state();
        let sent = sent.filter(|sent| sent.rest.shown == snapshot.shown);
        snapshot.first = state.output.first();
        snapshot.from = sent.map_or(0, |sent| sent.end).max(snapshot.first);
        snapshot.lines = state.output.lines_from(snapshot.from);
        (snapshot, state.output.end())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use redshift_core::operation::{Kind, Operation};

    use super::super::testing::{take, with_sessions};
    use super::super::{STATE, perform};
    use super::*;
    use crate::shell::tests::{show, type_line};

    const AT: ScreenId = ScreenId::WINDOW;
    const NONE: [&str; 0] = [];
    const PATIENCE: Duration = Duration::from_secs(20);

    /// The session "a" of a project with the command "true".
    struct App(PathBuf);

    impl App {
        fn new() -> Self {
            let (mut state, data) = with_sessions();
            state.workspace.projects[0].operations = vec![Operation {
                id: "true".into(),
                name: "true".into(),
                command: "true".into(),
                kind: Kind::Ends,
            }];
            STATE.set(Some(state));
            Self(data)
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            on(|state| state.shells.forget("a"));
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    fn open() -> String {
        let session = "a".into();
        perform(AT, Action::NewShell { session });
        crate::controller::shown(AT, u64::MAX);
        let shell = on(|state| {
            take(state, AT).into_iter().find_map(|what| match what {
                ToScreen::ShowTerminal { shell } => shell,
                _ => None,
            })
        });
        shell.expect("the screen is to show it")
    }

    fn close(tab: &str) {
        let (session, tab) = ("a".into(), tab.into());
        perform(AT, Action::CloseTab { session, tab });
    }

    fn terminal() -> TerminalSnapshot {
        on(|state| state.first_output(state.screens.get(AT).unwrap()))
    }

    fn tabs() -> Vec<String> {
        let tabs = terminal().tabs.into_iter();
        tabs.map(|tab| match tab {
            TabItem::Run { run } => run.name,
            TabItem::Shell { shell } => shell.id,
        })
        .collect()
    }

    fn shell(id: &str) -> Shell {
        on(|state| state.shells.tab(id).unwrap().shell.clone())
    }

    /// Waits for the phase, and tells the controller, as the shell does on the main thread.
    fn reach(id: &str, shell: &Shell, phase: Phase) {
        let start = Instant::now();
        while shell.state().phase != phase {
            assert!(start.elapsed() < PATIENCE, "never {phase:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
        changed(id);
    }

    #[test]
    fn shells_and_commands_share_one_row_of_tabs() {
        let _app = App::new();
        let one = open();
        let (session, operation) = ("a".into(), "true".into());
        perform(AT, Action::RunOperation { session, operation });
        let two = open();
        assert_eq!(tabs(), [&*one, "true", &*two]);
        assert_eq!(terminal().shown.as_deref(), Some(&*two));
        let (session, tab) = ("a".into(), one.clone());
        perform(AT, Action::ShowTab { session, tab });
        assert_eq!(terminal().shown.as_deref(), Some(&*one));
        close(&one);
        assert_eq!(tabs(), ["true", &*two], "it never ran, so it goes at once");
        assert_ne!(terminal().shown, Some(two), "the one beside it is shown");
    }

    #[test]
    fn a_tab_stays_until_all_in_the_shell_has_ended() {
        let _app = App::new();
        let id = open();
        let shell = shell(&id);
        show(&shell, 80);
        reach(&id, &shell, Phase::Runs);
        close(&id);
        reach(&id, &shell, Phase::Over);
        assert_eq!(tabs(), NONE);
    }

    #[test]
    fn a_shell_that_ended_well_takes_its_tab_along_and_another_says_why() {
        let _app = App::new();
        for (line, left) in [("exit", 0), ("exit 7", 1)] {
            let id = open();
            let shell = shell(&id);
            show(&shell, 80);
            type_line(&shell, line);
            reach(&id, &shell, Phase::Over);
            assert_eq!(tabs().len(), left, "{line}");
        }
        let Some(TabItem::Shell { shell }) = terminal().tabs.pop() else {
            panic!("no shell");
        };
        assert!(matches!(shell.stage, ShellStage::Ended { reason } if reason.contains('7')));
        close(&shell.id);
        assert_eq!(tabs(), NONE);
    }

    fn stage(id: &str) -> ShellStage {
        let shells = terminal().tabs.into_iter().filter_map(|tab| match tab {
            TabItem::Shell { shell } => Some(shell),
            TabItem::Run { .. } => None,
        });
        let mut found = shells.filter(|shell| shell.id == id);
        found.next().expect("it has a tab").stage
    }

    #[test]
    fn a_shell_that_takes_its_time_to_end_shows_that() {
        let _app = App::new();
        let id = open();
        assert_eq!(stage(&id), ShellStage::Goes, "it waits for a screen");
        let shell = shell(&id);
        show(&shell, 80);
        type_line(&shell, "trap '' HUP; exec sleep 60");
        let start = Instant::now();
        while shell.programs() != ["sleep"] {
            assert!(start.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(stage(&id), ShellStage::Goes);
        close(&id);
        reach(&id, &shell, Phase::Ends);
        assert_eq!(stage(&id), ShellStage::Stops);
        reach(&id, &shell, Phase::Over);
        assert_eq!(tabs(), NONE);
    }

    #[test]
    fn the_user_is_told_once_of_a_shell_that_cannot_be_ended() {
        let _app = App::new();
        let id = open();
        let shell = shell(&id);
        let told = || {
            on(|state| {
                let shown = take(state, AT).into_iter();
                shown
                    .filter(|what| matches!(what, ToScreen::Ask { .. }))
                    .count()
            })
        };
        told();
        shell.state().phase = Phase::Stuck;
        changed(&id);
        assert_eq!(stage(&id), ShellStage::Stuck);
        assert_eq!(told(), 1);
        changed(&id);
        assert_eq!(told(), 0);
        shell.state().phase = Phase::Waits;
    }

    #[test]
    fn a_shell_goes_with_its_session() {
        let _app = App::new();
        let id = open();
        let shell = shell(&id);
        show(&shell, 80);
        reach(&id, &shell, Phase::Runs);
        on(|state| state.forget("a"));
        reach(&id, &shell, Phase::Over);
    }

    #[test]
    fn no_shell_opens_where_there_is_no_folder() {
        let _app = App::new();
        on(|state| {
            let session = state.workspace.session_mut("a").unwrap();
            session.place = redshift_core::workspace::Place::NewWorktree;
        });
        assert!(terminal().shell_obstacle.is_some());
        let session = "a".into();
        perform(AT, Action::NewShell { session });
        assert_eq!(tabs(), NONE);
    }
}
