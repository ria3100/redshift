// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user is told while they do not look: notifications about sessions and schedules. One goes
//! to every screen that is there. If there is none it waits, and the first screen that comes gets
//! what still holds by then.

use redshift_core::attention::Alert;
use redshift_core::schedule::Schedule;
use redshift_core::text::visible;

use super::screen::ScreenId;
use super::{State, schedule};
use crate::contract::{Action, SidebarPlace};
use crate::message::{Notification, ToScreen};
use crate::snapshot::activity_of;

/// More of them than this come as one, as each makes a sound.
const MOST: usize = 3;
/// The notification that stands for several.
const SEVERAL: &str = "several";

/// With the ID of the session or the schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Notice {
    Session(String, Alert),
    /// Something keeps the schedule from running.
    Blocked(String),
    /// The schedule was turned off as it kept failing.
    GaveUp(String),
}

impl Notice {
    /// The one of its notification. A new one takes the place of the last with the same.
    fn id(&self) -> String {
        match self {
            Self::Session(session, _) => session.clone(),
            Self::Blocked(id) | Self::GaveUp(id) => schedule::notification_of(id),
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Session(_, alert) => match alert {
                Alert::Approval => tr!("attention-notify-approval"),
                Alert::Question => tr!("attention-notify-question"),
                Alert::Done => tr!("attention-notify-done"),
                Alert::Failed => tr!("attention-notify-failed"),
                Alert::Limit => tr!("limit-notify"),
                Alert::Push => tr!("watch-notify-push"),
                Alert::Stuck => tr!("watch-notify-stuck"),
                Alert::Operation => tr!("operation-notify-failed"),
            },
            Self::Blocked(_) => tr!("schedules-notify-blocked"),
            Self::GaveUp(_) => tr!("schedules-notify-gave-up"),
        }
    }
}

#[derive(Default)]
pub(super) struct Notices {
    /// What no screen was there for, the last one last.
    untold: Vec<Notice>,
    /// What the user was told of in one notification, which macOS may still show.
    several: Option<Vec<Notice>>,
}

/// Whether a notification stands for several.
pub(super) fn is_several(id: &str) -> bool {
    id == SEVERAL
}

impl State {
    pub(super) fn give_notice(&mut self, notice: Notice) {
        let there = self.screens.iter().filter(|screen| screen.feed.is_open());
        let there: Vec<ScreenId> = there.map(|screen| screen.id).collect();
        if there.is_empty() {
            let untold = &mut self.notices.untold;
            untold.retain(|other| *other != notice);
            untold.push(notice);
        } else {
            self.send_notice(&there, &notice);
        }
    }

    /// Tells what no screen was there for on one that came, once it is known what the user sees
    /// there. Of each session and schedule only the last that still holds.
    pub(super) fn tell_what_was_missed(&mut self, at: ScreenId) {
        let is_there = (self.screens.get(at)).is_some_and(|screen| screen.feed.is_open());
        if !is_there || self.notices.untold.is_empty() {
            return;
        }
        let mut hold: Vec<Notice> = Vec::new();
        for notice in std::mem::take(&mut self.notices.untold).into_iter().rev() {
            if self.holds(&notice) && hold.iter().all(|later| later.id() != notice.id()) {
                hold.push(notice);
            }
        }
        hold.reverse();
        if hold.len() > MOST {
            return self.send_several(at, hold);
        }
        for notice in hold {
            self.send_notice(&[at], &notice);
        }
    }

    /// Whether the user has to be told of it still.
    fn holds(&self, notice: &Notice) -> bool {
        match notice {
            Notice::Session(id, alert) => {
                let session = self.workspace.session(id);
                let holds =
                    session.is_some_and(|it| it.holds(*alert, activity_of(&self.lives, id)));
                holds && !self.sees(id)
            }
            Notice::Blocked(id) => self.is_blocked(id),
            Notice::GaveUp(id) => {
                let schedule = self.scheduling.kept.get(id);
                schedule.is_some_and(Schedule::gave_up)
            }
        }
    }

