// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The other machines: which there are, how one is added, and how the app comes to the host of each
//! and stays with it. As the rest here it opens nothing and reads no clock.

use std::time::{Duration, Instant};

use redshift_core::log::Entry as Note;
use redshift_core::text::visible;
use redshift_protocol::contract::MachineStep;
use redshift_protocol::link::Heard;
use redshift_protocol::machines::Machine;
use redshift_protocol::message::{FromScreen, Shown, ToScreen};
use redshift_protocol::opening::Standing;

use crate::alarms::{self, Alarms};
use crate::connection::Returns;
use crate::connection::{Said, Silence, State, ends_silence, introduction};

/// After a connection that had lasted.
const FIRST_PAUSE: Duration = Duration::from_millis(250);
/// After the first failure. Each pause is twice the one before.
const PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(300);
/// A connection that lasted as long makes up for the failures before.
const STEADY: Duration = Duration::from_secs(30);
/// Failures that may each have shown the user a dialog of what keeps their keys.
const MOST_UNCLEAR: u32 = 5;
/// From an attempt until another is made because the user comes back to the app.
const RECENT: Duration = Duration::from_secs(30);

/// Between two looks whether the host has answered.
const LOOK: Duration = Duration::from_secs(1);
/// From an answer until the host is asked again.
const REST: Duration = Duration::from_secs(4);
/// Looks without an answer until that shows, and until the connection is given up.
const LATE: u32 = 4;
const SILENT: u32 = 15;

/// Characters of the name of a machine.
const LONGEST_NAME: usize = 64;
/// Bytes of what a host is known by.
const LONGEST_ID: usize = 64;

mod shown;

/// Why there is no connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// It is not an address.
    NoDestination,
    /// It is in the list already.
    Listed,
    /// It is the one that is called this [`Machine::id`] in the list, by another address.
    Twin(String),
    UnknownKey,
    ChangedKey,
    RevokedKey,
    NoSuchName,
    /// It is off, asleep, or in another network.
    NoAnswer,
    /// Remote Login is off there.
    NotListening,
    /// It does not take the user's keys.
    NotLetIn,
    /// The last that `ssh` said, with what would not show written out.
    Other(String),
    NoRedshift,
    /// What runs there did not answer as Redshift does.
    NoLine,
    Told(Standing),
    OtherVersion,
    Late,
    /// A file of keys cannot be used.
    Keys,
    /// Something failed on this machine.
    Here,
    /// The connection ended, or the host did not answer any more.
    Lost,
}

/// What follows a failure by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Again,
    /// As [`Self::Again`], but not for ever.
    Unclear,
    /// Somebody has to do something first.
    Nothing,
}

impl Why {
    fn next(&self) -> Next {
        match self {
            Self::NoSuchName
            | Self::NoAnswer
            | Self::NotListening
            | Self::Told(Standing::Silent | Standing::Starting | Standing::Absent)
            | Self::Lost => Next::Again,
            // `ssh` may have waited for the user to let it use a key.
            Self::Other(_) | Self::Late | Self::Here => Next::Unclear,
            _ => Next::Nothing,
        }
    }

    /// `ssh` was let in, so it is the machine whose key is known.
    fn is_from_there(&self) -> bool {
        matches!(
            self,
            Self::NoRedshift | Self::NoLine | Self::Told(_) | Self::OtherVersion
        )
    }

    /// The key is to be looked at.
    fn is_doubt(&self) -> bool {
        matches!(self, Self::ChangedKey | Self::UnknownKey)
    }

