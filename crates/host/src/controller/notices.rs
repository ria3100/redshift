// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user is told while they do not look: notifications about sessions and schedules. One goes
//! to every screen that is there. If there is none, or the connection ends before a screen is known
//! to have it, it waits, and the first screen that comes gets what still holds by then.

use redshift_core::attention::{Alert, Kind};
use redshift_core::schedule::Schedule;
use redshift_core::text::visible;

use super::screen::ScreenId;
use super::{State, schedule};
use crate::snapshot::activity_of;
use redshift_protocol::contract::{Action, SidebarPlace};
use redshift_protocol::message::{NoticeKind, Notification, ToScreen};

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

    fn kind(&self) -> Kind {
        match self {
            Self::Session(_, alert) => alert.kind(),
            Self::Blocked(_) | Self::GaveUp(_) => Kind::Failure,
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

/// What was sent and no screen is known to have yet.
struct Sending {
    /// More than one if they went as one.
    notices: Vec<Notice>,
    /// To which screens, each with the last update that may have come before it there. A screen that
    /// shows a later one has the notice too, as all of that stays in order.
    to: Vec<(ScreenId, u64)>,
}

#[derive(Default)]
pub(super) struct Notices {
    /// What no screen was there for, the last one last.
    untold: Vec<Notice>,
    sending: Vec<Sending>,
    /// What the user was told of in one notification, which macOS may still show.
    several: Option<Vec<Notice>>,
}

fn told_as(kind: Kind) -> NoticeKind {
    match kind {
        Kind::Answer => NoticeKind::Answer,
        Kind::Done => NoticeKind::Done,
        Kind::Failure => NoticeKind::Failure,
    }
}

/// Whether a notification stands for several.
pub(super) fn is_several(id: &str) -> bool {
    id == SEVERAL
}

impl State {
    pub(super) fn give_notice(&mut self, notice: Notice) {
        let mut there = self.open_screens();
        if there.is_empty() {
            return self.keep_untold(notice);
        }
        there.retain(|at| self.wants(*at, notice.kind()));
        if !there.is_empty() {
            self.send_notice(&there, &notice);
        }
    }

    /// The user has not turned the kind off. What one on another machine wants is settled there.
    pub(super) fn wants(&self, at: ScreenId, kind: Kind) -> bool {
        at.is_far() || self.agents.settings.notifications.wants(kind)
    }

    fn open_screens(&self) -> Vec<ScreenId> {
        let there = self.screens.iter().filter(|screen| screen.feed.is_open());
        there.map(|screen| screen.id).collect()
    }

    fn keep_untold(&mut self, notice: Notice) {
        let untold = &mut self.notices.untold;
        untold.retain(|other| *other != notice);
        untold.push(notice);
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
            if self.wants(at, notice.kind())
                && self.holds(&notice)
                && hold.iter().all(|later| later.id() != notice.id())
            {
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
                let activity = |session: &str| activity_of(&self.lives, session);
                let is_followed = *alert == Alert::Done
                    && self.workspace.followed_runs(activity).contains(id.as_str());
                holds && !is_followed && !self.sees(id)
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
                self.send_to(*at, ToScreen::Notify { notification });
            }
        }
        self.note_sending(to, vec![notice.clone()]);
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
                let title = visible(session.name()).into_owned();
                let title = if title.is_empty() {
                    tr!("sidebar-untitled")
                } else {
                    title
                };
                (title, &session.project)
            }
            Notice::Blocked(id) | Notice::GaveUp(id) => {
                let schedule = self.scheduling.kept.get(id)?;
                (schedule::schedule_name(schedule), &schedule.plan.project)
            }
        };
        let project = self.workspace.project(project);
        Some(Notification {
            id: notice.id(),
            title,
            project: project.map_or_else(String::new, |it| visible(&it.name).into_owned()),
            text: notice.text(),
            has_sound: self.agents.settings.notifications.sound,
            kinds: vec![told_as(notice.kind())],
        })
    }

    fn send_several(&mut self, at: ScreenId, notices: Vec<Notice>) {
        let count = notices.len();
        let has_sound = self.agents.settings.notifications.sound;
        let mut kinds: Vec<NoticeKind> = Vec::new();
        for kind in notices.iter().map(|notice| told_as(notice.kind())) {
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        let made = self.made_for(at, |_| Notification {
            id: SEVERAL.to_owned(),
            title: tr!("attention-several-title", count = count),
            project: String::new(),
            text: tr!("attention-several"),
            has_sound,
            kinds,
        });
        if let Some(notification) = made {
            self.send_to(at, ToScreen::Notify { notification });
        }
        for notice in &notices {
            if let Notice::Blocked(id) = notice {
                self.note_told(id, notice);
            }
        }
        self.note_sending(&[at], notices.clone());
        self.notices.several = Some(notices);
    }

    fn note_sending(&mut self, to: &[ScreenId], notices: Vec<Notice>) {
        let screens = to.iter().filter_map(|at| self.screens.get(*at));
        let to = screens.map(|screen| (screen.id, screen.feed.last_before()));
        let to = to.collect();
        let sending = &mut self.notices.sending;
        sending.retain(|other| other.notices != notices);
        sending.push(Sending { notices, to });
    }

    /// The screen shows the update `number`, so it has all that was sent before that.
    pub(super) fn has_notices(&mut self, at: ScreenId, number: u64) {
        let has = |(to, before): &(ScreenId, u64)| *to == at && number > *before;
        let sending = &mut self.notices.sending;
        sending.retain(|sent| !sent.to.iter().any(has));
    }

    /// The connection of the screen ended. What nobody may have waits again. If the screen did have
    /// it, and could not say so any more, the user is told twice.
    pub(super) fn take_back_notices(&mut self, at: ScreenId) {
        let mut back = Vec::new();
        let mut went_as_one = false;
        self.notices.sending.retain_mut(|sent| {
            sent.to.retain(|(to, _)| *to != at);
            if sent.to.is_empty() {
                went_as_one |= sent.notices.len() > 1;
                back.append(&mut sent.notices);
            }
            !sent.to.is_empty()
        });
        if back.is_empty() {
            return;
        }
        if went_as_one {
            self.notices.several = None;
        }
        for notice in back {
            if let Notice::Blocked(id) = &notice {
                self.note_untold(id);
            }
            self.keep_untold(notice);
        }
        if let Some(other) = self.open_screens().first() {
            self.tell_what_was_missed(*other);
        }
    }

    /// Has a screen that comes take back the notifications that it still shows and that are over. It
    /// may not have been there to hear of that, or to hear of it from the host before this one.
    pub(super) fn send_standing(&mut self, at: ScreenId) {
        self.notified = self.worth_telling();
        let mut standing: Vec<String> = self.notified.iter().cloned().collect();
        standing.extend(self.told_schedules().cloned());
        standing.extend(self.notices.several.iter().map(|_| SEVERAL.to_owned()));
        self.send_to(at, ToScreen::Standing { ids: standing });
    }

    /// Takes it back once nothing that it stands for holds any more.
    pub(super) fn withdraw_several(&mut self) {
        let several = self.notices.several.as_ref();
        if several.is_some_and(|all| !all.iter().any(|notice| self.holds(notice))) {
            self.notices.several = None;
            self.send_to_all(|| ToScreen::Withdraw {
                ids: vec![SEVERAL.to_owned()],
            });
        }
    }

    /// The user looks at the schedules.
    pub(super) fn saw_schedules(&mut self) {
        let is_of_session = |notice: &Notice| matches!(notice, Notice::Session(..));
        self.notices.untold.retain(is_of_session);
        self.notices.sending.retain_mut(|sent| {
            sent.notices.retain(is_of_session);
            !sent.notices.is_empty()
        });
        if let Some(several) = &mut self.notices.several {
            several.retain(is_of_session);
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
    use redshift_core::schedule::{BotRef, Plan, RunPlace};
    use redshift_core::timeline::ToolKind;
    use redshift_core::trigger::Trigger;
    use redshift_core::watch::{News, Watch};
    use redshift_core::workspace::{Mode, Outcome};

    use super::super::attention::seen;
    use super::super::testing::{shows, take, with_sessions};
    use super::super::{
        STATE, add_screen, open_notified, open_screen, part_screen, set_front, shown, with,
    };
    use super::*;
    use redshift_protocol::contract::NotificationSetting;
    use redshift_protocol::message::Sight;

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
        open_screen(at, "en", None);
        set_front(at, true);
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
            ToScreen::Notify { notification: it } => Some((it.id, it.text)),
            _ => None,
        })
        .collect()
    }

    fn withdrawn() -> Vec<String> {
        let sent = on(|state| take(state, AT)).into_iter();
        sent.filter_map(|what| match what {
            ToScreen::Withdraw { ids } => Some(ids),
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
                bot: Some(BotRef::Own("checker".into())),
                project: state.workspace.projects[0].id.clone(),
                instruction: "Look".into(),
                place: RunPlace::Worktree,
                trigger: Trigger::Every { minutes: 60 },
                agent: AgentId::ClaudeCode,
                model: None,
                effort: None,
                mode: Mode::Auto,
            };
            let mut schedule = Schedule::new(plan, 0);
            schedule.on = false;
            schedule.failures = 3;
            schedule.failing_since = Some(0);
            let id = schedule.id.clone();
            state.scheduling.kept.all.push(schedule);
            state.give_notice(Notice::GaveUp(id));
        });
    }

    fn set(setting: NotificationSetting, is_on: bool) {
        let action = Action::SetNotifications { setting, on: is_on };
        on(|state| state.perform(AT, action));
    }

    #[test]
    fn a_kind_that_is_off_is_not_told_and_the_rest_is() {
        for (setting, off) in [
            (
                NotificationSetting::Answers,
                &[Alert::Approval, Alert::Question, Alert::Push][..],
            ),
            (NotificationSetting::Done, &[Alert::Done]),
            (
                NotificationSetting::Failures,
                &[Alert::Failed, Alert::Limit, Alert::Stuck, Alert::Operation],
            ),
        ] {
            for alert in ALL {
                let _app = App::new();
                connect(AT, false);
                set(setting.clone(), false);
                on(|state| take(state, AT));
                happens("b", alert);
                let sent = on(|state| take(state, AT));
                let is_told = sent
                    .iter()
                    .any(|what| matches!(what, ToScreen::Notify { .. }));
                assert_eq!(is_told, !off.contains(&alert), "{alert:?}");
                let calls = sent.contains(&ToScreen::CallUser);
                let asks = matches!(alert, Alert::Approval | Alert::Question);
                assert_eq!(calls, asks && is_told, "{alert:?}");
            }
        }
    }

    /// Each `Notify` and `CallUser` that the screen was sent since the last time.
    fn calls(at: ScreenId) -> (Vec<(String, Vec<NoticeKind>)>, usize) {
        let sent = on(|state| take(state, at));
        let calls = sent.iter().filter(|what| **what == ToScreen::CallUser);
        let calls = calls.count();
        let told = sent.into_iter().filter_map(|what| match what {
            ToScreen::Notify { notification: it } => Some((it.id, it.kinds)),
            _ => None,
        });
        (told.collect(), calls)
    }

    #[test]
    fn another_machine_hears_of_a_kind_that_is_off_here() {
        let _app = App::new();
        let far = add_screen().unwrap();
        connect(AT, false);
        connect(far, false);
        for setting in [NotificationSetting::Answers, NotificationSetting::Failures] {
            set(setting, false);
        }
        for at in [AT, far] {
            on(|state| take(state, at));
        }
        happens("b", Alert::Question);
        happens("c", Alert::Failed);
        assert_eq!(calls(AT), (Vec::new(), 0));
        let all = vec![
            ("b".into(), vec![NoticeKind::Answer]),
            ("c".into(), vec![NoticeKind::Failure]),
        ];
        assert_eq!(calls(far), (all, 1));
    }

    #[test]
    fn what_was_off_and_waited_is_told_to_another_machine() {
        let _app = App::new();
        set(NotificationSetting::Failures, false);
        for id in ["a", "b", "c"] {
            happens(id, Alert::Done);
        }
        block_schedule();
        let far = add_screen().unwrap();
        connect(far, false);
        let kinds = vec![NoticeKind::Done, NoticeKind::Failure];
        assert_eq!(calls(far), (vec![(SEVERAL.into(), kinds)], 0));
    }

    #[test]
    fn a_session_behind_one_of_another_host_is_not_seen() {
        let _app = App::new();
        connect(AT, true);
        set_front(AT, false);
        happens("a", Alert::Done);
        assert_eq!(told(AT), [of("a", Alert::Done)]);
        let wants = || on(|state| state.worth_telling().contains("a"));
        on(State::refresh);
        assert!(wants(), "it stays new");
        set_front(AT, true);
        on(State::settle_selected);
        assert!(!wants());
    }

    #[test]
    fn what_waited_for_a_screen_is_not_told_once_its_kind_is_off() {
        let _app = App::new();
        happens("b", Alert::Failed);
        happens("c", Alert::Done);
        block_schedule();
        set(NotificationSetting::Failures, false);
        connect(AT, false);
        assert_eq!(told(AT), [of("c", Alert::Done)]);
        block_schedule();
        assert_eq!(told(AT), [], "a schedule fails too");
    }

    #[test]
    fn without_the_sound_they_come_silently() {
        let _app = App::new();
        connect(AT, false);
        let sounds = || {
            happens("b", Alert::Done);
            let sent = on(|state| take(state, AT)).into_iter();
            let sounds = sent.filter_map(|what| match what {
                ToScreen::Notify { notification: it } => Some(it.has_sound),
                _ => None,
            });
            sounds.collect::<Vec<_>>()
        };
        assert_eq!(sounds(), [true]);
        set(NotificationSetting::Sound, false);
        assert_eq!(sounds(), [false]);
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

    /// "b" and "c" are runs of one schedule.
    fn have_runs() {
        on(|state| {
            for id in ["b", "c"] {
                state.workspace.session_mut(id).unwrap().schedule = Some("s".into());
            }
        });
    }

    fn ends_at(id: &str, at: i64, alert: Alert) {
        on(|state| state.workspace.session_mut(id).unwrap().updated_at = at);
        happens(id, alert);
    }

    #[test]
    fn a_run_that_is_done_takes_the_place_of_the_one_before() {
        let _app = App::new();
        have_runs();
        connect(AT, false);
        ends_at("c", 1, Alert::Done);
        ends_at("b", 2, Alert::Done);
        assert_eq!(told(AT), [of("c", Alert::Done), of("b", Alert::Done)]);
        on(State::refresh);
        assert_eq!(withdrawn(), ["c"]);
        let unseen = on(|state| state.workspace.session("c").unwrap().unseen);
        assert_eq!(unseen, Some(Outcome::Done), "it is still new");
        part_screen(AT);
        open_screen(AT, "en", None);
        let standing = on(|state| take(state, AT))
            .into_iter()
            .find_map(|what| match what {
                ToScreen::Standing { ids } => Some(ids),
                _ => None,
            });
        assert_eq!(standing.expect("what stands"), ["b"]);
    }

    #[test]
    fn a_run_that_failed_or_asks_is_told_beside_the_next() {
        for alert in ALL.into_iter().filter(|alert| *alert != Alert::Done) {
            let _app = App::new();
            have_runs();
            connect(AT, false);
            ends_at("c", 1, alert);
            ends_at("b", 2, Alert::Done);
            on(State::refresh);
            assert_eq!(withdrawn(), Vec::<String>::new(), "{alert:?}");
            ends_at("c", 3, alert);
            on(State::refresh);
            assert_eq!(withdrawn(), Vec::<String>::new(), "{alert:?} last");
        }
    }

    #[test]
    fn of_the_runs_that_no_screen_was_there_for_the_last_is_told() {
        let _app = App::new();
        have_runs();
        ends_at("c", 1, Alert::Done);
        ends_at("b", 2, Alert::Done);
        connect(AT, false);
        assert_eq!(told(AT), [of("b", Alert::Done)]);
    }

    #[test]
    fn what_the_user_sees_on_the_screen_that_comes_is_not_told() {
        for in_view in [true, false] {
            let _app = App::new();
            happens("a", Alert::Done);
            happens("b", Alert::Done);
            open_screen(AT, "en", None);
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
        let is_several = |id: &String| id == SEVERAL;
        assert!(!withdrawn().iter().any(is_several), "one is still off");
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

    /// The user is told, and the screen shows what came after.
    fn ends_after(shows_later: bool) -> Vec<(String, String)> {
        let _app = App::new();
        connect(AT, false);
        happens("b", Alert::Done);
        assert_eq!(told(AT), [of("b", Alert::Done)]);
        on(State::refresh);
        if shows_later {
            show_all(AT);
        }
        part_screen(AT);
        connect(AT, false);
        told(AT)
    }

    /// The app says that it shows all that it was sent.
    fn show_all(at: ScreenId) {
        let sent = on(|state| take(state, at)).into_iter();
        let mut numbers = sent.filter_map(|what| match what {
            ToScreen::Show { number, .. } => Some(number),
            _ => None,
        });
        shown(at, numbers.next_back().expect("an update"));
    }

    #[test]
    fn a_notice_is_told_twice_only_if_the_screen_could_not_say_that_it_has_it() {
        assert_eq!(ends_after(true), [], "it showed what came after");
        assert_eq!(
            ends_after(false),
            [of("b", Alert::Done)],
            "it may have it, and is told a second time"
        );
    }

    #[test]
    fn a_notice_that_waited_behind_an_update_is_not_lost_with_it() {
        let _app = App::new();
        connect(AT, false);
        for title in ["one", "two"] {
            on(|state| {
                state.workspace.session_mut("c").unwrap().title = title.into();
                state.refresh();
            });
        }
        happens("b", Alert::Done);
        assert_eq!(told(AT), [], "it goes after the next update");
        part_screen(AT);
        connect(AT, false);
        assert_eq!(told(AT), [of("b", Alert::Done)]);
    }

    #[test]
    fn an_update_from_before_a_held_notice_says_nothing_about_it() {
        let _app = App::new();
        connect(AT, false);
        for title in ["one", "two"] {
            on(|state| {
                state.workspace.session_mut("c").unwrap().title = title.into();
                state.refresh();
            });
        }
        happens("b", Alert::Done);
        show_all(AT);
        let sent = on(|state| take(state, AT));
        let number = |what: &ToScreen| match what {
            ToScreen::Show { number, .. } => Some(*number),
            _ => None,
        };
        let before = sent.iter().find_map(number).expect("the next update");
        let is_notice = |what: &ToScreen| matches!(what, ToScreen::Notify { .. });
        let at = |is: &dyn Fn(&ToScreen) -> bool| sent.iter().position(is).unwrap();
        assert!(at(&|what| number(what).is_some()) < at(&is_notice));
        shown(AT, before);
        part_screen(AT);
        connect(AT, false);
        assert_eq!(told(AT), [of("b", Alert::Done)]);
    }

    #[test]
    fn what_comes_back_is_told_only_if_it_holds_and_no_other_screen_has_it() {
        let _app = App::new();
        connect(AT, false);
        happens("b", Alert::Done);
        assert_eq!(told(AT).len(), 1);
        part_screen(AT);
        on(|state| state.workspace.session_mut("b").unwrap().settle());
        connect(AT, false);
        assert_eq!(told(AT), [], "it was seen meanwhile");

        let far = add_screen().unwrap();
        connect(far, false);
        happens("c", Alert::Done);
        assert_eq!(told(AT), told(far));
        part_screen(AT);
        connect(AT, false);
        assert_eq!(told(AT), [], "the other was told");
        part_screen(far);
        assert_eq!(told(AT), [of("c", Alert::Done)], "that one ended too");
    }

    #[test]
    fn several_that_went_as_one_come_back_as_what_holds() {
        let _app = App::new();
        for id in ["a", "b", "c"] {
            happens(id, Alert::Done);
        }
        block_schedule();
        connect(AT, false);
        assert_eq!(told(AT).len(), 1);
        part_screen(AT);
        on(|state| state.workspace.session_mut("a").unwrap().settle());
        connect(AT, false);
        assert_eq!(told(AT).len(), 3);
    }

    #[test]
    fn a_screen_that_comes_takes_back_what_is_over() {
        let _app = App::new();
        connect(AT, false);
        for id in ["a", "b", "c"] {
            happens(id, Alert::Done);
        }
        block_schedule();
        assert_eq!(told(AT).len(), 4);
        part_screen(AT);
        on(|state| {
            state.workspace.session_mut("a").unwrap().settle();
            state.workspace.sessions.retain(|session| session.id != "b");
            state.refresh();
        });
        open_screen(AT, "en", None);
        let mut standing = on(|state| take(state, AT))
            .into_iter()
            .find_map(|what| match what {
                ToScreen::Standing { ids } => Some(ids),
                _ => None,
            })
            .expect("what stands");
        standing.sort();
        let schedule = on(|state| state.scheduling.kept.all[0].id.clone());
        assert_eq!(standing, ["c".into(), schedule::notification_of(&schedule)]);
        on(|state| state.workspace.session_mut("c").unwrap().settle());
        on(|state| {
            shows(state, AT);
            state.refresh();
        });
        assert_eq!(withdrawn(), ["c"], "as before");
    }
}
