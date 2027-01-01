// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Of which host the window shows a session, how the user gets to one of another, and what the hosts of
//! other machines send.

use std::time::{Duration, Instant};

use redshift_protocol::contract::{Action, TabItem, TerminalSnapshot};
use redshift_protocol::message::{FromScreen, Part, Question, Shown, ToScreen};

use super::{App, Effect, Look};
use crate::clock::Clock;
use crate::connection::State;
use crate::hosts::HostId;
use crate::machine::{News, Says};
use crate::not_done::NotDone;
use crate::screen::Screen;
use crate::sidebar::{Came, Target};
use crate::wire::Order;

/// What showed before stays as long, for the session to come in its place.
const PATIENCE: Duration = Duration::from_millis(300);

/// The host of another machine.
pub(super) struct Other {
    machine: String,
    screen: Screen,
    /// As its views show it.
    state: Option<State>,
}

impl Other {
    pub(super) fn screen_if(&self, host: &HostId) -> Option<&Screen> {
        matches!(host, HostId::Machine(id) if *id == self.machine).then_some(&self.screen)
    }

    /// The app ends, and what the user wrote would be lost.
    pub(super) fn tell_all(&mut self, now: Instant, does: &mut Vec<Effect>) {
        self.screen.tell(true, now, does);
    }
}

/// The user goes to a session of a host whose chat is not in the window.
#[derive(Debug)]
struct Going {
    to: HostId,
    session: String,
    /// Where they are if that turns out to be impossible.
    from: HostId,
    /// That of the action.
    number: u32,
    /// Tells its wait from those of others.
    turn: u64,
}

/// Of whom the window shows a session.
pub(super) struct Front {
    host: HostId,
    going: Option<Going>,
    /// Nothing of the host is in the window yet.
    is_blank: bool,
    /// The user begins a session of a host that shows another or none, by the action of that number.
    begins: Option<(HostId, u32)>,
    turns: u64,
    /// What the menus go by while nothing shows.
    nobody: Screen,
}

/// To whom something about the window goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum To {
    /// All hosts that there is a connection with.
    All,
    /// Only that of the session in the window.
    Front,
    One(HostId),
}

/// What the user does to the app or this Mac, whatever is in front.
fn is_of_this_mac(action: &Action) -> bool {
    matches!(
        action,
        Action::OpenSettings { .. }
            | Action::ShowPlace { .. }
            | Action::AddProject
            | Action::EditSchedule { schedule: None }
    )
}

/// The user goes to what it begins.
pub(super) fn begins(action: &Action) -> bool {
    matches!(
        action,
        Action::NewSession { .. }
            | Action::BeginFromGithub {}
            | Action::UseProjectBot { .. }
            | Action::AgreeToBot { .. }
            | Action::AddProject
    )
}

/// It opens something that the window only shows of the host in front.
fn needs_front(action: &Action) -> bool {
    matches!(
        action,
        Action::EditCommands { .. }
            | Action::EditBot { .. }
            | Action::ShowMemory { .. }
            | Action::ShowSchedules { .. }
            | Action::EditSchedule { .. }
            | Action::ShowScheduleHistory { .. }
    )
}

/// Whether the host of another machine may have the window do this. `is_front` is whether the user looks
/// at a session of it.
fn may_ask(message: &ToScreen<Shown>, is_front: bool) -> bool {
    match message {
        ToScreen::Menus { .. }
        | ToScreen::Kept { .. }
        | ToScreen::Draft { .. }
        | ToScreen::Ask { .. }
        | ToScreen::Refused { .. }
        | ToScreen::Began { .. }
        | ToScreen::OpenUrl { .. }
        | ToScreen::Brought { .. }
        | ToScreen::Copy { .. } => true,
        ToScreen::ToggleSidebar
        | ToScreen::TogglePanel { .. }
        | ToScreen::ShowPanel { .. }
        | ToScreen::ClosePanel { .. }
        | ToScreen::ToggleTerminal
        | ToScreen::ShowTerminal { shell: None } => is_front,
        _ => false,
    }
}

/// Without the shells there, which can only be used on that machine.
fn without_shells(shown: &Shown) -> Option<Shown> {
    let mut terminal: TerminalSnapshot = serde_json::from_str(shown.body.get()).ok()?;
    terminal
        .tabs
        .retain(|tab| !matches!(tab, TabItem::Shell { .. }));
    terminal.shell_obstacle = NotDone::NoShells.words();
    Some(Shown {
        part: Part::Terminal,
        body: serde_json::value::to_raw_value(&terminal).ok()?,
    })
}

