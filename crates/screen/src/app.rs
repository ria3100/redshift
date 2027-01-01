// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The app as far as it draws nothing. All that happens comes in here, and what is to be done comes
//! out, in its order.

use std::time::Instant;

use redshift_protocol::contract::{
    Action, GuardState, IconsSnapshot, MachinesSnapshot, ReportSnapshot, SidebarPlace, Writing,
};
use redshift_protocol::layout::Layout;
use redshift_protocol::message::{
    Answer, FromScreen, Menus, Part, Question, Refusal, Shown, ToScreen,
};

use crate::about_host;
use crate::clock::Clock;
use crate::connection::{self, Connection, OwnHost, Quits, State, Trouble, User, Who};
use crate::dialog::Dialog;
use crate::drafts::Key;
use crate::hosts::HostId;
use crate::leaving::{self, About, Host, How, Leaving, Reply};
use crate::log::{Past, Version};
use crate::machine::{self, Machines, News, Says};
use crate::menus::{self, Answering, Command, Item, List, Row, Seen};
use crate::not_done::NotDone;
use crate::put_away::{self, Pressed};
use crate::quitting;
use crate::report::{self, Report};
use crate::screen::Screen;
use crate::sidebar::Sidebar;
use crate::wire::Order;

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
    /// Tells the host how the window is.
    TellWindow,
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
    sidebar: Sidebar,
    /// It was asked how that was arranged.
    knows_layout: bool,
    machines: Machines,
    /// What the settings show of them.
    shown_machines: Option<MachinesSnapshot>,
    shown_put_away: Option<put_away::Shown>,
    leaving: Leaving,
    answering: Answering,
    /// The last one. What the user chose for it stays for the next.
    report: Option<Report>,
    language: String,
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
            sidebar: Sidebar::default(),
            knows_layout: false,
            machines: Machines::new(language.clone()),
            shown_machines: None,
            shown_put_away: None,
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
            Event::Time {
                alarm: Alarm::Connection(alarm),
                own,
                user,
            } => self.connect(connection::Event::Time { alarm, own, user }, now, does),
            Event::Time {
                alarm: Alarm::Leaving(alarm),
                own,
                user,
            } => {
                let time = leaving::Event::Time {
                    alarm,
                    host: self.host(own),
                    is_busy: user.is_busy,
                };
                self.leave(time, now, does);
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
                let work = self.menus().work.clone();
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
            }
            Event::Pressed(key) => self.own.pressed(key),
            Event::WindowOpened => self.own.look_at_guard(now, does),
            Event::SeesImage { session, path } => self.own.sees_image(session, path, does),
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
            Event::OpensQuestion { on, id, question } => {
                let quits = self.quits();
                if let Some(screen) = self.screen(&on) {
                    does.push(match screen.refuse_question(&id, quits) {
                        Some(unasked) => Order::Send(unasked).into(),
                        None => Effect::AskForHost { on, id, question },
                    });
                }
            }
            Event::AnswersQuestion { on, id, answer } => {
                if let Some(screen) = self.screen(&on) {
                    does.push(Order::Send(screen.answer_question(id, answer)).into());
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
        effects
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
                    self.tell_machines(event, now, does);
                } else if let Some(action) = self.in_sidebar(on, action, does)
                    && let Some(screen) = self.screen(on)
                {
                    screen.act(action, now, does);
                }
            }
        }
    }

    /// Does what is about the lists of the sidebar. Returns what is left for the host to do.
    fn in_sidebar(
        &mut self,
        on: &HostId,
        action: Action,
        does: &mut Vec<Effect>,
    ) -> Option<Action> {
        if self.sidebar.arrange(on, &action) {
            does.push(Order::SaveLayout(self.sidebar.layout().clone()).into());
            self.show_sidebar(does);
            self.show_machines(does);
            // The schedules may be in its place.
            return matches!(action, Action::ArrangeSidebar { .. }).then_some(Action::ShowPlace {
                place: SidebarPlace::Sessions,
            });
        }
        let action = match action {
            Action::NextWaiting => Action::SelectSession {
                session: self.sidebar.next_waiting()?,
            },
            Action::SelectBeside { forward } => Action::SelectSession {
                session: self.sidebar.beside(forward)?,
            },
            action => action,
        };
        if let Action::SelectSession { session } = &action
            && *on == HostId::Own
            && self.is_welcome()
        {
            self.sidebar.goes_to(session);
        }
        Some(action)
    }

    /// Shows its lists anew, and tells the hosts which are open.
    fn show_sidebar(&mut self, does: &mut Vec<Effect>) {
        let shown = self.sidebar.shown();
        does.extend(shown.map(|shown| Effect::ShowPart(HostId::Own, shown)));
        self.tell_hosts(does);
    }

    /// Tells each host which of what it has shows.
    fn tell_hosts(&mut self, does: &mut Vec<Effect>) {
        let (own, machines) = (self.connection.is_welcome(), &self.machines);
        let news = self.sidebar.news(|host| match host {
            HostId::Own => own,
            HostId::Machine(id) => machines.is_welcome(id),
        });
        for (host, message) in news {
            does.extend(match host {
                HostId::Own => Some(Order::Send(message).into()),
                HostId::Machine(id) => self.send_to(&id, message),
            });
        }
    }

    /// Without a connection it is dropped.
    fn send_to(&self, machine: &str, message: FromScreen) -> Option<Effect> {
        let order = self.machines.send(machine, message)?;
        Some(Order::Machine(order).into())
    }

    /// What the host sent goes on with the lists made of it, so that all parts of an update still show
    /// together.
    fn arrange(&mut self, message: &mut ToScreen<Shown>, does: &mut Vec<Effect>) {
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
            if came.opens_project {
                does.push(Order::SaveLayout(self.sidebar.layout().clone()).into());
            }
            does.extend(came.goes_on.map(|goes_on| Order::Send(goes_on).into()));
            if let Some(made) = self.sidebar.shown() {
                *shown = made;
            }
            self.tell_hosts(does);
            does.push(Effect::ShowWaiting(self.sidebar.waiting()));
        }
    }

    fn show_put_away(&mut self, does: &mut Vec<Effect>) {
        let now = self.own.put_away();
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
            agents: &self.menus().agents,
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
        let (reply, done) = self.leaving.answered(answer, self.host(own));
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
                    let is_front = self.front() == HostId::Own;
                    does.push(Order::Send(FromScreen::Front { is_front }).into());
                    self.sidebar.greeted();
                    self.tell_hosts(does);
                    self.own.greeted(now, does);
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
                    self.arrange(&mut message, does);
                    leaves = self.own.hear(*message, does);
                    continue;
                }
            };
            does.push(done);
        }
        leaves
    }

    /// `None` if there is none of that host, as after it was removed.
    fn screen(&mut self, of: &HostId) -> Option<&mut Screen> {
        (*of == HostId::Own).then_some(&mut self.own)
    }

    fn screen_of(&self, host: &HostId) -> Option<&Screen> {
        (*host == HostId::Own).then_some(&self.own)
    }

    fn tell_machines(&mut self, event: machine::Event, now: Instant, does: &mut Vec<Effect>) {
        let orders = self.machines.on(event, now);
        does.extend(orders.into_iter().map(|order| Order::Machine(order).into()));
        let machines: Vec<_> = self.machines.with_lists().collect();
        let changed = self.sidebar.set_machines(&machines);
        if !changed.gone.is_empty() {
            does.push(Order::SaveLayout(self.sidebar.layout().clone()).into());
        }
        for host in changed.gone {
            let none = IconsSnapshot { icons: Vec::new() };
            if let Ok(body) = serde_json::value::to_raw_value(&none) {
                let part = Part::Icons;
                does.push(Effect::ShowPart(host, Shown { part, body }));
            }
        }
        let mut is_other = changed.is_any;
        for news in self.machines.news() {
            is_other |= self.hear_of(news, does);
        }
        if is_other {
            self.show_sidebar(does);
        }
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

    /// What came of another machine, whose sessions the window only lists. Returns whether the lists are
    /// others.
    fn hear_of(&mut self, news: News, does: &mut Vec<Effect>) -> bool {
        let News { machine, at, says } = news;
        let mut is_other = false;
        let answer = match says {
            Says::Welcome { now } => {
                self.sidebar.greeted_by(&machine, Clock::new(now, at));
                is_other = true;
                FromScreen::Front { is_front: false }
            }
            Says::Unreadable => FromScreen::Lost,
            Says::Message(message) => {
                let ToScreen::Show { number, snapshots } = *message else {
                    return false;
                };
                let mut is_read = true;
                for shown in snapshots {
                    match shown.part {
                        Part::Sidebar => match serde_json::from_str(shown.body.get()) {
                            Ok(entries) => {
                                self.sidebar.came_from(&machine, entries, at);
                                is_other = true;
                            }
                            Err(_) => is_read = false,
                        },
                        Part::Icons => {
                            let host = HostId::Machine(machine.clone());
                            does.push(Effect::ShowPart(host, shown));
                        }
                        _ => {}
                    }
                }
                if is_read {
                    FromScreen::Ack { number }
                } else {
                    FromScreen::Lost
                }
            }
        };
        does.extend(self.send_to(&machine, answer));
        is_other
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
                leaving::Effect::Terminate => Effect::Terminate,
                leaving::Effect::ReplyToMac => Effect::ReplyToMac,
                leaving::Effect::InstallUpdate => Effect::InstallUpdate,
                leaving::Effect::ForgetUpdate => Effect::ForgetUpdate,
                leaving::Effect::BringForward { app } => Effect::BringForward { app },
                leaving::Effect::TellWindow => Effect::TellWindow,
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

    /// The host whose session the window shows.
    pub fn front(&self) -> HostId {
        HostId::Own
    }

    /// What the menus depend on, as the host told of it last.
    pub fn menus(&self) -> &Menus {
        self.own.menus()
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

    /// What the item of `command` is to be like in a menu that opens now, while the user works in a
    /// shell or not.
    pub fn menu_item(&mut self, command: &Command, is_in_shell: bool, now: Instant) -> Item {
        if matches!(command, Command::Allow | Command::Deny) {
            self.answering.opened(self.own.guard(), now);
        }
        let seen = Seen {
            is_open: self.is_open(),
            menus: self.menus(),
            guard: self.own.guard(),
            answering: &self.answering,
            asked: self.own.asked(),
            is_in_shell,
            around: self.sidebar.around(),
        };
        menus::item(command, seen)
    }

    /// What is in the menu of `list` when it opens now.
    pub fn rows(&self, list: List) -> Vec<Row> {
        menus::rows(list, self.menus(), self.own.asked())
    }

    /// What the user did by choosing `command`. It is told as [`Event::Did`].
    pub fn chosen(&mut self, command: &Command) -> Vec<Action> {
        if let Command::SessionAt(number) = command {
            let session = self.sidebar.at(*number);
            let select = session.map(|session| Action::SelectSession { session });
            return select.into_iter().collect();
        }
        command.actions(self.own.menus(), &mut self.answering)
    }

    /// What the screen has of what the user writes, for a check without the window.
    pub fn debug_drafts(&self) -> String {
        self.own.drafts().debug()
    }

    /// How it stands with the other machines, for the same.
    pub fn debug_machines(&self) -> String {
        self.machines.debug()
    }

    /// What the chat was given of the approvals, for the same.
    pub fn debug_guard(&self) -> String {
        serde_json::to_string(&self.own.shown_guard()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use redshift_protocol::contract::{SidebarSnapshot, SidebarTab};
    use std::time::Duration;

    use redshift_protocol::contract::{ComposePlace, Decision, Field, PutAwayKind, PutAwayNotice};
    use redshift_protocol::envelope::FROM_SCREEN;
    use redshift_protocol::link::Heard;
    use redshift_protocol::machines::Machine;
    use redshift_protocol::message::{Bytes, Showing, Speaks};

    use super::*;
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
                Effect::Wire(Order::SendPicture { .. }) => "picture".into(),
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
        assert_eq!(chosen, [Action::UndoPutAway { id: "4".into() }]);
        let does = undoes(trial.on(did(chosen[0].clone())));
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
    fn a_large_image_is_made_smaller_on_its_way() {
        let mut trial = Trial::connected();
        let attach = |length| {
            let session = "a".into();
            let data = "a".repeat(length);
            did(Action::AttachImage { session, data })
        };
        assert_eq!(trial.on(attach(100)), ["act"]);
        assert_eq!(trial.on(attach(FROM_SCREEN)), ["picture"]);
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
            [Action::Decide {
                decision: Decision::Deny,
                ..
            }]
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
        assert_eq!(second, [Action::SelectSession { session }]);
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

    /// What another machine hears, and what shows of it.
    fn about_machine(does: &[Effect]) -> Vec<String> {
        let brief = |effect: &Effect| {
            Some(match effect {
                Effect::Wire(Order::Machine(machine::Order::Send { message, .. })) => match message
                {
                    FromScreen::Opened { .. } => "opened".into(),
                    message => format!("{message:?}"),
                },
                Effect::Wire(Order::SaveLayout(_)) => "save".into(),
                Effect::ShowPart(host, shown) => format!("{:?} {host:?}", shown.part),
                _ => return None,
            })
        };
        does.iter().filter_map(brief).collect()
    }

    #[test]
    fn another_machine_is_listed_and_its_sessions_are_not_opened_yet() {
        let shown = |part, json: String| {
            let body = serde_json::value::RawValue::from_string(json).unwrap();
            Shown { part, body }
        };
        let entries = crate::sidebar::tests::entries();
        let list = || shown(Part::Sidebar, serde_json::to_string(&entries).unwrap());
        let mut trial = Trial::connected();
        trial.hear(
            1,
            ToScreen::Show {
                number: 1,
                snapshots: vec![list()],
            },
        );
        let mut tell = |event| about_machine(&trial.app.on(event, trial.now));
        let mac = Machine {
            id: "m".into(),
            ..Machine::new("mac")
        };
        tell(Event::Machine(machine::Event::Loaded(vec![mac])));
        let number = 1;
        tell(Event::Machine(machine::Event::Tried {
            number,
            key_name: None,
            result: Ok(()),
        }));
        let hears = |message| {
            let what = Heard::Message(message);
            Event::Machine(machine::Event::Heard {
                number,
                what,
                at: 0,
            })
        };
        tell(hears(ToScreen::Greet { key: "k".into() }));
        let welcome = ToScreen::Welcome {
            speaks: Speaks::own(),
            version: "1".into(),
            working: 0,
            machine: None,
            host: None,
            now: None,
        };
        let (own, other) = ("Sidebar Own", "Icons Machine(\"m\")");
        let front = "Front { is_front: false }";
        assert_eq!(tell(hears(welcome)), [front, own, "opened"]);
        let icons = shown(Part::Icons, r#"{"icons":[]}"#.into());
        let show = ToScreen::Show {
            number: 7,
            snapshots: vec![icons, list()],
        };
        assert_eq!(tell(hears(show)), [other, "Ack { number: 7 }", own]);
        let unreadable = ToScreen::Show {
            number: 8,
            snapshots: vec![shown(Part::Sidebar, "{}".into())],
        };
        assert_eq!(tell(hears(unreadable)), ["Lost"]);

        let on = || HostId::Machine("m".into());
        let session = "late".into();
        let action = Action::SelectSession { session };
        assert_eq!(tell(Event::Did { on: on(), action }), [""; 0]);
        let (project, open) = ("x".into(), true);
        let action = Action::SetInactiveExpanded { project, on: open };
        let does = tell(Event::Did { on: on(), action });
        assert_eq!(does, ["save", own, "opened"], "only that host hears of it");
        let removes = machine::Event::Removes { id: "m".into() };
        assert_eq!(tell(Event::Machine(removes)), ["save", other, own]);
    }
}
