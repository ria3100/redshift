// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What would be cut off if the host ended now, and ending it once nothing would be.

use std::time::{Duration, Instant};

use redshift_core::workspace::{Activity, Session};
use redshift_os::after;

use super::schedule::is_booked;
use super::screen::{Screen, ScreenId};
use super::{Live, State, now, refresh_soon, with};
use crate::snapshot::{activity_of, count};
use redshift_protocol::contract::{DepartureItem, DepartureStage};
use redshift_protocol::message::{ToScreen, Wish, Work};

/// How long nothing has to go on before the app is told: more often follows soon, and the user may
/// read what came of the work and ask for more.
const QUIET: Duration = Duration::from_secs(10);
/// Seconds between looks.
const TICK: f64 = 1.0;

/// The user wants the app to quit once the work is done. Nothing begins by itself until then.
pub(super) struct Departing {
    /// Tells it from another wish.
    serial: u64,
    wish: Wish,
    quiet: Option<Quiet>,
    /// The app was told to quit.
    is_told: bool,
    /// The user is in a dialog that only the app knows of.
    is_in_use: bool,
}

/// Nothing goes on, and the user did nothing.
struct Quiet {
    since: Instant,
    /// At the shells, asked for once that was long enough: something may have begun there since the
    /// last ones.
    looks: Option<Vec<(String, u64)>>,
}

/// What would be cut off if the host ended now.
pub fn work() -> Work {
    with(|state| state.work()).unwrap_or_default()
}

/// The app is to be told once the work is done, or not any more. Only the window's app can ask for
/// that, as only it ends the host.
pub fn depart(at: ScreenId, wish: Option<Wish>) {
    if at.is_far() {
        return;
    }
    with(|state| match wish {
        Some(wish) => state.depart(wish),
        None => state.stay(),
    });
    refresh_soon();
}

/// The app cannot quit now, as the user is in a dialog of its own.
pub fn in_use(at: ScreenId) {
    if at.is_far() {
        return;
    }
    with(|state| {
        if let Some(departing) = &mut state.departing {
            departing.is_in_use = true;
        }
    });
    refresh_soon();
}

/// The user did something in a screen.
pub fn user_acted() {
    with(|state| {
        if let Some(departing) = &mut state.departing {
            departing.quiet = None;
        }
    });
}

fn look_later(serial: u64) {
    after(TICK, move || {
        let goes_on = with(|state| {
            state.look_at_departure(Instant::now());
            let departing = state.departing.as_ref();
            departing.is_some_and(|departing| departing.serial == serial)
        });
        if goes_on == Some(true) {
            look_later(serial);
        }
    });
}

impl State {
    /// The only place that tells what is not done yet.
    pub(super) fn work(&self) -> Work {
        let mut work = Work {
            runs: self.operations.active_that_end(),
            stays: self.operations.active_that_stay(),
            shells: self.shells.at_work(),
            has_others: self.has_other_work(),
            is_unsaved: self.saving.is_troubled(),
            ..Work::default()
        };
        for session in &self.workspace.sessions {
            match self.activity_to_end(session) {
                Activity::NeedsApproval => {
                    work.agents += 1;
                    work.waiting += 1;
                }
                Activity::Working => work.agents += 1,
                Activity::Idle => {
                    // A watch goes on after a restart without asking.
                    let is_for_watch = session.limit.is_some_and(|limit| limit.for_watch);
                    work.booked += usize::from(is_booked(session) && !is_for_watch);
                }
            }
        }
        work
    }

    /// Between two turns nothing goes on for a moment, although more is about to.
    fn activity_to_end(&self, session: &Session) -> Activity {
        // It may never end, and all that the user said since is kept.
        if self
            .lives
            .get(&session.id)
            .is_some_and(Live::can_force_stop)
        {
            return Activity::Idle;
        }
        let activity = activity_of(&self.lives, &session.id);
        let is_about_to = || {
            let now = now();
            let limit = session.limit;
            let has_next = session.queue.goes_on() && !limit.is_some_and(|limit| limit.waits(now));
            let is_due = limit.is_some_and(|limit| limit.is_due(now));
            (has_next || is_due) && self.can_hear(&session.id)
        };
        if activity == Activity::Idle && is_about_to() {
            Activity::Working
        } else {
            activity
        }
    }

    /// Something besides agents and commands that would be left in between.
    fn has_other_work(&self) -> bool {
        !self.removals.is_empty()
            || self.clearing.is_some()
            || self.scheduling.is_beginning()
            || self.saving.is_awaited()
            || self.pull_views.is_writing()
            || self.lives.values().any(Live::has_other_work)
    }

