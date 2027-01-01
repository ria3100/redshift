// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use redshift_protocol::contract::{MachineCheck, MachineItem, MachineStatus};
use redshift_protocol::message::Speaks;

use super::*;

const KEY: &str = "SHA256:abc";

struct Trial {
    machines: Machines,
    now: Instant,
    alarms: Vec<(Alarm, Duration)>,
    /// Of the last attempt.
    number: u64,
}

impl Trial {
    fn with(destinations: &[&str]) -> (Self, Vec<String>) {
        let mut trial = Self {
            machines: Machines::new("en"),
            now: Instant::now(),
            alarms: Vec::new(),
            number: 0,
        };
        assert_eq!(trial.on(Event::Begins { own: None }), ["load"]);
        assert_eq!(trial.on(Event::Begins { own: None }), [""; 0]);
        let machines = destinations.iter().map(|destination| Machine {
            id: (*destination).into(),
            key_name: Some(format!("key of {destination}")),
            ..Machine::new(*destination)
        });
        let does = trial.on(Event::Loaded(machines.collect()));
        (trial, does)
    }

    fn connected() -> Self {
        let (mut trial, _) = Self::with(&["mac"]);
        trial.comes_in();
        assert_eq!(trial.status(), Status::Connected);
        trial
    }

    fn on(&mut self, event: Event) -> Vec<String> {
        let orders = self.machines.on(event, self.now);
        let mut done = Vec::new();
        for order in orders {
            done.push(match order {
                Order::Load => "load".into(),
                Order::Save(machines) => {
                    let all: Vec<_> = machines.iter().map(|it| it.destination.clone()).collect();
                    format!("save {}", all.join(" "))
                }
                Order::Connect {
                    number,
                    destination,
                    starts,
                } => {
                    self.number = number;
                    let what = if starts { "start" } else { "connect" };
                    format!("{what} {destination}")
                }
                Order::Look {
                    number,
                    destination,
                } => {
                    self.number = number;
                    format!("look {destination}")
                }
                Order::Examine {
                    number,
                    destination,
                } => {
                    self.number = number;
                    format!("examine {destination}")
                }
                Order::Remember { number } => {
                    assert_eq!(number, self.number);
                    "remember".into()
                }
                Order::Forget { key_name } => format!("forget {key_name}"),
                Order::Send { message, .. } => match message {
                    FromScreen::Hello { .. } => "hello".into(),
                    other => format!("{other:?}"),
                },
                Order::Close { .. } => "close".into(),
                Order::Wait { alarm, after } => {
                    self.alarms.push((alarm, after));
                    continue;
                }
                Order::Note(_) => continue,
            });
        }
        done
    }

    fn tried(&mut self, result: Result<(), Why>) -> Vec<String> {
        self.on(Event::Tried {
            number: self.number,
            key_name: Some("key of mac".into()),
            result,
        })
    }

    fn hear(&mut self, message: ToScreen<Shown>) -> Vec<String> {
        self.on(Event::Heard {
            number: self.number,
            what: Heard::Message(message),
            at: 0,
        })
    }

    fn comes_in(&mut self) {
        assert_eq!(self.comes_in_as(None), [""; 0]);
    }

    fn comes_in_as(&mut self, machine: Option<&str>) -> Vec<String> {
        self.comes_in_from(None, machine)
    }

    fn comes_in_from(&mut self, host: Option<&str>, machine: Option<&str>) -> Vec<String> {
        self.tried(Ok(()));
        let greets = self.hear(ToScreen::Greet { key: "k".into() });
        assert_eq!(greets.last().unwrap(), "hello");
        self.hear(ToScreen::Welcome {
            speaks: Speaks::own(),
            version: "1".into(),
            working: 0,
            machine: machine.map(Into::into),
            host: host.map(Into::into),
            now: None,
        })
    }

    fn name(&self) -> &str {
        &self
            .machines
            .seen()
            .next()
            .expect("there is one")
            .machine
            .name
    }

    fn closes(&mut self) -> Vec<String> {
        self.on(Event::Heard {
            number: self.number,
            what: Heard::Closed,
            at: 0,
        })
    }

