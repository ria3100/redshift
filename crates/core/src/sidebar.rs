// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Under which heading the sidebar lists each session, and what it is ordered by there. The app makes
//! the lists of it, and keeps which of them are open.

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
    pub const OF_SESSIONS: [Self; 6] = [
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

/// What the user chose last in the app. No host knows of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub tab: Tab,
    closed: BTreeSet<Heading>,
    /// The copies of a repository on several machines are not shown as one project.
    #[serde(default)]
    pub keeps_copies_apart: bool,
    /// Of the projects where that is not as at first.
    #[serde(default)]
    projects: Vec<OfProject>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OfProject {
    /// The ID of the machine that it is on. `None` for this Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    machine: Option<String>,
    project: String,
    #[serde(flatten)]
    fold: Fold,
}

/// Which lists of a project are open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fold {
    pub is_open: bool,
    /// Only while the project is open.
    pub shows_inactive: bool,
    pub shows_archived: bool,
}

impl Default for Fold {
    fn default() -> Self {
        Self {
            is_open: true,
            shows_inactive: false,
            shows_archived: false,
        }
    }
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            tab: Tab::default(),
            closed: [Heading::Inactive, Heading::Archived].into(),
            keeps_copies_apart: false,
            projects: Vec::new(),
        }
    }
}

impl Layout {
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

    /// `machine` is `None` for this Mac.
    pub fn fold(&self, machine: Option<&str>, project: &str) -> Fold {
        let mut all = self.projects.iter();
        let own = all.find(|it| it.project == project && it.machine.as_deref() == machine);
        own.map_or_default(|it| it.fold)
    }

    pub fn set_fold(&mut self, machine: Option<&str>, project: &str, fold: Fold) {
        self.keep(machine, |id| id != project);
        if fold != Fold::default() {
            self.projects.push(OfProject {
                machine: machine.map(str::to_owned),
                project: project.to_owned(),
                fold,
            });
        }
    }

    /// The projects of that machine where that is not as at first.
    pub fn folds(&self, machine: Option<&str>) -> impl Iterator<Item = (&str, Fold)> {
        let all = self.projects.iter();
        all.filter(move |it| it.machine.as_deref() == machine)
            .map(|it| (&*it.project, it.fold))
    }

    /// Forgets the other projects of that machine.
    pub fn keep(&mut self, machine: Option<&str>, is_kept: impl Fn(&str) -> bool) {
        let is_other = |it: &OfProject| it.machine.as_deref() != machine;
        (self.projects).retain(|it| is_other(it) || is_kept(&it.project));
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
    pub selected: Option<&'a str>,
    pub held: Option<&'a Held>,
    /// Seconds since 1970.
    pub now: i64,
}

/// A session, with what the lists go by.
#[derive(Debug)]
pub struct Entry<'a> {
    pub session: &'a Session,
    pub spot: Spot,
    /// When the user said something there last. `None` if nobody did.
    pub used_at: Option<i64>,
}

