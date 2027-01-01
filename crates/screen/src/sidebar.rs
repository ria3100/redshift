// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The lists of the sidebar, made from what the host sends of its sessions and projects, and where the
//! user goes on to in them.

use std::cmp::Reverse;
use std::collections::HashMap;

use redshift_core::sidebar::{Fold, Heading, Layout, Tab};
use redshift_protocol::contract::{Action, InboxList, ProjectItem, SessionList, SidebarSnapshot};
use redshift_protocol::message::{
    FromScreen, Listed, Part, ProjectEntry, SessionEntry, Shown, SidebarEntries,
};

use crate::hosts::HostId;
use crate::menus::Around;

#[derive(Default)]
pub(crate) struct Sidebar {
    layout: Layout,
    /// What the host sent last, if it sent something on this connection or one before.
    entries: Option<SidebarEntries>,
    /// Nothing came on this connection yet.
    is_new: bool,
    /// The user went to this session, which the host may not know yet.
    goes_to: Option<String>,
    /// While the host has no session selected: those that the user can go on to, of which it was told
    /// the first.
    onward: Option<Vec<String>>,
    /// The last that the host was told of this.
    told: Option<FromScreen>,
}

/// What follows from what the host sent.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Came {
    /// Where the user goes on to, for the host.
    pub(crate) goes_on: Option<FromScreen>,
    /// The layout is another.
    pub(crate) opens_project: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Name<'a> {
    Heading(Heading),
    /// What is not put away there.
    Project(&'a str),
    Inactive(&'a str),
    Archived(&'a str),
}

/// A part of the list, which can be empty.
struct Section<'a> {
    name: Name<'a>,
    /// Its rows show.
    is_open: bool,
    sessions: Vec<&'a SessionEntry>,
}

fn machine(host: &HostId) -> Option<&str> {
    match host {
        HostId::Own => None,
        HostId::Machine(machine) => Some(machine),
    }
}

fn latest_first(at: Option<i64>) -> Reverse<i64> {
    Reverse(at.unwrap_or(i64::MAX))
}

fn can_go_on_to(entry: &SessionEntry) -> bool {
    !entry.item.archived && entry.item.snoozed_until.is_none()
}

impl Sidebar {
    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }

    pub(crate) fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
    }

    /// The host let the app in. It knows nothing of what it was told before.
    pub(crate) fn greeted(&mut self) {
        (self.is_new, self.goes_to, self.onward, self.told) = (true, None, None, None);
    }

    /// What the host is to be told of which lists are open, if that is something else. It goes for both
    /// tabs, so that their rows are there when the user changes to the other.
    pub(crate) fn opened(&mut self) -> Option<FromScreen> {
        let listed = |heading, shows: fn(Fold) -> bool| {
            if self.layout.is_open(heading) {
                return Listed::All;
            }
            let folds = self.layout.folds(None);
            let projects = folds.filter(|(_, fold)| fold.is_open && shows(*fold));
            Listed::Of {
                projects: projects.map(|(project, _)| project.to_owned()).collect(),
            }
        };
        let opened = FromScreen::Opened {
            inactive: listed(Heading::Inactive, |fold| fold.shows_inactive),
            archived: listed(Heading::Archived, |fold| fold.shows_archived),
        };
        let is_new = self.told.as_ref() != Some(&opened);
        is_new.then(|| self.told.insert(opened).clone())
    }

    /// Does what the user wants of the lists. Returns `false` if that is about something else.
    pub(crate) fn arrange(&mut self, on: &HostId, action: &Action) -> bool {
        let mut fold = |project: &String, change: &dyn Fn(&mut Fold)| {
            let mut fold = self.layout.fold(machine(on), project);
            change(&mut fold);
            self.layout.set_fold(machine(on), project, fold);
        };
        match action {
            Action::SetExpanded { project, on } => fold(project, &|it| it.is_open = *on),
            Action::SetInactiveExpanded { project, on } => {
                fold(project, &|it| it.shows_inactive = *on);
            }
            Action::SetArchiveExpanded { project, on } => {
                fold(project, &|it| it.shows_archived = *on);
            }
            Action::SetGroupExpanded { group, on } => self.layout.open(group.clone().into(), *on),
            Action::ArrangeSidebar { tab } => self.layout.tab = tab.clone().into(),
            _ => return false,
        }
        self.forget_projects();
        true
    }

    /// Those that were removed.
    fn forget_projects(&mut self) {
        let Some(entries) = &self.entries else {
            return;
        };
        // A host that could not read what it has knows of none.
        if !entries.projects.is_empty() {
            let is_kept = |id: &str| entries.projects.iter().any(|project| project.id == id);
            self.layout.keep(None, is_kept);
        }
    }

    pub(crate) fn came(&mut self, entries: SidebarEntries) -> Came {
        let was = self.selected().map(str::to_owned);
        let after_it = was.as_deref().filter(|_| !self.is_new);
        let after_it = after_it.map(|was| ids(self.shown_after(Some(was))));
        let is_new = std::mem::take(&mut self.is_new);
        self.entries = Some(entries);
        let selected = self.selected().map(str::to_owned);
        if selected != was {
            self.goes_to = None;
        }
        let Some(selected) = selected else {
            return Came {
                goes_on: self.go_on(after_it),
                ..Came::default()
            };
        };
        self.onward = None;
        Came {
            opens_project: !is_new && was.as_ref() != Some(&selected) && self.show_blank(&selected),
            ..Came::default()
        }
    }

    /// None is selected. The user goes on to the next of those that were shown below it, round again,
    /// which is still there, or to the first if none was selected before.
    fn go_on(&mut self, after_it: Option<Vec<String>>) -> Option<FromScreen> {
        let told = self.onward.take();
        let first = told.as_ref().map(|onward| onward.first().cloned());
        let onward = told.or(after_it);
        let mut onward = onward.unwrap_or_else(|| ids(self.shown_after(None)));
        onward.retain(|id| self.entry(id).is_some_and(can_go_on_to));
        let next = onward.first().cloned();
        self.onward = Some(onward);
        (first.as_ref() != Some(&next)).then_some(FromScreen::GoOnTo { session: next })
    }

    /// Opens the project of a session that the user has just begun, which nothing was said in yet.
    fn show_blank(&mut self, session: &str) -> bool {
        let blank = self.entry(session).filter(|entry| entry.used_at.is_none());
        let Some(project) = blank.map(|entry| entry.item.project.clone()) else {
            return false;
        };
        let fold = self.layout.fold(None, &project);
        let is_open = true;
        self.layout
            .set_fold(None, &project, Fold { is_open, ..fold });
        !fold.is_open
    }

    fn entry(&self, session: &str) -> Option<&SessionEntry> {
        let mut all = self.entries.iter().flat_map(|entries| &entries.sessions);
        all.find(|entry| entry.item.id == session)
    }

    fn selected(&self) -> Option<&str> {
        self.entries.as_ref()?.selected.as_deref()
    }

    /// Where the user is, as far as the app knows.
    fn place(&self) -> Option<&str> {
        let goes_to = self.goes_to.as_deref();
        goes_to.or_else(|| self.selected())
    }

    pub(crate) fn goes_to(&mut self, session: &str) {
        self.goes_to = Some(session.to_owned());
    }

    /// The session below that one, or above it, of those that show, round again.
    pub(crate) fn beside(&self, forward: bool) -> Option<String> {
        let shown = self.shown_after(self.place());
        let beside = if forward { shown.first() } else { shown.last() };
        beside.map(|entry| entry.item.id.clone())
    }

    /// The next session that needs the user, in the order of the inbox, whatever shows.
    pub(crate) fn next_waiting(&self) -> Option<String> {
        let entries = self.entries.as_ref()?;
        let sections = self.inbox(entries).into_iter();
        let all = sections.flat_map(|section| section.sessions);
        let waiting = all.filter(|entry| entry.item.needs_user).collect();
        let next = after(waiting, self.place()).into_iter().next();
        next.map(|entry| entry.item.id.clone())
    }

    /// How many there are of those.
    pub(crate) fn waiting(&self) -> u32 {
        let all = self.entries.iter().flat_map(|entries| &entries.sessions);
        let others = all.filter(|entry| self.selected() != Some(&entry.item.id));
        let count = others.filter(|entry| entry.item.needs_user).count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    pub(crate) fn around(&self) -> Around {
        Around {
            lists_projects: self.layout.tab == Tab::Projects,
            others_wait: self.waiting() > 0,
            has_beside: self.beside(true).is_some(),
        }
    }

    /// The other sessions that show, in their order: those below that one, then those from the top down
    /// to it.
    fn shown_after(&self, session: Option<&str>) -> Vec<&SessionEntry> {
        let Some(entries) = &self.entries else {
            return Vec::new();
        };
        let sections = self.sections(entries).into_iter();
        // One in a closed list still has its place.
        let all = sections.flat_map(|section| {
            let is_here = |entry: &&SessionEntry| Some(&*entry.item.id) == session;
            let is_open = section.is_open;
            let sessions = section.sessions.into_iter();
            sessions.filter(move |entry| is_open || is_here(entry))
        });
        after(all.collect(), session)
    }

    fn sections<'a>(&self, of: &'a SidebarEntries) -> Vec<Section<'a>> {
        match self.layout.tab {
            Tab::Inbox => self.inbox(of),
            Tab::Projects => self.by_project(of),
        }
    }

    /// From top to bottom. The selected session is never hidden with those that are put away: it is
    /// among them only while their list is open.
    fn inbox<'a>(&self, of: &'a SidebarEntries) -> Vec<Section<'a>> {
        let selected = of.selected.as_deref();
        let spots = of.sessions.iter().map(|entry| {
            let heading = Heading::from(entry.group.clone());
            let is_selected = selected == Some(&entry.item.id);
            if is_selected && heading.is_aside() && !self.layout.is_open(heading) {
                (Heading::Sessions, entry.used_at, entry)
            } else {
                (heading, entry.at, entry)
            }
        });
        let mut spots: Vec<_> = spots.collect();
        spots.sort_by_key(|(_, at, entry)| (entry.rank, latest_first(*at)));
        let sections = Heading::OF_SESSIONS.map(|heading| Section {
            name: Name::Heading(heading),
            is_open: self.layout.is_open(heading),
            sessions: (spots.iter().filter(|(of, ..)| *of == heading))
                .map(|(.., entry)| *entry)
                .collect(),
        });
        sections.into()
    }

    /// Three for each project, the one that was used last first, with the selected session as in
    /// [`Self::inbox`].
    fn by_project<'a>(&self, of: &'a SidebarEntries) -> Vec<Section<'a>> {
        let mut sections: Vec<Section<'a>> = Vec::new();
        let mut places = HashMap::new();
        for project in by_use(of) {
            let id = project.id.as_str();
            let fold = self.layout.fold(None, id);
            places.insert(id, (sections.len(), fold));
            for (name, is_open) in [
                (Name::Project(id), true),
                (Name::Inactive(id), fold.shows_inactive),
                (Name::Archived(id), fold.shows_archived),
            ] {
                sections.push(Section {
                    name,
                    is_open: fold.is_open && is_open,
                    sessions: Vec::new(),
                });
            }
        }
        for entry in &of.sessions {
            let Some((first, fold)) = places.get(entry.item.project.as_str()) else {
                continue;
            };
            let is_selected = of.selected.as_ref() == Some(&entry.item.id);
            let part = if entry.item.archived && (fold.shows_archived || !is_selected) {
                2
            } else {
                let is_inactive = Heading::from(entry.group.clone()) == Heading::Inactive;
                usize::from(is_inactive && (fold.shows_inactive || !is_selected))
            };
            sections[first + part].sessions.push(entry);
        }
        for section in &mut sections {
            if matches!(section.name, Name::Project(_)) {
                (section.sessions).sort_by_key(|entry| latest_first(entry.used_at));
            } else {
                let changed_at = |entry: &&SessionEntry| entry.item.changed_at;
                let order = |a: &_, b: &_| changed_at(b).total_cmp(&changed_at(a));
                section.sessions.sort_by(order);
            }
        }
        sections
    }

    /// What the view is to show. `None` if nothing came yet.
    pub(crate) fn shown(&self) -> Option<Shown> {
        let snapshot = self.snapshot()?;
        let body = serde_json::value::to_raw_value(&snapshot).ok()?;
        Some(Shown {
            part: Part::Sidebar,
            body,
        })
    }

    fn snapshot(&self) -> Option<SidebarSnapshot> {
        let of = self.entries.as_ref()?;
        let mut inbox = Vec::new();
        let mut by_name: HashMap<&str, Vec<Section<'_>>> = HashMap::new();
        for section in self.sections(of) {
            let sum = |unsent: fn(&ProjectEntry) -> u32| of.projects.iter().map(unsent).sum();
            match section.name {
                Name::Heading(heading) => {
                    let unsent = match heading {
                        Heading::Inactive => sum(|project| project.unsent_inactive),
                        Heading::Archived => sum(|project| project.unsent_archived),
                        _ => 0,
                    };
                    inbox.push(InboxList {
                        group: heading.into(),
                        list: list(&section, section.is_open, unsent),
                    });
                }
                Name::Project(id) | Name::Inactive(id) | Name::Archived(id) => {
                    by_name.entry(id).or_default().push(section);
                }
            }
        }
        let projects = by_use(of).into_iter().map(|project| {
            let fold = self.layout.fold(None, &project.id);
            project_item(project, fold, by_name.get(project.id.as_str()))
        });
        Some(SidebarSnapshot {
            tab: self.layout.tab.into(),
            others_wait: self.waiting() > 0,
            inbox,
            bots_expanded: self.layout.is_open(Heading::Bots),
            bots: of.bots.clone(),
            bots_folder: of.bots_folder.clone(),
            project: of.project.clone(),
            bot_sheet: of.bot_sheet.clone(),
            bot_saved: of.bot_saved.clone(),
            bot_agents: of.bot_agents.clone(),
            place: of.place.clone(),
            schedule_trouble: of.schedule_trouble,
            schedules: of.schedules.clone(),
            schedule_sheet: of.schedule_sheet.clone(),
            schedule_history: of.schedule_history.clone(),
            projects: projects.collect(),
            selected: of.selected.clone().or_else(|| {
                let onward = self.onward.as_ref()?;
                onward.first().cloned()
            }),
        })
    }
}

