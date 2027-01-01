// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The app as far as it draws nothing. All that happens comes in here, and what is to be done comes
//! out, in its order.

use std::time::Instant;

use redshift_protocol::contract::{
    Action, GuardState, IconsSnapshot, MachinesSnapshot, OnSessions, ReportSnapshot, SidePanel,
    SidebarPlace, Writing,
};
use redshift_protocol::layout::Layout;
use redshift_protocol::message::{
    Answer, FromScreen, Menus, Part, Question, Refusal, Shown, ToScreen, Work,
};

use crate::about_host;
use crate::connection::{self, Connection, OwnHost, Quits, State, Trouble, User, Who};
use crate::dialog::Dialog;
use crate::drafts::Key;
use crate::hosts::HostId;
use crate::leaving::{self, About, Host, How, Leaving, Reply};
use crate::log::{Past, Version};
use crate::machine::{self, Machines};
use crate::menus::{self, Answering, Command, Item, List, Row, Seen};
use crate::not_done::NotDone;
use crate::put_away::{self, KeysAt, Pressed};
use crate::quitting;
use crate::report::{self, Report};
use crate::screen::{Screen, changes_text};
use crate::sidebar::{Sidebar, Target};
use crate::wire::Order;

mod front;

pub use front::To;
use front::{Front, Other, can_answer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alarm {
    Connection(connection::Alarm),
    Leaving(leaving::Alarm),
}

/// What is looked at now and then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Drafts,
    Guard,
    /// Whether the session that the user goes to has come, by the number of that.
    Switch(u64),
}

#[derive(Debug)]
pub enum Event {
    Connection(connection::Event),
    Machine(machine::Event),
    Leaving(leaving::Event),
    /// Answers [`Order::LoadLayout`].
    Arranged(Layout),
    /// A wait is over.
    Time {
        alarm: Alarm,
        own: OwnHost,
        user: User,
    },
    /// The same of [`Effect::LookSoon`].
    Looks {
        at: HostId,
        look: Look,
    },
    /// The user did something in the window, its menus or the settings that is about this host.
    Did {
        on: HostId,
        action: Action,
    },
    /// How the window or the app is now, for the hosts.
    Window {
        to: To,
        says: FromScreen,
    },
    /// The app ends right after this.
    Ends,
    /// The user does not want to wait any longer for the work.
    WantsNow {
        own: OwnHost,
    },
    /// The window shows a [`ToScreen::Show`], after the drafts that waited for it
    /// ([`Effect::ShowDrafts`]). `chat` is that of the chat, if it was in it.
    Showed {
        on: HostId,
        number: u64,
        is_read: bool,
        chat: Option<String>,
    },
    /// Before anything takes it.
    Pressed(Pressed),
    WindowOpened,
    /// The user sees an image that goes with a message. Answered with [`Effect::ShowPicture`] once there
    /// is a picture of it.
    SeesImage {
        session: String,
        path: String,
    },
    /// The file of a [`ToScreen::ShowFile`] is not there any more, or is now something else.
    CouldNotShowFile,
    /// The fields that could show what waited for that. Answers [`Effect::ShowDrafts`].
    DraftsShown {
        on: HostId,
        shown: Vec<(Key, Writing)>,
    },
    /// Answers [`Effect::ShowGuard`], if the chat could show it.
    GuardShown {
        on: HostId,
        state: GuardState,
    },
    /// A dialog for the host is about to open.
    OpensQuestion {
        on: HostId,
        id: String,
        question: Question,
    },
    AnswersQuestion {
        on: HostId,
        id: String,
        answer: Answer,
    },
    /// A dialog about why there is no connection is about to open.
    OpensTrouble(Trouble),
    /// Answers [`Effect::AskAboutHost`].
    SaidOfHost {
        question: about_host::Question,
        answer: about_host::Answer,
        own: OwnHost,
    },
    /// The user wants to report a problem.
    Reports,
    /// Answers [`Order::LookBack`].
    Noted {
        system: Version,
        past: Past,
    },
}

#[derive(Debug)]
pub enum Effect {
    /// For the [`Wire`](crate::wire::Wire).
    Wire(Order),
    /// Is told to the app in a turn of its own.
    Later(Box<Event>),
    /// What is so of the connection with this host.
    ShowState(HostId, State),
    /// Answered with [`Event::SaidOfHost`].
    AskAboutHost(about_host::Question),
    /// The host answered, so that [`about_host::Question::Silence`] is moot.
    EndAskingAboutSilence,
    /// Whether the host goes on without the window.
    ShowShared(bool),
    /// Why the last thing that the user did does not come about, until they do something else.
    ShowNotDone(HostId, Option<String>),
    /// What can be undone of what the user put away.
    ShowPutAway(Option<put_away::Shown>),
    /// How many sessions wait for the user besides the selected one.
    ShowWaiting(u32),
    /// A part of the window that is made here, or of a host whose session the window does not show.
    ShowPart(HostId, Shown),
    /// Puts the chat of that host and what goes with it into the window, in the place of another.
    ShowFront(HostId),
    /// Nothing but a title, until that.
    ShowBlank {
        title: String,
    },
    /// What the views of that host have is not needed any more.
    ForgetHost(HostId),
    LoseShells,
    WatchShells,
    /// Another app without a host may have the same data.
    WatchForOlder,
    /// Those of [`App::waiting_drafts`].
    ShowDrafts(HostId),
    /// That of [`App::guard_to_show`].
    ShowGuard(HostId),
    /// A small one of the image at `path`, as a PNG or JPEG.
    ShowPicture {
        path: String,
        data: Vec<u8>,
    },
    /// What the host has for the rest of the window.
    Pass {
        from: HostId,
        message: Box<ToScreen<Shown>>,
    },
    /// Answered with [`Event::AnswersQuestion`].
    AskForHost {
        on: HostId,
        id: String,
        question: Question,
    },
    /// Answered with [`leaving::Event::Answered`].
    AskToLeave(About, Dialog),
    /// Has macOS ask the app to quit, after what runs now.
    Terminate,
    /// It waits to hear that the app quits.
    ReplyToMac,
    InstallUpdate,
    ForgetUpdate,
    BringForward {
        app: i32,
    },
    /// Tells the host how the window is. It is answered with [`Event::Window`], as is the next.
    TellWindow(HostId),
    /// Tells the host what shows beside its chat and below.
    TellPanels(HostId),
    /// Opens its window, or brings it to the front.
    OpenReport(ReportSnapshot),
    /// Shows something else in it.
    ShowReport(ReportSnapshot),
    CloseReport,
    /// In the settings.
    ShowMachines(MachinesSnapshot),
    Copy(String),
    /// A page that the app itself chose.
    OpenPage(&'static str),
}

impl From<Order> for Effect {
    fn from(order: Order) -> Self {
        Self::Wire(order)
    }
}

pub struct App {
    /// With the host of this Mac.
    connection: Connection,
    own: Screen,
    others: Vec<Other>,
    front: Front,
    sidebar: Sidebar,
    /// It was asked how that was arranged.
    knows_layout: bool,
    machines: Machines,
    /// What the settings show of them.
    shown_machines: Option<MachinesSnapshot>,
    shown_put_away: Option<put_away::Shown>,
    /// What was put away on each host and can be undone, by its ID, in the order in which that came.
    notices: Vec<(HostId, String)>,
    /// The session that was put away when the user went on to one of another host. To undo that brings
    /// them back.
    left: Option<Target>,
    leaving: Leaving,
    answering: Answering,
    /// The last one. What the user chose for it stays for the next.
    report: Option<Report>,
    language: String,
}

/// The user goes on to something else, so that what is picked is not what they look at any more.
fn leaves_picked(action: &Action) -> bool {
    front::begins(action)
        || matches!(
            action,
            Action::SelectSession { .. }
                | Action::SelectBeside { .. }
                | Action::NextWaiting
                | Action::ArrangeSidebar { .. }
                | Action::ShowPlace { .. }
                | Action::ShowSchedules { .. }
        )
}

fn is_about_picking(action: &Action) -> bool {
    matches!(
        action,
        Action::PickSession { .. } | Action::PickBeside { .. } | Action::LeavePicked
    )
}

fn select(target: Target) -> (HostId, Action) {
    let session = target.session;
    (target.host, Action::SelectSession { session })
}

/// What the user does about other machines, if it is about them.
fn about_machines(action: &Action) -> Option<machine::Event> {
    use machine::Event;
    let of = |machine: &String| machine.clone();
    Some(match action {
        Action::AddMachine { address } => Event::Adds {
            destination: address.clone(),
        },
        Action::AgreeToMachine { fingerprint } => Event::Agrees {
            fingerprint: fingerprint.clone(),
        },
        Action::StopAddingMachine => Event::StopsAdding,
        Action::RenameMachine { machine, name } => Event::Renames {
            id: of(machine),
            name: name.clone(),
        },
        Action::RemoveMachine { machine } => Event::Removes { id: of(machine) },
        Action::ConnectMachine { machine } => Event::Connects { id: of(machine) },
        Action::StartMachine { machine } => Event::Starts { id: of(machine) },
        Action::CheckMachine { machine } => Event::Checks { id: of(machine) },
        Action::ReplaceMachineKey { fingerprint } => Event::Replaces {
            fingerprint: fingerprint.clone(),
        },
        Action::StopCheckingMachine => Event::StopsChecking,
        _ => return None,
    })
}

impl App {
    /// `language` is that of the user. `is_far` is whether the host counts as one of another Mac.
    pub fn new(language: impl Into<String>, is_far: bool) -> Self {
        let language = language.into();
        Self {
            connection: Connection::new(language.clone()),
            own: Screen::new(HostId::Own, is_far),
            others: Vec::new(),
            front: Front::new(),
            sidebar: Sidebar::default(),
            knows_layout: false,
            machines: Machines::new(language.clone()),
            shown_machines: None,
            shown_put_away: None,
            notices: Vec::new(),
            left: None,
            leaving: Leaving::new(is_far),
            answering: Answering::default(),
            report: None,
            language,
        }
    }

