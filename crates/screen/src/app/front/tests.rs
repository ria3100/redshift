// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use redshift_protocol::contract::{
    ApprovalKey, BotItem, BotSymbol, Decision, IconsSnapshot, MemorySheet, PutAwayKind,
    PutAwayNotice, ScheduleList, ShellItem, ShellStage, SidebarPlace, SidebarSnapshot,
    StateMeaning, Writing,
};
use redshift_protocol::link::Heard;
use redshift_protocol::machines::Machine;
use redshift_protocol::message::{
    Answer, Menus, ProjectOption, Refusal, Selected, SidebarEntries, Sight, Speaks,
};

use super::*;
use crate::app::Event;
use crate::connection;
use crate::machine;
use crate::menus::{Command, List, Row};
use crate::put_away::{KeysAt, Pressed};
use crate::sidebar::tests::entries;
use crate::wire::Way;

const OWN: &str = "";

/// The app, its window, and hosts that all call what they have the same.
struct Trial {
    app: App,
    now: Instant,
    /// What hosts were sent, each with the machine.
    sent: Vec<(String, FromScreen)>,
    /// What is in the window.
    window: String,
    lists: Option<SidebarSnapshot>,
    /// Those that the views of a host show.
    drafts: Vec<(HostId, String)>,
    not_done: Vec<(HostId, String)>,
    /// What each chat says now that was not done.
    says: Vec<(HostId, String)>,
    /// The ID of what can be undone.
    put_away: Option<String>,
    copied: Vec<String>,
    opened: Vec<String>,
    asked: Vec<(HostId, String)>,
    waits: Vec<(HostId, Look)>,
    /// Whose bytes went to which machine: the image, by its data, or that no more of it goes.
    images: Vec<(String, String)>,
    /// The ID of each.
    ids: Vec<(String, String)>,
    own_number: u64,
    numbers: Vec<(String, u64)>,
}

fn host(name: &str) -> HostId {
    if name == OWN {
        HostId::Own
    } else {
        HostId::Machine(name.into())
    }
}

fn shown(part: Part, json: &str) -> Shown {
    let body = serde_json::value::RawValue::from_string(json.into()).unwrap();
    Shown { part, body }
}

fn chat(session: &str, approvals: &[&str]) -> Shown {
    let approvals = approvals
        .iter()
        .map(|id| serde_json::json!({"id": id, "asker": null}));
    let chat = serde_json::json!({
        "session": {"id": session}, "approvals": approvals.collect::<Vec<_>>(), "inquiries": [],
        "comments": 0, "quotes": [], "attachments": [], "redo": null,
    });
    shown(Part::Chat, &chat.to_string())
}

fn lists(selected: Option<&str>) -> Shown {
    let mut entries = entries();
    entries.selected = selected.map(str::to_owned);
    shown(Part::Sidebar, &serde_json::to_string(&entries).unwrap())
}

fn show(snapshots: Vec<Shown>) -> ToScreen<Shown> {
    let number = 7;
    ToScreen::Show { number, snapshots }
}

fn selects(session: &str) -> Action {
    let session = session.into();
    Action::SelectSession { session }
}

fn says(text: &str) -> Action {
    Action::Send {
        session: "late".into(),
        text: text.into(),
        mentions: Vec::new(),
        denies: Vec::new(),
    }
}

fn pastes(data: &str) -> Action {
    Action::AttachImage {
        session: "late".into(),
        data: data.into(),
    }
}

fn pair(machine: &str, what: &str) -> (String, String) {
    (machine.into(), what.into())
}

fn written(text: &str) -> Writing {
    Writing::Message {
        text: text.into(),
        mentions: Vec::new(),
    }
}

fn writes(text: &str) -> Action {
    Action::Write {
        session: "late".into(),
        writing: written(text),
    }
}

impl Trial {
    /// With the host of this Mac and those of `m` and `n`. All have `late` selected, which shows here.
    fn new() -> Self {
        let mut trial = Self {
            app: App::new("en", false),
            now: Instant::now(),
            sent: Vec::new(),
            window: "own".into(),
            lists: None,
            drafts: Vec::new(),
            not_done: Vec::new(),
            says: Vec::new(),
            put_away: None,
            copied: Vec::new(),
            opened: Vec::new(),
            asked: Vec::new(),
            waits: Vec::new(),
            images: Vec::new(),
            ids: Vec::new(),
            own_number: 0,
            numbers: Vec::new(),
        };
        trial.connect_own();
        trial.hear(OWN, show(vec![lists(Some("late")), chat("late", &[])]));
        let mac = |id: &str| Machine {
            id: id.into(),
            ..Machine::new(id)
        };
        let loaded = machine::Event::Loaded(vec![mac("m"), mac("n")]);
        trial.on(Event::Machine(loaded));
        for machine in ["m", "n"] {
            trial.let_in(machine);
            trial.hear(machine, show(vec![lists(Some("late"))]));
        }
        trial.sent.clear();
        trial
    }

    fn connect_own(&mut self) {
        self.on(Event::Connection(connection::Event::Connects));
        let (number, program) = (self.own_number, "/A.app/Contents/MacOS/redshift".into());
        self.on(Event::Connection(connection::Event::Opened {
            number,
            program,
        }));
        self.greet(OWN);
    }

    fn greet(&mut self, machine: &str) {
        self.hear(machine, ToScreen::Greet { key: "k".into() });
        let welcome = ToScreen::Welcome {
            speaks: Speaks::own(),
            version: "1".into(),
            working: 0,
            machine: None,
            host: None,
            now: None,
        };
        self.hear(machine, welcome);
    }

    fn let_in(&mut self, machine: &str) {
        let (number, key_name, result) = (self.number(machine), None, Ok(()));
        self.on(Event::Machine(machine::Event::Tried {
            number,
            key_name,
            result,
        }));
        self.greet(machine);
    }

    fn number(&self, machine: &str) -> u64 {
        let mut numbers = self.numbers.iter().rev();
        numbers.find(|(id, _)| id == machine).unwrap().1
    }

    fn heard(&mut self, machine: &str, what: Heard<ToScreen<Shown>>) {
        if machine == OWN {
            let number = self.own_number;
            return self.on(Event::Connection(connection::Event::Heard { number, what }));
        }
        let (number, at) = (self.number(machine), 100);
        self.on(Event::Machine(machine::Event::Heard { number, what, at }));
    }

    fn hear(&mut self, machine: &str, message: ToScreen<Shown>) {
        self.heard(machine, Heard::Message(message));
    }