    /// Nothing is to begin by itself.
    pub(super) fn is_departing(&self) -> bool {
        self.departing.is_some()
    }

    pub(super) fn depart(&mut self, wish: Wish) {
        self.next_serial += 1;
        let serial = self.next_serial;
        self.departing = Some(Departing {
            serial,
            wish,
            quiet: None,
            is_told: false,
            is_in_use: false,
        });
        look_later(serial);
    }

    /// What was held back begins.
    pub(super) fn stay(&mut self) {
        if self.departing.take().is_some() {
            self.look_at_clock();
            self.look_next();
        }
    }

    pub(super) fn look_at_departure(&mut self, now: Instant) {
        let Some(departing) = &self.departing else {
            return;
        };
        // First, as what runs in a shell is replaced with the look.
        let looks = departing.quiet.as_ref().and_then(|it| it.looks.as_ref());
        let has_looked = looks.is_some_and(|looks| self.shells.have_looked(looks));
        let work = self.work();
        let is_done = !work.goes_on()
            && !work.is_unsaved
            && !self.has_dialog()
            && !departing.waits_for_programs(&work);
        let Some(departing) = &mut self.departing else {
            return;
        };
        if !is_done {
            departing.quiet = None;
            departing.is_told = false;
            return;
        }
        let quiet = departing.quiet.get_or_insert(Quiet {
            since: now,
            looks: None,
        });
        if departing.is_told || now.saturating_duration_since(quiet.since) < QUIET {
            return;
        }
        let shells = &self.shells;
        let looks = quiet.looks.get_or_insert_with(|| shells.ask_looks());
        if has_looked || looks.is_empty() {
            departing.is_told = true;
            self.send_to(ScreenId::WINDOW, ToScreen::Done);
        }
    }

    /// The user has a dialog or a sheet before them, whose text or answer would be lost.
    fn has_dialog(&self) -> bool {
        let departing = self.departing.as_ref();
        departing.is_some_and(|departing| departing.is_in_use)
            || self.screens.iter().any(Screen::has_dialog)
    }

    pub(super) fn departure_item(&self, screen: &Screen) -> Option<DepartureItem> {
        let departing = self.departing.as_ref()?;
        let work = self.work();
        let stage = if work.waiting > 0 {
            DepartureStage::Waits
        } else if work.goes_on() {
            DepartureStage::Works
        } else if departing.waits_for_programs(&work) {
            DepartureStage::Programs
        } else if work.is_unsaved {
            DepartureStage::Unsaved
        } else if self.has_dialog() {
            DepartureStage::Edits
        } else {
            DepartureStage::Ending
        };
        Some(DepartureItem {
            purpose: departing.wish.purpose.clone(),
            stage,
            waiting: count(work.waiting),
            can_go_to: self.next_asking(screen.id).is_some(),
            can_change: !screen.id.is_far(),
        })
    }

    /// The next session after the one selected on the screen that an agent waits for the user in.
    pub(super) fn next_asking(&self, at: ScreenId) -> Option<String> {
        let mut found = (self.workspace).attention(|session| activity_of(&self.lives, session));
        found.retain(|session| self.activity_to_end(session) == Activity::NeedsApproval);
        self.after_selected(at, &found)
    }
}

impl Departing {
    fn waits_for_programs(&self, work: &Work) -> bool {
        let mut all = work.shells.iter().flatten();
        all.any(|program| !self.wish.agreed.contains(&program.id))
    }
}

