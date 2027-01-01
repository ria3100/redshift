// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Watching pull requests: looks at them in turn, lets the agent work on what is wrong, and pushes
//! or leaves that to the user.

use std::collections::HashMap;
use std::path::Path;

use std::time::Instant;

use redshift_core::attention::Alert;
use redshift_core::log;
use redshift_core::text::visible;
use redshift_core::timeline::{Item, Reason};
use redshift_core::watch::{
    Heard, Input, Local, Remark, Rounds, Seen, Turn, TurnResult, Wait, Watch,
};
use redshift_core::workspace::{Activity, Outcome, Place, Session};
use redshift_os::{after, on_main};

use super::screen::ScreenId;
use super::{From, Message, State, now, refresh_soon, with};
use crate::github::Trouble;
use crate::leftovers;
use crate::process::tail_of;
use crate::snapshot::activity_of;
use crate::watch::{self, Left, Look, Looked, Permissions};
use redshift_protocol::contract::Action;
use redshift_protocol::message::ToScreen;

/// Seconds between questions whose turn it is. One look runs at a time.
const TICK: f64 = 10.0;
/// Checks, and comments, that go into one message to the agent. The rest follow with the next.
const MOST_PROBLEMS: usize = 20;
/// Comments that the screen lists without the agent working on them.
const MOST_SHOWN: usize = 30;

/// What is known of a watched pull request while the app runs.
#[derive(Default)]
pub(crate) struct View {
    pub(crate) wait: Option<Wait>,
    /// Why the last look had no answer.
    pub(crate) trouble: Option<Trouble>,
    /// Checks were cancelled or wait for a person.
    pub(crate) checks_held: bool,
    /// Comments of people who cannot write to the repository, or of whom that is not known.
    pub(crate) others: Vec<Remark>,
    /// There is more than was read.
    pub(crate) cut: bool,
    /// Since when checks of this commit have been seen running.
    checks_run: Option<(String, i64)>,
}

#[derive(Default)]
pub(crate) struct Watching {
    pub(super) rounds: Rounds,
    looks: bool,
    permissions: Permissions,
    pub(crate) views: HashMap<String, View>,
}

/// Looks at one watched pull request after the other, and asks how the others are, as long as the
/// app runs.
pub(super) fn start() {
    after(tick(), || {
        with(|state| {
            state.look_next();
            state.read_pulls();
        });
        start();
    });
}

/// `REDSHIFT_DEBUG_WATCH` makes a debug build look all the time.
fn tick() -> f64 {
    if hurries() { 2.0 } else { TICK }
}

fn hurries() -> bool {
    cfg!(debug_assertions) && std::env::var_os("REDSHIFT_DEBUG_WATCH").is_some()
}

impl State {
    /// Shows a comment in the browser.
    pub(super) fn open_remark(&mut self, at: ScreenId, session: &str, remark: &str) {
        let url = || {
            let host = &self.workspace.session(session)?.watch.as_ref()?.host;
            let others = &self.watching.views.get(session)?.others;
            let url = &others.iter().find(|other| other.id == remark)?.url;
            url.starts_with(&format!("https://{host}/"))
                .then(|| url.clone())
        };
        if let Some(url) = url() {
            self.send_to(at, ToScreen::OpenUrl { url });
        }
    }

    /// The session's watch, unless it is over.
    pub(super) fn watch(&self, session: &str) -> Option<&Watch> {
        let watch = self.workspace.session(session)?.watch.as_ref();
        watch.filter(|watch| watch.is_on())
    }

    fn watch_mut(&mut self, session: &str) -> Option<&mut Watch> {
        let watch = self.workspace.session_mut(session)?.watch.as_mut();
        watch.filter(|watch| watch.is_on())
    }