    fn lose(&mut self, machine: &str) {
        self.heard(machine, Heard::Closed);
    }

    /// The next connection after one that was lost.
    fn connect_again(&mut self, machine: &str) {
        let id = machine.into();
        self.on(Event::Machine(machine::Event::Connects { id }));
        self.let_in(machine);
    }

    fn act(&mut self, machine: &str, action: Action) {
        let on = host(machine);
        self.on(Event::Did { on, action });
    }

    /// As the menu does.
    fn choose(&mut self, command: &Command) {
        for (on, action) in self.app.chosen(command) {
            self.on(Event::Did { on, action });
        }
    }

    /// The host of a machine says what can be undone there.
    fn put_away(&mut self, machine: &str, id: Option<&str>) {
        let put_away = id.map(|id| PutAwayNotice {
            id: id.into(),
            kind: PutAwayKind::Archived,
            count: 1,
            stopped: false,
            kept: 0,
            left: None,
        });
        let menus = Box::new(Menus {
            put_away,
            ..Menus::default()
        });
        self.hear(machine, ToScreen::Menus { menus });
    }

    /// What the window did not do in time.
    fn wait(&mut self) {
        self.now += PATIENCE;
        for (at, look) in std::mem::take(&mut self.waits) {
            self.on(Event::Looks { at, look });
        }
    }

    /// Goes to the session of a machine, whose chat comes.
    fn visit(&mut self, machine: &str, session: &str) {
        self.act(machine, selects(session));
        self.hear(machine, whole(session, &[]));
    }

    fn on(&mut self, event: Event) {
        let effects = self.app.on(event, self.now);
        for effect in effects {
            self.carry_out(effect);
        }
    }

    fn carry_out(&mut self, effect: Effect) {
        match effect {
            Effect::Wire(Order::Open { number }) => self.own_number = number,
            Effect::Wire(Order::Send(message)) => self.sent.push((OWN.into(), message)),
            Effect::Wire(Order::Machine(machine::Order::Connect {
                number,
                destination,
                ..
            })) => self.numbers.push((destination, number)),
            Effect::Wire(Order::Machine(machine::Order::Send { number, message })) => {
                let machine = self.machine_on(Way::Machine(number));
                self.sent.push((machine, message));
            }
            Effect::Wire(Order::Bring { way, id, data }) => {
                let data = data.to_string();
                self.ids.push((data.clone(), id));
                self.images.push((self.machine_on(way), data));
            }
            Effect::Wire(Order::StopBringing(way)) => {
                self.images.push((self.machine_on(way), "stop".into()));
            }
            Effect::Wire(Order::LookSoon { at, look, .. }) => self.waits.push((at, look)),
            Effect::Pass { from, message } => match *message {
                ToScreen::Show { number, snapshots } => self.take_in(from, number, snapshots),
                ToScreen::Copy { text } => self.copied.push(text),
                ToScreen::OpenUrl { url } => self.opened.push(url),
                _ => {}
            },
            Effect::ShowPutAway(shown) => self.put_away = shown.map(|it| it.notice.id),
            Effect::ShowPart(HostId::Own, shown) if shown.part == Part::Sidebar => {
                self.lists = serde_json::from_str(shown.body.get()).ok();
            }
            Effect::ShowFront(host) => self.window = of_window(&host),
            Effect::ShowBlank { title } => self.window = format!("only {title:?}"),
            Effect::ShowDrafts(host) => self.show_drafts(host),
            Effect::ShowGuard(on) => {
                if let Some(state) = self.app.guard_to_show(&on, self.now) {
                    self.on(Event::GuardShown { on, state });
                }
            }
            Effect::ShowNotDone(host, words) => {
                self.says.retain(|(of, _)| *of != host);
                if let Some(words) = words {
                    self.says.push((host.clone(), words.clone()));
                    self.not_done.push((host, words));
                }
            }
            Effect::Later(event) => self.on(*event),
            Effect::AskForHost { on, id, .. } => self.asked.push((on, id)),
            _ => {}
        }
    }

    fn machine_on(&self, way: Way) -> String {
        let Way::Machine(number) = way else {
            return OWN.into();
        };
        let mut numbers = self.numbers.iter();
        let (id, _) = numbers.find(|(_, it)| *it == number).unwrap();
        assert_eq!(number, self.number(id), "on a connection that is gone");
        id.clone()
    }

    fn images(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.images)
    }

    fn id(&self, data: &str) -> String {
        let id = self.ids.iter().find(|(of, _)| of == data);
        id.unwrap().1.clone()
    }

    fn take_in(&mut self, on: HostId, number: u64, snapshots: Vec<Shown>) {
        let mut chat = None;
        for shown in snapshots {
            match shown.part {
                Part::Chat => chat = Some(shown.body.get().to_owned()),
                Part::Sidebar => self.lists = serde_json::from_str(shown.body.get()).ok(),
                _ => {}
            }
        }
        let is_read = true;
        self.on(Event::Showed {
            on,
            number,
            is_read,
            chat,
        });
    }

    fn show_drafts(&mut self, on: HostId) {
        let waiting = self.app.waiting_drafts(&on);
        let shown: Vec<_> = waiting
            .into_iter()
            .map(|(key, writing, _)| (key, writing))
            .collect();
        for (_, writing) in &shown {
            if let Writing::Message { text, .. } = writing {
                self.drafts.push((on.clone(), text.clone()));
            }
        }
        self.on(Event::DraftsShown { on, shown });
    }

    /// What was sent since this was asked last, without what says that something was shown.
    fn told(&mut self) -> Vec<String> {
        let sent = std::mem::take(&mut self.sent).into_iter();
        let brief = |(id, message): (String, FromScreen)| {
            let said = match message {
                FromScreen::Ack { .. } | FromScreen::Opened { .. } => return None,
                FromScreen::Front { is_front: true } => "front".into(),
                FromScreen::Front { is_front: false } => "not front".into(),
                FromScreen::Act { action, .. } => match *action {
                    Action::SelectSession { session } => format!("select {session}"),
                    Action::Send { text, .. } => format!("say {text}"),
                    Action::Decide { approval, .. } => format!("decide {approval}"),
                    Action::Bring { session, .. } => format!("bring to {session}"),
                    action => format!("{action:?}"),
                },
                FromScreen::Write {
                    writing: Writing::Message { text, .. },
                    ..
                } => format!("write {text}"),
                FromScreen::GiveBack { .. } => "give back".into(),
                FromScreen::Answered { id, .. } => format!("answer {id}"),
                FromScreen::Unasked { id } => format!("unasked {id}"),
                message => format!("{message:?}"),
            };
            Some(format!("{id}: {said}"))
        };
        sent.filter_map(brief).collect()
    }

    /// The session that the lists have as the one in front, with its machine.
    fn selected(&self) -> (String, String) {
        let lists = self.lists.as_ref().unwrap();
        let machine = lists.selected_machine.clone().unwrap_or_default();
        (machine, lists.selected.clone().unwrap_or_default())
    }

    /// The number of the last thing that the user did there.
    fn last_action(&mut self, machine: &str) -> u32 {
        self.app.screen(&host(machine)).unwrap().last_action()
    }
}

