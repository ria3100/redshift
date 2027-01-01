// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Under which heading the sidebar lists each session, and in which order. Where the user goes on to
//! from a session follows from the same.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::workspace::{Activity, Project, Session, Status, Workspace};

/// How the sessions are arranged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tab {
    /// By what they need, those of all projects together.
    #[default]
    Inbox,
    Projects,
}

/// Those of the inbox from top to bottom, and the bots, which are below either tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Heading {
    NeedsYou,
    Done,
    Working,
    Sessions,
    Inactive,
    Archived,
    Bots,
}

impl Heading {
    const OF_SESSIONS: [Self; 6] = [
        Self::NeedsYou,
        Self::Done,
        Self::Working,
        Self::Sessions,
        Self::Inactive,
        Self::Archived,
    ];

    /// Its sessions are put away, so its list is closed at first.
    pub fn is_aside(self) -> bool {
        matches!(self, Self::Inactive | Self::Archived)
    }
}

/// What the user chose last. Projects keep by themselves which of their lists are open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// On any screen. A new screen begins with it.
    pub tab: Tab,
    closed: BTreeSet<Heading>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            tab: Tab::default(),
            closed: [Heading::Inactive, Heading::Archived].into(),
        }
    }
}

impl Layout {
    pub fn closed(&self) -> impl Iterator<Item = Heading> {
        self.closed.iter().copied()
    }

    pub fn is_open(&self, heading: Heading) -> bool {
        !self.closed.contains(&heading)
    }

    pub fn open(&mut self, heading: Heading, on: bool) {
        if on {
            self.closed.remove(&heading);
        } else {
            self.closed.insert(heading);
        }
    }
}

/// Where a session is listed in the inbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub heading: Heading,
    /// The more urgent, the smaller. The same for all that do not call.
    pub rank: u32,
    /// Of the same rank the latest is the first, and before it those without a time.
    pub at: Option<i64>,
}

fn latest_first(at: Option<i64>) -> Reverse<i64> {
    Reverse(at.unwrap_or(i64::MAX))
}

impl Spot {
    /// Where the inbox lists the session by itself. `is_at_rest` tells whether nothing goes on or is
    /// prepared there besides its agent.
    fn of(
        session: &Session,
        now: i64,
        activity: Activity,
        is_at_rest: impl FnOnce() -> bool,
    ) -> Self {
        let call = session.call(activity);
        let (heading, at) = if let Some(call) = call {
            let heading = if call.is_news() {
                Heading::Done
            } else {
                Heading::NeedsYou
            };
            (heading, Some(session.updated_at))
        } else if session.archived {
            (Heading::Archived, Some(session.changed_at()))
        } else if session.status(activity) == Status::Working {
            (Heading::Working, session.used_at())
        } else if session.is_inactive(activity, now) && is_at_rest() {
            (Heading::Inactive, Some(session.changed_at()))
        } else {
            (Heading::Sessions, session.used_at())
        };
        let rank = call.map_or(0, |call| call as u32);
        Self { heading, rank, at }
    }
}

/// Where the selected session was when the user came to it. It stays under that heading until they
/// leave it, whatever becomes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    session: String,
    archived: bool,
    spot: Spot,
}