impl Front {
    pub(super) fn new() -> Self {
        Self {
            host: HostId::Own,
            going: None,
            is_blank: false,
            begins: None,
            turns: 0,
            nobody: Screen::new(HostId::Own, false),
        }
    }

    /// The host of the session that the user wants to see.
    fn aim(&self) -> &HostId {
        self.going.as_ref().map_or(&self.host, |going| &going.to)
    }
}

impl App {
    /// The host whose session the window shows.
    pub fn front(&self) -> HostId {
        self.front.host.clone()
    }

    pub(super) fn is_aim(&self, host: &HostId) -> bool {
        self.front.aim() == host
    }

    /// `None` if there is none of that host, as after it was removed.
    pub(super) fn screen(&mut self, of: &HostId) -> Option<&mut Screen> {
        match of {
            HostId::Own => Some(&mut self.own),
            HostId::Machine(id) => {
                let other = self.others.iter_mut().find(|other| other.machine == *id)?;
                Some(&mut other.screen)
            }
        }
    }

    /// That of each host.
    pub(super) fn screens(&mut self) -> impl Iterator<Item = &mut Screen> {
        let others = self.others.iter_mut().map(|other| &mut other.screen);
        std::iter::once(&mut self.own).chain(others)
    }

    pub(super) fn far_screens(&self) -> impl Iterator<Item = (HostId, &Screen)> {
        let others = self.others.iter();
        others.map(|other| (HostId::Machine(other.machine.clone()), &other.screen))
    }

    pub(super) fn screen_of(&self, host: &HostId) -> Option<&Screen> {
        match host {
            HostId::Own => Some(&self.own),
            HostId::Machine(id) => {
                let other = self.others.iter().find(|other| other.machine == *id)?;
                Some(&other.screen)
            }
        }
    }

    /// That of what is in the window.
    pub(super) fn in_window(&self) -> &Screen {
        let front = self
            .screen_of(&self.front.host)
            .filter(|_| !self.front.is_blank);
        front.unwrap_or(&self.front.nobody)
    }

    /// The host for an action about `on`. `None` if it does not come about.
    pub(super) fn host_for(&self, on: &HostId, action: &Action) -> Option<HostId> {
        if is_of_this_mac(action) {
            return Some(HostId::Own);
        }
        // It may be of any host, whichever is in front.
        if let Action::UndoPutAway { id } = action {
            let notice = self.notices.iter().find(|(_, it)| it == id);
            return notice.map(|(host, _)| host.clone());
        }
        (self.is_aim(on) || !needs_front(action)).then(|| on.clone())
    }

    pub(super) fn tell_of_window(&self, to: &To, message: &FromScreen, does: &mut Vec<Effect>) {
        let others = self.others.iter().map(|other| &other.screen);
        match to {
            To::All => {
                for screen in std::iter::once(&self.own).chain(others) {
                    screen.say(message.clone(), does);
                }
            }
            To::Front => {
                if let Some(screen) = self.screen_of(self.front.aim()) {
                    screen.say(message.clone(), does);
                }
            }
            To::One(host) => {
                if let Some(screen) = self.screen_of(host) {
                    screen.say(message.clone(), does);
                }
            }
        }
    }

    /// Whether going to a session of this host may take another chat than the one in the window.
    pub(super) fn changes_front(&self, to: &HostId) -> bool {
        self.front.going.is_some() || self.front.is_blank || self.front.host != *to
    }