    /// The last wait for it is over. Returns how long it was, too.
    fn pass(&mut self, timer: Timer) -> (Duration, Vec<String>) {
        let at = self.alarms.iter().rposition(|it| it.0.timer.1 == timer);
        let (alarm, after) = self.alarms.remove(at.expect("it waits"));
        self.now += after;
        (after, self.on(Event::Time(alarm)))
    }

    fn status(&self) -> Status {
        self.machines.seen().next().expect("there is one").status
    }

    fn why(&self) -> Option<Why> {
        self.machines
            .seen()
            .next()
            .and_then(|seen| seen.why.cloned())
    }

    fn step(&self) -> Option<Step> {
        self.machines.adding().map(|(_, step)| step.clone())
    }

    fn adds(&mut self) -> Vec<String> {
        self.on(Event::Adds {
            destination: " mac ".into(),
        })
    }

    /// Up to where the user has compared the key.
    fn agrees(&mut self) {
        assert_eq!(self.adds(), ["connect mac"]);
        assert_eq!(self.tried(Err(Why::UnknownKey)), ["look mac"]);
        self.on(Event::Looked {
            number: self.number,
            result: Ok(KEY.into()),
        });
        let fingerprint = KEY.into();
        assert_eq!(self.on(Event::Agrees { fingerprint }), ["remember"]);
        let number = self.number;
        let is_done = true;
        let does = self.on(Event::Remembered { number, is_done });
        assert_eq!(does, ["connect mac"]);
    }
}

#[test]
fn a_new_machine_is_listed_once_its_key_was_compared() {
    let (mut trial, _) = Trial::with(&[]);
    assert_eq!(trial.adds(), ["connect mac"]);
    assert_eq!(trial.tried(Err(Why::UnknownKey)), ["look mac"]);
    let number = trial.number;
    let result = Ok(KEY.into());
    trial.on(Event::Looked { number, result });
    let fingerprint = KEY.to_owned();
    assert_eq!(trial.step(), Some(Step::Asks { fingerprint }));
    // Not the one that the user saw.
    let fingerprint = "SHA256:other".into();
    assert_eq!(trial.on(Event::Agrees { fingerprint }), [""; 0]);
    let fingerprint = KEY.into();
    assert_eq!(trial.on(Event::Agrees { fingerprint }), ["remember"]);
    let is_done = true;
    let does = trial.on(Event::Remembered { number, is_done });
    assert_eq!(does, ["connect mac"]);
    // It may be one that is listed already.
    assert_eq!(trial.tried(Ok(())), [""; 0]);
    assert_eq!(trial.step(), Some(Step::Connecting));
    assert_eq!(trial.machines.seen().count(), 0);
    assert_eq!(trial.comes_in_from(Some("h"), None), ["save mac"]);
    assert_eq!(trial.step(), None);
    assert_eq!(trial.status(), Status::Connected);
    let seen = trial.machines.seen().next().unwrap();
    assert_eq!(seen.machine.key_name.as_deref(), Some("key of mac"));
}

#[test]
fn a_machine_is_listed_if_it_only_has_to_be_mended() {
    // Before the key is known to be right, nothing is kept.
    let (mut trial, _) = Trial::with(&[]);
    trial.adds();
    assert_eq!(trial.tried(Err(Why::NotLetIn)), [""; 0]);
    assert_eq!(trial.step(), Some(Step::Failed(Why::NotLetIn)));
    trial.adds();
    let off = Why::Told(Standing::Off);
    assert_eq!(trial.tried(Err(off.clone())), ["save mac"]);
    assert_eq!((trial.step(), trial.why()), (None, Some(off)));

    for (why, is_listed) in [
        (Why::NotLetIn, true),
        (Why::NoRedshift, true),
        (Why::OtherVersion, true),
        (Why::Told(Standing::SameMachine), false),
        (Why::Told(Standing::FromHost), false),
        (Why::ChangedKey, false),
    ] {
        let (mut trial, _) = Trial::with(&[]);
        trial.agrees();
        let does = trial.tried(Err(why.clone()));
        let expected = if is_listed {
            "save mac"
        } else {
            "forget key of mac"
        };
        assert_eq!(does, [expected], "{why:?}");
        assert_eq!(trial.step().is_none(), is_listed, "{why:?}");
    }
}