fn of_window(host: &HostId) -> String {
    match host {
        HostId::Own => "own".into(),
        HostId::Machine(id) => id.clone(),
    }
}

fn whole(session: &str, approvals: &[&str]) -> ToScreen<Shown> {
    show(vec![lists(Some(session)), chat(session, approvals)])
}

#[test]
fn a_session_of_another_machine_shows_once_it_came() {
    let mut trial = Trial::new();
    trial.act("m", selects("done"));
    let told = ["m: select done", ": not front", "m: front"];
    assert_eq!(
        trial.told(),
        told,
        "what to show comes before that it shows"
    );
    assert_eq!(trial.selected(), ("m".into(), "done".into()), "at once");
    assert_eq!(trial.window, "own");
    trial.hear("m", whole("done", &[]));
    assert_eq!(trial.window, "m");
    assert_eq!(trial.app.front(), host("m"));

    trial.act(OWN, selects("late"));
    assert_eq!(trial.window, "own", "it is still there");
    assert_eq!(trial.told(), [": select late", "m: not front", ": front"]);
    assert_eq!(trial.selected(), (OWN.into(), "late".into()));
}

#[test]
fn nothing_else_shows_while_a_session_is_awaited() {
    let mut trial = Trial::new();
    trial.act("m", selects("done"));
    trial.hear("m", whole("late", &[]));
    assert_eq!(trial.window, "own", "that is the one it had before");
    assert_eq!(trial.selected(), ("m".into(), "done".into()));
    trial.hear("n", whole("done", &[]));
    assert_eq!(trial.window, "own", "another has one of that name");
    trial.wait();
    assert_eq!(trial.window, "only \"done\"");
    assert_eq!(trial.app.menus().selected, None, "no menu is about it");
    trial.hear(OWN, whole("late", &["p"]));
    trial.hear("m", whole("late", &[]));
    assert_eq!(trial.window, "only \"done\"");
    trial.hear("m", whole("done", &[]));
    assert_eq!(trial.window, "m");
    trial.wait();
    assert_eq!(trial.window, "m", "the wait was for what came");
}

#[test]
fn the_last_session_that_the_user_goes_to_counts() {
    let mut trial = Trial::new();
    trial.act("m", selects("done"));
    trial.act("n", selects("old"));
    trial.told();
    trial.hear("m", whole("done", &[]));
    assert_eq!(trial.window, "own");
    trial.act("n", selects("new"));
    assert_eq!(trial.told(), ["n: select new"], "it is in front already");
    trial.hear("n", whole("old", &[]));
    assert_eq!(trial.window, "own");
    trial.hear("n", whole("new", &[]));
    assert_eq!(trial.window, "n");

    trial.act("m", selects("old"));
    trial.act("n", selects("late"));
    assert_eq!(trial.window, "n");
    trial.hear("m", whole("old", &[]));
    trial.wait();
    assert_eq!(trial.window, "n", "the user came back before");
}

#[test]
fn what_the_user_says_reaches_only_the_machine_whose_session_shows() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    trial.told();
    trial.act("m", says("a"));
    trial.act("m", writes("b"));
    trial.wait();
    assert_eq!(trial.told(), ["m: say a", "m: write b"]);
    assert_eq!(trial.app.waiting_drafts(&HostId::Own), []);
    assert_eq!(trial.app.waiting_drafts(&host("n")), []);
}

#[test]
fn a_draft_shows_only_at_the_host_that_has_it() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    let (session, writing) = ("late".into(), written("there"));
    trial.hear(
        "m",
        ToScreen::Draft {
            session,
            writing,
            revision: "1".into(),
            heard: None,
            goes_on: false,
        },
    );
    assert_eq!(trial.drafts, [(host("m"), "there".into())]);
}

#[test]
fn an_approval_is_answered_where_it_was_asked_for() {
    let mut trial = Trial::new();
    trial.hear(OWN, whole("late", &["p"]));
    trial.act("m", selects("late"));
    trial.hear("m", whole("late", &["p"]));
    let sees = |errand: Option<String>| Action::SeeApproval {
        session: "late".into(),
        errand,
        approval: "p".into(),
        in_view: true,
    };
    trial.act("m", sees(None));
    trial.told();
    let second = Duration::from_secs(1);
    let allows = |trial: &mut Trial| {
        let now = trial.now;
        let can = trial.app.menu_item(&Command::Allow, false, now).is_enabled;
        trial.choose(&Command::Allow);
        (can, trial.told())
    };
    assert_eq!(allows(&mut trial), (false, vec![]), "it only just came");
    trial.now += second;
    assert_eq!(allows(&mut trial), (true, vec!["m: decide p".into()]));
    // That of this Mac was never in view.
    trial.act(OWN, selects("late"));
    trial.told();
    assert_eq!(allows(&mut trial), (false, vec![]));
    // The other was not for a while.
    trial.act("m", selects("late"));
    trial.told();
    assert_eq!(allows(&mut trial), (false, vec![]), "as at first");
    trial.now += second;
    assert!(allows(&mut trial).0);

    let key = ApprovalKey {
        errand: None,
        approval: "p".into(),
    };
    let state = trial
        .app
        .screen_of(&host("n"))
        .unwrap()
        .guard()
        .state(trial.now);
    assert!(!state.answerable.contains(&key));
    let decides = Action::Decide {
        session: "late".into(),
        errand: None,
        approval: "p".into(),
        decision: Decision::Deny,
    };
    trial.act("m", decides);
    assert_eq!(trial.told(), ["m: decide p"]);
}

