// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How the app leaves: in which order the user, macOS, Sparkle and the host hear of it, and how long
//! each is waited for. It quits nothing and reads no clock: it is told what happened and says what is
//! to be done.

use std::time::Duration;

use redshift_core::log::Entry;
use redshift_protocol::contract::Departure;
use redshift_protocol::message::{FromScreen, Wish, Work};

use crate::alarms::{self, Alarms};
use crate::connection::{OwnHost, Quits};
use crate::dialog::Dialog;
use crate::quitting::{self, Answer, Done, Greeting, Quitting, Use};

/// For the host to end its work. It may have to put files back that it was changing.
const END_PATIENCE: Duration = Duration::from_secs(60);
/// For it to be gone once it was killed. The app has nothing left to do for it then.
const KILL_PATIENCE: Duration = Duration::from_secs(15);
/// Between two looks whether the host is gone.
const END_POLL: Duration = Duration::from_millis(10);
/// For a shared host to take what the user is writing, before they are asked whether to wait.
const PART_PATIENCE: Duration = Duration::from_secs(10);
/// Until an update that the user agreed to quits the app. It may not come to that.
const UPDATE_PATIENCE: Duration = Duration::from_secs(60);
/// Between two looks whether the user still is in a dialog.
const USE_POLL: Duration = Duration::from_secs(1);

/// The host as it is now.
#[derive(Debug, Clone, Copy, Default)]
pub struct Host {
    pub own: OwnHost,
    /// There is a connection, and it takes what the user does.
    pub is_welcome: bool,
}

/// How the app was asked to quit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct How {
    /// The user wants all work to end with the app, also if the host is shared.
    pub ends_all: bool,
    /// macOS asks, to end the login.
    pub is_logout: bool,
    /// What the user typed in a sheet or a dialog would be lost.
    pub loses_text: bool,
}

/// What the user said to losing what they typed in a sheet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Text {
    #[default]
    Unasked,
    /// They are asked about the work first.
    Next,
    /// They are asked, after they agreed to cut off the work if it `follows` that.
    Asked {
        how: How,
        follows: bool,
    },
    Goes,
}

/// What macOS hears when it asks the app to quit.
#[derive(Debug, PartialEq)]
pub enum Reply {
    Now,
    /// [`Effect::ReplyToMac`] follows.
    Later,
    No,
    /// Not before the user said something to this ([`Leaving::answered`]).
    Ask(Dialog),
}

/// What a wait is for. Of each there is only one: a new one takes the place of the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Timer {
    /// The host is to end.
    End,
    /// Its process is to be gone.
    Gone,
    /// It was killed, and is to be gone too.
    Killed,
    /// It is to have all that the user wrote.
    Part,
    /// The app is to quit for the update.
    Update,
    /// The user is to be out of a dialog.
    Use,
}

pub type Alarm = alarms::Alarm<Timer>;

/// What the user is asked besides whether to quit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    /// Whether to wait for a host that does not say that it has what they wrote.
    Parting,
    /// Whether not to wait for the work although changes are lost.
    Loss,
}

#[derive(Debug)]
pub enum Event {
    /// The host let the app in, and may be a new one.
    Welcomed,
    /// It has all that the user wrote, and goes on.
    Parted,
    /// The user stopped it from elsewhere. Without the app nobody starts another.
    Stopped,
    /// The app is quitting, and only waits for the host's process.
    OnlyWaits,
    /// The app has no part in what the host does, and quits.
    Leaves,
    /// Another screen of this Mac is open already, that of the process `app`.
    Taken {
        app: i32,
    },
    /// The work is done.
    WorkIsDone {
        is_busy: bool,
    },
    /// The app is to do that once the work is done.
    Departs(Wish),
    /// Or not.
    Stays,
    /// The user does not want to wait any longer.
    WantsNow {
        own: OwnHost,
        work: Work,
    },
    /// And agreed to what that cuts off.
    DepartsNow,
    /// The next time that the app is to quit, it is for the update.
    AgreesToUpdate,
    Answered(About, Answer),
    /// `is_busy` is whether the user is in a dialog or a menu.
    Time {
        alarm: Alarm,
        host: Host,
        is_busy: bool,
    },
}

#[derive(Debug)]
pub enum Effect {
    /// Without a connection it is dropped.
    Send(FromScreen),
    /// Ends the process of the host.
    Kill,
    /// Answered with [`Event::Time`].
    Wait {
        alarm: Alarm,
        after: Duration,
    },
    /// Answered with [`Event::Answered`].
    Ask(About, Dialog),
    /// Starts a host again, as the user does not quit after all.
    StartHost,
    /// Has macOS ask the app to quit, after what runs now.
    Terminate,
    /// It waits to hear that the app quits.
    ReplyToMac,
    /// Sparkle installs what waits.
    InstallUpdate,
    /// Sparkle installs it when the app quits the next time.
    ForgetUpdate,
    BringForward {
        app: i32,
    },
    /// Tells the host how the window is.
    TellWindow,
    /// For the log.
    Note(Entry),
}

pub struct Leaving {
    quitting: Quitting,
    /// The host counts as one of another Mac, and goes on without the app.
    is_far: bool,
    /// macOS waits to hear whether the app quits.
    is_awaited: bool,
    /// The dialog about [`About::Parting`] is open.
    asks_about_parting: bool,
    text: Text,
    alarms: Alarms<Timer>,
}