    /// What is to be done, in this order. Nothing of the app may be borrowed while it is: a dialog
    /// has the app hear more.
    pub fn on(&mut self, event: Event, now: Instant) -> Vec<Effect> {
        let mut effects = Vec::new();
        let does = &mut effects;
        match event {
            Event::Connection(event) => self.connect(event, now, does),
            Event::Machine(event) => self.tell_machines(event, now, does),
            Event::Leaving(event) => self.leave(event, now, does),
            Event::Arranged(layout) => {
                self.sidebar.set_layout(layout);
                self.show_sidebar(does);
                self.show_machines(does);
            }
            Event::Time { alarm, own, user } => self.time(alarm, own, user, now, does),
            Event::Looks {
                look: Look::Switch(turn),
                ..
            } => self.stop_showing(turn, does),
            Event::Window { to, says } => {
                self.look_at_window(&says, does);
                self.tell_of_window(&to, &says, does);
            }
            Event::Ends => {
                for other in &mut self.others {
                    other.tell_all(now, does);
                }
            }
            Event::Looks { at, look } => {
                if let Some(screen) = self.screen(&at) {
                    screen.look(look, now, does);
                }
            }
            Event::Did { on, action } => self.did(&on, action, now, does),
            Event::Reports => does.push(Order::LookBack(report::LOOKS_BACK).into()),
            Event::Noted { system, past } => {
                let report = self.make_report(&system, &past);
                does.push(Effect::OpenReport(report.snapshot()));
                self.report = Some(report);
            }
            Event::WantsNow { own } => {
                let work = self.work().clone();
                self.leave(leaving::Event::WantsNow { own, work }, now, does);
            }
            Event::Showed {
                on,
                number,
                is_read,
                chat,
            } => {
                if let Some(screen) = self.screen(&on) {
                    screen.showed((number, is_read), chat.as_deref(), now, does);
                }
                self.look_who_came(&on, now, does);
            }
            Event::Pressed(key) => {
                for screen in self.screens() {
                    screen.pressed(key);
                }
            }
            Event::WindowOpened => self.own.look_at_guard(now, does),
            Event::SeesImage { session, path } => {
                // Those of another machine are not here.
                if self.front() == HostId::Own {
                    self.own.sees_image(session, path, does);
                }
            }
            Event::CouldNotShowFile => {
                let not_done = NotDone::Refused(Refusal::NoFile);
                self.own.show_not_done(not_done, does);
            }
            Event::DraftsShown { on, shown } => {
                if let Some(screen) = self.screen(&on) {
                    screen.drafts_shown(&shown, now, does);
                }
            }
            Event::GuardShown { on, state } => {
                if let Some(screen) = self.screen(&on) {
                    screen.guard_shown(state);
                }
            }
            Event::OpensQuestion { on, id, question } => self.open_question(on, id, question, does),
            Event::AnswersQuestion { on, id, answer } => {
                if let Some(screen) = self.screen(&on) {
                    let answer = screen.answer_question(id, answer);
                    screen.say(answer, does);
                }
            }
            Event::OpensTrouble(trouble) => {
                if self.quits() == Quits::Ends {
                    self.leave(leaving::Event::Leaves, now, does);
                } else {
                    does.push(Effect::AskAboutHost(about_host::Question::Trouble(trouble)));
                }
            }
            Event::SaidOfHost {
                question,
                answer,
                own,
            } => self.heard_of_host(question, answer, own, now, does),
        }
        self.show_put_away(does);
        self.say_in_front(does);
        effects
    }

    fn look_at_window(&mut self, says: &FromScreen, does: &mut Vec<Effect>) {
        if let FromScreen::SidebarShown { is_shown } = says
            && self.sidebar.set_hidden(!is_shown)
        {
            self.show_sidebar(does);
        }
    }

    fn time(
        &mut self,
        alarm: Alarm,
        own: OwnHost,
        user: User,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        match alarm {
            Alarm::Connection(alarm) => {
                let time = connection::Event::Time { alarm, own, user };
                self.connect(time, now, does);
            }
            Alarm::Leaving(alarm) => {
                let time = leaving::Event::Time {
                    alarm,
                    host: self.host(own),
                    is_busy: user.is_busy,
                };
                self.leave(time, now, does);
            }
        }
    }

    fn open_question(
        &mut self,
        on: HostId,
        id: String,
        question: Question,
        does: &mut Vec<Effect>,
    ) {
        let quits = self.quits();
        let Some(screen) = self.screen(&on) else {
            return;
        };
        let can_answer = can_answer(&on, &question);
        match screen.refuse_question(&id, can_answer && quits == Quits::No) {
            Some(unasked) => screen.say(unasked, does),
            None => does.push(Effect::AskForHost { on, id, question }),
        }
    }

    fn did(&mut self, on: &HostId, action: Action, now: Instant, does: &mut Vec<Effect>) {
        match action {
            Action::CancelDeparture => self.leave(leaving::Event::Stays, now, does),
            Action::IncludeLog { on } => {
                if let Some(report) = &mut self.report {
                    report.include_log(on);
                    does.push(Effect::ShowReport(report.snapshot()));
                }
            }
            Action::CopyReport { opens } => {
                if let Some(report) = &self.report {
                    does.push(Effect::Copy(report.text()));
                    if opens {
                        does.extend([Effect::OpenPage(report::PAGE), Effect::CloseReport]);
                    }
                }
            }
            Action::CloseReport => does.push(Effect::CloseReport),
            action => {
                if let Some(event) = about_machines(&action) {
                    return self.tell_machines(event, now, does);
                }
                if changes_text(&action) {
                    for screen in self.screens() {
                        screen.leave_keys();
                    }
                }
                let Some(on) = self.host_for(on, &action) else {
                    return;
                };
                if let Action::ShowPull { session } = action {
                    return self.show_pull(&on, session, now, does);
                }
                if let Action::DoToPicked { what } = action {
                    return self.do_to_picked(&what, now, does);
                }
                if self.sidebar.pick(&on, &action)
                    || leaves_picked(&action) && self.sidebar.leave_picked()
                {
                    self.show_sidebar(does);
                }
                if is_about_picking(&action) {
                    return;
                }
                let Some((on, action)) = self.in_sidebar(on, action, does) else {
                    return;
                };
                self.awaits_begin(&on, &action);
                self.looks_at_schedules(&on, &action, now, does);
                match action {
                    Action::SelectSession { session } if self.changes_front(&on) => {
                        self.go(&on, session, now, does);
                    }
                    Action::NewShell { .. } if on != HostId::Own => {
                        if let Some(screen) = self.screen(&on) {
                            screen.show_not_done(NotDone::NoShells, does);
                        }
                    }
                    action => {
                        if let Some(screen) = self.screen(&on) {
                            screen.act(action, now, does);
                        }
                    }
                }
            }
        }
    }

    fn show_pull(&mut self, on: &HostId, session: String, now: Instant, does: &mut Vec<Effect>) {
        self.did(on, Action::SelectSession { session }, now, does);
        // Else the user reads why they stay where they are.
        if self.screen_of(on).is_some_and(Screen::is_welcome) {
            let panel = SidePanel::Pull;
            does.push(Effect::Pass {
                from: on.clone(),
                message: Box::new(ToScreen::ShowPanel { panel }),
            });
        }
    }

    fn do_to_picked(&mut self, what: &OnSessions, now: Instant, does: &mut Vec<Effect>) {
        for (host, sessions) in self.sidebar.picked_for(what) {
            let what = what.clone();
            if let Some(screen) = self.screen(&host) {
                screen.act(Action::DoToSessions { sessions, what }, now, does);
            }
        }
        // Those that are not deleted stay picked, as when the user does not agree.
        if *what != (OnSessions::Delete {}) && self.sidebar.leave_picked() {
            self.show_sidebar(does);
        }
    }

    /// The host of this Mac says whether the schedules are in the sidebar, also for those of a bot of
    /// another machine.
    fn looks_at_schedules(
        &mut self,
        on: &HostId,
        action: &Action,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        match action {
            Action::ShowSchedules { .. } if *on != HostId::Own => {
                if self.screen_of(on).is_some_and(Screen::is_welcome) {
                    self.sidebar.shows_one_bot(Some(on));
                    let place = SidebarPlace::Schedules;
                    self.own.act(Action::ShowPlace { place }, now, does);
                }
            }
            Action::ShowSchedules { .. } | Action::ShowPlace { .. } => {
                self.sidebar.shows_one_bot(None);
            }
            _ => {}
        }
    }

    /// Does what is about the lists of the sidebar. Returns what is left to do, and for which host.
    fn in_sidebar(
        &mut self,
        on: HostId,
        action: Action,
        does: &mut Vec<Effect>,
    ) -> Option<(HostId, Action)> {
        if self.sidebar.arrange(&on, &action) {
            does.push(Order::SaveLayout(self.sidebar.layout().clone()).into());
            self.show_sidebar(does);
            self.show_machines(does);
            // The schedules may be in its place.
            return matches!(action, Action::ArrangeSidebar { .. }).then_some((
                on,
                Action::ShowPlace {
                    place: SidebarPlace::Sessions,
                },
            ));
        }
        if self.sidebar.closes_away(&on, &action) {
            self.show_sidebar(does);
            return None;
        }
        let (on, action) = match action {
            Action::NextWaiting => select(self.sidebar.next_waiting()?),
            Action::SelectBeside { forward } => select(self.sidebar.beside(forward)?),
            action => (on, action),
        };
        if let Action::SelectSession { session } = &action {
            self.left = None;
            if self.is_aim(&on) && self.screen_of(&on).is_some_and(Screen::is_welcome) {
                self.sidebar.goes_to(session);
            }
        }
        Some((on, action))
    }

    /// Shows its lists anew, and tells the hosts which are open.
    fn show_sidebar(&mut self, does: &mut Vec<Effect>) {
        let shown = self.sidebar.shown();
        does.extend(shown.map(|shown| Effect::ShowPart(HostId::Own, shown)));
        self.tell_hosts(does);
    }