#[test]
fn a_question_is_answered_where_it_was_asked() {
    let mut trial = Trial::new();
    let question = || Question::Notice {
        title: "t".into(),
        message: "m".into(),
    };
    for machine in ["m", "n"] {
        let (id, question) = ("q".into(), question());
        trial.hear(machine, ToScreen::Ask { id, question });
    }
    let asked = [(host("m"), "q".into()), (host("n"), "q".into())];
    assert_eq!(trial.asked, asked);
    trial.told();
    let (on, id, answer) = (host("n"), "q".into(), Answer::Confirmed);
    trial.on(Event::AnswersQuestion { on, id, answer });
    assert_eq!(trial.told(), ["n: answer q"]);
    let (id, question) = ("f".into(), Question::Files);
    trial.hear("m", ToScreen::Ask { id, question });
    assert_eq!(trial.told(), ["m: unasked f"], "its files are not here");
    assert_eq!(trial.asked.len(), 2);
}

#[test]
fn what_cannot_be_sent_is_back_in_its_field_and_the_user_hears_of_it() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    trial.lose("m");
    trial.told();
    trial.act("m", writes("a"));
    trial.act("m", says("a"));
    assert_eq!(trial.told(), [""; 0]);
    assert_eq!(trial.drafts, [(host("m"), "a".into())]);
    let not_connected = NotDone::NotConnected.words().unwrap();
    assert_eq!(trial.not_done, [(host("m"), not_connected.clone())]);
    trial.connect_again("m");
    let told = trial.told();
    assert!(told.contains(&"m: write a".into()), "{told:?}");
    assert!(!told.iter().any(|it| it.contains("say")), "{told:?}");

    // So it is with a session of a machine that is not there.
    trial.lose("n");
    trial.told();
    trial.act("n", selects("done"));
    assert_eq!(trial.told(), [""; 0]);
    assert_eq!(trial.window, "m");
    assert_eq!(trial.not_done[1], (host("m"), not_connected));
}

#[test]
fn what_was_on_its_way_is_given_back_to_the_same_machine() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    trial.act("m", says("a"));
    trial.lose("m");
    trial.act(OWN, selects("late"));
    trial.told();
    trial.connect_again("m");
    let told = trial.told();
    assert_eq!(told.iter().filter(|it| it.contains("give back")).count(), 1);
    assert!(told.contains(&"m: give back".into()), "{told:?}");
}

#[test]
fn a_machine_hears_again_that_it_is_in_front_and_of_which_session() {
    let mut trial = Trial::new();
    trial.visit("m", "done");
    trial.lose("m");
    trial.told();
    trial.connect_again("m");
    let told = trial.told();
    let at = |what: &str| told.iter().position(|it| it == what).unwrap();
    assert!(at("m: select done") < at("m: front"), "{told:?}");

    trial.lose("m");
    trial.act(OWN, selects("late"));
    trial.told();
    trial.connect_again("m");
    assert!(trial.told().contains(&"m: not front".into()));

    // The one that is awaited is asked for again.
    trial.act("n", selects("done"));
    trial.wait();
    trial.lose("n");
    trial.told();
    trial.connect_again("n");
    let told = trial.told();
    assert!(told.contains(&"n: select done".into()), "{told:?}");
    trial.hear("n", whole("late", &[]));
    assert_eq!(trial.window, "only \"done\"");
    trial.hear("n", whole("done", &[]));
    assert_eq!(trial.window, "n");
}

#[test]
fn a_host_that_starts_anew_while_another_is_in_front_is_not() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    trial.lose(OWN);
    trial.told();
    trial.connect_own();
    let told = trial.told();
    assert!(told.contains(&": not front".into()), "{told:?}");
    assert_eq!((&*trial.window, trial.app.front()), ("m", host("m")));
}

#[test]
fn a_session_that_is_gone_leaves_the_user_where_they_were() {
    for waits in [false, true] {
        let mut trial = Trial::new();
        trial.act("m", selects("done"));
        if waits {
            trial.wait();
        }
        trial.told();
        let (number, why) = (trial.last_action("m"), Refusal::Gone);
        let refused = |number| ToScreen::Refused { number, why };
        trial.hear("n", refused(number));
        assert_eq!(trial.told(), [""; 0], "another says that");
        trial.hear("m", refused(number));
        assert_eq!(trial.told(), ["m: not front", ": front"]);
        assert_eq!(trial.window, "own");
        assert_eq!(trial.selected(), (OWN.into(), "late".into()));
    }
}

#[test]
fn the_user_is_back_at_this_mac_once_the_machine_is_removed() {
    for came in [false, true] {
        let mut trial = Trial::new();
        trial.act("m", selects("done"));
        if came {
            trial.hear("m", whole("done", &[]));
        } else {
            trial.wait();
        }
        trial.told();
        let id = "m".into();
        trial.on(Event::Machine(machine::Event::Removes { id }));
        assert_eq!(trial.told(), [": front"]);
        assert_eq!((&*trial.window, trial.app.front()), ("own", HostId::Own));
        assert_eq!(trial.selected(), (OWN.into(), "late".into()));
        trial.act("m", says("a"));
        assert_eq!(trial.told(), [""; 0]);
    }
}

#[test]
fn the_window_is_told_of_to_those_that_it_is_about() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    trial.told();
    let panel = || FromScreen::PanelShown { panel: None };
    let (to, says) = (To::Front, panel());
    trial.on(Event::Window { to, says });
    assert_eq!(trial.told(), ["m: PanelShown { panel: None }"]);
    let sight = Sight::default();
    let (to, says) = (To::All, FromScreen::Seen { sight });
    trial.on(Event::Window { to, says });
    assert_eq!(trial.told().len(), 3);
    trial.act("m", Action::OpenSettings { agent: None });
    assert_eq!(trial.told(), [": OpenSettings { agent: None }"]);
}

#[test]
fn what_the_user_wrote_reaches_each_machine_before_the_app_ends() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    trial.act("m", writes("a"));
    trial.act("m", writes("ab"));
    trial.told();
    trial.on(Event::Ends);
    assert_eq!(trial.told(), ["m: write ab"]);
}

#[test]
fn a_machine_in_front_says_where_the_user_goes_on_to() {
    let mut trial = Trial::new();
    trial.hear("n", show(vec![lists(None)]));
    assert_eq!(trial.told(), [""; 0], "nobody looks at it");
    trial.visit("m", "old");
    trial.lose("n");
    trial.told();
    // Below it is none, and above all is one of this Mac.
    trial.hear("m", show(vec![lists(None)]));
    let told = [
        ": select urgent",
        "m: not front",
        ": front",
        "m: GoOnTo { session: Some(\"urgent\") }",
    ];
    assert_eq!(trial.told(), told);
    trial.lose(OWN);
    trial.visit("m", "old");
    trial.told();
    trial.hear("m", show(vec![lists(None)]));
    let told = ["m: GoOnTo { session: Some(\"urgent\") }"];
    assert_eq!(trial.told(), told, "no other can be gone to");
}