impl Held {
    /// `activity` and `is_at_rest` are as for [`Spot::of`].
    pub fn new(
        session: &Session,
        now: i64,
        activity: Activity,
        is_at_rest: impl FnOnce() -> bool,
    ) -> Self {
        Self {
            session: session.id.clone(),
            archived: session.archived,
            spot: Spot::of(session, now, activity, is_at_rest),
        }
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    /// Not once it was put into the archive or taken out.
    pub fn holds(&self, session: &Session) -> bool {
        self.session == session.id && self.archived == session.archived
    }

    /// What the user does there still moves it among those that are ordered by that.
    fn spot(&self, session: &Session) -> Spot {
        let at = match self.spot.heading {
            Heading::Working | Heading::Sessions => session.used_at(),
            _ => self.spot.at,
        };
        Spot { at, ..self.spot }
    }
}

/// What a screen shows the sidebar for.
#[derive(Debug, Clone, Copy)]
pub struct View<'a> {
    pub tab: Tab,
    pub selected: Option<&'a str>,
    pub held: Option<&'a Held>,
    /// Seconds since 1970.
    pub now: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Name<'a> {
    Heading(Heading),
    /// What is not put away there.
    Project(&'a str),
    Inactive(&'a str),
    Archived(&'a str),
}

/// A session as `T`, with what the lists go by.
#[derive(Debug)]
pub struct Entry<'a, T> {
    pub session: T,
    pub project: &'a str,
    pub is_selected: bool,
    pub is_archived: bool,
    pub spot: Spot,
    /// When the user said something there last. `None` if nobody did.
    pub used_at: Option<i64>,
    /// When it was put away, or else when something happened there last.
    pub changed_at: i64,
}

/// A project, and which of its lists are open.
#[derive(Debug, Clone, Copy)]
pub struct Fold<'a> {
    pub project: &'a str,
    pub is_open: bool,
    /// Only while the project is open.
    pub shows_inactive: bool,
    pub shows_archived: bool,
}

/// A part of the list, which can be empty.
#[derive(Debug)]
pub struct Section<'a, T> {
    pub name: Name<'a>,
    /// Its rows show.
    pub is_open: bool,
    pub sessions: Vec<T>,
}

/// The lists of the inbox from top to bottom. The selected session is never hidden with those that
/// are put away: it is among them only while their list is open.
pub fn inbox<T>(
    mut entries: Vec<Entry<'_, T>>,
    is_open: impl Fn(Heading) -> bool,
) -> Vec<Section<'static, T>> {
    for entry in &mut entries {
        let heading = entry.spot.heading;
        if entry.is_selected && heading.is_aside() && !is_open(heading) {
            entry.spot = Spot {
                heading: Heading::Sessions,
                at: entry.used_at,
                ..entry.spot
            };
        }
    }
    entries.sort_by_key(|Entry { spot, .. }| (spot.heading, spot.rank, latest_first(spot.at)));
    let mut sections = Heading::OF_SESSIONS.map(|heading| Section {
        name: Name::Heading(heading),
        is_open: is_open(heading),
        sessions: Vec::new(),
    });
    for entry in entries {
        let name = Name::Heading(entry.spot.heading);
        if let Some(section) = sections.iter_mut().find(|section| section.name == name) {
            section.sessions.push(entry.session);
        }
    }
    sections.into()
}

/// The lists of each project, in the order of `projects`, with the selected session as in [`inbox`].
pub fn by_project<'a, T>(
    entries: Vec<Entry<'_, T>>,
    projects: impl IntoIterator<Item = Fold<'a>>,
) -> Vec<Section<'a, T>> {
    let mut sections = Vec::new();
    let mut places = HashMap::new();
    for fold in projects {
        places.insert(fold.project, (sections.len(), fold));
        for (name, is_open) in [
            (Name::Project(fold.project), true),
            (Name::Inactive(fold.project), fold.shows_inactive),
            (Name::Archived(fold.project), fold.shows_archived),
        ] {
            sections.push((name, fold.is_open && is_open, Vec::new()));
        }
    }
    for entry in entries {
        let Some((first, fold)) = places.get(entry.project) else {
            continue;
        };
        let part = if entry.is_archived && (fold.shows_archived || !entry.is_selected) {
            2
        } else {
            let is_inactive = entry.spot.heading == Heading::Inactive;
            usize::from(is_inactive && (fold.shows_inactive || !entry.is_selected))
        };
        sections[first + part].2.push(entry);
    }
    let sections = sections.into_iter().map(|(name, is_open, mut entries)| {
        let is_main = matches!(name, Name::Project(_));
        entries.sort_by_key(|entry| {
            latest_first(if is_main {
                entry.used_at
            } else {
                Some(entry.changed_at)
            })
        });
        Section {
            name,
            is_open,
            sessions: entries.into_iter().map(|entry| entry.session).collect(),
        }
    });
    sections.collect()
}

/// Puts projects into the order in which they were used last ([`Workspace::uses`]).
pub fn sort_projects<T>(projects: &mut [T], used_at: impl Fn(&T) -> Option<i64>) {
    projects.sort_by_key(|project| Reverse(used_at(project)));
}