    /// Tells each host which of what it has shows.
    fn tell_hosts(&mut self, does: &mut Vec<Effect>) {
        let (own, others) = (&self.own, &self.others);
        let screen = |host: &HostId| match host {
            HostId::Own => Some(own),
            HostId::Machine(_) => others.iter().find_map(|other| other.screen_if(host)),
        };
        let news = self
            .sidebar
            .news(|host| screen(host).is_some_and(Screen::is_welcome));
        for (host, message) in news {
            if let Some(screen) = screen(&host) {
                screen.say(message, does);
            }
        }
    }

    /// What the host sent goes on with the lists made of it, so that all parts of an update still show
    /// together.
    fn arrange(&mut self, message: &mut ToScreen<Shown>, now: Instant, does: &mut Vec<Effect>) {
        let ToScreen::Show { snapshots, .. } = message else {
            return;
        };
        let sidebars = snapshots.iter_mut().filter(|it| it.part == Part::Sidebar);
        for shown in sidebars {
            // One that cannot be read stays as it is, which the view finds out too.
            let Ok(entries) = serde_json::from_str(shown.body.get()) else {
                continue;
            };
            let came = self.sidebar.came(entries);
            self.go_on(&HostId::Own, came, now, does);
            if let Some(made) = self.sidebar.shown() {
                *shown = made;
            }
            self.tell_hosts(does);
            does.push(Effect::ShowWaiting(self.sidebar.waiting()));
        }
    }

    /// Of several, the one that came last.
    fn show_put_away(&mut self, does: &mut Vec<Effect>) {
        let all = std::iter::once((HostId::Own, &self.own)).chain(self.far_screens());
        let all = all.filter_map(|(host, screen)| Some((host, screen.put_away()?)));
        let all: Vec<_> = all.collect();
        let known = &mut self.notices;
        known.retain(|(host, id)| {
            let mut all = all.iter();
            all.any(|(of, shown)| of == host && shown.notice.id == *id)
        });
        for (host, shown) in &all {
            let id = &shown.notice.id;
            if !known.iter().any(|it| it.0 == *host && it.1 == *id) {
                known.push((host.clone(), id.clone()));
            }
        }
        let latest = known.last().map(|(host, _)| host);
        let now = all.into_iter().find(|(host, _)| Some(host) == latest);
        let now = now.map(|(_, shown)| shown);
        if now != self.shown_put_away {
            self.shown_put_away.clone_from(&now);
            does.push(Effect::ShowPutAway(now));
        }
    }

    fn make_report(&self, system: &Version, past: &Past) -> Report {
        let connection = &self.connection;
        let host = connection.version().map(|version| report::Host {
            version,
            is_silent: connection.is_silent(),
            agents: &self.own.menus().agents,
        });
        let mut report = Report::new(system, &self.language, host.as_ref(), past);
        if let Some(last) = &self.report {
            report.include_log(last.has_log());
        }
        report
    }

    /// macOS waits for this answer, so it is not an [`Event`].
    /// The effects come before the dialog of [`Reply::Ask`].
    pub fn asked_to_quit(&mut self, how: How, own: OwnHost, now: Instant) -> (Reply, Vec<Effect>) {
        let host = self.host(own);
        let (reply, done) = self
            .leaving
            .asked_to_quit(how, host, &self.own.menus().work);
        let mut effects = Vec::new();
        self.do_all(done, now, &mut effects);
        (reply, effects)
    }

    /// What the user said to the dialog of [`Reply::Ask`].
    pub fn answered(
        &mut self,
        answer: quitting::Answer,
        own: OwnHost,
        now: Instant,
    ) -> (Reply, Vec<Effect>) {
        let (reply, done) = self
            .leaving
            .answered(answer, self.host(own), &self.own.menus().work);
        let mut effects = Vec::new();
        self.do_all(done, now, &mut effects);
        (reply, effects)
    }

    fn host(&self, own: OwnHost) -> Host {
        Host {
            own,
            is_welcome: self.is_welcome(),
        }
    }

    fn connect(&mut self, event: connection::Event, now: Instant, does: &mut Vec<Effect>) {
        if !std::mem::replace(&mut self.knows_layout, true) {
            does.push(Order::LoadLayout.into());
        }
        let done = self.connection.on(event, self.quits(), now);
        self.own.set_welcome(self.connection.is_welcome());
        self.reaches(&HostId::Own, self.is_open() && self.is_welcome(), does);
        if let Some(event) = self.connected(done, now, does) {
            self.leave(event, now, does);
        }
        // Of the apps with the same data, its host gives only one the window.
        if self.own.has_window() {
            let own = self.connection.host().map(Into::into);
            self.tell_machines(machine::Event::Begins { own }, now, does);
        }
    }

    /// Does that about the connection. Returns what it is for the app as a whole, which comes after
    /// all of it.
    fn connected(
        &mut self,
        done: Vec<connection::Effect>,
        now: Instant,
        does: &mut Vec<Effect>,
    ) -> Option<leaving::Event> {
        let mut leaves = None;
        for effect in done {
            let done = match effect {
                connection::Effect::Open { number } => Order::Open { number }.into(),
                connection::Effect::Launch => Order::Launch.into(),
                connection::Effect::Send(message) => Order::Send(message).into(),
                connection::Effect::Close => Order::Close.into(),
                connection::Effect::End(who) => Order::End(who).into(),
                connection::Effect::Kill(who) => Order::Kill(who).into(),
                connection::Effect::Wait { alarm, after } => Order::Wait {
                    alarm: Alarm::Connection(alarm),
                    after,
                }
                .into(),
                connection::Effect::Show(state) => Effect::ShowState(HostId::Own, state),
                connection::Effect::Ask(trouble) => {
                    Effect::Later(Box::new(Event::OpensTrouble(trouble)))
                }
                connection::Effect::AskAboutSilence { is_shared } => {
                    Effect::AskAboutHost(about_host::Question::Silence { is_shared })
                }
                connection::Effect::EndAskingAboutSilence => Effect::EndAskingAboutSilence,
                connection::Effect::Unsent => {
                    self.own.show_not_done(NotDone::TooLarge, does);
                    continue;
                }
                connection::Effect::LoseShells => Effect::LoseShells,
                connection::Effect::WatchShells => Effect::WatchShells,
                connection::Effect::Note(note) => Order::Note(note).into(),
                connection::Effect::Greeted => {
                    // Before the host hears what the user sees.
                    let is_front = self.is_aim(&HostId::Own);
                    does.push(Order::Send(FromScreen::Front { is_front }).into());
                    self.sidebar.greeted();
                    self.tell_hosts(does);
                    self.own.greeted(now, does);
                    self.is_connected_again(&HostId::Own, does);
                    leaves = Some(leaving::Event::Welcomed);
                    Effect::WatchForOlder
                }
                connection::Effect::StopWithHost => {
                    leaves = Some(leaving::Event::Stopped);
                    continue;
                }
                connection::Effect::QuitOnceGone => {
                    leaves = Some(leaving::Event::OnlyWaits);
                    continue;
                }
                connection::Effect::QuitWithoutHost => {
                    leaves = Some(leaving::Event::Leaves);
                    continue;
                }
                connection::Effect::Pass(mut message) => {
                    self.arrange(&mut message, now, does);
                    self.look_what_came_of(&HostId::Own, &message, now, does);
                    leaves = self.own.hear(*message, does);
                    continue;
                }
            };
            does.push(done);
        }
        leaves
    }

    fn tell_machines(&mut self, event: machine::Event, now: Instant, does: &mut Vec<Effect>) {
        let orders = self.machines.on(event, now);
        does.extend(orders.into_iter().map(|order| Order::Machine(order).into()));
        let machines: Vec<_> = self.machines.with_lists().collect();
        let changed = self.sidebar.set_machines(&machines);
        if !changed.gone.is_empty() {
            does.push(Order::SaveLayout(self.sidebar.layout().clone()).into());
        }
        self.have_others(does);
        for host in changed.gone {
            self.lose_other(&host, now, does);
            let none = IconsSnapshot { icons: Vec::new() };
            if let Ok(body) = serde_json::value::to_raw_value(&none) {
                let part = Part::Icons;
                does.push(Effect::ShowPart(host, Shown { part, body }));
            }
        }
        let mut is_other = changed.is_any;
        for news in self.machines.news() {
            is_other |= self.hear_of(news, now, does);
        }
        if is_other {
            self.show_sidebar(does);
        }
        self.show_states(does);
        self.show_machines(does);
    }

    /// The settings have them only in debug builds.
    fn show_machines(&mut self, does: &mut Vec<Effect>) {
        if cfg!(debug_assertions) {
            let joins_copies = !self.sidebar.layout().keeps_copies_apart;
            let snapshot = self.machines.snapshot(joins_copies);
            if self.shown_machines.as_ref() != Some(&snapshot) {
                does.push(Effect::ShowMachines(snapshot.clone()));
                self.shown_machines = Some(snapshot);
            }
        }
    }

    fn heard_of_host(
        &mut self,
        question: about_host::Question,
        answer: about_host::Answer,
        own: OwnHost,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        use about_host::{Answer, Question};
        let event = match (answer, question) {
            (Answer::Quits, _) => return self.leave(leaving::Event::Leaves, now, does),
            (Answer::Ends, Question::Trouble(trouble)) => {
                return does.push(Effect::AskAboutHost(Question::Ending(trouble)));
            }
            (Answer::Returns, Question::Ending(trouble)) => {
                return does.push(Effect::Later(Box::new(Event::OpensTrouble(trouble))));
            }
            (Answer::Ends | Answer::Returns, _) => return,
            (Answer::TriesAgain, _) => connection::Event::Connects,
            (Answer::Agrees, _) => connection::Event::Replaces(own),
            (Answer::Waits, _) => connection::Event::Waits,
            (Answer::Restarts, _) => connection::Event::Restarts(own),
        };
        self.connect(event, now, does);
    }