impl Session {
    /// Orders sessions by what the user did, so that nothing an agent does moves them. One that
    /// nothing was said in has no time, and is the first.
    fn used_at(&self) -> Option<i64> {
        (!self.title.is_empty()).then(|| self.said_at.unwrap_or(self.updated_at))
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
    ) -> Vec<Entry<'a>> {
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
                spot,
                used_at: session.used_at(),
            }
        });
        entries.collect()
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Reverse;
    use std::path::Path;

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

    fn view<'a>(selected: Option<&'a str>, held: Option<&'a Held>) -> View<'a> {
        View {
            selected,
            held,
            now: NOW,
        }
    }

    fn change(workspace: &mut Workspace, id: &str, change: impl FnOnce(&mut Session)) {
        change(workspace.session_mut(id).unwrap());
    }

    /// The headings that have any, with their sessions in the order of their spots.
    fn listed(
        workspace: &Workspace,
        view: View<'_>,
        activity: impl Fn(&str) -> Activity,
    ) -> String {
        let mut entries = workspace.entries(view, activity, AT_REST);
        entries.sort_by_key(|Entry { spot, .. }| {
            let at = Reverse(spot.at.unwrap_or(i64::MAX));
            (spot.heading, spot.rank, at)
        });
        let lists = entries.chunk_by(|one, other| one.spot.heading == other.spot.heading);
        let lists = lists.map(|list| {
            let ids: Vec<&str> = list.iter().map(|it| it.session.id.as_str()).collect();
            format!("{:?}: {}", list[0].spot.heading, ids.join(" "))
        });
        lists.collect::<Vec<_>>().join("; ")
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
            listed(&workspace, view(None, None), activity),
            "NeedsYou: asks failed merged; Done: done; Working: works; Sessions: idle later; \
             Inactive: old; Archived: gone"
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
            let calls = workspace.attention(|_| activity);
            let calls: Vec<&str> = calls.iter().map(|it| it.id.as_str()).collect();
            let first = listed(&workspace, view(None, None), |_| activity);
            let first: Vec<&str> = (first.split([' ', ';']))
                .filter(|it| it.len() == 1)
                .collect();
            assert_eq!(first[..calls.len()], calls, "{activity:?}");
            assert_eq!(first.len(), 8, "each once");
            for entry in workspace.entries(view(None, None), |_| activity, AT_REST) {
                let is_first = matches!(entry.spot.heading, Heading::NeedsYou | Heading::Done);
                assert_eq!(is_first, calls.contains(&&*entry.session.id));
            }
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
        let on_it = view(Some("b"), Some(&held));
        assert_eq!(listed(&workspace, on_it, IDLE), "Done: a b; Sessions: c");
        change(&mut workspace, "b", |it| {
            (it.said_at, it.updated_at) = (Some(NOW), NOW);
        });
        let works = |id: &str| match id {
            "b" => Activity::Working,
            _ => Activity::Idle,
        };
        assert_eq!(listed(&workspace, on_it, works), "Done: a b; Sessions: c");
        let left = view(Some("c"), Some(&held));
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
        let on_it = view(Some("c"), Some(&held));
        assert_eq!(
            listed(&workspace, on_it, works),
            "Done: a; Sessions: c b",
            "what the user says moves it there"
        );
        change(&mut workspace, "c", |it| it.archive(NOW));
        assert_eq!(
            listed(&workspace, on_it, IDLE),
            "Done: a; Sessions: b; Archived: c",
            "not once it is put away"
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
        let busy = workspace.entries(view(None, None), IDLE, |_| false);
        let is_inactive = |it: &Entry<'_>| it.spot.heading == Heading::Inactive;
        assert!(!busy.iter().any(is_inactive), "something goes on there");
        // Of the same time, the one that began last comes first.
        assert_eq!(
            listed(&workspace, view(None, None), IDLE),
            "Inactive: a b c d; Archived: y x z"
        );
    }

    #[test]
    fn projects_go_by_what_the_user_said_last() {
        let mut workspace = workspace(&["a", "b"], &["c", "d"]);
        let uses = |workspace: &Workspace| {
            let uses = workspace.uses().into_iter();
            uses.map(|(_, at)| at.map(|at| at - NOW))
                .collect::<Vec<_>>()
        };
        assert_eq!(uses(&workspace), [Some(-1), Some(-3)]);
        change(&mut workspace, "d", |it| it.updated_at = NOW + 1);
        assert_eq!(uses(&workspace), [Some(-1), Some(-3)], "an agent does not");
        change(&mut workspace, "d", |it| it.said_at = Some(NOW + 2));
        assert_eq!(uses(&workspace), [Some(-1), Some(2)]);
        workspace.begin("one", None, Place::Folder, NOW + 9);
        assert_eq!(uses(&workspace), [Some(-1), Some(2)], "nor a new session");
        let third = workspace.add_project(Path::new("/three"));
        assert_eq!(uses(&workspace)[2], None);
        workspace.begin(&third, None, Place::Folder, NOW + 10);
        assert_eq!(uses(&workspace)[2], Some(10), "a new project");
    }

    #[test]
    fn what_is_open_is_kept_by_machine_and_project() {
        let mut layout = Layout::default();
        let is_open = |layout: &Layout, heading| layout.is_open(heading);
        assert!(is_open(&layout, Heading::Bots) && is_open(&layout, Heading::Done));
        assert!(!is_open(&layout, Heading::Inactive) && !is_open(&layout, Heading::Archived));
        layout.tab = Tab::Projects;
        layout.open(Heading::Archived, true);
        layout.open(Heading::Bots, false);
        let closed = Fold {
            is_open: false,
            ..Fold::default()
        };
        layout.set_fold(Some("mini"), "p", closed);
        layout.set_fold(None, "q", closed);
        layout.set_fold(None, "q", Fold::default());
        assert_eq!(layout.fold(Some("mini"), "p"), closed);
        assert_eq!(layout.fold(None, "p"), Fold::default(), "another machine");
        let saved = serde_json::to_value(&layout).unwrap();
        let expected = serde_json::json!({
            "tab": "projects",
            "closed": ["inactive", "bots"],
            "keepsCopiesApart": false,
                "projects": [{"machine": "mini", "project": "p",
                "isOpen": false, "showsInactive": false, "showsArchived": false}],
        });
        assert_eq!(saved, expected, "only what differs");
        assert_eq!(serde_json::from_value::<Layout>(saved).unwrap(), layout);
        layout.keep(None, |_| false);
        assert_eq!(layout.fold(Some("mini"), "p"), closed);
        layout.keep(Some("mini"), |_| false);
        assert_eq!(layout.fold(Some("mini"), "p"), Fold::default());
    }
}