#[test]
fn adding_can_be_given_up_at_any_time() {
    let (mut trial, _) = Trial::with(&[]);
    trial.adds();
    let number = trial.number;
    assert_eq!(trial.on(Event::StopsAdding), ["close"]);
    // What was on its way is not for anybody.
    assert_eq!(trial.tried(Ok(())), [""; 0]);
    let result = Ok(KEY.into());
    trial.on(Event::Looked { number, result });
    assert_eq!(trial.step(), None);
    trial.agrees();
    assert_eq!(trial.on(Event::StopsAdding), ["close", "forget key of mac"]);
    trial.adds();
    assert_eq!(trial.adds(), ["close", "connect mac"]);
    assert_eq!(trial.machines.seen().count(), 0);
}

impl Trial {
    fn seen(&self) -> Vec<(String, Status, Option<Why>)> {
        let seen = self.machines.seen();
        let each = |it: Seen<'_>| (it.machine.id.clone(), it.status, it.why.cloned());
        seen.map(each).collect()
    }

    /// The machine at this place answers, whatever was tried last.
    fn comes_in_at(&mut self, at: usize, host: &str) -> Vec<String> {
        self.number = self.machines.listed[at].line.number;
        self.comes_in_from(Some(host), None)
    }
}

fn twin() -> Why {
    Why::Twin("mac".into())
}

#[test]
fn a_host_that_is_listed_by_another_address_is_not_added() {
    for is_there in [true, false] {
        let (mut trial, _) = Trial::with(&["mac"]);
        trial.comes_in_at(0, "h");
        if !is_there {
            trial.closes();
        }
        let adds = || Event::Adds {
            destination: "me@lan".into(),
        };
        assert_eq!(trial.on(adds()), ["connect me@lan"]);
        assert_eq!(trial.comes_in_from(Some("h"), Some("Mini")), ["close"]);
        assert_eq!(trial.step(), Some(Step::Failed(twin())));
        assert_eq!(trial.seen().len(), 1);
        let problem = || trial.machines.snapshot(true).adding.unwrap().problem;
        assert_eq!(problem().unwrap(), "This is the same machine as mac.");
        // Another one is added.
        assert_eq!(trial.on(adds()), ["connect me@lan"]);
        let does = trial.comes_in_from(Some("i"), Some("Mini"));
        assert_eq!(does, ["save mac me@lan"]);
        assert_eq!(trial.step(), None);
    }
}

#[test]
fn the_host_of_this_machine_is_not_added_whatever_its_address() {
    let (mut trial, _) = Trial::with(&[]);
    let own = Some("own".into());
    assert_eq!(trial.on(Event::Begins { own }), [""; 0]);
    trial.agrees();
    let does = trial.comes_in_from(Some("own"), None);
    assert_eq!(does, ["close", "forget key of mac"]);
    let same = Why::Told(Standing::SameMachine);
    assert_eq!(trial.step(), Some(Step::Failed(same)));
    assert_eq!(trial.machines.seen().count(), 0);
}

#[test]
fn who_does_not_tell_who_it_is_is_listed() {
    let others: [fn(&mut Trial) -> Vec<String>; 4] = [
        |trial| trial.comes_in_as(None),
        |trial| trial.comes_in_from(Some(""), None),
        |trial| {
            trial.tried(Ok(()));
            trial.closes()
        },
        |trial| {
            trial.tried(Ok(()));
            trial.on(Event::Heard {
                number: trial.number,
                what: Heard::Unreadable,
                at: 0,
            })
        },
    ];
    for other in others {
        let (mut trial, _) = Trial::with(&[]);
        trial.adds();
        assert!(other(&mut trial).contains(&"save mac".into()));
        assert_eq!((trial.step(), trial.seen().len()), (None, 1));
    }
}