impl Live {
    fn has_other_work(&self) -> bool {
        self.judges
            || !self.attaching.is_empty()
            || !self.held.is_empty()
            || self.publish.pushing
            || self.redo.as_ref().is_some_and(|redo| redo.runs)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_agent::Approval;
    use redshift_core::limit::{Limit, Stage};
    use redshift_core::queue::Queued;
    use redshift_core::timeline::{Item, ToolKind};
    use redshift_core::workspace::Outcome;

    use super::super::question::{About, Questions};
    use super::super::rewind::{Purpose, Redo};
    use super::super::testing::{open, shows, take, with_sessions};
    use super::*;
    use redshift_protocol::contract::{Action, Departure, Writing};
    use redshift_protocol::message::{FromScreen, Revision};

    const AT: ScreenId = ScreenId::WINDOW;
    /// What goes on, and how it begins.
    type Case = (&'static str, fn(&mut Live));

    const SECOND: Duration = Duration::from_secs(1);

    struct App {
        state: State,
        data: PathBuf,
        now: Instant,
    }

    impl App {
        /// Nothing goes on, and the app is to quit.
        fn new() -> Self {
            let (mut state, data) = with_sessions();
            state.depart(wish());
            let now = Instant::now();
            Self { state, data, now }
        }

        fn live(&mut self, session: &str) -> &mut Live {
            self.state.lives.get_mut(session).unwrap()
        }

        fn goes_on(&self) -> bool {
            self.state.work().goes_on()
        }

        /// Looks each second, and returns whether the app is told in that time.
        fn passes(&mut self, seconds: u32) -> bool {
            for _ in 0..seconds {
                self.now += SECOND;
                self.state.look_at_departure(self.now);
            }
            shows(&mut self.state, AT);
            take(&mut self.state, AT).contains(&ToScreen::Done)
        }

        fn item(&self, at: ScreenId) -> Option<DepartureItem> {
            self.state
                .chat(self.state.screens.get(at).unwrap())
                .departure
        }

        fn stage(&self) -> DepartureStage {
            self.item(AT).unwrap().stage
        }

        fn queue(&mut self, session: &str) {
            let entry = self.state.workspace.session_mut(session).unwrap();
            entry.queue.push(Queued {
                id: "q".into(),
                text: "Next".into(),
                mentions: Vec::new(),
                attachments: Vec::new(),
                quotes: None,
                asks: None,
            });
        }

        fn limit(&mut self, session: &str, stage: Stage) {
            self.limit_of(session, stage, false);
        }

        fn limit_of(&mut self, session: &str, stage: Stage, for_watch: bool) {
            self.state.workspace.session_mut(session).unwrap().limit = Some(Limit {
                resets_at: now(),
                stage,
                refused: 0,
                for_watch,
                frees_queue: false,
            });
        }
    }

    fn wish() -> Wish {
        Wish {
            purpose: Departure::Quit,
            agreed: Vec::new(),
        }
    }

    fn redo() -> Redo {
        let mut redo = Redo::new(Purpose::Undo, None, false);
        redo.runs = true;
        redo
    }

    fn approval() -> Approval {
        Approval {
            id: "1".into(),
            tool: "Bash".into(),
            kind: ToolKind::Command,
            detail: String::new(),
            text: String::new(),
            reason: None,
            session_scope: Vec::new(),
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    #[test]
    fn what_would_be_cut_off_is_waited_for() {
        let mut app = App::new();
        assert!(!app.goes_on());
        let cases: [Case; 5] = [
            ("an agent", |it| it.working_since = Some(1)),
            ("files to attach", |it| {
                let files = super::super::bring::Coming::files("f".into(), ScreenId::WINDOW);
                it.attaching.push(files);
            }),
            ("a push", |it| it.publish.pushing = true),
            ("what the watch left", |it| it.judges = true),
            ("starting over", |it| it.redo = Some(redo())),
        ];
        for (what, begin) in cases {
            begin(app.live("b"));
            assert!(app.goes_on(), "{what}");
            assert!(!app.passes(20), "{what}");
            *app.live("b") = Live::default();
            assert!(!app.goes_on(), "{what}");
        }
    }

    #[test]
    fn what_the_user_is_writing_is_not_waited_for() {
        let mut app = App::new();
        let writing = Writing::Message {
            text: "Then".into(),
            mentions: Vec::new(),
        };
        let revision = Revision::new(Vec::new());
        app.state.write(AT, "a", writing, &revision);
        assert!(app.state.drafts.has_any("a"));
        assert!(!app.state.is_at_rest("a"), "that is another question");
        assert!(app.passes(11));
    }

    #[test]
    fn the_next_message_of_a_queue_is_waited_for_between_two_turns() {
        let mut app = App::new();
        app.queue("b");
        assert_eq!(app.live("b").activity(), Activity::Idle);
        assert_eq!(app.state.work().agents, 1);
        let entry = app.state.workspace.session_mut("b").unwrap();
        entry.queue.hold();
        assert!(!app.goes_on(), "the user has to let it go on");
        app.state.workspace.session_mut("b").unwrap().queue.resume();
        let stage = Stage::Booked { at: i64::MAX };
        app.limit("b", stage);
        assert!(!app.goes_on(), "it waits for the reset");
    }

    #[test]
    fn a_limit_is_waited_for_only_once_it_is_over() {
        let mut app = App::new();
        app.limit("b", Stage::Booked { at: now() + 3600 });
        let work = app.state.work();
        assert_eq!((work.booked, work.goes_on()), (1, false));
        app.limit("b", Stage::Booked { at: now() - 1 });
        let work = app.state.work();
        assert_eq!((work.booked, work.agents), (0, 1), "it is about to go on");
    }

    #[test]
    fn only_what_asks_after_a_restart_is_told_as_waiting_for_a_limit() {
        let mut app = App::new();
        let stage = Stage::Booked { at: now() + 3600 };
        app.limit_of("b", stage, true);
        assert_eq!(app.state.work(), Work::default());
        app.limit("a", stage);
        assert_eq!(app.state.work().booked, 1);
        for (session, asks) in [("a", Some(Stage::Asks)), ("b", Some(stage))] {
            let limit = app.state.workspace.session(session).unwrap().limit;
            let restored = limit.and_then(Limit::restored);
            assert_eq!(restored.map(|limit| limit.stage), asks);
        }
    }

    #[test]
    fn an_agent_that_ignores_the_stop_is_not_waited_for() {
        let mut app = App::new();
        let live = app.live("b");
        live.exchange.timeline.push(Item::user("Fix it"));
        live.working_since = Some(1);
        app.state.stop("b");
        assert!(app.goes_on(), "it has time to answer");
        let serial = app.state.next_serial;
        app.state.stop_is_late("b", serial);
        assert!(!app.goes_on());
        assert!(app.passes(11));
    }

    #[test]
    fn the_app_is_told_once_after_ten_quiet_seconds() {
        let mut app = App::new();
        app.live("a").working_since = Some(1);
        assert!(!app.passes(60));
        assert_eq!(app.stage(), DepartureStage::Works);
        app.live("a").working_since = None;
        assert_eq!(app.stage(), DepartureStage::Ending);
        assert!(!app.passes(10), "ten seconds are not over");
        // As `user_acted` does.
        app.state.departing.as_mut().unwrap().quiet = None;
        assert!(!app.passes(10), "the user did something");
        assert!(app.passes(1));
        assert!(!app.passes(60), "once");
    }

    #[test]
    fn a_dialog_that_only_the_app_knows_of_is_waited_for_too() {
        let mut app = App::new();
        assert!(app.passes(11));
        app.state.departing.as_mut().unwrap().is_in_use = true;
        assert_eq!(app.stage(), DepartureStage::Edits);
        assert!(!app.passes(60));
        app.state.depart(wish());
        assert_eq!(app.stage(), DepartureStage::Ending, "it is closed");
        assert!(app.passes(11));
    }

    #[test]
    fn a_session_that_asks_is_waited_for_and_can_be_gone_to() {
        let mut app = App::new();
        for session in ["b", "c"] {
            app.live(session).exchange.approvals.push(approval());
        }
        let item = app.item(AT).unwrap();
        assert_eq!(item.stage, DepartureStage::Waits);
        assert_eq!((item.waiting, item.can_go_to), (2, true));
        assert!(!app.passes(3600), "however long that takes");

        // Another that is done is not one of them.
        let done = app.state.workspace.session_mut("a").unwrap();
        done.unseen = Some(Outcome::Done);
        let mut gone_to = Vec::new();
        for _ in 0..3 {
            app.state.perform(AT, Action::NextAsking);
            gone_to.push(app.state.screens.selected(AT).unwrap().to_owned());
        }
        assert_eq!(gone_to[0], gone_to[2]);
        gone_to.sort();
        gone_to.dedup();
        assert_eq!(gone_to, ["b", "c"]);
    }

    #[test]
    fn an_open_dialog_is_waited_for() {
        let mut app = App::new();
        let session = "a".to_owned();
        app.state.ask_user(AT, About::Rename { session });
        assert_eq!(app.stage(), DepartureStage::Edits);
        assert!(!app.passes(60));
        assert!(!app.goes_on(), "it would not be cut off");
        app.state.screens.get_mut(AT).unwrap().questions = Questions::default();
        assert_eq!(app.stage(), DepartureStage::Ending);
        assert!(app.passes(11));
    }

    #[test]
    fn only_the_window_decides_and_the_others_see_it() {
        let mut app = App::new();
        let far = app.state.screens.add(None);
        open(&mut app.state, far);
        assert!(app.item(AT).unwrap().can_change);
        assert!(!app.item(far).unwrap().can_change);
        app.state.close_screen(far);
        assert!(app.state.is_departing());
        app.state.close_screen(AT);
        assert!(!app.state.is_departing(), "nobody would quit");
    }

    #[test]
    fn only_what_the_user_does_begins_the_wait_anew() {
        let act = FromScreen::Act {
            number: 1,
            action: Box::new(Action::NextWaiting),
            sent: None,
        };
        assert!(act.is_by_user());
        assert!(FromScreen::Activated.is_by_user());
        for own in [
            FromScreen::Ack { number: 1 },
            FromScreen::Ping,
            FromScreen::Pong,
            FromScreen::AskPicture {
                session: "a".into(),
                path: "a".into(),
            },
            FromScreen::CameForward,
        ] {
            assert!(!own.is_by_user(), "{own:?}");
        }
    }
}