/// What would be cut off if the app quit now.
pub fn cut_off(own: OwnHost, work: &Work) -> Work {
    if own.runs {
        work.clone()
    } else {
        Work::default()
    }
}

/// Whether the host stays when the app quits.
fn goes_on(own: OwnHost) -> bool {
    own.is_shared && !own.is_updated
}

impl Leaving {
    pub fn new(is_far: bool) -> Self {
        Self {
            quitting: Quitting::default(),
            is_far,
            is_awaited: false,
            asks_about_parting: false,
            text: Text::default(),
            alarms: Alarms::new(),
        }
    }

    fn wait(&mut self, timer: Timer, after: Duration, does: &mut Vec<Effect>) {
        let alarm = self.alarms.begin(timer);
        does.push(Effect::Wait { alarm, after });
    }

    pub fn quits(&self) -> Quits {
        Quits::from(&self.quitting)
    }

    /// `work` is what the host told of last. The effects come before the dialog.
    pub fn asked_to_quit(&mut self, how: How, host: Host, work: &Work) -> (Reply, Vec<Effect>) {
        let mut effects = Vec::new();
        let mut work = cut_off(host.own, work);
        // A disk that is full is not to hold up macOS.
        if how.is_logout && !work.goes_on() {
            work.is_unsaved = false;
        }
        let parts = !how.ends_all && goes_on(host.own);
        let waits = self.quitting.is_ending() || self.quitting.is_parting();
        if how.loses_text && self.text != Text::Goes && !waits {
            if self.is_far || !self.quitting.asks(parts, &work) {
                effects.push(Effect::Send(FromScreen::Hold));
                return (self.ask_about_text(how, false, host), effects);
            }
            self.text = Text::Next;
        }
        if self.is_far && !self.quitting.has_begun() {
            self.quitting.leave();
            effects.push(Effect::Send(FromScreen::Bye));
        }
        let reply = match self.quitting.asked(parts, &work) {
            quitting::Reply::Ask => {
                effects.push(Effect::Send(FromScreen::Hold));
                Reply::Ask(Dialog::before_quitting(&work, how.is_logout))
            }
            reply => self.reply(reply, host, &mut effects),
        };
        (reply, effects)
    }

    fn ask_about_text(&mut self, how: How, follows: bool, host: Host) -> Reply {
        self.text = Text::Asked { how, follows };
        Reply::Ask(if self.has_no_host(host) {
            Dialog::before_discarding_without_host()
        } else {
            Dialog::before_discarding()
        })
    }

    /// The app was about to quit, as its host is gone.
    fn has_no_host(&self, host: Host) -> bool {
        self.quitting.is_leaving() && !host.own.runs
    }

    /// Without a host nothing could be saved.
    fn start_again(&mut self, does: &mut Vec<Effect>) {
        for timer in [Timer::End, Timer::Gone, Timer::Killed] {
            self.alarms.drop_wait(timer);
        }
        self.quitting.stay();
        does.push(Effect::StartHost);
    }

    /// To [`Reply::Ask`]. The host may be another by now, and its `work` too.
    pub fn answered(&mut self, answer: Answer, host: Host, work: &Work) -> (Reply, Vec<Effect>) {
        let mut effects = Vec::new();
        match self.text {
            Text::Next if answer == Answer::Now => {
                return (self.ask_about_text(How::default(), true, host), effects);
            }
            Text::Asked {
                how,
                follows: false,
            } if answer == Answer::Now => {
                self.text = Text::Goes;
                return self.asked_to_quit(how, host, work);
            }
            Text::Asked { follows: false, .. } => {
                self.text = Text::Unasked;
                self.quitting.set_agreed(None);
                effects.extend([Effect::Send(FromScreen::GoOn), Effect::ForgetUpdate]);
                if self.has_no_host(host) {
                    self.start_again(&mut effects);
                }
                return (Reply::No, effects);
            }
            Text::Asked { .. } if answer == Answer::Now => self.text = Text::Goes,
            _ => {}
        }
        let reply = self.quitting.answered(answer);
        (self.reply(reply, host, &mut effects), effects)
    }

    fn reply(&mut self, reply: quitting::Reply, host: Host, does: &mut Vec<Effect>) -> Reply {
        use quitting::Reply::{Depart, Stay};
        if matches!(reply, Depart(_) | Stay) {
            self.text = Text::Unasked;
        }
        match reply {
            quitting::Reply::Quit => Reply::Now,
            quitting::Reply::Wait => Reply::Later,
            quitting::Reply::Part => {
                does.push(Effect::ForgetUpdate);
                self.is_awaited = true;
                // Else with the next connection.
                if host.is_welcome {
                    self.part(does);
                }
                Reply::Later
            }
            quitting::Reply::End if !host.own.runs => Reply::Now,
            quitting::Reply::End => {
                // Without a connection it goes with the next one.
                does.push(Effect::Send(FromScreen::Bye));
                self.wait(Timer::End, END_PATIENCE, does);
                self.is_awaited = true;
                Reply::Later
            }
            quitting::Reply::Depart(wish) => {
                does.extend([Effect::Send(FromScreen::GoOn), Effect::ForgetUpdate]);
                self.depart(wish, does);
                Reply::No
            }
            quitting::Reply::Ask | quitting::Reply::Stay => {
                does.push(Effect::Send(FromScreen::GoOn));
                Reply::No
            }
        }
    }

