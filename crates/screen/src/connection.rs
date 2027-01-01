// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How a screen comes to a host, and what it does when that is gone or does not answer. It opens
//! nothing and reads no clock: it is told what happened and says what is to be done.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use redshift_core::log::{Entry, Fault, Version};
use redshift_protocol::link::Heard;
use redshift_protocol::message::{FromScreen, Shown, Speaks, ToScreen};

use crate::alarms::{self, Alarms};
use crate::quitting::Quitting;

/// The pauses between two attempts to connect.
const FIRST_PAUSE: Duration = Duration::from_millis(10);
const LONGEST_PAUSE: Duration = Duration::from_millis(500);
/// For a host to let the app in.
const PATIENCE: Duration = Duration::from_secs(10);
/// The first host may have found another that was about to end.
const MOST_STARTS: u32 = 2;
/// A host that is gone sooner did not do its work.
const STEADY: Duration = Duration::from_secs(10);
const MOST_FAILURES: u32 = 3;

/// Between two looks whether the host has answered. They are counted, not the time, so that neither
/// the sleep of the Mac nor a time that the app itself was held up counts.
const LOOK: Duration = Duration::from_secs(1);
/// From an answer until the host is asked again.
const REST: Duration = Duration::from_secs(4);
/// Looks without an answer until the user is told, and until they are asked.
const LATE: u32 = 4;
const SILENT: u32 = 20;
/// Looks until the user is asked again if the window has no place for a line about it.
const AGAIN: u32 = 60;
/// The user is not asked by themselves so soon after a key, which would answer it.
const TYPING: Duration = Duration::from_millis(1500);

/// For a silent host to end by itself.
const SILENT_PATIENCE: Duration = Duration::from_secs(5);
/// For a host of another version or build, which may have work to end.
const OTHER_PATIENCE: Duration = Duration::from_secs(60);
/// From then on, for one that is killed to be gone.
const KILL_PATIENCE: Duration = Duration::from_secs(10);
/// One that is started again is mostly there before anybody has to be told.
const MISSING: Duration = Duration::from_millis(500);

/// What is so of this Mac's own host, by its processes and the marks in the data folder. It says
/// nothing of a host on another machine.
#[derive(Debug, Clone, Copy, Default)]
#[expect(clippy::struct_excessive_bools, reason = "each is another fact")]
pub struct OwnHost {
    /// The one of the last connection, or one that this app started.
    pub runs: bool,
    /// The one of [`Who::Other`].
    pub other_runs: bool,
    /// The one that this app started last ended with an error.
    pub has_failed: bool,
    /// The user stopped it, and none started since.
    pub is_stopped: bool,
    /// The app is about to be replaced, and its host waits for the agents.
    pub is_updated: bool,
    /// It goes on without a window.
    pub is_shared: bool,
}

/// What the user is at.
#[derive(Debug, Clone, Copy, Default)]
pub struct User {
    /// In a dialog, a sheet, a menu or the middle of a word.
    pub is_busy: bool,
    /// A session is selected, so the window has a place for a line about the host.
    pub has_session: bool,
    pub typed_at: Option<Instant>,
}

/// How far the app is with quitting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Quits {
    #[default]
    No,
    /// The user is asked, or the host is to keep what is written.
    Begins,
    /// The host is to end first.
    Ends,
    /// Whatever becomes of the host.
    Leaves,
}

impl From<&Quitting> for Quits {
    fn from(quitting: &Quitting) -> Self {
        if quitting.is_leaving() {
            Self::Leaves
        } else if quitting.is_ending() {
            Self::Ends
        } else if quitting.has_begun() {
            Self::Begins
        } else {
            Self::No
        }
    }
}

/// Which host is to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// The one of the last connection.
    Last,
    /// The one that could not be connected to, as it is of another build.
    Other,
}

impl Who {
    fn runs(self, own: OwnHost) -> bool {
        match self {
            Self::Last => own.runs,
            Self::Other => own.other_runs,
        }
    }
}

/// What a wait is for. Of each there is only one: a new one takes the place of the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Timer {
    Retry,
    Look,
    Ask,
    End,
    Missing,
}

pub type Alarm = alarms::Alarm<Timer>;

/// Why [`Effect::Open`] did not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreached {
    NoHost(Fault),
    /// Something that is not Redshift.
    Stranger,
    /// A host of another build.
    Other {
        program: PathBuf,
    },
}

#[derive(Debug)]
pub enum Event {
    /// The app opens, or the user wants to try again.
    Connects,
    /// The connection with this number is there.
    Opened {
        number: u64,
        program: PathBuf,
    },
    NotOpened {
        number: u64,
        why: Unreached,
        own: OwnHost,
    },
    NotLaunched(Fault),
    /// From the connection with this number.
    Heard {
        number: u64,
        what: Heard<ToScreen<Shown>>,
    },
    Time {
        alarm: Alarm,
        own: OwnHost,
        user: User,
    },
    /// The host of [`Effect::Kill`] is not the process any more that it was, or macOS refused.
    NotKilled(OwnHost),
    /// The user wants to do something about a host that does not answer.
    AsksAboutSilence {
        own: OwnHost,
        user: User,
    },
    /// What they said to [`Effect::AskAboutSilence`].
    Waits,
    Restarts(OwnHost),
    /// The user agreed twice to end the host of [`Trouble::Other`].
    Replaces(OwnHost),
}

#[derive(Debug)]
pub enum Effect {
    /// Answered with [`Event::Opened`] or [`Event::NotOpened`].
    Open {
        number: u64,
    },
    /// Starts a host. Answered only if that fails.
    Launch,
    /// Without a connection it is dropped.
    Send(FromScreen),
    /// Nothing is heard of the connection any more.
    Close,
    /// Asks the host to end.
    End(Who),
    /// Answered only if it cannot be done.
    Kill(Who),
    /// Answered with [`Event::Time`].
    Wait {
        alarm: Alarm,
        after: Duration,
    },
    Show(State),
    Ask(Trouble),
    /// `is_shared` is whether other machines lose the host too.
    AskAboutSilence {
        is_shared: bool,
    },
    /// The host answered.
    EndAskingAboutSilence,
    /// The host lets the app in, and does not know yet how the window is.
    Greeted,
    /// What shells show stays, but nothing comes any more.
    LoseShells,
    /// They are to be watched anew.
    WatchShells,
    /// Something of this side is too large for the connection.
    Unsent,
    /// What the host has for the rest of the screen.
    Pass(Box<ToScreen<Shown>>),
    /// The user stopped the host from elsewhere, and the app could not be told.
    StopWithHost,
    /// The app is quitting, and only waits for the host's process.
    QuitOnceGone,
    /// It is quitting, and there is no host to wait for.
    QuitWithoutHost,
    /// For the log.
    Note(Entry),
}

