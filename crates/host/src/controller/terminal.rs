// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The tabs of the terminal: the commands of a session and its shells, in the order that they were
//! opened in.

use std::path::{Path, PathBuf};
use std::time::Instant;

use redshift_core::errand::quote_shown;
use redshift_core::id::new_id;
use redshift_core::rewind::overlap;
use redshift_core::text::visible;
use redshift_os::after;
use redshift_os::group::Exit;
use redshift_os::shell::own_shell;

use super::operation::{Entry, stuck_words};
use super::question::About;
use super::screen::{Screen, ScreenId};
use super::{State, now, with};
use crate::operation::Stopping;
use crate::shell::{self, Phase, Program, Shell};
use crate::shells;
use crate::snapshot;
use redshift_protocol::contract::{Action, ShellItem, ShellStage, TabItem, TerminalSnapshot};
use redshift_protocol::message::{Question, Running, ToScreen};

/// Seconds that closing a shell waits for a look at what runs there.
const LOOK_PATIENCE: f64 = 0.5;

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
    /// All of the folder that what runs there may change.
    ground: PathBuf,
    /// The user knows that it cannot be stopped.
    is_known_stuck: bool,
    closings: Vec<Closing>,
}

/// A screen has it closed, once a look that began afterwards tells whether something runs there.
struct Closing {
    at: ScreenId,
    look: u64,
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

    /// The names of what runs in those of the session.
    pub(super) fn programs(&self, session: &str) -> Vec<String> {
        self.of(session).flat_map(ShellTab::programs).collect()
    }

    /// What runs, for each shell in which something does.
    pub(super) fn at_work(&self) -> Vec<Vec<Running>> {
        let running = |program: Program| Running {
            id: program.id,
            name: visible(&program.name).into_owned(),
        };
        let all = self.tabs.iter().map(|tab| tab.shell.ran());
        all.filter(|programs| !programs.is_empty())
            .map(|programs| programs.into_iter().map(running).collect())
            .collect()
    }

    /// Has all be looked at in which something can run. Returns the looks.
    pub(super) fn ask_looks(&self) -> Vec<(String, u64)> {
        let running = (self.tabs.iter()).filter(|tab| tab.shell.state().phase == Phase::Runs);
        running
            .map(|tab| (tab.id.clone(), tab.shell.ask_look()))
            .collect()
    }

    /// Whether [`Self::at_work`] is from these looks or later ones.
    pub(super) fn have_looked(&self, looks: &[(String, u64)]) -> bool {
        let has_looked = |tab: &ShellTab, look| tab.shell.has_looked(look);
        (looks.iter()).all(|(id, look)| self.tab(id).is_none_or(|tab| has_looked(tab, *look)))
    }

    fn at<'a>(&'a self, ground: &'a Path) -> impl Iterator<Item = &'a ShellTab> {
        self.tabs.iter().filter(|tab| overlap(&tab.ground, ground))
    }

    /// Those in which something runs that may change `ground`.
    pub(super) fn active_at<'a>(&'a self, ground: &'a Path) -> impl Iterator<Item = &'a ShellTab> {
        self.at(ground).filter(|tab| !tab.shell.ran().is_empty())
    }

    /// Whether the user typed since `moment` in one from which `ground` can be changed.
    pub(super) fn were_typed_in(&self, ground: &Path, moment: Instant) -> bool {
        self.at(ground)
            .any(|tab| tab.shell.line().was_typed_in(moment))
    }

