// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the controller has a screen do. The controller shows nothing by itself.

use super::State;
use super::screen::{Screen, ScreenId};
use redshift_i18n as i18n;
use redshift_protocol::message::ToScreen;

/// Takes what is for a screen. Runs while no state is borrowed.
pub type CarryOut = fn(ScreenId, ToScreen);

impl State {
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
    use redshift_core::timeline::Item;
    use redshift_core::workspace::Place;

    use super::super::testing::{open, take, with_sessions};
    use super::*;
    use crate::controller::question::About;
    use crate::snapshot::sidebar::row;
    use redshift_protocol::contract::{Action, ChangesScope, SessionPlace, SidePanel};
    use redshift_protocol::message::{Question, Sight};

    #[test]
    fn a_screen_is_told_what_to_show() {
        let (mut state, data) = with_sessions();
        let other = state.screens.add(None);
        let project = state.workspace.projects[0].id.clone();
        let folder = &state.workspace.projects[0].path;
        let folder = folder.to_string_lossy().into_owned();
        let scope = ChangesScope::Uncommitted;
        for (action, expected) in [
            (Action::ToggleSidebar, ToScreen::ToggleSidebar),
            (
                Action::ToggleChanges,
                ToScreen::TogglePanel {
                    panel: SidePanel::Changes,
                },
            ),
            (
                Action::TogglePull,
                ToScreen::TogglePanel {
                    panel: SidePanel::Pull,
                },
            ),
            (Action::ToggleTerminal, ToScreen::ToggleTerminal),
            (
                Action::ShowChanges { scope },
                ToScreen::ShowPanel {
                    panel: SidePanel::Changes,
                },
            ),
            (
                Action::CloseErrand,
                ToScreen::ClosePanel {
                    panel: SidePanel::Errand,
                },
            ),
            (Action::OpenSettings { agent: None }, ToScreen::ShowSettings),
            (
                Action::RevealProject { project },
                ToScreen::Reveal { path: folder },
            ),
        ] {
            state.perform(other, action);
            assert_eq!(state.for_screens.pop_front(), Some((other, expected)));
        }
        assert!(state.for_screens.is_empty());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_folder_goes_to_the_screen_that_asks() {
        let (mut state, data) = with_sessions();
        let other = state.screens.add(None);
        open(&mut state, other);
        let copy = || Action::CopyFolder {
            session: "a".into(),
        };
        let reveal = || Action::RevealSession {
            session: "a".into(),
        };
        let has_folder = |state: &State| {
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            let sidebar = state.sidebar(screen);
            let item = row(&sidebar, "a");
            let menus = state.menus(screen).selected.unwrap();
            assert_eq!(
                (menus.has_folder, menus.can_reveal),
                (item.has_folder, item.can_reveal)
            );
            let far = state.screens.get(other).unwrap();
            let sidebar = state.sidebar(far);
            let there = row(&sidebar, "a");
            assert!(!there.can_reveal && there.has_folder == item.has_folder);
            assert_eq!(item.can_reveal, item.has_folder);
            item.has_folder
        };
        let folder = state.workspace.projects[0].path.clone();
        let path = folder.to_string_lossy().into_owned();
        assert!(has_folder(&state));
        state.perform(other, copy());
        state.perform(ScreenId::WINDOW, reveal());
        assert_eq!(
            state.for_screens.drain(..).collect::<Vec<_>>(),
            [
                (other, ToScreen::Copy { text: path.clone() }),
                (ScreenId::WINDOW, ToScreen::Reveal { path: path.clone() }),
            ]
        );

        std::fs::remove_dir(&folder).unwrap();
        state.perform(other, copy());
        assert!(matches!(
            state.for_screens.pop_front(),
            Some((at, ToScreen::Ask { question: Question::Notice { message, .. }, .. }))
                if at == other && message.contains(&path)
        ));

        let place = |state: &State| {
            let screen = state.screens.get(ScreenId::WINDOW).unwrap();
            row(&state.sidebar(screen), "a").place.clone()
        };
        assert_eq!(place(&state), SessionPlace::Folder);
        // The project's folder is not the one that it will work in.
        state.workspace.session_mut("a").unwrap().place = Place::NewWorktree;
        assert!(!has_folder(&state));
        assert_eq!(place(&state), SessionPlace::NewWorktree);
        state.perform(other, copy());
        assert!(state.for_screens.is_empty());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn an_answer_goes_to_the_screen_that_asks() {
        let (mut state, data) = with_sessions();
        let other = state.screens.add(None);
        let timeline = &mut state.lives.get_mut("a").unwrap().exchange.timeline;
        timeline.push(Item::user("Look"));
        timeline.push(Item::Assistant {
            text: "**Done**".into(),
        });
        let end = u32::try_from(timeline.end_turn(1, None)).unwrap();
        for row in [end, end - 1, end + 1] {
            let action = Action::CopyAnswer {
                session: "a".into(),
                errand: None,
                row,
            };
            state.perform(other, action);
        }
        assert_eq!(
            state.for_screens.drain(..).collect::<Vec<_>>(),
            [(
                other,
                ToScreen::Copy {
                    text: "**Done**".into()
                }
            )]
        );
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn what_a_user_sees_goes_by_each_screen() {
        let (mut state, data) = with_sessions();
        let other = state.screens.add(Some("b".into()));
        let see = |state: &mut State, at, in_view| {
            let is_active = true;
            let screen = state.screens.get_mut(at).unwrap();
            (screen.sight, screen.is_front) = (Sight { is_active, in_view }, true);
        };
        assert!(!state.sees("a") && !state.screens.is_any_active());
        see(&mut state, other, true);
        see(&mut state, ScreenId::WINDOW, false);
        assert!(state.sees("b") && !state.sees("a"));
        state.screens.get_mut(other).unwrap().is_front = false;
        assert!(!state.sees("b"), "the window shows another host");
        assert!(state.screens.is_any_active());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_menus_go_by_what_the_screen_shows() {
        let (mut state, data) = with_sessions();
        let other = state.screens.add(None);
        open(&mut state, other);
        let session = state.workspace.session_mut("a").unwrap();
        session.archived = true;
        state.refresh();
        let mut menus = |at| {
            take(&mut state, at)
                .into_iter()
                .find_map(|what| match what {
                    ToScreen::Menus { menus } => Some(menus),
                    _ => None,
                })
        };
        let selected = menus(ScreenId::WINDOW).unwrap().selected.unwrap();
        assert!(selected.session == "a" && selected.is_archived);
        assert_eq!(menus(other), None, "only what changed is sent");
        let _ = std::fs::remove_dir_all(data);
    }

    /// Screens can be of users who read different languages.
    #[test]
    fn each_screen_has_its_own_language() {
        let (mut state, data) = with_sessions();
        let japanese = state.screens.add(Some("a".into()));
        open(&mut state, japanese);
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
                ToScreen::Notify { notification } => words.push((at, notification.text)),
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
        open(&mut state, other);
        state.refresh();
        assert!(state.for_screens.is_empty(), "nothing changed");
        state.workspace.session_mut("b").unwrap().title = "new".into();
        state.refresh();
        let shown = take(&mut state, other);
        assert!(!shown.is_empty(), "the title is shown");
        let is_snapshot = |what: &ToScreen| matches!(what, ToScreen::Show { .. });
        assert!(shown.iter().all(is_snapshot), "{shown:?}");
        let _ = std::fs::remove_dir_all(data);
    }
}