/// The project that the user said something in last comes first.
fn by_use(of: &SidebarEntries) -> Vec<&ProjectEntry> {
    let mut projects: Vec<_> = of.projects.iter().collect();
    projects.sort_by_key(|project| Reverse(project.used_at));
    projects
}

/// Those after `session`, and then those before it.
fn after<'a>(mut all: Vec<&'a SessionEntry>, session: Option<&str>) -> Vec<&'a SessionEntry> {
    let is_here = |entry: &&SessionEntry| Some(&*entry.item.id) == session;
    let start = all.iter().position(is_here);
    all.rotate_left(start.unwrap_or(0));
    all.retain(|entry| !is_here(entry));
    all
}

fn ids(entries: Vec<&SessionEntry>) -> Vec<String> {
    let ids = entries.into_iter().map(|entry| entry.item.id.clone());
    ids.collect()
}

/// Without rows where they do not show.
fn list(section: &Section<'_>, expanded: bool, unsent: u32) -> SessionList {
    let sent = u32::try_from(section.sessions.len()).unwrap_or(u32::MAX);
    let rows = section.sessions.iter().filter(|_| section.is_open);
    SessionList {
        expanded,
        count: sent.saturating_add(unsent),
        rows: rows.map(|entry| entry.item.clone()).collect(),
    }
}