impl Session {
    /// Orders sessions by what the user did, so that nothing an agent does moves them. One that
    /// nothing was said in has no time, and is the first.
    fn used_at(&self) -> Option<i64> {
        (!self.title.is_empty()).then(|| self.said_at.unwrap_or(self.updated_at))
    }
}

impl Project {
    fn fold(&self) -> Fold<'_> {
        Fold {
            project: &self.id,
            is_open: self.expanded,
            shows_inactive: self.inactive_expanded,
            shows_archived: self.archive_expanded,
        }
    }
}

impl Workspace {
    /// When the user said something in each project last. One where they never did counts from when
    /// something happened there, and has no time if nothing did.
    pub fn uses(&self) -> Vec<(&Project, Option<i64>)> {
        let mut said: HashMap<&str, i64> = HashMap::new();
        let mut changed: HashMap<&str, i64> = HashMap::new();
        for session in &self.sessions {
            let project = session.project.as_str();
            let last = |times: &mut HashMap<_, _>, at: i64| {
                let time = times.entry(project).or_insert(at);
                *time = at.max(*time);
            };
            last(&mut changed, session.updated_at);
            if let Some(at) = session.said_at {
                last(&mut said, at);
            }
        }
        let projects = self.projects.iter().map(|project| {
            let id = project.id.as_str();
            (project, said.get(id).or_else(|| changed.get(id)).copied())
        });
        projects.collect()
    }

