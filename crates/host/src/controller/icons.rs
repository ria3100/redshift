// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The icons of projects, as they were found the last time.

use std::path::PathBuf;

use redshift_os::on_main;
use redshift_protocol::contract::{IconImage, IconsSnapshot};

use super::{State, now, refresh_soon, with};
use crate::icon::{self, Icons, telling};
use crate::work;

/// Seconds until they are looked for again when the user comes back to the app.
const STALE: i64 = 10 * 60;

#[derive(Default)]
pub(super) struct Pictures {
    /// Those that are shown, by the project.
    shown: Icons,
    /// Counts how often they changed.
    number: u64,
    looked_at: i64,
    is_looking: bool,
    /// Projects changed since the look began.
    is_due: bool,
}

impl Pictures {
    pub(super) fn of(&self, project: &str) -> Option<String> {
        Some(self.shown.get(project)?.id.clone())
    }

    pub(super) fn number(&self) -> u64 {
        self.number
    }

    pub(super) fn snapshot(&self) -> IconsSnapshot {
        let icons = self.shown.values().map(|icon| IconImage {
            id: icon.id.clone(),
            png: icon.png.clone(),
        });
        let mut icons: Vec<_> = icons.collect();
        icons.sort_by(|a, b| a.id.cmp(&b.id));
        IconsSnapshot { icons }
    }

    fn show(&mut self, icons: Icons) {
        if self.shown != icons {
            self.shown = icons;
            self.number += 1;
        }
    }
}

impl State {
    /// Unless that was done a short while ago.
    pub(super) fn look_for_icons_again(&mut self) {
        // The clock may have been set back.
        if !(0..STALE).contains(&(now() - self.icons.looked_at)) {
            self.look_for_icons();
        }
    }

    /// Looks for the icons of all projects, and forgets what is kept for others. One look at a time:
    /// each writes what is kept.
    pub(super) fn look_for_icons(&mut self) {
        if self.icons.is_looking {
            self.icons.is_due = true;
            return;
        }
        self.icons.is_looking = true;
        self.icons.looked_at = now();
        let projects = self.workspace.projects.iter();
        let projects: Vec<(String, PathBuf)> = projects
            .map(|project| (project.id.clone(), project.path.clone()))
            .collect();
        let store = self.store.clone();
        work::spawn(move || {
            let tell = |icons| {
                on_main(move || {
                    with(|state| state.found_icons(icons));
                    refresh_soon();
                });
            };
            icon::look(&projects, &store, now(), &icon::fetch, &tell);
            on_main(|| {
                with(State::end_look_for_icons);
            });
        });
    }

    fn found_icons(&mut self, mut icons: Icons) {
        // Some may have been removed since.
        icons.retain(|project, _| self.workspace.project(project).is_some());
        self.icons.show(telling(icons));
    }

    fn end_look_for_icons(&mut self) {
        self.icons.is_looking = false;
        if std::mem::take(&mut self.icons.is_due) {
            self.look_for_icons();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use redshift_protocol::message::{Snapshot, ToScreen};

    use super::super::screen::ScreenId;
    use super::super::testing::{shows, take, with_sessions};
    use super::*;
    use crate::icon::Icon;

    const AT: ScreenId = ScreenId::WINDOW;

    fn icon(id: &str) -> Icon {
        Icon {
            id: id.into(),
            png: "p".into(),
        }
    }

    /// The names of the parts that the screen is sent, and the icon in the list.
    fn sent(state: &mut State) -> (Vec<&'static str>, Option<String>) {
        state.refresh();
        let (mut parts, mut icon) = (Vec::new(), None);
        for what in take(state, AT) {
            let ToScreen::Show { snapshots, .. } = what else {
                continue;
            };
            for snapshot in snapshots {
                match snapshot {
                    Snapshot::Icons { .. } => parts.push("icons"),
                    Snapshot::Sidebar { body } => {
                        parts.push("sidebar");
                        icon.clone_from(&body.projects[0].icon);
                    }
                    _ => {}
                }
            }
        }
        shows(state, AT);
        (parts, icon)
    }

    #[test]
    fn icons_are_sent_only_when_they_change() {
        let (mut state, data) = with_sessions();
        let project = state.workspace.projects[0].id.clone();
        let found = HashMap::from([(project.clone(), icon("i")), ("gone".into(), icon("i"))]);
        state.found_icons(found.clone());
        let expected = (vec!["icons", "sidebar"], Some("i".into()));
        assert_eq!(
            sent(&mut state),
            expected,
            "one that is gone does not count"
        );
        let session = state.workspace.sessions[0].id.clone();
        let screen = state.screens.get_mut(AT).unwrap();
        let before = screen.selected.replace(session);
        let chat = state.chat(state.screens.get(AT).unwrap());
        assert_eq!(chat.session.unwrap().icon.as_deref(), Some("i"));
        state.screens.get_mut(AT).unwrap().selected = before;
        state.found_icons(found);
        assert_eq!(sent(&mut state).0, [""; 0]);
        state.workspace.projects[0].expanded ^= true;
        assert_eq!(sent(&mut state), (vec!["sidebar"], Some("i".into())));
        state.found_icons(HashMap::new());
        assert_eq!(sent(&mut state), (vec!["icons", "sidebar"], None));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn one_look_follows_the_other() {
        let (mut state, data) = with_sessions();
        state.icons.is_looking = true;
        state.look_for_icons();
        state.look_for_icons();
        assert!(state.icons.is_due);
        state.end_look_for_icons();
        assert!(state.icons.is_looking && !state.icons.is_due);
        state.end_look_for_icons();
        assert!(!state.icons.is_looking);
        state.look_for_icons_again();
        assert!(!state.icons.is_looking, "it was just done");
        std::fs::remove_dir_all(data).unwrap();
    }
}
