// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the controller has a screen do, and what it knows of how the user has the screen before
//! them. The controller shows nothing by itself.

use std::path::PathBuf;

use super::State;
use super::menus::Menus;
use super::question::Question;
use super::screen::{Screen, ScreenId};
use crate::contract::{
    ChangesSnapshot, ChatSnapshot, ErrandsSnapshot, OutputSnapshot, SettingsSnapshot, SidePanel,
    SidebarSnapshot,
};
use crate::i18n;

/// Takes what is for a screen. Runs while no state is borrowed.
pub type CarryOut = fn(ScreenId, ToScreen);

#[derive(Debug, Clone, PartialEq)]
pub enum ToScreen {
    Show(Snapshot),
    /// To be answered under `id`, also if nothing is to be decided.
    Ask {
        id: String,
        question: Question,
    },
    /// In the browser.
    OpenUrl(String),
    /// In the Finder.
    Reveal(PathBuf),
    ToggleSidebar,
    TogglePanel(SidePanel),
    /// It may be open already.
    ShowPanel(SidePanel),
    /// Only if it is the one that is open.
    ClosePanel(SidePanel),
    ShowSettings,
    Notify(Notification),
    /// Takes back the notifications with these IDs.
    Withdraw(Vec<String>),
    /// Draws attention if another app is in front.
    CallUser,
    Menus(Box<Menus>),
}

/// What a part of the screen shows from now on, without the leading rows that it has already.
#[derive(Debug, Clone, PartialEq)]
pub enum Snapshot {
    Sidebar(Box<SidebarSnapshot>),
    Chat(Box<ChatSnapshot>),
    Changes(ChangesSnapshot),
    Output(OutputSnapshot),
    Errands(ErrandsSnapshot),
    Settings(SettingsSnapshot),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// A new one takes the place of the last with the same.
    pub id: String,
    pub title: String,
    pub project: String,
    pub text: String,
}

/// How the user has a screen before them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sight {
    /// Its app is in front.
    pub is_active: bool,
    /// So is the app, and the user can see the window.
    pub in_view: bool,
}

impl State {
    pub(super) fn send_to(&mut self, at: ScreenId, what: ToScreen) {
        self.for_screens.push_back((at, what));
    }

    pub(super) fn send_snapshot(&mut self, at: ScreenId, what: Snapshot) {
        self.send_to(at, ToScreen::Show(what));
    }

    /// `what` is made for each screen, in its language.
    pub(super) fn send_to_all(&mut self, what: impl Fn() -> ToScreen) {
        for at in self.screens.ids() {
            if let Some(what) = self.made_for(at, |_| what()) {
                self.send_to(at, what);
            }
        }
    }

    /// Makes something that a screen shows, in its language.
    pub(super) fn made_for<R>(&self, at: ScreenId, make: impl FnOnce(&Screen) -> R) -> Option<R> {
        let screen = self.screens.get(at)?;
        Some(i18n::within(screen.language, || make(screen)))
    }
}

#[cfg(test)]
mod tests {
    use redshift_core::agent::AgentId;
    use redshift_core::attention::Alert;

    use super::super::Sent;
    use super::super::testing::with_sessions;
    use super::*;
    use crate::contract::{Action, ChangesScope};
    use crate::controller::question::{About, Question};