    /// What is to be done, in this order.
    pub fn on(&mut self, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        let does = &mut effects;
        match event {
            Event::Welcomed => self.welcomed(does),
            Event::Parted | Event::Leaves => self.leave(does),
            Event::Stopped => {
                does.push(Effect::Send(FromScreen::Bye));
                if self.quitting.host_stopped() {
                    self.wait(Timer::End, END_PATIENCE, does);
                    self.wait(Timer::Gone, Duration::ZERO, does);
                }
            }
            Event::OnlyWaits => self.wait(Timer::Gone, Duration::ZERO, does),
            Event::Taken { app } => {
                does.push(Effect::BringForward { app });
                self.leave(does);
            }
            Event::WorkIsDone { is_busy } => self.work_is_done(is_busy, does),
            Event::Departs(wish) => self.depart(wish, does),
            Event::Stays => {
                self.quitting.forget_wish();
                does.extend([
                    Effect::ForgetUpdate,
                    Effect::Send(FromScreen::Depart { wish: None }),
                ]);
            }
            Event::WantsNow { own, work } => self.wants_now(own, &work, does),
            Event::DepartsNow | Event::Answered(About::Loss, Answer::Now) => {
                if let Some(purpose) = self.quitting.go() {
                    self.go(&purpose, does);
                }
            }
            Event::Answered(About::Loss, _) => {}
            Event::AgreesToUpdate => self.agree_to_update(does),
            Event::Answered(About::Parting, answer) => self.answered_parting(answer, does),
            Event::Time {
                alarm,
                host,
                is_busy,
            } => {
                if self.alarms.ends(alarm) {
                    self.time(alarm.timer, host, is_busy, does);
                }
            }
        }
        effects
    }

    fn time(&mut self, timer: Timer, host: Host, is_busy: bool, does: &mut Vec<Effect>) {
        match timer {
            Timer::End => {
                does.push(Effect::Note(Entry::Host {
                    is: "killed as it does not end",
                }));
                does.push(Effect::Kill);
                self.wait(Timer::Killed, KILL_PATIENCE, does);
                self.wait(Timer::Gone, Duration::ZERO, does);
            }
            Timer::Gone if host.own.runs => self.wait(Timer::Gone, END_POLL, does),
            // Nothing of Redshift runs once the app is gone.
            Timer::Gone => self.leave(does),
            Timer::Killed => {
                does.push(Effect::Note(Entry::CouldNot {
                    what: "end the host",
                    fault: None,
                }));
                self.leave(does);
            }
            Timer::Part => {
                if self.quitting.is_parting() && host.is_welcome && !self.asks_about_parting {
                    self.asks_about_parting = true;
                    does.push(Effect::Ask(About::Parting, Dialog::while_parting()));
                }
            }
            Timer::Update => self.quitting.set_agreed(None),
            Timer::Use => match self.quitting.look_at_use(is_busy) {
                Use::Goes => self.wait(Timer::Use, USE_POLL, does),
                Use::Ended(wish) => {
                    does.push(Effect::Send(FromScreen::Depart { wish: Some(wish) }));
                }
                Use::Moot => {}
            },
        }
    }

    fn welcomed(&mut self, does: &mut Vec<Effect>) {
        match self.quitting.welcomed() {
            Greeting::End => return does.push(Effect::Send(FromScreen::Bye)),
            Greeting::Part => return self.part(does),
            Greeting::Go(None) => {}
            Greeting::Go(wish) => does.push(Effect::Send(FromScreen::Depart { wish })),
        }
        does.push(Effect::TellWindow);
    }

    /// Tells the host, after what the user did before.
    fn part(&mut self, does: &mut Vec<Effect>) {
        does.push(Effect::Send(FromScreen::Leave));
        self.wait(Timer::Part, PART_PATIENCE, does);
    }

    fn answered_parting(&mut self, answer: Answer, does: &mut Vec<Effect>) {
        self.asks_about_parting = false;
        if !self.quitting.is_parting() {
            return;
        }
        if answer == Answer::Now {
            self.leave(does);
        } else {
            self.wait(Timer::Part, PART_PATIENCE, does);
        }
    }

    fn depart(&mut self, wish: Wish, does: &mut Vec<Effect>) {
        self.quitting.wish_for(wish.clone());
        does.push(Effect::Send(FromScreen::Depart { wish: Some(wish) }));
    }

    fn wants_now(&mut self, own: OwnHost, work: &Work, does: &mut Vec<Effect>) {
        let work = cut_off(own, work);
        if self.quitting.would_lose(goes_on(own), &work) {
            let purpose = if self.quitting.is_to_update() {
                Departure::Update
            } else {
                Departure::Quit
            };
            let dialog = Dialog::before_losing(&work, &purpose);
            does.push(Effect::Ask(About::Loss, dialog));
        } else if let Some(purpose) = self.quitting.go() {
            self.go(&purpose, does);
        }
    }

    fn work_is_done(&mut self, is_busy: bool, does: &mut Vec<Effect>) {
        match self.quitting.work_is_done(is_busy) {
            Done::Nothing => {}
            Done::InUse { is_new } => {
                does.push(Effect::Send(FromScreen::InUse));
                if is_new {
                    self.wait(Timer::Use, USE_POLL, does);
                }
            }
            Done::Go(purpose) => self.go(&purpose, does),
        }
    }

