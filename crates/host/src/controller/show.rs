// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What each screen was sent, and what it is sent next: only what changed, and only once it shows
//! what it was sent before. So a slow screen gets the latest, and nothing piles up for it.

use super::operation::SentOutput;
use super::screen::{Earlier, Row, Screen, ScreenId};
use super::{State, refresh_soon, with};
use crate::contract::{
    ChatRow, ChatSnapshot, ErrandsSnapshot, Growth, Insertion, SettingsSnapshot, SidePanel,
    SidebarSnapshot, WrittenComment,
};
use crate::i18n;
use crate::message::{Menus, Sight, Snapshot, ToScreen};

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
    sidebar: SidebarSnapshot,
    /// With all rows, as the next one.
    chat: ChatSnapshot,
    errands: ErrandsSnapshot,
    /// `None` if the screen is to get all of it.
    output: Option<SentOutput>,
    menus: Menus,
    settings: Option<SettingsSnapshot>,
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
}

/// The user of a screen that is there now reads `language`.
pub fn open_screen(at: ScreenId, language: &str) {
    with(|state| {
        let Some(screen) = state.screens.get_mut(at) else {
            return;
        };
        screen.language = i18n::supported(language).unwrap_or(i18n::SOURCE_LANGUAGE);
        screen.feed.is_open = true;
        screen.go_on();
        state.send_standing(at);
        state.send_all(at);
        state.return_text(at);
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

/// The same, with what the user was writing there. It waits for the next one.
pub fn leave_screen(at: ScreenId, messages: Vec<Insertion>, comments: Vec<WrittenComment>) {
    with(|state| {
        state.close_screen(at);
        for message in messages {
            state.give(at, ToScreen::Insert(message));
        }
        for comment in comments {
            state.give(at, ToScreen::InsertComment(comment));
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
            feed.is_unsure = false;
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
        self.is_unsure = false;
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

    pub(super) fn sent_output(&self) -> Option<&SentOutput> {
        self.sent.as_ref()?.output.as_ref()
    }

    pub(super) fn set_sent_output(&mut self, output: SentOutput) {
        if let Some(sent) = &mut self.sent {
            sent.output = Some(output);
        }
    }
}

impl Screen {
    pub(super) fn send_whole_output(&mut self) {
        if let Some(sent) = &mut self.feed.sent {
            sent.output = None;
        }
    }

    /// Leaves out the rows that the screen does not have yet and did not ask for.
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
        // Even one that comes to be before the first is to show then.
        let row = if from == 0 { 0 } else { chat.rows[from].id() };
        self.begins = Some(Row { session, row });
        chat.rows.drain(..from);
        chat.earlier = u32::try_from(from).unwrap_or(u32::MAX);
    }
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
        if let Some(screen) = self.screens.get_mut(at) {
            screen.sight = Sight::default();
            let feed = Feed {
                last: screen.feed.last,
                ..Feed::default()
            };
            let held = std::mem::replace(&mut screen.feed, feed).held;
            screen.returned.extend(
                held.into_iter().filter(|what| {
                    matches!(what, ToScreen::Insert(_) | ToScreen::InsertComment(_))
                }),
            );
        }
        self.take_back_notices(at);
    }

    fn close_screen(&mut self, at: ScreenId) {
        self.part_screen(at);
        if let Some(mut gone) = self.screens.remove(at) {
            if let Some(asking) = gone.asking.take() {
                self.give_back(at, asking);
            }
            for what in gone.returned {
                self.give(at, what);
            }
            self.hand_over(gone.questions);
        }
    }

    /// Puts text after what the user is writing, on the window if the screen is gone.
    pub(super) fn insert(&mut self, at: ScreenId, insertion: Insertion) {
        self.give(at, ToScreen::Insert(insertion));
    }

    fn give(&mut self, at: ScreenId, what: ToScreen) {
        let at = self.screens.or_window(at);
        if let Some(screen) = self.screens.get_mut(at) {
            screen.returned.push(what);
        }
        self.return_text(at);
    }

    /// Not before the screen is open.
    fn return_text(&mut self, at: ScreenId) {
        if let Some(screen) = self.screens.get_mut(at)
            && screen.feed.is_open
        {
            for what in std::mem::take(&mut screen.returned) {
                self.send_to(at, what);
            }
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
    fn may_send(&mut self, at: ScreenId) -> bool {
        self.screens.get_mut(at).is_some_and(|screen| {
            screen.feed.is_behind |= screen.feed.is_open && screen.feed.is_waiting();
            screen.feed.is_open && !screen.feed.is_behind
        })
    }

    pub(super) fn refresh_sidebars(&mut self) {
        for at in self.screens.ids() {
            if self.may_send(at) {
                self.refresh_sidebar(at);
                self.send_added(at);
            }
        }
    }

    /// Sends the screens what changed.
    pub(super) fn refresh(&mut self) {
        self.withdraw_notifications();
        self.follow_errands();
        self.keep_awake();
        for at in self.screens.ids() {
            if self.may_send(at) {
                self.refresh_screen(at);
            }
        }
    }

    fn refresh_screen(&mut self, at: ScreenId) {
        let is_new = |screen: &Screen| screen.feed.sent.is_none();
        if self.screens.get(at).is_some_and(is_new) {
            return self.send_whole(at);
        }
        self.refresh_sidebar(at);
        self.refresh_menus(at);
        self.refresh_settings(at);
        if let Some(output) = self.new_output(at) {
            self.add(at, Snapshot::Terminal(output));
        }
        self.refresh_errands(at);
        self.refresh_chat(at);
        self.refresh_changes(at);
        self.send_added(at);
        self.go_on_with_earlier(at);
    }

    /// Has the screen sent more as soon as it shows this, if it wants all rows.
    fn go_on_with_earlier(&mut self, at: ScreenId) {
        if let Some(screen) = self.screens.get_mut(at)
            && screen.asks_earlier.is_some()
        {
            screen.feed.is_behind = screen.feed.is_waiting();
        }
    }

    fn send_whole(&mut self, at: ScreenId) {
        let made = self.made_for(at, |screen| {
            let sent = Sent {
                sidebar: self.sidebar(screen),
                chat: self.chat(screen),
                errands: self.errands_shown(screen),
                output: None,
                menus: self.menus(screen),
                settings: screen.shows_settings.then(|| self.settings(screen)),
            };
            (sent, self.changes(screen), self.first_output(screen))
        });
        let Some((mut sent, changes, output)) = made else {
            return;
        };
        if let Some(screen) = self.screens.get_mut(at) {
            screen.leave_out_earlier(&mut sent.chat);
        }
        let settings = sent.settings.clone().map(Snapshot::Settings);
        let parts = [
            Snapshot::Sidebar(Box::new(sent.sidebar.clone())),
            Snapshot::Chat(Box::new(sent.chat.clone())),
            Snapshot::Changes(changes),
            Snapshot::Terminal(output),
            Snapshot::Errands(sent.errands.clone()),
        ];
        self.send_to(at, ToScreen::Menus(Box::new(sent.menus.clone())));
        if let Some(screen) = self.screens.get_mut(at) {
            screen.changes_differ = false;
            screen.feed.sent = Some(Box::new(sent));
        }
        for part in parts.into_iter().chain(settings) {
            self.add(at, part);
        }
        self.send_added(at);
        // It may have missed that too.
        if let Some(screen) = self.screens.get_mut(at) {
            let is_question = |what: &ToScreen| matches!(what, ToScreen::Ask { .. });
            screen.feed.held.retain(|what| !is_question(what));
        }
        self.ask_again(at);
        self.go_on_with_earlier(at);
    }

    /// To put something new in the place of what the screen was sent.
    fn sent(&mut self, at: ScreenId) -> Option<&mut Sent> {
        self.screens.get_mut(at)?.feed.sent.as_deref_mut()
    }

    fn refresh_sidebar(&mut self, at: ScreenId) {
        let sidebar = self.made_for(at, |screen| self.sidebar(screen));
        if let Some(sidebar) = sidebar
            && let Some(sent) = self.sent(at)
            && sidebar != sent.sidebar
        {
            sent.sidebar = sidebar.clone();
            self.add(at, Snapshot::Sidebar(Box::new(sidebar)));
        }
    }

    fn refresh_menus(&mut self, at: ScreenId) {
        let menus = self.screens.get(at).map(|screen| self.menus(screen));
        if let Some(menus) = menus
            && let Some(sent) = self.sent(at)
            && menus != sent.menus
        {
            sent.menus = menus.clone();
            self.send_to(at, ToScreen::Menus(Box::new(menus)));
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
            self.add(at, Snapshot::Settings(new));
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
            self.send_to(at, ToScreen::ClosePanel(SidePanel::Errand));
        }
        if let Some(sent) = self.sent(at)
            && errands != sent.errands
        {
            let old = std::mem::replace(&mut sent.errands, errands.clone());
            let is_same = old.shown == errands.shown;
            let rows = if is_same { &old.rows[..] } else { &[] };
            let rows = Rows::between(rows, &errands.rows);
            self.add(
                at,
                Snapshot::Errands(ErrandsSnapshot {
                    keep: rows.keep,
                    grows: rows.grows,
                    rows: rows.between,
                    keep_end: rows.keep_end,
                    ..errands
                }),
            );
        }
    }

    fn refresh_chat(&mut self, at: ScreenId) {
        let mut chat = self.made_for(at, |screen| self.chat(screen));
        if let Some((screen, chat)) = self.screens.get_mut(at).zip(chat.as_mut()) {
            screen.leave_out_earlier(chat);
        }
        if let Some(chat) = chat
            && let Some(sent) = self.sent(at)
            && chat != sent.chat
        {
            let old = std::mem::replace(&mut sent.chat, chat.clone());
            let id = |chat: &ChatSnapshot| chat.session.as_ref().map(|session| session.id.clone());
            let is_same = id(&old) == id(&chat);
            let rows = if is_same { &old.rows[..] } else { &[] };
            let rows = Rows::between(rows, &chat.rows);
            self.add(
                at,
                Snapshot::Chat(Box::new(ChatSnapshot {
                    keep: rows.keep,
                    grows: rows.grows,
                    rows: rows.between,
                    keep_end: rows.keep_end,
                    ..chat
                })),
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
            self.add(at, Snapshot::Changes(changes));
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

    use redshift_core::timeline::{Item, Timeline};

    use super::super::question::About;
    use super::super::testing::{open, shows, take, with_sessions};
    use super::super::{Activity, STATE};
    use super::*;
    use crate::contract::Interruption;
    use crate::message::{Part, Question, Shown};

    const AT: ScreenId = ScreenId::WINDOW;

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
                Snapshot::Chat(chat) => Some((chat.earlier, chat.rows.len(), chat.keep_end)),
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
            if let Snapshot::Sidebar(sidebar) = snapshot {
                titles.push(&*sidebar.projects[0].sessions[0].title);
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
            state.send_to(AT, ToScreen::OpenUrl("url".into()));
        });
        assert_eq!(on(|state| take(state, AT)), [], "they wait too");
        shown(AT, *numbers(&first).last().unwrap());
        let next = on(|state| take(state, AT));
        assert_eq!(titles(&next), ["two"]);
        let [.., ToScreen::Ask { question, .. }, ToScreen::OpenUrl(_)] = &next[..] else {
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
        assert_eq!(snapshots(&all).count(), 5, "every part: {all:?}");
        assert!(matches!(all.last(), Some(ToScreen::Ask { .. })), "{all:?}");
        lost(AT);
        assert_eq!(on(|state| take(state, AT)), [], "it would go on so");
        on(|state| rename(state, "two"));
        let all = on(|state| take(state, AT));
        assert_eq!((titles(&all), snapshots(&all).count()), (vec!["two"], 5));
        shown(AT, *numbers(&all).last().unwrap());
        on(|state| rename(state, "three"));
        lost(AT);
        let again = on(|state| take(state, AT));
        assert_eq!(titles(&again), ["three", "three"]);
        assert_eq!(snapshots(&again).count(), 2 + 5);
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
        open_screen(AT, "ja-JP");
        let all = on(|state| take(state, AT));
        assert_eq!((titles(&all), snapshots(&all).count()), (vec!["one"], 5));
        assert!(matches!(all.last(), Some(ToScreen::Ask { .. })), "{all:?}");
        assert_eq!(on(|state| state.screens.get(AT).unwrap().language), "ja");
    }

    #[test]
    fn text_that_waits_comes_when_the_app_connects_again() {
        for is_known_to_be_gone in [true, false] {
            let _app = App::new();
            on(|state| rename(state, "one"));
            on(|state| take(state, AT));
            on(|state| {
                rename(state, "two");
                let (session, text) = ("a".into(), "text".into());
                let mentions = Vec::new();
                state.insert(
                    AT,
                    Insertion {
                        session,
                        text,
                        mentions,
                    },
                );
            });
            assert_eq!(on(|state| take(state, AT)), [], "it waits");
            if is_known_to_be_gone {
                close_screen(AT);
            }
            open_screen(AT, "en");
            let all = on(|state| take(state, AT));
            let texts = all.iter().filter(|w| matches!(w, ToScreen::Insert(_)));
            assert_eq!(texts.count(), 1, "{all:?}");
        }
    }

    #[test]
    fn what_was_being_written_waits_for_the_next_window() {
        let _app = App::new();
        on(|state| take(state, AT));
        let message = |text: &str| Insertion {
            session: "a".into(),
            text: text.into(),
            mentions: Vec::new(),
        };
        let comment = WrittenComment {
            session: "a".into(),
            id: None,
            path: "f".into(),
            side: crate::contract::LineSide::New,
            first: 1,
            last: 2,
            text: "why".into(),
        };
        leave_screen(AT, vec![message("one")], vec![comment.clone()]);
        // Something that was sent before comes back only now.
        on(|state| state.insert(AT, message("two")));
        assert_eq!(on(|state| take(state, AT)), []);
        open_screen(AT, "en");
        let mut all = on(|state| take(state, AT));
        all.retain(|what| matches!(what, ToScreen::Insert(_) | ToScreen::InsertComment(_)));
        let [one, two] = ["one", "two"].map(|text| ToScreen::Insert(message(text)));
        assert_eq!(all, [one, ToScreen::InsertComment(comment), two]);
        close_screen(AT);
        open_screen(AT, "en");
        let again = on(|state| take(state, AT));
        assert!(!again.iter().any(|what| matches!(what, ToScreen::Insert(_))));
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
            let read: ToScreen<Shown> = serde_json::from_str(&json).unwrap();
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
            Part::Sidebar,
            Part::Chat,
            Part::Changes,
            Part::Terminal,
            Part::Errands,
            Part::Settings,
        ];
        assert_eq!(parts, expected);
    }

    #[test]
    fn the_menus_say_how_much_goes_on() {
        let _app = App::new();
        let working = |state: &State| state.menus(state.screens.get(AT).unwrap()).working;
        assert_eq!(on(|state| working(state)), 0);
        on(|state| {
            state.lives.get_mut("b").unwrap().working_since = Some(1);
            let activity = state.lives["b"].activity();
            assert_eq!(usize::from(activity != Activity::Idle), working(state));
        });
    }
}