    pub(super) fn perform_watch(&mut self, action: Action) {
        match action {
            Action::SetWatch { session, on } => {
                let live = self.lives.get(&session).filter(|_| on);
                let new = live.and_then(|live| live.publish.watch());
                let Some(entry) = self.workspace.session_mut(&session) else {
                    return;
                };
                if !on {
                    entry.end_watch();
                } else if let Some(mut new) = new {
                    new.auto_push = self.agents.settings.auto_push;
                    entry.begin_watch(new);
                } else {
                    return;
                }
                self.watching.views.remove(&session);
                self.watching.rounds.hurry(&session);
                self.look_next();
                if !on {
                    self.show_once_saved();
                }
            }
            Action::ResumeWatch { session } => {
                if let Some(watch) = self.watch_mut(&session) {
                    watch.resume();
                    self.watching.rounds.hurry(&session);
                    self.look_next();
                }
            }
            Action::RetryWatch { session } => {
                if let Some(watch) = self.watch_mut(&session) {
                    watch.retry();
                    self.watching.rounds.hurry(&session);
                    self.look_next();
                }
            }
            Action::SetAutoPush { session, on } => {
                if let Some(watch) = self.watch_mut(&session) {
                    watch.auto_push = on;
                }
                if !on {
                    self.show_once_saved();
                }
            }
            Action::DeclineWatch { session } => {
                let live = self.lives.get(&session);
                let offered = live.and_then(|live| live.publish.watch());
                if let Some(entry) = self.workspace.session_mut(&session)
                    && let Some(offered) = offered
                {
                    entry.watch_answered = Some(offered.pull);
                }
            }
            _ => {}
        }
    }

    fn stirs(&self, session: &str) -> u64 {
        self.lives.get(session).map_or(0, |live| live.stirs)
    }

    /// Something of the session began or ended, so what was read before may no longer be so.
    pub(super) fn stir(&mut self, session: &str) {
        if let Some(live) = self.lives.get_mut(session) {
            live.stirs += 1;
        }
    }

    pub(super) fn look_next(&mut self) {
        if self.watching.looks || self.is_departing() {
            return;
        }
        let watched: Vec<&str> = self
            .workspace
            .sessions
            .iter()
            .filter(|session| session.watch.as_ref().is_some_and(Watch::is_on))
            .map(|session| session.id.as_str())
            .collect();
        if hurries() {
            for session in &watched {
                self.watching.rounds.hurry(session);
            }
        }
        let Some(session) = self.watching.rounds.next(&watched, now()) else {
            return;
        };
        let (Some(folder), Some(watch)) = (self.folder(&session), self.watch(&session).cloned())
        else {
            return;
        };
        let known = self.known(&session);
        let stirs = self.stirs(&session);
        let permissions = std::mem::take(&mut self.watching.permissions);
        self.watching.looks = true;
        crate::work::spawn(move || {
            if !leftovers::wait() {
                return;
            }
            let looked = watch::look(&folder, &watch, known, permissions);
            on_main(move || {
                with(|state| state.looked(&session, watch.pull, stirs, looked));
                refresh_soon();
            });
        });
    }

    fn looked(&mut self, session: &str, pull: u32, stirs: u64, mut looked: Looked) {
        if let Ok(look) = &mut looked.result {
            self.pull_views.without_reran(&mut look.seen);
        }
        self.watching.looks = false;
        self.watching.permissions = looked.permissions;
        if looked.heard == Heard::Limit {
            self.marks.rounds.pause(now());
        }
        let unchanged = self.stirs(session) == stirs;
        // Turned off meanwhile, or turned on for another one.
        let Some(watch) = self.watch_mut(session).filter(|watch| watch.pull == pull) else {
            return;
        };
        let Look {
            mut seen,
            own,
            local,
        } = match looked.result {
            Ok(look) => look,
            Err(trouble) => {
                log::could_not_for("look at a pull request", format_args!("{trouble:?}"));
                self.watching.rounds.heard(session, looked.heard, now());
                let view = self.watching.views.entry(session.to_owned()).or_default();
                view.trouble = Some(trouble);
                return;
            }
        };
        let stuck = watch.observe(&seen, now());
        let at = watch.pull_ref();
        if local.unpushed == 0 && local.branch == watch.branch && unchanged {
            watch.pushed();
        }
        self.watching.rounds.heard(session, looked.heard, now());
        // What the user said from here is for the others on GitHub.
        let said = &mut self.workspace.said;
        let arrived = said.look_for(&at, |letter| watch::found(letter, &own));
        seen.remarks.retain(|remark| !said.has(&at, &remark.id));
        self.end_replies(&at, &arrived);
        self.view(session, &seen);
        if seen.ended.is_some() {
            self.settle_selected();
            self.read_publish(session);
        } else if stuck {
            self.tell(session, Alert::Stuck);
        }
        // What is on its way may be among the comments, and its ID is not known yet. So may be what
        // is about to run again among the checks that failed.
        let is_written = self.pull_views.is_posting(&at) || self.pull_views.is_rerunning(&at);
        if unchanged && !self.is_departing() && !is_written {
            self.begin_for_watch(session, &seen, &local);
        } else {
            // The next look is not long in coming.
            self.watching.rounds.hurry(session);
        }
        self.save_workspace();
    }