    fn send_notice(&mut self, to: &[ScreenId], notice: &Notice) {
        for at in to {
            let made = self.made_for(*at, |_| self.notification(notice));
            if let Some(notification) = made.flatten() {
                self.send_to(*at, ToScreen::Notify(notification));
            }
        }
        match notice {
            Notice::Session(id, _) => {
                self.notified.insert(id.clone());
            }
            Notice::Blocked(id) | Notice::GaveUp(id) => self.note_told(id, notice),
        }
    }

    /// Says only what it is about, and nothing of the work: others may see the screen.
    fn notification(&self, notice: &Notice) -> Option<Notification> {
        let (title, project) = match notice {
            Notice::Session(id, _) => {
                let session = self.workspace.session(id)?;
                let title = visible(&session.title).into_owned();
                let title = if title.is_empty() {
                    tr!("sidebar-untitled")
                } else {
                    title
                };
                (title, &session.project)
            }
            Notice::Blocked(id) | Notice::GaveUp(id) => {
                let schedule = self.scheduling.kept.get(id)?;
                (self.schedule_name(schedule), &schedule.plan.project)
            }
        };
        let project = self.workspace.project(project);
        Some(Notification {
            id: notice.id(),
            title,
            project: project.map_or_else(String::new, |it| visible(&it.name).into_owned()),
            text: notice.text(),
        })
    }

    fn send_several(&mut self, at: ScreenId, notices: Vec<Notice>) {
        let count = notices.len();
        let made = self.made_for(at, |_| Notification {
            id: SEVERAL.to_owned(),
            title: tr!("attention-several-title", count = count),
            project: String::new(),
            text: tr!("attention-several"),
        });
        if let Some(notification) = made {
            self.send_to(at, ToScreen::Notify(notification));
        }
        for notice in &notices {
            if let Notice::Blocked(id) = notice {
                self.note_told(id, notice);
            }
        }
        self.notices.several = Some(notices);
    }

    /// Takes it back once nothing that it stands for holds any more.
    pub(super) fn withdraw_several(&mut self) {
        let several = self.notices.several.as_ref();
        if several.is_some_and(|all| !all.iter().any(|notice| self.holds(notice))) {
            self.notices.several = None;
            self.send_to_all(|| ToScreen::Withdraw(vec![SEVERAL.to_owned()]));
        }
    }

    /// The user looks at the schedules.
    pub(super) fn saw_schedules(&mut self) {
        if let Some(several) = &mut self.notices.several {
            several.retain(|notice| matches!(notice, Notice::Session(..)));
        }
        self.withdraw_several();
    }

