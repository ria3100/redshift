// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What belongs to one screen: what is selected and open there, and what it was sent. All else is
//! the same for every screen.

use std::collections::HashMap;

use redshift_core::agent::AgentId;
use redshift_core::sidebar::{Held, View};

use super::bots::{Remembered, Sheet as BotSheet};
use super::branches::Listing;
use super::draft::Copies;
use super::find::Finding;
use super::mention::Asking;
use super::now;
use super::operation::Sheet as CommandSheet;
use super::put_away::Undoable;
use super::question::Questions;
use super::schedule::{History, OnlyBot, Sheet as ScheduleSheet};
use super::sheets::Told;
use super::show::Feed;
use super::start::Pick;
use crate::changes::Changes;
use crate::exchange::{Done, Opened};
use redshift_i18n::language;
use redshift_protocol::contract::{
    BotSaved, Completing, CompletionList, ComposePlace, Panels, SidePanel, SidebarPlace,
};
use redshift_protocol::message::{Listed, Sight};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenId(u32);

impl ScreenId {
    /// The app's own window, with its menus and the settings. It is kept while no app has it.
    pub const WINDOW: Self = Self(0);
    #[cfg(test)]
    pub(crate) const OTHER: Self = Self(1);

    /// It is on another Mac, where the files of this one are not.
    pub(crate) fn is_far(self) -> bool {
        self != Self::WINDOW
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is about another part of the screen"
)]
pub(crate) struct Screen {
    pub(crate) id: ScreenId,
    pub(super) feed: Feed,
    /// That its user reads, one of [`redshift_i18n::LANGUAGES`].
    pub(super) language: &'static str,
    pub(super) sight: Sight,
    /// Its window shows the selected session, and not one of another host.
    pub(super) is_front: bool,
    pub(super) questions: Questions,
    pub(crate) selected: Option<String>,
    /// Where the sidebar keeps that.
    pub(super) held: Option<Held>,
    /// That is gone. Its app is to say where the user goes on to.
    pub(super) is_between: bool,
    /// Which projects it lists what is put away of.
    pub(crate) inactive: Listed,
    pub(crate) archived: Listed,
    pub(super) sidebar_shown: bool,
    /// What is open at the right.
    pub(super) panel: Option<SidePanel>,
    pub(super) terminal_shown: bool,
    pub(super) place: SidebarPlace,
    /// Only the schedules of this bot are listed.
    pub(super) only: Option<OnlyBot>,
    pub(super) changes: Changes,
    /// The changes panel does not show what there is.
    pub(super) changes_differ: bool,
    /// The session that was selected when the way to GitHub was last looked at.
    pub(super) publish_of: Option<String>,
    /// By session, since the app runs.
    visits: HashMap<String, Visit>,
    pub(crate) bot_sheet: Option<BotSheet>,
    pub(crate) bot_saved: Option<BotSaved>,
    pub(crate) memory: Option<Remembered>,
    /// A message that waits until the user agreed to the bots it points at.
    pub(super) asking: Option<Asking>,
    pub(super) copies: Copies,
    pub(super) command_sheet: Option<CommandSheet>,
    pub(super) schedule_sheet: Option<ScheduleSheet>,
    /// Never beside that sheet.
    pub(super) schedule_history: Option<History>,
    pub(super) told_sheets: Told,
    /// The agent whose commands the settings show, as something went wrong with it.
    pub(super) guides: Option<AgentId>,
    /// The settings were opened.
    pub(super) shows_settings: bool,
    /// The first row that it was sent of the conversation that it shows.
    pub(super) begins: Option<Row>,
    pub(super) asks_earlier: Option<Earlier>,
    pub(super) finding: Option<Finding>,
    /// The user archived or snoozed something there right before.
    pub(super) put_away: Option<Undoable>,
}

/// A row of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) session: String,
    pub(super) row: u32,
}

/// The screen is to have more than what begins with `row`.
#[derive(Debug)]
pub(super) struct Earlier {
    pub(super) row: Row,
    /// The user wants the very first.
    pub(super) to_start: bool,
}

/// What the user looks at in a session, and what is offered for what they write there.
#[derive(Default)]
pub(crate) struct Visit {
    pub(crate) completion: Option<CompletionList>,
    /// What is typed now; `completion` may still be of something before.
    pub(super) completing: Option<(ComposePlace, Completing)>,
    /// The files that can be named, read each time the user begins to name one.
    pub(super) files: Vec<String>,
    /// While the user chooses the branch that the worktree begins at.
    pub(super) branches: Option<Listing>,
    /// While the user chooses the pull request or the issue that it begins with.
    pub(super) pick: Option<Pick>,
    /// In the conversation with the agent.
    opened: Opened,
    /// In those of bots and workers, by the ID of the conversation.
    talks: HashMap<String, Opened>,
    /// The errand that the user chose to look at.
    pub(super) errand: Option<String>,
    /// The tab of the terminal that is chosen.
    pub(super) tab: Option<String>,
}

impl Visit {
    /// In the conversation of the session's agent, or the one `talk` of a bot or a worker.
    pub(crate) fn opened(&self, talk: Option<&str>) -> Option<&Opened> {
        match talk {
            Some(talk) => self.talks.get(talk),
            None => Some(&self.opened),
        }
    }

    pub(super) fn opened_mut(&mut self, talk: Option<&str>) -> &mut Opened {
        match talk {
            Some(talk) => self.talks.entry(talk.to_owned()).or_default(),
            None => &mut self.opened,
        }
    }
}

impl Screen {
    pub(super) fn new(id: ScreenId, selected: Option<String>) -> Self {
        Self {
            id,
            feed: Feed::default(),
            language: language(),
            sight: Sight::default(),
            is_front: false,
            questions: Questions::default(),
            selected,
            held: None,
            is_between: false,
            inactive: Listed::Of {
                projects: Vec::new(),
            },
            archived: Listed::Of {
                projects: Vec::new(),
            },
            sidebar_shown: true,
            panel: None,
            terminal_shown: false,
            place: SidebarPlace::Sessions,
            only: None,
            changes: Changes::default(),
            changes_differ: false,
            publish_of: None,
            visits: HashMap::new(),
            bot_sheet: None,
            bot_saved: None,
            memory: None,
            asking: None,
            copies: Copies::default(),
            command_sheet: None,
            schedule_sheet: None,
            schedule_history: None,
            told_sheets: Told::default(),
            guides: None,
            shows_settings: false,
            begins: None,
            asks_earlier: None,
            finding: None,
            put_away: None,
        }
    }

    /// Something is open before the user that waits for them.
    pub(super) fn has_dialog(&self) -> bool {
        self.feed.is_open()
            && (self.questions.are_open()
                || self.bot_sheet.is_some()
                || self.memory.is_some()
                || self.asking.is_some()
                || self.command_sheet.is_some()
                || self.schedule_sheet.is_some()
                || self.schedule_history.is_some())
    }