    /// Goes to a session of a host whose chat is not in the window, or back from that.
    pub(super) fn go(
        &mut self,
        to: &HostId,
        session: String,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        self.left = None;
        let before = self.front.aim().clone();
        let Some(screen) = self.screen(to) else {
            return;
        };
        if !screen.is_welcome() {
            return screen.show_not_done(NotDone::NotConnected, does);
        }
        let shows_it = screen.session() == Some(&*session);
        let select = Action::SelectSession {
            session: session.clone(),
        };
        // Before the host hears that it is in front: else it would send the one that it had selected.
        screen.act(select, now, does);
        let number = screen.last_action();
        self.sidebar.set_front(to, Some(&session));
        self.sidebar.goes_to(&session);
        if before != *to {
            self.turn(&before, to, does);
        }
        let from = self.front.going.take().map(|going| going.from);
        let stays = self.front.host == *to && !self.front.is_blank;
        if stays || shows_it {
            self.arrive(to, now, does);
        } else {
            self.front.turns += 1;
            let turn = self.front.turns;
            self.front.going = Some(Going {
                to: to.clone(),
                session,
                from: from.unwrap_or(before),
                number,
                turn,
            });
            let wait = Order::LookSoon {
                at: to.clone(),
                look: Look::Switch(turn),
                after: PATIENCE,
            };
            does.push(wait.into());
        }
        self.show_sidebar(does);
        does.push(Effect::ShowWaiting(self.sidebar.waiting()));
    }

    /// Only the host in front takes what the user has in the window as seen, and sends what is in it.
    fn turn(&self, before: &HostId, to: &HostId, does: &mut Vec<Effect>) {
        let front = |is_front| FromScreen::Front { is_front };
        if let Some(screen) = self.screen_of(before) {
            screen.say(front(false), does);
        }
        does.push(Effect::TellPanels(to.clone()));
        if let Some(screen) = self.screen_of(to) {
            screen.say(front(true), does);
        }
    }

    /// The chat of `host` has what the user wants to see.
    fn arrive(&mut self, host: &HostId, now: Instant, does: &mut Vec<Effect>) {
        self.front.going = None;
        if self.front.host == *host && !self.front.is_blank {
            return;
        }
        (self.front.host, self.front.is_blank) = (host.clone(), false);
        does.push(Effect::ShowFront(host.clone()));
        if let Some(screen) = self.screen(host) {
            screen.comes_back(now, does);
        }
    }

    /// The views of `on` took in what came.
    pub(super) fn look_who_came(&mut self, on: &HostId, now: Instant, does: &mut Vec<Effect>) {
        let going = self.front.going.as_ref().filter(|going| going.to == *on);
        let is_there = going.is_some_and(|going| {
            let screen = self.screen_of(on);
            screen.and_then(Screen::session) == Some(&*going.session)
        });
        if is_there {
            self.arrive(on, now, does);
        }
    }

    /// The session did not come in time. What showed before is not of it, so nothing shows.
    pub(super) fn stop_showing(&mut self, turn: u64, does: &mut Vec<Effect>) {
        let going = self.front.going.as_ref().filter(|going| going.turn == turn);
        if let Some(to) = going.map(|going| going.to.clone()) {
            self.show_nothing(to, does);
        }
    }

    fn show_nothing(&mut self, of: HostId, does: &mut Vec<Effect>) {
        let session = self.front.going.as_ref().map(|going| &*going.session);
        let title = session.and_then(|session| self.sidebar.title(&of, session));
        does.push(Effect::ShowBlank {
            title: title.unwrap_or_default().to_owned(),
        });
        (self.front.host, self.front.is_blank) = (of, true);
    }

    /// The user did this. What they began before does not take them there any more.
    pub(super) fn awaits_begin(&mut self, on: &HostId, action: &Action) {
        if begins(action) {
            let number = self.screen_of(on).map(Screen::next_number);
            let number = number.filter(|_| self.changes_front(on));
            self.front.begins = number.map(|number| (on.clone(), number));
        } else if matches!(action, Action::SelectSession { .. }) {
            self.front.begins = None;
        }
    }

    /// `host` says what came of the action of that number. The user goes to the session that it began. If
    /// it was to show one and is not done, they are back where they were.
    pub(super) fn look_what_came_of(
        &mut self,
        host: &HostId,
        message: &ToScreen<Shown>,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        let is_awaited = |number: u32| {
            let begins = self.front.begins.as_ref();
            begins.is_some_and(|(on, it)| on == host && *it == number)
        };
        match message {
            ToScreen::Began { number, session } if is_awaited(*number) => {
                self.front.begins = None;
                self.go(host, session.clone(), now, does);
            }
            ToScreen::Refused { number, .. } => {
                if is_awaited(*number) {
                    self.front.begins = None;
                }
                let going = self.front.going.as_ref().filter(|going| going.to == *host);
                if going.is_some_and(|going| going.number == *number) {
                    self.go_back(now, does);
                }
            }
            _ => {}
        }
    }