    /// Goes on with what waited for the work. The user agreed to it.
    fn go(&mut self, purpose: &Departure, does: &mut Vec<Effect>) {
        match purpose {
            Departure::Quit => does.push(Effect::Terminate),
            Departure::Update => {
                self.agree_to_update(does);
                does.push(Effect::InstallUpdate);
            }
        }
    }

    /// The user is not asked about the work then, and the host ends too.
    fn agree_to_update(&mut self, does: &mut Vec<Effect>) {
        self.quitting.set_agreed(Some(Departure::Update));
        self.wait(Timer::Update, UPDATE_PATIENCE, does);
    }

    fn leave(&mut self, does: &mut Vec<Effect>) {
        self.quitting.leave();
        self.alarms.clear();
        does.push(if std::mem::take(&mut self.is_awaited) {
            Effect::ReplyToMac
        } else {
            Effect::Terminate
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app with what is around it, whose clock only goes on when it is told to.
    struct Trial {
        leaving: Leaving,
        now: Duration,
        host: Host,
        is_busy: bool,
        /// The host's process stays, whatever is done to it.
        cannot_be_killed: bool,
        /// All that were begun, in this order.
        waits: Vec<(Duration, Alarm)>,
    }

    impl Trial {
        fn new() -> Self {
            let own = OwnHost {
                runs: true,
                ..OwnHost::default()
            };
            Self {
                leaving: Leaving::new(false),
                now: Duration::ZERO,
                host: Host {
                    own,
                    is_welcome: true,
                },
                is_busy: false,
                cannot_be_killed: false,
                waits: Vec::new(),
            }
        }

        fn shared() -> Self {
            let mut trial = Self::new();
            trial.host.own.is_shared = true;
            trial
        }

        /// What is done, in short. Waits are only noted.
        fn done(&mut self, effects: Vec<Effect>) -> Vec<String> {
            let mut done = Vec::new();
            for effect in effects {
                match effect {
                    Effect::Wait { alarm, after } => self.waits.push((self.now + after, alarm)),
                    Effect::Note(_) => {}
                    effect => {
                        if matches!(effect, Effect::Kill) && !self.cannot_be_killed {
                            self.host.own.runs = false;
                        }
                        done.push(brief(&effect));
                    }
                }
            }
            done
        }

        fn on(&mut self, event: Event) -> Vec<String> {
            let effects = self.leaving.on(event);
            self.done(effects)
        }

        fn asked(&mut self, how: How, work: &Work) -> (Reply, Vec<String>) {
            let (reply, effects) = self.leaving.asked_to_quit(how, self.host, work);
            (reply, self.done(effects))
        }

        fn quit(&mut self, work: &Work) -> (Reply, Vec<String>) {
            self.asked(How::default(), work)
        }

        fn answer(&mut self, answer: Answer) -> (Reply, Vec<String>) {
            let (reply, effects) = self.leaving.answered(answer, self.host, &works());
            (reply, self.done(effects))
        }

        /// What is done until so many seconds later.
        fn pass(&mut self, seconds: u64) -> Vec<String> {
            let until = self.now + Duration::from_secs(seconds);
            let mut done = Vec::new();
            loop {
                let next = (0..self.waits.len()).min_by_key(|at| self.waits[*at].0);
                let Some(next) = next.filter(|at| self.waits[*at].0 <= until) else {
                    self.now = until;
                    return done;
                };
                let (at, alarm) = self.waits.remove(next);
                self.now = at;
                done.extend(self.on(Event::Time {
                    alarm,
                    host: self.host,
                    is_busy: self.is_busy,
                }));
            }
        }
    }

    fn brief(effect: &Effect) -> String {
        match effect {
            Effect::Send(FromScreen::Depart { wish }) => match wish {
                Some(wish) => format!("Depart {:?}", wish.purpose),
                None => "Depart None".into(),
            },
            Effect::Send(message) => format!("{message:?}"),
            Effect::Ask(about, _) => format!("Ask {about:?}"),
            effect => format!("{effect:?}"),
        }
    }

    fn works() -> Work {
        Work {
            agents: 1,
            ..Work::default()
        }
    }

    fn unsaved() -> Work {
        Work {
            is_unsaved: true,
            ..Work::default()
        }
    }

    fn wish(purpose: Departure) -> Wish {
        Wish {
            purpose,
            agreed: Vec::new(),
        }
    }

    const NOTHING: [&str; 0] = [];

    #[test]
    fn the_app_ends_after_the_host() {
        let mut trial = Trial::new();
        let (reply, done) = trial.quit(&Work::default());
        assert_eq!((reply, done), (Reply::Later, vec!["Bye".into()]));
        assert_eq!(trial.on(Event::OnlyWaits), NOTHING);
        assert_eq!(trial.pass(5), NOTHING, "it still runs");
        trial.host.own.runs = false;
        assert_eq!(trial.pass(1), ["ReplyToMac"]);
        assert_eq!(trial.leaving.quits(), Quits::Leaves);
    }

    #[test]
    fn without_a_host_the_app_ends_at_once() {
        let mut trial = Trial::new();
        trial.host = Host::default();
        // What the last host told of does not count any more.
        assert_eq!(trial.quit(&works()), (Reply::Now, vec![]));
    }

    #[test]
    fn a_host_that_does_not_end_is_killed_after_a_minute() {
        let mut trial = Trial::new();
        trial.quit(&Work::default());
        assert_eq!(trial.pass(59), NOTHING);
        assert_eq!(trial.pass(2), ["Kill", "ReplyToMac"]);
        assert_eq!(trial.pass(100), NOTHING);
    }

    #[test]
    fn the_answer_is_what_macos_and_the_host_hear() {
        for (answer, reply, done) in [
            (Answer::Cancel, Reply::No, &["GoOn"][..]),
            (
                Answer::WhenDone,
                Reply::No,
                &["GoOn", "ForgetUpdate", "Depart Quit"],
            ),
            (Answer::Now, Reply::Later, &["Bye"]),
        ] {
            let mut trial = Trial::new();
            let (asked, before) = trial.quit(&works());
            assert_eq!(before, ["Hold"]);
            let dialog = Dialog::before_quitting(&works(), false);
            assert_eq!(asked, Reply::Ask(dialog));
            assert_eq!(trial.leaving.quits(), Quits::Begins);
            let (heard, after) = trial.answer(answer);
            assert_eq!((heard, &after[..]), (reply, &strings(done)[..]));
        }
    }

    fn strings(all: &[&str]) -> Vec<String> {
        all.iter().map(|&one| one.to_owned()).collect()
    }

    #[test]
    fn only_one_answer_counts_if_the_user_is_asked_twice() {
        let mut trial = Trial::new();
        trial.quit(&works());
        assert!(matches!(trial.quit(&works()).0, Reply::Ask(_)));
        assert_eq!(trial.answer(Answer::Now), (Reply::Later, strings(&["Bye"])));
        assert_eq!(trial.answer(Answer::Cancel), (Reply::Later, vec![]));
        assert_eq!(trial.waits.len(), 1);
    }

    #[test]
    fn the_host_may_be_gone_by_the_time_of_the_answer() {
        let mut trial = Trial::new();
        trial.quit(&works());
        trial.host.own.runs = false;
        assert_eq!(trial.answer(Answer::Now), (Reply::Now, vec![]));
    }

    #[test]
    fn as_the_login_ends_nothing_waits_for_the_work_or_a_full_disk() {
        let how = How {
            is_logout: true,
            ..How::default()
        };
        let mut trial = Trial::new();
        let dialog = Dialog::before_quitting(&works(), true);
        assert_eq!(trial.asked(how, &works()).0, Reply::Ask(dialog));
        let (reply, done) = Trial::new().asked(how, &unsaved());
        assert_eq!((reply, done), (Reply::Later, strings(&["Bye"])));
        let both = Work {
            agents: 1,
            ..unsaved()
        };
        let Reply::Ask(dialog) = Trial::new().asked(how, &both).0 else {
            panic!("nobody was asked");
        };
        assert_eq!(dialog, Dialog::before_quitting(&both, true));
        assert!(matches!(Trial::new().quit(&unsaved()).0, Reply::Ask(_)));
    }

    /// However the app comes to quit, with something typed in a sheet.
    #[test]
    fn what_was_typed_is_lost_only_if_the_user_agrees() {
        let asks = || Reply::Ask(Dialog::before_discarding());
        let none = Work::default();
        let menu = How {
            loses_text: true,
            ..How::default()
        };
        let all = How {
            ends_all: true,
            ..menu
        };
        let logout = How {
            is_logout: true,
            ..menu
        };
        let stay = (Reply::No, strings(&["GoOn", "ForgetUpdate"]));
        for how in [menu, all, logout] {
            for trial in [Trial::new, Trial::shared] {
                let mut trial = trial();
                assert_eq!(trial.asked(how, &none), (asks(), strings(&["Hold"])));
                assert_eq!(trial.answer(Answer::Cancel), stay);
                assert_eq!(trial.asked(how, &none).0, asks(), "it is asked anew");
                // The user closed the sheet, or changed nothing in it.
                let mut without = trial;
                without.leaving = Leaving::new(false);
                let how = How {
                    loses_text: false,
                    ..how
                };
                assert_eq!(without.asked(how, &none).0, Reply::Later);
            }
            let mut trial = Trial::new();
            trial.asked(how, &none);
            let (reply, effects) = trial.leaving.answered(Answer::Now, trial.host, &none);
            assert_eq!(
                (reply, trial.done(effects)),
                (Reply::Later, strings(&["Bye"]))
            );
            assert_eq!(trial.asked(how, &none).0, Reply::Later, "once is enough");

            // First the question about the work.
            let mut trial = Trial::new();
            let about_work = Dialog::before_quitting(&works(), how.is_logout);
            assert_eq!(trial.asked(how, &works()).0, Reply::Ask(about_work));
            assert_eq!(trial.answer(Answer::Now).0, asks());
            assert_eq!(
                trial.answer(Answer::Cancel),
                (Reply::No, strings(&["GoOn"]))
            );
            trial.asked(how, &works());
            assert_eq!(trial.answer(Answer::Now).0, asks());
            assert_eq!(trial.answer(Answer::Now), (Reply::Later, strings(&["Bye"])));
        }
        // The work is waited for, and the sheet after it.
        let mut trial = Trial::new();
        trial.asked(menu, &works());
        assert_eq!(trial.answer(Answer::WhenDone).0, Reply::No);
        trial.is_busy = true;
        assert_eq!(trial.on(Event::WorkIsDone { is_busy: true }), ["InUse"]);
    }

    #[test]
    fn what_was_typed_is_not_lost_as_the_host_goes() {
        let how = How {
            loses_text: true,
            ..How::default()
        };
        let asks = || Reply::Ask(Dialog::before_discarding());
        for event in [Event::Leaves, Event::Stopped, Event::Taken { app: 1 }] {
            let mut trial = Trial::new();
            trial.on(event);
            assert_eq!(trial.asked(how, &Work::default()).0, asks());
            assert_eq!(trial.answer(Answer::Cancel).0, Reply::No);
            assert_eq!(trial.asked(how, &Work::default()).0, asks());
            assert_eq!(trial.answer(Answer::Now).0, Reply::Now);
        }
        // Once the host is gone, one is started for what they keep, and nothing ends that.
        for event in [Event::Leaves, Event::Stopped] {
            let mut trial = Trial::new();
            trial.on(event);
            trial.host.own.runs = false;
            let asked = Reply::Ask(Dialog::before_discarding_without_host());
            assert_eq!(trial.asked(how, &Work::default()).0, asked);
            let stays = strings(&["GoOn", "ForgetUpdate", "StartHost"]);
            assert_eq!(trial.answer(Answer::Cancel), (Reply::No, stays));
            assert_eq!(trial.leaving.quits(), Quits::No);
            trial.host.own.runs = true;
            assert_eq!(trial.pass(200), NOTHING);
            assert_eq!(trial.asked(how, &Work::default()).0, asks());
        }
        // For an update that the user agreed to. Without it the next time is not for that.
        let mut trial = Trial::new();
        trial.on(Event::AgreesToUpdate);
        assert_eq!(trial.asked(how, &works()).0, asks());
        trial.answer(Answer::Cancel);
        let about_work = Dialog::before_quitting(&works(), false);
        assert_eq!(trial.quit(&works()).0, Reply::Ask(about_work));
    }

    #[test]
    fn a_shared_host_stays() {
        let mut trial = Trial::shared();
        let (reply, done) = trial.quit(&works());
        assert_eq!(
            (reply, done),
            (Reply::Later, strings(&["ForgetUpdate", "Leave"]))
        );
        assert_eq!(trial.on(Event::Parted), ["ReplyToMac"]);
        assert_eq!(trial.pass(100), NOTHING);
        assert_eq!(trial.on(Event::Leaves), ["Terminate"], "it has the answer");
    }

    #[test]
    fn a_shared_host_ends_if_the_user_says_so_or_for_an_update() {
        let mut trial = Trial::shared();
        let how = How {
            ends_all: true,
            ..How::default()
        };
        assert!(matches!(trial.asked(how, &works()).0, Reply::Ask(_)));
        assert_eq!(trial.answer(Answer::Now), (Reply::Later, strings(&["Bye"])));

        let mut trial = Trial::shared();
        trial.host.own.is_updated = true;
        let (reply, done) = trial.quit(&Work::default());
        assert_eq!((reply, done), (Reply::Later, strings(&["Bye"])));

        let mut trial = Trial::shared();
        trial.on(Event::AgreesToUpdate);
        let (reply, done) = trial.quit(&works());
        assert_eq!((reply, done), (Reply::Later, strings(&["Bye"])));
    }

    #[test]
    fn the_user_is_asked_every_ten_seconds_whether_to_wait_for_a_shared_host() {
        let mut trial = Trial::shared();
        trial.quit(&Work::default());
        assert_eq!(trial.pass(9), NOTHING);
        assert_eq!(trial.pass(1), ["Ask Parting"]);
        let waits = Event::Answered(About::Parting, Answer::Cancel);
        assert_eq!(trial.on(waits), NOTHING);
        assert_eq!(trial.pass(9), NOTHING);
        assert_eq!(trial.pass(1), ["Ask Parting"]);
        let quits = Event::Answered(About::Parting, Answer::Now);
        assert_eq!(trial.on(quits), ["ReplyToMac"]);
    }

    #[test]
    fn the_host_may_answer_while_the_user_is_asked_about_it() {
        let mut trial = Trial::shared();
        trial.quit(&Work::default());
        trial.pass(10);
        assert_eq!(trial.on(Event::Parted), ["ReplyToMac"]);
        for answer in [Answer::Cancel, Answer::Now] {
            assert_eq!(trial.on(Event::Answered(About::Parting, answer)), NOTHING);
        }
        assert_eq!(trial.waits, vec![]);
    }

    #[test]
    fn without_a_connection_the_next_host_hears_that_the_app_quits() {
        let mut trial = Trial::shared();
        trial.host.is_welcome = false;
        let (reply, done) = trial.quit(&Work::default());
        assert_eq!((reply, done), (Reply::Later, strings(&["ForgetUpdate"])));
        assert_eq!(trial.pass(20), NOTHING, "nobody was told");
        trial.host.is_welcome = true;
        assert_eq!(trial.on(Event::Welcomed), ["Leave"]);

        let mut trial = Trial::new();
        trial.quit(&Work::default());
        assert_eq!(trial.on(Event::Welcomed), ["Bye"]);
    }

    #[test]
    fn a_host_that_is_gone_is_not_asked_about() {
        let mut trial = Trial::shared();
        trial.quit(&Work::default());
        trial.host.is_welcome = false;
        assert_eq!(trial.pass(20), NOTHING);
    }

    #[test]
    fn a_host_that_lets_the_app_in_hears_of_the_wish_and_the_window() {
        let mut trial = Trial::new();
        assert_eq!(trial.on(Event::Welcomed), ["TellWindow"]);
        trial.on(Event::Departs(wish(Departure::Quit)));
        assert_eq!(trial.on(Event::Welcomed), ["Depart Quit", "TellWindow"]);
        assert_eq!(trial.on(Event::Stays), ["ForgetUpdate", "Depart None"]);
        assert_eq!(trial.on(Event::Welcomed), ["TellWindow"]);
    }

    #[test]
    fn once_the_work_is_done_the_wish_comes_true_without_a_question() {
        let mut trial = Trial::new();
        let departs = trial.on(Event::Departs(wish(Departure::Quit)));
        assert_eq!(departs, ["Depart Quit"]);
        let done = Event::WorkIsDone { is_busy: false };
        assert_eq!(trial.on(done), ["Terminate"]);
        assert_eq!(trial.quit(&works()), (Reply::Later, strings(&["Bye"])));

        let mut trial = Trial::new();
        trial.on(Event::Departs(wish(Departure::Update)));
        let done = Event::WorkIsDone { is_busy: false };
        assert_eq!(trial.on(done), ["InstallUpdate"]);
        assert_eq!(trial.quit(&works()), (Reply::Later, strings(&["Bye"])));
    }

    #[test]
    fn a_dialog_of_the_app_is_waited_for() {
        let mut trial = Trial::new();
        trial.on(Event::Departs(wish(Departure::Quit)));
        trial.is_busy = true;
        for _ in 0..2 {
            assert_eq!(trial.on(Event::WorkIsDone { is_busy: true }), ["InUse"]);
        }
        assert_eq!(trial.waits.len(), 1);
        assert_eq!(trial.pass(5), NOTHING);
        trial.is_busy = false;
        assert_eq!(trial.pass(1), ["Depart Quit"]);
        trial.on(Event::WorkIsDone { is_busy: true });
        trial.on(Event::Stays);
        assert_eq!(trial.pass(1), NOTHING);
        assert_eq!(trial.waits, vec![]);
    }

    #[test]
    fn who_does_not_wait_any_longer_is_asked_only_before_changes_are_lost() {
        for (purpose, is_shared, work, done) in [
            (Departure::Quit, false, works(), "Terminate"),
            (Departure::Quit, false, unsaved(), "Ask Loss"),
            (Departure::Quit, true, unsaved(), "Terminate"),
            (Departure::Update, true, unsaved(), "Ask Loss"),
            (Departure::Update, true, works(), "InstallUpdate"),
        ] {
            let mut trial = Trial::new();
            trial.host.own.is_shared = is_shared;
            trial.on(Event::Departs(wish(purpose)));
            let own = trial.host.own;
            assert_eq!(trial.on(Event::WantsNow { own, work }), [done]);
        }
    }

    #[test]
    fn a_host_that_is_gone_has_nothing_to_lose() {
        let mut trial = Trial::new();
        trial.on(Event::Departs(wish(Departure::Quit)));
        let (own, work) = (OwnHost::default(), unsaved());
        assert_eq!(trial.on(Event::WantsNow { own, work }), ["Terminate"]);
    }

    #[test]
    fn changes_are_lost_only_if_the_user_agrees() {
        for purpose in [Departure::Quit, Departure::Update] {
            let mut trial = Trial::new();
            trial.on(Event::Departs(wish(purpose.clone())));
            let (own, work) = (trial.host.own, unsaved());
            let effects = trial.leaving.on(Event::WantsNow { own, work });
            let [Effect::Ask(About::Loss, dialog)] = &effects[..] else {
                panic!("{effects:?}");
            };
            assert_eq!(*dialog, Dialog::before_losing(&unsaved(), &purpose));
            for answer in [Answer::Cancel, Answer::WhenDone] {
                assert_eq!(trial.on(Event::Answered(About::Loss, answer)), NOTHING);
            }
            let agreed = trial.on(Event::Answered(About::Loss, Answer::Now));
            let done = match purpose {
                Departure::Quit => "Terminate",
                Departure::Update => "InstallUpdate",
            };
            assert_eq!(agreed, [done]);
            let (reply, _) = trial.quit(&unsaved());
            assert_eq!(reply, Reply::Later, "they are not asked again");
        }
    }

    #[test]
    fn who_wished_for_nothing_departs_for_nothing() {
        assert_eq!(Trial::new().on(Event::DepartsNow), NOTHING);
    }

    #[test]
    fn an_update_that_does_not_come_leaves_no_agreement() {
        let mut trial = Trial::new();
        assert_eq!(trial.on(Event::AgreesToUpdate), NOTHING);
        trial.pass(60);
        assert!(matches!(trial.quit(&works()).0, Reply::Ask(_)));

        let mut trial = Trial::new();
        trial.on(Event::Departs(wish(Departure::Update)));
        assert_eq!(trial.on(Event::DepartsNow), ["InstallUpdate"]);
        trial.pass(60);
        assert!(matches!(trial.quit(&works()).0, Reply::Ask(_)));

        let mut trial = Trial::new();
        trial.on(Event::AgreesToUpdate);
        trial.pass(59);
        assert_eq!(trial.quit(&works()).0, Reply::Later);
    }

    #[test]
    fn a_host_that_cannot_be_killed_does_not_keep_the_app() {
        let mut trial = Trial::new();
        trial.cannot_be_killed = true;
        trial.quit(&Work::default());
        assert_eq!(trial.pass(60), ["Kill"]);
        assert_eq!(trial.pass(14), NOTHING, "it may take a while");
        assert_eq!(trial.pass(1), ["ReplyToMac"]);
        assert_eq!(trial.leaving.quits(), Quits::Leaves);
        assert_eq!(trial.pass(100), NOTHING);

        let mut trial = Trial::new();
        trial.cannot_be_killed = true;
        trial.on(Event::Stopped);
        assert_eq!(trial.pass(75), ["Kill", "Terminate"]);
    }

    #[test]
    fn a_second_agreement_to_update_holds_as_long_as_the_first() {
        let mut trial = Trial::new();
        trial.on(Event::AgreesToUpdate);
        trial.pass(40);
        trial.on(Event::AgreesToUpdate);
        trial.pass(59);
        assert_eq!(trial.quit(&works()).0, Reply::Later);

        let mut trial = Trial::new();
        trial.on(Event::AgreesToUpdate);
        trial.pass(40);
        trial.on(Event::AgreesToUpdate);
        trial.pass(60);
        assert!(matches!(trial.quit(&works()).0, Reply::Ask(_)));
    }

    #[test]
    fn a_new_connection_has_its_own_ten_seconds() {
        let mut trial = Trial::shared();
        trial.quit(&Work::default());
        trial.pass(5);
        assert_eq!(trial.on(Event::Welcomed), ["Leave"]);
        assert_eq!(trial.pass(9), NOTHING);
        assert_eq!(trial.pass(1), ["Ask Parting"]);
        assert_eq!(trial.pass(100), NOTHING, "it is open");
    }

    #[test]
    fn the_user_is_not_asked_about_the_host_while_they_are_asked() {
        let mut trial = Trial::shared();
        trial.quit(&Work::default());
        assert_eq!(trial.pass(10), ["Ask Parting"]);
        assert_eq!(trial.on(Event::Welcomed), ["Leave"]);
        assert_eq!(trial.pass(10), NOTHING);
        trial.on(Event::Answered(About::Parting, Answer::Cancel));
        assert_eq!(trial.pass(9), NOTHING);
        assert_eq!(trial.pass(1), ["Ask Parting"]);
    }

    #[test]
    fn a_host_that_is_stopped_elsewhere_takes_the_app_with_it() {
        let mut trial = Trial::new();
        assert_eq!(trial.on(Event::Stopped), ["Bye"]);
        assert_eq!(trial.leaving.quits(), Quits::Leaves);
        assert_eq!(trial.pass(1), NOTHING);
        trial.host.own.runs = false;
        assert_eq!(trial.pass(1), ["Terminate"]);
        assert_eq!(trial.quit(&works()), (Reply::Now, vec![]));

        let mut trial = Trial::new();
        trial.on(Event::Stopped);
        assert_eq!(trial.pass(60), ["Kill", "Terminate"]);
    }

    #[test]
    fn a_host_that_ends_already_only_hears_again_that_it_was_stopped() {
        let mut trial = Trial::new();
        trial.quit(&Work::default());
        assert_eq!(trial.on(Event::Stopped), ["Bye"]);
        assert_eq!(trial.waits.len(), 1);
        assert_eq!(trial.leaving.quits(), Quits::Ends);
    }

    #[test]
    fn a_shared_host_that_is_stopped_meanwhile_is_not_asked_about() {
        let mut trial = Trial::shared();
        trial.quit(&Work::default());
        trial.on(Event::Stopped);
        assert_eq!(trial.pass(20), NOTHING);
    }

    #[test]
    fn a_host_that_is_stopped_while_the_user_is_asked_goes_before_the_answer() {
        let mut trial = Trial::new();
        trial.quit(&works());
        trial.on(Event::Stopped);
        assert_eq!(trial.answer(Answer::WhenDone), (Reply::Now, vec![]));
    }

    #[test]
    fn another_window_comes_to_the_front_instead() {
        let mut trial = Trial::new();
        let taken = trial.on(Event::Taken { app: 7 });
        assert_eq!(taken, ["BringForward { app: 7 }", "Terminate"]);
        assert_eq!(trial.quit(&works()), (Reply::Now, vec![]));
    }

    #[test]
    fn who_quits_as_there_is_no_connection_leaves_the_host_alone() {
        let mut trial = Trial::new();
        trial.host.is_welcome = false;
        assert_eq!(trial.on(Event::Leaves), ["Terminate"]);
        assert_eq!(trial.quit(&works()), (Reply::Now, vec![]));
        assert_eq!(trial.pass(100), NOTHING);
    }

    #[test]
    fn a_host_of_another_mac_only_hears_that_the_app_goes() {
        for is_shared in [false, true] {
            let mut trial = Trial::new();
            trial.leaving = Leaving::new(true);
            trial.host.own.is_shared = is_shared;
            assert_eq!(trial.quit(&works()), (Reply::Now, strings(&["Bye"])));
            assert_eq!(trial.quit(&works()), (Reply::Now, vec![]));
            assert_eq!(trial.pass(100), NOTHING);
        }
    }
}