#[test]
fn the_menus_are_about_what_shows_and_the_work_about_this_mac() {
    let mut trial = Trial::new();
    let menus = |project: &str, name: &str| {
        let selected = Selected {
            session: "late".into(),
            project: project.into(),
            ..Selected::default()
        };
        let mut menus = Menus {
            selected: Some(selected),
            ..Menus::default()
        };
        menus.agents.push(redshift_protocol::message::FoundAgent {
            name: name.into(),
            version: None,
            is_missing: false,
        });
        ToScreen::Menus {
            menus: Box::new(menus),
        }
    };
    trial.hear(OWN, menus("here", "a"));
    trial.hear("m", menus("there", "b"));
    let project = |trial: &Trial| trial.app.menus().selected.clone().unwrap().project;
    assert_eq!(project(&trial), "here");
    trial.visit("m", "late");
    assert_eq!(project(&trial), "there");
    assert_eq!(trial.app.work(), &trial.app.own.menus().work);
}

#[test]
fn a_far_host_has_no_say_over_this_mac() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    trial.told();
    let passed = |trial: &mut Trial, message| {
        let what = Heard::Message(message);
        let (number, at) = (trial.number("m"), 0);
        let heard = machine::Event::Heard { number, what, at };
        let does = trial.app.on(Event::Machine(heard), trial.now);
        does.iter()
            .filter(|effect| matches!(effect, Effect::Pass { .. }))
            .count()
    };
    let path = || "/a".to_owned();
    for message in [
        ToScreen::ComeForward,
        ToScreen::ShowSettings,
        ToScreen::OpenLoginItems,
        ToScreen::Reveal { path: path() },
        ToScreen::ShowTerminal {
            shell: Some("s".into()),
        },
    ] {
        assert_eq!(passed(&mut trial, message), 0);
    }
    assert_eq!(passed(&mut trial, ToScreen::ToggleTerminal), 1);
    trial.act(OWN, selects("late"));
    assert_eq!(passed(&mut trial, ToScreen::ToggleTerminal), 0);
    trial.hear("m", ToScreen::Taken { app: 1 });
    assert!(!trial.app.screen_of(&host("m")).unwrap().is_welcome());
}

fn find_terminal(value: &serde_json::Value) -> Option<TerminalSnapshot> {
    if let Ok(found) = serde_json::from_value(value.clone()) {
        return Some(found);
    }
    match value {
        serde_json::Value::Array(all) => all.iter().find_map(find_terminal),
        serde_json::Value::Object(all) => all.values().find_map(find_terminal),
        _ => None,
    }
}

#[test]
fn shells_of_another_machine_do_not_show() {
    let sample = include_str!("../../../../protocol/samples.json");
    let samples: serde_json::Value = serde_json::from_str(sample).unwrap();
    let mut terminal = find_terminal(&samples).unwrap();
    let shell = ShellItem {
        id: "s".into(),
        name: "zsh".into(),
        stage: ShellStage::Goes,
        meaning: StateMeaning::Working,
    };
    terminal.tabs = vec![TabItem::Shell { shell }];
    terminal.shell_obstacle = None;
    let json = serde_json::to_string(&terminal).unwrap();
    let left = without_shells(&shown(Part::Terminal, &json)).unwrap();
    let left: TerminalSnapshot = serde_json::from_str(left.body.get()).unwrap();
    assert_eq!(left.tabs, []);
    assert!(left.shell_obstacle.is_some());
}

#[test]
fn what_cannot_be_read_of_another_machine_is_sent_again() {
    let mut trial = Trial::new();
    trial.hear("m", show(vec![shown(Part::Sidebar, "{}")]));
    assert_eq!(trial.told(), ["m: Lost"]);
    let icons = serde_json::to_string(&IconsSnapshot { icons: Vec::new() }).unwrap();
    trial.hear("m", show(vec![shown(Part::Icons, &icons)]));
    let number = 7;
    let ack = ("m".into(), FromScreen::Ack { number });
    assert_eq!(trial.sent, [ack]);
}

#[test]
fn what_is_open_of_a_machine_is_told_to_it_alone() {
    let mut trial = Trial::new();
    let (project, on) = ("x".into(), true);
    trial.act("m", Action::SetInactiveExpanded { project, on });
    let [(id, FromScreen::Opened { .. })] = &trial.sent[..] else {
        panic!("{:?}", trial.sent);
    };
    assert_eq!(id, "m");
}

#[test]
fn what_the_menu_goes_to_is_of_the_machine_of_its_row() {
    let mut trial = Trial::new();
    // All have the same IDs, and the rows of one ID are in the order of the machines.
    trial.act("m", selects("late"));
    trial.told();
    trial.choose(&Command::NextSession);
    assert_eq!(trial.window, "own", "nothing came yet");
    let told = ["n: select late", "m: not front", "n: front"];
    assert_eq!(trial.told(), told);
    trial.choose(&Command::PreviousSession);
    let told = ["m: select late", "n: not front", "m: front"];
    assert_eq!(trial.told(), told);
    trial.choose(&Command::NextWaiting);
    let told = [": select urgent", "m: not front", ": front"];
    assert_eq!(trial.told(), told);
    trial.choose(&Command::NextWaiting);
    let told = ["m: select urgent", ": not front", "m: front"];
    assert_eq!(trial.told(), told);
    trial.choose(&Command::SessionAt(6));
    let told = ["n: select less", "m: not front", "n: front"];
    assert_eq!(trial.told(), told);
    assert_eq!(trial.selected(), ("n".into(), "less".into()));

    for machine in [OWN, "m"] {
        trial.hear(machine, whole("less", &[]));
        assert_eq!(trial.window, "own", "it is of another machine");
    }
    trial.hear("n", whole("less", &[]));
    assert_eq!(trial.window, "n");
}

#[test]
fn a_machine_that_is_away_is_left_by_the_keys_and_not_gone_to() {
    let mut trial = Trial::new();
    trial.visit("m", "urgent");
    trial.lose("m");
    trial.told();
    let can = |trial: &mut Trial, command| {
        let now = trial.now;
        trial.app.menu_item(&command, false, now).is_enabled
    };
    assert!(can(&mut trial, Command::NextWaiting));
    assert!(!can(&mut trial, Command::SessionAt(2)), "that is of it");
    assert!(can(&mut trial, Command::SessionAt(3)));
    trial.choose(&Command::SessionAt(2));
    assert_eq!(trial.told(), [""; 0]);
    trial.choose(&Command::NextWaiting);
    assert_eq!(trial.told(), ["n: select urgent", "n: front"]);
}

