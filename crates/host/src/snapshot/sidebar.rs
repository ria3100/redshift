// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The lists of sessions, projects and bots.

use std::collections::HashMap;
use std::path::Path;

use redshift_core::agent::AgentId;
use redshift_core::sidebar::{Entry, Heading, Tab};
use redshift_core::workspace::{Session, Workspace, monogram};

use super::{
    Branches, agent_name, asked_in, bot_entries, bot_of, branch_of, count, headline, meaning,
    place_of, pull_mark, seconds, status_of, with_tilde,
};
use crate::bots::FOLDER;
use crate::controller::Live;
use crate::controller::bots::{Bots, Sheet};
use crate::controller::screen::Screen;
use redshift_protocol::contract::{SessionItem, SidebarPlace};
use redshift_protocol::message::{ProjectEntry, SessionEntry, SidebarEntries};

/// What the rows are made from.
pub(crate) struct Source<'a> {
    pub(crate) workspace: &'a Workspace,
    pub(crate) lives: &'a HashMap<String, Live>,
    pub(crate) branches: &'a Branches,
    pub(crate) bots: &'a Bots,
}

impl Source<'_> {
    fn row(&self, screen: &Screen, session: &Session) -> SessionItem {
        let workspace = self.workspace;
        let live = self.lives.get(&session.id);
        let activity = live.map_or_default(Live::activity);
        let has_folder = workspace.folder_to_show(session).is_some();
        let status = status_of(session, live, activity);
        let branch = branch_of(workspace, session, self.branches);
        SessionItem {
            id: session.id.clone(),
            project: session.project.clone(),
            title: session.name().to_owned(),
            meaning: meaning(&status),
            status,
            needs_user: session.call(activity).is_some(),
            can_mark_unread: session.can_be_marked_unread(activity),
            can_archive: session.can_be_archived(activity),
            can_snooze: session.can_be_snoozed(activity),
            waiting_for: live.and_then(|live| asks_to_do(live, workspace.folder_of(session))),
            question: live.and_then(asked_in),
            pull: branch
                .as_deref()
                .and_then(|branch| pull_mark(session, branch)),
            branch,
            place: place_of(session),
            changed_at: seconds(session.changed_at()),
            snoozed_until: session.snoozed_until.map(seconds),
            agent: (session.agent != AgentId::ClaudeCode).then(|| agent_name(&session.agent)),
            bot: bot_of(workspace, self.bots, session),
            operation: None,
            workers: count(live.map_or(0, Live::workers)),
            archived: session.archived,
            can_delete: true,
            archive_stops: false,
            can_rename: session.can_be_renamed(),
            has_folder,
            can_reveal: has_folder && !screen.id.is_far(),
        }
    }

    /// Whether the screen does not show the session while that is put away: there can be many.
    fn is_hidden(&self, screen: &Screen, entry: &Entry<'_, &Session>) -> bool {
        let heading = entry.spot.heading;
        if entry.is_selected || !heading.is_aside() {
            return false;
        }
        let is_open = match screen.tab {
            Tab::Inbox => self.workspace.sidebar.is_open(heading),
            Tab::Projects => self.workspace.project(entry.project).is_some_and(|it| {
                let is_open = if heading == Heading::Archived {
                    it.archive_expanded
                } else {
                    it.inactive_expanded
                };
                it.expanded && is_open
            }),
        };
        !is_open
    }

    /// `entries` are all sessions, as the screen lists them.
    pub(crate) fn sidebar(
        &self,
        screen: &Screen,
        entries: &[Entry<'_, &Session>],
    ) -> SidebarEntries {
        let workspace = self.workspace;
        let project = workspace.current_project(screen.selected.as_deref());
        let (hidden, sent): (Vec<_>, Vec<_>) = entries
            .iter()
            .partition(|entry| self.is_hidden(screen, entry));
        let projects = workspace.uses().into_iter().map(|(project, used_at)| {
            let unsent = |heading| {
                let own = hidden.iter().filter(|entry| entry.project == project.id);
                count(own.filter(|entry| entry.spot.heading == heading).count())
            };
            ProjectEntry {
                id: project.id.clone(),
                name: project.name.clone(),
                monogram: monogram(&project.name),
                icon: None,
                path: with_tilde(&project.path),
                expanded: project.expanded,
                inactive_expanded: project.inactive_expanded,
                archive_expanded: project.archive_expanded,
                used_at,
                unsent_inactive: unsent(Heading::Inactive),
                unsent_archived: unsent(Heading::Archived),
                same: workspace.common_mark(&project.id).map(str::to_owned),
                checks_worktrees: false,
                can_remove: true,
                is_missing: false,
            }
        });
        let sessions = sent.into_iter().map(|entry| SessionEntry {
            item: self.row(screen, entry.session),
            group: entry.spot.heading.into(),
            rank: entry.spot.rank,
            at: entry.spot.at,
            used_at: entry.used_at,
        });
        SidebarEntries {
            tab: screen.tab.into(),
            closed: workspace.sidebar.closed().map(Into::into).collect(),
            sessions: sessions.collect(),
            projects: projects.collect(),
            bots: bot_entries(workspace, project, self.bots),
            bots_folder: FOLDER.to_owned(),
            project: project.map(|project| project.id.clone()),
            bot_sheet: screen.bot_sheet.as_ref().map(Sheet::item),
            bot_saved: screen.bot_saved.clone(),
            bot_agents: Vec::new(),
            place: SidebarPlace::Sessions,
            schedule_trouble: false,
            schedules: None,
            schedule_sheet: None,
            schedule_history: None,
            selected: screen.selected.clone(),
        }
    }
}

#[cfg(test)]
pub(crate) fn row<'a>(sidebar: &'a SidebarEntries, session: &str) -> &'a SessionItem {
    let mut rows = sidebar.sessions.iter().map(|entry| &entry.item);
    rows.find(|row| row.id == session).unwrap()
}

fn asks_to_do(live: &Live, folder: Option<&Path>) -> Option<String> {
    let mut talks = live.exchanges();
    let approval = talks.find_map(|(_, talk)| talk.approvals.first())?;
    Some(headline(approval, folder))
}