#[test]
fn hosts_that_do_not_tell_who_they_are_are_not_taken_for_one() {
    for host in [String::new(), "x".repeat(LONGEST_ID + 1)] {
        let (mut trial, _) = Trial::with(&["mac", "me@lan"]);
        trial.comes_in_at(0, &host);
        trial.comes_in_at(1, &host);
        let mut seen = trial.seen().into_iter();
        assert!(seen.all(|(_, status, _)| status == Status::Connected));
    }
}

#[test]
fn a_machine_that_did_not_tell_who_it_is_is_not_saved_with_others() {
    let (mut trial, _) = Trial::with(&["mac"]);
    let destination = "me@lan".into();
    trial.on(Event::Adds { destination });
    trial.tried(Ok(()));
    let (id, name) = ("mac".into(), "Mini".into());
    assert_eq!(trial.on(Event::Renames { id, name }), ["save mac"]);
}

#[test]
fn a_machine_can_be_given_up_until_it_told_who_it_is() {
    let (mut trial, _) = Trial::with(&[]);
    trial.agrees();
    trial.tried(Ok(()));
    let does = trial.on(Event::StopsAdding);
    assert_eq!(does, ["close", "forget key of mac"]);
    assert_eq!(trial.step(), None);
    assert!(trial.machines.listed.is_empty());
    let greets = trial.hear(ToScreen::Greet { key: "k".into() });
    assert_eq!(greets, [""; 0]);
}

#[test]
fn of_two_addresses_of_one_host_only_the_first_is_used() {
    // Whichever answers first.
    for order in [[0, 1], [1, 0]] {
        let (mut trial, _) = Trial::with(&["mac", "me@lan"]);
        for at in order {
            trial.comes_in_at(at, "h");
        }
        let expected = [
            ("mac".into(), Status::Connected, None),
            ("me@lan".into(), Status::Stopped, Some(twin())),
        ];
        assert_eq!(trial.seen(), expected);
        let shown = trial.machines.snapshot(true).machines;
        let detail = shown[1].detail.as_deref();
        assert_eq!(detail, Some("This is the same machine as mac."));
        // Nothing tries it again by itself.
        assert_eq!(trial.on(Event::Wakes(Wake::Changed)), ["Ping"]);

        let id = "mac".into();
        let does = trial.on(Event::Removes { id });
        let expected = ["close", "save me@lan", "connect me@lan"];
        assert_eq!(does, expected);
        trial.comes_in_from(Some("h"), None);
        assert_eq!(trial.status(), Status::Connected);
    }
}

#[test]
fn the_second_address_is_used_once_the_first_is_another_host() {
    let (mut trial, _) = Trial::with(&["mac", "me@lan"]);
    trial.comes_in_at(0, "h");
    trial.comes_in_at(1, "h");
    trial.number = trial.machines.listed[0].line.number;
    trial.closes();
    trial.pass(Timer::Retry);
    let does = trial.comes_in_from(Some("i"), None);
    assert_eq!(does, ["save mac me@lan", "connect me@lan"]);
}

#[test]
fn nobody_reads_by_what_a_host_is_known() {
    let (mut trial, _) = Trial::with(&["mac"]);
    trial.comes_in_at(0, "secret");
    assert!(!trial.machines.debug().contains("secret"));
    assert!(!format!("{:?}", trial.machines.snapshot(true)).contains("secret"));
}

#[test]
fn one_address_is_listed_once() {
    let (mut trial, _) = Trial::with(&["mac"]);
    assert_eq!(trial.adds(), [""; 0]);
    assert_eq!(trial.step(), Some(Step::Failed(Why::Listed)));
}

#[test]
fn nothing_is_added_before_the_list_is_read() {
    let mut machines = Machines::new("en");
    let destination = "mac".into();
    let does = machines.on(Event::Adds { destination }, Instant::now());
    assert_eq!(does, []);
}

#[test]
fn a_list_that_cannot_be_read_is_told_of_and_not_replaced() {
    let mut machines = Machines::new("en");
    let now = Instant::now();
    machines.on(Event::Begins { own: None }, now);
    assert_eq!(machines.list(), List::Awaited);
    assert_eq!(machines.on(Event::Unreadable, now), []);
    assert_eq!(machines.list(), List::Unreadable);
    let destination = "mac".into();
    assert_eq!(machines.on(Event::Adds { destination }, now), []);
    assert_eq!(machines.adding(), None);
}