/// Why there is no connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    NoHost,
    /// The last one does not answer, and either cannot be killed or may be another process now.
    Stuck,
    /// The same of one of another build or version, which did answer.
    OtherStuck(Who),
    /// Something that is not Redshift.
    Stranger,
    /// A host of another build or version, which this app may end.
    Other {
        program: PathBuf,
        agents: Agents,
    },
}

/// The agents of another host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agents {
    /// So many work, as the host says.
    Working(usize),
    /// It cannot be asked, so whether those that run work is not known. They are counted right
    /// before the user is asked.
    Running,
}

/// How long the host has not answered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Silence {
    #[default]
    None,
    Late,
    /// The user was asked, and can end it later on.
    Endless,
}

/// What the window shows of the connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    /// What shows can still change, and the user can do something.
    pub is_open: bool,
    /// It has not been open for a while.
    pub is_missing: bool,
    pub silence: Silence,
}

/// One go at connecting.
struct Attempt {
    began: Instant,
    starts: u32,
    pause: Duration,
}

struct Open {
    since: Instant,
    program: PathBuf,
    is_welcome: bool,
    /// Looks since the host was asked something, until it answers ([`ends_silence`]).
    unanswered: Option<u32>,
    /// The look after which the user said that they wait for the answer.
    waited_since: Option<u32>,
}

/// A host that was asked to end.
struct Ending {
    who: Who,
    is_silent: bool,
    since: Instant,
    is_killed: bool,
}

/// What a message is for the connection.
pub(crate) enum Said {
    Greeting {
        key: String,
    },
    Ticket(String),
    Sheets(Option<String>),
    Welcome {
        version: String,
        machine: Option<String>,
        host: Option<String>,
        now: Option<i64>,
    },
    /// The host is of another version.
    OtherVersion {
        version: String,
        working: usize,
    },
    Rest(Box<ToScreen<Shown>>),
}

impl From<ToScreen<Shown>> for Said {
    fn from(message: ToScreen<Shown>) -> Self {
        match message {
            ToScreen::Greet { key } => Self::Greeting { key },
            ToScreen::Ticket { ticket } => Self::Ticket(ticket),
            ToScreen::Sheets { kept } => Self::Sheets(kept),
            ToScreen::Welcome {
                speaks,
                version,
                machine,
                host,
                now,
                ..
            } if Speaks::own().understands(&speaks) => Self::Welcome {
                version,
                machine,
                host,
                now,
            },
            ToScreen::Welcome {
                version, working, ..
            } => Self::OtherVersion { version, working },
            message => Self::Rest(Box::new(message)),
        }
    }
}

/// The connection of a screen with the host of one machine.
pub struct Connection {
    /// Of the user.
    language: String,
    /// Of the last connection. What comes from those before is not for anybody.
    number: u64,
    attempt: Option<Attempt>,
    open: Option<Open>,
    /// The other host that the user was told of.
    other: Option<Who>,
    ending: Option<Ending>,
    failures: u32,
    /// A host that had let this app in is gone, and there was none since.
    is_lost: bool,
    returns: Returns,
    /// Of the host that last let this app in.
    version: Option<Version>,
    /// By which the host is known.
    host: Option<String>,
    state: State,
    alarms: Alarms<Timer>,
}