    /// All, as the host ends.
    pub(super) fn close_all(&self) -> Vec<Stopping> {
        self.tabs.iter().map(ShellTab::close).collect()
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

    pub(super) fn programs(&self) -> Vec<String> {
        let ran = self.shell.ran().into_iter();
        ran.map(|program| visible(&program.name).into_owned())
            .collect()
    }

    pub(super) fn close(&self) -> Stopping {
        self.shell.close();
        Stopping::Shell(self.shell.clone())
    }

    /// Of the program in front, or else of the shell.
    fn name(&self) -> String {
        let front = self.shell.state().ran.first().cloned();
        let name = front.map(|program| program.name);
        let name = name.unwrap_or_else(|| shell::name_of(&own_shell()));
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
            meaning: snapshot::shell_meaning(&stage),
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
                let open = self.shells.tab(&tab);
                if open.is_some_and(|open| open.session == session) {
                    self.begin_closing(at, &tab);
                } else {
                    self.ask_to_close_run(at, &session, tab);
                }
            }
            Action::QuoteShell { shell, text } => {
                let session = self.shells.tab(&shell).map(|open| open.session.clone());
                let text = quote_shown(&text);
                if let Some(session) = session
                    && !text.is_empty()
                {
                    self.quote(at, &session, &text);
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
            let ground = self.workspace.ground_of(entry)?.to_path_buf();
            Some((shell::command(folder, &project.path, port), ground))
        });
        let Some((command, ground)) = command else {
            return;
        };
        let id = new_id();
        let report = {
            let id = id.clone();
            move || changed(&id)
        };
        let shell = match Shell::new(session, command, report) {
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
            ground,
            is_known_stuck: false,
            closings: Vec::new(),
        });
        self.show_tab(at, session, id.clone());
        self.send_to(at, ToScreen::ShowTerminal { shell: Some(id) });
    }

    /// What ran at the last look may be old, and the next one may take long.
    fn begin_closing(&mut self, at: ScreenId, id: &str) {
        let Some(tab) = self.shells.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        if tab.closings.iter().any(|closing| closing.at == at) {
            return;
        }
        let look = tab.shell.ask_look();
        tab.closings.push(Closing { at, look });
        self.go_on_closing(id);
        let is_open = |tab: &ShellTab| tab.closings.iter().any(|closing| closing.look == look);
        if self.shells.tab(id).is_some_and(is_open) {
            let id = id.to_owned();
            after(LOOK_PATIENCE, move || {
                with(|state| state.close_without_look(&id, look));
                super::refresh_soon();
            });
        }
    }

    fn go_on_closing(&mut self, id: &str) {
        let Some(tab) = self.shells.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        let shell = &tab.shell;
        let looked: Vec<Closing> = tab
            .closings
            .extract_if(.., |closing| shell.has_looked(closing.look))
            .collect();
        if looked.is_empty() {
            return;
        }
        if shell.ran().is_empty() {
            self.close_shell(id);
        } else {
            self.ask_to_close(id, looked);
        }
    }

    /// Something may run there.
    fn close_without_look(&mut self, id: &str, look: u64) {
        let Some(tab) = self.shells.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        let late = tab.closings.extract_if(.., |closing| closing.look == look);
        let late = late.collect();
        self.ask_to_close(id, late);
    }

    fn ask_to_close(&mut self, id: &str, closings: Vec<Closing>) {
        for Closing { at, .. } in closings {
            self.ask_user(at, About::CloseShell { shell: id.into() });
        }
    }

    /// Its tab goes once all that was started there has ended.
    pub(super) fn close_shell(&mut self, id: &str) {
        let Some(tab) = self.shells.tab(id) else {
            return;
        };
        if tab.shell.is_active() {
            tab.shell.close();
        } else {
            self.drop_tab(id);
        }
    }

    /// `None` if nothing runs in it any more. The names are those of the last look.
    pub(super) fn question_of_shell(&self, id: &str) -> Option<Question> {
        let shell = &self.shells.tab(id)?.shell;
        // First, as what ran is replaced with the look.
        let is_unsure = shell.awaits_look();
        let programs = shell.ran();
        let names: Vec<_> = (programs.iter())
            .map(|program| visible(&program.name))
            .collect();
        let (title, message) = if !names.is_empty() {
            (
                tr!("terminal-close-title", names = names.join(", ")),
                tr!("terminal-close-message", count = names.len()),
            )
        } else if is_unsure {
            (
                tr!("terminal-close-unsure-title"),
                tr!("terminal-close-unsure-message"),
            )
        } else {
            return None;
        };
        Some(Question::Confirm {
            title,
            message,
            button: tr!("terminal-close-button"),
        })
    }

    /// Those of the session, whatever runs there.
    pub(super) fn close_shells(&self, session: &str) -> Vec<Stopping> {
        self.shells.of(session).map(ShellTab::close).collect()
    }

    fn shell_changed(&mut self, id: &str) {
        self.go_on_closing(id);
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
        let gone: Vec<ShellTab> = (self.shells.tabs)
            .extract_if(.., |tab| tab.id == id)
            .collect();
        for tab in gone {
            // Nobody can tell later what was done there.
            self.mark_operated(&tab.ground);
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

    use super::super::question::answered;
    use super::super::testing::{take, with_sessions};
    use super::super::{STATE, add_screen, close_screen, open_screen, perform};
    use super::*;
    use crate::leftovers;
    use crate::shell::tests::{show, show_at, type_line, type_line_at};
    use redshift_protocol::contract::{Departure, DepartureStage};
    use redshift_protocol::message::{Answer, Wish};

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
        open_at(AT)
    }

    fn open_at(at: ScreenId) -> String {
        let session = "a".into();
        perform(at, Action::NewShell { session });
        crate::controller::shown(at, u64::MAX);
        let shell = on(|state| {
            take(state, at).into_iter().find_map(|what| match what {
                ToScreen::ShowTerminal { shell } => shell,
                _ => None,
            })
        });
        shell.expect("the screen is to show it")
    }

    fn close(tab: &str) {
        press_close(tab);
        await_look(tab);
    }

    /// Has what was asked for come back, and the controller hear of it.
    fn await_look(tab: &str) {
        let shell = on(|state| state.shells.tab(tab).map(|open| open.shell.clone()));
        if let Some(shell) = shell {
            let start = Instant::now();
            while shell.awaits_look() {
                assert!(start.elapsed() < PATIENCE);
                std::thread::sleep(Duration::from_millis(10));
            }
            changed(tab);
        }
    }

    /// Without waiting for a look at what runs there.
    fn press_close(tab: &str) {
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
    fn what_was_selected_goes_into_the_message_as_a_quotation() {
        let _app = App::new();
        let shell = open();
        let quote = |shell: &str, text: &str| {
            let (shell, text) = (shell.into(), text.into());
            perform(AT, Action::QuoteShell { shell, text });
        };
        quote("another", "a");
        quote(&shell, "\n");
        quote(&shell, "a\u{200B}\nb\n");
        quote(&shell, "c");
        let message =
            on(|state| state.change_drafts("a", |drafts| drafts.message.value().text.clone()));
        assert_eq!(message.trim_end(), "> a⟨U+200B⟩\n> b\n\n> c");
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
        type_line(&shell, "trap '' HUP; exec /bin/sleep 60");
        let start = Instant::now();
        while shell.programs() != ["sleep"] {
            assert!(start.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(stage(&id), ShellStage::Goes);
        close(&id);
        let (question, _) = asked().expect("sleep would be ended");
        answered(AT, &question, Answer::Confirmed);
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

    /// Has "sleep" run in the place of the shell.
    fn sleep(id: &str) -> Shell {
        let shell = shell(id);
        show(&shell, 80);
        type_line(&shell, "exec /bin/sleep 60");
        let start = Instant::now();
        while shell.ran().iter().all(|program| program.name != "sleep") {
            assert!(start.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(10));
        }
        changed(id);
        shell
    }

    /// What the screen is asked, if anything, and by which ID.
    fn asked() -> Option<(String, String)> {
        asked_at(AT)
    }

    fn asked_at(at: ScreenId) -> Option<(String, String)> {
        crate::controller::shown(at, u64::MAX);
        on(|state| {
            let shown = take(state, at).into_iter();
            let mut asked = shown.filter_map(|what| match what {
                ToScreen::Ask {
                    id,
                    question: Question::Confirm { title, message, .. },
                } => Some((id, format!("{title} {message}"))),
                _ => None,
            });
            asked.next()
        })
    }

    #[test]
    fn a_shell_is_closed_without_a_question_unless_something_runs_there() {
        let _app = App::new();
        let id = open();
        let shell = sleep(&id);
        close(&id);
        let (question, text) = asked().expect("sleep would be ended");
        assert!(text.contains("sleep"), "{text}");
        answered(AT, &question, Answer::Cancelled);
        assert_eq!(shell.state().phase, Phase::Runs);
        close(&id);
        let (question, _) = asked().unwrap();
        answered(AT, &question, Answer::Confirmed);
        reach(&id, &shell, Phase::Over);
        assert_eq!(tabs(), NONE);

        let id = open();
        close(&id);
        assert_eq!((asked(), tabs().len()), (None, 0), "it did not begin");
    }

    #[test]
    fn who_closes_a_shell_is_asked_if_what_runs_there_is_not_known_in_time() {
        let _app = App::new();
        for (ran, found, words) in [
            (&[] as &[&str], &["vim"] as &[&str], "vim"),
            (&["less"], &[], "less"),
        ] {
            let id = open();
            let shell = shell(&id);
            shell.pretend_to_run();
            shell.pretend_to_look(ran);
            press_close(&id);
            press_close(&id);
            assert_eq!(asked(), None, "the look may return yet");
            let look = on(|state| state.shells.tab(&id).unwrap().closings[0].look);
            on(|state| state.close_without_look(&id, look));
            let (question, text) = asked().expect("something may run");
            assert!(
                !text.contains("vim") && !text.contains("terminal-close"),
                "{text}"
            );
            assert_eq!(text.contains("less"), !ran.is_empty(), "{text}");
            answered(AT, &question, Answer::Cancelled);
            assert_eq!(asked(), None, "once for both");
            // The look returned after all.
            shell.pretend_to_look(found);
            changed(&id);
            assert_eq!(asked(), None);

            press_close(&id);
            shell.pretend_to_look(&[words]);
            changed(&id);
            let (question, text) = asked().unwrap();
            assert!(text.contains(words), "{text}");
            answered(AT, &question, Answer::Cancelled);
            on(|state| state.close_without_look(&id, look + 1));
            assert_eq!(asked(), None, "it was decided before");

            press_close(&id);
            shell.pretend_to_look(&[]);
            assert!(!shell.state().closes());
            changed(&id);
            assert!(shell.state().closes(), "nothing runs");
            shell.state().phase = Phase::Waits;
        }
    }

    #[test]
    fn the_app_does_not_quit_before_a_look_that_began_after_all_was_quiet() {
        let _app = App::new();
        let id = open();
        let shell = shell(&id);
        shell.pretend_to_run();
        let start = Instant::now();
        let second = |second: u64| {
            crate::controller::shown(AT, u64::MAX);
            on(|state| {
                state.look_at_departure(start + Duration::from_secs(second));
                take(state, AT).contains(&ToScreen::Done)
            })
        };
        let wish = Wish {
            purpose: Departure::Update,
            agreed: Vec::new(),
        };
        on(|state| state.depart(wish));
        assert!((0..10).all(|at| !second(at)));
        assert!(
            !shell.awaits_look(),
            "not before it was quiet for long enough"
        );
        assert!((10..60).all(|at| !second(at)), "the look does not return");
        shell.pretend_to_look(&["vim"]);
        assert!((60..90).all(|at| !second(at)), "it found something");
        shell.pretend_to_look(&[]);
        assert!((90..101).all(|at| !second(at)), "it is quiet anew");
        assert!(shell.awaits_look());
        shell.pretend_to_look(&[]);
        assert!(second(101));
        shell.state().phase = Phase::Waits;
    }

    /// Has `seconds` pass for the app that is to quit, and then the looks that it asked for. Returns
    /// whether it is told to.
    fn passes(seconds: u32) -> bool {
        crate::controller::shown(AT, u64::MAX);
        let start = Instant::now();
        let at = |second: u32| start + Duration::from_secs(second.into());
        let shells: Vec<Shell> = on(|state| {
            for second in 0..seconds {
                state.look_at_departure(at(second));
            }
            let tabs = state.shells.tabs.iter();
            tabs.map(|tab| tab.shell.clone()).collect()
        });
        while shells.iter().any(Shell::awaits_look) {
            assert!(start.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(10));
        }
        on(|state| {
            state.look_at_departure(at(seconds));
            take(state, AT).contains(&ToScreen::Done)
        })
    }

    fn stage_of_departure() -> DepartureStage {
        let screen = |state: &State| state.departure_item(state.screens.get(AT).unwrap());
        on(|state| screen(state).unwrap().stage)
    }

    #[test]
    fn the_app_does_not_quit_while_a_program_runs_that_the_user_did_not_agree_to_end() {
        let _app = App::new();
        let id = open();
        let shell = shell(&id);
        show(&shell, 80);
        // Each program gets a group of its own.
        type_line(&shell, "set -m; /bin/sleep 60 &");
        let runs = |what: &str, count: usize| {
            let start = Instant::now();
            while shell.ran().len() != count {
                assert!(start.elapsed() < PATIENCE, "{what}: {:?}", shell.ran());
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        runs("the first", 1);
        let agreed = on(|state| state.work().programs());
        let wish = Wish {
            purpose: Departure::Quit,
            agreed,
        };
        on(|state| state.depart(wish.clone()));
        assert_eq!(stage_of_departure(), DepartureStage::Ending);
        assert!(passes(12), "the user agreed");

        on(|state| state.depart(wish.clone()));
        type_line(&shell, "kill %1; wait; /bin/sleep 60 &");
        let first = wish.agreed.clone();
        let start = Instant::now();
        while shell.ran().is_empty() || shell.ran()[0].id == first[0] {
            assert!(start.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!passes(60), "another with the same name in the same shell");
        assert_eq!(stage_of_departure(), DepartureStage::Programs);
        type_line(&shell, "kill %1 %2; wait");
        runs("the end", 0);
        assert!(passes(12));

        on(|state| state.depart(wish));
        type_line(&shell, "/bin/sleep 60 &");
        let start = Instant::now();
        while shell.programs().is_empty() {
            assert!(start.elapsed() < PATIENCE);
        }
        assert!(
            !passes(12),
            "also if it began since the last look: {:?}, {:?}, {:?}",
            shell.programs(),
            shell.ran(),
            shell.state().phase
        );
    }

    #[test]
    fn what_runs_in_a_shell_is_named_before_it_is_ended() {
        let _app = App::new();
        let waits = open();
        show(&shell(&waits), 80);
        reach(&waits, &shell(&waits), Phase::Runs);
        let nothing = on(|state| (state.work().needs_consent(), state.is_operated("a")));
        assert_eq!(nothing, (false, false), "a shell that waits is not counted");
        assert!(!on(|state| state.is_at_rest("a")), "but the user is there");

        let shell = sleep(&open());
        on(|state| {
            let work = state.work();
            assert_eq!(work.in_shells(), ["sleep"]);
            assert!(work.needs_consent() && !work.goes_on());
            assert!(state.is_operated("a"));
            assert_eq!(state.stops("a"), ["sleep"]);
            let parts = state.about_stopping(["a"].into_iter());
            assert!(parts.concat().contains("sleep"), "{parts:?}");
        });
        let stopped = on(|state| state.stop_around("a"));
        assert_eq!(stopped.len(), 1, "the one that waits goes on");
        assert!(stopped[0].wait());
        assert_eq!(shell.state().phase, Phase::Over);
    }

    #[test]
    fn archiving_ends_the_shells_and_asks_if_something_runs_there() {
        let _app = App::new();
        let id = open();
        let shell = sleep(&id);
        let archive = || {
            let (session, on) = ("a".into(), true);
            perform(AT, Action::SetArchived { session, on });
        };
        let is_archived = || on(|state| state.workspace.session("a").unwrap().archived);
        archive();
        assert!(!is_archived());
        let (question, text) = asked().unwrap();
        assert!(text.contains("sleep"), "{text}");
        answered(AT, &question, Answer::Confirmed);
        assert!(is_archived());
        reach(&id, &shell, Phase::Over);
    }

    #[test]
    fn a_shell_that_was_opened_from_another_mac_is_guarded_as_one_of_this() {
        let _app = App::new();
        let far = add_screen().unwrap();
        open_screen(far, "en", None);
        let session = "a".into();
        perform(far, Action::SelectSession { session });
        let id = open_at(far);
        assert_eq!(tabs(), [&*id], "the window has the tab too");
        assert!(!on(|state| state.is_at_rest("a")), "its worktree stays");

        let shell = shell(&id);
        show_at(far, &shell, 80);
        type_line_at(far, &shell, "exec /bin/sleep 60");
        let start = Instant::now();
        while shell.ran().iter().all(|program| program.name != "sleep") {
            assert!(start.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(10));
        }
        let group = shell.ran()[0].group;
        assert!(leftovers::recorded(group).is_some_and(|all| all.contains(&group)));
        assert!(on(|state| state.work().needs_consent()));
        let wish = Wish {
            purpose: Departure::Quit,
            agreed: Vec::new(),
        };
        on(|state| state.depart(wish));
        assert!(!passes(12), "nobody agreed to end it");
        assert_eq!(stage_of_departure(), DepartureStage::Programs);
        on(State::stay);

        let close = || {
            let (session, tab) = ("a".into(), id.clone());
            perform(far, Action::CloseTab { session, tab });
            await_look(&id);
        };
        close();
        assert_eq!(asked(), None, "who closes it is asked");
        let (question, text) = asked_at(far).expect("sleep would be ended");
        assert!(text.contains("sleep"), "{text}");
        answered(far, &question, Answer::Cancelled);
        close_screen(far);
        assert_eq!(tabs(), [&*id], "it goes on without the other Mac");
        assert_eq!(shell.state().phase, Phase::Runs);
    }

    #[test]
    fn a_push_waits_for_the_user_who_typed_in_a_shell_meanwhile() {
        let _app = App::new();
        let id = open();
        let shell = shell(&id);
        show(&shell, 80);
        let began = Instant::now();
        let typed = || on(|state| state.was_typed_around("a", began));
        assert!(!typed());
        type_line(&shell, "true");
        assert!(typed());
        assert!(!on(|state| state.was_typed_around("a", Instant::now())));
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