/// `sections` are what is not put away, what is inactive and what is archived, if their tab is chosen.
fn project_item(
    project: &ProjectEntry,
    fold: Fold,
    sections: Option<&Vec<Section<'_>>>,
) -> ProjectItem {
    let list = |at: usize, expanded, unsent| {
        let section = sections.and_then(|sections| sections.get(at));
        let none = || SessionList {
            expanded,
            count: 0,
            rows: Vec::new(),
        };
        section.map_or_else(none, |section| list(section, expanded, unsent))
    };
    ProjectItem {
        id: project.id.clone(),
        name: project.name.clone(),
        monogram: project.monogram.clone(),
        icon: project.icon.clone(),
        path: project.path.clone(),
        expanded: fold.is_open,
        sessions: list(0, true, 0),
        inactive: list(1, fold.shows_inactive, project.unsent_inactive),
        archived: list(2, fold.shows_archived, project.unsent_archived),
        checks_worktrees: project.checks_worktrees,
        can_remove: project.can_remove,
        is_missing: project.is_missing,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use redshift_protocol::contract::{
        SessionItem, SessionPlace, SessionStatus, SidebarGroup, SidebarPlace, SidebarTab,
    };

    use super::*;

    fn session(id: &str, project: &str, group: SidebarGroup, at: Option<i64>) -> SessionEntry {
        let archived = group == SidebarGroup::Archived;
        let needs_user = matches!(group, SidebarGroup::NeedsYou | SidebarGroup::Done);
        let item = SessionItem {
            id: id.into(),
            project: project.into(),
            title: id.into(),
            status: SessionStatus::Idle,
            meaning: None,
            needs_user,
            can_mark_unread: false,
            can_archive: true,
            can_snooze: true,
            waiting_for: None,
            question: None,
            branch: None,
            place: SessionPlace::Folder,
            pull: None,
            changed_at: at.map_or(0.0, |at| f64::from(i32::try_from(at).unwrap())),
            snoozed_until: None,
            agent: None,
            bot: None,
            operation: None,
            workers: 0,
            archived,
            can_delete: true,
            archive_stops: false,
            can_rename: true,
            has_folder: true,
            can_reveal: true,
        };
        SessionEntry {
            item,
            group,
            rank: 0,
            at,
            used_at: at,
        }
    }

    fn project(id: &str, used_at: Option<i64>, unsent: (u32, u32)) -> ProjectEntry {
        ProjectEntry {
            id: id.into(),
            name: id.into(),
            monogram: id.into(),
            icon: None,
            path: id.into(),
            used_at,
            unsent_inactive: unsent.0,
            unsent_archived: unsent.1,
            same: None,
            checks_worktrees: false,
            can_remove: true,
            is_missing: false,
        }
    }

    /// Two projects, "x" added first and "y" used last.
    pub(crate) fn entries() -> SidebarEntries {
        use SidebarGroup::{Done, NeedsYou, Sessions, Working};
        let mut urgent = session("urgent", "x", NeedsYou, Some(1));
        let mut less = session("less", "y", NeedsYou, Some(9));
        (urgent.rank, less.rank) = (1, 2);
        SidebarEntries {
            sessions: vec![
                session("old", "x", Sessions, Some(3)),
                less,
                session("done", "x", Done, Some(4)),
                session("late", "y", Sessions, Some(5)),
                session("new", "x", Sessions, None),
                urgent,
                session("works", "y", Working, Some(2)),
            ],
            projects: vec![
                project("x", Some(4), (1, 2)),
                project("empty", None, (0, 0)),
                project("y", Some(9), (0, 3)),
            ],
            bots: Vec::new(),
            bots_folder: String::new(),
            project: None,
            bot_sheet: None,
            bot_saved: None,
            bot_agents: Vec::new(),
            place: SidebarPlace::Sessions,
            schedule_trouble: false,
            schedules: None,
            schedule_sheet: None,
            schedule_history: None,
            selected: Some("late".into()),
        }
    }

    fn sidebar(entries: SidebarEntries) -> Sidebar {
        let mut sidebar = Sidebar::default();
        sidebar.greeted();
        assert_eq!(sidebar.came(entries), Came::default());
        sidebar
    }

    fn brief(list: &SessionList) -> String {
        let rows: Vec<&str> = list.rows.iter().map(|row| row.id.as_str()).collect();
        format!("{} of {}", rows.join(" "), list.count)
    }

    fn inbox(sidebar: &Sidebar) -> Vec<String> {
        let shown = sidebar.snapshot().unwrap();
        shown.inbox.iter().map(|it| brief(&it.list)).collect()
    }

    fn by_project(sidebar: &Sidebar) -> Vec<(String, [String; 3])> {
        let projects = sidebar.snapshot().unwrap().projects.into_iter();
        projects
            .map(|it| {
                let all = [&it.sessions, &it.inactive, &it.archived].map(brief);
                (it.id, all)
            })
            .collect()
    }

    fn act(sidebar: &mut Sidebar, action: &Action) {
        assert!(sidebar.arrange(&HostId::Own, action), "{action:?}");
    }

    fn open(sidebar: &mut Sidebar, group: SidebarGroup, on: bool) {
        act(sidebar, &Action::SetGroupExpanded { group, on });
    }

    fn show(sidebar: &mut Sidebar, tab: SidebarTab) {
        act(sidebar, &Action::ArrangeSidebar { tab });
    }

    #[test]
    fn the_inbox_goes_by_what_the_host_says_of_each() {
        let sidebar = sidebar(entries());
        let expected = [
            "urgent less of 2",
            "done of 1",
            "works of 1",
            "new late old of 3",
            " of 1",
            " of 5",
        ];
        assert_eq!(inbox(&sidebar), expected, "with the number of those unsent");
        let shown = sidebar.snapshot().unwrap();
        let open: Vec<bool> = shown.inbox.iter().map(|it| it.list.expanded).collect();
        assert_eq!(open, [true, true, true, true, false, false]);
        let projects: Vec<_> = shown.projects.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(projects, ["y", "x", "empty"], "also there");
        let is_empty = |it: &ProjectItem| it.sessions.rows.is_empty() && it.sessions.count == 0;
        assert!(shown.projects.iter().all(is_empty), "only once");
    }

    #[test]
    fn a_closed_list_has_no_rows_but_its_number() {
        let mut sidebar = sidebar(entries());
        open(&mut sidebar, SidebarGroup::Sessions, false);
        open(&mut sidebar, SidebarGroup::Bots, false);
        assert_eq!(inbox(&sidebar)[3], " of 3");
        assert!(!sidebar.snapshot().unwrap().bots_expanded);
        show(&mut sidebar, SidebarTab::Projects);
        let (project, on) = ("y".to_owned(), false);
        act(&mut sidebar, &Action::SetExpanded { project, on });
        assert_eq!(inbox(&sidebar), [""; 0]);
        let of = |id: &str, lists: [&str; 3]| (id.to_owned(), lists.map(str::to_owned));
        let expected = [
            of("y", [" of 3", " of 0", " of 3"]),
            of("x", ["new done old urgent of 4", " of 1", " of 2"]),
            of("empty", [" of 0", " of 0", " of 0"]),
        ];
        assert_eq!(by_project(&sidebar), expected);
    }

    #[test]
    fn the_selected_one_is_among_those_put_away_only_while_they_show() {
        let mut of = entries();
        let gone = session("gone", "x", SidebarGroup::Archived, Some(4));
        let idle = session("idle", "x", SidebarGroup::Inactive, Some(2));
        of.sessions.extend([gone, idle]);
        for project in &mut of.projects {
            (project.unsent_inactive, project.unsent_archived) = (0, 0);
        }
        of.selected = Some("gone".into());
        let mut sidebar = sidebar(of);
        let aside = |sidebar: &Sidebar| inbox(sidebar)[3..].join(", ");
        assert_eq!(aside(&sidebar), "new late gone old of 4,  of 1,  of 0");
        open(&mut sidebar, SidebarGroup::Archived, true);
        assert_eq!(aside(&sidebar), "new late old of 3,  of 1, gone of 1");
        show(&mut sidebar, SidebarTab::Projects);
        let of_x = |sidebar: &Sidebar| by_project(sidebar)[1].1.join(", ");
        assert_eq!(
            of_x(&sidebar),
            "new done gone old urgent of 5,  of 1,  of 0"
        );
        let (project, on) = ("x".to_owned(), true);
        act(&mut sidebar, &Action::SetArchiveExpanded { project, on });
        assert_eq!(of_x(&sidebar), "new done old urgent of 4,  of 1, gone of 1");
        let project = "x".to_owned();
        act(&mut sidebar, &Action::SetInactiveExpanded { project, on });
        assert_eq!(
            of_x(&sidebar),
            "new done old urgent of 4, idle of 1, gone of 1"
        );
    }

    #[test]
    fn the_host_hears_what_is_open_in_either_tab() {
        let of = |projects: &[&str]| Listed::Of {
            projects: projects.iter().map(|id| (*id).to_owned()).collect(),
        };
        let mut sidebar = sidebar(entries());
        let opened = |inactive, archived| Some(FromScreen::Opened { inactive, archived });
        assert_eq!(sidebar.opened(), opened(of(&[]), of(&[])));
        assert_eq!(sidebar.opened(), None, "it knows");
        let (project, on) = ("x".to_owned(), true);
        act(&mut sidebar, &Action::SetInactiveExpanded { project, on });
        open(&mut sidebar, SidebarGroup::Archived, true);
        assert_eq!(sidebar.opened(), opened(of(&["x"]), Listed::All));
        show(&mut sidebar, SidebarTab::Projects);
        assert_eq!(sidebar.opened(), None);
        let (project, on) = ("x".to_owned(), false);
        act(&mut sidebar, &Action::SetExpanded { project, on });
        assert_eq!(sidebar.opened(), opened(of(&[]), Listed::All));
        sidebar.greeted();
        assert_eq!(sidebar.opened(), opened(of(&[]), Listed::All), "a new host");
    }

    #[test]
    fn projects_that_were_removed_are_forgotten_but_not_those_of_a_host_without_any() {
        let mut sidebar = sidebar(entries());
        for project in ["x", "y"].map(str::to_owned) {
            act(&mut sidebar, &Action::SetExpanded { project, on: false });
        }
        let mut of = entries();
        of.projects.clear();
        sidebar.came(of.clone());
        show(&mut sidebar, SidebarTab::Projects);
        assert!(!sidebar.layout().fold(None, "x").is_open);
        of.projects = vec![project("y", None, (0, 0))];
        sidebar.came(of);
        show(&mut sidebar, SidebarTab::Inbox);
        assert!(sidebar.layout().fold(None, "x").is_open);
        assert!(!sidebar.layout().fold(None, "y").is_open);
    }

    #[test]
    fn the_user_goes_up_and_down_what_shows() {
        let mut sidebar = sidebar(entries());
        let around = |sidebar: &Sidebar| [true, false].map(|on| sidebar.beside(on).unwrap());
        assert_eq!(around(&sidebar), ["old", "new"]);
        sidebar.goes_to("old");
        assert_eq!(
            around(&sidebar),
            ["urgent", "late"],
            "before the host says so"
        );
        sidebar.came(entries());
        assert_eq!(around(&sidebar), ["urgent", "late"]);
        let mut of = entries();
        of.selected = Some("old".into());
        sidebar.came(of);
        open(&mut sidebar, SidebarGroup::Sessions, false);
        assert_eq!(around(&sidebar), ["urgent", "works"], "from a closed list");
        show(&mut sidebar, SidebarTab::Projects);
        assert_eq!(around(&sidebar), ["urgent", "done"]);
        for project in ["x", "y"].map(str::to_owned) {
            act(&mut sidebar, &Action::SetExpanded { project, on: false });
        }
        assert_eq!(sidebar.beside(true), None);
        assert!(!sidebar.around().has_beside);
    }

    #[test]
    fn the_next_that_waits_goes_by_the_inbox_whatever_shows() {
        let mut sidebar = sidebar(entries());
        open(&mut sidebar, SidebarGroup::NeedsYou, false);
        show(&mut sidebar, SidebarTab::Projects);
        let mut seen = Vec::new();
        for _ in 0..4 {
            let next = sidebar.next_waiting().unwrap();
            sidebar.goes_to(&next);
            seen.push(next);
        }
        assert_eq!(seen, ["urgent", "less", "done", "urgent"]);
        assert_eq!(sidebar.waiting(), 3);
        let mut of = entries();
        let calls = |it: &SessionEntry| it.item.id == "done" || !it.item.needs_user;
        of.sessions.retain(calls);
        of.selected = Some("done".into());
        sidebar.came(of);
        assert_eq!((sidebar.waiting(), sidebar.next_waiting()), (0, None));
        assert!(!sidebar.around().others_wait);
    }

    /// As if the host had put `gone` away.
    fn without(gone: &[&str]) -> SidebarEntries {
        let mut of = entries();
        of.sessions.retain(|it| !gone.contains(&&*it.item.id));
        of.selected = None;
        of
    }

    fn goes_on(sidebar: &mut Sidebar, of: SidebarEntries) -> Option<FromScreen> {
        sidebar.came(of).goes_on
    }

    fn to(session: &str) -> FromScreen {
        let session = Some(session.to_owned());
        FromScreen::GoOnTo { session }
    }

    #[test]
    fn the_user_goes_on_to_the_next_that_is_still_there() {
        let mut sidebar = sidebar(entries());
        assert_eq!(goes_on(&mut sidebar, without(&["late"])), Some(to("old")));
        let shown = sidebar.snapshot().unwrap();
        assert_eq!(shown.selected.as_deref(), Some("old"), "at once");
        assert_eq!(
            goes_on(&mut sidebar, without(&["late"])),
            None,
            "it was told"
        );
        let gone = ["late", "old", "urgent"];
        assert_eq!(goes_on(&mut sidebar, without(&gone)), Some(to("less")));
        sidebar.came(entries());

        let mut of = without(&["late"]);
        for (at, it) in of.sessions.iter_mut().enumerate() {
            (it.item.archived, it.item.snoozed_until) = (at % 2 == 0, Some(9.0));
        }
        let to_none = Some(FromScreen::GoOnTo { session: None });
        assert_eq!(goes_on(&mut sidebar, of.clone()), to_none, "none of these");
        assert_eq!(goes_on(&mut sidebar, of), None);
        assert_eq!(
            goes_on(&mut sidebar, without(&[])),
            None,
            "they stay without"
        );
    }

    #[test]
    fn a_window_that_opens_without_a_session_begins_with_the_first() {
        let mut sidebar = Sidebar::default();
        sidebar.greeted();
        assert_eq!(goes_on(&mut sidebar, without(&[])), Some(to("urgent")));
        sidebar.came(entries());
        sidebar.greeted();
        assert_eq!(
            goes_on(&mut sidebar, without(&[])),
            Some(to("urgent")),
            "the host began anew"
        );
    }

    #[test]
    fn a_new_session_opens_its_project() {
        let mut sidebar = sidebar(entries());
        let (project, on) = ("x".to_owned(), false);
        act(&mut sidebar, &Action::SetExpanded { project, on });
        let mut of = entries();
        of.selected = Some("old".into());
        assert!(
            !sidebar.came(of.clone()).opens_project,
            "something was said there"
        );
        of.selected = Some("new".into());
        assert!(sidebar.came(of.clone()).opens_project);
        assert!(sidebar.layout().fold(None, "x").is_open);
        let (project, on) = ("x".to_owned(), false);
        act(&mut sidebar, &Action::SetExpanded { project, on });
        assert!(!sidebar.came(of).opens_project, "the user closed it since");
    }
}
