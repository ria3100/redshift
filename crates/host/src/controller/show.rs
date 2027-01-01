// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What each screen was sent, and what it is sent next: only what changed, and only once it shows
//! what it was sent before. So a slow screen gets the latest, and nothing piles up for it.

use super::pull::shows_pull;
use super::screen::{Earlier, Row, Screen, ScreenId};
use super::terminal::SentOutput;
use super::{State, refresh_soon, with};
use crate::snapshot::pull::PullShown;
use redshift_i18n as i18n;
use redshift_protocol::contract::{
    Asker, ChatRow, ChatSnapshot, ErrandsSnapshot, Growth, SettingsSnapshot, SidePanel,
};
use redshift_protocol::message::{Menus, SidebarEntries, Sight, Snapshot, ToScreen};

/// How many rows of a conversation go at once, the last ones first. One goes in any case.
#[derive(Clone, Copy, PartialEq)]
struct Amount {
    rows: usize,
    bytes: usize,
}

const ALL: Amount = Amount {
    rows: usize::MAX,
    bytes: usize::MAX,
};
/// For a screen on another machine, whose connection may be slow.
const SOME: Amount = Amount {
    rows: 200,
    bytes: 256 << 10,
};

/// What the parts of a screen show.
struct Sent {
    /// The number of the icons.
    icons: u64,
    sidebar: SidebarEntries,
    menus: Menus,
    settings: Option<SettingsSnapshot>,
    /// `None` if the screen was not in front yet.
    of_session: Option<OfSession>,
}

/// What the parts about the selected session show.
struct OfSession {
    /// With all rows, as the next one.
    chat: ChatSnapshot,
    errands: ErrandsSnapshot,
    pull: PullShown,
    /// `None` if the screen is to get all of it.
    output: Option<SentOutput>,
}

/// How far a screen is with what it is sent.
#[derive(Default)]
pub(super) struct Feed {
    is_open: bool,
    /// `None` if the screen is to get all.
    sent: Option<Box<Sent>>,
    /// What goes with the next update.
    due: Vec<Snapshot>,
    /// The number of the last update.
    last: u64,
    /// That of the last one that shows.
    shown: u64,
    /// Something may have changed while an update was on its way.
    is_behind: bool,
    /// What came after that, and goes after it.
    held: Vec<ToScreen>,
    /// The screen was sent all, and did not show it yet.
    is_unsure: bool,
    /// What waited for the user in the last update that it showed.
    seen: Seen,
}

/// The approvals and questions that a screen showed. Only these can be answered from there.
#[derive(Default)]
struct Seen {
    session: Option<String>,
    /// Each with the errand it is asked on.
    ids: Vec<(Option<String>, String)>,
}

impl Seen {
    fn of(chat: &ChatSnapshot) -> Self {
        let errand = |asker: &Option<Asker>| asker.as_ref().map(|asker| asker.errand.clone());
        let approvals = chat.approvals.iter();
        let approvals = approvals.map(|item| (errand(&item.asker), item.id.clone()));
        let inquiries = chat.inquiries.iter();
        let inquiries = inquiries.map(|item| (errand(&item.asker), item.id.clone()));
        Self {
            session: chat.session.as_ref().map(|session| session.id.clone()),
            ids: approvals.chain(inquiries).collect(),
        }
    }
}

/// The user of a screen that is there now reads `language`.
pub fn open_screen(at: ScreenId, language: &str, sheets: Option<&str>) {
    with(|state| {
        // The connection before this one may not be known to have ended.
        state.break_off_brings(at);
        let Some(screen) = state.screens.get_mut(at) else {
            return;
        };
        screen.language = i18n::supported(language).unwrap_or(i18n::SOURCE_LANGUAGE);
        screen.feed.is_open = true;
        screen.is_between = screen.selected.is_none();
        screen.go_on();
        screen.copies.forget_all();
        state.reopen_sheets(at, sheets);
        state.send_standing(at);
        state.send_all(at);
    });
}

/// Makes a screen for an app on another Mac.
pub fn add_screen() -> Option<ScreenId> {
    with(|state| {
        let at = state.screens.add(state.workspace.selected.clone());
        state.open_selected();
        state.follow_selection();
        at
    })
}

/// The connection of the screen broke off. What it has and is asked waits for [`open_screen`] or
/// [`close_screen`].
pub fn part_screen(at: ScreenId) {
    with(|state| state.part_screen(at));
    refresh_soon();
}

/// Nobody has the screen before them any more. Only the window comes back.
pub fn close_screen(at: ScreenId) {
    with(|state| state.close_screen(at));
    refresh_soon();
}

/// The window shows a session of this host from now on, or one of another.
pub fn set_front(at: ScreenId, is_front: bool) {
    with(|state| {
        if let Some(screen) = state.screens.get_mut(at) {
            screen.is_front = is_front;
        }
    });
    refresh_soon();
}

/// The screen shows the update `number`, and all before it.
pub fn shown(at: ScreenId, number: u64) {
    with(|state| {
        state.has_notices(at, number);
        let Some(screen) = state.screens.get_mut(at) else {
            return;
        };
        let feed = &mut screen.feed;
        // One from before all was sent again says nothing.
        if number.min(feed.last) <= feed.shown {
            return;
        }
        feed.shown = number.min(feed.last);
        if !feed.is_waiting() {
            feed.showed_all();
            state.catch_up(at);
        }
    });
}

/// Something that was sent to the screen or came from it was lost, so it is sent all again. If that
/// was lost too, it is not tried again before something changes.
pub fn lost(at: ScreenId) {
    with(|state| {
        let Some(screen) = state.screens.get_mut(at) else {
            return;
        };
        if screen.feed.is_unsure {
            screen.feed.sent = None;
            screen.feed.shown = screen.feed.last;
            screen.feed.is_behind = false;
            state.release(at);
        } else {
            state.send_all(at);
        }
    });
}

impl Feed {
    #[cfg(test)]
    pub(super) fn open(&mut self) {
        self.is_open = true;
    }

    #[cfg(test)]
    pub(super) fn shows(&mut self) {
        self.shown = self.last;
        self.showed_all();
    }