    fn view(&mut self, session: &str, seen: &Seen) {
        let view = self.watching.views.entry(session.to_owned()).or_default();
        view.trouble = None;
        view.checks_held = seen.checks_held;
        view.cut = seen.cut;
        view.others = seen
            .remarks
            .iter()
            .filter(|remark| !remark.trusted)
            .take(MOST_SHOWN)
            .cloned()
            .collect();
        view.checks_run = seen.checks_run.then(|| match view.checks_run.take() {
            Some((commit, since)) if commit == seen.head => (commit, since),
            _ => (seen.head.clone(), now()),
        });
    }

    /// Notifies of what the watch found, unless the user sees the session or snoozed it.
    fn tell(&mut self, session: &str, alert: Alert) {
        if self.sees(session) {
            // It is on the screen; only what waits for a push stays to be done.
            if let Some(entry) = self.workspace.session_mut(session) {
                entry.settle();
            }
            return;
        }
        let is_quiet = self
            .workspace
            .session(session)
            .is_none_or(|entry| entry.archived || entry.snoozed_until.is_some());
        if !is_quiet {
            self.notify(session, alert);
        }
    }

    /// The other sessions that work in the folder of `session`.
    fn sharing(&self, session: &str) -> impl Iterator<Item = &Session> {
        let place = |entry: &Session| match entry.place {
            Place::NewWorktree => None,
            _ => self.workspace.folder_of(entry).map(Path::to_path_buf),
        };
        let folder = self.workspace.session(session).and_then(place);
        self.workspace
            .sessions
            .iter()
            .filter(move |other| other.id != session && folder.is_some() && place(other) == folder)
    }