#[test]
fn a_key_is_kept_while_another_entry_is_the_same_machine() {
    let (mut trial, does) = Trial::with(&["mac", "me@mac"]);
    assert_eq!(does, ["connect mac", "connect me@mac"]);
    trial.machines.listed[1].machine.key_name = Some("key of mac".into());
    let removes = |id: &str| Event::Removes { id: id.into() };
    assert_eq!(trial.on(removes("mac")), ["close", "save me@mac"]);
    assert_eq!(
        trial.on(removes("me@mac")),
        ["close", "save ", "forget key of mac"]
    );
    assert_eq!(trial.on(removes("me@mac")), [""; 0]);
}

#[test]
fn a_machine_is_called_as_it_calls_itself_at_first() {
    let (mut trial, _) = Trial::with(&["me@mac"]);
    assert_eq!(trial.name(), "mac");
    assert_eq!(trial.comes_in_as(Some(" \n")), [""; 0]);
    trial.closes();
    trial.pass(Timer::Retry);
    let does = trial.comes_in_as(Some("My\n Mini\u{202e}"));
    assert_eq!(
        (does, trial.name()),
        (vec!["save me@mac".into()], "My Mini⟨U+202E⟩")
    );
    trial.closes();
    trial.pass(Timer::Retry);
    assert_eq!(trial.comes_in_as(Some("Other")), [""; 0]);
    assert_eq!(trial.name(), "My Mini⟨U+202E⟩");
}

#[test]
fn the_user_can_name_a_machine() {
    let (mut trial, _) = Trial::with(&["me@mac"]);
    let renames = |name: &str| Event::Renames {
        id: "me@mac".into(),
        name: name.into(),
    };
    assert_eq!(trial.on(renames(" \n")), [""; 0]);
    assert_eq!(trial.on(renames(" My  Mac ")), ["save me@mac"]);
    assert_eq!(trial.on(renames("My Mac")), [""; 0]);
    assert_eq!(trial.comes_in_as(Some("Other")), [""; 0]);
    assert_eq!(trial.name(), "My Mac");
}

impl Trial {
    fn doubted(why: Why) -> Self {
        let (mut trial, _) = Self::with(&["mac"]);
        assert_eq!(trial.checks(), [""; 0], "there is no doubt");
        assert_eq!(trial.tried(Err(why)), [""; 0]);
        assert_eq!(trial.checks(), ["examine mac"]);
        trial
    }

    fn checks(&mut self) -> Vec<String> {
        self.on(Event::Checks { id: "mac".into() })
    }

    fn examined(&mut self, found: Found) -> Vec<String> {
        self.on(Event::Examined {
            number: self.number,
            result: Ok(found),
        })
    }

    fn replaces(&mut self, fingerprint: &str) -> Vec<String> {
        let fingerprint = fingerprint.into();
        self.on(Event::Replaces { fingerprint })
    }

    fn check(&self) -> Option<MachineCheck> {
        self.machines.snapshot(true).check
    }
}

fn keys(before: Option<&str>) -> Found {
    Found::Keys {
        before: before.map(Into::into),
        now: KEY.into(),
    }
}

#[test]
fn a_key_that_changed_is_replaced_only_by_the_one_that_the_user_saw() {
    for (why, before) in [(Why::ChangedKey, Some("old")), (Why::UnknownKey, None)] {
        let mut trial = Trial::doubted(why);
        assert!(trial.check().unwrap().is_busy);
        assert_eq!(trial.replaces(KEY), [""; 0], "it was not shown yet");
        assert_eq!(trial.examined(keys(before)), [""; 0]);
        let shown = trial.check().unwrap();
        assert_eq!(
            (shown.before.as_deref(), shown.now.as_deref()),
            (before, Some(KEY))
        );
        assert_eq!(trial.replaces("SHA256:other"), [""; 0]);
        assert_eq!(trial.replaces(KEY), ["remember"]);
        // It is being written.
        assert_eq!(trial.on(Event::StopsChecking), [""; 0]);
        let number = trial.number;
        let is_done = true;
        let does = trial.on(Event::Remembered { number, is_done });
        assert_eq!(does, ["connect mac"]);
        assert_eq!(trial.check(), None);
    }
}