#[test]
fn the_user_goes_on_to_another_machine_and_undo_brings_them_back() {
    let mut trial = Trial::new();
    let mut entries = entries();
    entries.sessions.retain(|it| it.item.id != "late");
    entries.selected = None;
    let without = shown(Part::Sidebar, &serde_json::to_string(&entries).unwrap());
    trial.hear(OWN, show(vec![without]));
    let told = [
        "m: select late",
        ": not front",
        "m: front",
        ": GoOnTo { session: Some(\"old\") }",
    ];
    assert_eq!(trial.told(), told, "its next is not to show meanwhile");
    assert_eq!(trial.selected(), ("m".into(), "late".into()));
    trial.hear(OWN, show(vec![lists(Some("old"))]));
    trial.hear("m", whole("late", &[]));
    assert_eq!(trial.told(), [""; 0]);
    assert_eq!(trial.window, "m");

    trial.put_away(OWN, Some("u"));
    trial.choose(&Command::UndoPutAway);
    assert_eq!(trial.told(), [": UndoPutAway { id: \"u\" }"]);
    trial.hear(OWN, show(vec![lists(Some("late"))]));
    let told = [": select late", "m: not front", ": front"];
    assert_eq!(trial.told(), told);
    assert_eq!(trial.window, "own");

    // Not if the user went somewhere since.
    entries.selected = None;
    let without = shown(Part::Sidebar, &serde_json::to_string(&entries).unwrap());
    trial.hear(OWN, show(vec![without]));
    trial.hear("m", whole("late", &[]));
    trial.visit("n", "done");
    trial.told();
    trial.hear(OWN, show(vec![lists(Some("late"))]));
    assert_eq!(trial.told(), [""; 0]);
    assert_eq!(trial.window, "n");
}

#[test]
fn what_is_undone_is_what_the_notice_says_on_its_machine() {
    let mut trial = Trial::new();
    let shown = |trial: &Trial| trial.put_away.clone().unwrap_or_default();
    trial.put_away("m", Some("1"));
    trial.put_away(OWN, Some("2"));
    assert_eq!(shown(&trial), "2", "the last");
    trial.put_away("m", Some("1"));
    assert_eq!(shown(&trial), "2", "that is no news");
    trial.told();
    // The chat and the sidebar tell it as of what is in front.
    let id = "1".into();
    trial.act(OWN, Action::UndoPutAway { id });
    trial.choose(&Command::UndoPutAway);
    let told = [
        "m: UndoPutAway { id: \"1\" }",
        ": UndoPutAway { id: \"2\" }",
    ];
    assert_eq!(trial.told(), told);
    trial.put_away(OWN, None);
    assert_eq!(shown(&trial), "1");
    trial.lose("m");
    assert_eq!(shown(&trial), "");
    let now = trial.now;
    let item = trial.app.menu_item(&Command::UndoPutAway, false, now);
    assert!(!item.is_enabled);
}

#[test]
fn a_text_that_is_written_on_one_machine_has_the_keys_of_undo() {
    let mut trial = Trial::new();
    let has_keys = |trial: &Trial| {
        let shown = trial.app.shown_put_away.as_ref();
        shown.is_some_and(|shown| shown.has_keys)
    };
    trial.visit("m", "late");
    trial.put_away("n", Some("1"));
    assert!(has_keys(&trial));
    trial.act("m", writes("a"));
    assert!(!has_keys(&trial));
    trial.put_away("n", Some("2"));
    let (is_undo, at) = (false, KeysAt::Window);
    trial.on(Event::Pressed(Pressed { is_undo, at }));
    assert!(!has_keys(&trial));
}

#[test]
fn another_machine_copies_only_what_the_user_asked_it_for() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    let copy = |text: &str| ToScreen::Copy { text: text.into() };
    trial.hear("m", copy("a"));
    assert_eq!(trial.copied, [""; 0]);
    let session = || "late".to_owned();
    trial.act("m", Action::CopyFolder { session: session() });
    trial.hear("n", copy("b"));
    trial.hear("m", copy("c"));
    trial.hear("m", copy("d"));
    assert_eq!(trial.copied, ["c"]);
    trial.act("m", Action::CopyFolder { session: session() });
    trial.lose("m");
    trial.connect_again("m");
    trial.hear("m", copy("e"));
    assert_eq!(trial.copied, ["c"], "that was another connection");
    trial.hear(OWN, copy("f"));
    assert_eq!(trial.copied, ["c", "f"]);
}

#[test]
fn a_chat_says_that_a_machine_is_away_only_while_it_is() {
    let mut trial = Trial::new();
    trial.lose("m");
    trial.act("m", selects("done"));
    assert_eq!(trial.says.len(), 1);
    assert_eq!(trial.says[0].0, HostId::Own);
    trial.lose("n");
    trial.connect_again("n");
    assert_eq!(trial.says.len(), 1, "it is about another");
    trial.connect_again("m");
    assert_eq!(trial.says, []);

    trial.visit("m", "late");
    trial.lose("m");
    trial.act("m", says("a"));
    assert_eq!(trial.says.len(), 1);
    trial.connect_again("m");
    assert_eq!(trial.says, []);

    // Once in its own chat, and once in another.
    trial.lose("m");
    trial.act("m", says("a"));
    trial.visit(OWN, "late");
    trial.act("m", selects("late"));
    assert_eq!(trial.says.len(), 2);
    trial.connect_again("m");
    assert_eq!(trial.says, []);

    trial.visit("m", "late");
    let (number, why) = (trial.last_action("m"), Refusal::Busy);
    trial.hear("m", ToScreen::Refused { number, why });
    trial.lose("m");
    trial.connect_again("m");
    assert_eq!(trial.says.len(), 1, "that was something else");
}

fn begins() -> Action {
    Action::NewSession {
        project: Some("x".into()),
        bot: None,
        in_folder: false,
    }
}

impl Trial {
    /// The machine says which session the last action began, or one before that by `ago`.
    fn began(&mut self, machine: &str, ago: u32, session: &str) {
        let number = self.last_action(machine) - ago;
        let session = session.into();
        self.hear(machine, ToScreen::Began { number, session });
    }
}