    #[test]
    fn a_screen_is_told_what_to_show() {
        let (mut state, data) = with_sessions();
        let other = state.screens.add(None);
        let project = state.workspace.projects[0].id.clone();
        let folder = state.workspace.projects[0].path.clone();
        let scope = ChangesScope::Uncommitted;
        for (action, expected) in [
            (Action::ToggleSidebar, ToScreen::ToggleSidebar),
            (
                Action::ToggleChanges,
                ToScreen::TogglePanel(SidePanel::Changes),
            ),
            (
                Action::ToggleOutput,
                ToScreen::TogglePanel(SidePanel::Output),
            ),
            (
                Action::ShowChanges { scope },
                ToScreen::ShowPanel(SidePanel::Changes),
            ),
            (Action::CloseErrand, ToScreen::ClosePanel(SidePanel::Errand)),
            (Action::OpenSettings { agent: None }, ToScreen::ShowSettings),
            (Action::RevealProject { project }, ToScreen::Reveal(folder)),
        ] {
            state.perform(other, action);
            assert_eq!(state.for_screens.pop_front(), Some((other, expected)));
        }
        assert!(state.for_screens.is_empty());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn what_a_user_sees_goes_by_each_screen() {
        let (mut state, data) = with_sessions();
        let other = state.screens.add(Some("b".into()));
        let see = |state: &mut State, at, in_view| {
            let is_active = true;
            state.screens.get_mut(at).unwrap().sight = Sight { is_active, in_view };
        };
        assert!(!state.sees("a") && !state.screens.is_any_active());
        see(&mut state, other, true);
        see(&mut state, ScreenId::WINDOW, false);
        assert!(state.sees("b") && !state.sees("a"));
        assert!(state.screens.is_any_active());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_menus_go_by_what_the_screen_shows() {
        let (mut state, data) = with_sessions();
        let other = state.screens.add(None);
        let session = state.workspace.session_mut("a").unwrap();
        session.archived = true;
        state.refresh();
        let menus = |state: &State, at| state.screens.get(at).unwrap().sent_menus.clone();
        let selected = menus(&state, ScreenId::WINDOW).selected.unwrap();
        assert!(selected.session == "a" && selected.is_archived);
        assert_eq!(menus(&state, other).selected, None);
        let sent = state.for_screens.len();
        state.refresh();
        assert_eq!(state.for_screens.len(), sent, "only what changed is sent");
        let _ = std::fs::remove_dir_all(data);
    }

    /// Screens can be of users who read different languages.
    #[test]
    fn each_screen_has_its_own_language() {
        let (mut state, data) = with_sessions();
        let japanese = state.screens.add(Some("a".into()));
        state.screens.get_mut(japanese).unwrap().language = "ja";
        let both = [ScreenId::WINDOW, japanese];
        state.workspace.session_mut("a").unwrap().agent = AgentId::Unknown("other".into());
        let obstacles = both.map(|at| {
            let chat = state.made_for(at, |screen| state.chat(screen)).unwrap();
            chat.session.unwrap().cannot_go_on.unwrap()
        });
        assert!(obstacles[0].starts_with("This version"), "{obstacles:?}");
        assert!(obstacles[1].starts_with("このバージョン"), "{obstacles:?}");
        for at in both {
            let (session, kept) = ("b".into(), None);
            state.ask_user(at, About::DeleteSession { session, kept });
        }
        state.notify("b", Alert::Done);
        let mut words = Vec::new();
        for (at, what) in state.for_screens.drain(..) {
            match what {
                ToScreen::Ask { question, .. } => {
                    let Question::Confirm { button, .. } = question else {
                        panic!("{question:?}");
                    };
                    words.push((at, button));
                }
                ToScreen::Notify(notification) => words.push((at, notification.text)),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(
            words,
            [
                (ScreenId::WINDOW, "Delete".to_owned()),
                (japanese, "削除".to_owned()),
                (ScreenId::WINDOW, "Done".to_owned()),
                (japanese, "完了".to_owned()),
            ]
        );
        let _ = std::fs::remove_dir_all(data);
    }

    /// What was sent is kept as values, for each screen that is open.
    #[test]
    fn an_open_screen_gets_what_changes() {
        let (mut state, data) = with_sessions();
        let other = state.screens.add(Some("b".into()));
        state.refresh();
        state.for_screens.clear();
        let sent = Sent {
            sidebar: state.sidebar(state.screens.get(other).unwrap()),
            chat: state.chat(state.screens.get(other).unwrap()),
            errands: state.errands_shown(state.screens.get(other).unwrap()),
        };
        state.screens.get_mut(other).unwrap().sent = Some(sent);
        state.refresh();
        assert!(state.for_screens.is_empty(), "nothing changed");
        state.workspace.session_mut("b").unwrap().title = "new".into();
        state.refresh();
        let shown: Vec<_> = state.for_screens.drain(..).collect();
        assert!(!shown.is_empty(), "the title is shown");
        assert!(
            shown
                .iter()
                .all(|(at, what)| *at == other && matches!(what, ToScreen::Show(_))),
            "{shown:?}"
        );
        let _ = std::fs::remove_dir_all(data);
    }
}