    fn go_back(&mut self, now: Instant, does: &mut Vec<Effect>) {
        let Some(going) = self.front.going.take() else {
            return;
        };
        self.sidebar.set_front(&going.from, None);
        self.turn(&going.to, &going.from, does);
        self.arrive(&going.from, now, does);
        self.show_sidebar(does);
    }

    /// What is not done of a host that is not in the window is read in the chat that is.
    pub(super) fn say_in_front(&mut self, does: &mut [Effect]) {
        for effect in does {
            if let Effect::ShowNotDone(host, Some(_)) = effect
                && *host != self.front.host
            {
                // Its own chat may say so since before.
                let what = self.screen_of(host).and_then(Screen::not_done);
                host.clone_from(&self.front.host);
                if let Some(screen) = self.screen(host) {
                    screen.tells_not_done(what);
                }
            }
        }
    }

    /// Whether the host takes what the user does now.
    pub(super) fn reaches(&mut self, host: &HostId, is_reached: bool, does: &mut Vec<Effect>) {
        if !is_reached {
            // What comes of it is not told on another connection.
            self.front.begins.take_if(|(on, _)| on == host);
        }
        if self.sidebar.set_reached(host, is_reached) {
            does.push(Effect::ShowWaiting(self.sidebar.waiting()));
        }
    }

    pub(super) fn is_connected_again(&mut self, host: &HostId, does: &mut Vec<Effect>) {
        for screen in self.screens() {
            screen.is_connected_again(host, does);
        }
    }

    /// Does what follows from the lists that `host` sent.
    pub(super) fn go_on(
        &mut self,
        host: &HostId,
        came: Came,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        if came.opens_project {
            does.push(Order::SaveLayout(self.sidebar.layout().clone()).into());
        }
        if let Some(to) = came.leaves {
            self.go(&to.host, to.session, now, does);
            self.left = came.left.map(|session| Target {
                host: host.clone(),
                session,
            });
        }
        // After it heard that it is not in front any more: else it would send the next one's chat.
        if let (Some(goes_on), Some(screen)) = (came.goes_on, self.screen(host)) {
            screen.say(goes_on, does);
        }
        let back = self.left.as_ref().filter(|left| {
            left.host == *host && self.sidebar.selected_by(host) == Some(&*left.session)
        });
        if let Some(back) = back.cloned() {
            self.go(host, back.session, now, does);
        }
    }

    /// Takes the other machines that there are now.
    pub(super) fn have_others(&mut self, does: &mut Vec<Effect>) {
        for (machine, _) in self.machines.with_lists() {
            if !self.others.iter().any(|other| other.machine == machine.id) {
                let host = HostId::Machine(machine.id.clone());
                self.others.push(Other {
                    machine: machine.id.clone(),
                    screen: Screen::new(host, true),
                    state: None,
                });
            }
        }
        let mut reached = Vec::new();
        for other in &mut self.others {
            let number = self.machines.connection(&other.machine);
            other.screen.set_connection(number);
            reached.push((HostId::Machine(other.machine.clone()), number.is_some()));
        }
        for (host, is_reached) in reached {
            self.reaches(&host, is_reached, does);
        }
    }

    /// The machine is not in the list any more.
    pub(super) fn lose_other(&mut self, host: &HostId, now: Instant, does: &mut Vec<Effect>) {
        self.others
            .retain(|other| HostId::Machine(other.machine.clone()) != *host);
        self.left.take_if(|left| left.host == *host);
        if let Some(going) = &mut self.front.going {
            if going.from == *host {
                going.from = HostId::Own;
            }
            if going.to == *host {
                self.go_back(now, does);
            }
        }
        if self.front.host == *host {
            if let Some(to) = self.front.going.as_ref().map(|going| going.to.clone()) {
                self.show_nothing(to, does);
            } else {
                self.sidebar.set_front(&HostId::Own, None);
                self.turn(host, &HostId::Own, does);
                self.arrive(&HostId::Own, now, does);
            }
        }
        does.push(Effect::ForgetHost(host.clone()));
    }

    pub(super) fn show_states(&mut self, does: &mut Vec<Effect>) {
        for other in &mut self.others {
            let state = self.machines.state(&other.machine);
            if other.state != Some(state) {
                other.state = Some(state);
                let host = HostId::Machine(other.machine.clone());
                does.push(Effect::ShowState(host, state));
            }
        }
    }