#[test]
fn what_begins_on_another_machine_shows_once_it_has_it() {
    let mut trial = Trial::new();
    trial.act("m", begins());
    assert_eq!(trial.told(), [format!("m: {:?}", begins())]);
    assert_eq!(trial.selected(), (OWN.into(), "late".into()));
    trial.began("m", 0, "new");
    let told = ["m: select new", ": not front", "m: front"];
    assert_eq!(trial.told(), told);
    trial.hear("m", whole("new", &[]));
    assert_eq!(trial.window, "m");
    assert_eq!(trial.selected(), ("m".into(), "new".into()));

    // One that nothing was said in yet is taken again, so its host shows nothing else.
    trial.visit(OWN, "late");
    trial.act("m", begins());
    trial.began("m", 0, "new");
    assert_eq!(trial.window, "m", "it was there already");

    // To this Mac too.
    trial.act(OWN, begins());
    trial.began(OWN, 0, "new");
    trial.hear(OWN, whole("new", &[]));
    assert_eq!(trial.window, "own");
}

#[test]
fn only_what_the_user_waits_for_takes_them_to_what_began() {
    let mut trial = Trial::new();
    let stays = |trial: &mut Trial, why: &str| {
        assert!(!trial.told().contains(&"m: front".to_owned()), "{why}");
        assert_eq!(trial.window, "own", "{why}");
    };
    trial.act(
        "m",
        Action::RenewConversation {
            session: "late".into(),
        },
    );
    trial.began("m", 0, "new");
    stays(&mut trial, "the user began nothing");
    trial.act("m", begins());
    trial.act("n", begins());
    trial.began("m", 0, "new");
    stays(&mut trial, "the user began another since");
    trial.act("m", begins());
    trial.act("m", begins());
    trial.began("m", 1, "new");
    stays(&mut trial, "it is of the one before");
    trial.act(OWN, selects("old"));
    trial.began("m", 0, "new");
    stays(&mut trial, "the user went elsewhere");
    trial.act("m", begins());
    let (number, why) = (trial.last_action("m"), Refusal::Busy);
    trial.hear("m", ToScreen::Refused { number, why });
    trial.began("m", 0, "new");
    stays(&mut trial, "it was refused");
    trial.act("m", begins());
    trial.lose("m");
    trial.connect_again("m");
    trial.began("m", 0, "new");
    stays(&mut trial, "that was another connection");
    trial.lose("m");
    trial.act("m", begins());
    assert_eq!(trial.says.len(), 1, "the user reads that it is not done");
    assert_eq!(trial.says[0].0, HostId::Own);
}

#[test]
fn what_begins_while_another_is_on_its_way_shows_in_its_place() {
    let mut trial = Trial::new();
    trial.act("m", selects("old"));
    trial.wait();
    assert!(trial.window.starts_with("only"));
    trial.act("m", begins());
    trial.began("m", 0, "new");
    trial.hear("m", whole("new", &[]));
    assert_eq!(trial.window, "m");
}

#[test]
fn another_machine_opens_only_pages_that_the_user_asked_it_for() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    let page = |url: &str| ToScreen::OpenUrl { url: url.into() };
    let asks = || Action::OpenPull {
        session: "late".into(),
    };
    trial.hear("m", page("https://example.com/1"));
    assert_eq!(trial.opened, [""; 0]);
    trial.act("m", asks());
    trial.hear("n", page("https://example.com/2"));
    trial.hear("m", ToScreen::Copy { text: "a".into() });
    trial.hear("m", page("https://example.com/3"));
    trial.hear("m", page("https://example.com/4"));
    assert_eq!(trial.opened, ["https://example.com/3"]);
    assert_eq!(trial.copied, [""; 0]);
    for url in [
        "file:///etc/hosts",
        "mailto:a@example.com",
        "ssh://example.com",
        "https://github.com@example.com",
    ] {
        trial.act("m", asks());
        trial.hear("m", page(url));
    }
    assert_eq!(trial.opened.len(), 1);
    assert_eq!(trial.says, []);
    trial.act("m", asks());
    trial.hear("m", page("http://localhost:3000"));
    assert_eq!(trial.opened.len(), 1, "here it is another page");
    assert_eq!(trial.says.len(), 1);
    trial.act("m", asks());
    trial.lose("m");
    trial.connect_again("m");
    trial.hear("m", page("https://example.com/5"));
    assert_eq!(trial.opened.len(), 1, "that was another connection");
    trial.hear(OWN, page("http://localhost:3000"));
    assert_eq!(trial.opened.len(), 2);
}

#[test]
fn a_project_is_removed_on_its_machine() {
    let mut trial = Trial::new();
    let option = ProjectOption {
        id: "x".into(),
        name: "x".into(),
        path: "~/x".into(),
        can_be_removed: true,
    };
    for machine in [OWN, "m"] {
        let menus = Box::new(Menus {
            projects: vec![option.clone()],
            ..Menus::default()
        });
        trial.hear(machine, ToScreen::Menus { menus });
    }
    let rows = trial.app.rows(List::Projects);
    let [Row::Item(_, own), Row::Item(title, other)] = &rows[..] else {
        panic!("{rows:?}");
    };
    assert!(title.contains('m'), "{title}");
    trial.told();
    trial.choose(other);
    let removes = Action::RemoveProject {
        project: "x".into(),
    };
    assert_eq!(trial.told(), [format!("m: {removes:?}")]);
    trial.lose("m");
    let now = trial.now;
    let mut can = |command| trial.app.menu_item(command, false, now).is_enabled;
    assert_eq!([can(own), can(other)], [true, false]);
}

#[test]
fn an_image_goes_only_to_the_machine_whose_session_it_is_for() {
    let mut trial = Trial::new();
    for machine in ["m", "n", OWN] {
        trial.visit(machine, "late");
        trial.told();
        trial.act(machine, pastes(&format!("of {machine}")));
        assert_eq!(trial.told(), [format!("{machine}: bring to late")]);
        let sent = pair(machine, &format!("of {machine}"));
        assert_eq!(trial.images(), [sent], "the others go on");
    }
    trial.act("m", pastes("next of m"));
    assert_eq!(trial.images(), [], "one after another to a machine");

    let (session, id) = ("late".into(), trial.id("of n"));
    trial.act("n", Action::StopBringing { session, id });
    assert_eq!(trial.images(), [pair("n", "stop")]);
    let id = trial.id("of m");
    trial.hear("n", ToScreen::Brought { id: id.clone() });
    assert_eq!(trial.images(), [], "it is not of that machine");
    trial.hear("m", ToScreen::Brought { id });
    let goes_on = [pair("m", "stop"), pair("m", "next of m")];
    assert_eq!(trial.images(), goes_on);
}