impl Connection {
    pub fn new(language: impl Into<String>) -> Self {
        Self {
            language: language.into(),
            number: 0,
            attempt: None,
            open: None,
            other: None,
            ending: None,
            failures: 0,
            is_lost: false,
            returns: Returns::default(),
            version: None,
            host: None,
            state: State::default(),
            alarms: Alarms::new(),
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// By which the host is known, since it let this app in.
    pub(crate) fn host(&self) -> Option<&str> {
        self.host.as_deref()
    }

    /// That of the host, while it takes what the user does.
    pub fn version(&self) -> Option<&Version> {
        self.version.as_ref().filter(|_| self.is_welcome())
    }

    /// Whether there is a connection.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether there is one, and the host takes what the user does.
    pub fn is_welcome(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.is_welcome)
    }

    /// Whether the host was asked something and has not answered.
    pub fn is_silent(&self) -> bool {
        self.open.as_ref().and_then(|open| open.unanswered) >= Some(LATE)
    }

    /// What is to be done, in this order.
    pub fn on(&mut self, event: Event, quits: Quits, now: Instant) -> Vec<Effect> {
        let mut effects = Vec::new();
        let does = &mut effects;
        match event {
            Event::Connects => self.connect(now, does),
            Event::Opened { number, program } if self.awaits(number) => {
                self.opened(program, now, does);
            }
            Event::NotOpened { number, why, own } if self.awaits(number) => {
                self.not_opened(why, own, quits, now, does);
            }
            Event::NotLaunched(error) => {
                does.push(could_not("start the host", Some(error)));
                self.give_up(Trouble::NoHost, quits, does);
            }
            Event::Heard { number, what } if self.number == number && self.is_open() => {
                self.heard(what, quits, now, does);
            }
            Event::Time { alarm, own, user } => {
                if self.alarms.ends(alarm) {
                    self.time(alarm.timer, (own, user), quits, now, does);
                }
            }
            Event::NotKilled(own) => self.not_killed(own, quits, does),
            Event::AsksAboutSilence { own, user } => {
                if self.is_silent() {
                    Self::ask_about_silence(own, user, quits, does);
                }
            }
            Event::Waits if self.is_silent() && quits == Quits::No => {
                if let Some(open) = &mut self.open {
                    open.waited_since = open.unanswered;
                }
                self.show_silence(Silence::Endless, does);
            }
            Event::Restarts(own) if self.is_silent() && quits == Quits::No => {
                self.restart(own, quits, now, does);
            }
            Event::Replaces(own) => {
                if let Some(who) = self.other.take() {
                    does.push(Effect::End(who));
                    self.await_end(who, false, now);
                    self.look_at_end(own, quits, now, does);
                }
            }
            // Of a connection before, or the host answered while the user was asked.
            Event::Opened { .. }
            | Event::NotOpened { .. }
            | Event::Heard { .. }
            | Event::Waits
            | Event::Restarts(_) => {}
        }
        effects
    }

    fn awaits(&self, number: u64) -> bool {
        self.number == number && self.attempt.is_some() && !self.is_open()
    }

    fn wait(&mut self, timer: Timer, after: Duration, does: &mut Vec<Effect>) {
        let alarm = self.alarms.begin(timer);
        does.push(Effect::Wait { alarm, after });
    }

    fn time(
        &mut self,
        timer: Timer,
        (own, user): (OwnHost, User),
        quits: Quits,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        match timer {
            Timer::Retry => self.try_to_open(does),
            Timer::Look => self.look(own, user, quits, now, does),
            Timer::Ask => {
                if let Some(open) = &mut self.open {
                    open.unanswered = Some(0);
                    does.push(Effect::Send(FromScreen::Ping));
                    self.wait(Timer::Look, LOOK, does);
                }
            }
            Timer::End => self.look_at_end(own, quits, now, does),
            Timer::Missing => {
                self.state.is_missing = true;
                does.push(Effect::Show(self.state));
            }
        }
    }

    /// As the user wants it.
    fn connect(&mut self, now: Instant, does: &mut Vec<Effect>) {
        self.is_lost = false;
        // The app was about to quit, and the user stays.
        if self.state.is_open && !self.is_open() {
            self.show_closed(does);
            does.push(Effect::LoseShells);
        }
        self.begin(now, does);
    }

    fn begin(&mut self, now: Instant, does: &mut Vec<Effect>) {
        self.attempt = Some(Attempt {
            began: now,
            starts: 0,
            pause: FIRST_PAUSE,
        });
        self.try_to_open(does);
    }

    fn try_to_open(&mut self, does: &mut Vec<Effect>) {
        self.number += 1;
        let number = self.number;
        does.push(Effect::Open { number });
    }

    fn opened(&mut self, program: PathBuf, now: Instant, does: &mut Vec<Effect>) {
        self.attempt = None;
        self.open = Some(Open {
            since: now,
            program,
            is_welcome: false,
            // It greets first.
            unanswered: Some(0),
            waited_since: None,
        });
        self.wait(Timer::Look, LOOK, does);
    }

    fn not_opened(
        &mut self,
        why: Unreached,
        own: OwnHost,
        quits: Quits,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        let error = match why {
            Unreached::NoHost(error) => error,
            Unreached::Stranger => return self.give_up(Trouble::Stranger, quits, does),
            Unreached::Other { program } => {
                self.other = Some(Who::Other);
                let agents = Agents::Running;
                return self.give_up(Trouble::Other { program, agents }, quits, does);
            }
        };
        let Some(attempt) = &mut self.attempt else {
            return;
        };
        let is_late = now.duration_since(attempt.began) > PATIENCE;
        if is_late || (attempt.starts == MOST_STARTS && own.has_failed) {
            does.push(could_not("reach the host", Some(error)));
            return self.give_up(Trouble::NoHost, quits, does);
        }
        if quits == Quits::Ends && !own.runs {
            self.attempt = None;
            return does.push(Effect::QuitOnceGone);
        }
        if self.is_lost && quits != Quits::Ends && own.is_stopped {
            self.attempt = None;
            return does.push(Effect::StopWithHost);
        }
        if !own.runs && attempt.starts < MOST_STARTS {
            attempt.starts += 1;
            does.push(Effect::Launch);
        }
        let pause = attempt.pause;
        attempt.pause = (pause * 2).min(LONGEST_PAUSE);
        self.wait(Timer::Retry, pause, does);
    }

    /// Leaves it to the user, unless they are quitting.
    fn give_up(&mut self, trouble: Trouble, quits: Quits, does: &mut Vec<Effect>) {
        self.attempt = None;
        self.alarms.drop_wait(Timer::Retry);
        does.push(if quits == Quits::Ends {
            Effect::QuitWithoutHost
        } else {
            Effect::Ask(trouble)
        });
    }

    fn heard(
        &mut self,
        what: Heard<ToScreen<Shown>>,
        quits: Quits,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        if ends_silence(&what) {
            self.answered(does);
        }
        match what {
            Heard::Message(message) => self.told(message.into(), quits, does),
            // Any version can read what comes before that.
            Heard::Unreadable if !self.is_welcome() => {
                self.answered(does);
                self.refuse(Agents::Running, quits, does);
            }
            Heard::Unreadable => {
                does.extend([Effect::Send(FromScreen::Lost), Effect::WatchShells]);
            }
            Heard::Unsent => does.push(Effect::Unsent),
            Heard::Part => {}
            Heard::Closed => self.closed(quits, now, does),
        }
    }

    fn told(&mut self, said: Said, quits: Quits, does: &mut Vec<Effect>) {
        match said {
            Said::Greeting { key } => {
                let says = introduction(&self.returns, &self.language, key);
                does.extend(says.map(Effect::Send));
            }
            Said::Ticket(ticket) => self.returns.ticket = Some(ticket),
            Said::Sheets(kept) => self.returns.sheets = kept,
            Said::Welcome { version, host, .. } => {
                self.version = Some(Version::of(&version));
                self.host = host;
                self.is_lost = false;
                if let Some(open) = &mut self.open {
                    open.is_welcome = true;
                }
                self.alarms.drop_wait(Timer::Missing);
                self.state.is_open = true;
                self.state.is_missing = false;
                does.extend([
                    Effect::Note(Entry::Host { is: "connected" }),
                    Effect::Show(self.state),
                    Effect::WatchShells,
                    Effect::Greeted,
                ]);
            }
            Said::OtherVersion { version, working } => {
                let version = Version::of(&version);
                does.push(Effect::Note(Entry::OtherHost { version }));
                self.refuse(Agents::Working(working), quits, does);
            }
            Said::Rest(message) => does.push(Effect::Pass(message)),
        }
    }

    /// The host is of another version, and takes nothing.
    fn refuse(&mut self, agents: Agents, quits: Quits, does: &mut Vec<Effect>) {
        let Some(open) = self.let_go() else {
            return;
        };
        does.push(Effect::Close);
        if quits == Quits::Ends {
            // The user agreed to end what works.
            return does.extend([Effect::End(Who::Last), Effect::QuitOnceGone]);
        }
        self.other = Some(Who::Last);
        let trouble = Trouble::Other {
            program: open.program,
            agents,
        };
        self.give_up(trouble, quits, does);
    }

    fn closed(&mut self, quits: Quits, now: Instant, does: &mut Vec<Effect>) {
        let Some(open) = self.let_go() else {
            return;
        };
        does.push(Effect::Close);
        self.is_lost |= open.is_welcome;
        match quits {
            Quits::Leaves => return,
            Quits::Ends => return does.push(Effect::QuitOnceGone),
            Quits::No | Quits::Begins => {}
        }
        does.push(Effect::Note(Entry::Host { is: "lost" }));
        self.show_closed(does);
        does.push(Effect::LoseShells);
        let is_steady = now.duration_since(open.since) > STEADY;
        self.failures = if is_steady { 1 } else { self.failures + 1 };
        if self.failures >= MOST_FAILURES {
            self.failures = 0;
            self.give_up(Trouble::NoHost, quits, does);
        } else {
            self.begin(now, does);
        }
    }

    fn let_go(&mut self) -> Option<Open> {
        self.alarms.drop_wait(Timer::Look);
        self.alarms.drop_wait(Timer::Ask);
        self.open.take()
    }

    fn show_closed(&mut self, does: &mut Vec<Effect>) {
        self.state.is_open = false;
        does.push(Effect::Show(self.state));
        self.wait(Timer::Missing, MISSING, does);
    }

    fn show_silence(&mut self, silence: Silence, does: &mut Vec<Effect>) {
        if self.state.silence != silence {
            let is = match (self.state.silence, silence) {
                (_, Silence::None) => Some("answering again"),
                (Silence::None, _) => Some("silent"),
                _ => None,
            };
            does.extend(is.map(|is| Effect::Note(Entry::Host { is })));
            self.state.silence = silence;
            does.push(Effect::Show(self.state));
        }
    }

    fn look(
        &mut self,
        own: OwnHost,
        user: User,
        quits: Quits,
        now: Instant,
        does: &mut Vec<Effect>,
    ) {
        let Some(open) = &mut self.open else {
            return;
        };
        let Some(unanswered) = &mut open.unanswered else {
            return self.wait(Timer::Ask, REST, does);
        };
        // While it waits for its agents, for an update, the script tells the user.
        if !own.is_updated {
            *unanswered += 1;
        }
        let (unanswered, waited_since) = (*unanswered, open.waited_since);
        self.wait(Timer::Look, LOOK, does);
        if unanswered < LATE {
            return;
        }
        let silence = if waited_since.is_some() {
            Silence::Endless
        } else {
            Silence::Late
        };
        self.show_silence(silence, does);
        let asks = match waited_since {
            None => unanswered >= SILENT,
            Some(since) => !user.has_session && unanswered >= since + AGAIN,
        };
        let types = user
            .typed_at
            .is_some_and(|at| now.duration_since(at) < TYPING);
        if asks && !types {
            Self::ask_about_silence(own, user, quits, does);
        }
    }

    /// Does nothing while it would be in the way.
    fn ask_about_silence(own: OwnHost, user: User, quits: Quits, does: &mut Vec<Effect>) {
        if quits == Quits::No && !user.is_busy {
            let is_shared = own.is_shared;
            does.push(Effect::AskAboutSilence { is_shared });
        }
    }

    fn answered(&mut self, does: &mut Vec<Effect>) {
        if let Some(open) = &mut self.open {
            open.unanswered = None;
            open.waited_since = None;
        }
        self.show_silence(Silence::None, does);
        does.push(Effect::EndAskingAboutSilence);
    }

    /// Ends a host that does not answer, and starts another.
    fn restart(&mut self, own: OwnHost, quits: Quits, now: Instant, does: &mut Vec<Effect>) {
        // What it says from now on is not heard: that it was stopped would quit the app.
        self.let_go();
        does.push(Effect::Close);
        self.state.silence = Silence::None;
        self.show_closed(does);
        does.push(Effect::Note(Entry::Host {
            is: "ended as it is silent",
        }));
        does.push(Effect::End(Who::Last));
        self.await_end(Who::Last, true, now);
        self.look_at_end(own, quits, now, does);
    }

    fn await_end(&mut self, who: Who, is_silent: bool, now: Instant) {
        self.ending = Some(Ending {
            who,
            is_silent,
            since: now,
            is_killed: false,
        });
    }

    fn look_at_end(&mut self, own: OwnHost, quits: Quits, now: Instant, does: &mut Vec<Effect>) {
        let Some(ending) = &mut self.ending else {
            return;
        };
        let runs = ending.who.runs(own);
        if ending.is_silent && quits == Quits::Leaves {
            self.ending = None;
            return;
        }
        if !runs {
            self.ending = None;
            return self.connect(now, does);
        }
        let patience = if ending.is_silent {
            SILENT_PATIENCE
        } else {
            OTHER_PATIENCE
        };
        let waited = now.duration_since(ending.since);
        if ending.is_killed && waited > patience + KILL_PATIENCE {
            return self.is_stuck(quits, does);
        }
        if !ending.is_killed && waited > patience {
            ending.is_killed = true;
            does.push(Effect::Kill(ending.who));
        }
        self.wait(Timer::End, LONGEST_PAUSE, does);
    }

    fn not_killed(&mut self, own: OwnHost, quits: Quits, does: &mut Vec<Effect>) {
        let ending = self.ending.as_ref();
        // It may have ended just now.
        if ending.is_some_and(|ending| ending.who.runs(own)) {
            self.is_stuck(quits, does);
        }
    }

    fn is_stuck(&mut self, quits: Quits, does: &mut Vec<Effect>) {
        self.alarms.drop_wait(Timer::End);
        let Some(ending) = self.ending.take() else {
            return;
        };
        does.push(could_not("end a host", None));
        let trouble = if ending.is_silent {
            Trouble::Stuck
        } else {
            Trouble::OtherStuck(ending.who)
        };
        self.give_up(trouble, quits, does);
    }
}

/// What the last host told for the next connection.
#[derive(Default)]
pub(crate) struct Returns {
    /// For the screen that the host keeps for a while if the connection breaks off.
    pub(crate) ticket: Option<String>,
    /// For a host that does not know the screen.
    pub(crate) sheets: Option<String>,
}

/// What a host is told once it has greeted.
pub(crate) fn introduction(
    returns: &Returns,
    language: &str,
    key: String,
) -> impl Iterator<Item = FromScreen> {
    let Returns { ticket, sheets } = returns;
    let ticket = ticket.clone().map(|ticket| FromScreen::Return { ticket });
    let sheets = sheets.clone().map(|kept| FromScreen::Reopen { kept });
    let hello = FromScreen::Hello {
        speaks: Speaks::own(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        language: language.to_owned(),
        key,
    };
    ticket.into_iter().chain(sheets).chain([hello])
}

/// Whether the main thread of the host said something, or nobody is left to wait for.
pub(crate) fn ends_silence(what: &Heard<ToScreen<Shown>>) -> bool {
    match what {
        // Shells and pictures have threads of their own, and what is unreadable may have been of one.
        // `Unsent` is of this side.
        Heard::Message(ToScreen::Shell { .. } | ToScreen::Picture { .. })
        | Heard::Unreadable
        | Heard::Unsent => false,
        Heard::Message(_) | Heard::Part | Heard::Closed => true,
    }
}

fn could_not(what: &'static str, fault: Option<Fault>) -> Effect {
    Effect::Note(Entry::CouldNot { what, fault })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use redshift_protocol::message::FromShell;

    use super::*;

    const START: u64 = 1_000;

    fn gone() -> Fault {
        Fault::from(&std::io::Error::from(std::io::ErrorKind::NotFound))
    }

    /// A connection with what is around it, whose clock only goes on when it is told to.
    struct Trial {
        connection: Connection,
        now: Instant,
        own: OwnHost,
        user: User,
        quits: Quits,
        /// The last wait for each.
        waits: HashMap<Timer, (Alarm, Instant)>,
        notes: Vec<String>,
    }

    impl Trial {
        fn new() -> Self {
            Self {
                connection: Connection::new("ja"),
                now: Instant::now() + Duration::from_secs(START),
                own: OwnHost::default(),
                user: User {
                    has_session: true,
                    ..User::default()
                },
                quits: Quits::No,
                waits: HashMap::new(),
                notes: Vec::new(),
            }
        }

        /// What is done, in short. Waits are only noted.
        fn on(&mut self, event: Event) -> Vec<String> {
            let mut done = Vec::new();
            for effect in self.connection.on(event, self.quits, self.now) {
                if let Effect::Wait { alarm, after } = &effect {
                    self.waits.insert(alarm.timer, (*alarm, self.now + *after));
                } else if let Effect::Note(entry) = effect {
                    self.notes.push(entry.to_string());
                } else {
                    done.push(brief(&effect));
                }
            }
            done
        }

        /// The next wait is over, if it is for `timer`.
        fn pass(&mut self, timer: Timer) -> Vec<String> {
            let (alarm, at) = self.waits.remove(&timer).expect("a wait");
            self.now = self.now.max(at);
            let (own, user) = (self.own, self.user);
            self.on(Event::Time { alarm, own, user })
        }

        fn opened(&mut self) -> Vec<String> {
            let number = self.connection.number;
            let program = "/A.app/Contents/MacOS/redshift".into();
            self.on(Event::Opened { number, program })
        }

        fn not_opened(&mut self, why: Unreached) -> Vec<String> {
            let (number, own) = (self.connection.number, self.own);
            self.on(Event::NotOpened { number, why, own })
        }

        fn no_host(&mut self) -> Vec<String> {
            self.not_opened(Unreached::NoHost(gone()))
        }

        fn hear(&mut self, what: Heard<ToScreen<Shown>>) -> Vec<String> {
            let number = self.connection.number;
            self.on(Event::Heard { number, what })
        }

        fn say(&mut self, message: ToScreen<Shown>) -> Vec<String> {
            self.hear(Heard::Message(message))
        }

        /// A host that runs has let the app in.
        fn connected() -> Self {
            let mut trial = Self::new();
            trial.on(Event::Connects);
            trial.own.runs = true;
            trial.come_in();
            trial
        }

        fn come_in(&mut self) {
            self.opened();
            self.say(ToScreen::Greet { key: "k".into() });
            self.say(welcome(Speaks::own()));
            assert!(self.connection.is_welcome());
        }

        /// The host was asked, and there were `count` looks since. What the last did.
        fn silent_for(&mut self, count: u32) -> Vec<String> {
            assert_eq!(self.pass(Timer::Look), [""; 0]);
            assert_eq!(self.pass(Timer::Ask), ["send Ping"]);
            (0..count)
                .map(|_| self.pass(Timer::Look))
                .last()
                .expect("a look")
        }
    }

    /// Of a build with other messages.
    fn another() -> Speaks {
        Speaks {
            shape: "another".into(),
            ..Speaks::own()
        }
    }

    fn welcome(speaks: Speaks) -> ToScreen<Shown> {
        ToScreen::Welcome {
            speaks,
            version: "1.2.3".into(),
            working: 2,
            machine: None,
            host: None,
            now: None,
        }
    }

    fn brief(effect: &Effect) -> String {
        match effect {
            Effect::Open { .. } => "open".into(),
            Effect::Send(FromScreen::Hello { language, key, .. }) => {
                format!("send Hello {language} {key}")
            }
            Effect::Send(message) => format!("send {message:?}"),
            Effect::Show(state) => {
                let missing = if state.is_missing { " missing" } else { "" };
                let open = if state.is_open { "open" } else { "closed" };
                format!("show {open}{missing} {:?}", state.silence)
            }
            Effect::Ask(Trouble::Other { agents, .. }) => format!("ask Other {agents:?}"),
            other => format!("{other:?}"),
        }
    }

    const LOST: [&str; 4] = ["Close", "show closed None", "LoseShells", "open"];

    #[test]
    fn a_host_that_is_there_lets_the_app_in() {
        let mut trial = Trial::new();
        assert_eq!(trial.on(Event::Connects), ["open"]);
        assert_eq!(trial.opened(), [""; 0]);
        assert!(trial.connection.is_open() && !trial.connection.is_welcome());
        let greet = ToScreen::Greet { key: "k".into() };
        assert_eq!(
            trial.say(greet),
            ["EndAskingAboutSilence", "send Hello ja k"]
        );
        let said = trial.say(welcome(Speaks::own()));
        let expected = [
            "EndAskingAboutSilence",
            "show open None",
            "WatchShells",
            "Greeted",
        ];
        assert_eq!(said, expected);
        assert!(trial.connection.is_welcome());
    }

    #[test]
    fn a_host_is_started_once_and_waited_for() {
        let mut trial = Trial::new();
        trial.on(Event::Connects);
        assert_eq!(trial.no_host(), ["Launch"]);
        trial.own.runs = true;
        let mut pauses = Vec::new();
        for _ in 0..8 {
            let before = trial.now;
            assert_eq!(trial.pass(Timer::Retry), ["open"]);
            pauses.push((trial.now - before).as_millis());
            assert_eq!(trial.no_host(), [""; 0]);
        }
        assert_eq!(pauses, [10, 20, 40, 80, 160, 320, 500, 500]);
        trial.pass(Timer::Retry);
        trial.come_in();
    }

    #[test]
    fn a_host_that_does_not_start_is_told_of() {
        let mut trial = Trial::new();
        trial.on(Event::Connects);
        assert_eq!(trial.no_host(), ["Launch"]);
        trial.own.has_failed = true;
        trial.pass(Timer::Retry);
        assert_eq!(trial.no_host(), ["Launch"]);
        trial.pass(Timer::Retry);
        assert_eq!(trial.no_host(), ["Ask(NoHost)"]);
        // The user tries again.
        assert_eq!(trial.on(Event::Connects), ["open"]);
        assert_eq!(trial.no_host(), ["Launch"]);
        assert_eq!(trial.on(Event::NotLaunched(gone())), ["Ask(NoHost)"]);
        assert_eq!(trial.pass(Timer::Retry), [""; 0], "nobody waits any more");
    }

    #[test]
    fn a_host_that_lets_nobody_in_is_told_of_after_a_while() {
        let mut trial = Trial::new();
        trial.on(Event::Connects);
        trial.own.runs = true;
        let begun = trial.now;
        let told = (0..100).find_map(|_| {
            let did = trial.no_host();
            if did.is_empty() {
                trial.pass(Timer::Retry);
            }
            (!did.is_empty()).then_some(did)
        });
        assert_eq!(told.expect("an end"), ["Ask(NoHost)"]);
        let waited = trial.now - begun;
        assert!(
            waited > PATIENCE && waited <= PATIENCE + LONGEST_PAUSE,
            "{waited:?}"
        );
    }

    #[test]
    fn three_hosts_that_are_gone_at_once_are_enough() {
        let mut trial = Trial::connected();
        for _ in 0..2 {
            assert_eq!(trial.hear(Heard::Closed)[1..], LOST);
            trial.come_in();
        }
        let last = trial.hear(Heard::Closed);
        assert_eq!(last.last().expect("an effect"), "Ask(NoHost)");
        // They count anew once the user tries again.
        trial.on(Event::Connects);
        trial.come_in();
        assert_eq!(trial.hear(Heard::Closed)[1..], LOST);
    }

    #[test]
    fn a_host_that_did_its_work_does_not_count_with_those_before() {
        let mut trial = Trial::connected();
        for _ in 0..5 {
            trial.now += STEADY + Duration::from_secs(1);
            assert_eq!(trial.hear(Heard::Closed)[1..], LOST);
            trial.come_in();
        }
    }

    #[test]
    fn the_user_is_told_of_a_silence_and_then_asked() {
        let mut trial = Trial::connected();
        assert_eq!(trial.silent_for(LATE - 1), [""; 0]);
        assert_eq!(trial.pass(Timer::Look), ["show open Late"]);
        assert!(trial.connection.is_silent());
        for _ in LATE + 1..SILENT {
            assert_eq!(trial.pass(Timer::Look), [""; 0]);
        }
        let asks = ["AskAboutSilence { is_shared: false }"];
        assert_eq!(trial.pass(Timer::Look), asks);
        assert_eq!(trial.on(Event::Waits), ["show open Endless"]);
        for _ in 0..AGAIN * 2 {
            assert_eq!(trial.pass(Timer::Look), [""; 0], "the line is there");
        }
        trial.user.has_session = false;
        assert_eq!(trial.pass(Timer::Look), asks);
        trial.on(Event::Waits);
        for _ in 1..AGAIN {
            assert_eq!(trial.pass(Timer::Look), [""; 0]);
        }
        assert_eq!(trial.pass(Timer::Look), asks);
        assert_eq!(
            trial.say(ToScreen::Pong)[..2],
            ["show open None", "EndAskingAboutSilence"]
        );
    }

    #[test]
    fn the_log_tells_how_it_went_with_the_host() {
        let mut trial = Trial::connected();
        trial.silent_for(SILENT);
        trial.on(Event::Waits);
        trial.say(ToScreen::Pong);
        trial.hear(Heard::Closed);
        trial.on(Event::NotLaunched(gone()));
        let expected = [
            "host is=connected",
            "host is=silent",
            "host is=answering-again",
            "host is=lost",
            "could-not what=start-the-host kind=NotFound",
        ];
        assert_eq!(trial.notes, expected);
    }

    #[test]
    fn a_wait_for_an_update_is_no_silence() {
        let mut trial = Trial::connected();
        trial.own.is_updated = true;
        assert_eq!(trial.silent_for(SILENT * 2), [""; 0]);
        assert!(!trial.connection.is_silent());
    }

    #[test]
    fn nobody_is_asked_while_it_would_be_in_the_way() {
        let asks = ["AskAboutSilence { is_shared: true }"];
        let mut trial = Trial::connected();
        trial.own.is_shared = true;
        trial.user.is_busy = true;
        assert_eq!(trial.silent_for(SILENT), [""; 0]);
        trial.user.is_busy = false;
        trial.quits = Quits::Begins;
        assert_eq!(trial.pass(Timer::Look), [""; 0]);
        trial.quits = Quits::No;
        trial.user.typed_at = Some(trial.now);
        assert_eq!(trial.pass(Timer::Look), [""; 0]);
        let (own, user) = (trial.own, trial.user);
        // They asked for it themselves.
        assert_eq!(trial.on(Event::AsksAboutSilence { own, user }), asks);
        assert_eq!(trial.pass(Timer::Look), asks);
    }

    #[test]
    fn an_answer_that_comes_before_the_users_is_the_last_word() {
        let mut trial = Trial::connected();
        trial.silent_for(SILENT);
        trial.say(ToScreen::Pong);
        let (own, user) = (trial.own, trial.user);
        assert_eq!(trial.on(Event::Restarts(own)), [""; 0]);
        assert_eq!(trial.on(Event::Waits), [""; 0]);
        assert_eq!(trial.on(Event::AsksAboutSilence { own, user }), [""; 0]);
        assert_eq!(trial.connection.state().silence, Silence::None);
    }

    #[test]
    fn a_silent_host_is_let_go_of_ended_and_replaced() {
        let mut trial = Trial::connected();
        trial.silent_for(SILENT);
        let ends = ["Close", "show closed None", "End(Last)"];
        assert_eq!(trial.on(Event::Restarts(trial.own)), ends);
        assert_eq!(trial.say(ToScreen::Stopped), [""; 0], "it is not heard");
        assert_eq!(trial.pass(Timer::End), [""; 0]);
        trial.own.runs = false;
        assert_eq!(trial.pass(Timer::End), ["open"]);
        assert_eq!(trial.no_host(), ["Launch"]);
    }

    /// What is done from the end that the user asked for on, and after how long.
    fn until(trial: &mut Trial, what: &str) -> Duration {
        let begun = trial.now;
        for _ in 0..1_000 {
            if trial.pass(Timer::End).iter().any(|done| done == what) {
                return trial.now - begun;
            }
        }
        panic!("never {what}");
    }

    #[test]
    fn a_silent_host_that_does_not_end_is_killed_and_then_told_of() {
        let mut trial = Trial::connected();
        trial.silent_for(SILENT);
        trial.on(Event::Restarts(trial.own));
        let to_kill = until(&mut trial, "Kill(Last)");
        assert_eq!(to_kill, SILENT_PATIENCE + LONGEST_PAUSE);
        let to_tell = until(&mut trial, "Ask(Stuck)");
        assert_eq!(
            to_kill + to_tell,
            SILENT_PATIENCE + KILL_PATIENCE + LONGEST_PAUSE
        );
        assert!(!trial.waits.contains_key(&Timer::End));
    }

    #[test]
    fn a_silent_host_that_cannot_be_killed_is_told_of_at_once() {
        let mut trial = Trial::connected();
        trial.silent_for(SILENT);
        trial.on(Event::Restarts(trial.own));
        until(&mut trial, "Kill(Last)");
        let gone = OwnHost::default();
        assert_eq!(
            trial.on(Event::NotKilled(gone)),
            [""; 0],
            "it ended just now"
        );
        assert_eq!(trial.on(Event::NotKilled(trial.own)), ["Ask(Stuck)"]);
        assert_eq!(trial.pass(Timer::End), [""; 0]);
    }

    #[test]
    fn a_host_of_another_version_is_ended_only_if_the_user_agrees() {
        let mut trial = Trial::new();
        trial.own.runs = true;
        trial.on(Event::Connects);
        trial.opened();
        let refused = trial.say(welcome(another()));
        let asks = ["EndAskingAboutSilence", "Close", "ask Other Working(2)"];
        assert_eq!(refused, asks);
        assert!(!trial.connection.is_open());
        assert_eq!(trial.on(Event::Replaces(trial.own)), ["End(Last)"]);
        assert_eq!(
            until(&mut trial, "Kill(Last)"),
            OTHER_PATIENCE + LONGEST_PAUSE
        );
        trial.own.runs = false;
        assert_eq!(trial.pass(Timer::End), ["open"]);
    }

    #[test]
    fn another_host_that_cannot_be_killed_is_told_of() {
        let mut trial = Trial::new();
        trial.own.runs = true;
        trial.on(Event::Connects);
        trial.opened();
        trial.say(welcome(another()));
        trial.on(Event::Replaces(trial.own));
        let to_kill = until(&mut trial, "Kill(Last)");
        let to_tell = until(&mut trial, "Ask(OtherStuck(Last))");
        assert_eq!(
            to_kill + to_tell,
            OTHER_PATIENCE + KILL_PATIENCE + LONGEST_PAUSE
        );
        assert!(!trial.waits.contains_key(&Timer::End));
        // Trying again leads back to the question about it.
        assert_eq!(trial.on(Event::Connects), ["open"]);
    }

    #[test]
    fn another_host_that_is_not_the_same_process_any_more_is_told_of_at_once() {
        let mut trial = Trial::new();
        trial.on(Event::Connects);
        trial.own.other_runs = true;
        trial.not_opened(Unreached::Other {
            program: "/B.app/Contents/MacOS/redshift".into(),
        });
        trial.on(Event::Replaces(trial.own));
        until(&mut trial, "Kill(Other)");
        assert_eq!(
            trial.on(Event::NotKilled(trial.own)),
            ["Ask(OtherStuck(Other))"]
        );
        assert_eq!(trial.pass(Timer::End), [""; 0]);
    }

    #[test]
    fn a_host_of_another_build_cannot_say_what_works_there() {
        let mut trial = Trial::new();
        trial.on(Event::Connects);
        trial.own.other_runs = true;
        let other = Unreached::Other {
            program: "/B.app/Contents/MacOS/redshift".into(),
        };
        assert_eq!(trial.not_opened(other), ["ask Other Running"]);
        assert_eq!(trial.on(Event::Replaces(trial.own)), ["End(Other)"]);
        trial.own.other_runs = false;
        assert_eq!(trial.pass(Timer::End), ["open"]);
        assert_eq!(trial.on(Event::Replaces(trial.own)), [""; 0], "only once");
    }

    #[test]
    fn something_else_in_the_place_of_a_host_is_never_ended() {
        let mut trial = Trial::new();
        trial.on(Event::Connects);
        assert_eq!(trial.not_opened(Unreached::Stranger), ["Ask(Stranger)"]);
        assert_eq!(trial.on(Event::Replaces(trial.own)), [""; 0]);
    }

    #[test]
    fn the_ticket_goes_before_the_hello_of_the_next_connection() {
        let mut trial = Trial::connected();
        trial.say(ToScreen::Ticket { ticket: "t".into() });
        trial.hear(Heard::Closed);
        trial.opened();
        let said = trial.say(ToScreen::Greet { key: "l".into() });
        assert_eq!(
            said[1..],
            [r#"send Return { ticket: "t" }"#, "send Hello ja l"]
        );
    }

    #[test]
    fn the_sheets_that_are_open_go_to_the_next_host() {
        let mut trial = Trial::connected();
        for (kept, returns) in [(Some("s"), true), (None, false)] {
            let kept = kept.map(str::to_owned);
            trial.say(ToScreen::Sheets { kept });
            trial.hear(Heard::Closed);
            trial.opened();
            let said = trial.say(ToScreen::Greet { key: "l".into() });
            let has = said.iter().any(|it| it.contains("Reopen"));
            assert_eq!(has, returns, "{said:?}");
            assert!(said.last().unwrap().contains("Hello"), "{said:?}");
        }
    }

    #[test]
    fn what_a_connection_before_says_is_not_heard() {
        let mut trial = Trial::connected();
        let before = trial.connection.number;
        trial.hear(Heard::Closed);
        trial.come_in();
        for what in [Heard::Closed, Heard::Message(ToScreen::Stopped)] {
            let number = before;
            assert_eq!(trial.on(Event::Heard { number, what }), [""; 0]);
        }
        assert!(trial.connection.is_welcome());
    }

    #[test]
    fn the_window_says_that_it_connects_only_after_a_while() {
        let mut trial = Trial::connected();
        trial.hear(Heard::Closed);
        trial.now += MISSING / 2;
        trial.come_in();
        assert_eq!(trial.pass(Timer::Missing), [""; 0]);
        trial.hear(Heard::Closed);
        assert_eq!(trial.pass(Timer::Missing), ["show closed missing None"]);
        trial.come_in();
        assert!(!trial.connection.state().is_missing);
    }

    #[test]
    fn what_cannot_be_read_is_asked_for_again() {
        let mut trial = Trial::connected();
        assert_eq!(trial.hear(Heard::Unreadable), ["send Lost", "WatchShells"]);
        assert_eq!(trial.hear(Heard::Unsent), ["Unsent"]);
    }

    /// All versions can read what comes until then.
    #[test]
    fn a_host_that_cannot_be_read_before_it_lets_the_app_in_is_another() {
        let mut trial = Trial::new();
        trial.on(Event::Connects);
        trial.own.runs = true;
        trial.opened();
        for _ in 0..LATE {
            trial.pass(Timer::Look);
        }
        assert_eq!(trial.connection.state().silence, Silence::Late);
        let refused = [
            "show closed None",
            "EndAskingAboutSilence",
            "Close",
            "ask Other Running",
        ];
        assert_eq!(trial.hear(Heard::Unreadable), refused);
        assert_eq!(trial.hear(Heard::Unreadable), [""; 0], "it is let go of");
        assert_eq!(trial.on(Event::Replaces(trial.own)), ["End(Last)"]);

        let mut trial = Trial::new();
        trial.on(Event::Connects);
        trial.opened();
        trial.quits = Quits::Ends;
        assert_eq!(
            trial.hear(Heard::Unreadable)[1..],
            ["Close", "End(Last)", "QuitOnceGone"]
        );
    }

    #[test]
    fn a_host_that_the_user_stopped_is_not_started_again() {
        let mut trial = Trial::connected();
        trial.hear(Heard::Closed);
        trial.own = OwnHost {
            is_stopped: true,
            ..OwnHost::default()
        };
        assert_eq!(trial.no_host(), ["StopWithHost"]);
        // An app that the user opens starts one in any case.
        let mut trial = Trial::new();
        trial.own.is_stopped = true;
        trial.on(Event::Connects);
        assert_eq!(trial.no_host(), ["Launch"]);
    }

    #[test]
    fn an_app_that_quits_starts_nothing_and_asks_nothing() {
        let mut trial = Trial::connected();
        trial.quits = Quits::Ends;
        assert_eq!(
            trial.hear(Heard::Closed)[1..],
            ["Close", "QuitOnceGone"],
            "with a connection"
        );

        let mut trial = Trial::connected();
        trial.hear(Heard::Closed);
        trial.quits = Quits::Ends;
        trial.own.runs = false;
        assert_eq!(trial.no_host(), ["QuitOnceGone"], "without one");

        let mut trial = Trial::new();
        trial.on(Event::Connects);
        trial.opened();
        trial.quits = Quits::Ends;
        assert_eq!(
            trial.say(welcome(another()))[1..],
            ["Close", "End(Last)", "QuitOnceGone"],
            "the user agreed to end what works"
        );

        let mut trial = Trial::new();
        trial.on(Event::Connects);
        trial.quits = Quits::Ends;
        assert_eq!(trial.not_opened(Unreached::Stranger), ["QuitWithoutHost"]);

        let mut trial = Trial::connected();
        trial.quits = Quits::Leaves;
        assert_eq!(trial.hear(Heard::Closed)[1..], ["Close"]);
    }

    /// The host may still let the app in, and hears then that it is to end.
    #[test]
    fn an_app_that_quits_goes_on_connecting_to_a_host_that_runs() {
        let mut trial = Trial::connected();
        trial.hear(Heard::Closed);
        trial.quits = Quits::Ends;
        assert_eq!(trial.no_host(), [""; 0]);
        assert_eq!(trial.pass(Timer::Retry), ["open"]);
        trial.come_in();
    }

    #[test]
    fn an_app_that_leaves_waits_for_no_silent_host() {
        let mut trial = Trial::connected();
        trial.silent_for(SILENT);
        trial.on(Event::Restarts(trial.own));
        trial.quits = Quits::Leaves;
        trial.own.runs = false;
        assert_eq!(trial.pass(Timer::End), [""; 0]);
        assert!(!trial.waits.contains_key(&Timer::End));
    }

    #[test]
    fn what_is_not_for_the_connection_goes_on() {
        let mut trial = Trial::connected();
        let said = trial.say(ToScreen::Kept {
            revision: "r".into(),
        });
        assert_eq!(said[1..], [r#"Pass(Kept { revision: "r" })"#]);
    }

    #[test]
    fn quitting_says_what_the_connection_has_to_know() {
        let mut quitting = Quitting::default();
        assert_eq!(Quits::from(&quitting), Quits::No);
        quitting.host_stopped();
        assert_eq!(Quits::from(&quitting), Quits::Leaves);
        let mut quitting = Quitting::default();
        quitting.asked(true, &redshift_protocol::message::Work::default());
        assert_eq!(Quits::from(&quitting), Quits::Begins, "the host goes on");
        let mut quitting = Quitting::default();
        quitting.asked(false, &redshift_protocol::message::Work::default());
        assert_eq!(Quits::from(&quitting), Quits::Ends);
    }

    #[test]
    fn only_the_main_thread_of_the_host_ends_a_silence() {
        let shell = ToScreen::Shell {
            shell: "s".into(),
            what: FromShell::Fitted {
                number: 1,
                is_done: true,
            },
        };
        let picture = ToScreen::Picture {
            path: "a".into(),
            data: None,
        };
        for what in [
            Heard::Message(shell),
            Heard::Message(picture),
            Heard::Unreadable,
            Heard::Unsent,
        ] {
            assert!(!ends_silence(&what), "{what:?}");
        }
        for what in [
            Heard::Message(ToScreen::Pong),
            Heard::Message(ToScreen::Kept {
                revision: "r".into(),
            }),
            Heard::Part,
            Heard::Closed,
        ] {
            assert!(ends_silence(&what), "{what:?}");
        }
    }
}