    /// What the notification that stands for several leads to: the most urgent session, or the
    /// schedules.
    pub(super) fn open_several(&mut self) -> Option<Action> {
        let several = self.notices.several.take()?;
        let waiting = self
            .workspace
            .attention(|session| activity_of(&self.lives, session));
        if let Some(session) = waiting.first() {
            let session = session.id.clone();
            return Some(Action::SelectSession { session });
        }
        let is_of_schedule = |notice: &Notice| !matches!(notice, Notice::Session(..));
        let place = SidebarPlace::Schedules;
        (several.iter().any(is_of_schedule)).then_some(Action::ShowPlace { place })
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_agent::{Approval, Event};
    use redshift_core::agent::AgentId;
    use redshift_core::limit::{Limit, Stage};
    use redshift_core::schedule::{BotRef, Plan, Trigger};
    use redshift_core::timeline::ToolKind;
    use redshift_core::watch::{News, Watch};
    use redshift_core::workspace::{Mode, Outcome};

    use super::super::attention::seen;
    use super::super::testing::{shows, take, with_sessions};
    use super::super::{STATE, add_screen, open_notified, open_screen, part_screen, with};
    use super::*;
    use crate::message::Sight;

    const AT: ScreenId = ScreenId::WINDOW;
    const ALL: [Alert; 8] = [
        Alert::Approval,
        Alert::Question,
        Alert::Done,
        Alert::Failed,
        Alert::Limit,
        Alert::Push,
        Alert::Stuck,
        Alert::Operation,
    ];

    /// The sessions "a", "b" and "c", of which "a" is selected. No screen is there.
    struct App(PathBuf);

    impl App {
        fn new() -> Self {
            let (state, data) = with_sessions();
            STATE.set(Some(state));
            part_screen(AT);
            Self(data)
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            drop(STATE.take());
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    fn approval() -> Approval {
        Approval {
            id: "x".into(),
            tool: "Bash".into(),
            kind: ToolKind::Command,
            detail: "ls".into(),
            text: "ls".into(),
            reason: None,
            session_scope: Vec::new(),
        }
    }

    /// What the alert is about happens in the session.
    fn happens(id: &str, alert: Alert) {
        on(|state| {
            if let Alert::Approval | Alert::Question = alert {
                let live = state.lives.get_mut(id).unwrap();
                live.exchange.approvals.push(approval());
                return state.call_user(id, Some(alert));
            }
            let session = state.workspace.session_mut(id).unwrap();
            let mut watch = Watch::new(1, ("github.com", "o/r"), "work", "work");
            match alert {
                Alert::Done => session.unseen = Some(Outcome::Done),
                Alert::Failed => session.unseen = Some(Outcome::Failed),
                Alert::Limit => {
                    session.unseen = Some(Outcome::Failed);
                    session.limit = Some(Limit {
                        resets_at: 1,
                        stage: Stage::Reached,
                        refused: 0,
                        for_watch: false,
                        frees_queue: false,
                    });
                }
                Alert::Push => {
                    watch.awaits_push = true;
                    session.watch = Some(watch);
                }
                Alert::Stuck => {
                    watch.news = Some(News::Stuck);
                    session.watch = Some(watch);
                }
                Alert::Operation => session.operation_failed = true,
                Alert::Approval | Alert::Question => unreachable!(),
            }
            state.notify(id, alert);
        });
    }

    fn connect(at: ScreenId, in_view: bool) {
        open_screen(at, "en");
        let sight = Sight {
            is_active: in_view,
            in_view,
        };
        seen(at, sight);
        on(|state| shows(state, at));
    }

    /// The ID and the text of what the screen was sent since the last time.
    fn told(at: ScreenId) -> Vec<(String, String)> {
        let sent = on(|state| take(state, at)).into_iter();
        sent.filter_map(|what| match what {
            ToScreen::Notify(it) => Some((it.id, it.text)),
            _ => None,
        })
        .collect()
    }

    fn withdrawn() -> Vec<String> {
        let sent = on(|state| take(state, AT)).into_iter();
        sent.filter_map(|what| match what {
            ToScreen::Withdraw(ids) => Some(ids),
            _ => None,
        })
        .flatten()
        .collect()
    }

    fn of(id: &str, alert: Alert) -> (String, String) {
        let notice = Notice::Session(id.into(), alert);
        (notice.id(), notice.text())
    }

    fn block_schedule() {
        on(|state| {
            let plan = Plan {
                bot: BotRef::Own("checker".into()),
                project: state.workspace.projects[0].id.clone(),
                instruction: "Look".into(),
                trigger: Trigger::Hourly { minute: 0 },
                agent: AgentId::ClaudeCode,
                model: None,
                effort: None,
                mode: Mode::Auto,
            };
            let mut schedule = Schedule::new(plan, 0);
            schedule.on = false;
            schedule.failures = 3;
            let id = schedule.id.clone();
            state.scheduling.kept.all.push(schedule);
            state.give_notice(Notice::GaveUp(id));
        });
    }

    #[test]
    fn what_happened_while_no_screen_was_there_is_told_to_the_first() {
        for alert in ALL {
            let _app = App::new();
            happens("b", alert);
            let far = add_screen().unwrap();
            connect(far, false);
            connect(AT, false);
            assert_eq!(told(far), [of("b", alert)], "{alert:?}");
            assert_eq!(told(AT), [], "{alert:?}");
            part_screen(far);
            connect(far, false);
            assert_eq!(told(far), [], "{alert:?} once");
        }
    }

    #[test]
    fn what_is_over_is_not_told() {
        type Change = fn(&mut State);
        let changes: [(Alert, Change); 9] = [
            (Alert::Approval, |state| {
                state.happened("b", Event::Withdrawn { id: "x".into() });
            }),
            (Alert::Done, |state| {
                state.lives.get_mut("b").unwrap().working_since = Some(1);
            }),
            (Alert::Done, |state| {
                state.workspace.session_mut("b").unwrap().settle();
            }),
            (Alert::Failed, |state| {
                state.workspace.session_mut("b").unwrap().archive(1);
            }),
            (Alert::Failed, |state| {
                state.workspace.session_mut("b").unwrap().snoozed_until = Some(i64::MAX);
            }),
            (Alert::Limit, |state| {
                state.workspace.sessions.retain(|session| session.id != "b");
            }),
            (Alert::Push, |state| {
                let session = state.workspace.session_mut("b").unwrap();
                session.watch.as_mut().unwrap().pushed();
            }),
            (Alert::Stuck, |state| {
                state.workspace.session_mut("b").unwrap().watch = None;
            }),
            (Alert::Operation, |state| {
                state.workspace.session_mut("b").unwrap().settle();
            }),
        ];
        for (alert, change) in changes {
            let _app = App::new();
            happens("b", alert);
            on(change);
            connect(AT, false);
            assert_eq!(told(AT), [], "{alert:?}");
        }
    }

    #[test]
    fn only_the_last_that_holds_is_told_of_a_session() {
        let _app = App::new();
        happens("b", Alert::Operation);
        happens("b", Alert::Done);
        happens("b", Alert::Failed);
        happens("c", Alert::Operation);
        happens("c", Alert::Approval);
        on(|state| state.happened("c", Event::Withdrawn { id: "x".into() }));
        connect(AT, false);
        assert_eq!(
            told(AT),
            [of("b", Alert::Failed), of("c", Alert::Operation)]
        );
    }

    #[test]
    fn what_the_user_sees_on_the_screen_that_comes_is_not_told() {
        for in_view in [true, false] {
            let _app = App::new();
            happens("a", Alert::Done);
            happens("b", Alert::Done);
            open_screen(AT, "en");
            assert_eq!(told(AT), [], "not known yet");
            connect(AT, in_view);
            let all = [of("a", Alert::Done), of("b", Alert::Done)];
            assert_eq!(told(AT), all[usize::from(in_view)..]);
        }
    }

    #[test]
    fn more_than_three_come_as_one() {
        let _app = App::new();
        for id in ["a", "b", "c"] {
            happens(id, Alert::Done);
        }
        block_schedule();
        connect(AT, false);
        assert_eq!(told(AT), [(SEVERAL.into(), tr!("attention-several"))]);
        on(|state| {
            for id in ["a", "b", "c"] {
                state.workspace.session_mut(id).unwrap().settle();
            }
            state.refresh();
        });
        assert_eq!(withdrawn(), [""; 0], "the schedule is still off");
        on(|state| state.show_schedules(AT, None));
        assert_eq!(withdrawn(), [SEVERAL]);
    }

    #[test]
    fn the_one_for_several_leads_to_what_waits() {
        let _app = App::new();
        for id in ["a", "b", "c"] {
            happens(id, Alert::Done);
        }
        happens("c", Alert::Approval);
        block_schedule();
        connect(AT, false);
        open_notified(AT, SEVERAL.into());
        assert_eq!(on(|state| state.workspace.selected.clone()).unwrap(), "c");
    }

    #[test]
    fn a_screen_that_is_there_is_told_at_once_and_each_by_itself() {
        let _app = App::new();
        connect(AT, false);
        for id in ["a", "b", "c"] {
            happens(id, Alert::Operation);
            happens(id, Alert::Done);
        }
        assert_eq!(told(AT).len(), 6);
    }
}
