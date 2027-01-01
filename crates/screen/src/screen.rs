// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user writes and is asked at one host.

use std::time::Instant;

use redshift_core::address::{is_of_this_computer, is_page};
use redshift_core::log::Entry;
use redshift_protocol::contract::{Action, ApprovalKey, ComposePlace, Field, GuardState, Writing};
use redshift_protocol::envelope::FROM_SCREEN;
use redshift_protocol::message::{Answer, FromScreen, Menus, Revision, Shown, ToScreen};

use crate::app::{Effect, Event, Look};
use crate::asking::Asking;
use crate::bringing::{self, Bringing};
use crate::drafts::{Came, Drafts, Key, PAUSE};
use crate::guard::{self, Guard};
use crate::hosts::HostId;
use crate::leaving;
use crate::machine;
use crate::not_done::NotDone;
use crate::pictures::{self, Pictures};
use crate::put_away::{self, Pressed, PutAway};
use crate::questions::{Asked, Questions};
use crate::wire::{Order, Way};

/// Bytes of an envelope besides the action.
const ACTION_ROOM: usize = 4096;

/// How often the user did what the host of another machine answers with something for this Mac.
#[derive(Debug, Default)]
struct Awaited {
    texts: u32,
    pages: u32,
}

impl Awaited {
    fn did(&mut self, action: &Action) {
        match action {
            Action::CopyFolder { .. } | Action::CopyAnswer { .. } => self.texts += 1,
            Action::OpenPull { .. }
            | Action::OpenCheck { .. }
            | Action::OpenPullComment { .. }
            | Action::OpenRemark { .. }
            | Action::OpenAddress { .. } => self.pages += 1,
            _ => {}
        }
    }

    /// Whether the user asked for it. That goes for one.
    fn takes(&mut self, message: &ToScreen<Shown>) -> bool {
        let of_kind = match message {
            ToScreen::Copy { .. } => &mut self.texts,
            ToScreen::OpenUrl { .. } => &mut self.pages,
            _ => return false,
        };
        let left = of_kind.checked_sub(1);
        *of_kind = left.unwrap_or_default();
        left.is_some()
    }
}

#[expect(clippy::struct_excessive_bools, reason = "each is another fact")]
pub(crate) struct Screen {
    host: HostId,
    /// `None` while there is no connection with the other machine.
    way: Option<Way>,
    /// Files of the host are not files here.
    is_far: bool,
    is_welcome: bool,
    /// The number of the last action.
    acted: u32,
    drafts: Drafts,
    guard: Guard,
    questions: Questions,
    /// What the chat shows of it.
    shown_guard: Option<GuardState>,
    asking: Asking,
    pictures: Pictures,
    bringing: Bringing,
    /// As the host told of them last.
    menus: Menus,
    put_away: PutAway,
    has_window: bool,
    /// What the chat says that was not done, and by which host.
    not_done: Option<(HostId, NotDone)>,
    awaited: Awaited,
    /// There is a wait for each already.
    awaits_drafts: bool,
    awaits_guard: bool,
}

/// Whether the connection would not take it.
fn is_too_large(action: &Action) -> bool {
    serde_json::to_vec(action).is_ok_and(|bytes| bytes.len() > FROM_SCREEN - ACTION_ROOM)
}

/// Or is about to.
pub(crate) fn changes_text(action: &Action) -> bool {
    matches!(
        action,
        Action::Write { .. } | Action::WriteOwnAnswer { .. } | Action::Compose { on: true, .. }
    )
}

impl Screen {
    pub(crate) fn new(host: HostId, is_far: bool) -> Self {
        Self {
            way: (host == HostId::Own).then_some(Way::Own),
            host,
            is_far,
            is_welcome: false,
            acted: 0,
            drafts: Drafts::default(),
            guard: Guard::default(),
            questions: Questions::default(),
            shown_guard: None,
            asking: Asking::default(),
            pictures: Pictures::default(),
            bringing: Bringing::default(),
            menus: Menus::default(),
            put_away: PutAway::default(),
            has_window: false,
            not_done: None,
            awaited: Awaited::default(),
            awaits_drafts: false,
            awaits_guard: false,
        }
    }