#[test]
fn an_image_that_was_cut_off_goes_again_on_the_next_connection() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    trial.act("m", pastes("a"));
    let first = trial.id("a");
    trial.lose("m");
    trial.images();
    trial.told();

    trial.act("m", pastes("b"));
    assert_eq!((trial.told(), trial.images()), (vec![], vec![]));
    let not_connected = NotDone::NotConnected.words().unwrap();
    assert_eq!(trial.not_done, [(host("m"), not_connected)]);

    trial.ids.clear();
    trial.connect_again("m");
    let told = trial.told();
    let count = told.iter().filter(|it| *it == "m: bring to late").count();
    assert_eq!(count, 1, "{told:?}");
    assert_eq!(trial.images(), [pair("m", "a")]);
    assert_eq!(trial.id("a"), first);
}

#[test]
fn an_image_that_is_not_wanted_any_more_while_its_machine_is_away_does_not_go_again() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    trial.act("m", pastes("a"));
    trial.lose("m");
    trial.images();
    let (session, id) = ("late".into(), trial.id("a"));
    trial.act("m", Action::StopBringing { session, id });
    trial.connect_again("m");
    assert_eq!(trial.images(), []);
}

fn with_sheets(change: impl FnOnce(&mut SidebarEntries)) -> ToScreen<Shown> {
    let mut entries = entries();
    change(&mut entries);
    let json = serde_json::to_string(&entries).unwrap();
    show(vec![shown(Part::Sidebar, &json)])
}

fn memory(id: &str) -> MemorySheet {
    MemorySheet {
        id: id.into(),
        bot: BotItem {
            id: "b".into(),
            name: "b".into(),
            symbol: BotSymbol::Glasses,
        },
        path: String::new(),
        pages: Vec::new(),
        problem: None,
    }
}

impl Trial {
    /// Whose sheets show, the ID of that with the memory, and whether the machine is away.
    fn sheets(&self) -> (Option<&str>, Option<&str>, bool) {
        let sheets = &self.lists.as_ref().unwrap().sheets;
        let memory = sheets.memory.as_ref().map(|it| &*it.id);
        (sheets.machine.as_deref(), memory, sheets.is_away)
    }
}

#[test]
fn a_sheet_of_a_machine_shows_whatever_is_in_front() {
    let mut trial = Trial::new();
    let edits = Action::EditCommands {
        project: "x".into(),
    };
    trial.act("m", edits.clone());
    assert_eq!(trial.told(), [format!("m: {edits:?}")]);
    assert_eq!(trial.sheets(), (None, None, false));
    trial.hear("m", with_sheets(|it| it.memory = Some(memory("1"))));
    assert_eq!(trial.sheets(), (Some("m"), Some("1"), false));
    assert_eq!(trial.window, "own");
    for machine in [OWN, "n"] {
        trial.hear(machine, with_sheets(|it| it.memory = Some(memory("1"))));
        assert_eq!(trial.sheets().0, Some("m"), "what is open stays");
    }
    trial.hear("m", with_sheets(|_| {}));
    assert_eq!(trial.sheets(), (None, Some("1"), false), "now the others");
    trial.hear(OWN, with_sheets(|_| {}));
    assert_eq!(trial.sheets(), (Some("n"), Some("1"), false));
}

#[test]
fn a_sheet_can_be_closed_without_its_machine() {
    let mut trial = Trial::new();
    let has_memory = || with_sheets(|it| it.memory = Some(memory("1")));
    let closes = || Action::CloseMemory { sheet: "1".into() };
    trial.hear("m", has_memory());
    trial.lose("m");
    assert_eq!(trial.sheets(), (Some("m"), Some("1"), true));
    trial.connect_again("m");
    assert_eq!(trial.sheets(), (Some("m"), Some("1"), false));
    trial.lose("m");
    trial.act("m", closes());
    assert_eq!(trial.sheets(), (None, None, false));
    assert_eq!(trial.says, [], "it is done");
    trial.told();
    trial.connect_again("m");
    let told = trial.told();
    assert!(told.contains(&format!("m: {:?}", closes())), "{told:?}");
    trial.hear("m", has_memory());
    assert_eq!(trial.sheets().1, None, "it did not hear of that yet");
    trial.hear("m", with_sheets(|it| it.memory = Some(memory("2"))));
    assert_eq!(trial.sheets().1, Some("2"));
    trial.told();
    trial.lose("m");
    trial.connect_again("m");
    let told = trial.told();
    assert!(!told.contains(&format!("m: {:?}", closes())), "{told:?}");
}

#[test]
fn the_schedules_of_one_bot_can_be_of_another_machine() {
    let mut trial = Trial::new();
    let list = |only_bot: Option<&str>| {
        let only_bot = only_bot.map(str::to_owned);
        with_sheets(|it| {
            it.place = SidebarPlace::Schedules;
            it.schedules = Some(ScheduleList {
                only_bot,
                items: Vec::new(),
                is_lost: false,
            });
        })
    };
    let only = |trial: &Trial| {
        let lists = trial.lists.as_ref().unwrap();
        lists.schedules.as_ref().map(|it| it.only_bot.clone())
    };
    let of_bot = Action::ShowSchedules {
        project: None,
        bot: Some("b".into()),
    };
    let shows = |on: &str| {
        let place = SidebarPlace::Schedules;
        format!("{on}: {:?}", Action::ShowPlace { place })
    };
    trial.act("m", of_bot.clone());
    assert_eq!(trial.told(), [shows(OWN), format!("m: {of_bot:?}")]);
    trial.hear(OWN, list(None));
    assert_eq!(only(&trial), Some(None), "that of the bot is to come");
    assert_eq!(trial.told(), [shows("n")]);
    trial.hear("m", list(Some("B")));
    assert_eq!(only(&trial), Some(Some("B".into())));

    let place = SidebarPlace::Schedules;
    trial.act(OWN, Action::ShowPlace { place });
    trial.hear(OWN, list(None));
    assert_eq!(only(&trial), Some(None));
    assert!(trial.told().contains(&shows("m")), "it lists all again");
    trial.lose("m");
    trial.act("m", of_bot);
    assert_eq!(trial.told(), [""; 0]);
}

#[test]
fn a_new_schedule_is_of_this_mac_unless_another_was_chosen() {
    let mut trial = Trial::new();
    trial.visit("m", "late");
    trial.told();
    let edits = Action::EditSchedule { schedule: None };
    trial.choose(&Command::NewSchedule);
    trial.act("m", edits.clone());
    let told = [format!(": {edits:?}"), format!("m: {edits:?}")];
    assert_eq!(trial.told(), told);
}