    /// The memory of a bot and the commands of a project show at the chat, which is there also while the
    /// sidebar is hidden. The user can look at those of another machine without going to its chat, and
    /// has to be rid of them without a connection, which the sidebar sees to.
    pub(crate) fn has_sheets_at_chat(&self) -> bool {
        self.is_front && !self.id.is_far()
    }

    pub(crate) fn shows(&self, session: &str) -> bool {
        self.selected.as_deref() == Some(session)
    }

    /// Its user has the session before their eyes.
    pub(super) fn sees(&self, session: &str) -> bool {
        self.is_front && self.sight.in_view && self.shows(session)
    }

    /// What it shows the sidebar for.
    pub(super) fn view(&self) -> View<'_> {
        View {
            selected: self.selected.as_deref(),
            held: self.held.as_ref(),
            now: now(),
        }
    }

    pub(crate) fn panels(&self) -> Panels {
        Panels {
            sidebar: self.sidebar_shown,
            beside: self.panel.clone(),
            terminal: self.terminal_shown,
        }
    }

    pub(crate) fn visit(&self, session: &str) -> Option<&Visit> {
        self.visits.get(session)
    }

    pub(super) fn visit_mut(&mut self, session: &str) -> &mut Visit {
        self.visits.entry(session.to_owned()).or_default()
    }
}

pub(super) struct Screens {
    all: Vec<Screen>,
    /// No two screens ever have the same, as what was begun for one may end after it.
    next: u32,
}

impl Screens {
    /// With the app's window, which begins with `selected`.
    pub(super) fn new(selected: Option<String>) -> Self {
        Self {
            all: vec![Screen::new(ScreenId::WINDOW, selected)],
            next: ScreenId::WINDOW.0 + 1,
        }
    }

    pub(super) fn get(&self, id: ScreenId) -> Option<&Screen> {
        self.all.iter().find(|screen| screen.id == id)
    }