#[test]
fn nothing_is_called_changed_without_a_key_to_compare_with() {
    let mut trial = Trial::doubted(Why::ChangedKey);
    let changed = trial.check().unwrap();
    trial.examined(keys(None));
    let shown = trial.check().unwrap();
    assert_ne!(
        (&shown.title, &shown.message),
        (&changed.title, &changed.message)
    );
}

#[test]
fn a_key_that_could_not_be_written_stays_in_doubt() {
    let mut trial = Trial::doubted(Why::ChangedKey);
    trial.examined(keys(Some("old")));
    trial.replaces(KEY);
    let number = trial.number;
    let is_done = false;
    assert_eq!(trial.on(Event::Remembered { number, is_done }), [""; 0]);
    let shown = trial.check().unwrap();
    assert_eq!((shown.now, shown.is_busy), (None, false));
    assert_eq!(trial.status(), Status::Stopped);
    assert_eq!(trial.on(Event::StopsChecking), [""; 0]);
    assert_eq!(trial.check(), None);
}

#[test]
fn what_the_user_has_for_ssh_is_theirs_to_change() {
    for clears in [None, Some("ssh-keygen -R mac".to_owned())] {
        let mut trial = Trial::doubted(Why::ChangedKey);
        let found = Found::Users {
            clears: clears.clone(),
        };
        trial.examined(found);
        let shown = trial.check().unwrap();
        assert_eq!((shown.command, shown.now), (clears, None));
        assert!(shown.can_connect);
        assert_eq!(trial.replaces(KEY), [""; 0]);
        let connects = Event::Connects { id: "mac".into() };
        assert_eq!(trial.on(connects), ["close", "connect mac"]);
        assert_eq!(trial.check(), None);
    }
}

#[test]
fn a_look_at_a_key_can_be_given_up_or_be_needless() {
    let mut trial = Trial::doubted(Why::ChangedKey);
    assert_eq!(trial.on(Event::StopsChecking), ["close"]);
    assert_eq!(trial.examined(keys(None)), [""; 0]);
    assert_eq!(trial.check(), None);
    trial.checks();
    // The machine from before is back.
    assert_eq!(trial.examined(keys(Some(KEY))), ["close", "connect mac"]);
    let mut trial = Trial::doubted(Why::ChangedKey);
    let removes = Event::Removes { id: "mac".into() };
    let does = trial.on(removes);
    assert_eq!(does, ["close", "save ", "forget key of mac"]);
    assert_eq!(trial.check(), None);
}

impl Trial {
    fn item(&self) -> MachineItem {
        self.machines.snapshot(true).machines.remove(0)
    }
}

#[test]
fn what_can_be_done_goes_with_how_it_is() {
    let (mut trial, _) = Trial::with(&["mac"]);
    let is = |trial: &Trial, status, step, can_connect| {
        let item = trial.item();
        let all = (item.status, item.step, item.can_connect);
        assert_eq!(all, (status, step, can_connect));
    };
    let connects = || Event::Connects { id: "mac".into() };
    let connect = || Some(MachineStep::Connect);
    is(&trial, MachineStatus::Connecting, None, false);
    trial.tried(Err(Why::NoAnswer));
    is(&trial, MachineStatus::Reconnecting, connect(), true);
    assert_eq!(trial.on(connects()), ["connect mac"]);
    is(&trial, MachineStatus::Reconnecting, connect(), false);
    assert_eq!(trial.on(connects()), [""; 0]);
    trial.comes_in();
    is(&trial, MachineStatus::Connected, None, false);
    assert_eq!(trial.on(connects()), [""; 0]);
    for (why, status, step) in [
        (Why::NotLetIn, MachineStatus::Failed, MachineStep::Connect),
        (
            Why::Told(Standing::Stopped),
            MachineStatus::Resting,
            MachineStep::Start,
        ),
        (Why::ChangedKey, MachineStatus::Doubted, MachineStep::Check),
        (Why::RevokedKey, MachineStatus::Failed, MachineStep::Connect),
    ] {
        let (mut trial, _) = Trial::with(&["mac"]);
        trial.tried(Err(why));
        is(&trial, status, Some(step), true);
    }
}

