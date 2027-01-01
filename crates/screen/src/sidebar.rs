// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The lists of the sidebar, made from what the host sends of its sessions and projects.

use redshift_core::sidebar::{self, Entry, Fold, Heading, Name, Section, Spot};
use redshift_protocol::contract::{
    InboxList, ProjectItem, SessionItem, SessionList, SidebarSnapshot, SidebarTab,
};
use redshift_protocol::message::{Part, ProjectEntry, SessionEntry, Shown, SidebarEntries};

/// Puts the lists in the place of the entries, so that all parts of an update still show together. One
/// that cannot be read stays as it is, which the view finds out too.
pub(crate) fn arrange(snapshots: &mut [Shown]) {
    for shown in snapshots
        .iter_mut()
        .filter(|shown| shown.part == Part::Sidebar)
    {
        let entries = serde_json::from_str(shown.body.get());
        let lists = entries.and_then(|entries| serde_json::value::to_raw_value(&lists(entries)));
        if let Ok(body) = lists {
            shown.body = body;
        }
    }
}

fn lists(of: SidebarEntries) -> SidebarSnapshot {
    let selected = of.selected.as_deref();
    let waits = |entry: &SessionEntry| entry.item.needs_user && Some(&*entry.item.id) != selected;
    let others_wait = of.sessions.iter().any(waits);
    let closed: Vec<Heading> = of.closed.into_iter().map(Into::into).collect();
    let is_open = |heading| !closed.contains(&heading);
    let mut projects = of.projects;
    sidebar::sort_projects(&mut projects, |project| project.used_at);
    let owners: Vec<String> = of
        .sessions
        .iter()
        .map(|entry| entry.item.project.clone())
        .collect();
    let sessions = of.sessions.into_iter().zip(&owners);
    let entries: Vec<Entry<'_, SessionItem>> = sessions
        .map(|(session, project)| entry(session, project, selected))
        .collect();
    let (mut inbox, mut by_project) = (Vec::new(), Vec::new());
    match of.tab {
        SidebarTab::Inbox => {
            let unsent = |count: fn(&ProjectEntry) -> u32| projects.iter().map(count).sum();
            let sections = sidebar::inbox(entries, is_open).into_iter();
            inbox.extend(sections.filter_map(|section| {
                let Name::Heading(heading) = section.name else {
                    return None;
                };
                let unsent = match heading {
                    Heading::Inactive => unsent(|project| project.unsent_inactive),
                    Heading::Archived => unsent(|project| project.unsent_archived),
                    _ => 0,
                };
                let is_open = section.is_open;
                Some(InboxList {
                    group: heading.into(),
                    list: list(section, is_open, unsent),
                })
            }));
        }
        SidebarTab::Projects => {
            by_project = sidebar::by_project(entries, projects.iter().map(fold));
        }
    }
    let mut sections = by_project.into_iter();
    let projects = projects.iter().map(|project| {
        // Three for each, in the same order; none in the other tab.
        let mut next = |expanded, unsent| match sections.next() {
            Some(section) => list(section, expanded, unsent),
            None => SessionList {
                expanded,
                count: 0,
                rows: Vec::new(),
            },
        };
        let sessions = next(true, 0);
        let inactive = next(project.inactive_expanded, project.unsent_inactive);
        let archived = next(project.archive_expanded, project.unsent_archived);
        project_item(project, [sessions, inactive, archived])
    });
    SidebarSnapshot {
        tab: of.tab,
        others_wait,
        inbox,
        bots_expanded: is_open(Heading::Bots),
        bots: of.bots,
        bots_folder: of.bots_folder,
        project: of.project,
        bot_sheet: of.bot_sheet,
        bot_saved: of.bot_saved,
        bot_agents: of.bot_agents,
        place: of.place,
        schedule_trouble: of.schedule_trouble,
        schedules: of.schedules,
        schedule_sheet: of.schedule_sheet,
        schedule_history: of.schedule_history,
        projects: projects.collect(),
        selected: of.selected.clone(),
    }
}

fn entry<'a>(
    session: SessionEntry,
    project: &'a str,
    selected: Option<&str>,
) -> Entry<'a, SessionItem> {
    let item = session.item;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the host makes it from whole seconds"
    )]
    let changed_at = item.changed_at as i64;
    Entry {
        project,
        is_selected: selected == Some(&item.id),
        is_archived: item.archived,
        spot: Spot {
            heading: session.group.into(),
            rank: session.rank,
            at: session.at,
        },
        used_at: session.used_at,
        changed_at,
        session: item,
    }
}

fn fold(project: &ProjectEntry) -> Fold<'_> {
    Fold {
        project: &project.id,
        is_open: project.expanded,
        shows_inactive: project.inactive_expanded,
        shows_archived: project.archive_expanded,
    }
}

/// Without rows where they do not show.
fn list(section: Section<'_, SessionItem>, expanded: bool, unsent: u32) -> SessionList {
    let rows = section.sessions;
    SessionList {
        expanded,
        count: u32::try_from(rows.len()).map_or(u32::MAX, |sent| sent.saturating_add(unsent)),
        rows: if section.is_open { rows } else { Vec::new() },
    }
}