    /// All sessions, with what `view` lists them by.
    pub fn entries<'a>(
        &'a self,
        view: View<'_>,
        activity: impl Fn(&str) -> Activity,
        is_at_rest: impl Fn(&str) -> bool,
    ) -> Vec<Entry<'a, &'a Session>> {
        let entries = self.sessions.iter().map(|session| {
            let id = session.id.as_str();
            let is_selected = view.selected == Some(id);
            let held = view.held.filter(|held| is_selected && held.holds(session));
            let spot = held.map_or_else(
                || Spot::of(session, view.now, activity(id), || is_at_rest(id)),
                |held| held.spot(session),
            );
            Entry {
                session,
                project: &session.project,
                is_selected,
                is_archived: session.archived,
                spot,
                used_at: session.used_at(),
                changed_at: session.changed_at(),
            }
        });
        entries.collect()
    }

    /// All sessions as `view` lists them, from top to bottom.
    pub fn sections(
        &self,
        view: View<'_>,
        activity: impl Fn(&str) -> Activity,
        is_at_rest: impl Fn(&str) -> bool,
    ) -> Vec<Section<'_, &Session>> {
        let entries = self.entries(view, activity, is_at_rest);
        match view.tab {
            Tab::Inbox => inbox(entries, |heading| self.sidebar.is_open(heading)),
            Tab::Projects => {
                let mut projects = self.uses();
                sort_projects(&mut projects, |(_, used_at)| *used_at);
                by_project(entries, projects.iter().map(|(project, _)| project.fold()))
            }
        }
    }

    /// The session after the selected one, or before it, of those that `view` shows, from top to
    /// bottom and round again. `None` if it shows no other.
    pub fn beside(
        &self,
        view: View<'_>,
        forward: bool,
        activity: impl Fn(&str) -> Activity,
        is_at_rest: impl Fn(&str) -> bool,
    ) -> Option<&Session> {
        let shown = self.shown_after(view, activity, is_at_rest);
        if forward { shown.first() } else { shown.last() }.copied()
    }

    /// The session that a screen goes on to when the selected one is archived or deleted: the next
    /// one that `view` shows, round again, which is neither archived nor snoozed.
    pub fn next_without(
        &self,
        view: View<'_>,
        activity: impl Fn(&str) -> Activity,
        is_at_rest: impl Fn(&str) -> bool,
    ) -> Option<&Session> {
        self.shown_after(view, activity, is_at_rest)
            .into_iter()
            .find(|session| !session.archived && session.snoozed_until.is_none())
    }

    /// The other sessions that `view` shows, in its order: those below the selected one, then those
    /// from the top down to it.
    fn shown_after(
        &self,
        view: View<'_>,
        activity: impl Fn(&str) -> Activity,
        is_at_rest: impl Fn(&str) -> bool,
    ) -> Vec<&Session> {
        let sections = self.sections(view, activity, is_at_rest).into_iter();
        let mut all: Vec<(&Session, bool)> = sections
            .flat_map(|section| {
                let sessions = section.sessions.into_iter();
                sessions.map(move |session| (session, section.is_open))
            })
            .collect();
        let is_selected = |session: &Session| view.selected == Some(&*session.id);
        // One in a closed list still has its place.
        let start = all.iter().position(|(session, _)| is_selected(session));
        all.rotate_left(start.unwrap_or(0));
        all.into_iter()
            .filter(|(session, is_shown)| *is_shown && !is_selected(session))
            .map(|(session, _)| session)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;
    use std::path::Path;
    use std::time::Instant;

    use super::*;
    use crate::workspace::{Outcome, Place};

    const DAY: i64 = 24 * 3600;
    const NOW: i64 = 2 * DAY;
    const IDLE: fn(&str) -> Activity = |_| Activity::Idle;
    const AT_REST: fn(&str) -> bool = |_| true;

    /// Those of "one" and "two", the later the older. The user said something in each.
    fn workspace(one: &[&str], two: &[&str]) -> Workspace {
        let mut workspace = Workspace::default();
        let mut at = NOW - 1;
        for (name, ids) in [("one", one), ("two", two)] {
            let project = workspace.add_project(Path::new("/").join(name).as_path());
            workspace.project_mut(&project).unwrap().id = name.into();
            for id in ids {
                let begun = workspace.begin(name, None, Place::Folder, at).unwrap();
                let session = workspace.session_mut(&begun).unwrap();
                session.id = (*id).into();
                session.title = (*id).into();
                session.said_at = Some(at);
                at -= 1;
            }
        }
        workspace.selected = None;
        workspace
    }

    fn view<'a>(tab: Tab, selected: Option<&'a str>, held: Option<&'a Held>) -> View<'a> {
        View {
            tab,
            selected,
            held,
            now: NOW,
        }
    }

    fn change(workspace: &mut Workspace, id: &str, change: impl FnOnce(&mut Session)) {
        change(workspace.session_mut(id).unwrap());
    }

    /// The headings that have any, with their sessions; closed ones in parentheses.
    fn listed(workspace: &Workspace, view: View<'_>, activity: fn(&str) -> Activity) -> String {
        let mut text = String::new();
        for section in workspace.sections(view, activity, AT_REST) {
            if section.sessions.is_empty() {
                continue;
            }
            let name = match section.name {
                Name::Heading(heading) => format!("{heading:?}"),
                Name::Project(id) => id.to_owned(),
                Name::Inactive(id) => format!("{id}/inactive"),
                Name::Archived(id) => format!("{id}/archived"),
            };
            let ids: Vec<&str> = section.sessions.iter().map(|it| it.id.as_str()).collect();
            let ids = ids.join(" ");
            if section.is_open {
                write!(text, "{name}: {ids}; ").unwrap();
            } else {
                write!(text, "{name}: ({ids}); ").unwrap();
            }
        }
        text.trim_end_matches("; ").to_owned()
    }

    fn hold(workspace: &Workspace, id: &str, activity: Activity) -> Held {
        Held::new(workspace.session(id).unwrap(), NOW, activity, || true)
    }

    #[test]
    fn the_inbox_goes_by_what_a_session_needs() {
        let mut workspace = workspace(
            &["asks", "works", "idle", "gone"],
            &["done", "failed", "merged", "old", "later"],
        );
        change(&mut workspace, "done", |it| {
            it.unseen = Some(Outcome::Done);
        });
        change(&mut workspace, "failed", |it| {
            it.unseen = Some(Outcome::Failed);
        });
        change(&mut workspace, "merged", |it| {
            it.unseen = Some(Outcome::Done);
            it.operation_failed = true;
        });
        change(&mut workspace, "gone", |it| it.archive(1));
        change(&mut workspace, "old", |it| it.updated_at = 1);
        change(&mut workspace, "later", |it| {
            it.snoozed_until = Some(9 * DAY);
        });
        let activity = |id: &str| match id {
            "asks" => Activity::NeedsApproval,
            "works" => Activity::Working,
            _ => Activity::Idle,
        };
        assert_eq!(
            listed(&workspace, view(Tab::Inbox, None, None), activity),
            "NeedsYou: asks failed merged; Done: done; Working: works; Sessions: idle later; \
             Inactive: (old); Archived: (gone)"
        );
        assert_eq!(
            listed(&workspace, view(Tab::Projects, None, None), activity),
            "one: asks works idle; one/archived: (gone); \
             two: done failed merged later; two/inactive: (old)"
        );
    }

    #[test]
    fn each_session_is_listed_once_and_those_that_call_are_in_the_first_lists() {
        let mut workspace = workspace(&["a", "b", "c", "d", "e"], &["f", "g", "h"]);
        change(&mut workspace, "a", |it| it.unseen = Some(Outcome::Failed));
        change(&mut workspace, "b", |it| it.unseen = Some(Outcome::Done));
        change(&mut workspace, "c", |it| it.operation_failed = true);
        change(&mut workspace, "d", |it| it.returned = true);
        change(&mut workspace, "e", |it| {
            it.operation_failed = true;
            it.snoozed_until = Some(9 * DAY);
        });
        change(&mut workspace, "f", |it| {
            it.archive(1);
            it.cut_off = true;
        });
        for activity in [Activity::Idle, Activity::Working, Activity::NeedsApproval] {
            let sections = workspace.sections(view(Tab::Inbox, None, None), |_| activity, AT_REST);
            let of = |range: std::ops::Range<usize>| -> Vec<&str> {
                let sessions = sections[range].iter().flat_map(|it| &it.sessions);
                sessions.map(|session| session.id.as_str()).collect()
            };
            let calls = workspace.attention(|_| activity);
            let calls: Vec<&str> = calls.iter().map(|it| it.id.as_str()).collect();
            assert_eq!(of(0..2), calls, "in the order of ⌘J: {activity:?}");
            for session in &workspace.sessions {
                let calls = calls.contains(&&*session.id);
                assert_eq!(session.call(activity).is_some(), calls);
            }
            let mut all = of(0..6);
            all.sort_unstable();
            assert_eq!(all, ["a", "b", "c", "d", "e", "f", "g", "h"]);
        }
    }

    #[test]
    fn the_selected_session_keeps_its_heading_until_it_is_left() {
        let mut workspace = workspace(&["a", "b", "c"], &[]);
        for id in ["a", "b"] {
            change(&mut workspace, id, |it| it.unseen = Some(Outcome::Done));
        }
        let held = hold(&workspace, "b", Activity::Idle);
        workspace.select("b");
        let on_it = view(Tab::Inbox, Some("b"), Some(&held));
        assert_eq!(listed(&workspace, on_it, IDLE), "Done: a b; Sessions: c");
        change(&mut workspace, "b", |it| {
            (it.said_at, it.updated_at) = (Some(NOW), NOW);
        });
        let works = |id: &str| match id {
            "b" => Activity::Working,
            _ => Activity::Idle,
        };
        assert_eq!(listed(&workspace, on_it, works), "Done: a b; Sessions: c");
        let left = view(Tab::Inbox, Some("c"), Some(&held));
        assert_eq!(
            listed(&workspace, left, works),
            "Done: a; Working: b; Sessions: c"
        );

        let held = hold(&workspace, "c", Activity::Idle);
        change(&mut workspace, "b", |_| ());
        change(&mut workspace, "c", |it| it.said_at = Some(NOW + 1));
        let works = |id: &str| match id {
            "c" => Activity::Working,
            _ => Activity::Idle,
        };
        let on_it = view(Tab::Inbox, Some("c"), Some(&held));
        assert_eq!(
            listed(&workspace, on_it, works),
            "Done: a; Sessions: c b",
            "what the user says moves it there"
        );
        change(&mut workspace, "c", |it| it.archive(NOW));
        assert_eq!(
            listed(&workspace, on_it, IDLE),
            "Done: a; Sessions: c b",
            "never hidden"
        );
        workspace.sidebar.open(Heading::Archived, true);
        assert_eq!(
            listed(&workspace, on_it, IDLE),
            "Done: a; Sessions: b; Archived: c"
        );
    }

    #[test]
    fn what_is_put_away_goes_by_its_time() {
        let mut workspace = workspace(&["d", "c", "b", "a", "z", "y", "x"], &[]);
        for (id, at) in [("d", 1), ("c", 3), ("b", 3), ("a", 4)] {
            change(&mut workspace, id, |it| it.updated_at = at);
        }
        for (id, updated, archived) in [("z", 9, 10), ("y", 1, 12), ("x", 5, 11)] {
            change(&mut workspace, id, |it| {
                it.updated_at = updated;
                it.archive(archived);
            });
        }
        let none_rests = workspace.sections(view(Tab::Inbox, None, None), IDLE, |_| false);
        let inactive = none_rests.iter().nth_back(1).unwrap();
        assert!(inactive.sessions.is_empty(), "something goes on there");
        let all = |tab| listed(&workspace, view(tab, None, None), IDLE);
        // Of the same time, the one that began last comes first.
        assert_eq!(all(Tab::Inbox), "Inactive: (a b c d); Archived: (y x z)");
        assert_eq!(
            all(Tab::Projects),
            "one/inactive: (a b c d); one/archived: (y x z)"
        );
    }

    #[test]
    fn projects_and_rows_go_by_what_the_user_said_last() {
        let mut workspace = workspace(&["a", "b"], &["c", "d"]);
        let all = |workspace: &Workspace| {
            listed(workspace, view(Tab::Projects, None, None), |_| {
                Activity::Working
            })
        };
        assert_eq!(all(&workspace), "one: a b; two: c d");
        change(&mut workspace, "d", |it| it.updated_at = NOW + 1);
        assert_eq!(all(&workspace), "one: a b; two: c d", "an agent does not");
        change(&mut workspace, "d", |it| it.said_at = Some(NOW + 2));
        assert_eq!(all(&workspace), "two: d c; one: a b");
        let begun = workspace.begin("one", None, Place::Folder, NOW + 9);
        let id = begun.unwrap();
        change(&mut workspace, &id, |it| it.id = "new".into());
        assert_eq!(all(&workspace), "two: d c; one: new a b", "nor a new one");
        let third = workspace.add_project(Path::new("/three"));
        let first = |workspace: &Workspace| {
            let mut projects = workspace.uses();
            sort_projects(&mut projects, |(_, used_at)| *used_at);
            projects[0].0.id.clone()
        };
        workspace.begin(&third, None, Place::Folder, NOW + 10);
        assert_eq!(first(&workspace), third, "a new project");
        for session in &mut workspace.sessions {
            session.said_at = None;
        }
        assert_eq!(first(&workspace), third, "saved before this was known");
    }

    #[test]
    fn the_one_beside_and_the_next_go_by_what_shows() {
        let mut workspace = workspace(&["a", "b", "old", "gone"], &["c", "done"]);
        change(&mut workspace, "old", |it| it.updated_at = 1);
        change(&mut workspace, "gone", |it| it.archive(1));
        change(&mut workspace, "done", |it| {
            it.unseen = Some(Outcome::Done);
        });
        let around = |workspace: &Workspace, tab, from: Option<&str>| {
            let view = view(tab, from, None);
            let [after, before] = [true, false].map(|on| workspace.beside(view, on, IDLE, AT_REST));
            let next = workspace.next_without(view, IDLE, AT_REST);
            [after, before, next].map(|it| it.map_or_default(|it| it.id.clone()))
        };
        let inbox = |workspace: &Workspace, from| around(workspace, Tab::Inbox, from);
        assert_eq!(inbox(&workspace, None), ["done", "c", "done"]);
        assert_eq!(inbox(&workspace, Some("done")), ["a", "c", "a"]);
        assert_eq!(inbox(&workspace, Some("c")), ["done", "b", "done"]);
        let by_project = |workspace: &Workspace, from| around(workspace, Tab::Projects, from);
        assert_eq!(by_project(&workspace, Some("b")), ["c", "a", "c"]);
        assert_eq!(by_project(&workspace, Some("done")), ["a", "c", "a"]);

        workspace.sidebar.open(Heading::Inactive, true);
        workspace.sidebar.open(Heading::Archived, true);
        assert_eq!(inbox(&workspace, Some("c")), ["old", "b", "old"]);
        assert_eq!(inbox(&workspace, Some("old")), ["gone", "c", "done"]);
        workspace.sidebar.open(Heading::Sessions, false);
        assert_eq!(inbox(&workspace, Some("done")), ["old", "gone", "old"]);
        assert_eq!(
            inbox(&workspace, Some("b")),
            ["old", "done", "old"],
            "from its place in a closed list"
        );

        change(&mut workspace, "c", |it| it.snoozed_until = Some(9 * DAY));
        assert_eq!(by_project(&workspace, Some("b")), ["c", "a", "done"]);
        workspace.project_mut("two").unwrap().expanded = false;
        assert_eq!(by_project(&workspace, Some("b")), ["a", "a", "a"]);
        workspace.project_mut("one").unwrap().expanded = false;
        assert_eq!(by_project(&workspace, Some("b")), ["", "", ""]);
    }

    #[test]
    fn the_selected_session_is_among_those_put_away_only_while_they_show() {
        let mut workspace = workspace(&["a", "b", "c"], &[]);
        change(&mut workspace, "a", |it| it.updated_at = 1);
        change(&mut workspace, "b", |it| it.archive(1));
        let all =
            |workspace: &Workspace, tab, on| listed(workspace, view(tab, Some(on), None), IDLE);
        let (inbox, projects) = (Tab::Inbox, Tab::Projects);
        assert_eq!(all(&workspace, inbox, "a"), "Sessions: a c; Archived: (b)");
        assert_eq!(all(&workspace, inbox, "b"), "Sessions: b c; Inactive: (a)");
        assert_eq!(
            all(&workspace, projects, "a"),
            "one: a c; one/archived: (b)"
        );
        assert_eq!(
            all(&workspace, projects, "b"),
            "one: b c; one/inactive: (a)"
        );
        workspace.sidebar.open(Heading::Archived, true);
        assert_eq!(
            all(&workspace, inbox, "b"),
            "Sessions: c; Inactive: (a); Archived: b"
        );
        workspace.project_mut("one").unwrap().inactive_expanded = true;
        assert_eq!(
            all(&workspace, projects, "a"),
            "one: c; one/inactive: a; one/archived: (b)"
        );
    }

    #[test]
    fn what_is_open_is_saved_and_may_be_missing() {
        let mut workspace = Workspace::default();
        workspace.sidebar.tab = Tab::Projects;
        workspace.sidebar.open(Heading::Archived, true);
        workspace.sidebar.open(Heading::Bots, false);
        let mut saved = serde_json::to_value(&workspace).unwrap();
        assert_eq!(
            saved["sidebar"],
            serde_json::json!({"tab": "projects", "closed": ["inactive", "bots"]})
        );
        let read: Workspace = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(read, workspace);
        saved.as_object_mut().unwrap().remove("sidebar");
        let read: Workspace = serde_json::from_value(saved).unwrap();
        assert_eq!(read.sidebar, Layout::default());
        let is_open = |heading| read.sidebar.is_open(heading);
        assert!(is_open(Heading::Bots) && is_open(Heading::Done));
        assert!(!is_open(Heading::Inactive) && !is_open(Heading::Archived));
    }

    /// Run with `--ignored --nocapture`.
    #[test]
    #[ignore = "measures"]
    fn how_long_many_sessions_take() {
        let ids: Vec<String> = (0..1000).map(|id| id.to_string()).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        for count in [200, 1000] {
            let workspace = workspace(&ids[..count / 2], &ids[count / 2..count]);
            for tab in [Tab::Inbox, Tab::Projects] {
                let begun = Instant::now();
                for _ in 0..100 {
                    let view = view(tab, Some("7"), None);
                    assert!(workspace.beside(view, true, IDLE, AT_REST).is_some());
                }
                println!("{count} in {tab:?}: {:?}", begun.elapsed() / 100);
            }
        }
    }
}