    fn begin_for_watch(&mut self, session: &str, seen: &Seen, local: &Local) {
        let is_seen = self.sees(session);
        let others_work = self
            .sharing(session)
            .any(|other| activity_of(&self.lives, &other.id) != Activity::Idle);
        let leftover = leftovers::may_remain(session)
            || self
                .sharing(session)
                .any(|other| leftovers::may_remain(&other.id));
        let live = self.lives.get(session);
        let input = live.map_or_default(|live| Input {
            busy: live.judges || live.publish.pushing,
            unsent: !live.unheard.is_empty() || !live.attaching.is_empty() || !live.held.is_empty(),
            // A text that was left behind does not hold up the watch.
            drafting: self.drafts.has_message(session) && is_seen,
            ..Input::default()
        });
        let input = Input {
            busy: input.busy
                || others_work
                || self.is_rewinding(session)
                || self.is_removing(session)
                || self.is_written(session),
            leftover,
            halfway: self.workspace.is_halfway_at(session),
            limited: self.is_limited(session),
            ..input
        };
        let activity = activity_of(&self.lives, session);
        let Some(entry) = self.workspace.session(session) else {
            return;
        };
        let Some(watch) = entry.watch.as_ref().filter(|watch| watch.is_on()) else {
            return;
        };
        let Some(agent) = redshift_agent::agent(&entry.agent) else {
            return;
        };
        let view = self.watching.views.entry(session.to_owned()).or_default();
        let checks_run_for = view.checks_run.as_ref().map(|(_, since)| now() - since);
        view.wait = entry.watch_waits(activity, input, local, checks_run_for);
        let problems = watch.problems(seen, MOST_PROBLEMS);
        if view.wait.is_some() || problems.is_empty() {
            return;
        }
        let text = watch::message(watch, &seen.base_name, &problems);
        let operated = self.is_operated(session);
        self.open(session);
        let material = self.renew_request(session);
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        if let Some(watch) = self
            .workspace
            .session_mut(session)
            .and_then(|entry| entry.watch.as_mut())
        {
            watch.begin(&problems, seen);
        }
        live.watch_began = Some(Instant::now());
        live.watch_turn = Some(Turn {
            operated,
            ..Turn::new(local, seen)
        });
        live.stirs += 1;
        live.working_since = Some(now());
        live.waiting = vec![Message {
            material,
            ..Message::new(From::App, agent, &text, &[])
        }];
        live.exchange.timeline.push(Item::App {
            text,
            reason: Reason::Watch,
        });
        if let Some(entry) = self.workspace.session_mut(session) {
            entry.updated_at = now();
            entry.limit = None;
        }
        self.prepare(session);
        self.save_items(session);
    }

    /// The user, or another session in the same folder, takes part in what a watch has begun.
    pub(super) fn mix(&mut self, session: &str) {
        let mut mixed: Vec<String> = self
            .sharing(session)
            .map(|other| other.id.clone())
            .collect();
        mixed.push(session.to_owned());
        for other in mixed {
            if let Some(live) = self.lives.get_mut(&other) {
                live.stirs += 1;
                if let Some(turn) = &mut live.watch_turn {
                    turn.mixed = true;
                }
            }
        }
    }

    /// Takes over the end of a turn that the watch began. Returns whether it was one; what the
    /// user is told of it then follows when the folder was looked at.
    pub(super) fn end_watch_turn(&mut self, session: &str, outcome: Option<Outcome>) -> bool {
        self.stir(session);
        let Some(live) = self.lives.get_mut(session) else {
            return false;
        };
        let Some(mut turn) = live.watch_turn.take() else {
            return false;
        };
        let began = live.watch_began.take();
        if !turn.mixed {
            // Not to go with what the user says next.
            live.unheard.clear();
        }
        turn.operated |= self.is_operated(session)
            || began.is_some_and(|began| self.was_typed_around(session, began));
        let Some(watch) = self.watch(session).cloned() else {
            return false;
        };
        let Some(folder) = self.folder(session) else {
            return false;
        };
        let known = self.known(session);
        let is_done = outcome == Some(Outcome::Done);
        if let Some(live) = self.lives.get_mut(session) {
            live.judges = true;
        }
        let stirs = self.stirs(session);
        let owner = session.to_owned();
        crate::work::spawn(move || {
            let asks = is_done && watch.auto_push && turn.clean && !turn.mixed;
            let left = watch::look_after(&folder, &watch, &turn, &known, asks);
            on_main(move || {
                with(|state| state.judge(&owner, &turn, is_done, stirs, left.ok()));
                refresh_soon();
            });
        });
        if is_done {
            return true;
        }
        let entry = self.workspace.session_mut(session);
        let stuck = entry.is_some_and(|entry| {
            let result = entry.undone_result(outcome);
            (entry.watch.as_mut()).is_some_and(|watch| watch.finish(result))
        });
        if stuck {
            if let Some(entry) = self.workspace.session_mut(session) {
                entry.queue.hold();
            }
            self.tell(session, Alert::Stuck);
        }
        stuck
    }

