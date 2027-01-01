// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! One screen, that of this Mac's host: its connection, and what the user writes and is asked there.

use std::time::Instant;

use redshift_core::log::Entry;
use redshift_protocol::contract::{Action, ApprovalKey, ComposePlace, Field, GuardState, Writing};
use redshift_protocol::envelope::FROM_SCREEN;
use redshift_protocol::message::{Answer, FromScreen, Menus, Revision, Shown, ToScreen};

use crate::about_host::Question;
use crate::app::{Alarm, Effect, Event, Look};
use crate::asking::Asking;
use crate::connection::{self, Connection, Quits};
use crate::drafts::{Came, Drafts, Key, PAUSE};
use crate::guard::{self, Guard};
use crate::leaving;
use crate::not_done::NotDone;
use crate::pictures::{self, Pictures};
use crate::put_away::{self, Pressed, PutAway};
use crate::questions::{Asked, Questions};
use crate::wire::Order;

/// Bytes of an action besides an image.
const ACTION_ROOM: usize = 4096;

#[expect(clippy::struct_excessive_bools, reason = "each is another fact")]
pub(crate) struct Screen {
    /// Files of the host are not files here.
    is_far: bool,
    connection: Connection,
    drafts: Drafts,
    guard: Guard,
    questions: Questions,
    /// What the chat shows of it.
    shown_guard: Option<GuardState>,
    asking: Asking,
    pictures: Pictures,
    /// As the host told of them last.
    menus: Menus,
    put_away: PutAway,
    has_window: bool,
    /// The user reads why something was not done.
    shows_not_done: bool,
    /// There is a wait for each already.
    awaits_drafts: bool,
    awaits_guard: bool,
}

impl From<pictures::Does> for Effect {
    fn from(does: pictures::Does) -> Self {
        match does {
            pictures::Does::Ask(message) => Order::Send(message).into(),
            pictures::Does::Show { path, data } => Self::ShowPicture { path, data },
        }
    }
}

/// Whether the connection would not take it.
fn is_too_large(action: &Action) -> bool {
    serde_json::to_vec(action).is_ok_and(|bytes| bytes.len() > FROM_SCREEN - ACTION_ROOM)
}

/// Or is about to.
fn changes_text(action: &Action) -> bool {
    matches!(
        action,
        Action::Write { .. } | Action::WriteOwnAnswer { .. } | Action::Compose { on: true, .. }
    )
}

impl Screen {
    pub(crate) fn new(language: impl Into<String>, is_far: bool) -> Self {
        Self {
            is_far,
            connection: Connection::new(language),
            drafts: Drafts::default(),
            guard: Guard::default(),
            questions: Questions::default(),
            shown_guard: None,
            asking: Asking::default(),
            pictures: Pictures::default(),
            menus: Menus::default(),
            put_away: PutAway::default(),
            has_window: false,
            shows_not_done: false,
            awaits_drafts: false,
            awaits_guard: false,
        }
    }

    pub(crate) fn connection(&self) -> &Connection {
        &self.connection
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

    /// By which its host is known.
    pub(crate) fn host(&self) -> Option<&str> {
        self.connection.host()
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
        shown.filter(|_| self.connection.is_welcome())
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

    /// What it does about the connection. Returns what that is for the app as a whole, which comes
    /// after all of it.
    pub(crate) fn connect(
        &mut self,
        event: connection::Event,
        quits: Quits,
        now: Instant,
        does: &mut Vec<Effect>,
    ) -> Option<leaving::Event> {
        let mut leaves = None;
        for effect in self.connection.on(event, quits, now) {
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
                connection::Effect::Show(state) => Effect::ShowState(state),
                connection::Effect::Ask(trouble) => {
                    Effect::Later(Box::new(Event::OpensTrouble(trouble)))
                }
                connection::Effect::AskAboutSilence { is_shared } => {
                    Effect::AskAboutHost(Question::Silence { is_shared })
                }
                connection::Effect::EndAskingAboutSilence => Effect::EndAskingAboutSilence,
                connection::Effect::Unsent => {
                    self.show_not_done(NotDone::TooLarge, does);
                    continue;
                }
                connection::Effect::LoseShells => Effect::LoseShells,
                connection::Effect::WatchShells => Effect::WatchShells,
                connection::Effect::Note(note) => Order::Note(note).into(),
                connection::Effect::Greeted => {
                    let again = self.drafts.again(now, || self.connection.next_action());
                    does.extend(again.into_iter().map(|message| Order::Send(message).into()));
                    self.look_at_drafts_soon(does);
                    does.extend(self.pictures.again().map(Effect::from));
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
                connection::Effect::Pass(message) => {
                    leaves = self.hear(*message, does);
                    continue;
                }
            };
            does.push(done);
        }
        leaves
    }

    fn hear(&mut self, message: ToScreen<Shown>, does: &mut Vec<Effect>) -> Option<leaving::Event> {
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
                does.push(Effect::ShowDrafts);
            }
            ToScreen::Ask { id, question } => {
                if self.asking.came(&id) {
                    // What the host sends still arrives while the dialog is open.
                    let opens = Event::OpensQuestion { id, question };
                    does.push(Effect::Later(Box::new(opens)));
                }
            }
            ToScreen::Menus { menus } => {
                does.push(Effect::ShowShared(menus.is_shared));
                self.put_away.came(menus.put_away.as_ref());
                self.menus = *menus;
                self.has_window = true;
            }
            ToScreen::Refused { number, why } => {
                let (what, reason) = ("an action by the host", Some(why.word()));
                does.push(Order::Note(Entry::Refused { what, why: reason }).into());
                self.show_not_done(NotDone::Refused(why), does);
                self.put_back(number, does);
            }
            ToScreen::ShowFile { .. } if self.is_far => {
                let (what, why) = ("a file of another machine", None);
                does.push(Order::Note(Entry::Refused { what, why }).into());
            }
            ToScreen::Lost => does.push(Effect::WatchShells),
            ToScreen::Picture { path, data } => {
                does.extend(self.pictures.came(path, data).into_iter().map(Effect::from));
            }
            ToScreen::Taken { app } => return Some(leaving::Event::Taken { app }),
            ToScreen::Stopped => return Some(leaving::Event::Stopped),
            ToScreen::Parted => return Some(leaving::Event::Parted),
            // Only a command gets a report. After the last the connection ends, and the host soon
            // after.
            ToScreen::Pong | ToScreen::Ping | ToScreen::Report { .. } | ToScreen::Ended => {}
            message => does.push(Effect::Pass(Box::new(message))),
        }
        None
    }