    /// The screen shows the last update.
    fn showed_all(&mut self) {
        self.is_unsure = false;
        if let Some(sent) = self.of_session() {
            self.seen = Seen::of(&sent.chat);
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.is_open
    }

    /// The number of the last update that may come before what is sent now, which may be held until
    /// after the next one.
    pub(super) fn last_before(&self) -> u64 {
        self.last + u64::from(self.is_behind)
    }

    fn is_waiting(&self) -> bool {
        self.shown < self.last
    }

    fn of_session(&self) -> Option<&OfSession> {
        self.sent.as_ref()?.of_session.as_ref()
    }

    fn of_session_mut(&mut self) -> Option<&mut OfSession> {
        self.sent.as_mut()?.of_session.as_mut()
    }

    pub(super) fn sent_output(&self) -> Option<&SentOutput> {
        self.of_session()?.output.as_ref()
    }

    pub(super) fn set_sent_output(&mut self, output: SentOutput) {
        if let Some(sent) = self.of_session_mut() {
            sent.output = Some(output);
        }
    }
}

impl State {
    /// Whether the screen showed this approval or question.
    pub(super) fn has_seen(
        &self,
        at: ScreenId,
        session: &str,
        errand: Option<&str>,
        id: &str,
    ) -> bool {
        self.screens.get(at).is_some_and(|screen| {
            let seen = &screen.feed.seen;
            let mut ids = seen.ids.iter();
            seen.session.as_deref() == Some(session)
                && ids.any(|(on, seen)| on.as_deref() == errand && seen == id)
        })
    }

    /// Those of the session's agent that the screen showed.
    pub(super) fn seen(&self, at: ScreenId, session: &str, mut ids: Vec<String>) -> Vec<String> {
        ids.retain(|id| self.has_seen(at, session, None, id));
        ids
    }
}

impl Screen {
    pub(super) fn send_whole_output(&mut self) {
        if let Some(sent) = self.feed.of_session_mut() {
            sent.output = None;
        }
    }

    /// Leaves out the rows that the screen does not have yet and does not need.
    fn leave_out_earlier(&mut self, chat: &mut ChatSnapshot) {
        let asked = self.asks_earlier.take();
        let Some(session) = chat.session.as_ref().map(|session| session.id.clone()) else {
            return;
        };
        let rows = &chat.rows;
        let Some(last) = rows.last().map(ChatRow::id) else {
            return;
        };
        let has = (self.begins.as_ref()).filter(|it| it.session == session && it.row <= last);
        let mut from = if let Some(first) = has {
            rows.partition_point(|row| row.id() < first.row)
        } else {
            begin(rows, if self.id.is_far() { SOME } else { ALL })
        };
        let first = Row {
            session: session.clone(),
            row: rows[from].id(),
        };
        let is_due = |asked: &Earlier| {
            asked.row == first || asked.to_start && asked.row.session == first.session
        };
        if let Some(asked) = asked.filter(is_due) {
            let rows = if asked.to_start { ALL } else { SOME }.rows;
            from = begin(&chat.rows[..from], Amount { rows, ..SOME });
            // The rest follows once this shows, so that other things are not held up.
            self.asks_earlier = (asked.to_start && from > 0).then_some(asked);
        }
        if let Some(finding) = &mut self.finding
            && let Some(found) = found_row(chat)
        {
            // The user hears of it first.
            let sent = self.feed.of_session();
            let is_told = sent.is_some_and(|sent| found_row(&sent.chat) == Some(found));
            if is_told && found < chat.rows[from].id() {
                let amount = Amount {
                    rows: ALL.rows,
                    ..SOME
                };
                let wanted = chat.rows.partition_point(|row| row.id() < found);
                from = begin(&chat.rows[..from], amount).max(wanted);
            }
            finding.lacks_row = found < chat.rows[from].id();
        }
        // Even one that comes to be before the first is to show then.
        let row = if from == 0 { 0 } else { chat.rows[from].id() };
        self.begins = Some(Row { session, row });
        chat.rows.drain(..from);
        chat.earlier = u32::try_from(from).unwrap_or(u32::MAX);
    }
}

fn found_row(chat: &ChatSnapshot) -> Option<u32> {
    let at = chat.find.as_ref()?.at.as_ref()?;
    Some(at.row)
}

/// Where the last rows begin that are no more than `amount`.
fn begin(rows: &[ChatRow], amount: Amount) -> usize {
    if amount == ALL {
        return 0;
    }
    let mut bytes = 0;
    let fits = |row: &&ChatRow| {
        bytes += serde_json::to_vec(row).map_or(0, |row| row.len());
        bytes <= amount.bytes
    };
    let count = rows.iter().rev().take(amount.rows).take_while(fits).count();
    rows.len().saturating_sub(count.max(1))
}

impl State {
    fn part_screen(&mut self, at: ScreenId) {
        self.break_off_brings(at);
        if let Some(screen) = self.screens.get_mut(at) {
            screen.sight = Sight::default();
            screen.is_front = false;
            let feed = Feed {
                last: screen.feed.last,
                ..Feed::default()
            };
            screen.feed = feed;
        }
        self.take_back_notices(at);
    }

    pub(super) fn close_screen(&mut self, at: ScreenId) {
        self.part_screen(at);
        if !at.is_far() {
            // Nobody would quit. An app that comes back soon asks for it again, so nothing is hurried.
            self.departing = None;
        }
        if let Some(mut gone) = self.screens.remove(at) {
            if let Some(asking) = gone.asking.take() {
                self.give_back(asking.outgoing);
            }
            self.hand_over(gone.questions);
        }
    }

    /// Never comes before a snapshot of what was so by now.
    pub(super) fn send_to(&mut self, at: ScreenId, what: ToScreen) {
        match self.screens.get_mut(at) {
            Some(screen) if screen.feed.is_behind => screen.feed.held.push(what),
            _ => self.for_screens.push_back((at, what)),
        }
    }

    fn add(&mut self, at: ScreenId, snapshot: Snapshot) {
        if let Some(screen) = self.screens.get_mut(at) {
            screen.feed.due.push(snapshot);
        }
    }

    /// Sends what was added, at once: the screen would draw between the parts.
    fn send_added(&mut self, at: ScreenId) {
        if let Some(screen) = self.screens.get_mut(at)
            && !screen.feed.due.is_empty()
        {
            screen.feed.last += 1;
            let number = screen.feed.last;
            let snapshots = std::mem::take(&mut screen.feed.due);
            self.send_to(at, ToScreen::Show { number, snapshots });
        }
    }

    /// Sends all that the screen shows, whatever it has.
    fn send_all(&mut self, at: ScreenId) {
        if let Some(screen) = self.screens.get_mut(at) {
            screen.feed.sent = None;
            screen.feed.shown = screen.feed.last;
            screen.feed.is_unsure = true;
            screen.copies.doubt();
        }
        self.catch_up(at);
    }