    /// The machine can be used once somebody did something about it.
    fn can_be_mended(&self) -> bool {
        !matches!(
            self,
            Self::NoDestination
                | Self::Listed
                | Self::Twin(_)
                | Self::UnknownKey
                | Self::ChangedKey
                | Self::RevokedKey
                | Self::Keys
                | Self::Told(Standing::FromHost | Standing::SameMachine | Standing::NotRemote)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Timer {
    Retry,
    Look,
    Ask,
}

/// For which machine, too.
pub type Alarm = alarms::Alarm<(u64, Timer)>;

/// Why it may be worth to try again before the time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// The user came back to the app.
    Returned,
    /// This machine was asleep, or its network is another.
    Changed,
}

#[derive(Debug)]
pub enum Event {
    /// No other app has the same data, so the machines can be connected to. It may come again.
    Begins {
        /// By which the host of this machine is known.
        own: Option<String>,
    },
    Loaded(Vec<Machine>),
    /// The list is there, but cannot be read.
    Unreadable,
    /// The list could be saved, or not.
    Saved(bool),
    /// The user wants to add one. It takes the place of one that is being added.
    Adds {
        destination: String,
    },
    /// The user compared the key that was shown, which is this one.
    Agrees {
        fingerprint: String,
    },
    StopsAdding,
    Removes {
        id: String,
    },
    Renames {
        id: String,
        name: String,
    },
    /// The user wants to know about the key of a machine in the list that is not the known one.
    Checks {
        id: String,
    },
    /// The user compared the key that was shown, which is this one.
    Replaces {
        fingerprint: String,
    },
    StopsChecking,
    /// The user does not want to wait for the next attempt.
    Connects {
        id: String,
    },
    /// The user wants the host to start that was stopped there.
    Starts {
        id: String,
    },
    Wakes(Wake),
    /// Answers [`Order::Connect`]. What the host says comes after it.
    Tried {
        number: u64,
        key_name: Option<String>,
        result: Result<(), Why>,
    },
    /// Answers [`Order::Examine`].
    Examined {
        number: u64,
        result: Result<Found, Why>,
    },
    /// Answers [`Order::Look`] with the fingerprint.
    Looked {
        number: u64,
        result: Result<String, Why>,
    },
    /// Answers [`Order::Remember`].
    Remembered {
        number: u64,
        is_done: bool,
    },
    Heard {
        number: u64,
        what: Heard<ToScreen<Shown>>,
        /// What the clock of this machine showed then, in seconds since 1970.
        at: i64,
    },
    Time(Alarm),
}

/// What only [`Wire`](crate::wire::Wire) can do. All that is answered is so later.
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    /// Answered with [`Event::Loaded`] or [`Event::Unreadable`].
    Load,
    /// Answered with [`Event::Saved`].
    Save(Vec<Machine>),
    Connect {
        number: u64,
        destination: String,
        /// The host is to start, though it was stopped.
        starts: bool,
    },
    /// Looks which key a machine has that is not known.
    Look {
        number: u64,
        destination: String,
    },
    /// Looks which key a machine has now, and which is known.
    Examine {
        number: u64,
        destination: String,
    },
    /// Keeps the key that was looked at under this number, in the place of the known one if that was
    /// looked at too.
    Remember {
        number: u64,
    },
    /// The key of the machine that is called this in files of keys.
    Forget {
        key_name: String,
    },
    Send {
        number: u64,
        message: FromScreen,
    },
    /// Ends what goes on under this number, whatever it is.
    Close {
        number: u64,
    },
    Wait {
        alarm: Alarm,
        after: Duration,
    },
    Note(Note),
}

/// What the host of a machine in the list says that is not about the connection.
#[derive(Debug)]
pub(crate) enum Says {
    /// It let the app in, and knows nothing of what it was told on another connection.
    Welcome {
        /// What its clock shows, in seconds since 1970.
        now: Option<i64>,
    },
    Message(Box<ToScreen<Shown>>),
    /// Something of it could not be read.
    Unreadable,
    /// It was not sent something, as that was too large.
    Unsent,
}

#[derive(Debug)]
pub(crate) struct News {
    /// [`Machine::id`].
    pub(crate) machine: String,
    /// As that of [`Event::Heard`].
    pub(crate) at: i64,
    pub(crate) says: Says,
}

/// How it stands with a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Connecting,
    /// There was a connection, or an attempt that failed.
    Reconnecting,
    Connected,
    /// There is a connection, but the host has not answered for a while.
    Late,
    /// Nothing happens until the user wants it.
    Stopped,
}

/// A machine as the user sees it.
#[derive(Debug, PartialEq, Eq)]
pub struct Seen<'a> {
    pub machine: &'a Machine,
    pub status: Status,
    /// Of the last failure, until there is a connection.
    pub why: Option<&'a Why>,
}

/// How far the machine is that is being added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Connecting,
    /// The user is to compare this fingerprint.
    Asks {
        fingerprint: String,
    },
    Failed(Why),
}

/// What there is to know about a key in doubt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// The fingerprints of the key that is known, if one is, and of the one that the machine has.
    Keys { before: Option<String>, now: String },
    /// Only the user can change what is known. `clears` is the command for it.
    Users { clears: Option<String> },
}

/// How far it is with a key in doubt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Looks,
    Shows(Found),
    Replaces,
    Failed(Why),
}

struct Checked {
    id: String,
    number: u64,
    check: Check,
}

struct Open {
    since: Instant,
    is_welcome: bool,
    /// Looks since the host was asked, unless it has answered.
    unanswered: Option<u32>,
}

enum Phase {
    Tries,
    Open(Open),
    Waits,
    Stopped,
}

/// The way to one machine.
struct Line {
    /// Of the last attempt and its connection. What comes from those before is not for anybody.
    number: u64,
    phase: Phase,
    tried: Instant,
    /// Failures since there was a steady connection.
    failures: u32,
    /// Those of them that are [`Next::Unclear`], since there was any connection.
    unclear: u32,
    was_open: bool,
    why: Option<Why>,
    returns: Returns,
}

struct Entry {
    /// Tells its waits from those of others.
    slot: u64,
    machine: Machine,
    line: Line,
    /// It is being added, and is listed once its host told who it is.
    joins: Option<Joins>,
}

struct Joins {
    /// The user compared its key.
    is_agreed: bool,
}

/// What takes the machine on that is being added once `ssh` is let in.
static CONNECTING: Step = Step::Connecting;

struct Added {
    entry: Entry,
    step: Step,
    /// The user compared its key.
    is_agreed: bool,
}