#[test]
fn a_list_that_is_not_as_on_the_disk_is_told_of() {
    let (mut trial, _) = Trial::with(&[]);
    let shown = trial.machines.snapshot(true);
    assert_eq!((shown.can_add, shown.problem), (true, None));
    trial.on(Event::Saved(false));
    assert!(trial.machines.snapshot(true).problem.is_some());
    trial.on(Event::Saved(true));
    assert_eq!(trial.machines.snapshot(true).problem, None);
    let mut machines = Machines::new("en");
    machines.on(Event::Unreadable, Instant::now());
    let shown = machines.snapshot(true);
    assert!(!shown.can_add && shown.problem.is_some());
}

#[test]
fn attempts_come_at_ever_longer_intervals() {
    let (mut trial, _) = Trial::with(&["mac"]);
    let mut pauses = Vec::new();
    for _ in 0..11 {
        assert_eq!(trial.tried(Err(Why::NoAnswer)), [""; 0]);
        assert_eq!(trial.status(), Status::Reconnecting);
        let (after, does) = trial.pass(Timer::Retry);
        assert_eq!(does, ["connect mac"]);
        pauses.push(after.as_secs());
    }
    assert_eq!(pauses, [1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300]);
}

#[test]
fn a_connection_that_is_lost_is_soon_there_again() {
    let mut trial = Trial::connected();
    trial.now += STEADY;
    assert_eq!(trial.closes(), ["close"]);
    assert_eq!(trial.why(), Some(Why::Lost));
    assert_eq!(trial.pass(Timer::Retry).0, FIRST_PAUSE);
    // One that never lasts does not go on like this.
    trial.comes_in();
    assert_eq!(trial.why(), None);
    trial.closes();
    assert_eq!(trial.pass(Timer::Retry).0, Duration::from_secs(2));
}