    fn catch_up(&mut self, at: ScreenId) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        if std::mem::take(&mut screen.feed.is_behind) || screen.feed.sent.is_none() {
            self.refresh_screen(at);
        }
        self.release(at);
    }

    fn release(&mut self, at: ScreenId) {
        if let Some(screen) = self.screens.get_mut(at) {
            let held = screen.feed.held.drain(..);
            self.for_screens.extend(held.map(|what| (at, what)));
        }
    }

    /// Whether the screen can be sent something that changed. If not yet, it is later.
    pub(super) fn may_send(&mut self, at: ScreenId) -> bool {
        if self.saving.holds_screens() {
            return false;
        }
        self.screens.get_mut(at).is_some_and(|screen| {
            screen.feed.is_behind |= screen.feed.is_open && screen.feed.is_waiting();
            screen.feed.is_open && !screen.feed.is_behind
        })
    }

    pub(super) fn refresh_sidebars(&mut self) {
        for at in self.screens.ids() {
            if self.may_send(at) {
                self.refresh_icons(at);
                self.refresh_sidebar(at);
                self.send_added(at);
            }
        }
    }

    /// Sends the screens what changed.
    pub(super) fn refresh(&mut self) {
        self.hold_selected();
        self.withdraw_notifications();
        self.follow_errands();
        self.keep_awake();
        self.lives.values().for_each(super::Live::watch_agents);
        self.look_at_pulls();
        self.let_go_of_answers();
        for at in self.screens.ids() {
            if self.may_send(at) {
                self.refresh_screen(at);
            }
        }
    }

    fn refresh_screen(&mut self, at: ScreenId) {
        self.tell_sheets(at);
        let is_new = |screen: &Screen| screen.feed.sent.is_none();
        if self.screens.get(at).is_some_and(is_new) {
            return self.send_whole(at);
        }
        self.refresh_drafts(at);
        self.refresh_icons(at);
        self.refresh_sidebar(at);
        self.refresh_menus(at);
        self.refresh_settings(at);
        self.refresh_session(at);
        self.send_added(at);
        self.go_on_with_earlier(at);
    }

    /// Adds what is about the selected session, if the user can see that.
    fn refresh_session(&mut self, at: ScreenId) {
        let shows = |screen: &&Screen| screen.is_front && !screen.is_between;
        let Some(screen) = self.screens.get(at).filter(shows) else {
            return;
        };
        if screen.feed.of_session().is_none() {
            return self.add_whole_session(at);
        }
        if let Some(output) = self.new_output(at) {
            self.add(at, Snapshot::Terminal { body: output });
        }
        self.refresh_errands(at);
        self.refresh_pull(at);
        self.refresh_chat(at);
        self.refresh_changes(at);
    }

    fn add_whole_session(&mut self, at: ScreenId) {
        let made = self.made_for(at, |screen| {
            let sent = OfSession {
                chat: self.chat(screen),
                errands: self.errands_shown(screen),
                pull: self.pull_shown(screen),
                output: None,
            };
            (sent, self.changes(screen), self.first_output(screen))
        });
        let Some((mut of_session, changes, output)) = made else {
            return;
        };
        if let Some(screen) = self.screens.get_mut(at) {
            screen.find_in(&mut of_session.chat);
            screen.leave_out_earlier(&mut of_session.chat);
            screen.changes_differ = false;
        }
        let parts = [
            Snapshot::Chat {
                body: Box::new(of_session.chat.clone()),
            },
            Snapshot::Changes { body: changes },
            Snapshot::Terminal { body: output },
            Snapshot::Errands {
                body: of_session.errands.clone(),
            },
            Snapshot::Pull {
                body: Box::new(of_session.pull.snapshot()),
            },
        ];
        if let Some(sent) = self.sent(at) {
            sent.of_session = Some(of_session);
        }
        for part in parts {
            self.add(at, part);
        }
    }

    /// Has the screen sent more as soon as it shows this, if it is to have more rows.
    fn go_on_with_earlier(&mut self, at: ScreenId) {
        if let Some(screen) = self.screens.get_mut(at)
            && screen.is_front
            && (screen.asks_earlier.is_some() || screen.lacks_found_row())
        {
            screen.feed.is_behind = screen.feed.is_waiting();
        }
    }

    fn send_whole(&mut self, at: ScreenId) {
        let made = self.made_for(at, |screen| Sent {
            icons: self.icons.number(),
            sidebar: self.sidebar(screen),
            menus: self.menus(screen),
            settings: screen.shows_settings.then(|| self.settings(screen)),
            of_session: None,
        });
        let Some(sent) = made else {
            return;
        };
        let settings = sent
            .settings
            .clone()
            .map(|body| Snapshot::Settings { body });
        let parts = [
            Snapshot::Icons {
                body: self.icons.snapshot(),
            },
            Snapshot::Sidebar {
                body: Box::new(sent.sidebar.clone()),
            },
        ];
        self.refresh_drafts(at);
        self.send_to(
            at,
            ToScreen::Menus {
                menus: Box::new(sent.menus.clone()),
            },
        );
        if let Some(screen) = self.screens.get_mut(at) {
            screen.feed.sent = Some(Box::new(sent));
        }
        for part in parts.into_iter().chain(settings) {
            self.add(at, part);
        }
        self.refresh_session(at);
        self.send_added(at);
        // It may have missed that too.
        if let Some(screen) = self.screens.get_mut(at) {
            let is_question = |what: &ToScreen| matches!(what, ToScreen::Ask { .. });
            screen.feed.held.retain(|what| !is_question(what));
        }
        self.ask_again(at);
        self.go_on_with_earlier(at);
    }

    fn sent_of_session(&mut self, at: ScreenId) -> Option<&mut OfSession> {
        self.screens.get_mut(at)?.feed.of_session_mut()
    }

    /// To put something new in the place of what the screen was sent.
    fn sent(&mut self, at: ScreenId) -> Option<&mut Sent> {
        self.screens.get_mut(at)?.feed.sent.as_deref_mut()
    }

    fn refresh_icons(&mut self, at: ScreenId) {
        let number = self.icons.number();
        if let Some(sent) = self.sent(at)
            && sent.icons != number
        {
            sent.icons = number;
            let body = self.icons.snapshot();
            self.add(at, Snapshot::Icons { body });
        }
    }

    fn refresh_sidebar(&mut self, at: ScreenId) {
        let sidebar = self.made_for(at, |screen| self.sidebar(screen));
        if let Some(sidebar) = sidebar
            && let Some(sent) = self.sent(at)
            && sidebar != sent.sidebar
        {
            sent.sidebar = sidebar.clone();
            self.add(
                at,
                Snapshot::Sidebar {
                    body: Box::new(sidebar),
                },
            );
        }
    }