/// How the list on the disk is. Without it nothing can be added, as that would take its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Awaited,
    Loaded,
    Unreadable,
}

pub struct Machines {
    /// Of the user.
    language: String,
    /// By which the host of this machine is known.
    own: Option<String>,
    has_begun: bool,
    list: List,
    is_unsaved: bool,
    listed: Vec<Entry>,
    added: Option<Added>,
    checked: Option<Checked>,
    /// For [`Self::news`].
    news: Vec<News>,
    last_number: u64,
    last_slot: u64,
    alarms: Alarms<(u64, Timer)>,
}

/// A name that the user or a machine gave, as far as it can be shown in a line.
fn name_to_show(said: &str) -> Option<String> {
    let words: Vec<_> = said.split_whitespace().collect();
    let name = visible(&words.join(" "))
        .chars()
        .take(LONGEST_NAME)
        .collect::<String>();
    (!name.is_empty()).then_some(name)
}

fn pause(failures: u32) -> Duration {
    let doubled = 2u32.saturating_pow(failures.saturating_sub(1));
    PAUSE.saturating_mul(doubled).min(LONGEST_PAUSE)
}

impl Machines {
    pub fn new(language: impl Into<String>) -> Self {
        Self {
            language: language.into(),
            own: None,
            has_begun: false,
            list: List::Awaited,
            is_unsaved: false,
            listed: Vec::new(),
            added: None,
            checked: None,
            news: Vec::new(),
            last_number: 0,
            last_slot: 0,
            alarms: Alarms::new(),
        }
    }