    /// What came of another machine. Returns whether the lists are others.
    pub(super) fn hear_of(&mut self, news: News, now: Instant, does: &mut Vec<Effect>) -> bool {
        let News { machine, at, says } = news;
        let host = HostId::Machine(machine.clone());
        match says {
            Says::Welcome { now: theirs } => {
                self.sidebar.greeted_by(&machine, Clock::new(theirs, at));
                self.greet(&host, now, does);
                self.is_connected_again(&host, does);
                return true;
            }
            Says::Unreadable => {
                if let Some(screen) = self.screen(&host) {
                    screen.say(FromScreen::Lost, does);
                }
            }
            Says::Unsent => {
                if let Some(screen) = self.screen(&host) {
                    screen.show_not_done(NotDone::TooLarge, does);
                }
            }
            Says::Message(message) => match *message {
                ToScreen::Show { number, snapshots } => {
                    return self.show_of(&machine, (number, snapshots), (at, now), does);
                }
                message => {
                    let is_front = self.front.host == host && !self.front.is_blank;
                    if may_ask(&message, is_front) {
                        self.look_what_came_of(&host, &message, now, does);
                        if let Some(screen) = self.screen(&host) {
                            screen.hear(message, does);
                        }
                    }
                }
            },
        }
        false
    }

    /// The host let the app in, and knows nothing of what it was told before. It may have another session
    /// selected than the one that the user looks at.
    fn greet(&mut self, host: &HostId, now: Instant, does: &mut Vec<Effect>) {
        let is_front = self.is_aim(host);
        let going = self.front.going.as_ref().map(|going| going.session.clone());
        let Some(screen) = self.screen(host) else {
            return;
        };
        if is_front && let Some(session) = going.or_else(|| screen.session().map(str::to_owned)) {
            let number = screen.select_again(&session, does);
            self.sidebar.set_front(host, Some(&session));
            if let Some(going) = &mut self.front.going {
                going.number = number;
            }
        }
        if is_front {
            does.push(Effect::TellPanels(host.clone()));
        }
        if let Some(screen) = self.screen(host) {
            screen.say(FromScreen::Front { is_front }, does);
            does.push(Effect::TellWindow(host.clone()));
            screen.greeted(now, does);
        }
    }

    /// Takes the lists out of what came, as they show with those of the others. Returns whether there
    /// were any.
    fn show_of(
        &mut self,
        machine: &str,
        (number, snapshots): (u64, Vec<Shown>),
        (at, now): (i64, Instant),
        does: &mut Vec<Effect>,
    ) -> bool {
        let host = HostId::Machine(machine.to_owned());
        let (mut rest, mut lists) = (Vec::new(), Vec::new());
        let mut is_read = true;
        for shown in snapshots {
            match shown.part {
                Part::Sidebar => match serde_json::from_str(shown.body.get()) {
                    Ok(entries) => lists.push(entries),
                    Err(_) => is_read = false,
                },
                Part::Terminal => match without_shells(&shown) {
                    Some(shown) => rest.push(shown),
                    None => is_read = false,
                },
                Part::Icons | Part::Chat | Part::Changes | Part::Errands | Part::Pull => {
                    rest.push(shown);
                }
                Part::Settings | Part::Unknown => {}
            }
        }
        let has_lists = !lists.is_empty();
        for entries in lists {
            let came = self.sidebar.came_from(machine, entries, at);
            self.go_on(&host, came, now, does);
        }
        if has_lists {
            does.push(Effect::ShowWaiting(self.sidebar.waiting()));
        }
        if is_read && !rest.is_empty() {
            // Answered once the views have it.
            does.push(Effect::Pass {
                from: host,
                message: Box::new(ToScreen::Show {
                    number,
                    snapshots: rest,
                }),
            });
        } else if let Some(screen) = self.screen(&host) {
            let answer = if is_read {
                FromScreen::Ack { number }
            } else {
                FromScreen::Lost
            };
            screen.say(answer, does);
        }
        has_lists
    }
}

/// Files are chosen where the host is.
pub(super) fn can_answer(on: &HostId, question: &Question) -> bool {
    *on == HostId::Own || !matches!(question, Question::Files | Question::Folder { .. })
}

#[cfg(test)]
mod tests;
