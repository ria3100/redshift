// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the controller has a screen do, and what it knows of how the user has the screen before
//! them. The controller shows nothing by itself.

use std::path::PathBuf;

use super::State;
use super::menus::Menus;
use super::question::Question;
use super::screen::ScreenId;
use crate::swift_ui::contract::SidePanel;

/// Takes what is for a screen. Runs while no state is borrowed.
pub(crate) type CarryOut = fn(ScreenId, ToScreen);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ToScreen {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notification {
    /// A new one takes the place of the last with the same.
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) project: String,
    pub(crate) text: String,
}

/// How the user has a screen before them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Sight {
    /// Its app is in front.
    pub(crate) is_active: bool,
    /// So is the app, and the user can see the window.
    pub(crate) in_view: bool,
}

impl State {
    pub(super) fn send_to(&mut self, at: ScreenId, what: ToScreen) {
        self.for_screens.push_back((at, what));
    }

    pub(super) fn send_to_all(&mut self, what: &ToScreen) {
        for at in self.screens.ids() {
            self.send_to(at, what.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::with_sessions;
    use super::*;
    use crate::swift_ui::Action;
    use crate::swift_ui::contract::ChangesScope;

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
}