    fn leave(&mut self, event: leaving::Event, now: Instant, does: &mut Vec<Effect>) {
        let done = self.leaving.on(event);
        self.do_all(done, now, does);
    }

    fn do_all(&mut self, done: Vec<leaving::Effect>, now: Instant, does: &mut Vec<Effect>) {
        for effect in done {
            let done = match effect {
                leaving::Effect::Send(message) => {
                    self.own.send(message, now, does);
                    continue;
                }
                leaving::Effect::Kill => Order::Kill(Who::Last).into(),
                leaving::Effect::Wait { alarm, after } => Order::Wait {
                    alarm: Alarm::Leaving(alarm),
                    after,
                }
                .into(),
                leaving::Effect::Ask(about, dialog) => Effect::AskToLeave(about, dialog),
                leaving::Effect::StartHost => {
                    self.connect(connection::Event::Connects, now, does);
                    continue;
                }
                leaving::Effect::Terminate => Effect::Terminate,
                leaving::Effect::ReplyToMac => Effect::ReplyToMac,
                leaving::Effect::InstallUpdate => Effect::InstallUpdate,
                leaving::Effect::ForgetUpdate => Effect::ForgetUpdate,
                leaving::Effect::BringForward { app } => Effect::BringForward { app },
                leaving::Effect::TellWindow => Effect::TellWindow(HostId::Own),
                leaving::Effect::Note(note) => Order::Note(note).into(),
            };
            does.push(done);
        }
    }

    pub fn quits(&self) -> Quits {
        self.leaving.quits()
    }

    /// Whether there is a connection.
    pub fn is_open(&self) -> bool {
        self.connection.is_open()
    }

    /// Whether there is one, and the host takes what the user does.
    pub fn is_welcome(&self) -> bool {
        self.connection.is_welcome()
    }

    /// What the menus depend on, as the host in front told of it last.
    pub fn menus(&self) -> &Menus {
        self.in_window().menus()
    }

    /// What goes on at the host of this Mac.
    pub fn work(&self) -> &Work {
        &self.own.menus().work
    }

    /// What fields are to show, and whether the user goes on after it.
    pub fn waiting_drafts(&self, of: &HostId) -> Vec<(Key, Writing, bool)> {
        let screen = self.screen_of(of);
        screen.map_or_else(Vec::new, |screen| screen.drafts().waiting())
    }

    /// What the chat of that host is to show, if it shows something else.
    pub fn guard_to_show(&self, of: &HostId, now: Instant) -> Option<GuardState> {
        self.screen_of(of)?.guard_to_show(now)
    }

    /// Whether Esc leaves the sessions that are picked in the sidebar, before anything else takes it.
    pub fn takes_escape(&self, at: KeysAt) -> bool {
        at == KeysAt::Window && self.sidebar.picked().is_some()
    }

    /// What the item of `command` is to be like in a menu that opens now, while the user works in a
    /// shell or not.
    pub fn menu_item(&mut self, command: &Command, is_in_shell: bool, now: Instant) -> Item {
        if matches!(command, Command::Allow | Command::Deny) {
            let mut answering = std::mem::take(&mut self.answering);
            answering.opened(self.in_window().guard(), now);
            self.answering = answering;
        }
        let (host, front) = match command {
            Command::RemoveProject(host, _) => match self.screen_of(host) {
                Some(screen) => (host.clone(), screen),
                None => return Item::default(),
            },
            Command::NewSchedule => (HostId::Own, &self.own),
            _ => (self.front(), self.in_window()),
        };
        let seen = Seen {
            is_open: if host == HostId::Own {
                self.is_open()
            } else {
                front.is_welcome()
            },
            menus: front.menus(),
            guard: front.guard(),
            answering: &self.answering,
            asked: front.asked(),
            is_in_shell,
            around: self.sidebar.around(),
            put_away: self.shown_put_away.as_ref().map(|shown| &shown.notice),
        };
        menus::item(command, seen)
    }

    /// What is in the menu of `list` when it opens now.
    pub fn rows(&self, list: List) -> Vec<Row> {
        if list == List::Projects {
            let others = self.far_screens();
            let all: Vec<_> = std::iter::once((HostId::Own, &self.own))
                .chain(others)
                .collect();
            let all: Vec<_> = (all.iter())
                .map(|(host, screen)| menus::OfHost {
                    host,
                    machine: self.sidebar.label(host),
                    menus: screen.menus(),
                })
                .collect();
            return menus::project_rows(&all);
        }
        let front = self.in_window();
        menus::rows(list, front.menus(), front.asked())
    }

    /// What the user did by choosing `command`, and for which host. It is told as [`Event::Did`].
    pub fn chosen(&mut self, command: &Command) -> Vec<(HostId, Action)> {
        if let Some(picks) = self.sidebar.around().does(command) {
            return vec![(HostId::Own, picks)];
        }
        match command {
            Command::SessionAt(number) => {
                let target = self.sidebar.at(*number);
                return target.map(select).into_iter().collect();
            }
            Command::UndoPutAway => {
                let notice = self.shown_put_away.iter().map(|shown| &shown.notice);
                let undo = notice.filter(|it| put_away::can_undo(it)).filter_map(|it| {
                    let id = it.id.clone();
                    let (host, _) = self.notices.iter().find(|(_, known)| *known == id)?;
                    Some((host.clone(), Action::UndoPutAway { id }))
                });
                return undo.collect();
            }
            _ => {}
        }
        let mut answering = std::mem::take(&mut self.answering);
        let actions = command.actions(self.in_window().menus(), &mut answering);
        self.answering = answering;
        let front = match command {
            Command::RemoveProject(host, _) => host.clone(),
            Command::NewSchedule => HostId::Own,
            _ => self.front(),
        };
        let all = actions.into_iter().map(|action| (front.clone(), action));
        all.collect()
    }

    /// What the screen has of what the user writes, for a check without the window.
    pub fn debug_drafts(&self) -> String {
        self.in_window().drafts().debug()
    }

    /// How it stands with the other machines, for the same.
    pub fn debug_machines(&self) -> String {
        self.machines.debug()
    }