    pub(crate) fn guard(&self) -> &Guard {
        &self.guard
    }

    pub(crate) fn drafts(&self) -> &Drafts {
        &self.drafts
    }

    pub(crate) fn asked(&self) -> Asked<'_> {
        Asked {
            questions: &self.questions,
            drafts: &self.drafts,
        }
    }

    /// Whether the host ever gave this app the window: it only welcomes one that comes second.
    pub(crate) fn has_window(&self) -> bool {
        self.has_window
    }

    pub(crate) fn menus(&self) -> &Menus {
        &self.menus
    }

    pub(crate) fn pressed(&mut self, key: Pressed) {
        self.put_away.pressed(key);
    }

    /// Nothing can be undone without the host.
    pub(crate) fn put_away(&self) -> Option<put_away::Shown> {
        let shown = self.put_away.shown();
        shown.filter(|_| self.is_welcome)
    }

    pub(crate) fn guard_to_show(&self, now: Instant) -> Option<GuardState> {
        let (inquiries, at_question) = self.questions.state(&self.drafts);
        let state = GuardState {
            return_answers: !inquiries.is_empty()
                && inquiries.iter().all(|inquiry| inquiry.is_complete)
                && self.guard.leaves_return(now),
            inquiries,
            at_question,
            ..self.guard.state(now)
        };
        (self.shown_guard.as_ref() != Some(&state)).then_some(state)
    }

    pub(crate) fn shown_guard(&self) -> Option<&GuardState> {
        self.shown_guard.as_ref()
    }

    /// What the user does is numbered, for the host to say what it does not do.
    fn next_action(&mut self) -> u32 {
        self.acted = self.acted.wrapping_add(1);
        self.acted
    }

    /// The session that the chat of the host shows.
    pub(crate) fn session(&self) -> Option<&str> {
        self.guard.session()
    }

    /// That of what the user does next.
    pub(crate) fn next_number(&self) -> u32 {
        self.acted.wrapping_add(1)
    }

    /// Of the last thing that the user did.
    pub(crate) fn last_action(&self) -> u32 {
        self.acted
    }

    /// Whether the host takes what the user does.
    pub(crate) fn is_welcome(&self) -> bool {
        self.is_welcome
    }

    pub(crate) fn set_welcome(&mut self, is_welcome: bool) {
        self.is_welcome = is_welcome;
    }

    /// The connection on which the host of the other machine takes what the user does.
    pub(crate) fn set_connection(&mut self, number: Option<u64>) {
        let way = number.map(Way::Machine);
        if way != self.way {
            self.awaited = Awaited::default();
        }
        self.way = way;
        self.is_welcome = number.is_some();
    }

    /// Has the host hear this. Nothing goes to another host, nor on a later connection.
    pub(crate) fn say(&self, message: FromScreen, does: &mut Vec<Effect>) {
        let order = match self.way {
            Some(Way::Own) => Order::Send(message),
            Some(Way::Machine(number)) => Order::Machine(machine::Order::Send { number, message }),
            None => return,
        };
        does.push(order.into());
    }

    fn do_pictures(&self, all: impl IntoIterator<Item = pictures::Does>, does: &mut Vec<Effect>) {
        for one in all {
            match one {
                pictures::Does::Ask(message) => self.say(message, does),
                pictures::Does::Show { path, data } => {
                    does.push(Effect::ShowPicture { path, data });
                }
            }
        }
    }

    fn do_bringing(&self, all: impl IntoIterator<Item = bringing::Does>, does: &mut Vec<Effect>) {
        for one in all {
            match (one, self.way) {
                (bringing::Does::Tell(message), _) => self.say(message, does),
                (bringing::Does::Bring { id, data }, Some(way)) => {
                    does.push(Order::Bring { way, id, data }.into());
                }
                (bringing::Does::Stop, Some(way)) => does.push(Order::StopBringing(way).into()),
                (_, None) => {}
            }
        }
    }

    /// Has the host select the session that it may not have any more. Returns the number of that.
    pub(crate) fn select_again(&mut self, session: &str, does: &mut Vec<Effect>) -> u32 {
        let number = self.next_action();
        let session = session.to_owned();
        let select = FromScreen::Act {
            number,
            action: Box::new(Action::SelectSession { session }),
            sent: None,
        };
        self.say(select, does);
        number
    }

    /// The chat comes back into the window. What is in view was not for a while.
    pub(crate) fn comes_back(&mut self, now: Instant, does: &mut Vec<Effect>) {
        self.guard.comes_back(now);
        does.push(Effect::ShowDrafts(self.host.clone()));
        self.look_at_guard(now, does);
    }

    pub(crate) fn not_done(&self) -> Option<(HostId, NotDone)> {
        self.not_done.clone()
    }

    pub(crate) fn tells_not_done(&mut self, what: Option<(HostId, NotDone)>) {
        self.not_done = what;
    }

    /// There is a connection with `host` again, so the chat does not go on saying that there is none.
    pub(crate) fn is_connected_again(&mut self, host: &HostId, does: &mut Vec<Effect>) {
        let is_over = |it: &mut (HostId, NotDone)| it.0 == *host && it.1 == NotDone::NotConnected;
        if self.not_done.take_if(is_over).is_some() {
            does.push(Effect::ShowNotDone(self.host.clone(), None));
        }
    }

    /// The user changed a text somewhere.
    pub(crate) fn leave_keys(&mut self) {
        self.put_away.leave_keys();
    }

    /// The host let the app in, and hears again what it did not say to have.
    pub(crate) fn greeted(&mut self, now: Instant, does: &mut Vec<Effect>) {
        let acted = &mut self.acted;
        let again = self.drafts.again(now, || {
            *acted = acted.wrapping_add(1);
            *acted
        });
        for message in again {
            self.say(message, does);
        }
        let acted = &mut self.acted;
        let images = self.bringing.again(|| {
            *acted = acted.wrapping_add(1);
            *acted
        });
        self.do_bringing(images, does);
        self.look_at_drafts_soon(does);
        let again = self.pictures.again();
        self.do_pictures(again, does);
    }

    /// Returns what that is for the app as a whole.
    pub(crate) fn hear(
        &mut self,
        message: ToScreen<Shown>,
        does: &mut Vec<Effect>,
    ) -> Option<leaving::Event> {
        match message {
            ToScreen::Kept { revision: id } => self.drafts.kept(&id),
            ToScreen::Draft {
                session,
                writing,
                revision,
                heard,
                goes_on,
            } => {
                let came = Came {
                    writing,
                    revision,
                    goes_on,
                };
                self.drafts.came(&session, came, heard.as_deref());
                does.push(Effect::ShowDrafts(self.host.clone()));
            }
            ToScreen::Ask { id, question } => {
                if self.asking.came(&id) {
                    // What the host sends still arrives while the dialog is open.
                    let opens = Event::OpensQuestion {
                        on: self.host.clone(),
                        id,
                        question,
                    };
                    does.push(Effect::Later(Box::new(opens)));
                }
            }
            ToScreen::Menus { menus } => {
                if self.host == HostId::Own {
                    does.push(Effect::ShowShared(menus.is_shared));
                }
                self.put_away.came(menus.put_away.as_ref());
                self.menus = *menus;
                self.has_window = true;
            }
            ToScreen::Refused { number, why } => {
                let (what, reason) = ("an action by the host", Some(why.word()));
                does.push(Order::Note(Entry::Refused { what, why: reason }).into());
                // The user did not do what has no number.
                if number != 0 {
                    self.show_not_done(NotDone::Refused(why), does);
                    self.put_back(number, does);
                    let images = self.bringing.refused(number);
                    self.do_bringing(images, does);
                }
            }
            ToScreen::Brought { id } => {
                let images = self.bringing.ended(&id);
                self.do_bringing(images, does);
            }
            ToScreen::ShowFile { .. } if self.is_far => {
                let (what, why) = ("a file of another machine", None);
                does.push(Order::Note(Entry::Refused { what, why }).into());
            }
            message @ (ToScreen::Copy { .. } | ToScreen::OpenUrl { .. })
                if self.host != HostId::Own =>
            {
                self.answered(message, does);
            }
            ToScreen::Lost => does.push(Effect::WatchShells),
            ToScreen::Picture { path, data } => {
                let came = self.pictures.came(path, data);
                self.do_pictures(came, does);
            }
            ToScreen::Taken { app } => return Some(leaving::Event::Taken { app }),
            ToScreen::Stopped => return Some(leaving::Event::Stopped),
            ToScreen::Parted => return Some(leaving::Event::Parted),
            // Only a command gets a report. After the last the connection ends, and the host soon
            // after.
            ToScreen::Began { .. }
            | ToScreen::Pong
            | ToScreen::Ping
            | ToScreen::Report { .. }
            | ToScreen::Ended => {}
            message => does.push(Effect::Pass {
                from: self.host.clone(),
                message: Box::new(message),
            }),
        }
        None
    }

    /// The host of another machine has a text to copy or a page to open.
    fn answered(&mut self, message: ToScreen<Shown>, does: &mut Vec<Effect>) {
        let page = match &message {
            ToScreen::OpenUrl { url } => Some(&**url),
            _ => None,
        };
        let what = if !self.awaited.takes(&message) {
            "a text or a page that nobody asked for"
        } else if page.is_some_and(|url| !is_page(url)) {
            "an address that is not of a page"
        } else if page.is_some_and(is_of_this_computer) {
            return self.show_not_done(NotDone::OnlyThere, does);
        } else {
            return does.push(Effect::Pass {
                from: self.host.clone(),
                message: Box::new(message),
            });
        };
        does.push(Order::Note(Entry::Refused { what, why: None }).into());
    }

    pub(crate) fn sees_image(&mut self, session: String, path: String, does: &mut Vec<Effect>) {
        let can_ask = self.is_welcome;
        let wants = self.pictures.want(session, path, can_ask);
        self.do_pictures(wants, does);
    }

    pub(crate) fn show_not_done(&mut self, what: NotDone, does: &mut Vec<Effect>) {
        if let Some(words) = what.words() {
            self.not_done = Some((self.host.clone(), what));
            does.push(Effect::ShowNotDone(self.host.clone(), Some(words)));
        }
    }

    /// Without a connection it is dropped.
    pub(crate) fn send(&mut self, message: FromScreen, now: Instant, does: &mut Vec<Effect>) {
        if matches!(message, FromScreen::Leave | FromScreen::Bye) {
            self.tell(true, now, does);
        }
        self.say(message, does);
    }

    /// Tells the host what the user wrote by now, or `all` of it.
    pub(crate) fn tell(&mut self, all: bool, now: Instant, does: &mut Vec<Effect>) {
        if self.is_welcome {
            for message in self.drafts.news(now, all) {
                self.say(message, does);
            }
        }
    }

    pub(crate) fn act(&mut self, action: Action, now: Instant, does: &mut Vec<Effect>) {
        if matches!(action, Action::UndoPutAway { .. }) {
            self.put_away.leave_keys();
        }
        match action {
            Action::Write { session, writing } => {
                return self.write(&session, writing, now, does);
            }
            Action::SeeApproval {
                session,
                errand,
                approval,
                in_view,
            } => {
                let approval = ApprovalKey { errand, approval };
                self.guard.see(&session, approval, in_view, now);
                return self.look_at_guard(now, does);
            }
            Action::Compose { session, place, on } => {
                self.guard.compose((session, place), on, now);
                return self.look_at_guard(now, does);
            }
            Action::TakeChoice { .. }
            | Action::PickChoice { .. }
            | Action::WriteOwnAnswer { .. }
            | Action::FocusQuestion { .. }
            | Action::TurnToQuestion { .. }
            | Action::SubmitAnswers { .. } => return self.answer_agent(action, now, does),
            Action::Complete { .. } => {}
            _ => {
                if self.not_done.take().is_some() {
                    does.push(Effect::ShowNotDone(self.host.clone(), None));
                }
                // It may be about that.
                self.tell(true, now, does);
            }
        }
        match action {
            Action::AttachImage { .. } if self.way.is_none() => {
                self.show_not_done(NotDone::NotConnected, does);
            }
            Action::AttachImage { session, data } => {
                let number = self.next_action();
                let images = self.bringing.add(number, (session, data), self.is_welcome);
                self.do_bringing(images, does);
            }
            action => {
                if let Action::StopBringing { id, .. } = &action {
                    let images = self.bringing.ended(id);
                    self.do_bringing(images, does);
                }
                let number = self.next_action();
                let sent = self.send_writing(number, &action, now, does);
                let is_large = || sent.is_some() || self.way != Some(Way::Own);
                let obstacle = if self.way.is_none() {
                    Some(NotDone::NotConnected)
                } else if is_large() && is_too_large(&action) {
                    Some(NotDone::TooLarge)
                } else {
                    None
                };
                if let Some(obstacle) = obstacle {
                    if !matches!(action, Action::Complete { .. }) {
                        self.show_not_done(obstacle, does);
                    }
                    self.put_back(number, does);
                    return;
                }
                // Without a connection it is given back with the next one.
                if sent.is_none() || self.is_welcome {
                    self.awaited.did(&action);
                    let act = FromScreen::Act {
                        number,
                        action: Box::new(action),
                        sent,
                    };
                    self.say(act, does);
                }
            }
        }
    }

    fn write(&mut self, session: &str, writing: Writing, now: Instant, does: &mut Vec<Effect>) {
        self.guard_writing(session, &writing, now);
        self.drafts.write(session, writing);
        self.look_at_guard(now, does);
        self.look_at_drafts_soon(does);
    }

    /// What the user does about an agent's questions.
    fn answer_agent(&mut self, action: Action, now: Instant, does: &mut Vec<Effect>) {
        let (questions, drafts) = (&mut self.questions, &self.drafts);
        let (session, writing) = match action {
            Action::TakeChoice {
                session,
                at,
                choice,
            } => {
                let writing = questions.take(&session, at, choice, drafts);
                (session, writing)
            }
            Action::PickChoice { session, number } => {
                let writing = questions.pick(&session, number, drafts);
                (session, writing)
            }
            Action::WriteOwnAnswer { session, at, own } => {
                let writing = questions.write(&session, at, own, drafts);
                (session, writing)
            }
            Action::FocusQuestion { session, at, on } => {
                questions.focus(&session, at, on);
                return self.look_at_guard(now, does);
            }
            Action::TurnToQuestion { session, forward } => {
                questions.turn(&session, forward, drafts);
                return self.look_at_guard(now, does);
            }
            Action::SubmitAnswers { session, of } => {
                if of.is_some() || self.guard.leaves_return(now) {
                    for answers in questions.submit(&session, of.as_ref(), drafts) {
                        self.act(answers, now, does);
                    }
                }
                return;
            }
            _ => return,
        };
        if let Some(writing) = writing {
            self.write(&session, writing, now, does);
        }
    }

    /// What the action sent goes back into its field.
    fn put_back(&mut self, number: u32, does: &mut Vec<Effect>) {
        if self.drafts.refused(number) {
            does.push(Effect::ShowDrafts(self.host.clone()));
            self.look_at_drafts_soon(does);
        }
    }

    /// The action may send what the user wrote.
    fn send_writing(
        &mut self,
        number: u32,
        action: &Action,
        now: Instant,
        does: &mut Vec<Effect>,
    ) -> Option<Revision> {
        let sent = self.drafts.send(number, action, now);
        match action.sends() {
            Some((session, Field::Comment { place })) => {
                self.guard.add_comment(session, place, now);
            }
            Some((session, Field::Message)) => {
                self.guard.write((session, ComposePlace::Message), "", now);
                self.look_at_guard(now, does);
            }
            _ => {}
        }
        sent
    }

    /// A field is this now.
    fn guard_writing(&mut self, session: &str, writing: &Writing, now: Instant) {
        match writing {
            Writing::Message { text, .. } => {
                let spot = (session.to_owned(), ComposePlace::Message);
                self.guard.write(spot, text, now);
            }
            Writing::Comment { place, comment } => {
                let text = comment.as_ref().map_or("", |comment| &comment.text);
                let session = session.to_owned();
                self.guard.comment(session, place.clone(), text, now);
            }
            Writing::Answers { answers, .. } => {
                let is_written = answers.iter().any(|answer| !answer.own.is_empty());
                self.guard.answer(session, is_written, now);
            }
            Writing::Again { .. } | Writing::Reply { .. } => {}
        }
    }

    fn look_at_drafts_soon(&mut self, does: &mut Vec<Effect>) {
        if self.drafts.has_more() && !std::mem::replace(&mut self.awaits_drafts, true) {
            does.push(
                Order::LookSoon {
                    at: self.host.clone(),
                    look: Look::Drafts,
                    after: PAUSE,
                }
                .into(),
            );
        }
    }

    /// Has the chat show what is so now, and looks again when that changes.
    pub(crate) fn look_at_guard(&mut self, now: Instant, does: &mut Vec<Effect>) {
        does.push(Effect::ShowGuard(self.host.clone()));
        if let Some(next) = self.guard.next_change(now)
            && !std::mem::replace(&mut self.awaits_guard, true)
        {
            does.push(
                Order::LookSoon {
                    at: self.host.clone(),
                    look: Look::Guard,
                    after: next.duration_since(now),
                }
                .into(),
            );
        }
    }

    pub(crate) fn look(&mut self, look: Look, now: Instant, does: &mut Vec<Effect>) {
        match look {
            Look::Drafts => {
                self.awaits_drafts = false;
                self.tell(false, now, does);
                does.push(Effect::ShowDrafts(self.host.clone()));
            }
            Look::Guard => {
                self.awaits_guard = false;
                self.look_at_guard(now, does);
            }
            Look::Switch(_) => {}
        }
    }

    pub(crate) fn drafts_shown(
        &mut self,
        shown: &[(Key, Writing)],
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        for (key, writing) in shown {
            if let Writing::Message { text, .. } = writing {
                self.guard.came(&key.0, text, now);
            } else {
                self.guard_writing(&key.0, writing, now);
            }
            self.drafts.shown(key);
        }
        if !shown.is_empty() {
            self.look_at_guard(now, does);
        }
        self.look_at_drafts_soon(does);
    }

    pub(crate) fn guard_shown(&mut self, state: GuardState) {
        self.shown_guard = Some(state);
    }

    /// The window shows what came last, in which `chat` is that of the chat if it changed.
    pub(crate) fn showed(
        &mut self,
        (number, is_read): (u64, bool),
        chat: Option<&str>,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        if let Some(chat) = chat {
            if let Ok(chat) = serde_json::from_str::<guard::Chat>(chat) {
                let inquiries = chat.inquiries().to_vec();
                self.questions.show(chat.session(), inquiries);
                self.guard.show(chat, now);
            } else {
                let what = "read what waits for the user";
                does.push(Order::Note(Entry::CouldNot { what, fault: None }).into());
            }
            self.look_at_guard(now, does);
        }
        let answer = if is_read {
            FromScreen::Ack { number }
        } else {
            FromScreen::Lost
        };
        self.say(answer, does);
    }

    /// Returns what the host hears if its question may not open.
    pub(crate) fn refuse_question(&mut self, id: &str, may_open: bool) -> Option<FromScreen> {
        self.asking.refuse(id, may_open)
    }

    pub(crate) fn answer_question(&mut self, id: String, answer: Answer) -> FromScreen {
        self.asking.answered(id, answer)
    }
}