#[test]
fn the_host_knows_who_comes_back() {
    let mut trial = Trial::connected();
    trial.hear(ToScreen::Ticket { ticket: "t".into() });
    trial.closes();
    trial.pass(Timer::Retry);
    trial.tried(Ok(()));
    let does = trial.hear(ToScreen::Greet { key: "k".into() });
    assert_eq!(does, [r#"Return { ticket: "t" }"#, "hello"]);
}

#[test]
fn what_only_people_can_mend_is_not_tried_again() {
    for why in [
        Why::ChangedKey,
        Why::NotLetIn,
        Why::NoRedshift,
        Why::Told(Standing::Stopped),
        Why::Told(Standing::Unknown),
        Why::Keys,
    ] {
        // It is the same if there was a connection before.
        let mut trial = Trial::connected();
        trial.closes();
        trial.pass(Timer::Retry);
        trial.alarms.clear();
        assert_eq!(trial.tried(Err(why.clone())), [""; 0]);
        assert_eq!((trial.status(), trial.why()), (Status::Stopped, Some(why)));
        assert_eq!(trial.alarms.len(), 0);
        for wake in [Wake::Changed, Wake::Returned] {
            trial.now += RECENT;
            assert_eq!(trial.on(Event::Wakes(wake)), [""; 0]);
        }
        let id = "mac".into();
        assert_eq!(trial.on(Event::Connects { id }), ["connect mac"]);
    }
}

#[test]
fn what_is_unclear_is_tried_five_times() {
    let (mut trial, _) = Trial::with(&["mac"]);
    let unclear = |trial: &mut Trial, times| {
        for _ in 0..times {
            trial.tried(Err(Why::Other("?".into())));
            assert_eq!(trial.status(), Status::Reconnecting);
            trial.on(Event::Wakes(Wake::Changed));
        }
    };
    unclear(&mut trial, 4);
    // A connection makes up for them.
    trial.comes_in();
    trial.closes();
    trial.pass(Timer::Retry);
    unclear(&mut trial, 4);
    trial.tried(Err(Why::Late));
    // The reason is still there to be read.
    assert_eq!(trial.status(), Status::Stopped);
    assert_eq!(trial.why(), Some(Why::Late));
    let id = "mac".into();
    assert_eq!(trial.on(Event::Connects { id }), ["connect mac"]);
    unclear(&mut trial, 4);
    trial.tried(Err(Why::Late));
    assert_eq!(trial.status(), Status::Stopped);
}

#[test]
fn a_change_of_the_network_is_worth_an_attempt_at_once() {
    let (mut trial, _) = Trial::with(&["mac"]);
    for _ in 0..3 {
        trial.tried(Err(Why::NoAnswer));
        trial.pass(Timer::Retry);
    }
    trial.tried(Err(Why::NoAnswer));
    assert_eq!(trial.on(Event::Wakes(Wake::Returned)), [""; 0]);
    trial.now += RECENT;
    let returns = trial.on(Event::Wakes(Wake::Returned));
    assert_eq!(returns, ["connect mac"]);
    trial.tried(Err(Why::NoAnswer));
    assert_eq!(trial.on(Event::Wakes(Wake::Changed)), ["connect mac"]);
    // The waits before do not count any more.
    while !trial.alarms.is_empty() {
        assert_eq!(trial.pass(Timer::Retry).1, [""; 0]);
    }
    trial.tried(Err(Why::NoAnswer));
    assert_eq!(trial.pass(Timer::Retry).0, PAUSE);
}

#[test]
fn a_host_that_does_not_answer_is_given_up() {
    let mut trial = Trial::connected();
    assert_eq!(trial.pass(Timer::Look).1, [""; 0]);
    assert_eq!(trial.pass(Timer::Ask), (REST, vec!["Ping".into()]));
    for _ in 0..LATE {
        assert_eq!(trial.status(), Status::Connected);
        trial.pass(Timer::Look);
    }
    assert_eq!(trial.status(), Status::Late);
    trial.hear(ToScreen::Pong);
    assert_eq!(trial.status(), Status::Connected);
    trial.pass(Timer::Look);
    // After a sleep it is asked at once, and only once.
    assert_eq!(trial.on(Event::Wakes(Wake::Changed)), ["Ping"]);
    assert_eq!(trial.on(Event::Wakes(Wake::Changed)), [""; 0]);
    for _ in 1..SILENT {
        assert_eq!(trial.pass(Timer::Look).1, [""; 0]);
    }
    assert_eq!(trial.pass(Timer::Look).1, ["close"]);
    assert_eq!(trial.status(), Status::Reconnecting);
}

#[test]
fn a_host_that_was_stopped_is_left_alone() {
    let mut trial = Trial::connected();
    assert_eq!(trial.hear(ToScreen::Stopped), ["close"]);
    assert_eq!(trial.status(), Status::Stopped);
    assert_eq!(trial.why(), Some(Why::Told(Standing::Stopped)));
    assert_eq!(trial.closes(), [""; 0]);
    let starts = || Event::Starts { id: "mac".into() };
    assert_eq!(trial.on(starts()), ["start mac"]);
    assert_eq!(trial.on(starts()), [""; 0]);
    // What follows by itself starts nothing.
    trial.tried(Err(Why::Told(Standing::Starting)));
    assert_eq!(trial.pass(Timer::Retry).1, ["connect mac"]);
    trial.tried(Err(Why::NotLetIn));
    assert_eq!(trial.on(starts()), [""; 0]);
}

#[test]
fn a_host_of_another_version_is_not_talked_to() {
    let (mut trial, _) = Trial::with(&["mac"]);
    trial.tried(Ok(()));
    let what = Heard::Unreadable;
    let number = trial.number;
    assert_eq!(
        trial.on(Event::Heard {
            number,
            what,
            at: 0
        }),
        ["close"]
    );
    assert_eq!(trial.why(), Some(Why::OtherVersion));
}