    pub(super) fn get_mut(&mut self, id: ScreenId) -> Option<&mut Screen> {
        self.all.iter_mut().find(|screen| screen.id == id)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Screen> {
        self.all.iter()
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Screen> {
        self.all.iter_mut()
    }

    pub(super) fn ids(&self) -> Vec<ScreenId> {
        self.iter().map(|screen| screen.id).collect()
    }

    pub(super) fn selected(&self, id: ScreenId) -> Option<&str> {
        self.get(id)?.selected.as_deref()
    }

    /// The sessions that are selected, each once.
    pub(super) fn all_selected(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for selected in self.iter().filter_map(|screen| screen.selected.as_ref()) {
            if !all.contains(selected) {
                all.push(selected.clone());
            }
        }
        all
    }

    /// The session is selected on a screen.
    pub(super) fn is_shown(&self, session: &str) -> bool {
        self.iter().any(|screen| screen.shows(session))
    }

    /// The app of a screen is in front.
    pub(super) fn is_any_active(&self) -> bool {
        self.iter().any(|screen| screen.sight.is_active)
    }

    pub(super) fn showing(&self, session: &str) -> Vec<ScreenId> {
        let showing = self.iter().filter(|screen| screen.shows(session));
        showing.map(|screen| screen.id).collect()
    }

    /// Nothing is selected where the session was.
    pub(super) fn deselect(&mut self, session: &str) {
        for screen in self.iter_mut().filter(|screen| screen.shows(session)) {
            (screen.selected, screen.held) = (None, None);
        }
    }

    /// The session is gone, and no screen shows it any more.
    pub(super) fn forget(&mut self, session: &str) {
        for screen in self.iter_mut() {
            screen.visits.remove(session);
            screen.copies.forget(session);
        }
    }

    /// What is typed in the session is to be offered nothing for until it changes.
    pub(super) fn offer_nothing(&mut self, session: &str) {
        for screen in self.iter_mut() {
            if let Some(visit) = screen.visits.get_mut(session) {
                visit.completion = None;
                visit.completing = None;
            }
        }
    }

    /// Shows what a tool did where its row is open.
    pub(super) fn tool_done(&mut self, session: &str, talk: Option<&str>, done: &Done) {
        for screen in self.iter_mut() {
            if let Some(visit) = screen.visits.get_mut(session) {
                visit.opened_mut(talk).add(done);
            }
        }
    }

    /// The conversation was cut at the position `at`.
    pub(super) fn cut(&mut self, session: &str, at: usize) {
        for screen in self.iter_mut() {
            if let Some(visit) = screen.visits.get_mut(session) {
                visit.opened.rows.retain(|row| *row < at);
            }
        }
    }

    /// Nothing is open any more in the conversations of bots and workers that `stays` leaves out.
    pub(super) fn close_talks(&mut self, session: &str, stays: impl Fn(&str) -> bool) {
        for screen in self.iter_mut() {
            if let Some(visit) = screen.visits.get_mut(session) {
                visit.talks.retain(|talk, _| stays(talk));
            }
        }
    }

    /// The changes panel is to be sent again where it is about the session, or about none: one that
    /// was closed may still have what it had.
    pub(super) fn mark_changes(&mut self, session: &str) {
        for screen in self.iter_mut() {
            let of = screen.changes.session.as_deref();
            screen.changes_differ |= of.is_none_or(|of| of == session);
        }
    }

    pub(super) fn add(&mut self, selected: Option<String>) -> ScreenId {
        let id = ScreenId(self.next);
        self.next += 1;
        self.all.push(Screen::new(id, selected));
        id
    }

    /// The window stays.
    pub(super) fn remove(&mut self, id: ScreenId) -> Option<Screen> {
        let index = self.all.iter().position(|screen| screen.id == id)?;
        id.is_far().then(|| self.all.remove(index))
    }

    /// The screen, or the window if it is gone.
    pub(super) fn or_window(&self, id: ScreenId) -> ScreenId {
        self.get(id).map_or(ScreenId::WINDOW, |screen| screen.id)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_agent::{Command, Event};
    use redshift_core::detail::{Detail, Excerpt};
    use redshift_core::errand::{Errand, Record, Said, State as ErrandState};
    use redshift_core::schedule::{BotRef, Plan, RunPlace, Schedule};
    use redshift_core::timeline::{Item, ToolKind, TurnChanges};
    use redshift_core::trigger::Trigger;
    use redshift_core::workspace::{Mode, Outcome};

    use super::super::State;
    use super::super::testing::{list_all, lists, open, with_sessions};
    use super::*;
    use crate::bots::{Found, Head};
    use crate::changes::Loaded;
    use crate::snapshot::activity_of;
    use crate::snapshot::sidebar::row;
    use redshift_core::workspace::Session;
    use redshift_protocol::contract::Action;
    use redshift_protocol::contract::SidebarGroup;
    use redshift_protocol::contract::{
        AgentMode, BotChoice, OperationDraft, OperationKind, ScheduleDraft, SchedulePlace,
        ScheduleTrigger,
    };
    use redshift_protocol::contract::{
        ChangesScope, ChangesState, ChatRow, ChatSnapshot, SessionStatus,
    };
    use redshift_protocol::message::ToScreen;

    const ONE: ScreenId = ScreenId::WINDOW;

    /// Two screens on the sessions "a", "b" and "c" of a project, in this order.
    struct App {
        state: State,
        other: ScreenId,
        data: PathBuf,
    }

    impl App {
        /// Both show "a".
        fn new() -> Self {
            let (mut state, data) = with_sessions();
            let other = state.screens.add(state.workspace.selected.clone());
            open(&mut state, other);
            Self { state, other, data }
        }

        fn select(&mut self, at: ScreenId, session: &str) {
            let session = session.to_owned();
            self.state.perform(at, Action::SelectSession { session });
        }

        fn screen(&self, at: ScreenId) -> &Screen {
            self.state.screens.get(at).unwrap()
        }

        fn screen_mut(&mut self, at: ScreenId) -> &mut Screen {
            self.state.screens.get_mut(at).unwrap()
        }

        /// Wherever they show.
        fn commands(&self, at: ScreenId) -> Option<redshift_protocol::contract::CommandSheet> {
            let at_chat = self.chat(at).commands;
            at_chat.or_else(|| self.state.sidebar(self.screen(at)).commands)
        }

        fn chat(&self, at: ScreenId) -> ChatSnapshot {
            self.state.chat(self.screen(at))
        }

        /// What is selected on both.
        fn selected(&self) -> [Option<&str>; 2] {
            [ONE, self.other].map(|at| self.state.screens.selected(at))
        }

        /// What both say of a session in the sidebar.
        fn statuses(&self, session: &str) -> [SessionStatus; 2] {
            [ONE, self.other].map(|at| {
                let sidebar = self.state.sidebar(self.screen(at));
                row(&sidebar, session).status.clone()
            })
        }

        /// The rows of tool calls that are open on both.
        fn open_rows(&self) -> [usize; 2] {
            [ONE, self.other].map(|at| {
                let rows = self.chat(at).rows;
                let is_open = |row: &&ChatRow| matches!(row, ChatRow::Work { is_open: true, .. });
                rows.iter().filter(is_open).count()
            })
        }

        fn use_tool(&mut self, session: &str, id: &str) {
            let events = [
                Event::ToolStarted {
                    id: id.into(),
                    name: "Bash".into(),
                    kind: ToolKind::Command,
                    detail: "ls".into(),
                },
                Event::ToolFinished {
                    id: id.into(),
                    failed: false,
                    detail: Some(Detail::Text(Excerpt::of("x"))),
                },
            ];
            for event in events {
                self.state.happened(session, event);
            }
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    #[test]
    fn each_screen_has_its_own_selection() {
        let mut app = App::new();
        app.select(app.other, "b");
        assert_eq!(app.selected(), [Some("a"), Some("b")]);
        let shown = |at| app.chat(at).session.unwrap().id;
        assert_eq!([shown(ONE), shown(app.other)], ["a", "b"]);
        assert_eq!(
            app.state.workspace.selected.as_deref(),
            Some("b"),
            "the last one is kept for the next launch"
        );
        app.select(ONE, "gone");
        assert_eq!(app.selected(), [Some("a"), Some("b")]);
        let new = app.state.new_session(ONE, None, None, None);
        assert_eq!(app.selected(), [new.as_deref(), Some("b")]);
    }

    #[test]
    fn what_was_seen_on_one_screen_is_seen() {
        let mut app = App::new();
        let session = app.state.workspace.session_mut("c").unwrap();
        session.end_turn(Some(Outcome::Done), false);
        app.select(ONE, "b");
        assert_eq!(
            app.statuses("c"),
            [SessionStatus::Done, SessionStatus::Done]
        );
        app.select(app.other, "c");
        assert_eq!(
            app.statuses("c"),
            [SessionStatus::Idle, SessionStatus::Idle]
        );
        assert_eq!(app.selected(), [Some("b"), Some("c")]);
    }

    #[test]
    fn what_is_marked_as_unread_stays_so_until_a_screen_selects_it_again() {
        let mut app = App::new();
        let unread = [SessionStatus::Done, SessionStatus::Done];
        let read = [SessionStatus::Idle, SessionStatus::Idle];
        for at in [ONE, app.other] {
            app.state.screens.get_mut(at).unwrap().sight = Sight {
                is_active: true,
                in_view: true,
            };
        }
        let end = |app: &mut App, outcome| {
            app.state.lives.get_mut("a").unwrap().working_since = Some(0);
            app.state.end_turn("a", None, outcome);
        };
        let mark = |app: &mut App| {
            let session = "a".into();
            app.state.perform(ONE, Action::MarkUnread { session });
            app.state.settle_selected();
        };
        let can_mark = |app: &App| {
            let menus = app.state.menus(app.screen(ONE)).selected.unwrap();
            let sidebar = app.state.sidebar(app.screen(ONE));
            let item = row(&sidebar, "a");
            assert_eq!(item.can_mark_unread, menus.can_mark_unread);
            menus.can_mark_unread
        };
        assert!(!can_mark(&app), "nothing ran");
        end(&mut app, None);
        assert!(!can_mark(&app), "the user stopped it");
        mark(&mut app);
        assert_eq!(app.statuses("a"), read);

        end(&mut app, Some(Outcome::Done));
        assert_eq!(app.statuses("a"), read, "it ended in view");
        assert!(can_mark(&app));
        mark(&mut app);
        assert_eq!(app.statuses("a"), unread, "both still show it");
        assert!(!can_mark(&app));
        app.select(ONE, "b");
        app.state.settle_selected();
        assert_eq!(app.statuses("a"), unread, "the other goes on showing it");
        app.select(ONE, "a");
        assert_eq!(app.statuses("a"), read);

        mark(&mut app);
        app.select(app.other, "a");
        assert_eq!(app.statuses("a"), read, "on whichever screen");
        mark(&mut app);
        end(&mut app, Some(Outcome::Done));
        assert_eq!(app.statuses("a"), read, "something new ended in view");
    }

    /// The headings that have any, each with its rows.
    fn inbox(app: &App, at: ScreenId) -> Vec<(SidebarGroup, Vec<String>)> {
        let lists = lists(&app.state, at).into_iter();
        lists.map(|(heading, ids)| (heading.into(), ids)).collect()
    }

    fn rows(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn a_session_that_comes_back_is_under_its_heading_again() {
        let mut app = App::new();
        app.state.workspace.session_mut("a").unwrap().unseen = Some(Outcome::Failed);
        let screen = app.state.screens.get_mut(ONE).unwrap();
        (screen.sight, screen.held) = (Sight::default(), None);
        app.state.hold_selected();
        let before = inbox(&app, ONE);
        let archive = Action::SetArchived {
            session: "a".into(),
            on: true,
        };
        app.state.perform(ONE, archive);
        app.state.hold_selected();
        assert_ne!(inbox(&app, ONE), before);
        let menus = app.state.menus(app.screen(ONE));
        let id = menus.put_away.unwrap().id;
        app.state.perform(ONE, Action::UndoPutAway { id });
        app.state.hold_selected();
        assert_eq!(inbox(&app, ONE), before);
    }

    #[test]
    fn what_is_selected_stays_where_it_was_on_that_screen() {
        let mut app = App::new();
        for session in ["b", "c"] {
            let session = app.state.workspace.session_mut(session).unwrap();
            session.end_turn(Some(Outcome::Done), false);
        }
        app.select(ONE, "b");
        app.state.refresh();
        let (done, others) = (SidebarGroup::Done, SidebarGroup::Sessions);
        let first = [
            (done.clone(), rows(&["b", "c"])),
            (others.clone(), rows(&["a"])),
        ];
        assert_eq!(inbox(&app, ONE), first);
        let second = [
            (done.clone(), rows(&["c"])),
            (others.clone(), rows(&["a", "b"])),
        ];
        assert_eq!(inbox(&app, app.other), second, "it was seen");
        app.select(ONE, "b");
        assert_eq!(inbox(&app, ONE), first, "chosen again");
        app.select(ONE, "c");
        app.state.refresh();
        assert_eq!(
            inbox(&app, ONE),
            [(done, rows(&["c"])), (others, rows(&["a", "b"]))]
        );
    }

    #[test]
    fn rows_say_that_the_session_calls_as_attention_does() {
        type Case = (&'static str, fn(&mut Session));
        let mut app = App::new();
        list_all(&mut app.state, ONE);
        let changes: [Case; 9] = [
            ("idle", |_| ()),
            ("failed", |it| it.unseen = Some(Outcome::Failed)),
            ("done", |it| it.unseen = Some(Outcome::Done)),
            ("cut off", |it| it.cut_off = true),
            ("returned", |it| it.returned = true),
            ("command", |it| it.operation_failed = true),
            ("command, archived", |it| {
                it.archive(1);
                it.operation_failed = true;
            }),
            ("command, snoozed", |it| {
                it.operation_failed = true;
                it.snoozed_until = Some(i64::MAX);
            }),
            ("archived, cut off", |it| {
                it.archive(1);
                it.cut_off = true;
            }),
        ];
        let usual = app.state.workspace.session("b").unwrap().clone();
        for (name, change) in changes {
            let entry = app.state.workspace.session_mut("b").unwrap();
            *entry = usual.clone();
            change(entry);
            for working in [None, Some(0)] {
                app.state.lives.get_mut("b").unwrap().working_since = working;
                let calls = (app.state.workspace)
                    .attention(|id| activity_of(&app.state.lives, id))
                    .iter()
                    .any(|session| session.id == "b");
                let sidebar = app.state.sidebar(app.screen(ONE));
                assert_eq!(row(&sidebar, "b").needs_user, calls, "{name}, {working:?}");
            }
        }
    }

    #[test]
    fn what_is_put_away_in_a_closed_list_is_only_counted() {
        let mut app = App::new();
        let change = |app: &mut App, id, change: fn(&mut Session)| {
            change(app.state.workspace.session_mut(id).unwrap());
        };
        change(&mut app, "b", |it| it.archive(1));
        change(&mut app, "c", |it| it.updated_at = 0);
        let sent = |app: &App| {
            let sidebar = app.state.sidebar(app.screen(ONE));
            let ids = sidebar.sessions.into_iter().map(|entry| entry.item.id);
            let project = &sidebar.projects[0];
            let unsent = (project.unsent_inactive, project.unsent_archived);
            (ids.collect::<Vec<_>>(), unsent)
        };
        assert_eq!(sent(&app), (rows(&["a"]), (1, 1)));
        let of = |id: &str| Listed::Of {
            projects: vec![id.to_owned()],
        };
        let own = app.state.workspace.projects[0].id.clone();
        let open = |app: &mut App, inactive, archived| {
            let screen = app.state.screens.get_mut(ONE).unwrap();
            (screen.inactive, screen.archived) = (inactive, archived);
        };
        open(&mut app, of("another"), Listed::All);
        assert_eq!(sent(&app), (rows(&["a", "b"]), (1, 0)));
        open(&mut app, of(&own), of("another"));
        assert_eq!(sent(&app), (rows(&["a", "c"]), (0, 1)));
        open(&mut app, of("another"), of("another"));
        change(&mut app, "b", |it| it.cut_off = true);
        assert_eq!(sent(&app), (rows(&["a", "b"]), (1, 0)), "it calls the user");
        change(&mut app, "b", |it| it.cut_off = false);
        app.select(ONE, "c");
        assert_eq!(sent(&app), (rows(&["a", "c"]), (0, 1)), "it is selected");
    }

    #[test]
    fn each_screen_goes_on_to_where_its_app_says() {
        let mut app = App::new();
        app.select(app.other, "b");
        app.select(ONE, "b");
        app.state.workspace.session_mut("c").unwrap().unseen = Some(Outcome::Done);
        let (session, on) = ("b".into(), true);
        app.state.perform(ONE, Action::SetArchived { session, on });
        assert_eq!(app.selected(), [None, None]);
        assert!(app.screen(ONE).is_between && app.screen(app.other).is_between);
        app.state.go_on_to(ONE, Some("gone"));
        assert!(app.screen(ONE).is_between, "it is to say again");
        app.state.go_on_to(ONE, Some("c"));
        assert_eq!(app.selected(), [Some("c"), None]);
        assert_eq!(app.statuses("c")[0], SessionStatus::Idle, "it is seen");
        app.state.hold_selected();
        assert_eq!(inbox(&app, ONE)[0].0, SidebarGroup::Done, "it stays there");
        app.state.go_on_to(app.other, Some("a"));
        assert_eq!(app.selected(), [Some("c"), Some("a")]);
        assert_eq!(app.state.workspace.selected.as_deref(), Some("c"));
        app.select(ONE, "a");
        app.state.go_on_to(ONE, Some("c"));
        assert_eq!(app.selected()[0], Some("a"), "the user chose since");
    }

    /// Run with `--ignored --nocapture`.
    #[test]
    #[ignore = "measures"]
    fn how_long_the_sidebar_of_many_sessions_takes() {
        let mut app = App::new();
        let usual = app.state.workspace.session("b").unwrap().clone();
        for place in 0..200 {
            let mut session = usual.clone();
            session.id = format!("s{place}");
            session.title = format!("Session {place}");
            app.state.workspace.sessions.push(session);
        }
        let begun = std::time::Instant::now();
        for _ in 0..50 {
            assert!(app.state.sidebar(app.screen(ONE)).selected.is_some());
        }
        println!("{:?}", begun.elapsed() / 50);
    }

    #[test]
    fn rows_are_open_only_where_the_user_opened_them() {
        let mut app = App::new();
        let other = app.other;
        app.use_tool("a", "t1");
        let ChatRow::Work { id: row, .. } = app.chat(ONE).rows[0] else {
            panic!("a row of tool calls");
        };
        let open = |app: &mut App, at, on| {
            let (session, errand) = ("a".to_owned(), None);
            app.state.perform(
                at,
                Action::OpenWork {
                    session,
                    errand,
                    row,
                    on,
                },
            );
        };
        open(&mut app, ONE, true);
        assert_eq!(app.open_rows(), [1, 0]);
        app.use_tool("a", "t2");
        let has_details = |app: &App, at| {
            let opened = app
                .screen(at)
                .visit("a")
                .and_then(|visit| visit.opened(None));
            opened.is_some_and(|opened| opened.details.contains_key("t2"))
        };
        assert!(has_details(&app, ONE));
        assert!(!has_details(&app, app.other));
        open(&mut app, other, true);
        open(&mut app, ONE, false);
        assert_eq!(app.open_rows(), [0, 1]);
        app.state.screens.cut("a", 0);
        assert_eq!(app.open_rows(), [0, 0], "started over");
    }

    #[test]
    fn completions_are_offered_where_the_user_types() {
        let mut app = App::new();
        let key = app.state.commands_key("a").unwrap();
        let command = |name: &str| Command {
            name: name.into(),
            description: String::new(),
        };
        let commands = vec![command("review"), command("clear")];
        app.state.commands.insert(key, commands);
        let other = app.other;
        let mut complete = |at, text: &str| {
            let (session, place) = ("a".to_owned(), ComposePlace::Message);
            let of = Some(Completing::Command { text: text.into() });
            app.state
                .perform(at, Action::Complete { session, place, of });
        };
        complete(ONE, "rev");
        complete(other, "cle");
        let offered = |at| {
            let items = app.chat(at).completion.unwrap().items;
            items.into_iter().map(|item| item.title).collect::<Vec<_>>()
        };
        assert_eq!(offered(ONE), ["/review"]);
        assert_eq!(offered(app.other), ["/clear"]);
        app.select(app.other, "b");
        assert_eq!(app.chat(app.other).completion, None);
        app.state.screens.offer_nothing("a");
        assert_eq!(app.chat(ONE).completion, None);
    }

    #[test]
    fn a_comment_is_offered_bots_but_no_commands() {
        let mut app = App::new();
        app.state.bots.own.push(Found {
            folder: "r".into(),
            bot: Ok(Head {
                name: "Reviewer".into(),
                description: String::new(),
            }),
        });
        let key = app.state.commands_key("a").unwrap();
        let review = Command {
            name: "review".into(),
            description: String::new(),
        };
        app.state.commands.insert(key, vec![review]);
        let (message, comment) = (ComposePlace::Message, ComposePlace::Comment);
        let mut offered = |place, of: Option<Completing>| {
            let session = "a".to_owned();
            app.state
                .perform(ONE, Action::Complete { session, place, of });
            let list = app.chat(ONE).completion?;
            let titles: Vec<String> = list.items.into_iter().map(|item| item.title).collect();
            Some((list.place, titles.join(" ")))
        };
        let reviewer = |place| Some((place, "Reviewer".to_owned()));
        let file = || Some(Completing::File { text: "rev".into() });
        let command = || Some(Completing::Command { text: "rev".into() });
        assert_eq!(offered(comment, file()), reviewer(comment));
        // The field that the keyboard left.
        assert_eq!(offered(message, None), reviewer(comment));
        assert_eq!(offered(message, file()), reviewer(message));
        let review = Some((message, "/review".to_owned()));
        assert_eq!(offered(message, command()), review);
        assert_eq!(offered(comment, file()), reviewer(comment));
        assert_eq!(offered(comment, command()), None);
    }

    #[test]
    fn a_session_with_something_begun_is_not_at_rest() {
        let mut app = App::new();
        assert!(app.state.is_at_rest("a"));
        let mut write = |text: &str| {
            let said = Said::marked(text.into(), Vec::new());
            app.state
                .change_drafts("a", |drafts| drafts.message.change(said));
            app.state.is_at_rest("a")
        };
        assert!(!write("x"));
        assert!(write(" "));
    }

    #[test]
    fn panels_and_sheets_are_of_one_screen() {
        let mut app = App::new();
        let project = app.state.workspace.projects[0].id.clone();
        let edit = Action::EditCommands { project };
        app.state.perform(app.other, edit);
        app.state.show_schedules(app.other, None);
        let screen = app.state.screens.get_mut(app.other).unwrap();
        (screen.panel, screen.terminal_shown) = (Some(SidePanel::Changes), true);
        let chat = app.chat(app.other);
        assert!(app.commands(app.other).is_some());
        assert_eq!(chat.panels.beside, Some(SidePanel::Changes));
        assert!(chat.panels.terminal);
        let schedules = |at| app.state.sidebar(app.screen(at)).schedules.is_some();
        assert_eq!([schedules(ONE), schedules(app.other)], [false, true]);
        let chat = app.chat(ONE);
        assert_eq!(app.commands(ONE), None);
        assert_eq!(chat.panels.beside, None);
        assert!(!chat.panels.terminal);
        assert!(app.state.new_output(ONE).is_none());
        assert!(app.state.new_output(app.other).is_some());
        assert!(app.state.new_output(app.other).is_none(), "it has that");
    }

    #[test]
    fn commands_show_in_the_sidebar_of_a_screen_that_looks_at_another_machine() {
        let mut app = App::new();
        let project = app.state.workspace.projects[0].id.clone();
        for is_front in [true, false] {
            let screen = app.state.screens.get_mut(ONE).unwrap();
            (screen.is_front, screen.sidebar_shown) = (is_front, false);
            app.state.for_screens.clear();
            let project = project.clone();
            app.state.perform(ONE, Action::EditCommands { project });
            let in_sidebar = app.state.sidebar(app.screen(ONE)).commands.is_some();
            let at_chat = app.chat(ONE).commands.is_some();
            assert_eq!([at_chat, in_sidebar], [is_front, !is_front]);
            let mut sent = app.state.for_screens.iter();
            let reveals = sent.any(|(_, it)| matches!(it, ToScreen::ShowSidebar));
            assert_eq!(reveals, !is_front);
        }
    }

    #[test]
    fn the_changes_of_one_screen_are_not_those_of_the_other() {
        let mut app = App::new();
        for (at, session) in [(ONE, "a"), (app.other, "b")] {
            let screen = app.state.screens.get_mut(at).unwrap();
            screen.panel = Some(SidePanel::Changes);
            screen.selected = Some(session.into());
            app.state.read_changes(at);
        }
        let loaded = |base: &str| Loaded {
            state: ChangesState::Ready,
            base: Some(base.into()),
            files: Vec::new(),
            begun: Vec::new(),
            elsewhere: None,
        };
        let read = ("b".to_owned(), ChangesScope::Uncommitted);
        app.state.changes_read(app.other, &read, loaded("main"));
        let base = |app: &App, at| app.state.changes(app.screen(at)).base;
        assert_eq!(base(&app, ONE), None);
        assert_eq!(base(&app, app.other).as_deref(), Some("main"));
        for screen in app.state.screens.iter_mut() {
            screen.changes_differ = false;
        }
        app.state.screens.mark_changes("b");
        let differs = [ONE, app.other].map(|at| app.screen(at).changes_differ);
        assert_eq!(differs, [false, true]);
        app.select(app.other, "c");
        // Nobody asks GitHub here.
        app.state.screens.get_mut(app.other).unwrap().publish_of = Some("c".into());
        app.state.follow_selection_at(app.other);
        app.state.changes_read(app.other, &read, loaded("late"));
        assert_ne!(base(&app, app.other).as_deref(), Some("late"));
    }

    #[test]
    fn what_a_turn_changed_is_shown_before_the_panel_is_told_to_be_open() {
        let mut app = App::new();
        let screen = app.state.screens.get_mut(ONE).unwrap();
        screen.panel = Some(SidePanel::Changes);
        // Nobody asks GitHub here.
        screen.publish_of = Some("a".into());
        app.state.follow_selection_at(ONE);
        let scope = ChangesScope::Turn { id: 1 };
        let show = Action::ShowChanges {
            scope: scope.clone(),
        };
        app.state.perform(ONE, show);
        app.state.follow_selection_at(ONE);
        assert_eq!(app.screen(ONE).changes.scope, scope);
        let screen = app.state.screens.get_mut(ONE).unwrap();
        screen.selected = Some("b".into());
        screen.publish_of = Some("b".into());
        app.state.follow_selection_at(ONE);
        assert_eq!(app.screen(ONE).changes.scope, ChangesScope::Uncommitted);
    }

    /// Ends a turn in the session that changed something, and returns its row.
    fn end_turn(app: &mut App, session: &str) -> u32 {
        let live = app.state.lives.get_mut(session).unwrap();
        let timeline = &mut live.exchange.timeline;
        let row = timeline.items().len();
        timeline.push(Item::TurnEnd {
            seconds: 1,
            request: None,
            changes: None,
            onward: false,
            spent: None,
        });
        let tree = |name: &str| format!("{session}-{name}");
        timeline.set_changes(
            row,
            TurnChanges {
                before: tree("before"),
                after: tree("after"),
                added: 1,
                removed: 0,
                files: 1,
            },
        );
        u32::try_from(row).unwrap()
    }

    /// Opens or closes the changes, or selects a session, as the app does it.
    fn turn_to(app: &mut App, panel: Option<SidePanel>, session: &str) {
        app.select(ONE, session);
        let screen = app.state.screens.get_mut(ONE).unwrap();
        // Nobody asks GitHub here.
        screen.publish_of = Some(session.into());
        app.state.follow_selection_at(ONE);
        app.state.screens.get_mut(ONE).unwrap().panel = panel;
        app.state.read_changes(ONE);
    }

    fn show_turn(app: &mut App, id: u32) {
        let scope = ChangesScope::Turn { id };
        app.state.perform(ONE, Action::ShowChanges { scope });
    }

    /// The session and scope that are read for the panel.
    fn read_for(app: &App) -> Option<(&str, &ChangesScope)> {
        let (session, scope) = app.screen(ONE).changes.reading.as_ref()?;
        Some((session, scope))
    }

    const OPEN: Option<SidePanel> = Some(SidePanel::Changes);
    const UNCOMMITTED: ChangesScope = ChangesScope::Uncommitted;

    #[test]
    fn a_turn_is_not_looked_for_in_another_session() {
        // The other session has no such row, or a turn of its own there.
        for has_turn in [false, true] {
            let mut app = App::new();
            let id = end_turn(&mut app, "a");
            if has_turn {
                assert_eq!(end_turn(&mut app, "b"), id);
            }
            turn_to(&mut app, None, "a");
            show_turn(&mut app, id);
            turn_to(&mut app, None, "a");
            turn_to(&mut app, None, "b");
            turn_to(&mut app, OPEN, "b");
            assert_eq!(read_for(&app), Some(("b", &UNCOMMITTED)));
        }
    }

    #[test]
    fn a_turn_is_still_shown_when_the_panel_opens_again() {
        let mut app = App::new();
        let id = end_turn(&mut app, "a");
        show_turn(&mut app, id);
        // As when the app comes to the front before the panel is open.
        app.state.read_all_changes();
        turn_to(&mut app, OPEN, "a");
        assert_eq!(read_for(&app), Some(("a", &ChangesScope::Turn { id })));
    }

    #[test]
    fn a_turn_that_is_gone_is_not_waited_for() {
        let mut app = App::new();
        show_turn(&mut app, 7);
        turn_to(&mut app, OPEN, "a");
        assert_eq!(read_for(&app), Some(("a", &UNCOMMITTED)));
    }

    #[test]
    fn the_whole_branch_is_shown_of_the_next_session_too() {
        let mut app = App::new();
        let scope = ChangesScope::Branch;
        let show = Action::ShowChanges {
            scope: scope.clone(),
        };
        app.state.perform(ONE, show);
        turn_to(&mut app, None, "a");
        turn_to(&mut app, OPEN, "b");
        assert_eq!(read_for(&app), Some(("b", &scope)));
    }

    #[test]
    fn the_session_of_a_turn_can_go_while_the_panel_is_closed() {
        let mut app = App::new();
        let id = end_turn(&mut app, "a");
        show_turn(&mut app, id);
        turn_to(&mut app, None, "a");
        let delete = |app: &mut App, session: &str| {
            app.state.remove_session(session);
            app.state.forget(session);
            app.state.open_selected();
        };
        delete(&mut app, "a");
        turn_to(&mut app, OPEN, "b");
        assert_eq!(read_for(&app), Some(("b", &UNCOMMITTED)));

        let mut app = App::new();
        let id = end_turn(&mut app, "a");
        show_turn(&mut app, id);
        turn_to(&mut app, None, "a");
        for session in ["a", "b", "c"] {
            delete(&mut app, session);
        }
        app.state.screens.get_mut(ONE).unwrap().panel = OPEN;
        app.state.read_changes(ONE);
        assert_eq!(read_for(&app), None);
        let shown = app.state.changes(app.screen(ONE));
        assert_eq!(shown.state, ChangesState::NoSession);
    }

    #[test]
    fn what_was_being_read_as_the_panel_closed_does_not_hold_up_the_next() {
        let mut app = App::new();
        let id = end_turn(&mut app, "a");
        show_turn(&mut app, id);
        turn_to(&mut app, OPEN, "a");
        let read = app.screen(ONE).changes.reading.clone().unwrap();
        turn_to(&mut app, None, "a");
        turn_to(&mut app, OPEN, "b");
        let late = Loaded {
            state: ChangesState::Ready,
            base: None,
            files: Vec::new(),
            begun: Vec::new(),
            elsewhere: None,
        };
        app.state.changes_read(ONE, &read, late);
        assert_eq!(read_for(&app), Some(("b", &UNCOMMITTED)));
    }

    #[test]
    fn a_session_that_is_deleted_leaves_every_screen() {
        let mut app = App::new();
        app.select(app.other, "b");
        app.use_tool("b", "t1");
        let open = Action::OpenWork {
            session: "b".into(),
            errand: None,
            row: 0,
            on: true,
        };
        app.state.perform(ONE, open);
        let delete = |app: &mut App, session: &str| {
            app.state.remove_session(session);
            app.state.forget(session);
            app.state.open_selected();
        };
        app.state.workspace.session_mut("c").unwrap().unseen = Some(Outcome::Done);
        delete(&mut app, "b");
        assert_eq!(app.selected(), [Some("a"), None]);
        assert_eq!(app.state.workspace.selected, None, "it was used last");
        app.state.go_on_to(app.other, Some("c"));
        assert_eq!(app.state.workspace.selected.as_deref(), Some("c"));
        assert_eq!(
            app.statuses("c"),
            [SessionStatus::Idle, SessionStatus::Idle]
        );
        assert!(app.screen(ONE).visit("b").is_none());

        app.select(ONE, "a");
        delete(&mut app, "c");
        assert_eq!(app.selected(), [Some("a"), None]);
        assert_eq!(
            app.state.workspace.selected.as_deref(),
            Some("a"),
            "deleted on the screen that was not used last"
        );
        delete(&mut app, "a");
        assert_eq!(app.selected(), [None, None]);
        assert!(app.chat(app.other).session.is_none());
    }

    #[test]
    fn a_session_on_any_screen_is_not_put_away() {
        let mut app = App::new();
        for session in &mut app.state.workspace.sessions {
            session.updated_at = 0;
        }
        app.select(app.other, "b");
        let listed = |at| {
            let sidebar = app.state.sidebar(app.screen(at));
            let sessions = sidebar.sessions.into_iter().map(|entry| entry.item.id);
            sessions.collect::<Vec<_>>()
        };
        assert_eq!(listed(ONE), ["a"]);
        assert_eq!(listed(app.other), ["b"], "each keeps its own in the list");
        let can_tidy = |session: &str| {
            let session = app.state.workspace.session(session).unwrap();
            app.state.can_tidy(session)
        };
        assert_eq!(["a", "b", "c"].map(can_tidy), [false, false, true]);
    }

    #[test]
    fn an_archived_session_tells_when_it_was_archived() {
        let mut app = App::new();
        for (session, updated, archived) in [("b", 9, 20), ("c", 10, 30)] {
            let session = app.state.workspace.session_mut(session).unwrap();
            session.updated_at = updated;
            session.archive(archived);
        }
        list_all(&mut app.state, ONE);
        let sidebar = app.state.sidebar(app.screen(ONE));
        let archived = (sidebar.sessions.iter()).filter(|it| it.group == SidebarGroup::Archived);
        let times = archived.map(|it| (&*it.item.id, it.item.changed_at, it.at));
        let expected = [("b", 20.0, Some(20)), ("c", 30.0, Some(30))];
        assert_eq!(times.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn an_errand_stays_as_long_as_a_screen_shows_it() {
        let mut app = App::new();
        for id in ["e1", "e2"] {
            let errand = Errand {
                id: id.into(),
                helper: None,
                worker: None,
                state: ErrandState::Done,
                began: 0,
                seconds: 1,
                remembered: 0,
                is_owed: false,
                is_sent: false,
                with: None,
            };
            let live = app.state.lives.get_mut("a").unwrap();
            live.exchange.timeline.push(Item::Errand(errand));
            let record = Record::default();
            app.state.store.save_errand("a", id, &record).unwrap();
        }
        for screen in app.state.screens.iter_mut() {
            screen.panel = Some(SidePanel::Errand);
        }
        let (session, errand) = ("a".to_owned(), "e1".to_owned());
        app.state
            .perform_errand(app.other, Action::ShowErrand { session, errand });
        let shown = |app: &App| {
            let shown = |at| app.state.errands_shown(app.screen(at)).shown.unwrap();
            [ONE, app.other].map(shown)
        };
        app.state.follow_errands();
        assert_eq!(shown(&app), ["e2", "e1"]);
        let menus = app.state.menus(app.screen(ONE));
        let listed = menus.selected.unwrap().errands.into_iter();
        let listed: Vec<_> = listed.map(|errand| errand.id).collect();
        assert_eq!(listed, ["e2", "e1"], "the last one first");
        let talks = |app: &App| {
            let talks = &app.state.lives["a"].errands.talks;
            let mut talks: Vec<_> = talks.keys().cloned().collect();
            talks.sort();
            talks
        };
        assert_eq!(talks(&app), ["e1", "e2"]);
        app.state.screens.get_mut(app.other).unwrap().panel = None;
        app.state.follow_errands();
        assert_eq!(talks(&app), ["e2"]);
    }

    #[test]
    fn a_screen_comes_and_goes_and_its_id_is_not_used_again() {
        let mut app = App::new();
        app.select(app.other, "b");
        assert_eq!(app.state.screens.or_window(app.other), app.other);
        assert!(app.state.screens.remove(app.other).is_some());
        assert!(!app.state.screens.is_shown("b"));
        assert_eq!(app.state.screens.or_window(app.other), ONE);
        assert!(app.state.screens.remove(ONE).is_none(), "the window stays");
        let next = app.state.screens.add(None);
        assert!(next != app.other && next != ONE);
        // What was begun for it before.
        app.select(app.other, "c");
        assert_eq!(app.state.screens.selected(ONE), Some("a"));
        assert_eq!(app.state.screens.selected(next), None);
    }

    #[test]
    fn commands_that_changed_meanwhile_are_not_saved_over() {
        let mut app = App::new();
        let project = app.state.workspace.projects[0].id.clone();
        let edit = |app: &mut App, at| {
            let project = project.clone();
            app.state.perform(at, Action::EditCommands { project });
        };
        let save = |app: &mut App, at, setup: &str| {
            let sheet = app.commands(at).unwrap();
            let action = Action::SaveCommands {
                sheet: sheet.id,
                setup: setup.into(),
                cleanup: sheet.cleanup,
                operations: sheet.operations,
            };
            app.state.perform(at, action);
        };
        let other = app.other;
        edit(&mut app, ONE);
        edit(&mut app, other);
        save(&mut app, ONE, "one");
        assert_eq!(app.commands(ONE), None);
        for _ in 0..2 {
            save(&mut app, other, "two");
            let sheet = app.commands(other).unwrap();
            assert!(sheet.problem.is_some());
            assert_eq!(sheet.setup, "", "as it was opened");
            assert_eq!(app.state.workspace.projects[0].setup, "one");
        }
        edit(&mut app, other);
        save(&mut app, other, "two");
        assert_eq!(app.commands(other), None);
        assert_eq!(app.state.workspace.projects[0].setup, "two");
    }

    /// What the next host is given of the sheets of `at`, which has none yet.
    fn hand_over(app: &mut App, at: ScreenId) -> Option<String> {
        app.state.tell_sheets(at);
        let screen = app.screen_mut(at);
        let Told::Of(kept) = std::mem::take(&mut screen.told_sheets) else {
            panic!("the app was not told");
        };
        (screen.command_sheet, screen.schedule_sheet, screen.memory) = (None, None, None);
        kept
    }

    #[test]
    fn open_sheets_go_on_with_the_next_host() {
        let mut app = App::new();
        let at = app.other;
        assert_eq!(hand_over(&mut app, at), None);
        let project = app.state.workspace.projects[0].id.clone();
        app.state.perform(at, Action::EditCommands { project });
        app.state
            .perform(at, Action::EditSchedule { schedule: None });
        let before = app.commands(at).unwrap();
        let schedule = app.state.schedule_sheet(app.screen(at)).unwrap();
        let kept = hand_over(&mut app, at);
        assert_eq!(app.commands(at), None);
        app.state.reopen_sheets(at, kept.as_deref());
        assert_eq!(app.commands(at).as_ref(), Some(&before));
        let sheet = app.state.schedule_sheet(app.screen(at)).unwrap();
        assert_eq!(sheet.id, schedule.id);

        // Once it is there, this host knows better.
        app.state.perform(
            at,
            Action::CloseCommands {
                sheet: before.id.clone(),
            },
        );
        app.state.reopen_sheets(at, kept.as_deref());
        assert_eq!(app.commands(at), None);

        // What was changed since is not saved over, but for the same.
        let save = |app: &mut App, setup: &str| {
            let action = Action::SaveCommands {
                sheet: before.id.clone(),
                setup: setup.into(),
                cleanup: String::new(),
                operations: Vec::new(),
            };
            app.state.perform(at, action);
        };
        for (setup, is_saved) in [("one", true), ("two", false)] {
            app.screen_mut(at).told_sheets = Told::Never;
            app.state.reopen_sheets(at, kept.as_deref());
            app.state.workspace.projects[0].setup = "one".into();
            save(&mut app, setup);
            assert_eq!(app.commands(at).is_none(), is_saved, "{setup}");
        }
        app.screen_mut(at).told_sheets = Told::Never;
        app.state.reopen_sheets(at, Some("?"));
    }

    #[test]
    fn a_memory_goes_on_with_the_next_host() {
        let mut app = App::new();
        let at = app.other;
        let sheet = r#"{"memory":{"id":"m","owner":{"project":null,"folder":"review"},
            "bot":{"id":"review","name":"Review","symbol":{"type":"glasses"}},
            "pages":[{"file":"MEMORY.md","text":"- a\n"}]},"commands":null,"schedule":null}"#;
        app.screen_mut(at).told_sheets = Told::Never;
        app.state.reopen_sheets(at, Some(sheet));
        let shown = app.screen(at).memory.as_ref().unwrap().item();
        assert_eq!((&*shown.id, &*shown.pages[0].text), ("m", "- a\n"));
        let kept = hand_over(&mut app, at).unwrap();
        let compact: serde_json::Value = serde_json::from_str(sheet).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&kept).unwrap(),
            compact
        );
        // Nothing beside the memories can be meant.
        app.state
            .reopen_sheets(at, Some(&sheet.replace("\"review\"}", "\"../x\"}")));
        assert!(app.screen(at).memory.is_none());
    }

    #[test]
    fn commands_are_saved_once_each_with_a_name_has_one() {
        let mut app = App::new();
        let project = app.state.workspace.projects[0].id.clone();
        app.state.perform(ONE, Action::EditCommands { project });
        let sheet = app.chat(ONE).commands.unwrap().id;
        let draft = |name: &str, command: &str| OperationDraft {
            id: name.into(),
            name: name.into(),
            command: command.into(),
            kind: OperationKind::Ends,
        };
        let save = |app: &mut App, command: &str| {
            let action = Action::SaveCommands {
                sheet: sheet.clone(),
                setup: "make".into(),
                cleanup: String::new(),
                operations: vec![draft("Dev", "run"), draft("Test", command), draft("", " ")],
            };
            app.state.perform(ONE, action);
        };
        for command in ["", " \n"] {
            save(&mut app, command);
            let shown = app.chat(ONE).commands.unwrap();
            assert_eq!(shown.id, sheet, "what is typed stays with the sheet");
            assert!(shown.problem.unwrap().contains("Test"));
            let project = &app.state.workspace.projects[0];
            assert!(project.operations.is_empty() && project.setup.is_empty());
        }
        save(&mut app, "make test");
        assert_eq!(app.chat(ONE).commands, None);
        let project = &app.state.workspace.projects[0];
        let names: Vec<_> = project.operations.iter().map(|it| &*it.name).collect();
        assert_eq!(names, ["Dev", "Test"]);
        assert_eq!(project.setup, "make");
    }

    #[test]
    fn a_schedule_that_changed_meanwhile_is_not_saved_over() {
        let mut app = App::new();
        let project = app.state.workspace.projects[0].id.clone();
        let schedule = Schedule::new(
            Plan {
                bot: Some(BotRef::Own("checker".into())),
                project: project.clone(),
                instruction: "Look".into(),
                place: RunPlace::Worktree,
                trigger: Trigger::Every { minutes: 60 },
                agent: AgentId::ClaudeCode,
                model: None,
                effort: None,
                mode: Mode::Ask,
            },
            0,
        );
        let id = schedule.id.clone();
        app.state.scheduling.kept.all.push(schedule);
        let edit = |app: &mut App, at| {
            let schedule = Some(id.clone());
            app.state.perform(at, Action::EditSchedule { schedule });
        };
        let save = |app: &mut App, at, instruction: &str| {
            let draft = ScheduleDraft {
                id: "d".into(),
                schedule: Some(id.clone()),
                bot: Some(BotChoice {
                    folder: "checker".into(),
                    is_of_project: false,
                }),
                project: project.clone(),
                instruction: instruction.into(),
                place: SchedulePlace::Worktree,
                trigger: ScheduleTrigger::Every { minutes: 60 },
                agent: AgentId::ClaudeCode.into(),
                model: None,
                effort: None,
                mode: AgentMode::Ask,
            };
            app.state.perform(at, Action::SaveSchedule { draft });
            let sheet = app.state.schedule_sheet(app.screen(at));
            sheet.map(|sheet| sheet.refused.unwrap().problem)
        };
        let instruction = |app: &App| {
            let kept = &app.state.scheduling.kept;
            kept.get(&id).unwrap().plan.instruction.clone()
        };
        let other = app.other;
        edit(&mut app, ONE);
        edit(&mut app, other);
        // That is not in the sheet.
        app.state
            .scheduling
            .kept
            .get_mut(&id)
            .unwrap()
            .turn(false, 1);
        assert_eq!(save(&mut app, ONE, "one"), None);
        for _ in 0..2 {
            assert_eq!(save(&mut app, other, "two"), Some(tr!("schedules-changed")));
            assert_eq!(instruction(&app), "one");
        }
        let sheet = app.state.schedule_sheet(app.screen(other)).unwrap().id;
        app.state.perform(other, Action::CloseSchedule { sheet });
        edit(&mut app, other);
        assert_eq!(save(&mut app, other, "two"), None);
        assert_eq!(instruction(&app), "two");
    }
}