    /// Decides what comes after a turn of the watch, by what it left.
    fn judge(&mut self, session: &str, turn: &Turn, is_done: bool, stirs: u64, left: Option<Left>) {
        let unchanged = self.stirs(session) == stirs;
        if let Some(live) = self.lives.get_mut(session) {
            live.judges = false;
        }
        let folder = self.folder(session);
        let is_seen = self.sees(session);
        let unchanged = unchanged && !self.workspace.is_halfway_at(session);
        let Some(watch) = self.watch_mut(session) else {
            // Turned off meanwhile, so it was a turn like any other.
            if is_done {
                self.tell_done(session, is_seen);
            }
            return;
        };
        let committed = left
            .as_ref()
            .is_some_and(|left| left.local.head != turn.from);
        let is_unpushed = left.as_ref().is_some_and(|left| left.local.unpushed > 0);
        let pushes = left.as_ref().is_some_and(|left| {
            let target = left.target.as_ref();
            unchanged && target.is_some_and(|target| watch.may_push(turn, &left.local, target))
        });
        let awaits_push = committed && is_unpushed;
        watch.awaits_push |= awaits_push;
        let result = if committed {
            TurnResult::Committed
        } else {
            TurnResult::NoCommit
        };
        let stuck = is_done && watch.finish(result);
        if stuck {
            self.tell(session, Alert::Stuck);
        } else if let Some((folder, left)) = folder.zip(left).filter(|_| pushes) {
            self.push_for_watch(session, &folder, left.local);
        } else if awaits_push {
            self.tell(session, Alert::Push);
        } else if is_done && !committed {
            // The agent has said why it changed nothing.
            self.tell_done(session, is_seen);
        }
        self.save_workspace();
    }

    fn tell_done(&mut self, session: &str, is_seen: bool) {
        let alert = self
            .workspace
            .session_mut(session)
            .and_then(|entry| entry.end_turn(Some(Outcome::Done), is_seen));
        if let Some(alert) = alert {
            self.notify(session, alert);
        }
    }

