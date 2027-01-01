// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which lists are open was saved with the projects. REMOVE BEFORE THE RELEASE, with its calls in
//! `Store::load_layout` and `Store::carry_over_layout`.

use serde::Deserialize;

use crate::sidebar::{Fold, Layout};

/// The part of a saved workspace that has it.
#[derive(Deserialize)]
pub struct Before {
    sidebar: Option<Layout>,
    #[serde(default)]
    projects: Vec<Project>,
}

#[derive(Deserialize)]
struct Project {
    id: String,
    expanded: Option<bool>,
    #[serde(default)]
    inactive_expanded: bool,
    #[serde(default)]
    archive_expanded: bool,
}

impl Before {
    /// `None` if it is saved without.
    pub fn layout(self) -> Option<Layout> {
        let has_any =
            self.sidebar.is_some() || self.projects.iter().any(|it| it.expanded.is_some());
        let mut layout = self.sidebar.unwrap_or_default();
        for project in self.projects {
            let Some(is_open) = project.expanded else {
                continue;
            };
            let fold = Fold {
                is_open,
                shows_inactive: project.inactive_expanded,
                shows_archived: project.archive_expanded,
            };
            layout.set_fold(None, &project.id, fold);
        }
        has_any.then_some(layout)
    }
}