    fn refresh_menus(&mut self, at: ScreenId) {
        let menus = self.screens.get(at).map(|screen| self.menus(screen));
        if let Some(menus) = menus
            && let Some(sent) = self.sent(at)
            && menus != sent.menus
        {
            sent.menus = menus.clone();
            self.send_to(
                at,
                ToScreen::Menus {
                    menus: Box::new(menus),
                },
            );
        }
    }

    fn refresh_settings(&mut self, at: ScreenId) {
        let new = self.made_for(at, |screen| {
            screen.shows_settings.then(|| self.settings(screen))
        });
        if let Some(new) = new.flatten()
            && let Some(sent) = self.sent(at)
            && sent.settings.as_ref() != Some(&new)
        {
            sent.settings = Some(new.clone());
            self.add(at, Snapshot::Settings { body: new });
        }
    }

    fn refresh_errands(&mut self, at: ScreenId) {
        let errands = self.made_for(at, |screen| {
            (screen.panel == Some(SidePanel::Errand)).then(|| self.errands_shown(screen))
        });
        let Some(errands) = errands.flatten() else {
            return;
        };
        if errands.shown.is_none() {
            self.send_to(
                at,
                ToScreen::ClosePanel {
                    panel: SidePanel::Errand,
                },
            );
        }
        if let Some(sent) = self.sent_of_session(at)
            && errands != sent.errands
        {
            let old = std::mem::replace(&mut sent.errands, errands.clone());
            let is_same = old.shown == errands.shown;
            let rows = if is_same { &old.rows[..] } else { &[] };
            let rows = Rows::between(rows, &errands.rows);
            self.add(
                at,
                Snapshot::Errands {
                    body: ErrandsSnapshot {
                        keep: rows.keep,
                        grows: rows.grows,
                        rows: rows.between,
                        keep_end: rows.keep_end,
                        ..errands
                    },
                },
            );
        }
    }

    fn refresh_pull(&mut self, at: ScreenId) {
        let pull = self.made_for(at, |screen| (shows_pull(screen), self.pull_shown(screen)));
        // While the panel is closed, it only is not to keep that of another session.
        if let Some((is_open, pull)) = pull
            && let Some(sent) = self.sent_of_session(at)
            && pull != sent.pull
            && (is_open || (&pull.session, &pull.pull) != (&sent.pull.session, &sent.pull.pull))
        {
            sent.pull = pull.clone();
            let snapshot = self.made_for(at, |_| pull.snapshot());
            if let Some(snapshot) = snapshot {
                self.add(
                    at,
                    Snapshot::Pull {
                        body: Box::new(snapshot),
                    },
                );
            }
        }
    }

    fn refresh_chat(&mut self, at: ScreenId) {
        let mut chat = self.made_for(at, |screen| self.chat(screen));
        if let Some((screen, chat)) = self.screens.get_mut(at).zip(chat.as_mut()) {
            screen.find_in(chat);
            screen.leave_out_earlier(chat);
        }
        if let Some(chat) = chat
            && let Some(sent) = self.sent_of_session(at)
            && chat != sent.chat
        {
            let old = std::mem::replace(&mut sent.chat, chat.clone());
            let id = |chat: &ChatSnapshot| chat.session.as_ref().map(|session| session.id.clone());
            let is_same = id(&old) == id(&chat);
            let rows = if is_same { &old.rows[..] } else { &[] };
            let rows = Rows::between(rows, &chat.rows);
            self.add(
                at,
                Snapshot::Chat {
                    body: Box::new(ChatSnapshot {
                        keep: rows.keep,
                        grows: rows.grows,
                        rows: rows.between,
                        keep_end: rows.keep_end,
                        ..chat
                    }),
                },
            );
        }
    }

    fn refresh_changes(&mut self, at: ScreenId) {
        // Compared by a mark, not by value: they can be large.
        let changes = self.made_for(at, |screen| {
            screen.changes_differ.then(|| self.changes(screen))
        });
        if let Some(changes) = changes.flatten() {
            if let Some(screen) = self.screens.get_mut(at) {
                screen.changes_differ = false;
            }
            self.add(at, Snapshot::Changes { body: changes });
        }
    }
}

/// How rows differ from those that the screen has.
#[derive(Debug, Default, PartialEq)]
struct Rows {
    /// The first ones that are the same.
    keep: u32,
    /// What the row after them has more.
    grows: Option<Growth>,
    /// The rows after that.
    between: Vec<ChatRow>,
    /// The last ones that are the same.
    keep_end: u32,
}

impl Rows {
    fn between(old: &[ChatRow], new: &[ChatRow]) -> Self {
        let same = |(before, after): &(&ChatRow, &ChatRow)| before == after;
        let start = old.iter().zip(new).take_while(same).count();
        let (old, new) = (&old[start..], &new[start..]);
        let end = (old.iter().rev().zip(new.iter().rev()))
            .take_while(same)
            .count();
        let (old, new) = (&old[..old.len() - end], &new[..new.len() - end]);
        let grows = old.first().zip(new.first());
        let grows = grows.and_then(|(before, after)| growth(before, after));
        Self {
            keep: u32::try_from(start).unwrap_or_default(),
            between: new[usize::from(grows.is_some())..].to_vec(),
            grows,
            keep_end: u32::try_from(end).unwrap_or_default(),
        }
    }
}