    pub(crate) fn sees_image(&mut self, session: String, path: String, does: &mut Vec<Effect>) {
        let can_ask = self.connection.is_welcome();
        does.extend(self.pictures.want(session, path, can_ask).map(Effect::from));
    }

    pub(crate) fn show_not_done(&mut self, what: NotDone, does: &mut Vec<Effect>) {
        if let Some(words) = what.words() {
            self.shows_not_done = true;
            does.push(Effect::ShowNotDone(Some(words)));
        }
    }

    /// Without a connection it is dropped.
    pub(crate) fn send(&mut self, message: FromScreen, now: Instant, does: &mut Vec<Effect>) {
        if matches!(message, FromScreen::Leave | FromScreen::Bye) {
            self.tell(true, now, does);
        }
        does.push(Order::Send(message).into());
    }

    /// Tells the host what the user wrote by now, or `all` of it.
    fn tell(&mut self, all: bool, now: Instant, does: &mut Vec<Effect>) {
        if self.connection.is_welcome() {
            does.extend(
                self.drafts
                    .news(now, all)
                    .into_iter()
                    .map(|message| Order::Send(message).into()),
            );
        }
    }

    pub(crate) fn act(&mut self, action: Action, now: Instant, does: &mut Vec<Effect>) {
        if changes_text(&action) || matches!(action, Action::UndoPutAway { .. }) {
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
                if std::mem::take(&mut self.shows_not_done) {
                    does.push(Effect::ShowNotDone(None));
                }
                // It may be about that.
                self.tell(true, now, does);
            }
        }
        match action {
            Action::AttachImage { session, data } if data.len() > FROM_SCREEN - ACTION_ROOM => {
                let number = self.connection.next_action();
                does.push(
                    Order::SendPicture {
                        number,
                        session,
                        data,
                    }
                    .into(),
                );
            }
            action => {
                let number = self.connection.next_action();
                let sent = self.send_writing(number, &action, now, does);
                if sent.is_some() && is_too_large(&action) {
                    self.show_not_done(NotDone::TooLarge, does);
                    self.put_back(number, does);
                    return;
                }
                // Without a connection it is given back with the next one.
                if sent.is_none() || self.connection.is_welcome() {
                    let act = FromScreen::Act {
                        number,
                        action: Box::new(action),
                        sent,
                    };
                    does.push(Order::Send(act).into());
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
            does.push(Effect::ShowDrafts);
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
            Some((session, Field::Comment)) => self.guard.add_comment(&session, now),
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
        let spot = |place| (session.to_owned(), place);
        match writing {
            Writing::Message { text, .. } => {
                self.guard.write(spot(ComposePlace::Message), text, now);
            }
            Writing::Comment { comment } => {
                let text = comment.as_ref().map_or("", |comment| &comment.text);
                self.guard.write(spot(ComposePlace::Comment), text, now);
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
                    look: Look::Drafts,
                    after: PAUSE,
                }
                .into(),
            );
        }
    }

    /// Has the chat show what is so now, and looks again when that changes.
    pub(crate) fn look_at_guard(&mut self, now: Instant, does: &mut Vec<Effect>) {
        does.push(Effect::ShowGuard);
        if let Some(next) = self.guard.next_change(now)
            && !std::mem::replace(&mut self.awaits_guard, true)
        {
            does.push(
                Order::LookSoon {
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
                does.push(Effect::ShowDrafts);
            }
            Look::Guard => {
                self.awaits_guard = false;
                self.look_at_guard(now, does);
            }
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
        does.push(
            Order::Send(if is_read {
                FromScreen::Ack { number }
            } else {
                FromScreen::Lost
            })
            .into(),
        );
    }

    /// Returns what the host hears if its question may not open.
    pub(crate) fn refuse_question(&mut self, id: &str, quits: Quits) -> Option<FromScreen> {
        self.asking.refuse(id, quits)
    }

    pub(crate) fn answer_question(&mut self, id: String, answer: Answer) -> FromScreen {
        self.asking.answered(id, answer)
    }
}
