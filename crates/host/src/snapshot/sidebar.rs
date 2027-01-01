// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The lists of sessions, projects and bots.

use std::collections::HashMap;
use std::path::Path;

use redshift_core::agent::AgentId;
use redshift_core::sidebar::{Heading, Name, Section, Tab};
use redshift_core::workspace::{Project, Session, Workspace, monogram};

use super::{
    Branches, agent_name, asked_in, bot_entries, bot_of, branch_of, count, headline, meaning,
    place_of, pull_mark, seconds, status_of, with_tilde,
};
use crate::bots::FOLDER;
use crate::controller::Live;
use crate::controller::bots::{Bots, Sheet};
use crate::controller::screen::Screen;
use redshift_protocol::contract::{
    InboxList, ProjectItem, SessionItem, SessionList, SidebarGroup, SidebarPlace, SidebarSnapshot,
    SidebarTab,
};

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

    /// Without rows where they do not show, as there can be many.
    fn list(&self, screen: &Screen, section: &Section<'_>, expanded: bool) -> SessionList {
        let shown = section.sessions.iter().filter(|_| section.is_open);
        SessionList {
            expanded,
            count: count(section.sessions.len()),
            rows: shown.map(|session| self.row(screen, session)).collect(),
        }
    }

    fn project(&self, screen: &Screen, project: &Project, sections: &[Section<'_>]) -> ProjectItem {
        let list = |name: Name<'_>, expanded| {
            let section = sections.iter().find(|section| section.name == name);
            section.map_or_else(
                || SessionList {
                    expanded,
                    count: 0,
                    rows: Vec::new(),
                },
                |section| self.list(screen, section, expanded),
            )
        };
        let id = project.id.as_str();
        ProjectItem {
            id: project.id.clone(),
            name: project.name.clone(),
            monogram: monogram(&project.name),
            icon: None,
            path: with_tilde(&project.path),
            expanded: project.expanded,
            sessions: list(Name::Project(id), true),
            inactive: list(Name::Inactive(id), project.inactive_expanded),
            archived: list(Name::Archived(id), project.archive_expanded),
            checks_worktrees: false,
            can_remove: true,
            is_missing: false,
        }
    }

    /// `sections` are those that the screen lists.
    pub(crate) fn sidebar(&self, screen: &Screen, sections: &[Section<'_>]) -> SidebarSnapshot {
        let workspace = self.workspace;
        let project = workspace.current_project(screen.selected.as_deref());
        let inbox = sections.iter().filter_map(|section| match section.name {
            Name::Heading(heading) => Some(InboxList {
                group: group_of(heading),
                list: self.list(screen, section, section.is_open),
            }),
            Name::Project(_) | Name::Inactive(_) | Name::Archived(_) => None,
        });
        let projects = workspace.projects_by_use().into_iter();
        SidebarSnapshot {
            tab: tab_item(screen.tab),
            others_wait: false,
            inbox: inbox.collect(),
            bots_expanded: workspace.sidebar.is_open(Heading::Bots),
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
            projects: projects
                .map(|project| self.project(screen, project, sections))
                .collect(),
            selected: screen.selected.clone(),
        }
    }
}

/// All rows that were sent, from top to bottom.
pub(crate) fn rows(sidebar: &mut SidebarSnapshot) -> impl Iterator<Item = &mut SessionItem> {
    let inbox = sidebar.inbox.iter_mut().map(|it| &mut it.list);
    let projects = sidebar.projects.iter_mut();
    let projects = projects.flat_map(|it| [&mut it.sessions, &mut it.inactive, &mut it.archived]);
    inbox.chain(projects).flat_map(|list| &mut list.rows)
}

/// The same to look at.
#[cfg(test)]
pub(crate) fn rows_of(sidebar: &SidebarSnapshot) -> impl Iterator<Item = &SessionItem> {
    let inbox = sidebar.inbox.iter().map(|it| &it.list);
    let projects = sidebar.projects.iter();
    let projects = projects.flat_map(|it| [&it.sessions, &it.inactive, &it.archived]);
    inbox.chain(projects).flat_map(|list| &list.rows)
}

#[cfg(test)]
pub(crate) fn row<'a>(sidebar: &'a SidebarSnapshot, session: &str) -> &'a SessionItem {
    rows_of(sidebar).find(|row| row.id == session).unwrap()
}

fn asks_to_do(live: &Live, folder: Option<&Path>) -> Option<String> {
    let mut talks = live.exchanges();
    let approval = talks.find_map(|(_, talk)| talk.approvals.first())?;
    Some(headline(approval, folder))
}

fn tab_item(tab: Tab) -> SidebarTab {
    match tab {
        Tab::Inbox => SidebarTab::Inbox,
        Tab::Projects => SidebarTab::Projects,
    }
}

pub(crate) fn tab_of(item: &SidebarTab) -> Tab {
    match item {
        SidebarTab::Inbox => Tab::Inbox,
        SidebarTab::Projects => Tab::Projects,
    }
}

fn group_of(heading: Heading) -> SidebarGroup {
    match heading {
        Heading::NeedsYou => SidebarGroup::NeedsYou,
        Heading::Done => SidebarGroup::Done,
        Heading::Working => SidebarGroup::Working,
        Heading::Sessions => SidebarGroup::Sessions,
        Heading::Inactive => SidebarGroup::Inactive,
        Heading::Archived => SidebarGroup::Archived,
        Heading::Bots => SidebarGroup::Bots,
    }
}

pub(crate) fn heading_of(item: &SidebarGroup) -> Heading {
    match item {
        SidebarGroup::NeedsYou => Heading::NeedsYou,
        SidebarGroup::Done => Heading::Done,
        SidebarGroup::Working => Heading::Working,
        SidebarGroup::Sessions => Heading::Sessions,
        SidebarGroup::Inactive => Heading::Inactive,
        SidebarGroup::Archived => Heading::Archived,
        SidebarGroup::Bots => Heading::Bots,
    }
}