/// What a message of the agent has more than before, as while it arrives.
fn growth(before: &ChatRow, after: &ChatRow) -> Option<Growth> {
    match (before, after) {
        (
            ChatRow::Assistant { id, text, .. },
            ChatRow::Assistant {
                id: same,
                text: whole,
                streaming,
            },
        ) if id == same => Some(Growth {
            text: whole.strip_prefix(text.as_str())?.to_owned(),
            streaming: *streaming,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_agent::{Approval, Inquiry};
    use redshift_core::agent::AgentId;
    use redshift_core::queue::Queued;
    use redshift_core::timeline::{Item, Timeline, ToolKind};

    use super::super::question::About;
    use super::super::testing::{open, shows, take, with_sessions};
    use super::super::{Activity, STATE};
    use super::*;
    use redshift_protocol::contract::{Action, Decision, Interruption};
    use redshift_protocol::link::Readable as _;
    use redshift_protocol::message::{Part, Question, Refusal, Shown};

    const AT: ScreenId = ScreenId::WINDOW;
    /// How many parts a screen has without the settings.
    const PARTS: usize = 7;
    /// Those that are about the selected session.
    const OF_SESSION: usize = 5;

    fn said(id: u32, text: &str) -> ChatRow {
        ChatRow::Assistant {
            id,
            text: text.into(),
            streaming: true,
        }
    }

    /// As the screens do it.
    fn apply(old: &[ChatRow], new: &Rows) -> Vec<ChatRow> {
        let keep = usize::try_from(new.keep).unwrap();
        let mut rows = old[..keep].to_vec();
        if let Some(growth) = &new.grows {
            let ChatRow::Assistant { id, text, .. } = &old[keep] else {
                panic!("{:?}", old[keep]);
            };
            rows.push(ChatRow::Assistant {
                id: *id,
                text: format!("{text}{}", growth.text),
                streaming: growth.streaming,
            });
        }
        rows.extend(new.between.iter().cloned());
        let end = old.len() - usize::try_from(new.keep_end).unwrap();
        rows.extend_from_slice(&old[end..]);
        rows
    }

    #[test]
    fn rows_are_put_together_from_what_changed() {
        let ended = |id| ChatRow::Interrupted {
            id,
            by: Interruption::User,
            can_continue: false,
        };
        let all = [
            vec![],
            vec![said(0, "a")],
            vec![said(0, "ab"), ended(1)],
            vec![said(0, "ab"), ended(1), said(2, "c"), ended(3)],
            vec![said(0, "ab"), ended(1), said(2, "cd"), ended(3)],
            vec![said(0, "b"), ended(1), said(2, "d"), ended(3)],
            vec![ended(1), ended(1), ended(1)],
            vec![ended(1)],
        ];
        for old in &all {
            for new in &all {
                let changed = Rows::between(old, new);
                assert_eq!(&apply(old, &changed), new, "{old:?}: {changed:?}");
            }
        }
    }

    #[test]
    fn only_what_is_new_of_the_rows_is_sent() {
        let old = [said(0, "a"), said(1, "b"), said(2, "c")];
        let new = [said(0, "a"), said(1, "bcd"), said(2, "c")];
        let grows = Some(Growth {
            text: "cd".into(),
            streaming: true,
        });
        let expected = Rows {
            keep: 1,
            grows,
            between: Vec::new(),
            keep_end: 1,
        };
        assert_eq!(Rows::between(&old, &new), expected);
        let changed = [said(0, "a"), said(1, "x"), said(2, "c")];
        let expected = Rows {
            keep: 1,
            between: vec![said(1, "x")],
            keep_end: 1,
            ..Rows::default()
        };
        assert_eq!(Rows::between(&old, &changed), expected);
    }

    fn approval(id: &str) -> Approval {
        Approval {
            id: id.into(),
            tool: "Bash".into(),
            kind: ToolKind::Command,
            detail: String::new(),
            text: String::new(),
            reason: None,
            session_scope: Vec::new(),
        }
    }

    /// The approvals and the questions that wait in "a".
    fn waiting(state: &State) -> (Vec<&str>, Vec<&str>) {
        let exchange = &state.lives["a"].exchange;
        let approvals = exchange.approvals.iter().map(|it| it.id.as_str());
        let inquiries = exchange.inquiries.iter().map(|it| it.id.as_str());
        (approvals.collect(), inquiries.collect())
    }

    fn ask(state: &mut State, approvals: &[&str], questions: &[&str]) {
        let exchange = &mut state.lives.get_mut("a").unwrap().exchange;
        exchange
            .approvals
            .extend(approvals.iter().map(|id| approval(id)));
        let inquiries = questions.iter().map(|id| Inquiry {
            id: (*id).into(),
            questions: Vec::new(),
        });
        exchange.inquiries.extend(inquiries);
    }

    #[test]
    fn an_approval_is_answered_only_from_a_screen_that_showed_it() {
        let (mut state, data) = with_sessions();
        let decide = |state: &mut State, session: &str, approval: &str| {
            let action = Action::Decide {
                session: session.into(),
                errand: None,
                approval: approval.into(),
                decision: Decision::Deny,
            };
            let why = state.refusal(AT, &action);
            if why.is_none() {
                state.perform(AT, action);
            }
            why
        };
        ask(&mut state, &["x"], &[]);
        let not_shown = Some(Refusal::NotShown);
        assert_eq!(
            decide(&mut state, "a", "x"),
            not_shown,
            "it was not sent yet"
        );
        state.refresh();
        let why = decide(&mut state, "a", "x");
        assert_eq!(why, not_shown, "the screen may not show it");
        shows(&mut state, AT);
        ask(&mut state, &["y"], &[]);
        state.refresh();
        assert_eq!(decide(&mut state, "a", "y"), not_shown);
        assert_eq!(decide(&mut state, "b", "x"), Some(Refusal::Gone));
        assert_eq!(waiting(&state).0, ["x", "y"]);
        assert_eq!(decide(&mut state, "a", "x"), None);
        assert_eq!(decide(&mut state, "a", "x"), Some(Refusal::Gone));
        assert_eq!(waiting(&state).0, ["y"], "it still shows that");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_message_denies_only_what_it_names() {
        let (mut state, data) = with_sessions();
        // A denial ends its turn, so what is sent waits for that.
        state.workspace.session_mut("a").unwrap().agent = AgentId::Antigravity;
        let send = |state: &mut State, denies: &[&str]| {
            let action = Action::Send {
                session: "a".into(),
                text: "no".into(),
                mentions: Vec::new(),
                denies: denies.iter().map(|id| (*id).to_owned()).collect(),
            };
            state.send_by_itself(AT, action);
        };
        ask(&mut state, &["x", "y"], &["p", "q"]);
        state.refresh();
        shows(&mut state, AT);
        ask(&mut state, &["z"], &[]);
        send(&mut state, &[]);
        assert_eq!(waiting(&state), (vec!["x", "y", "z"], vec!["p", "q"]));
        send(&mut state, &["x", "p", "z"]);
        let left = (vec!["y", "z"], vec!["q"]);
        assert_eq!(waiting(&state), left, "nobody could see the last one");
        let queue = &state.workspace.session("a").unwrap().queue;
        assert_eq!(queue.items().len(), 2, "both messages wait for the turn");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_queued_message_goes_by_a_shortcut_only_while_nothing_is_asked() {
        let (mut state, data) = with_sessions();
        let queue = &mut state.workspace.session_mut("a").unwrap().queue;
        for id in ["first", "second"] {
            queue.push(Queued {
                id: id.into(),
                text: id.into(),
                mentions: Vec::new(),
                attachments: Vec::new(),
                quotes: None,
                asks: None,
            });
        }
        let next = |state: &State| {
            let menus = state.menus(state.screens.get(AT).unwrap());
            menus.selected.unwrap().next_queued
        };
        assert_eq!(next(&state).as_deref(), Some("first"));
        for (approvals, questions) in [(&["x"][..], &[][..]), (&[], &["p"])] {
            ask(&mut state, approvals, questions);
            assert_eq!(next(&state), None);
            let exchange = &mut state.lives.get_mut("a").unwrap().exchange;
            exchange.approvals.clear();
            exchange.inquiries.clear();
            assert!(next(&state).is_some());
        }
        state.workspace.session_mut("a").unwrap().lose_talk(0);
        assert_eq!(next(&state), None, "only a new conversation goes on");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_last_rows_go_first_and_at_least_one_does() {
        let rows: Vec<ChatRow> = (0..10).map(|id| said(id, "x")).collect();
        let size = serde_json::to_vec(&rows[0]).unwrap().len();
        let amount = |rows, bytes| Amount { rows, bytes };
        assert_eq!(begin(&rows, ALL), 0);
        assert_eq!(begin(&rows, amount(3, 1000)), 7);
        assert_eq!(begin(&rows, amount(3, 2 * size)), 8);
        assert_eq!(begin(&rows, amount(3, 1)), 9);
        assert_eq!(begin(&rows, amount(30, 1000)), 0);
        assert_eq!(begin(&[], amount(3, 1000)), 0);
    }

    /// What a screen shows of a conversation.
    fn cut(
        screen: &mut Screen,
        state: &State,
        session: &str,
        ids: std::ops::Range<u32>,
    ) -> (u32, u32, usize) {
        screen.selected = Some(session.into());
        let mut chat = state.chat(screen);
        chat.rows = ids.map(|id| said(id, "x")).collect();
        screen.leave_out_earlier(&mut chat);
        let first = chat.rows.first().map_or(0, ChatRow::id);
        (chat.earlier, first, chat.rows.len())
    }

    #[test]
    fn earlier_rows_come_when_a_far_screen_asks() {
        let (mut state, data) = with_sessions();
        let far = state.screens.add(None);
        let mut screen = state.screens.remove(far).unwrap();
        let ask = |screen: &mut Screen, session: &str, row, to_start| {
            let row = Row {
                session: session.into(),
                row,
            };
            screen.asks_earlier = Some(Earlier { row, to_start });
        };
        assert_eq!(cut(&mut screen, &state, "a", 0..1000), (800, 800, 200));
        assert_eq!(
            cut(&mut screen, &state, "a", 0..1010),
            (800, 800, 210),
            "it grows"
        );
        ask(&mut screen, "a", 800, false);
        assert_eq!(cut(&mut screen, &state, "a", 0..1010), (600, 600, 410));
        ask(&mut screen, "a", 800, false);
        assert_eq!(
            cut(&mut screen, &state, "a", 0..1010),
            (600, 600, 410),
            "once"
        );
        ask(&mut screen, "b", 600, false);
        assert_eq!(
            cut(&mut screen, &state, "a", 0..1010),
            (600, 600, 410),
            "of another"
        );
        assert_eq!(
            cut(&mut screen, &state, "a", 0..700),
            (600, 600, 100),
            "it was cut"
        );
        assert_eq!(
            cut(&mut screen, &state, "a", 0..500),
            (300, 300, 200),
            "all of it"
        );
        ask(&mut screen, "a", 300, true);
        assert_eq!(cut(&mut screen, &state, "a", 0..500), (0, 0, 500));
        assert_eq!(cut(&mut screen, &state, "b", 0..500), (300, 300, 200));
        assert_eq!(
            cut(&mut screen, &state, "a", 0..500),
            (300, 300, 200),
            "it was left"
        );
        let window = state.screens.get_mut(AT).unwrap();
        let mut window = std::mem::replace(window, Screen::new(AT, None));
        assert_eq!(cut(&mut window, &state, "a", 5..1000), (0, 5, 995));
        assert_eq!(cut(&mut window, &state, "a", 0..1000), (0, 0, 1000));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn all_earlier_rows_come_bit_by_bit_once_the_user_wants_the_first() {
        let (mut state, data) = with_sessions();
        let far = state.screens.add(Some("a".into()));
        let text = "x".repeat(1000);
        let item = Item::Assistant { text };
        state.lives.get_mut("a").unwrap().exchange.timeline = Timeline::restore(vec![item; 1000]);
        open(&mut state, far);
        let row = Row {
            session: "a".into(),
            row: 1,
        };
        state.screens.get_mut(far).unwrap().asks_earlier = Some(Earlier {
            row,
            to_start: true,
        });
        state.refresh();
        let (mut all, mut others) = (Vec::new(), 0);
        loop {
            let sent = take(&mut state, far);
            let mut chats = snapshots(&sent).filter_map(|snapshot| match snapshot {
                Snapshot::Chat { body: chat } => {
                    Some((chat.earlier, chat.rows.len(), chat.keep_end))
                }
                _ => None,
            });
            let Some(chat) = chats.next() else {
                break;
            };
            assert_eq!(chats.next(), None);
            all.push(chat);
            // What else there is does not wait for all of them.
            state.send_to(far, ToScreen::ShowSidebar);
            others += sent
                .iter()
                .filter(|it| **it == ToScreen::ShowSidebar)
                .count();
            shows(&mut state, far);
            state.catch_up(far);
        }
        let expected = [
            (552, 248, 200),
            (304, 248, 448),
            (56, 248, 696),
            (0, 56, 944),
        ];
        assert_eq!((&all[..], others), (&expected[..], 3));
        std::fs::remove_dir_all(data).unwrap();
    }

    /// The number and the row of where the user is, how many rows the screen lacks, and how many come.
    type SentChat = (Option<(u32, u32)>, u32, usize);

    /// What the screen is sent of the conversation until nothing more comes.
    fn sent_chats(state: &mut State, at: ScreenId) -> Vec<SentChat> {
        let mut all = Vec::new();
        loop {
            let sent = take(state, at);
            let chats = snapshots(&sent).filter_map(|snapshot| match snapshot {
                Snapshot::Chat { body: chat } => {
                    let place = chat.find.as_ref().and_then(|find| find.at.as_ref());
                    let rows = chat.rows.len();
                    Some((place.map(|at| (at.number, at.row)), chat.earlier, rows))
                }
                _ => None,
            });
            let before = all.len();
            all.extend(chats);
            if all.len() == before {
                return all;
            }
            shows(state, at);
            state.catch_up(at);
        }
    }

    fn far_with_a_long_conversation(state: &mut State) -> ScreenId {
        let far = state.screens.add(Some("a".into()));
        let mut items: Vec<Item> = (0..1000)
            .map(|_| Item::Assistant {
                text: "x".repeat(1000),
            })
            .collect();
        for at in [100, 300, 900] {
            items[at] = Item::Assistant {
                text: "**fo**und".into(),
            };
        }
        state.lives.get_mut("a").unwrap().exchange.timeline = Timeline::restore(items);
        open(state, far);
        take(state, far);
        shows(state, far);
        far
    }

    fn look_for(state: &mut State, at: ScreenId, text: &str) {
        let action = Action::Find {
            session: "a".into(),
            text: text.into(),
            near: 1000,
        };
        state.perform(at, action);
        state.refresh();
    }

    fn go_beside(state: &mut State, at: ScreenId, forward: bool) {
        let action = Action::FindBeside {
            session: "a".into(),
            forward,
        };
        state.perform(at, action);
        state.refresh();
    }

    #[test]
    fn a_far_screen_hears_of_all_places_and_gets_the_rows_up_to_where_the_user_goes() {
        let (mut state, data) = with_sessions();
        let far = far_with_a_long_conversation(&mut state);
        let first = state.screens.get(far).unwrap().begins.clone().unwrap().row;
        look_for(&mut state, far, "FOUND");
        let sent = sent_chats(&mut state, far);
        let ids = [sent[0].0.unwrap().1];
        assert!(ids[0] >= first, "it is here");
        assert_eq!((sent.len(), sent[0].0.unwrap().0), (1, 3));
        go_beside(&mut state, far, false);
        let sent = sent_chats(&mut state, far);
        let place = sent[0].0;
        assert_eq!(place.unwrap().0, 2);
        assert_eq!(sent[0].2, 0, "the user hears of it first");
        assert!(sent.len() > 2, "bit by bit");
        assert!(sent.iter().all(|sent| sent.0 == place));
        assert_eq!(sent.last().unwrap().1, 300, "nothing before it");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn no_more_rows_come_once_the_user_ends_the_search_or_goes_elsewhere() {
        let (mut state, data) = with_sessions();
        let far = far_with_a_long_conversation(&mut state);
        look_for(&mut state, far, "found");
        sent_chats(&mut state, far);
        go_beside(&mut state, far, true);
        let step = |state: &mut State| {
            shows(state, far);
            state.catch_up(far);
            take(state, far);
            state.screens.get(far).unwrap().begins.clone().unwrap().row
        };
        take(&mut state, far);
        let first = step(&mut state);
        assert!(first > 101);
        look_for(&mut state, far, "");
        shows(&mut state, far);
        state.catch_up(far);
        assert!(sent_chats(&mut state, far).len() <= 1);
        let screen = state.screens.get(far).unwrap();
        assert_eq!(screen.begins.as_ref().unwrap().row, first);
        assert!(screen.finding.is_none());

        look_for(&mut state, far, "found");
        state.screens.get_mut(far).unwrap().selected = Some("b".into());
        state.refresh();
        shows(&mut state, far);
        state.catch_up(far);
        assert!(state.screens.get(far).unwrap().finding.is_none());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn each_screen_looks_for_its_own() {
        let (mut state, data) = with_sessions();
        let far = far_with_a_long_conversation(&mut state);
        open(&mut state, AT);
        look_for(&mut state, AT, "xx");
        assert!(state.screens.get(far).unwrap().finding.is_none());
        assert!(state.screens.get(AT).unwrap().finding.is_some());
        std::fs::remove_dir_all(data).unwrap();
    }

    fn rename(state: &mut State, title: &str) {
        state.workspace.session_mut("a").unwrap().title = title.into();
        state.refresh();
    }

    fn numbers(sent: &[ToScreen]) -> Vec<u64> {
        let number = |what: &ToScreen| match what {
            ToScreen::Show { number, .. } => Some(*number),
            _ => None,
        };
        sent.iter().filter_map(number).collect()
    }

    fn snapshots(sent: &[ToScreen]) -> impl Iterator<Item = &Snapshot> {
        sent.iter().flat_map(|what| match what {
            ToScreen::Show { snapshots, .. } => &snapshots[..],
            _ => &[],
        })
    }

    /// The titles of the first session in the sidebars that were sent.
    fn titles(sent: &[ToScreen]) -> Vec<&str> {
        let mut titles = Vec::new();
        for snapshot in snapshots(sent) {
            if let Snapshot::Sidebar { body: sidebar } = snapshot {
                titles.push(&*sidebar.sessions[0].item.title);
            }
        }
        titles
    }

    /// The state of [`with_sessions`] in its place, as [`shown`] and [`lost`] use it.
    struct App(PathBuf);

    impl App {
        fn new() -> Self {
            let (state, data) = with_sessions();
            STATE.set(Some(state));
            Self(data)
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    #[test]
    fn a_slow_screen_gets_only_the_latest() {
        let _app = App::new();
        on(|state| rename(state, "one"));
        let first = on(|state| take(state, AT));
        assert_eq!(titles(&first), ["one"]);
        for title in ["two", "three", "four"] {
            on(|state| rename(state, title));
        }
        assert_eq!(on(|state| take(state, AT)), [], "it is waited for");
        assert_eq!(snapshots(&first).count(), 2, "with the chat");
        let numbers = numbers(&first);
        let [last] = numbers[..] else {
            panic!("they go together: {first:?}");
        };
        shown(AT, last - 1);
        assert_eq!(on(|state| take(state, AT)), [], "it does not show yet");
        shown(AT, last);
        let next = on(|state| take(state, AT));
        assert_eq!(titles(&next), ["four"]);
        shown(AT, last + 100);
        assert_eq!(on(|state| take(state, AT)), [], "it has all");
        // One that it was not sent does not count for later.
        on(|state| rename(state, "five"));
        assert_eq!(titles(&on(|state| take(state, AT))), ["five"]);
        on(|state| rename(state, "six"));
        assert_eq!(on(|state| take(state, AT)), []);
    }

    #[test]
    fn nothing_overtakes_a_snapshot_from_before() {
        let _app = App::new();
        on(|state| rename(state, "one"));
        let first = on(|state| take(state, AT));
        on(|state| {
            rename(state, "two");
            let (session, kept) = ("a".into(), None);
            state.ask_user(AT, About::DeleteSession { session, kept });
            state.send_to(AT, ToScreen::OpenUrl { url: "url".into() });
        });
        assert_eq!(on(|state| take(state, AT)), [], "they wait too");
        shown(AT, *numbers(&first).last().unwrap());
        let next = on(|state| take(state, AT));
        assert_eq!(titles(&next), ["two"]);
        let [.., ToScreen::Ask { question, .. }, ToScreen::OpenUrl { .. }] = &next[..] else {
            panic!("{next:?}");
        };
        let Question::Confirm { title, .. } = question else {
            panic!("{question:?}");
        };
        assert!(title.contains("two"), "it is about what shows: {title}");
    }

    #[test]
    fn what_was_lost_is_sent_again_but_not_forever() {
        let _app = App::new();
        on(|state| {
            state.tell_user(Some(AT), || ("t".into(), "m".into()));
            shows(state, AT);
        });
        on(|state| rename(state, "one"));
        on(|state| take(state, AT));
        lost(AT);
        let all = on(|state| take(state, AT));
        assert_eq!(titles(&all), ["one"]);
        assert_eq!(snapshots(&all).count(), PARTS, "every part: {all:?}");
        assert!(matches!(all.last(), Some(ToScreen::Ask { .. })), "{all:?}");
        lost(AT);
        assert_eq!(on(|state| take(state, AT)), [], "it would go on so");
        on(|state| rename(state, "two"));
        let all = on(|state| take(state, AT));
        assert_eq!(
            (titles(&all), snapshots(&all).count()),
            (vec!["two"], PARTS)
        );
        shown(AT, *numbers(&all).last().unwrap());
        on(|state| rename(state, "three"));
        lost(AT);
        let again = on(|state| take(state, AT));
        assert_eq!(titles(&again), ["three", "three"]);
        assert_eq!(snapshots(&again).count(), 2 + PARTS);
        // The screen says so of the one before.
        shown(AT, numbers(&again)[0]);
        lost(AT);
        assert_eq!(on(|state| take(state, AT)), [], "it would go on so");
    }

    #[test]
    fn a_closed_screen_gets_nothing_until_it_opens() {
        let _app = App::new();
        close_screen(AT);
        on(|state| {
            rename(state, "one");
            state.tell_user(None, || ("t".into(), "m".into()));
        });
        assert_eq!(on(|state| take(state, AT)), []);
        open_screen(AT, "ja-JP", None);
        let all = on(|state| take(state, AT));
        assert_eq!(
            (titles(&all), snapshots(&all).count()),
            (vec!["one"], PARTS - OF_SESSION)
        );
        assert!(matches!(all.last(), Some(ToScreen::Ask { .. })), "{all:?}");
        assert_eq!(on(|state| state.screens.get(AT).unwrap().language), "ja");
    }

    #[test]
    fn what_is_about_the_session_goes_only_to_a_screen_in_front() {
        let _app = App::new();
        let next = || {
            on(State::refresh);
            let sent = on(|state| take(state, AT));
            if let Some(last) = numbers(&sent).last() {
                shown(AT, *last);
            }
            sent
        };
        let chats = |sent: &[ToScreen]| {
            let chat = |part: &Snapshot| match part {
                Snapshot::Chat { body } => Some((body.keep, body.rows.len())),
                _ => None,
            };
            snapshots(sent).filter_map(chat).collect::<Vec<_>>()
        };
        let say = |text: &str| {
            let item = Item::Assistant { text: text.into() };
            on(|state| {
                let live = state.lives.get_mut("a").unwrap();
                live.exchange.timeline.push(item);
            });
        };
        say("one");
        part_screen(AT);
        open_screen(AT, "en", None);
        let first = next();
        assert_eq!((chats(&first), snapshots(&first).count()), (vec![], 2));
        on(|state| state.screens.get_mut(AT).unwrap().is_front = true);
        let whole = next();
        assert_eq!(snapshots(&whole).count(), OF_SESSION);
        assert_eq!(chats(&whole), [(0, 1)]);
        on(|state| state.screens.get_mut(AT).unwrap().is_front = false);
        say("two");
        on(|state| rename(state, "new"));
        let behind = next();
        assert_eq!((titles(&behind), chats(&behind)), (vec!["new"], vec![]));
        on(|state| state.screens.get_mut(AT).unwrap().is_front = true);
        assert_eq!(chats(&next()), [(1, 1)], "only what is new");
        assert_eq!(next(), []);
        on(|state| state.leave("a"));
        assert_eq!(chats(&next()), [], "what it showed stays meanwhile");
        on(|state| state.go_on_to(AT, Some("b")));
        assert_eq!(chats(&next()), [(0, 0)]);
        on(|state| {
            state.leave("b");
            state.go_on_to(AT, None);
        });
        assert_eq!(chats(&next()), [(0, 0)], "without a session");
    }

    /// What the screen passes on is just as the host made it.
    #[test]
    fn a_screen_can_read_every_part() {
        let _app = App::new();
        on(|state| state.screens.get_mut(AT).unwrap().shows_settings = true);
        lost(AT);
        let mut parts = Vec::new();
        for what in on(|state| take(state, AT)) {
            let json = serde_json::to_string(&what).unwrap();
            let read = ToScreen::<Shown>::read(json.as_bytes()).unwrap();
            let (
                ToScreen::Show { snapshots, .. },
                ToScreen::Show {
                    snapshots: shown, ..
                },
            ) = (what, read)
            else {
                continue;
            };
            for (snapshot, shown) in snapshots.into_iter().zip(shown) {
                let sent = serde_json::to_value(snapshot).unwrap();
                assert_eq!(shown.body.get(), sent["body"].to_string());
                parts.push(shown.part);
            }
        }
        let expected = [
            Part::Icons,
            Part::Sidebar,
            Part::Settings,
            Part::Chat,
            Part::Changes,
            Part::Terminal,
            Part::Errands,
            Part::Pull,
        ];
        assert_eq!(parts, expected);
    }

    #[test]
    fn the_menus_say_how_much_goes_on() {
        let _app = App::new();
        let working = |state: &State| state.menus(state.screens.get(AT).unwrap()).work.agents;
        assert_eq!(on(|state| working(state)), 0);
        on(|state| {
            state.lives.get_mut("b").unwrap().working_since = Some(1);
            let activity = state.lives["b"].activity();
            assert_eq!(usize::from(activity != Activity::Idle), working(state));
        });
    }
}