    /// What the chat was given of the approvals, for the same.
    pub fn debug_guard(&self) -> String {
        serde_json::to_string(&self.in_window().shown_guard()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use redshift_protocol::contract::{SidebarSnapshot, SidebarTab};
    use std::time::Duration;

    use redshift_protocol::contract::{ComposePlace, Decision, Field, PutAwayKind, PutAwayNotice};
    use redshift_protocol::envelope::FROM_SCREEN;
    use redshift_protocol::link::Heard;
    use redshift_protocol::message::{Bytes, Showing, Speaks};

    use super::*;
    use crate::menus::Picks;
    use crate::put_away::KeysAt;

    struct Trial {
        app: App,
        now: Instant,
        own: OwnHost,
        /// Of the last connection.
        number: u64,
    }

    impl Trial {
        fn new() -> Self {
            Self {
                app: App::new("en", false),
                now: Instant::now(),
                own: OwnHost::default(),
                number: 0,
            }
        }

        fn connected() -> Self {
            let mut trial = Self::new();
            trial.own.runs = true;
            trial.come_in();
            trial
        }

        fn on(&mut self, event: Event) -> Vec<String> {
            brief(&self.app.on(event, self.now))
        }

        fn opened(&mut self) -> u64 {
            let connects = Event::Connection(connection::Event::Connects);
            let effects = self.app.on(connects, self.now);
            let number = effects.iter().find_map(|effect| match effect {
                Effect::Wire(Order::Open { number }) => Some(*number),
                _ => None,
            });
            let number = number.expect("it connects");
            self.number = number;
            let program = "/A.app/Contents/MacOS/redshift".into();
            self.on(Event::Connection(connection::Event::Opened {
                number,
                program,
            }));
            number
        }

        fn come_in(&mut self) -> Vec<String> {
            let number = self.opened();
            self.hear(number, ToScreen::Greet { key: "k".into() });
            let welcome = ToScreen::Welcome {
                speaks: Speaks::own(),
                version: "1".into(),
                working: 0,
                machine: None,
                host: None,
                now: None,
            };
            self.hear(number, welcome)
        }

        fn hear(&mut self, number: u64, message: ToScreen<Shown>) -> Vec<String> {
            let what = Heard::Message(message);
            let mut done = self.on(Event::Connection(connection::Event::Heard { number, what }));
            // Whatever comes is an answer.
            done.retain(|done| done != "EndAskingAboutSilence");
            done
        }

        /// The connection is lost, without the app opening another.
        fn lose(&mut self) {
            let what = Heard::Closed;
            let number = 1;
            self.on(Event::Connection(connection::Event::Heard { number, what }));
            assert!(!self.app.is_welcome());
        }

        fn write(&mut self, text: &str) -> Vec<String> {
            self.on(did(Action::Write {
                session: "a".into(),
                writing: message(text),
            }))
        }

        fn quit(&mut self) -> (Reply, Vec<String>) {
            let how = How {
                ends_all: false,
                is_logout: false,
                loses_text: false,
            };
            let (reply, effects) = self.app.asked_to_quit(how, self.own, self.now);
            (reply, brief(&effects))
        }

        fn time(&mut self, alarm: Alarm) -> Vec<String> {
            let user = User {
                is_busy: false,
                has_session: true,
                typed_at: None,
            };
            let own = self.own;
            self.on(Event::Time { alarm, own, user })
        }
    }

    fn did(action: Action) -> Event {
        let on = HostId::Own;
        Event::Did { on, action }
    }

    fn drafts_shown(shown: Vec<(Key, Writing)>) -> Event {
        let on = HostId::Own;
        Event::DraftsShown { on, shown }
    }

    fn message(text: &str) -> Writing {
        Writing::Message {
            text: text.into(),
            mentions: Vec::new(),
        }
    }

    fn says(text: &str) -> Event {
        did(Action::Send {
            session: "a".into(),
            text: text.into(),
            mentions: Vec::new(),
            denies: Vec::new(),
        })
    }

    /// Without the waits, which the parts have tests of.
    fn brief(effects: &[Effect]) -> Vec<String> {
        let brief = |effect: &Effect| {
            Some(match effect {
                Effect::Wire(Order::Wait { .. } | Order::Note(_) | Order::LoadLayout)
                | Effect::ShowMachines(_) => {
                    return None;
                }
                Effect::Wire(Order::Send(message)) => match message {
                    FromScreen::Write {
                        writing: Writing::Message { text, .. },
                        ..
                    } => format!("write {text}"),
                    FromScreen::Act { sent, .. } => {
                        format!("act{}", if sent.is_some() { " sent" } else { "" })
                    }
                    FromScreen::GiveBack { .. } => "give back".into(),
                    other => format!("{other:?}"),
                },
                Effect::Wire(Order::Bring { .. }) => "bring".into(),
                Effect::Wire(Order::StopBringing(_)) => "stop bringing".into(),
                Effect::Wire(Order::LookSoon { look, .. }) => format!("look {look:?}"),
                Effect::Wire(order) => format!("{order:?}"),
                Effect::Later(event) => match &**event {
                    Event::OpensQuestion { id, .. } => format!("later {id}"),
                    Event::OpensTrouble(_) => "later trouble".into(),
                    other => format!("{other:?}"),
                },
                Effect::AskForHost { id, .. } => format!("ask {id}"),
                Effect::AskToLeave(about, _) => format!("ask {about:?}"),
                Effect::Pass { .. } => "pass".into(),
                Effect::ShowDrafts(_) => "ShowDrafts".into(),
                Effect::ShowGuard(_) => "ShowGuard".into(),
                Effect::TellWindow(_) => "TellWindow".into(),
                Effect::ShowState(_, state) => format!("ShowState({state:?})"),
                Effect::ShowNotDone(_, words) => format!("ShowNotDone({words:?})"),
                Effect::ShowPutAway(shown) => match shown {
                    Some(shown) => format!("undo {} {}", shown.notice.id, shown.has_keys),
                    None => "no undo".into(),
                },
                other => format!("{other:?}"),
            })
        };
        effects.iter().filter_map(brief).collect()
    }

    fn position(does: &[String], what: &str) -> usize {
        let found = does.iter().position(|done| done == what);
        found.unwrap_or_else(|| panic!("no {what} in {does:?}"))
    }

    /// Else it takes the session for one that the user does not see, and sends nothing of it.
    #[test]
    fn a_host_hears_that_it_is_in_front_whenever_it_lets_the_app_in() {
        let mut trial = Trial::new();
        trial.own.runs = true;
        let first = trial.come_in();
        trial.lose();
        for does in [first, trial.come_in()] {
            let front = position(&does, "Front { is_front: true }");
            assert!(front < position(&does, "TellWindow"), "{does:?}");
        }
    }

    #[test]
    fn the_settings_hear_of_other_machines_and_the_host_does_not() {
        let mut app = App::new("en", false);
        let now = Instant::now();
        let loaded = machine::Event::Loaded(Vec::new());
        let only = |effects: &[Effect]| match effects {
            [Effect::ShowMachines(shown)] => Some(shown.clone()),
            _ => None,
        };
        let shown = only(&app.on(Event::Machine(loaded), now)).unwrap();
        assert!(shown.can_add && shown.adding.is_none());
        let adds = || {
            did(Action::AddMachine {
                address: "mac".into(),
            })
        };
        let effects = app.on(adds(), now);
        let [
            Effect::Wire(Order::Machine(machine::Order::Connect { .. })),
            rest @ ..,
        ] = &effects[..]
        else {
            panic!("{effects:?}");
        };
        assert_eq!(only(rest).unwrap().adding.unwrap().address, "mac");
        let gives_up = || did(Action::StopAddingMachine);
        assert_eq!(app.on(gives_up(), now).len(), 2);
        // Nothing is another.
        assert_eq!(app.on(gives_up(), now).len(), 0);
    }

    #[test]
    fn the_keys_of_undo_are_for_what_was_put_away_until_the_user_goes_on() {
        let menus = |id: &str| {
            let notice = PutAwayNotice {
                id: id.into(),
                kind: PutAwayKind::Archived,
                count: 1,
                stopped: false,
                kept: 0,
                left: None,
            };
            let put_away = (!id.is_empty()).then_some(notice);
            ToScreen::Menus {
                menus: Box::new(Menus {
                    put_away,
                    ..Menus::default()
                }),
            }
        };
        let undoes = |does: Vec<String>| {
            let mut does = does;
            does.retain(|done| done.contains("undo"));
            does
        };
        let mut trial = Trial::connected();
        let composes = |on| {
            did(Action::Compose {
                session: "a".into(),
                place: ComposePlace::Message,
                on,
            })
        };
        let pressed = |is_undo, at| Event::Pressed(Pressed { is_undo, at });
        assert_eq!(undoes(trial.hear(1, menus("1"))), ["undo 1 true"]);
        assert_eq!(trial.on(pressed(true, KeysAt::Window)), [""; 0]);
        assert_eq!(undoes(trial.on(composes(true))), ["undo 1 false"]);
        trial.on(composes(false));
        assert_eq!(undoes(trial.hear(1, menus("1"))), [""; 0]);

        assert_eq!(undoes(trial.hear(1, menus("2"))), ["undo 2 true"]);
        assert_eq!(undoes(trial.write("x")), ["undo 2 false"]);
        assert_eq!(undoes(trial.hear(1, menus("3"))), ["undo 3 true"]);
        let other = pressed(false, KeysAt::Window);
        assert_eq!(trial.on(other), ["undo 3 false"]);
        assert_eq!(undoes(trial.hear(1, menus(""))), ["no undo"]);

        // Once is once: the next press is for the field again.
        trial.hear(1, menus("4"));
        let chosen = trial.app.chosen(&Command::UndoPutAway);
        let undo = Action::UndoPutAway { id: "4".into() };
        assert_eq!(chosen, [(HostId::Own, undo.clone())]);
        let does = undoes(trial.on(did(undo)));
        assert_eq!(does, ["undo 4 false"]);
        let what = Heard::Closed;
        let lost = Event::Connection(connection::Event::Heard { number: 1, what });
        assert_eq!(undoes(trial.on(lost)), ["no undo"]);
    }

    #[test]
    fn only_the_app_that_has_the_window_has_other_machines() {
        let adds = || {
            let destination = "mac".into();
            Event::Machine(machine::Event::Adds { destination })
        };
        let mut trial = Trial::connected();
        // Welcome, but another app was there first.
        let does = trial.hear(1, ToScreen::Taken { app: 7 });
        assert!(
            !does.iter().any(|done| done.contains("Machine")),
            "{does:?}"
        );
        assert_eq!(trial.on(adds()), [""; 0]);

        let mut trial = Trial::connected();
        assert_eq!(trial.on(adds()), [""; 0]);
        let menus = || ToScreen::Menus {
            menus: Box::default(),
        };
        let loads = |does: &[String]| does.iter().filter(|done| *done == "Machine(Load)").count();
        assert_eq!(loads(&trial.hear(1, menus())), 1);
        // Not before the list is there, as it would be replaced.
        assert_eq!(trial.on(adds()), [""; 0]);
        trial.on(Event::Machine(machine::Event::Loaded(Vec::new())));
        assert_eq!(trial.on(adds()).len(), 1);
        trial.lose();
        trial.come_in();
        assert_eq!(loads(&trial.hear(2, menus())), 0);
    }

    #[test]
    fn what_is_about_another_host_does_not_reach_this_one() {
        let mut trial = Trial::connected();
        trial.write("a");
        let on = || HostId::Machine("m".into());
        let action = Action::Stop {
            session: "a".into(),
        };
        let events = [
            Event::Did { on: on(), action },
            Event::Looks {
                at: on(),
                look: Look::Drafts,
            },
            Event::AnswersQuestion {
                on: on(),
                id: "q".into(),
                answer: Answer::Cancelled,
            },
        ];
        for event in events {
            assert_eq!(trial.on(event), [""; 0]);
        }
        assert_eq!(trial.app.waiting_drafts(&on()), []);
        assert_eq!(trial.app.guard_to_show(&on(), trial.now), None);
    }

    #[test]
    fn what_the_user_wrote_goes_before_what_they_do() {
        let mut trial = Trial::connected();
        assert_eq!(trial.write("hel"), ["ShowGuard", "look Drafts"]);
        assert_eq!(trial.write("hello"), ["ShowGuard"], "one look is enough");
        let does = trial.on(did(Action::Stop {
            session: "a".into(),
        }));
        assert_eq!(does, ["write hello", "act"]);
        trial.write("hello w");
        let does = trial.on(says("hello w"));
        assert!(position(&does, "write hello w") < position(&does, "act sent"));
    }

    #[test]
    fn a_look_comes_again_only_for_what_is_new() {
        let mut trial = Trial::connected();
        trial.write("a");
        trial.now += Duration::from_secs(1);
        let looks = |trial: &mut Trial| {
            trial.on(Event::Looks {
                at: HostId::Own,
                look: Look::Drafts,
            })
        };
        assert_eq!(looks(&mut trial), ["write a", "ShowDrafts"]);
        assert_eq!(trial.on(drafts_shown(Vec::new())), [""; 0]);
        let does = trial.write("ab");
        assert!(does.contains(&"look Drafts".into()), "{does:?}");
        trial.now += Duration::from_secs(1);
        assert_eq!(looks(&mut trial), ["write ab", "ShowDrafts"]);
    }

    #[test]
    fn what_was_sent_without_a_connection_is_given_back_with_the_next_one() {
        let mut trial = Trial::connected();
        trial.lose();
        trial.write("lost");
        let does = trial.on(says("lost"));
        assert!(!does.iter().any(|done| done.starts_with("act")), "{does:?}");
        let does = trial.come_in();
        let steps = ["give back", "WatchForOlder", "TellWindow"];
        assert!(steps.map(|step| position(&does, step)).is_sorted());
    }

    #[test]
    fn the_host_has_what_is_written_before_the_app_leaves_it() {
        for (is_shared, last) in [(false, "Bye"), (true, "Leave")] {
            let mut trial = Trial::connected();
            trial.own.is_shared = is_shared;
            trial.write("draft");
            let (reply, does) = trial.quit();
            assert!(matches!(reply, Reply::Later), "{reply:?}");
            assert!(position(&does, "write draft") < position(&does, last));
        }
    }

    #[test]
    fn a_picture_is_asked_for_once_there_is_a_connection_and_shown_when_it_comes() {
        let mut trial = Trial::connected();
        let sees = || Event::SeesImage {
            session: "a".into(),
            path: "p".into(),
        };
        let asks = format!(
            "{:?}",
            FromScreen::AskPicture {
                session: "a".into(),
                path: "p".into(),
            }
        );
        let shows = r#"ShowPicture { path: "p", data: [7] }"#;
        assert_eq!(trial.on(sees()), std::slice::from_ref(&asks));
        trial.lose();
        assert_eq!(trial.on(sees()), [""; 0]);
        position(&trial.come_in(), &asks);
        let picture = ToScreen::Picture {
            path: "p".into(),
            data: Some(Bytes(vec![7])),
        };
        assert_eq!(trial.hear(trial.number, picture), [shows]);
        assert_eq!(trial.on(sees()), [shows], "it is kept");
    }

    #[test]
    fn a_file_of_another_machine_is_not_looked_for_on_this_one() {
        for (is_far, shows) in [(false, true), (true, false)] {
            let mut trial = Trial::new();
            trial.app = App::new("en", is_far);
            trial.own.runs = true;
            trial.come_in();
            let file = ToScreen::ShowFile {
                path: "/a".into(),
                title: "a".into(),
                how: Showing::Text,
            };
            let does = trial.hear(trial.number, file);
            assert_eq!(does == ["pass"], shows, "{does:?}");
        }
    }

    #[test]
    fn a_file_that_went_away_meanwhile_is_told_of() {
        let does = Trial::connected().on(Event::CouldNotShowFile);
        let words = NotDone::Refused(Refusal::NoFile).words();
        assert_eq!(does, [format!("ShowNotDone({words:?})")]);
    }

    #[test]
    fn the_host_hears_of_an_image_before_what_is_sent_after_it() {
        let mut trial = Trial::connected();
        let (session, data) = ("a".to_owned(), "a".to_owned());
        let attach = Action::AttachImage { session, data };
        assert_eq!(trial.on(did(attach.clone())), ["act", "bring"]);
        assert_eq!(trial.on(did(attach)), ["act"]);
    }

    #[test]
    fn no_two_actions_have_the_same_number() {
        let mut trial = Trial::connected();
        let next = |trial: &mut Trial| {
            let does = trial.app.on(did(Action::ToggleChanges), trial.now);
            does.iter().find_map(|effect| match effect {
                Effect::Wire(Order::Send(FromScreen::Act { number, .. })) => Some(*number),
                _ => None,
            })
        };
        assert_eq!([next(&mut trial), next(&mut trial)], [Some(1), Some(2)]);
        trial.lose();
        trial.come_in();
        assert_eq!(next(&mut trial), Some(3));
    }

    #[test]
    fn why_something_is_not_done_shows_until_the_user_does_something_else() {
        let mut trial = Trial::connected();
        let refused = |why| ToScreen::Refused { number: 1, why };
        let shows = |does: &[String], what: &str| does.iter().any(|done| done.starts_with(what));
        assert_eq!(trial.hear(1, refused(Refusal::Gone)), [""; 0]);
        assert!(shows(
            &trial.hear(1, refused(Refusal::Busy)),
            "ShowNotDone(Some("
        ));
        assert!(!shows(&trial.write("hello"), "ShowNotDone"));
        let act = || did(Action::ToggleChanges);
        assert!(shows(&trial.on(act()), "ShowNotDone(None)"));
        assert!(!shows(&trial.on(act()), "ShowNotDone"));
        let (number, what) = (1, Heard::Unsent);
        let unsent = Event::Connection(connection::Event::Heard { number, what });
        assert!(shows(&trial.on(unsent), "ShowNotDone(Some("));
    }

    #[test]
    fn a_question_opens_once_and_not_while_the_app_quits() {
        let mut trial = Trial::connected();
        let question = || Question::Notice {
            title: "t".into(),
            message: "m".into(),
        };
        let asks = || ToScreen::Ask {
            id: "q".into(),
            question: question(),
        };
        let opens = || Event::OpensQuestion {
            on: HostId::Own,
            id: "q".into(),
            question: question(),
        };
        assert_eq!(trial.hear(1, asks()), ["later q"]);
        assert_eq!(trial.hear(1, asks()), [""; 0]);
        assert_eq!(trial.on(opens()), ["ask q"]);
        let answers = Event::AnswersQuestion {
            on: HostId::Own,
            id: "q".into(),
            answer: Answer::Cancelled,
        };
        assert!(trial.on(answers)[0].starts_with("Answered"));
        assert_eq!(trial.hear(1, asks()), ["later q"]);
        trial.quit();
        assert_eq!(trial.on(opens()), [r#"Unasked { id: "q" }"#]);
    }

    #[test]
    fn the_app_quits_once_its_host_is_gone() {
        let mut trial = Trial::connected();
        assert!(matches!(trial.quit().0, Reply::Later));
        assert_eq!(trial.app.quits(), Quits::Ends);
        trial.own.runs = false;
        let number = 1;
        let what = Heard::Closed;
        let mut effects = trial.app.on(
            Event::Connection(connection::Event::Heard { number, what }),
            trial.now,
        );
        let mut done = brief(&effects);
        for _ in 0..3 {
            let alarm = effects.iter().find_map(|effect| match effect {
                Effect::Wire(Order::Wait { alarm, .. }) => Some(*alarm),
                _ => None,
            });
            let Some(alarm) = alarm else { break };
            done.extend(trial.time(alarm));
            effects.clear();
        }
        assert!(done.contains(&"ReplyToMac".into()), "{done:?}");
        assert!(!done.contains(&"Launch".into()), "nobody starts another");
    }

    #[test]
    fn the_host_hears_that_the_window_shows_it_after_the_chat_took_it_in() {
        let mut trial = Trial::connected();
        let showed = |is_read, chat: Option<&str>| Event::Showed {
            on: HostId::Own,
            number: 7,
            is_read,
            chat: chat.map(Into::into),
        };
        assert_eq!(trial.on(showed(true, None)), ["Ack { number: 7 }"]);
        assert_eq!(trial.on(showed(false, None)), ["Lost"]);
        let chat = r#"{"session":{"id":"a"},"approvals":[{"id":"1"}],"inquiries":[],"comments":0,"quotes":[],"attachments":[]}"#;
        let goes = |trial: &mut Trial| {
            let item = trial.app.menu_item(&Command::GoToWaiting, false, trial.now);
            item.is_enabled
        };
        assert!(!goes(&mut trial));
        let does = trial.on(showed(true, Some(chat)));
        assert!(position(&does, "ShowGuard") < position(&does, "Ack { number: 7 }"));
        assert!(goes(&mut trial));
        assert_eq!(trial.on(showed(true, Some("?")))[0], "ShowGuard");
    }

    #[test]
    fn the_chat_is_told_of_approvals_only_when_that_changed() {
        let mut trial = Trial::connected();
        let state = trial
            .app
            .guard_to_show(&HostId::Own, trial.now)
            .expect("the first");
        trial.on(Event::GuardShown {
            on: HostId::Own,
            state,
        });
        assert_eq!(trial.app.guard_to_show(&HostId::Own, trial.now), None);
        trial.on(did(Action::Compose {
            session: "a".into(),
            place: ComposePlace::Message,
            on: true,
        }));
        assert_eq!(trial.on(Event::WindowOpened)[0], "ShowGuard");
    }

    #[test]
    fn a_field_shows_what_the_host_has_and_that_is_no_news_for_it() {
        let mut trial = Trial::connected();
        let draft = ToScreen::Draft {
            session: "a".into(),
            writing: message("theirs"),
            revision: "r".into(),
            heard: None,
            goes_on: false,
        };
        assert_eq!(trial.hear(1, draft), ["ShowDrafts"]);
        let waiting = trial.app.waiting_drafts(&HostId::Own);
        let key = ("a".to_owned(), Field::Message);
        assert_eq!(waiting, [(key.clone(), message("theirs"), false)]);
        trial.on(drafts_shown(vec![(key, message("theirs"))]));
        assert_eq!(trial.app.waiting_drafts(&HostId::Own), []);
        assert_eq!(
            trial.on(did(Action::Stop {
                session: "a".into()
            })),
            ["act"]
        );
    }

    /// Whatever the host refuses, the text is not lost.
    #[test]
    fn what_the_user_wrote_is_back_in_its_field_if_the_host_refuses_it() {
        let whys = [
            Refusal::Unknown,
            Refusal::Gone,
            Refusal::Elsewhere,
            Refusal::NotShown,
            Refusal::Busy,
        ];
        for why in whys {
            let mut trial = Trial::connected();
            trial.write("one");
            trial.on(says("one"));
            assert_eq!(trial.app.waiting_drafts(&HostId::Own), [], "it left");
            let does = trial.hear(1, ToScreen::Refused { number: 1, why });
            assert!(does.contains(&"ShowDrafts".to_owned()), "{why:?}: {does:?}");
            let key = ("a".to_owned(), Field::Message);
            let back = [(key.clone(), message("one"), true)];
            assert_eq!(trial.app.waiting_drafts(&HostId::Own), back);
            trial.on(drafts_shown(vec![(key, message("one"))]));
            assert_eq!(trial.app.waiting_drafts(&HostId::Own), []);
        }
    }

    /// The window shows nothing in a field while an input method composes there.
    #[test]
    fn a_refused_text_waits_until_what_is_composed_is_accepted() {
        let mut trial = Trial::connected();
        trial.write("one");
        trial.on(says("one"));
        trial.write("two");
        let refused = ToScreen::Refused {
            number: 1,
            why: Refusal::Busy,
        };
        trial.hear(1, refused);
        for _ in 0..3 {
            let does = trial.on(Event::Looks {
                at: HostId::Own,
                look: Look::Drafts,
            });
            assert!(does.contains(&"ShowDrafts".to_owned()), "{does:?}");
            let does = trial.on(drafts_shown(Vec::new()));
            assert_eq!(does, ["look Drafts"], "it is tried again");
        }
        trial.write("two\u{65e5}\u{672c}");
        let key = ("a".to_owned(), Field::Message);
        let all = message("one\n\ntwo\u{65e5}\u{672c}");
        let back = [(key.clone(), all.clone(), true)];
        assert_eq!(trial.app.waiting_drafts(&HostId::Own), back);
        trial.on(drafts_shown(vec![(key, all)]));
        assert_eq!(trial.app.waiting_drafts(&HostId::Own), []);
    }

    #[test]
    fn a_text_that_is_too_large_stays_in_its_field() {
        let mut trial = Trial::connected();
        // Each of these takes two bytes on its way.
        let text = "\n".repeat(FROM_SCREEN / 2);
        let does = trial.on(says(&text));
        assert!(!does.contains(&"act".to_owned()), "{does:?}");
        let shows = |what: &str| does.iter().any(|done| done.starts_with(what));
        assert!(shows("ShowNotDone(Some(") && shows("ShowDrafts"));
        let key = ("a".to_owned(), Field::Message);
        let back = [(key, message(&text), true)];
        let is_back = trial.app.waiting_drafts(&HostId::Own) == back;
        assert!(is_back, "it is too long to print");
    }

    fn other_host() -> Trouble {
        Trouble::Other {
            program: "/B.app/Contents/MacOS/redshift".into(),
            agents: connection::Agents::Working(1),
        }
    }

    fn answers(
        trial: &mut Trial,
        question: about_host::Question,
        answer: about_host::Answer,
    ) -> Vec<Effect> {
        let own = trial.own;
        let said = Event::SaidOfHost {
            question,
            answer,
            own,
        };
        trial.app.on(said, trial.now)
    }

    #[test]
    fn another_host_ends_only_after_the_user_agreed_twice() {
        use about_host::{Answer, Question};
        let mut trial = Trial::new();
        trial.own.runs = true;
        let number = trial.opened();
        trial.hear(number, ToScreen::Greet { key: "k".into() });
        let welcome = ToScreen::Welcome {
            speaks: Speaks {
                shape: "another".into(),
                ..Speaks::own()
            },
            version: "2".into(),
            working: 1,
            machine: None,
            host: None,
            now: None,
        };
        assert_eq!(trial.hear(number, welcome), ["Close", "later trouble"]);
        let asks = trial.app.on(Event::OpensTrouble(other_host()), trial.now);
        assert!(matches!(
            &asks[..],
            [Effect::AskAboutHost(Question::Trouble(_))]
        ));
        let again = answers(&mut trial, Question::Trouble(other_host()), Answer::Ends);
        assert!(matches!(
            &again[..],
            [Effect::AskAboutHost(Question::Ending(_))]
        ));
        let back = answers(&mut trial, Question::Ending(other_host()), Answer::Returns);
        assert_eq!(brief(&back), ["later trouble"]);
        let ends = answers(&mut trial, Question::Ending(other_host()), Answer::Agrees);
        assert_eq!(brief(&ends), ["End(Last)"]);
    }

    #[test]
    fn without_a_host_the_user_tries_again_or_quits() {
        use about_host::{Answer, Question};
        let mut trial = Trial::new();
        let again = answers(
            &mut trial,
            Question::Trouble(other_host()),
            Answer::TriesAgain,
        );
        assert!(brief(&again).contains(&"Open { number: 1 }".into()));
        let quits = answers(&mut trial, Question::Trouble(other_host()), Answer::Quits);
        assert_eq!(brief(&quits), ["Terminate"]);
        assert_eq!(trial.app.quits(), Quits::Leaves);
    }

    #[test]
    fn an_app_that_quits_does_not_ask_about_its_host() {
        let mut trial = Trial::connected();
        trial.quit();
        let does = trial.on(Event::OpensTrouble(Trouble::NoHost));
        assert_eq!(does, ["ReplyToMac"]);
    }

    #[test]
    fn the_menu_answers_an_approval_that_the_user_could_read() {
        let mut trial = Trial::connected();
        let chat = r#"{"session":{"id":"a"},"approvals":[{"id":"1"}],"inquiries":[],"comments":0,"quotes":[],"attachments":[]}"#;
        trial.on(Event::Showed {
            on: HostId::Own,
            number: 1,
            is_read: true,
            chat: Some(chat.into()),
        });
        trial.on(did(Action::SeeApproval {
            session: "a".into(),
            errand: None,
            approval: "1".into(),
            in_view: true,
        }));
        let can = |trial: &mut Trial| {
            let commands = [Command::Allow, Command::Deny];
            commands.map(|it| trial.app.menu_item(&it, false, trial.now).is_enabled)
        };
        assert_eq!(can(&mut trial), [false, false], "it just came up");
        assert_eq!(trial.app.chosen(&Command::Allow).len(), 0);
        trial.now += Duration::from_secs(1);
        assert_eq!(can(&mut trial), [true, true]);
        let done = trial.app.chosen(&Command::Deny);
        let decides = matches!(
            &done[..],
            [(
                HostId::Own,
                Action::Decide {
                    decision: Decision::Deny,
                    ..
                }
            )]
        );
        assert!(decides, "{done:?}");
        assert_eq!(trial.app.chosen(&Command::Allow).len(), 0, "only once");
    }

    /// A chat with an approval and a question that the user had the time to see.
    fn asked(more: &str) -> Trial {
        let mut trial = Trial::connected();
        let question = r#"{"id":"q","questions":[{"text":"?","choices":[{"label":"a"},{"label":"b"}],"multiple":false}]}"#;
        let chat = format!(
            r#"{{"session":{{"id":"a"}},"approvals":[{{"id":"1"}}],"inquiries":[{question}],{more}}}"#
        );
        trial.on(Event::Showed {
            on: HostId::Own,
            number: 1,
            is_read: true,
            chat: Some(chat),
        });
        trial.on(did(Action::SeeApproval {
            session: "a".into(),
            errand: None,
            approval: "1".into(),
            in_view: true,
        }));
        trial.now += Duration::from_secs(1);
        trial
    }

    const NOTHING_MORE: &str = r#""comments":0,"quotes":[],"attachments":[]"#;

    fn pick(trial: &mut Trial) {
        let session = "a".into();
        trial.on(did(Action::PickChoice { session, number: 2 }));
    }

    /// What the host is told to do when the user presses Return in the message field.
    fn done_by_return(trial: &mut Trial) -> Vec<Action> {
        let guard = trial.app.guard_to_show(&HostId::Own, trial.now);
        let (session, of) = ("a".into(), None);
        let event = did(Action::SubmitAnswers { session, of });
        let effects = trial.app.on(event, trial.now).into_iter();
        let done: Vec<_> = effects
            .filter_map(|effect| match effect {
                Effect::Wire(Order::Send(FromScreen::Act { action, .. })) => Some(*action),
                _ => None,
            })
            .collect();
        let says_so = guard.is_some_and(|guard| guard.return_answers);
        assert_eq!(says_so, !done.is_empty(), "as the chat says");
        done
    }

    #[test]
    fn return_answers_the_questions_and_never_an_approval() {
        let mut trial = asked(NOTHING_MORE);
        assert_eq!(done_by_return(&mut trial), [], "the question is open");
        pick(&mut trial);
        let done = done_by_return(&mut trial);
        let [
            Action::AnswerQuestions {
                inquiry,
                answers: Some(answers),
                ..
            },
        ] = &done[..]
        else {
            panic!("{done:?}");
        };
        assert_eq!((inquiry.as_str(), &answers[0].choices), ("q", &vec![1]));
    }

    #[test]
    fn return_answers_nothing_while_there_is_something_to_send() {
        for more in [
            r#""comments":1,"quotes":[],"attachments":[]"#,
            r#""comments":0,"quotes":[],"attachments":[{}]"#,
            r#""comments":0,"quotes":[],"attachments":[],"redo":{}"#,
        ] {
            let mut trial = asked(more);
            pick(&mut trial);
            assert_eq!(done_by_return(&mut trial), [], "{more}");
        }
        let mut trial = asked(NOTHING_MORE);
        pick(&mut trial);
        trial.write(" ");
        assert_eq!(done_by_return(&mut trial), [], "a text");
        trial.write("");
        let compose = |on| {
            did(Action::Compose {
                session: "a".into(),
                place: ComposePlace::Message,
                on,
            })
        };
        trial.on(compose(true));
        assert_eq!(done_by_return(&mut trial), [], "an input method");
        trial.on(compose(false));
        assert_eq!(done_by_return(&mut trial).len(), 1);
    }

    #[test]
    fn return_answers_no_question_that_just_came_up() {
        let mut trial = asked(NOTHING_MORE);
        pick(&mut trial);
        trial.now -= Duration::from_millis(500);
        assert_eq!(done_by_return(&mut trial), []);
    }

    #[test]
    fn whether_quitting_asks_depends_on_the_work_that_the_host_told_of_last() {
        let mut trial = Trial::connected();
        let tell = |trial: &mut Trial, agents| {
            let mut menus = Menus::default();
            menus.work.agents = agents;
            trial.hear(
                1,
                ToScreen::Menus {
                    menus: Box::new(menus),
                },
            )
        };
        assert_eq!(tell(&mut trial, 1)[0], "ShowShared(false)");
        assert!(matches!(trial.quit().0, Reply::Ask(_)));
        tell(&mut trial, 0);
        assert!(matches!(trial.quit().0, Reply::Later));
    }

    #[test]
    fn the_user_can_stop_waiting_for_the_work() {
        let mut trial = Trial::connected();
        let does = trial.on(did(Action::CancelDeparture));
        assert!(does.contains(&"Depart { wish: None }".into()), "{does:?}");
        assert!(does.contains(&"ForgetUpdate".into()), "{does:?}");
    }

    impl Trial {
        /// The window for it opens with this.
        fn report(&mut self) -> String {
            let asked = self.app.on(Event::Reports, self.now);
            assert!(
                matches!(asked[..], [Effect::Wire(Order::LookBack(time))] if time == report::LOOKS_BACK)
            );
            let noted = Event::Noted {
                system: Version::of("26.3"),
                past: Past {
                    lines: vec!["a line".into()],
                    ..Past::default()
                },
            };
            match &self.app.on(noted, self.now)[..] {
                [Effect::OpenReport(report)] => report.text.clone(),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn what_is_copied_of_a_report_is_what_the_user_sees() {
        let mut trial = Trial::connected();
        let whole = trial.report();
        assert!(
            whole.contains("\nHost: 1\n") && whole.contains("a line"),
            "{whole}"
        );
        let copied = |trial: &mut Trial, opens| {
            let copies = did(Action::CopyReport { opens });
            let mut done = trial.app.on(copies, trial.now).into_iter();
            let Some(Effect::Copy(text)) = done.next() else {
                panic!("nothing is copied")
            };
            (text, done.map(|one| format!("{one:?}")).collect::<Vec<_>>())
        };
        assert_eq!(copied(&mut trial, false), (whole, vec![]));
        let leaves_out = did(Action::IncludeLog { on: false });
        let done = trial.app.on(leaves_out, trial.now);
        let [Effect::ShowReport(shown)] = &done[..] else {
            panic!("{done:?}")
        };
        assert!(
            !shown.has_log && !shown.text.contains("a line"),
            "{shown:?}"
        );
        let opens = vec![
            format!("OpenPage({:?})", report::PAGE),
            "CloseReport".into(),
        ];
        assert_eq!(copied(&mut trial, true), (shown.text.clone(), opens));
        assert_eq!(trial.report(), shown.text, "the choice stays");
    }

    #[test]
    fn a_problem_can_be_reported_without_a_host_and_the_host_hears_nothing_of_it() {
        let mut trial = Trial::new();
        assert!(
            trial
                .report()
                .contains("\nHost: not connected\nAgents: unknown\n")
        );
        let mut trial = Trial::connected();
        trial.report();
        for action in [
            Action::IncludeLog { on: true },
            Action::CopyReport { opens: true },
            Action::CloseReport,
        ] {
            let done = trial.app.on(did(action), trial.now);
            assert!(
                !done.iter().any(|one| matches!(one, Effect::Wire(_))),
                "{done:?}"
            );
        }
        trial.lose();
        assert!(trial.report().contains("not connected"));
    }

    /// What is sent to the host about sessions and lists, and what is saved of these.
    fn about_lists(does: &[Effect]) -> Vec<String> {
        let brief = |effect: &Effect| {
            Some(match effect {
                Effect::Wire(Order::Send(message)) => match message {
                    FromScreen::Act { action, .. } => format!("{action:?}"),
                    FromScreen::GoOnTo { session } => format!("go on to {session:?}"),
                    FromScreen::Opened { .. } => "opened".into(),
                    _ => return None,
                },
                Effect::Wire(Order::SaveLayout(_)) => "save".into(),
                Effect::ShowPart(HostId::Own, _) => "lists".into(),
                Effect::ShowWaiting(count) => format!("{count} wait"),
                _ => return None,
            })
        };
        does.iter().filter_map(brief).collect()
    }

    #[test]
    fn what_is_picked_is_left_once_the_user_goes_on() {
        let mut trial = Trial::connected();
        let mut entries = crate::sidebar::tests::entries();
        entries.selected = Some("urgent".into());
        for entry in &mut entries.sessions {
            entry.item.can_archive = entry.item.id != "works";
            entry.item.can_delete = true;
        }
        trial.app.sidebar.came(entries);
        trial.app.sidebar.set_reached(&HostId::Own, true);
        let pick = |session: &str, extends| Action::PickSession {
            session: session.into(),
            extends,
        };
        let count = |trial: &Trial| trial.app.sidebar.picked().map(|it| it.count);
        let act = |trial: &mut Trial, action| about_lists(&trial.app.on(did(action), trial.now));
        assert_eq!(act(&mut trial, pick("works", false)), ["lists"]);
        assert_eq!(count(&trial), Some(2), "with the open one");
        assert!(trial.app.takes_escape(KeysAt::Window));
        assert!(!trial.app.takes_escape(KeysAt::Shell));
        let item = trial.app.menu_item(&Command::Archive, false, trial.now);
        assert_eq!(item.title, Some("Archive (1)".into()));
        assert!(item.is_enabled);

        let [(host, archive)] = &trial.app.chosen(&Command::Archive)[..] else {
            panic!("it is one action");
        };
        let on = host.clone();
        let action = archive.clone();
        let does = trial.app.on(Event::Did { on, action }, trial.now);
        let sent = r#"DoToSessions { sessions: ["urgent", "works"], what: Archive }"#;
        assert_eq!(about_lists(&does), [sent, "lists"]);
        assert_eq!(count(&trial), None);
        assert!(trial.app.chosen(&Command::Archive).is_empty(), "no session");

        act(&mut trial, pick("works", false));
        let what = OnSessions::Delete {};
        let deletes = act(&mut trial, Action::DoToPicked { what });
        let sent = r#"DoToSessions { sessions: ["urgent", "works"], what: Delete }"#;
        assert_eq!(deletes, [sent]);
        assert_eq!(count(&trial), Some(2), "the user is asked first");
        act(&mut trial, Action::LeavePicked);

        act(&mut trial, pick("works", true));
        assert!(count(&trial) > Some(1));
        act(&mut trial, Action::LeavePicked);
        assert_eq!(count(&trial), None);
        act(&mut trial, Action::PickBeside { forward: true });
        assert_eq!(count(&trial), Some(2));
        let session = "done".into();
        act(&mut trial, Action::SelectSession { session });
        assert_eq!(count(&trial), None);
        act(&mut trial, pick("works", false));
        let says = FromScreen::SidebarShown { is_shown: false };
        trial.app.on(Event::Window { to: To::All, says }, trial.now);
        assert_eq!(count(&trial), None, "the user does not see it any more");
        assert_eq!(trial.app.sidebar.around().picks, Picks::Unavailable);
    }

    #[test]
    fn a_pull_request_is_shown_with_its_session() {
        let mut trial = Trial::connected();
        let session = "a".to_owned();
        let does = trial.app.on(did(Action::ShowPull { session }), trial.now);
        let place = |is: fn(&Effect) -> bool| does.iter().position(is);
        let goes = place(|effect| {
            matches!(effect, Effect::Wire(Order::Send(FromScreen::Act { action, .. }))
                if matches!(**action, Action::SelectSession { .. }))
        });
        let shows = place(|effect| {
            let Effect::Pass { message, .. } = effect else {
                return false;
            };
            matches!(&**message, ToScreen::ShowPanel { panel } if *panel == SidePanel::Pull)
        });
        assert!(goes.is_some() && goes < shows, "{does:?}");
        trial.lose();
        let session = "b".to_owned();
        let does = trial.app.on(did(Action::ShowPull { session }), trial.now);
        let passes = |effect: &Effect| matches!(effect, Effect::Pass { .. });
        assert!(
            !does.iter().any(passes),
            "nothing is beside another session"
        );
    }

    #[test]
    fn the_lists_are_made_and_gone_through_here() {
        let mut trial = Trial::connected();
        let mut entries = crate::sidebar::tests::entries();
        entries.selected = None;
        let mut show = |entries: &_| {
            let json = serde_json::to_string(entries).unwrap();
            let body = serde_json::value::RawValue::from_string(json).unwrap();
            let part = Part::Sidebar;
            let snapshots = vec![Shown { part, body }];
            let message = Heard::Message(ToScreen::Show {
                number: 1,
                snapshots,
            });
            let (number, what) = (trial.number, message);
            let heard = Event::Connection(connection::Event::Heard { number, what });
            trial.app.on(heard, trial.now)
        };
        let does = show(&entries);
        assert_eq!(about_lists(&does), ["go on to Some(\"urgent\")", "3 wait"]);
        let made = does.iter().find_map(|effect| match effect {
            Effect::Pass { message, .. } => match &**message {
                ToScreen::Show { snapshots, .. } => Some(snapshots[0].body.get().to_owned()),
                _ => None,
            },
            _ => None,
        });
        let made: SidebarSnapshot = serde_json::from_str(&made.unwrap()).unwrap();
        assert_eq!((made.inbox.len(), made.projects.len()), (6, 3));
        entries.selected = Some("urgent".into());
        assert_eq!(about_lists(&show(&entries)), ["2 wait"]);

        let mut act = |action| about_lists(&trial.app.on(did(action), trial.now));
        let to = |session: &str| [format!("SelectSession {{ session: {session:?} }}")];
        assert_eq!(act(Action::NextWaiting), to("less"));
        assert_eq!(act(Action::SelectBeside { forward: false }), to("urgent"));
        let second = trial.app.chosen(&Command::SessionAt(2));
        let session = "less".into();
        assert_eq!(second, [(HostId::Own, Action::SelectSession { session })]);
        assert_eq!(trial.app.chosen(&Command::SessionAt(menus::NUMBERED)), []);
        let mut act = |action| about_lists(&trial.app.on(did(action), trial.now));
        let (project, on) = ("x".into(), true);
        let opens = act(Action::SetInactiveExpanded { project, on });
        assert_eq!(
            opens,
            ["save", "lists", "opened"],
            "the host does not do it"
        );
        let tab = SidebarTab::Projects;
        let arranged = act(Action::ArrangeSidebar { tab });
        let shows = "ShowPlace { place: Sessions }";
        assert_eq!(arranged, ["save", "lists", shows]);
    }
}