    /// Without one that is being added.
    fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.listed.iter().filter(|entry| entry.joins.is_none())
    }

    pub fn seen(&self) -> impl Iterator<Item = Seen<'_>> {
        self.entries().map(|entry| Seen {
            machine: &entry.machine,
            status: entry.line.status(),
            why: entry.line.why.as_ref(),
        })
    }

    /// Those in the list, each with whether its host is one of its own: two addresses can lead to one,
    /// or to this machine.
    pub(crate) fn with_lists(&self) -> impl Iterator<Item = (&Machine, bool)> + Clone {
        let listed = self.listed.iter().filter(|entry| entry.joins.is_none());
        listed.map(|entry| {
            let is_double = matches!(
                entry.line.why,
                Some(Why::Twin(_) | Why::Told(Standing::SameMachine))
            );
            (&entry.machine, !is_double)
        })
    }

    /// What came since this was asked last. What [`Self::on`] returned goes before the answers.
    pub(crate) fn news(&mut self) -> Vec<News> {
        std::mem::take(&mut self.news)
    }

    fn line_of(&self, id: &str) -> Option<&Line> {
        let line = &self.listed[self.position(id)?].line;
        matches!(&line.phase, Phase::Open(open) if open.is_welcome).then_some(line)
    }

    /// The number of the connection on which the host of that machine takes what it is sent.
    pub(crate) fn connection(&self, id: &str) -> Option<u64> {
        Some(self.line_of(id)?.number)
    }

    /// What the window shows of the connection.
    pub(crate) fn state(&self, id: &str) -> State {
        let line = self.position(id).map(|at| &self.listed[at].line);
        let is_open = self.line_of(id).is_some();
        // The first attempt after a connection broke off follows at once.
        let may_come =
            line.is_some_and(|line| line.failures <= 1 && !matches!(line.phase, Phase::Stopped));
        State {
            is_open,
            is_missing: !is_open && !may_come,
            silence: Silence::None,
        }
    }

    pub fn adding(&self) -> Option<(&Machine, &Step)> {
        let joins = || self.listed.iter().find(|entry| entry.joins.is_some());
        match &self.added {
            Some(added) => Some((&added.entry.machine, &added.step)),
            None => joins().map(|entry| (&entry.machine, &CONNECTING)),
        }
    }

    pub fn list(&self) -> List {
        self.list
    }

    /// Whether the last change of the list is not on the disk.
    pub fn is_unsaved(&self) -> bool {
        self.is_unsaved
    }

    /// What is to be done, in this order.
    pub fn on(&mut self, event: Event, now: Instant) -> Vec<Order> {
        let mut orders = Vec::new();
        let does = &mut orders;
        match event {
            Event::Begins { own } => {
                self.own = own;
                if !std::mem::replace(&mut self.has_begun, true) {
                    does.push(Order::Load);
                }
            }
            Event::Loaded(machines) => self.loaded(machines, now, does),
            Event::Unreadable => self.list = List::Unreadable,
            Event::Saved(is_saved) => self.is_unsaved = !is_saved,
            Event::Adds { destination } => self.add(destination.trim(), now, does),
            Event::Agrees { fingerprint } => self.agree(&fingerprint, does),
            Event::StopsAdding => self.stop_adding(does),
            Event::Removes { id } => self.remove(&id, now, does),
            Event::Renames { id, name } => self.rename(&id, &name, does),
            Event::Checks { id } => self.check(&id, does),
            Event::Examined { number, result } => self.examined(number, result, now, does),
            Event::Replaces { fingerprint } => self.replace(&fingerprint, does),
            Event::StopsChecking => self.stop_checking(does),
            Event::Connects { id } => self.connect_now(&id, now, does),
            Event::Starts { id } => self.start(&id, now, does),
            Event::Wakes(wake) => self.wake(wake, now, does),
            Event::Tried {
                number,
                key_name,
                result,
            } => self.tried(number, key_name, result, now, does),
            Event::Looked { number, result } => self.looked(number, result),
            Event::Remembered { number, is_done } => self.remembered(number, is_done, now, does),
            Event::Heard { number, what, at } => self.heard((number, at), what, now, does),
            Event::Time(alarm) => {
                if self.alarms.ends(alarm) {
                    self.time(alarm.timer, now, does);
                }
            }
        }
        orders
    }

    fn entry(&mut self, machine: Machine, now: Instant) -> Entry {
        self.last_slot += 1;
        Entry {
            slot: self.last_slot,
            machine,
            line: Line {
                number: 0,
                phase: Phase::Stopped,
                tried: now,
                failures: 0,
                unclear: 0,
                was_open: false,
                why: None,
                returns: Returns::default(),
            },
            joins: None,
        }
    }

    fn next_number(&mut self) -> u64 {
        self.last_number += 1;
        self.last_number
    }

    fn loaded(&mut self, machines: Vec<Machine>, now: Instant, does: &mut Vec<Order>) {
        self.list = List::Loaded;
        for machine in machines {
            let entry = self.entry(machine, now);
            self.listed.push(entry);
            self.try_to_open(self.listed.len() - 1, now, does);
        }
    }

    fn save(&self, does: &mut Vec<Order>) {
        let machines = self.entries().map(|entry| entry.machine.clone());
        does.push(Order::Save(machines.collect()));
    }

    /// Forgets the key of a machine, unless another in the list is the same one.
    fn forget(&self, key_name: Option<String>, does: &mut Vec<Order>) {
        let is_used = self
            .listed
            .iter()
            .any(|entry| entry.machine.key_name == key_name);
        if let Some(key_name) = key_name
            && !is_used
        {
            does.push(Order::Forget { key_name });
        }
    }

    fn wait(&mut self, slot: u64, timer: Timer, after: Duration, does: &mut Vec<Order>) {
        let alarm = self.alarms.begin((slot, timer));
        does.push(Order::Wait { alarm, after });
    }

    fn drop_waits(&mut self, slot: u64) {
        for timer in [Timer::Retry, Timer::Look, Timer::Ask] {
            self.alarms.drop_wait((slot, timer));
        }
    }

    fn add(&mut self, destination: &str, now: Instant, does: &mut Vec<Order>) {
        if self.list != List::Loaded {
            return;
        }
        self.stop_adding(does);
        let is_listed = self
            .listed
            .iter()
            .any(|entry| entry.machine.destination == destination);
        let entry = self.entry(Machine::new(destination), now);
        let step = if is_listed {
            Step::Failed(Why::Listed)
        } else {
            Step::Connecting
        };
        self.added = Some(Added {
            entry,
            step,
            is_agreed: false,
        });
        if !is_listed {
            self.try_to_add(now, does);
        }
    }

    fn try_to_add(&mut self, now: Instant, does: &mut Vec<Order>) {
        let number = self.next_number();
        if let Some(added) = &mut self.added {
            added.entry.line.begin(number, now);
            does.push(Order::Connect {
                number,
                destination: added.entry.machine.destination.clone(),
                starts: false,
            });
        }
    }

    fn agree(&mut self, seen: &str, does: &mut Vec<Order>) {
        if let Some(added) = &mut self.added
            && matches!(&added.step, Step::Asks { fingerprint } if fingerprint == seen)
        {
            added.step = Step::Connecting;
            added.is_agreed = true;
            does.push(Order::Remember {
                number: added.entry.line.number,
            });
        }
    }

    fn stop_adding(&mut self, does: &mut Vec<Order>) {
        if let Some(at) = self.listed.iter().position(|entry| entry.joins.is_some()) {
            self.stop_joining(at, does);
        }
        let Some(added) = self.added.take() else {
            return;
        };
        if !matches!(added.step, Step::Failed(_)) {
            does.push(Order::Close {
                number: added.entry.line.number,
            });
            if added.is_agreed {
                self.forget(added.entry.machine.key_name, does);
            }
        }
    }

    /// The machine is not to be listed.
    fn stop_joining(&mut self, at: usize, does: &mut Vec<Order>) -> Entry {
        self.close(at, does);
        let mut entry = self.listed.remove(at);
        if entry.joins.take().is_some_and(|joins| joins.is_agreed) {
            self.forget(entry.machine.key_name.take(), does);
        }
        entry
    }

    /// `None` if it is of something that was given up.
    fn adds(&mut self, number: u64) -> Option<&mut Added> {
        let added = self.added.as_mut()?;
        (added.entry.line.number == number && added.step == Step::Connecting).then_some(added)
    }

    fn looked(&mut self, number: u64, result: Result<String, Why>) {
        if let Some(added) = self.adds(number) {
            added.step = match result {
                Ok(fingerprint) => Step::Asks { fingerprint },
                Err(why) => Step::Failed(why),
            };
        }
    }

    fn remembered(&mut self, number: u64, is_done: bool, now: Instant, does: &mut Vec<Order>) {
        if let Some(checked) = self.checks(number, &Check::Replaces) {
            if is_done {
                self.connect_checked(now, does);
            } else {
                checked.check = Check::Failed(Why::Keys);
            }
            return;
        }
        let Some(added) = self.adds(number) else {
            return;
        };
        if is_done {
            self.try_to_add(now, does);
        } else {
            added.step = Step::Failed(Why::Keys);
        }
    }

    fn tried(
        &mut self,
        number: u64,
        key_name: Option<String>,
        result: Result<(), Why>,
        now: Instant,
        does: &mut Vec<Order>,
    ) {
        if self.adds(number).is_some() {
            return self.tried_to_add(key_name, result, now, does);
        }
        let Some(at) = self.find(number) else {
            return;
        };
        match result {
            Ok(()) => {
                let before = self.listed[at].machine.key_name.clone();
                if key_name.is_some() && before != key_name {
                    self.listed[at].machine.key_name = key_name;
                    self.save(does);
                    self.forget(before, does);
                }
                self.opened(at, now, does);
            }
            Err(why) => self.failed(at, why, does),
        }
    }

    fn tried_to_add(
        &mut self,
        key_name: Option<String>,
        result: Result<(), Why>,
        now: Instant,
        does: &mut Vec<Order>,
    ) {
        let Some(mut added) = self.added.take() else {
            return;
        };
        if key_name.is_some() {
            added.entry.machine.key_name = key_name;
        }
        if let Err(why) = &result {
            if *why == Why::UnknownKey && !added.is_agreed {
                let number = self.next_number();
                added.entry.line.number = number;
                does.push(Order::Look {
                    number,
                    destination: added.entry.machine.destination.clone(),
                });
                self.added = Some(added);
                return;
            }
            let is_known = added.is_agreed || why.is_from_there();
            if !is_known || !why.can_be_mended() {
                if added.is_agreed {
                    self.forget(added.entry.machine.key_name.clone(), does);
                }
                added.step = Step::Failed(why.clone());
                self.added = Some(added);
                return;
            }
        }
        let at = self.listed.len();
        let is_agreed = added.is_agreed;
        self.listed.push(added.entry);
        match result {
            Ok(()) => {
                self.listed[at].joins = Some(Joins { is_agreed });
                self.opened(at, now, does);
            }
            Err(why) => {
                self.save(does);
                self.failed(at, why, does);
            }
        }
    }

    fn rename(&mut self, id: &str, name: &str, does: &mut Vec<Order>) {
        if let Some(at) = self.position(id)
            && let Some(name) = name_to_show(name)
            && self.listed[at].machine.name != name
        {
            self.listed[at].machine.name = name;
            self.save(does);
        }
    }

    fn check(&mut self, id: &str, does: &mut Vec<Order>) {
        let Some(at) = self.position(id) else {
            return;
        };
        if self.listed[at].line.step() != Some(MachineStep::Check) {
            return;
        }
        self.stop_checking(does);
        let number = self.next_number();
        self.checked = Some(Checked {
            id: id.to_owned(),
            number,
            check: Check::Looks,
        });
        does.push(Order::Examine {
            number,
            destination: self.listed[at].machine.destination.clone(),
        });
    }

    /// `None` if it is of something that was given up.
    fn checks(&mut self, number: u64, check: &Check) -> Option<&mut Checked> {
        let checked = self.checked.as_mut()?;
        (checked.number == number && checked.check == *check).then_some(checked)
    }

    fn examined(
        &mut self,
        number: u64,
        result: Result<Found, Why>,
        now: Instant,
        does: &mut Vec<Order>,
    ) {
        let Some(checked) = self.checks(number, &Check::Looks) else {
            return;
        };
        checked.check = match result {
            // It is the right one again.
            Ok(Found::Keys {
                before: Some(before),
                now: key,
            }) if before == key => {
                does.push(Order::Close { number });
                return self.connect_checked(now, does);
            }
            Ok(found) => Check::Shows(found),
            Err(why) => Check::Failed(why),
        };
    }

    fn replace(&mut self, seen: &str, does: &mut Vec<Order>) {
        if let Some(checked) = &mut self.checked
            && matches!(&checked.check, Check::Shows(Found::Keys { now, .. }) if now == seen)
        {
            checked.check = Check::Replaces;
            does.push(Order::Remember {
                number: checked.number,
            });
        }
    }

    fn connect_checked(&mut self, now: Instant, does: &mut Vec<Order>) {
        if let Some(checked) = self.checked.take() {
            self.connect_now(&checked.id, now, does);
        }
    }

    fn stop_checking(&mut self, does: &mut Vec<Order>) {
        // A key that the user agreed to is about to be written, and is used then.
        let is_open = |checked: &mut Checked| checked.check != Check::Replaces;
        if let Some(checked) = self.checked.take_if(is_open)
            && !matches!(checked.check, Check::Failed(_))
        {
            does.push(Order::Close {
                number: checked.number,
            });
        }
    }

    fn stop_checking_of(&mut self, id: &str, does: &mut Vec<Order>) {
        if self.checked.as_ref().is_some_and(|it| it.id == id) {
            self.stop_checking(does);
        }
    }

    fn remove(&mut self, id: &str, now: Instant, does: &mut Vec<Order>) {
        let Some(at) = self.position(id) else {
            return;
        };
        self.stop_checking_of(id, does);
        let entry = self.listed.remove(at);
        self.drop_waits(entry.slot);
        if matches!(entry.line.phase, Phase::Tries | Phase::Open(_)) {
            does.push(Order::Close {
                number: entry.line.number,
            });
        }
        self.save(does);
        self.forget(entry.machine.key_name, does);
        self.free_twins(id, None, now, does);
    }

    /// Those that were only left alone because of the machine `id`, which is now known by `host`.
    fn free_twins(&mut self, id: &str, host: Option<&str>, now: Instant, does: &mut Vec<Order>) {
        for at in 0..self.listed.len() {
            let Entry { machine, line, .. } = &self.listed[at];
            let was_twin = matches!(&line.why, Some(Why::Twin(twin)) if twin == id);
            if was_twin && machine.host.as_deref() != host && line.can_connect() {
                self.try_to_open(at, now, does);
            }
        }
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.listed.iter().position(|entry| entry.machine.id == id)
    }

    fn find(&self, number: u64) -> Option<usize> {
        let mut entries = self.listed.iter();
        entries.position(|entry| {
            entry.line.number == number && matches!(entry.line.phase, Phase::Tries | Phase::Open(_))
        })
    }

    fn connect_now(&mut self, id: &str, now: Instant, does: &mut Vec<Order>) {
        let Some(at) = self.position(id) else {
            return;
        };
        if !self.listed[at].line.can_connect() {
            return;
        }
        self.stop_checking_of(id, does);
        let line = &mut self.listed[at].line;
        if matches!(line.phase, Phase::Open(_)) {
            does.push(Order::Close {
                number: line.number,
            });
        }
        (line.failures, line.unclear) = (0, 0);
        self.try_to_open(at, now, does);
    }

    fn start(&mut self, id: &str, now: Instant, does: &mut Vec<Order>) {
        let Some(at) = self.position(id) else {
            return;
        };
        if self.listed[at].line.step() == Some(MachineStep::Start) {
            self.open(at, true, now, does);
        }
    }

    fn try_to_open(&mut self, at: usize, now: Instant, does: &mut Vec<Order>) {
        self.open(at, false, now, does);
    }

    fn open(&mut self, at: usize, starts: bool, now: Instant, does: &mut Vec<Order>) {
        let number = self.next_number();
        let entry = &mut self.listed[at];
        entry.line.begin(number, now);
        does.push(Order::Connect {
            number,
            destination: entry.machine.destination.clone(),
            starts,
        });
        let slot = entry.slot;
        self.drop_waits(slot);
    }

    fn opened(&mut self, at: usize, now: Instant, does: &mut Vec<Order>) {
        let entry = &mut self.listed[at];
        entry.line.phase = Phase::Open(Open {
            since: now,
            is_welcome: false,
            // It greets first.
            unanswered: Some(0),
        });
        let slot = entry.slot;
        self.wait(slot, Timer::Look, LOOK, does);
    }

    fn failed(&mut self, at: usize, why: Why, does: &mut Vec<Order>) {
        let line = &mut self.listed[at].line;
        let next = why.next();
        line.why = Some(why);
        line.failures += 1;
        line.unclear += u32::from(next == Next::Unclear);
        if next == Next::Nothing || line.unclear >= MOST_UNCLEAR {
            line.phase = Phase::Stopped;
        } else {
            let after = pause(line.failures);
            self.retry(at, after, does);
        }
    }

    fn retry(&mut self, at: usize, after: Duration, does: &mut Vec<Order>) {
        let entry = &mut self.listed[at];
        entry.line.phase = Phase::Waits;
        let slot = entry.slot;
        self.wait(slot, Timer::Retry, after, does);
    }

    /// Closes the connection, if there is one.
    fn close(&mut self, at: usize, does: &mut Vec<Order>) -> Option<Open> {
        let entry = &mut self.listed[at];
        let Phase::Open(open) = std::mem::replace(&mut entry.line.phase, Phase::Stopped) else {
            return None;
        };
        does.push(Order::Close {
            number: entry.line.number,
        });
        let slot = entry.slot;
        self.drop_waits(slot);
        Some(open)
    }

    fn lost(&mut self, at: usize, now: Instant, does: &mut Vec<Order>) {
        let Some(open) = self.close(at, does) else {
            return;
        };
        does.push(Order::Note(Note::CouldNot {
            what: "keep the connection with another machine",
            fault: None,
        }));
        self.enlist(at, does);
        let line = &mut self.listed[at].line;
        line.why = Some(Why::Lost);
        if now.duration_since(open.since) >= STEADY {
            line.failures = 0;
        }
        let after = if line.failures == 0 {
            FIRST_PAUSE
        } else {
            pause(line.failures + 1)
        };
        line.failures += 1;
        self.retry(at, after, does);
    }

    /// Nothing that the app could do by itself would change that.
    fn refused(&mut self, at: usize, why: Why, does: &mut Vec<Order>) {
        if self.close(at, does).is_some() {
            self.listed[at].line.why = Some(why);
            self.enlist(at, does);
        }
    }

    fn heard(
        &mut self,
        (number, clock): (u64, i64),
        what: Heard<ToScreen<Shown>>,
        now: Instant,
        does: &mut Vec<Order>,
    ) {
        let Some(at) = self.find(number) else {
            return;
        };
        let line = &mut self.listed[at].line;
        let Phase::Open(open) = &mut line.phase else {
            return;
        };
        if ends_silence(&what) {
            open.unanswered = None;
        }
        match what {
            Heard::Message(message) => match message.into() {
                Said::Greeting { key } => {
                    let says = introduction(&line.returns, &self.language, key);
                    does.extend(says.map(|message| Order::Send { number, message }));
                }
                Said::Ticket(ticket) => line.returns.ticket = Some(ticket),
                Said::Sheets(kept) => line.returns.sheets = kept,
                Said::Welcome {
                    machine,
                    host,
                    now: theirs,
                    ..
                } => {
                    open.is_welcome = true;
                    (line.was_open, line.unclear, line.why) = (true, 0, None);
                    let before = self.listed[at].machine.clone();
                    if let Some(name) = machine.as_deref().and_then(name_to_show) {
                        self.named(at, name);
                    }
                    let host = host.filter(|host| !host.is_empty() && host.len() <= LONGEST_ID);
                    if let Some(host) = host {
                        self.identified(at, &host, &before, now, does);
                    } else if self.listed[at].machine != before || self.listed[at].joins.is_some() {
                        self.welcomed(at, does);
                    }
                    self.tells(number, clock, Says::Welcome { now: theirs });
                }
                Said::OtherVersion { .. } => self.refused(at, Why::OtherVersion, does),
                Said::Rest(message) => {
                    if matches!(*message, ToScreen::Stopped) {
                        self.refused(at, Why::Told(Standing::Stopped), does);
                    } else if matches!(*message, ToScreen::Taken { .. }) {
                        // Only the app on its own Mac is ever told that.
                        self.refused(at, Why::NoLine, does);
                    } else {
                        self.tells(number, clock, Says::Message(message));
                    }
                }
            },
            // Any version can read what comes before that.
            Heard::Unreadable if !open.is_welcome => self.refused(at, Why::OtherVersion, does),
            Heard::Unreadable => self.tells(number, clock, Says::Unreadable),
            Heard::Unsent => self.tells(number, clock, Says::Unsent),
            Heard::Part => {}
            Heard::Closed => self.lost(at, now, does),
        }
    }

    /// Nothing of one that is not in the list or was not let in.
    fn tells(&mut self, number: u64, at: i64, says: Says) {
        let Some(entry) = self.find(number).map(|at| &self.listed[at]) else {
            return;
        };
        if entry.joins.is_none() && self.line_of(&entry.machine.id).is_some() {
            let machine = entry.machine.id.clone();
            self.news.push(News { machine, at, says });
        }
    }

    /// It goes on without having said who it is.
    fn enlist(&mut self, at: usize, does: &mut Vec<Order>) {
        if self.listed[at].joins.is_some() {
            self.welcomed(at, does);
        }
    }

    /// Keeps what it said, and lists it if it is new.
    fn welcomed(&mut self, at: usize, does: &mut Vec<Order>) {
        self.listed[at].joins = None;
        self.save(does);
    }

    /// The first name is what the machine calls itself.
    fn named(&mut self, at: usize, name: String) {
        let machine = &mut self.listed[at].machine;
        if !machine.is_named() {
            machine.name = name;
        }
    }

    /// The host is known by `host`. Of two addresses of one host, only the first in the list is used.
    fn identified(
        &mut self,
        at: usize,
        host: &str,
        before: &Machine,
        now: Instant,
        does: &mut Vec<Order>,
    ) {
        let is_it = |entry: &Entry| entry.machine.host.as_deref() == Some(host);
        let first = self.listed[..at].iter().find(|entry| is_it(entry));
        let why = if self.own.as_deref() == Some(host) {
            Some(Why::Told(Standing::SameMachine))
        } else {
            first.map(|first| Why::Twin(first.machine.id.clone()))
        };
        if let Some(why) = &why
            && self.listed[at].joins.is_some()
        {
            let entry = self.stop_joining(at, does);
            self.added = Some(Added {
                entry,
                step: Step::Failed(why.clone()),
                is_agreed: false,
            });
            return;
        }
        let id = before.id.clone();
        let is_other = before.host.as_deref() != Some(host);
        self.listed[at].machine.host = Some(host.to_owned());
        if self.listed[at].machine != *before || self.listed[at].joins.is_some() {
            self.welcomed(at, does);
        }
        if let Some(why) = why {
            self.refused(at, why, does);
        } else {
            for later in at + 1..self.listed.len() {
                if self.listed[later].machine.host.as_deref() == Some(host) {
                    self.leave_to(&id, later, does);
                }
            }
        }
        if is_other {
            self.free_twins(&id, Some(host), now, does);
        }
    }

    /// The machine `at` is the one with the ID `first`, which is used.
    fn leave_to(&mut self, first: &str, at: usize, does: &mut Vec<Order>) {
        let Entry { slot, line, .. } = &mut self.listed[at];
        if matches!(line.phase, Phase::Stopped) {
            return;
        }
        if matches!(line.phase, Phase::Tries | Phase::Open(_)) {
            does.push(Order::Close {
                number: line.number,
            });
        }
        line.phase = Phase::Stopped;
        line.why = Some(Why::Twin(first.to_owned()));
        let slot = *slot;
        self.drop_waits(slot);
    }

    fn wake(&mut self, wake: Wake, now: Instant, does: &mut Vec<Order>) {
        for at in 0..self.listed.len() {
            let Entry { slot, line, .. } = &mut self.listed[at];
            let slot = *slot;
            match (&mut line.phase, wake) {
                (Phase::Waits, Wake::Changed) => {
                    line.failures = 0;
                    self.try_to_open(at, now, does);
                }
                (Phase::Waits, Wake::Returned) if now.duration_since(line.tried) >= RECENT => {
                    self.try_to_open(at, now, does);
                }
                // The connection may have ended without a word.
                (Phase::Open(open), Wake::Changed) if open.unanswered.is_none() => {
                    self.ask(at, slot, does);
                }
                _ => {}
            }
        }
    }

    fn ask(&mut self, at: usize, slot: u64, does: &mut Vec<Order>) {
        let line = &mut self.listed[at].line;
        if let Phase::Open(open) = &mut line.phase {
            open.unanswered = Some(0);
            does.push(Order::Send {
                number: line.number,
                message: FromScreen::Ping,
            });
            self.alarms.drop_wait((slot, Timer::Ask));
            self.wait(slot, Timer::Look, LOOK, does);
        }
    }

    fn time(&mut self, (slot, timer): (u64, Timer), now: Instant, does: &mut Vec<Order>) {
        let Some(at) = self.listed.iter().position(|entry| entry.slot == slot) else {
            return;
        };
        match timer {
            Timer::Retry => self.try_to_open(at, now, does),
            Timer::Ask => self.ask(at, slot, does),
            Timer::Look => {
                let Phase::Open(open) = &mut self.listed[at].line.phase else {
                    return;
                };
                let Some(unanswered) = &mut open.unanswered else {
                    return self.wait(slot, Timer::Ask, REST, does);
                };
                *unanswered += 1;
                if *unanswered >= SILENT {
                    self.lost(at, now, does);
                } else {
                    self.wait(slot, Timer::Look, LOOK, does);
                }
            }
        }
    }

    /// For a check without a window.
    pub fn debug(&self) -> String {
        let listed: Vec<_> = self.seen().collect();
        let adding = self.adding();
        serde_json::json!({
            "listed": listed.iter().map(|seen| serde_json::json!({
                "machine": Machine { host: None, ..seen.machine.clone() },
                "status": format!("{:?}", seen.status),
                "why": seen.why.map(|why| format!("{why:?}")),
            })).collect::<Vec<_>>(),
            "adding": adding.map(|(machine, step)| serde_json::json!({
                "destination": machine.destination,
                "step": format!("{step:?}"),
            })),
            "check": self.checked.as_ref().map(|it| format!("{:?}", it.check)),
            "list": format!("{:?}", self.list()),
            "isUnsaved": self.is_unsaved(),
        })
        .to_string()
    }
}