fn project_item(
    project: &ProjectEntry,
    [sessions, inactive, archived]: [SessionList; 3],
) -> ProjectItem {
    ProjectItem {
        id: project.id.clone(),
        name: project.name.clone(),
        monogram: project.monogram.clone(),
        icon: project.icon.clone(),
        path: project.path.clone(),
        expanded: project.expanded,
        sessions,
        inactive,
        archived,
        checks_worktrees: project.checks_worktrees,
        can_remove: project.can_remove,
        is_missing: project.is_missing,
    }
}

#[cfg(test)]
mod tests {
    use redshift_protocol::contract::{SessionPlace, SessionStatus, SidebarGroup, SidebarPlace};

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
            expanded: true,
            inactive_expanded: false,
            archive_expanded: false,
            used_at,
            unsent_inactive: unsent.0,
            unsent_archived: unsent.1,
            same: None,
            checks_worktrees: false,
            can_remove: true,
            is_missing: false,
        }
    }

    /// Two projects, "x" added first and "y" used last, with what is put away closed.
    fn entries() -> SidebarEntries {
        use SidebarGroup::{Archived, Done, Inactive, NeedsYou, Sessions, Working};
        let mut urgent = session("urgent", "x", NeedsYou, Some(1));
        let mut less = session("less", "y", NeedsYou, Some(9));
        (urgent.rank, less.rank) = (1, 2);
        SidebarEntries {
            tab: SidebarTab::Inbox,
            closed: vec![Inactive, Archived],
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
            selected: None,
        }
    }

    fn brief(list: &SessionList) -> String {
        let rows: Vec<&str> = list.rows.iter().map(|row| row.id.as_str()).collect();
        format!("{} of {}", rows.join(" "), list.count)
    }

    fn inbox(shown: &SidebarSnapshot) -> Vec<String> {
        shown.inbox.iter().map(|it| brief(&it.list)).collect()
    }

    fn by_project(shown: &SidebarSnapshot) -> Vec<(&str, [String; 3])> {
        let projects = shown.projects.iter();
        projects
            .map(|it| {
                let all = [&it.sessions, &it.inactive, &it.archived];
                (it.id.as_str(), all.map(brief))
            })
            .collect()
    }

    #[test]
    fn the_inbox_goes_by_what_the_host_says_of_each() {
        let shown = lists(entries());
        let expected = [
            "urgent less of 2",
            "done of 1",
            "works of 1",
            "new late old of 3",
            " of 1",
            " of 5",
        ];
        assert_eq!(inbox(&shown), expected, "with the number of those not sent");
        let open: Vec<bool> = shown.inbox.iter().map(|it| it.list.expanded).collect();
        assert_eq!(open, [true, true, true, true, false, false]);
        let projects: Vec<_> = shown.projects.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(projects, ["y", "x", "empty"], "also there");
        let is_empty = |it: &ProjectItem| it.sessions.rows.is_empty() && it.sessions.count == 0;
        assert!(shown.projects.iter().all(is_empty), "only once");
    }

    #[test]
    fn a_closed_list_has_no_rows_but_its_number() {
        let mut of = entries();
        of.closed.push(SidebarGroup::Sessions);
        of.closed.push(SidebarGroup::Bots);
        let shown = lists(of);
        assert_eq!(inbox(&shown)[3], " of 3");
        assert!(!shown.bots_expanded);
        let mut of = entries();
        of.tab = SidebarTab::Projects;
        of.projects[2].expanded = false;
        let shown = lists(of);
        assert_eq!(shown.inbox, []);
        let none = || [" of 3", " of 0", " of 3"].map(str::to_owned);
        let x = ["new done old urgent of 4", " of 1", " of 2"].map(str::to_owned);
        let empty = [" of 0", " of 0", " of 0"].map(str::to_owned);
        assert_eq!(
            by_project(&shown),
            [("y", none()), ("x", x), ("empty", empty)]
        );
    }

    #[test]
    fn the_selected_one_shows_also_if_it_is_put_away() {
        let mut of = entries();
        let gone = session("gone", "x", SidebarGroup::Archived, Some(4));
        of.sessions.push(gone);
        of.selected = Some("gone".into());
        let shown = lists(of.clone());
        assert_eq!(
            inbox(&shown)[3..],
            ["new late gone old of 4", " of 1", " of 5"]
        );
        of.closed.clear();
        for project in &mut of.projects {
            project.unsent_archived = 0;
        }
        let shown = lists(of);
        assert_eq!(
            inbox(&shown)[3..],
            ["new late old of 3", " of 1", "gone of 1"]
        );
    }

    #[test]
    fn others_wait_only_if_it_is_not_the_selected_one_that_calls() {
        let mut of = entries();
        of.sessions
            .retain(|it| it.item.id == "done" || !it.item.needs_user);
        assert!(lists(of.clone()).others_wait);
        of.selected = Some("done".into());
        assert!(!lists(of).others_wait);
    }

    #[test]
    fn only_the_sidebar_of_an_update_is_changed() {
        let shown = |part, json: String| Shown {
            part,
            body: serde_json::value::RawValue::from_string(json).unwrap(),
        };
        let sent = serde_json::to_string(&entries()).unwrap();
        let mut all = [
            shown(Part::Chat, "[1]".into()),
            shown(Part::Sidebar, sent),
            shown(Part::Sidebar, "[2]".into()),
        ];
        arrange(&mut all);
        assert_eq!(all[0].body.get(), "[1]");
        let made: SidebarSnapshot = serde_json::from_str(all[1].body.get()).unwrap();
        assert_eq!(made, lists(entries()));
        assert_eq!(all[2].body.get(), "[2]", "the view finds that out");
    }
}