    fn push_for_watch(&mut self, session: &str, folder: &Path, local: Local) {
        let (Some(live), Some(to)) = (self.lives.get_mut(session), local.destination) else {
            return;
        };
        live.publish.pushing = true;
        let owner = session.to_owned();
        watch::push(folder.to_path_buf(), local.head, to, move |result| {
            with(|state| {
                if let Some(live) = state.lives.get_mut(&owner) {
                    live.publish.pushing = false;
                }
                state.stir(&owner);
                match result {
                    Ok(()) => {
                        if let Some(watch) = state.watch_mut(&owner) {
                            watch.pushed();
                        }
                    }
                    Err(error) => {
                        log::could_not("push for the watch", &error);
                        if let Some(watch) = state.watch_mut(&owner) {
                            let said = tail_of(error.to_string().as_bytes());
                            watch.push_problem = Some(visible(&said).into_owned());
                        }
                        state.tell(&owner, Alert::Push);
                    }
                }
                state.read_publish(&owner);
                state.save_workspace();
            });
            refresh_soon();
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use redshift_core::watch::{FailedCheck, Heard};

    use super::super::testing::with_sessions;
    use super::*;
    use crate::watch::Own;
    use redshift_protocol::contract::Departure;
    use redshift_protocol::message::Wish;

    fn look(state: &mut State) {
        let seen = Seen {
            head: "c1".into(),
            base: "b1".into(),
            conflicts: Some(true),
            ..Seen::default()
        };
        look_at(state, seen);
    }

    fn look_at(state: &mut State, seen: Seen) {
        look_with(state, seen, Vec::new());
    }

    /// The watch of session "a" hears this, with the user's `own` comments.
    pub(in crate::controller) fn look_with(state: &mut State, seen: Seen, own: Vec<Own>) {
        let looked = Looked {
            result: Ok(Look {
                seen,
                own,
                local: local(),
            }),
            heard: Heard::Answer,
            permissions: Permissions::default(),
        };
        let stirs = state.stirs("a");
        state.looked("a", 12, stirs, looked);
    }

    fn local() -> Local {
        Local {
            branch: "work".into(),
            head: "c1".into(),
            ..Local::default()
        }
    }

    /// What the Session menu has for resuming and for trying again.
    fn in_menu(state: &State) -> (bool, bool) {
        let screen = state.screens.get(ScreenId::WINDOW).unwrap();
        let selected = state.menus(screen).selected.unwrap();
        (selected.can_resume_watch, selected.can_retry_watch)
    }

    #[test]
    fn what_a_watch_shows_from_github_hides_nothing() {
        let (mut state, data) = with_sessions();
        let watch = Watch::new(12, ("github.com", "o/r"), "work", "work");
        state.workspace.session_mut("a").unwrap().begin_watch(watch);
        let seen = |run: &str| Seen {
            head: "c1".into(),
            failed: vec![FailedCheck {
                name: "test\u{202E}".into(),
                url: String::new(),
                run: run.into(),
            }],
            remarks: vec![Remark {
                id: "r".into(),
                written: String::new(),
                author: "alice\u{202E}".into(),
                place: None,
                url: String::new(),
                text: "Rename it".into(),
                trusted: false,
            }],
            ..Seen::default()
        };
        // The agent has two tries.
        for run in ["1", "2"] {
            look_at(&mut state, seen(run));
            let turn = state.lives["a"].watch_turn.clone().unwrap();
            state.end_turn("a", None, Some(Outcome::Done));
            let left = Left {
                local: local(),
                target: None,
            };
            let stirs = state.stirs("a");
            state.judge("a", &turn, true, stirs, Some(left));
        }
        look_at(&mut state, seen("3"));
        let chat = state.chat(state.screens.get(ScreenId::WINDOW).unwrap());
        let watch = chat.session.unwrap().watch.unwrap();
        assert_eq!(watch.given_up, ["test⟨U+202E⟩"]);
        assert_eq!(watch.others[0].author, "alice⟨U+202E⟩");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_was_given_up_is_worked_on_again_if_the_user_says_so() {
        let (mut state, data) = with_sessions();
        let repository = ("github.com", "o/r");
        let mut watch = Watch::new(12, repository, "work", "work");
        watch.auto_push = true;
        state.workspace.session_mut("a").unwrap().begin_watch(watch);
        look(&mut state);
        let turn = state.lives["a"].watch_turn.clone().unwrap();
        state.end_turn("a", None, Some(Outcome::Done));
        let left = Left {
            local: local(),
            target: None,
        };
        let stirs = state.stirs("a");
        state.judge("a", &turn, true, stirs, Some(left));
        look(&mut state);
        assert!(!state.lives["a"].works_for_watch(), "it was given up");
        assert_eq!(in_menu(&state), (false, true));

        // As if a look ran, so that none begins here.
        state.watching.looks = true;
        let session = "a".to_owned();
        state.perform(ScreenId::WINDOW, Action::RetryWatch { session });
        assert_eq!(in_menu(&state), (false, false));
        look(&mut state);
        assert!(state.lives["a"].works_for_watch());
        assert!(state.watch("a").unwrap().auto_push, "as the user chose");

        state.watch_mut("a").unwrap().paused = true;
        assert_eq!(in_menu(&state), (false, false), "the agent still works");
        state.lives.get_mut("a").unwrap().watch_turn = None;
        assert_eq!(in_menu(&state), (true, false));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn no_turn_begins_for_a_watch_before_the_app_quits() {
        let (state, data) = with_sessions();
        super::super::STATE.set(Some(state));
        super::super::depart(
            ScreenId::WINDOW,
            Some(Wish {
                purpose: Departure::Quit,
                agreed: Vec::new(),
            }),
        );
        with(|state| {
            let watch = Watch::new(12, ("github.com", "o/r"), "work", "work");
            state.workspace.session_mut("a").unwrap().begin_watch(watch);
            state.look_next();
            assert!(!state.watching.looks);
            look(state);
            assert!(!state.lives["a"].works_for_watch());
            state.stay();
            look(state);
            assert!(state.lives["a"].works_for_watch());
        });
        std::fs::remove_dir_all(data).unwrap();
    }
}