impl Line {
    fn begin(&mut self, number: u64, now: Instant) {
        self.number = number;
        self.phase = Phase::Tries;
        self.tried = now;
    }

    /// Whether an attempt now would change anything.
    fn can_connect(&self) -> bool {
        match self.phase {
            Phase::Waits | Phase::Stopped => true,
            Phase::Open(_) => self.status() == Status::Late,
            Phase::Tries => false,
        }
    }

    /// What the user would do about it.
    fn step(&self) -> Option<MachineStep> {
        match (self.status(), &self.why) {
            (Status::Stopped, Some(Why::Told(Standing::Stopped))) => Some(MachineStep::Start),
            (Status::Stopped, Some(why)) if why.is_doubt() => Some(MachineStep::Check),
            (Status::Connecting | Status::Connected, _) => None,
            _ => Some(MachineStep::Connect),
        }
    }

    fn status(&self) -> Status {
        match &self.phase {
            Phase::Stopped => Status::Stopped,
            Phase::Open(open) if open.unanswered >= Some(LATE) => Status::Late,
            Phase::Open(open) if open.is_welcome => Status::Connected,
            _ if self.was_open || self.why.is_some() => Status::Reconnecting,
            _ => Status::Connecting,
        }
    }
}

#[cfg(test)]
mod tests;
