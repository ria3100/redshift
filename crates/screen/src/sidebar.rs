// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The lists of the sidebar, made from what all hosts send of their sessions and projects, and where the
//! user goes on to in them.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use redshift_core::sidebar::{Fold, Heading, Layout, Tab};
use redshift_core::text::visible;
use redshift_i18n::tr;
use redshift_protocol::contract::{
    Action, HostSheets, InboxList, ListedBot, ListedIcon, ListedSchedule, ListedSchedules,
    ListedSession, OnSessions, OperationMarkState, PickedSessions, ProjectCopy, ProjectItem,
    SessionList, SidebarHost, SidebarMachine, SidebarPlace, SidebarSnapshot,
};
use redshift_protocol::machines::Machine;
use redshift_protocol::message::{
    FromScreen, Listed, Part, ProjectEntry, SessionEntry, Shown, SidebarEntries,
};

use crate::clock::Clock;
use crate::hosts::HostId;
use crate::menus::{Around, NUMBERED, Picks};
use crate::picking::{Picking, can, sum_up};

pub(crate) struct Sidebar {
    layout: Layout,
    own: Lists,
    /// In the order in which the user added them.
    others: Vec<Lists>,
    /// Whose sheets show. Others wait until it has none.
    sheets_of: HostId,
    /// The schedules that show are only those of a bot of this other machine.
    one_bot_of: Option<HostId>,
    /// The host that was last told to list only those.
    lists_one_bot: Option<HostId>,
    picking: Picking,
    /// The window does not show it.
    is_hidden: bool,
}

/// What there is of one host.
struct Lists {
    host: HostId,
    /// `None` for this Mac.
    machine: Option<SidebarMachine>,
    clock: Clock,
    /// What it sent last, on this connection or one before.
    entries: Option<SidebarEntries>,
    /// The last that it was told of which lists are open, and whether its schedules show.
    opened: Option<FromScreen>,
    place: Option<SidebarPlace>,
    /// The window shows its session, or is about to.
    is_front: bool,
    /// The window is about to show this one, whatever the host has selected.
    picked: Option<String>,
    /// Nothing came on this connection yet.
    is_new: bool,
    /// The user went to this session, which the host may not know yet.
    goes_to: Option<String>,
    /// While the host has no session selected: those that the user can go on to, of which it was told
    /// the first.
    onward: Option<Vec<Target>>,
    /// The host takes what the user does.
    is_reached: bool,
    /// What closes the sheets that the user was done with while there was no connection.
    closed: Vec<Action>,
}

/// A session with its host, as two hosts can call theirs the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) host: HostId,
    pub(crate) session: String,
}

/// What follows from what the host sent.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Came {
    /// Where the screen goes on to, for the host.
    pub(crate) goes_on: Option<FromScreen>,
    /// The user goes on to this session of another host, before the host hears that.
    pub(crate) leaves: Option<Target>,
    /// The one that the host had selected until then.
    pub(crate) left: Option<String>,
    /// The layout is another.
    pub(crate) opens_project: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ProjectKey<'a> {
    machine: Option<&'a str>,
    id: &'a str,
}

/// The copies of a project that are shown as one: that of this Mac first, then in the order of the
/// machines. There is at least one, which stands for all.
struct Joined<'a>(Vec<(ProjectKey<'a>, &'a ProjectEntry)>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Name<'a> {
    Heading(Heading),
    /// What is not put away there.
    Project(ProjectKey<'a>),
    Inactive(ProjectKey<'a>),
    Archived(ProjectKey<'a>),
}

#[derive(Clone, Copy)]
struct Row<'a> {
    of: &'a Lists,
    entry: &'a SessionEntry,
}

/// A part of the list, which can be empty.
struct Section<'a> {
    name: Name<'a>,
    /// Its rows show.
    is_open: bool,
    sessions: Vec<Row<'a>>,
}

/// A session and its host, as [`Target`].
pub(crate) type At<'a> = (&'a HostId, &'a str);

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
    let item = &entry.item;
    let mark = item.operation.as_ref();
    let is_going = mark.is_some_and(|mark| mark.state == OperationMarkState::Removing);
    !item.archived && item.snoozed_until.is_none() && !is_going
}

impl Lists {
    fn new(host: HostId) -> Self {
        Self {
            host,
            machine: None,
            clock: Clock::default(),
            entries: None,
            opened: None,
            place: None,
            is_front: false,
            picked: None,
            is_new: false,
            goes_to: None,
            onward: None,
            is_reached: false,
            closed: Vec::new(),
        }
    }

    fn machine(&self) -> Option<&str> {
        machine(&self.host)
    }

    fn is_own(&self) -> bool {
        self.host == HostId::Own
    }

    /// As the host has it.
    fn selected(&self) -> Option<&str> {
        self.entries.as_ref()?.selected.as_deref()
    }

    /// The session that the window shows, or is about to, if it is of this host.
    fn shown(&self) -> Option<&str> {
        let picked = self.picked.as_deref();
        picked.or_else(|| self.selected()).filter(|_| self.is_front)
    }

    /// Where the user is, as far as the app knows.
    fn user_at(&self) -> Option<At<'_>> {
        let goes_to = self.goes_to.as_deref();
        let session = goes_to.or_else(|| self.shown())?;
        Some((&self.host, session))
    }

    fn entry(&self, session: &str) -> Option<&SessionEntry> {
        let mut all = self.rows().map(|row| row.entry);
        all.find(|entry| entry.item.id == session)
    }

    fn rows(&self) -> impl Iterator<Item = Row<'_>> {
        let sessions = self.entries.iter().flat_map(|entries| &entries.sessions);
        sessions.map(|entry| Row { of: self, entry })
    }

    fn projects(&self) -> impl Iterator<Item = (ProjectKey<'_>, &ProjectEntry)> {
        let projects = self.entries.iter().flat_map(|entries| &entries.projects);
        projects.map(|project| {
            let (machine, id) = (self.machine(), &*project.id);
            (ProjectKey { machine, id }, project)
        })
    }

    /// What it has open, but for what the user closed.
    fn sheets(&self) -> HostSheets {
        let entries = self.entries.as_ref();
        let is_open = |id: &str| self.closed.iter().all(|action| closes(action) != Some(id));
        HostSheets {
            machine: self.machine().map(str::to_owned),
            is_away: !self.is_reached,
            bot: entries
                .and_then(|it| it.bot_sheet.clone())
                .filter(|it| is_open(&it.id)),
            schedule: entries
                .and_then(|it| it.schedule_sheet.clone())
                .filter(|it| is_open(&it.id)),
            history: entries
                .and_then(|it| it.schedule_history.clone())
                .filter(|it| is_open(&it.id)),
            memory: entries
                .and_then(|it| it.memory.clone())
                .filter(|it| is_open(&it.id)),
            commands: entries
                .and_then(|it| it.commands.clone())
                .filter(|it| is_open(&it.id)),
        }
    }

    /// The host heard of those that it has no longer.
    fn forget_closed(&mut self) {
        let closed = std::mem::take(&mut self.closed);
        let sheets = self.sheets();
        let open = [
            sheets.bot.map(|it| it.id),
            sheets.schedule.map(|it| it.id),
            sheets.history.map(|it| it.id),
            sheets.memory.map(|it| it.id),
            sheets.commands.map(|it| it.id),
        ];
        let is_open = |action: &Action| open.iter().any(|id| id.as_deref() == closes(action));
        self.closed = closed.into_iter().filter(is_open).collect();
    }

    fn has_sheets(&self) -> bool {
        let sheets = self.sheets();
        sheets.bot.is_some()
            || sheets.schedule.is_some()
            || sheets.history.is_some()
            || sheets.memory.is_some()
            || sheets.commands.is_some()
    }

    fn one_bot(&self) -> Option<&str> {
        let schedules = self.entries.as_ref()?.schedules.as_ref()?;
        schedules.only_bot.as_deref()
    }

    /// Another host may have greeted under the same address. It knows nothing of what was told before.
    fn greeted(&mut self, clock: Clock) {
        (self.clock, self.opened, self.place) = (clock, None, None);
        (self.is_new, self.goes_to, self.onward) = (true, None, None);
        self.is_reached = true;
    }
}

/// The ID of the sheet that the action closes.
fn closes(action: &Action) -> Option<&str> {
    match action {
        Action::CloseBotSheet { sheet }
        | Action::CloseSchedule { sheet }
        | Action::CloseMemory { sheet }
        | Action::CloseCommands { sheet } => Some(sheet),
        _ => None,
    }
}

impl Joined<'_> {
    fn key(&self) -> ProjectKey<'_> {
        self.0[0].0
    }

    fn has(&self, key: ProjectKey<'_>) -> bool {
        self.0.iter().any(|(it, _)| *it == key)
    }

    fn used_at(&self) -> Option<i64> {
        self.0
            .iter()
            .filter_map(|(_, project)| project.used_at)
            .max()
    }

    /// `sections` are what is not put away, what is inactive and what is archived, if their tab is chosen.
    fn item(&self, fold: Fold, sections: Option<&Vec<Section<'_>>>) -> ProjectItem {
        let list = |at: usize, expanded, unsent: fn(&ProjectEntry) -> u32| {
            let section = sections.and_then(|sections| sections.get(at));
            let none = || SessionList {
                expanded,
                count: 0,
                rows: Vec::new(),
            };
            let unsent = self.0.iter().map(|(_, project)| unsent(project)).sum();
            section.map_or_else(none, |section| list(section, expanded, unsent))
        };
        let mut copies = self.0.iter().map(|(key, project)| ProjectCopy {
            machine: key.machine.map(str::to_owned),
            id: project.id.clone(),
            name: project.name.clone(),
            path: project.path.clone(),
            checks_worktrees: project.checks_worktrees,
            can_remove: project.can_remove,
            is_missing: project.is_missing,
        });
        let main = copies.next().expect("a project has a copy");
        let others: Vec<_> = copies.collect();
        ProjectItem {
            main,
            marks_rows: !others.is_empty(),
            others,
            monogram: self.0[0].1.monogram.clone(),
            icon: self.0.iter().find_map(|(key, project)| {
                Some(ListedIcon {
                    machine: key.machine.map(str::to_owned),
                    id: project.icon.clone()?,
                })
            }),
            expanded: fold.is_open,
            sessions: list(0, true, |_| 0),
            inactive: list(1, fold.shows_inactive, |project| project.unsent_inactive),
            archived: list(2, fold.shows_archived, |project| project.unsent_archived),
        }
    }
}

impl Row<'_> {
    fn id(&self) -> &str {
        &self.entry.item.id
    }

    fn is_at(&self, at: Option<At<'_>>) -> bool {
        at == Some((&self.of.host, self.id()))
    }

    fn target(&self) -> Target {
        Target {
            host: self.of.host.clone(),
            session: self.id().to_owned(),
        }
    }

    fn is_selected(&self) -> bool {
        self.of.shown() == Some(self.id())
    }
}

impl Default for Sidebar {
    fn default() -> Self {
        let mut own = Lists::new(HostId::Own);
        own.is_front = true;
        Self {
            layout: Layout::default(),
            own,
            others: Vec::new(),
            sheets_of: HostId::Own,
            one_bot_of: None,
            lists_one_bot: None,
            picking: Picking::default(),
            is_hidden: false,
        }
    }
}

impl Sidebar {
    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }

    pub(crate) fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
    }

    /// The host of this Mac let the app in.
    pub(crate) fn greeted(&mut self) {
        self.own.greeted(Clock::default());
    }

    /// The one of another machine did.
    pub(crate) fn greeted_by(&mut self, machine: &str, clock: Clock) {
        if let Some(lists) = self.other(machine) {
            lists.greeted(clock);
        }
    }

    fn other(&mut self, id: &str) -> Option<&mut Lists> {
        let mut others = self.others.iter_mut();
        others.find(|lists| lists.machine() == Some(id))
    }

    fn all(&self) -> impl Iterator<Item = &Lists> {
        std::iter::once(&self.own).chain(&self.others)
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Lists> {
        std::iter::once(&mut self.own).chain(&mut self.others)
    }

    fn front(&self) -> &Lists {
        self.all().find(|lists| lists.is_front).unwrap_or(&self.own)
    }

    /// The window shows a session of this host from now on: `picked`, or else the one that the host has
    /// selected.
    pub(crate) fn set_front(&mut self, host: &HostId, picked: Option<&str>) {
        for lists in self.all_mut() {
            lists.is_front = lists.host == *host;
            let picked = picked.filter(|it| lists.is_front && lists.selected() != Some(it));
            lists.picked = picked.map(str::to_owned);
        }
    }

    /// Whether the host takes what the user does. Nobody goes on to a session of one that does not.
    /// Returns whether that changes what there is to go on to.
    pub(crate) fn set_reached(&mut self, host: &HostId, is_reached: bool) -> bool {
        let lists = self.all_mut().find(|lists| lists.host == *host);
        lists.is_some_and(|lists| {
            let was = std::mem::replace(&mut lists.is_reached, is_reached);
            was != is_reached && lists.entries.is_some()
        })
    }

    /// The user closes a sheet of a host that does not hear of it, which may still have it with the next
    /// connection. Returns `false` if the action does something else.
    pub(crate) fn closes_away(&mut self, host: &HostId, action: &Action) -> bool {
        let lists = self.all_mut().find(|lists| lists.host == *host);
        let Some(lists) =
            lists.filter(|it| !it.is_own() && !it.is_reached && closes(action).is_some())
        else {
            return false;
        };
        lists.closed.push(action.clone());
        self.choose_sheets();
        true
    }

    /// What the host was not told of that.
    pub(crate) fn closed(&self, host: &HostId) -> Vec<Action> {
        let lists = self.all().find(|lists| lists.host == *host);
        lists.map_or_else(Vec::new, |lists| lists.closed.clone())
    }

    fn choose_sheets(&mut self) {
        let all = self.all().filter(|lists| lists.has_sheets());
        let mut all: Vec<_> = all.map(|lists| lists.host.clone()).collect();
        if !all.contains(&self.sheets_of) {
            all.push(HostId::Own);
            self.sheets_of = all.swap_remove(0);
        }
    }

    /// The schedules show from now on, and only those of a bot of `host` if it is given.
    pub(crate) fn shows_one_bot(&mut self, host: Option<&HostId>) {
        self.one_bot_of = host.cloned();
    }

    /// The session that the host has selected.
    pub(crate) fn selected_by(&self, host: &HostId) -> Option<&str> {
        self.all().find(|lists| lists.host == *host)?.selected()
    }

    /// Takes the other machines that there are, each with whether it has lists of its own: two can be
    /// the same one. Returns whether anything is another.
    pub(crate) fn set_machines(&mut self, machines: &[(&Machine, bool)]) -> Changed {
        let mut before = std::mem::take(&mut self.others);
        let was: Vec<_> = before.iter().map(|it| it.machine.clone()).collect();
        let mut changed = Changed::default();
        for &(machine, is_listed) in machines {
            let at = before
                .iter()
                .position(|it| it.machine() == Some(&*machine.id));
            let mut lists = at.map_or_else(
                || Lists::new(HostId::Machine(machine.id.clone())),
                |at| before.remove(at),
            );
            let has_twin = machines
                .iter()
                .any(|(it, _)| it.name == machine.name && it.id != machine.id);
            lists.machine = Some(SidebarMachine {
                id: machine.id.clone(),
                name: machine.name.clone(),
                label: if has_twin {
                    let address = visible(&machine.destination);
                    tr!(
                        "sidebar-machine-at",
                        name = &*machine.name,
                        address = &*address
                    )
                } else {
                    machine.name.clone()
                },
            });
            if !is_listed && lists.entries.take().is_some() {
                changed.is_any = true;
            }
            self.others.push(lists);
        }
        for gone in before {
            self.layout.keep(gone.machine(), |_| false);
            changed.gone.push(gone.host);
        }
        self.choose_sheets();
        changed.is_any |= was.iter().ne(self.others.iter().map(|it| &it.machine));
        changed
    }

    /// What each host is to hear of what shows, if that is something else. Nobody can tell one that
    /// `can_hear` is not so for.
    pub(crate) fn news(&mut self, can_hear: impl Fn(&HostId) -> bool) -> Vec<(HostId, FromScreen)> {
        let mut news = Vec::new();
        let own = self.own.entries.as_ref();
        // Those of one bot are only of this Mac.
        let has_all = own.is_some_and(|own| {
            let schedules = own.schedules.as_ref();
            schedules.is_some_and(|schedules| schedules.only_bot.is_none())
        });
        let place = if has_all {
            SidebarPlace::Schedules
        } else {
            SidebarPlace::Sessions
        };
        let opened = self.to_open();
        let one_bot_of = self.one_bot_of.clone();
        let all = std::iter::once(&mut self.own).chain(&mut self.others);
        for (lists, opened) in all.zip(opened) {
            if !can_hear(&lists.host) {
                continue;
            }
            if lists.opened.as_ref() != Some(&opened) {
                let opened = lists.opened.insert(opened).clone();
                news.push((lists.host.clone(), opened));
            }
            let Some(entries) = lists.entries.as_ref().filter(|_| !lists.is_own()) else {
                continue;
            };
            if one_bot_of.as_ref() == Some(&lists.host) {
                self.lists_one_bot.clone_from(&one_bot_of);
                continue;
            }
            let had_one_bot = self.lists_one_bot.take_if(|host| *host == lists.host);
            let had_one_bot = had_one_bot.is_some();
            if had_one_bot || *lists.place.as_ref().unwrap_or(&entries.place) != place {
                let place = lists.place.insert(place.clone()).clone();
                let action = Box::new(Action::ShowPlace { place });
                let shows = FromScreen::Act {
                    number: 0,
                    action,
                    sent: None,
                };
                news.push((lists.host.clone(), shows));
            }
        }
        news
    }

    /// Which lists show of each host. It goes for both tabs, so that their rows are there when the user
    /// changes to the other.
    fn to_open(&self) -> Vec<FromScreen> {
        let joined = self.joined();
        let of_host = |lists: &Lists| {
            let mut folds: BTreeMap<_, _> = self.layout.folds(lists.machine()).collect();
            for (key, _) in lists.projects() {
                if let Some(all) = joined.iter().find(|all| all.has(key)) {
                    folds.insert(key.id, self.fold(all.key()));
                }
            }
            let listed = |heading, shows: fn(&Fold) -> bool| {
                if self.layout.is_open(heading) {
                    return Listed::All;
                }
                let projects = folds.iter().filter(|(_, fold)| fold.is_open && shows(fold));
                Listed::Of {
                    projects: projects.map(|(id, _)| (*id).to_owned()).collect(),
                }
            };
            FromScreen::Opened {
                inactive: listed(Heading::Inactive, |fold| fold.shows_inactive),
                archived: listed(Heading::Archived, |fold| fold.shows_archived),
            }
        };
        self.all().map(of_host).collect()
    }

    fn fold(&self, key: ProjectKey<'_>) -> Fold {
        self.layout.fold(key.machine, key.id)
    }

    /// Changes what is open of a project, for all of its copies: they stay so if they are not shown as
    /// one any more. Returns whether it was closed.
    fn change_fold(&mut self, key: ProjectKey<'_>, change: impl FnOnce(&mut Fold)) -> bool {
        let joined = self.joined().into_iter().find(|all| all.has(key));
        let copies = joined.map_or_else(|| vec![key], |all| all.0.iter().map(|it| it.0).collect());
        let mut fold = self.fold(copies[0]);
        let was_closed = !fold.is_open;
        change(&mut fold);
        let copies: Vec<_> = (copies.iter())
            .map(|it| (it.machine.map(str::to_owned), it.id.to_owned()))
            .collect();
        for (machine, id) in copies {
            self.layout.set_fold(machine.as_deref(), &id, fold);
        }
        was_closed
    }

    /// Does what the user wants of the lists. Returns `false` if that is about something else.
    pub(crate) fn arrange(&mut self, on: &HostId, action: &Action) -> bool {
        let mut fold = |id: &String, change: &dyn Fn(&mut Fold)| {
            let machine = machine(on);
            self.change_fold(ProjectKey { machine, id }, change);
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
            Action::JoinCopies { on } => self.layout.keeps_copies_apart = !on,
            _ => return false,
        }
        self.forget_projects();
        true
    }

    /// Those that were removed.
    fn forget_projects(&mut self) {
        for lists in std::iter::once(&self.own).chain(&self.others) {
            // A host that could not read what it has knows of none.
            if lists.projects().next().is_some() {
                let is_kept = |id: &str| lists.projects().any(|(_, project)| project.id == id);
                self.layout.keep(lists.machine(), is_kept);
            }
        }
    }

    /// What another machine sent at `now`, in seconds since 1970.
    pub(crate) fn came_from(
        &mut self,
        machine: &str,
        mut entries: SidebarEntries,
        now: i64,
    ) -> Came {
        let Some(lists) = self.other(machine) else {
            return Came::default();
        };
        lists.clock.correct(&mut entries, now);
        let host = lists.host.clone();
        self.take(&host, entries)
    }

    /// What the host of this Mac sent.
    pub(crate) fn came(&mut self, entries: SidebarEntries) -> Came {
        self.take(&HostId::Own, entries)
    }

    fn take(&mut self, host: &HostId, entries: SidebarEntries) -> Came {
        let Some(at) = self.all().position(|lists| lists.host == *host) else {
            return Came::default();
        };
        let before = self.all().nth(at);
        let was = before.and_then(Lists::selected).map(str::to_owned);
        let after_it = was
            .as_deref()
            .filter(|_| before.is_some_and(|it| !it.is_new));
        let after_it = after_it.map(|was| targets(&self.shown_after(Some((host, was)))));
        let Some(lists) = self.all_mut().nth(at) else {
            return Came::default();
        };
        let is_new = std::mem::take(&mut lists.is_new);
        let showed = lists
            .entries
            .take()
            .is_some_and(|it| it.schedules.is_some());
        let leaves_schedules = lists.is_own() && showed && entries.schedules.is_none();
        lists.entries = Some(entries);
        lists.forget_closed();
        let selected = lists.selected().map(str::to_owned);
        if selected != was {
            lists.goes_to = None;
        }
        // Another machine may have no session selected, and then needs none until the user comes.
        let goes_on = (lists.is_own() || lists.is_front) && lists.picked.is_none();
        lists
            .picked
            .take_if(|picked| selected.as_ref() == Some(picked));
        if leaves_schedules {
            self.one_bot_of = None;
        }
        self.choose_sheets();
        let Some(selected) = selected else {
            let came = if goes_on {
                self.go_on(host, after_it)
            } else {
                Came::default()
            };
            return Came { left: was, ..came };
        };
        let Some(lists) = self.all_mut().nth(at) else {
            return Came::default();
        };
        lists.onward = None;
        let is_begun = !is_new && lists.is_front && was.as_ref() != Some(&selected);
        Came {
            opens_project: is_begun && self.show_blank(host, &selected),
            ..Came::default()
        }
    }

    /// The host has none selected. The user goes on to the next of those that were shown below it, round
    /// again, which is still there, or to the first of the host if none was selected before. If that is
    /// of another host, or the user is not at this one, this one goes on to the next of its own.
    fn go_on(&mut self, host: &HostId, after_it: Option<Vec<Target>>) -> Came {
        let mut first_of_all = targets(&self.shown_after(None));
        first_of_all.retain(|target| target.host == *host);
        let Some(lists) = self.all_mut().find(|lists| lists.host == *host) else {
            return Came::default();
        };
        let is_front = lists.is_front;
        let told = lists.onward.take();
        let first = told.as_ref().map(|onward| onward.first().cloned());
        let mut onward = told.or(after_it).unwrap_or(first_of_all);
        onward.retain(|target| {
            let of = self.all().find(|lists| lists.host == target.host);
            let of = of.filter(|lists| lists.is_reached || lists.host == *host);
            let entry = of.and_then(|lists| lists.entry(&target.session));
            entry.is_some_and(can_go_on_to)
        });
        let leaves = onward
            .first()
            .filter(|next| is_front && next.host != *host)
            .cloned();
        if leaves.is_some() || !is_front {
            onward.retain(|target| target.host == *host);
        }
        let next = onward.first().cloned();
        if let Some(lists) = self.all_mut().find(|lists| lists.host == *host) {
            lists.onward = Some(onward);
        }
        let goes_on = (first.as_ref() != Some(&next)).then(|| FromScreen::GoOnTo {
            session: next.map(|next| next.session),
        });
        Came {
            goes_on,
            leaves,
            ..Came::default()
        }
    }

    /// Opens the project of a session that the user has just begun, which nothing was said in yet.
    fn show_blank(&mut self, host: &HostId, session: &str) -> bool {
        let lists = self.all().find(|lists| lists.host == *host);
        let blank = lists.and_then(|lists| lists.entry(session));
        let blank = blank.filter(|entry| entry.used_at.is_none());
        let Some(project) = blank.map(|entry| entry.item.project.clone()) else {
            return false;
        };
        let (machine, id) = (machine(host), &*project);
        self.change_fold(ProjectKey { machine, id }, |fold| fold.is_open = true)
    }

    /// The user went to this session of the host in front.
    pub(crate) fn goes_to(&mut self, session: &str) {
        for lists in self.all_mut().filter(|lists| lists.is_front) {
            lists.goes_to = Some(session.to_owned());
        }
    }

    /// How another machine is told from the others.
    pub(crate) fn label(&self, host: &HostId) -> Option<&str> {
        let lists = self.all().find(|lists| lists.host == *host)?;
        Some(&lists.machine.as_ref()?.label)
    }

    /// What a host calls this session, if it is listed.
    pub(crate) fn title(&self, host: &HostId, session: &str) -> Option<&str> {
        let lists = self.all().find(|lists| lists.host == *host)?;
        Some(&lists.entry(session)?.item.title)
    }

    /// The session below that one, or above it, of those that show, round again.
    pub(crate) fn beside(&self, forward: bool) -> Option<Target> {
        let shown = self.shown_after(self.front().user_at());
        let beside = if forward { shown.first() } else { shown.last() };
        beside.map(Row::target)
    }

    /// The next session that needs the user, in the order of the inbox, whatever shows.
    pub(crate) fn next_waiting(&self) -> Option<Target> {
        let all = self.inbox().into_iter().flat_map(|it| it.sessions);
        let waiting = all.filter(|row| row.entry.item.needs_user);
        let next = after(waiting.collect(), self.front().user_at());
        next.first().map(Row::target)
    }

    /// Does what the user wants of which sessions are picked. Returns `false` if that is about something
    /// else.
    pub(crate) fn pick(&mut self, on: &HostId, action: &Action) -> bool {
        let rows = targets(&self.listed(None));
        let open = self.front().user_at().map(|(host, session)| Target {
            host: host.clone(),
            session: session.to_owned(),
        });
        let open = open.filter(|open| rows.contains(open));
        match action {
            Action::PickSession { session, extends } => {
                let (host, session) = (on.clone(), session.clone());
                let target = Target { host, session };
                if *extends {
                    self.picking.extend(target, &rows, open);
                } else {
                    self.picking.toggle(target, open);
                }
            }
            Action::PickBeside { forward } => {
                if self.can_pick() {
                    self.picking.step(*forward, &rows, open);
                }
            }
            Action::LeavePicked => self.picking = Picking::default(),
            _ => return false,
        }
        true
    }

    /// Returns whether any were.
    pub(crate) fn leave_picked(&mut self) -> bool {
        !std::mem::take(&mut self.picking).is_empty()
    }

    /// Returns whether that leaves what was picked.
    pub(crate) fn set_hidden(&mut self, is_hidden: bool) -> bool {
        self.is_hidden = is_hidden;
        is_hidden && self.leave_picked()
    }

    /// Of those that are picked, only the ones that the user sees count.
    fn picked_rows(&self) -> Vec<Row<'_>> {
        let mut rows = self.listed(None);
        rows.retain(|row| self.picking.has((&row.of.host, row.id())));
        rows
    }

    /// `None` without any.
    pub(crate) fn picked(&self) -> Option<PickedSessions> {
        if self.picking.is_empty() {
            return None;
        }
        let rows = self.picked_rows();
        let reached = rows.iter().filter(|row| row.of.is_reached);
        let items: Vec<_> = reached.map(|row| &row.entry.item).collect();
        (!rows.is_empty()).then(|| sum_up(rows.len(), &items))
    }

    /// The picked sessions of each host that is asked to do this, in their order. A host is not asked
    /// if it can do it to none. It is sent also those that it cannot be done to, to tell of them.
    pub(crate) fn picked_for(&self, what: &OnSessions) -> Vec<(HostId, Vec<String>)> {
        let mut rows = self.picked_rows();
        rows.retain(|row| row.of.is_reached);
        let of_host = |host: &HostId| {
            let rows = rows.iter().filter(|row| row.of.host == *host);
            let rows: Vec<_> = rows.collect();
            let is_any = rows.iter().any(|row| can(&row.entry.item, what));
            let sessions = rows.iter().map(|row| row.id().to_owned()).collect();
            is_any.then(|| (host.clone(), sessions))
        };
        self.all().filter_map(|of| of_host(&of.host)).collect()
    }

    /// The user sees sessions there.
    fn can_pick(&self) -> bool {
        let entries = self.own.entries.as_ref();
        let shows_sessions = entries.is_some_and(|it| it.place == SidebarPlace::Sessions);
        !self.is_hidden && shows_sessions && !self.listed(None).is_empty()
    }

    /// How many there are of those.
    pub(crate) fn waiting(&self) -> u32 {
        let reached = self.all().filter(|lists| lists.is_reached);
        let others = reached
            .flat_map(Lists::rows)
            .filter(|row| !row.is_selected());
        let count = others.filter(|row| row.entry.item.needs_user).count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    pub(crate) fn around(&self) -> Around {
        let mut numbered = [false; NUMBERED as usize];
        for (can, row) in numbered.iter_mut().zip(self.listed(None)) {
            *can = row.of.is_reached;
        }
        Around {
            lists_projects: self.layout.tab == Tab::Projects,
            others_wait: self.waiting() > 0,
            has_beside: self.beside(true).is_some(),
            numbered,
            picks: match self.picked() {
                Some(picked) => Picks::Sessions(picked),
                None if self.can_pick() => Picks::Nothing,
                None => Picks::Unavailable,
            },
        }
    }

    /// The session of that number of those that show, counted from 1 at the top. One that cannot be
    /// opened now has its number too, so that the others keep theirs.
    pub(crate) fn at(&self, number: u8) -> Option<Target> {
        let place = usize::from(number).checked_sub(1)?;
        let shown = self.listed(None);
        let row = shown.get(place).filter(|row| row.of.is_reached);
        row.map(Row::target)
    }

    /// The other sessions that show and can be opened, in their order: those below that one, then those
    /// from the top down to it.
    fn shown_after(&self, at: Option<At<'_>>) -> Vec<Row<'_>> {
        after(self.listed(at), at)
    }

    /// The sessions that show, from top to bottom, and the one of `at` in its place also where its list
    /// is closed.
    fn listed(&self, at: Option<At<'_>>) -> Vec<Row<'_>> {
        let all = self.sections().into_iter().flat_map(|section| {
            let is_open = section.is_open;
            let sessions = section.sessions.into_iter();
            sessions.filter(move |row| is_open || row.is_at(at))
        });
        all.collect()
    }

    fn sections(&self) -> Vec<Section<'_>> {
        match self.layout.tab {
            Tab::Inbox => self.inbox(),
            Tab::Projects => self.by_project(),
        }
    }

    /// From top to bottom. The selected session is never hidden with those that are put away: it is
    /// among them only while their list is open.
    fn inbox(&self) -> Vec<Section<'_>> {
        let spots = self.all().flat_map(Lists::rows).map(|row| {
            let heading = Heading::from(row.entry.group.clone());
            if heading.is_aside() && !self.layout.is_open(heading) && row.is_selected() {
                (Heading::Sessions, row.entry.used_at, row)
            } else {
                (heading, row.entry.at, row)
            }
        });
        let mut spots: Vec<_> = spots.collect();
        spots.sort_by_key(|(_, at, row)| (row.entry.rank, latest_first(*at)));
        let sections = Heading::OF_SESSIONS.map(|heading| Section {
            name: Name::Heading(heading),
            is_open: self.layout.is_open(heading),
            sessions: (spots.iter().filter(|(of, ..)| *of == heading))
                .map(|(.., row)| *row)
                .collect(),
        });
        sections.into()
    }

    /// Three for each project, the one that was used last first, with the selected session as in
    /// [`Self::inbox`].
    fn by_project(&self) -> Vec<Section<'_>> {
        let mut sections: Vec<Section<'_>> = Vec::new();
        let mut places = HashMap::new();
        let joined = self.joined();
        for all in &joined {
            let (key, place) = (all.0[0].0, sections.len());
            let fold = self.fold(key);
            places.extend(all.0.iter().map(|(copy, _)| (*copy, (place, fold))));
            for (name, is_open) in [
                (Name::Project(key), true),
                (Name::Inactive(key), fold.shows_inactive),
                (Name::Archived(key), fold.shows_archived),
            ] {
                sections.push(Section {
                    name,
                    is_open: fold.is_open && is_open,
                    sessions: Vec::new(),
                });
            }
        }
        for row in self.all().flat_map(Lists::rows) {
            let entry = row.entry;
            let (machine, id) = (row.of.machine(), &*entry.item.project);
            let Some((first, fold)) = places.get(&ProjectKey { machine, id }) else {
                continue;
            };
            let is_selected = row.is_selected();
            let part = if entry.item.archived && (fold.shows_archived || !is_selected) {
                2
            } else {
                let is_inactive = Heading::from(entry.group.clone()) == Heading::Inactive;
                usize::from(is_inactive && (fold.shows_inactive || !is_selected))
            };
            sections[first + part].sessions.push(row);
        }
        for section in &mut sections {
            if matches!(section.name, Name::Project(_)) {
                (section.sessions).sort_by_key(|row| latest_first(row.entry.used_at));
            } else {
                let changed_at = |row: &Row<'_>| row.entry.item.changed_at;
                let order = |a: &_, b: &_| changed_at(b).total_cmp(&changed_at(a));
                section.sessions.sort_by(order);
            }
        }
        sections
    }

    /// The project that the user said something in last comes first.
    fn joined(&self) -> Vec<Joined<'_>> {
        let mut joined: Vec<Joined<'_>> = Vec::new();
        let mut by_mark: HashMap<&str, usize> = HashMap::new();
        for (key, project) in self.all().flat_map(Lists::projects) {
            let mark = project.same.as_deref();
            let mark = mark.filter(|_| !self.layout.keeps_copies_apart);
            let place = mark.and_then(|mark| by_mark.get(mark)).copied();
            // Of one machine only one is among them.
            let is_new_there =
                |all: &Joined<'_>| all.0.iter().all(|it| it.0.machine != key.machine);
            if let Some(place) = place {
                if is_new_there(&joined[place]) {
                    joined[place].0.push((key, project));
                    continue;
                }
            } else if let Some(mark) = mark {
                by_mark.insert(mark, joined.len());
            }
            joined.push(Joined(vec![(key, project)]));
        }
        joined.sort_by_key(|all| Reverse(all.used_at()));
        joined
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
        let own = self.own.entries.as_ref()?;
        let mut inbox = Vec::new();
        let mut by_name: HashMap<ProjectKey<'_>, Vec<Section<'_>>> = HashMap::new();
        for section in self.sections() {
            let sum = |unsent: fn(&ProjectEntry) -> u32| {
                let projects = self.all().flat_map(Lists::projects);
                projects.map(|(_, project)| unsent(project)).sum()
            };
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
                Name::Project(key) | Name::Inactive(key) | Name::Archived(key) => {
                    by_name.entry(key).or_default().push(section);
                }
            }
        }
        let projects = self.joined().into_iter().map(|all| {
            let key = all.key();
            all.item(self.fold(key), by_name.get(&key))
        });
        let mut projects: Vec<ProjectItem> = projects.collect();
        if !self.picking.is_empty() {
            let of_inbox = inbox.iter_mut().map(|group| &mut group.list);
            let of_projects = (projects.iter_mut())
                .flat_map(|it| [&mut it.sessions, &mut it.inactive, &mut it.archived]);
            for row in of_inbox.chain(of_projects).flat_map(|list| &mut list.rows) {
                let host = (row.machine.clone()).map_or(HostId::Own, HostId::Machine);
                row.is_picked = self.picking.has((&host, &row.item.id));
            }
        }
        let mut others = self.all().flat_map(Lists::rows);
        let front = self.front();
        Some(SidebarSnapshot {
            machines: (self.others.iter())
                .filter_map(|it| it.machine.clone())
                .collect(),
            tab: self.layout.tab.into(),
            others_wait: others.any(|row| row.entry.item.needs_user && !row.is_selected()),
            inbox,
            bots_expanded: self.layout.is_open(Heading::Bots),
            bots: self.bots(),
            hosts: self.hosts(),
            sheets: self.sheets(),
            place: own.place.clone(),
            schedule_trouble: (self.all().filter_map(|it| it.entries.as_ref()))
                .any(|entries| entries.schedule_trouble),
            schedules: self.schedules(own),
            projects,
            selected_machine: front.machine().map(str::to_owned),
            selected: front.shown().map(str::to_owned).or_else(|| {
                let onward = front.onward.as_ref()?;
                Some(onward.first()?.session.clone())
            }),
            picked: self.picked(),
        })
    }

    /// Of a project only those of the session that the user looks at.
    fn bots(&self) -> Vec<ListedBot> {
        let all = self.all().flat_map(|of| {
            let bots = of.entries.iter().flat_map(|entries| &entries.bots);
            let listed = bots.filter(|bot| of.is_front || bot.project.is_none());
            listed.map(|bot| {
                let mut entry = bot.clone();
                if !of.is_front {
                    // Those that it is told from are not there.
                    entry.origin = None;
                }
                ListedBot {
                    machine: of.machine().map(str::to_owned),
                    entry,
                }
            })
        });
        all.collect()
    }

    fn hosts(&self) -> Vec<SidebarHost> {
        let hosts = self.all().filter_map(|of| {
            let entries = of.entries.as_ref()?;
            Some(SidebarHost {
                machine: of.machine().map(str::to_owned),
                is_away: !of.is_reached,
                project: entries.project.clone(),
                bots_folder: entries.bots_folder.clone(),
                bot_saved: entries.bot_saved.clone(),
                bot_agents: entries.bot_agents.clone(),
            })
        });
        hosts.collect()
    }

    fn sheets(&self) -> HostSheets {
        let of = self.all().find(|lists| lists.host == self.sheets_of);
        of.unwrap_or(&self.own).sheets()
    }

    fn schedules(&self, own: &SidebarEntries) -> Option<ListedSchedules> {
        let shown = own.schedules.as_ref()?;
        let mut items = Vec::new();
        let of_one = self.one_bot_of.as_ref();
        let of_one = of_one.and_then(|host| self.all().find(|lists| lists.host == *host));
        // Until its list came, all show.
        let of_one = of_one.filter(|lists| lists.one_bot().is_some());
        let only = of_one.or_else(|| shown.only_bot.is_some().then_some(&self.own));
        for of in self.all() {
            if only.is_some_and(|only| only.host != of.host) {
                continue;
            }
            let lists = of.entries.iter().filter_map(|it| it.schedules.as_ref());
            items.extend(lists.flat_map(|list| &list.items).map(|item| {
                let machine = of.machine().map(str::to_owned);
                let item = item.clone();
                ListedSchedule { machine, item }
            }));
        }
        Some(ListedSchedules {
            only_bot: only.and_then(Lists::one_bot).map(str::to_owned),
            items,
            is_lost: shown.is_lost,
        })
    }
}

/// What [`Sidebar::set_machines`] came to.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Changed {
    pub(crate) is_any: bool,
    /// They are not in the list any more.
    pub(crate) gone: Vec<HostId>,
}

/// Those after the one of `at`, and then those before it, but for those that cannot be opened now.
fn after<'a>(mut all: Vec<Row<'a>>, at: Option<At<'_>>) -> Vec<Row<'a>> {
    let start = all.iter().position(|row| row.is_at(at));
    all.rotate_left(start.unwrap_or(0));
    all.retain(|row| !row.is_at(at) && row.of.is_reached);
    all
}

fn targets(rows: &[Row<'_>]) -> Vec<Target> {
    rows.iter().map(Row::target).collect()
}

/// Without rows where they do not show.
fn list(section: &Section<'_>, expanded: bool, unsent: u32) -> SessionList {
    let sent = u32::try_from(section.sessions.len()).unwrap_or(u32::MAX);
    let rows = section.sessions.iter().filter(|_| section.is_open);
    SessionList {
        expanded,
        count: sent.saturating_add(unsent),
        rows: rows
            .map(|row| ListedSession {
                machine: row.of.machine().map(str::to_owned),
                item: row.entry.item.clone(),
                is_picked: false,
            })
            .collect(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use redshift_protocol::contract::{
        BotEntry, BotItem, BotSymbol, ScheduleList, SessionItem, SessionPlace, SessionStatus,
        SidebarGroup, SidebarPlace, SidebarTab,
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
            memory: None,
            commands: None,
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
        let rows: Vec<&str> = list.rows.iter().map(|row| row.item.id.as_str()).collect();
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
                (it.main.id, all)
            })
            .collect()
    }

    /// What the host of this Mac hears.
    fn opened_of(sidebar: &mut Sidebar) -> Option<FromScreen> {
        let mut news = sidebar.news(|_| true).into_iter();
        news.find_map(|(host, what)| (host == HostId::Own).then_some(what))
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
        let projects: Vec<_> = shown
            .projects
            .iter()
            .map(|it| it.main.id.as_str())
            .collect();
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
        assert_eq!(opened_of(&mut sidebar), opened(of(&[]), of(&[])));
        assert_eq!(opened_of(&mut sidebar), None, "it knows");
        let (project, on) = ("x".to_owned(), true);
        act(&mut sidebar, &Action::SetInactiveExpanded { project, on });
        open(&mut sidebar, SidebarGroup::Archived, true);
        assert_eq!(opened_of(&mut sidebar), opened(of(&["x"]), Listed::All));
        show(&mut sidebar, SidebarTab::Projects);
        assert_eq!(opened_of(&mut sidebar), None);
        let (project, on) = ("x".to_owned(), false);
        act(&mut sidebar, &Action::SetExpanded { project, on });
        assert_eq!(opened_of(&mut sidebar), opened(of(&[]), Listed::All));
        sidebar.greeted();
        assert_eq!(
            opened_of(&mut sidebar),
            opened(of(&[]), Listed::All),
            "a new host"
        );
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
        let around =
            |sidebar: &Sidebar| [true, false].map(|on| sidebar.beside(on).unwrap().session);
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
    fn the_numbers_go_from_the_top_of_what_shows() {
        let numbered = |sidebar: &Sidebar| {
            let all = (1..=NUMBERED).map_while(|it| sidebar.at(it));
            all.map(|it| it.session).collect()
        };
        let count = |sidebar: &Sidebar| {
            let numbered = sidebar.around().numbered.into_iter();
            numbered.take_while(|can| *can).count()
        };
        let mut sidebar = sidebar(entries());
        let inbox: Vec<String> = numbered(&sidebar);
        let all = ["urgent", "less", "done", "works", "new", "late", "old"];
        assert_eq!(inbox, all);
        assert_eq!(count(&sidebar), inbox.len());
        assert_eq!(sidebar.at(0), None);
        assert_eq!(sidebar.at(8), None);
        let mut of = entries();
        of.selected = Some("old".into());
        sidebar.came(of);
        let with_selected: Vec<String> = numbered(&sidebar);
        assert_eq!(with_selected, inbox, "the selected one has its number too");
        open(&mut sidebar, SidebarGroup::Sessions, false);
        let closed: Vec<String> = numbered(&sidebar);
        assert_eq!(
            closed,
            ["urgent", "less", "done", "works"],
            "not those of a closed list"
        );
        show(&mut sidebar, SidebarTab::Projects);
        let projects: Vec<String> = numbered(&sidebar);
        assert_eq!(
            projects,
            ["less", "late", "works", "new", "done", "old", "urgent"]
        );
        for project in ["x", "y"].map(str::to_owned) {
            act(&mut sidebar, &Action::SetExpanded { project, on: false });
        }
        assert_eq!((count(&sidebar), sidebar.at(1)), (0, None));
    }

    #[test]
    fn the_next_that_waits_goes_by_the_inbox_whatever_shows() {
        let mut sidebar = sidebar(entries());
        open(&mut sidebar, SidebarGroup::NeedsYou, false);
        show(&mut sidebar, SidebarTab::Projects);
        let mut seen = Vec::new();
        for _ in 0..4 {
            let next = sidebar.next_waiting().unwrap().session;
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

    fn mac(id: &str, name: &str) -> Machine {
        Machine {
            id: id.into(),
            name: name.into(),
            ..Machine::new(format!("at-{id}"))
        }
    }

    fn set(sidebar: &mut Sidebar, machines: &[(Machine, bool)]) -> Changed {
        let machines: Vec<_> = machines
            .iter()
            .map(|(it, is_listed)| (it, *is_listed))
            .collect();
        sidebar.set_machines(&machines)
    }

    /// This Mac and another, which have the same sessions by the same IDs.
    fn two() -> Sidebar {
        let mut sidebar = sidebar(entries());
        assert!(set(&mut sidebar, &[(mac("m", "mini"), true)]).is_any);
        sidebar.greeted_by("m", Clock::default());
        sidebar.came_from("m", entries(), 100);
        sidebar
    }

    fn rows(list: &SessionList) -> Vec<String> {
        let name = |row: &ListedSession| {
            let machine = row.machine.as_ref().map_or("", |_| "*");
            format!("{}{machine}", row.item.id)
        };
        list.rows.iter().map(name).collect()
    }

    #[test]
    fn what_two_hosts_have_is_in_one_list_and_only_one_is_selected() {
        let mut sidebar = two();
        let shown = sidebar.snapshot().unwrap();
        let inbox: Vec<_> = shown.inbox.iter().map(|it| rows(&it.list)).collect();
        assert_eq!(inbox[0], ["urgent", "urgent*", "less", "less*"]);
        assert_eq!(inbox[3], ["new", "new*", "late", "late*", "old", "old*"]);
        let counts: Vec<_> = shown.inbox.iter().map(|it| it.list.count).collect();
        assert_eq!(counts[4..], [2, 10], "of both");
        let projects = shown
            .projects
            .iter()
            .map(|it| (&*it.main.id, it.main.machine.is_some()));
        let each = ["y", "x", "empty"].map(|id| [(id, false), (id, true)]);
        assert_eq!(projects.collect::<Vec<_>>(), each.concat());

        show(&mut sidebar, SidebarTab::Projects);
        let (project, on) = ("y".to_owned(), false);
        let closes = Action::SetExpanded { project, on };
        assert!(sidebar.arrange(&HostId::Machine("m".into()), &closes));
        let shown = sidebar.snapshot().unwrap();
        let of_y = shown.projects.iter().filter(|it| it.main.id == "y");
        let of_y: Vec<_> = of_y
            .map(|it| (rows(&it.sessions).len(), it.expanded))
            .collect();
        assert_eq!(of_y, [(3, true), (0, false)], "only that one is closed");
    }

    fn far() -> HostId {
        HostId::Machine("m".into())
    }

    fn brief_target(target: Option<Target>) -> String {
        target.map_or_else(String::new, |it| {
            let machine = machine(&it.host).map_or("", |_| "*");
            format!("{}{machine}", it.session)
        })
    }

    fn goes_to(sidebar: &mut Sidebar, target: &Target) {
        sidebar.set_front(&target.host, Some(&target.session));
        sidebar.goes_to(&target.session);
    }

    #[test]
    fn the_user_goes_through_the_sessions_of_all_machines() {
        let mut sidebar = two();
        let mut waiting = Vec::new();
        for _ in 0..7 {
            let next = sidebar.next_waiting().unwrap();
            goes_to(&mut sidebar, &next);
            waiting.push(brief_target(Some(next)));
        }
        let all = [
            "urgent", "urgent*", "less", "less*", "done", "done*", "urgent",
        ];
        assert_eq!(waiting, all);
        assert_eq!(sidebar.waiting(), 5, "without the one in front");

        let mut shown = Vec::new();
        for _ in 0..14 {
            let next = sidebar.beside(true).unwrap();
            goes_to(&mut sidebar, &next);
            shown.push(brief_target(Some(next)));
        }
        assert_eq!(shown[0], "urgent*");
        assert_eq!(shown[13], "urgent", "round");
        let back = sidebar.beside(false);
        assert_eq!(brief_target(back), "old*");
        let numbered = (1..=4).map(|it| brief_target(sidebar.at(it)));
        let numbered: Vec<_> = numbered.collect();
        assert_eq!(numbered, ["urgent", "urgent*", "less", "less*"]);
        assert_eq!(sidebar.around().numbered, [true; 9]);
    }

    #[test]
    fn a_machine_that_is_away_is_passed_over_but_its_rows_keep_their_numbers() {
        let mut sidebar = two();
        assert!(sidebar.set_reached(&far(), false));
        assert!(!sidebar.set_reached(&far(), false));
        assert_eq!(sidebar.waiting(), 3);
        goes_to(
            &mut sidebar,
            &Target {
                host: HostId::Own,
                session: "urgent".into(),
            },
        );
        assert_eq!(brief_target(sidebar.next_waiting()), "less");
        assert_eq!(brief_target(sidebar.beside(true)), "less");
        let numbered = (1..=4).map(|it| brief_target(sidebar.at(it)));
        let numbered: Vec<_> = numbered.collect();
        assert_eq!(numbered, ["urgent", "", "less", ""]);
        assert_eq!(sidebar.around().numbered[..4], [true, false, true, false]);

        // From one that is away the user goes on from where its row is.
        goes_to(
            &mut sidebar,
            &Target {
                host: far(),
                session: "urgent".into(),
            },
        );
        assert_eq!(brief_target(sidebar.beside(true)), "less");
        assert_eq!(brief_target(sidebar.beside(false)), "urgent");
    }

    #[test]
    fn what_was_put_away_is_followed_by_the_row_below_on_any_machine() {
        let mut sidebar = two();
        let came = sidebar.came(without(&["late"]));
        assert_eq!(brief_target(came.leaves), "late*");
        assert_eq!(came.left.as_deref(), Some("late"));
        assert_eq!(came.goes_on, Some(to("old")), "its own next, for later");

        // While the user is elsewhere each goes on by itself.
        let mut sidebar = two();
        sidebar.set_front(&far(), None);
        let came = sidebar.came(without(&["late"]));
        assert_eq!((came.leaves, came.goes_on), (None, Some(to("old"))));

        let mut sidebar = two();
        sidebar.set_reached(&far(), false);
        let came = sidebar.came(without(&["late"]));
        assert_eq!((came.leaves, came.goes_on), (None, Some(to("old"))));
    }

    #[test]
    fn a_machine_that_goes_takes_its_lists_with_it() {
        let mut sidebar = two();
        let on = HostId::Machine("m".into());
        let (project, closed) = ("x".to_owned(), false);
        sidebar.arrange(
            &on,
            &Action::SetExpanded {
                project,
                on: closed,
            },
        );
        let count = |sidebar: &Sidebar| sidebar.snapshot().unwrap().projects.len();
        assert_eq!(count(&sidebar), 6);
        let twin = [(mac("m", "mini"), false)];
        assert!(set(&mut sidebar, &twin).is_any);
        assert_eq!(count(&sidebar), 3, "they are those of another in the list");
        assert!(!sidebar.layout().fold(Some("m"), "x").is_open);
        assert_eq!(set(&mut sidebar, &twin), Changed::default());
        assert_eq!(set(&mut sidebar, &[]).gone, [on]);
        assert!(sidebar.layout().fold(Some("m"), "x").is_open);
        sidebar.came_from("m", entries(), 100);
        assert_eq!(count(&sidebar), 3, "what was on its way");
    }

    #[test]
    fn two_machines_of_one_name_are_told_apart() {
        let mut sidebar = two();
        let all = [("m", "mini"), ("n", "mini"), ("o", "studio")];
        set(&mut sidebar, &all.map(|(id, name)| (mac(id, name), true)));
        let shown = sidebar.snapshot().unwrap().machines;
        let labels: Vec<_> = shown.iter().map(|it| &*it.label).collect();
        assert_eq!(labels, ["mini (at-m)", "mini (at-n)", "studio"]);
    }

    #[test]
    fn another_host_shows_its_schedules_while_those_of_this_one_show() {
        let list = |only_bot: Option<&str>| ScheduleList {
            only_bot: only_bot.map(str::to_owned),
            items: Vec::new(),
            is_lost: false,
        };
        let mut sidebar = two();
        let places = |sidebar: &mut Sidebar| {
            let news = sidebar.news(|_| true).into_iter();
            let acts = news.filter_map(|(host, what)| match what {
                FromScreen::Act { action, .. } => Some((host, *action)),
                _ => None,
            });
            acts.collect::<Vec<_>>()
        };
        let shows = |place| {
            let on = HostId::Machine("m".into());
            [(on, Action::ShowPlace { place })]
        };
        assert_eq!(places(&mut sidebar), []);
        let mut of = entries();
        (of.place, of.schedules) = (SidebarPlace::Schedules, Some(list(None)));
        sidebar.came(of.clone());
        assert_eq!(
            sidebar.news(|on| *on == HostId::Own).len(),
            0,
            "not without a connection"
        );
        assert_eq!(places(&mut sidebar), shows(SidebarPlace::Schedules));
        assert_eq!(places(&mut sidebar), [], "it was told");
        sidebar.greeted_by("m", Clock::default());
        assert_eq!(
            places(&mut sidebar),
            shows(SidebarPlace::Schedules),
            "a new connection"
        );
        of.schedules = Some(list(Some("bot")));
        sidebar.came(of);
        assert_eq!(places(&mut sidebar), shows(SidebarPlace::Sessions));
    }

    #[test]
    fn bots_of_a_project_are_only_those_of_the_session_in_front() {
        let bot = |id: &str, project: Option<&str>| BotEntry {
            project: project.map(str::to_owned),
            bot: BotItem {
                id: id.into(),
                name: id.into(),
                symbol: BotSymbol::Glasses,
            },
            origin: None,
            description: String::new(),
            problem: None,
        };
        let mut sidebar = two();
        let mut of = entries();
        of.bots = vec![bot("own", None), bot("of x", Some("x"))];
        sidebar.came(of.clone());
        sidebar.came_from("m", of, 100);
        let bots = sidebar.snapshot().unwrap().bots;
        let bots: Vec<_> = bots
            .iter()
            .map(|it| (&*it.entry.bot.id, it.machine.as_deref()))
            .collect();
        assert_eq!(bots, [("own", None), ("of x", None), ("own", Some("m"))]);
    }

    /// What a machine has, with `marks` as what its projects are the same by.
    fn marked(marks: &[(&str, &str)]) -> SidebarEntries {
        let mut of = entries();
        for project in &mut of.projects {
            let mark = marks.iter().find(|(id, _)| *id == project.id);
            project.same = mark.map(|(_, mark)| (*mark).to_owned());
        }
        of
    }

    /// The IDs of the copies of each project, those of another machine with a star.
    fn joined(sidebar: &Sidebar) -> Vec<String> {
        let name = |it: &ProjectCopy| {
            let machine = it.machine.as_ref().map_or("", |_| "*");
            format!("{}{machine}", it.id)
        };
        let all = sidebar.snapshot().unwrap().projects;
        let each = all.iter().map(|it| {
            let copies = std::iter::once(&it.main).chain(&it.others);
            copies.map(name).collect::<Vec<_>>().join("+")
        });
        each.collect()
    }

    /// "x" is the same on both.
    fn with_copies() -> Sidebar {
        let mut sidebar = two();
        sidebar.came(marked(&[("x", "one")]));
        sidebar.came_from("m", marked(&[("x", "one")]), 100);
        show(&mut sidebar, SidebarTab::Projects);
        sidebar
    }

    fn of_x(sidebar: &Sidebar) -> ProjectItem {
        let projects = sidebar.snapshot().unwrap().projects;
        let mut projects = projects.into_iter();
        projects.find(|it| it.main.id == "x").unwrap()
    }

    #[test]
    fn copies_of_a_repository_are_one_project() {
        let mut sidebar = with_copies();
        assert_eq!(joined(&sidebar), ["y", "y*", "x+x*", "empty", "empty*"]);
        let x = of_x(&sidebar);
        assert!(x.marks_rows && !of_x(&two()).marks_rows);
        let listed = rows(&x.sessions);
        assert_ne!(listed.len(), 0);
        let is_pair = |two: &[String]| format!("{}*", two[0]) == two[1];
        assert!(listed.chunks(2).all(is_pair), "{listed:?}");

        let mut newer = marked(&[("x", "one")]);
        for project in &mut newer.projects {
            project.used_at = (project.id == "x").then_some(99);
        }
        sidebar.came_from("m", newer, 100);
        assert_eq!(joined(&sidebar)[0], "x+x*", "used last there");
    }

    #[test]
    fn the_numbers_of_all_copies_count() {
        let sidebar = with_copies();
        let of = entries();
        let unsent = of.projects.iter().find(|it| it.id == "x").unwrap();
        let x = of_x(&sidebar);
        let archived = |it: &&SessionEntry| it.item.project == "x" && it.item.archived;
        let sent = of.sessions.iter().filter(archived).count();
        let each = u32::try_from(sent).unwrap() + unsent.unsent_archived;
        assert_eq!(x.archived.count, 2 * each);
    }

    #[test]
    fn of_one_machine_only_one_is_among_the_copies() {
        let mut sidebar = two();
        sidebar.came(marked(&[("x", "one"), ("y", "one")]));
        sidebar.came_from("m", marked(&[("y", "one"), ("empty", "two")]), 100);
        let together = joined(&sidebar);
        assert_eq!(
            together.iter().filter(|it| it.contains('+')).count(),
            1,
            "{together:?}"
        );
        assert_eq!(together.len(), 5);
    }

    #[test]
    fn what_is_open_goes_for_all_copies_and_stays_when_they_are_apart() {
        let mut sidebar = with_copies();
        sidebar.news(|_| true);
        let (project, on) = ("x".to_owned(), true);
        let opens = Action::SetArchiveExpanded { project, on };
        assert!(sidebar.arrange(&HostId::Own, &opens));
        let told = sidebar.news(|_| true).into_iter().map(|(host, what)| {
            let FromScreen::Opened { archived, .. } = what else {
                panic!("{what:?}");
            };
            (host, archived)
        });
        let of_x_only = || Listed::Of {
            projects: vec!["x".into()],
        };
        let on_m = HostId::Machine("m".into());
        let both = [(HostId::Own, of_x_only()), (on_m, of_x_only())];
        assert_eq!(told.collect::<Vec<_>>(), both);

        assert!(sidebar.arrange(&HostId::Own, &Action::JoinCopies { on: false }));
        assert_eq!(joined(&sidebar).len(), 6);
        let projects = sidebar.snapshot().unwrap().projects;
        let of_x = projects.iter().filter(|it| it.main.id == "x");
        assert!(
            of_x.clone()
                .all(|it| it.archived.expanded && !it.marks_rows)
        );
        assert_eq!(of_x.count(), 2);
    }

    #[test]
    fn a_host_hears_what_is_open_of_the_copy_that_stands_for_its_own() {
        let mut sidebar = two();
        let (project, on) = ("x".to_owned(), true);
        sidebar.arrange(&HostId::Own, &Action::SetInactiveExpanded { project, on });
        sidebar.news(|_| true);
        sidebar.came(marked(&[("x", "one")]));
        sidebar.came_from("m", marked(&[("x", "one")]), 100);
        let told = sidebar.news(|_| true);
        let [(host, FromScreen::Opened { inactive, .. })] = &told[..] else {
            panic!("{told:?}");
        };
        assert_eq!(*host, HostId::Machine("m".into()));
        let projects = vec!["x".into()];
        assert_eq!(*inactive, Listed::Of { projects });
    }

    #[test]
    fn copies_on_other_machines_only_mark_their_rows_and_lend_an_icon() {
        let mut sidebar = two();
        let all = [(mac("m", "mini"), true), (mac("n", "studio"), true)];
        set(&mut sidebar, &all);
        let mut own = entries();
        own.projects.retain(|it| it.id != "x");
        sidebar.came(own);
        sidebar.came_from("m", marked(&[("x", "one")]), 100);
        let mut with_icon = marked(&[("x", "one")]);
        for project in &mut with_icon.projects {
            project.icon = Some("i".into());
        }
        sidebar.came_from("n", with_icon, 100);
        let x = of_x(&sidebar);
        assert_eq!(x.main.machine.as_deref(), Some("m"));
        assert!(x.marks_rows);
        let icon = x.icon.unwrap();
        assert_eq!((icon.machine.as_deref(), &*icon.id), (Some("n"), "i"));
        set(&mut sidebar, &all[1..]);
        let x = of_x(&sidebar);
        assert_eq!(
            (x.main.machine.as_deref(), x.marks_rows),
            (Some("n"), false)
        );
    }

    /// How long one change takes with three machines and 600 sessions. Run it with `--release --ignored
    /// --nocapture`.
    #[test]
    #[ignore = "it only measures"]
    fn how_long_mixing_takes() {
        let many = || {
            let mut of = entries();
            let some = of.sessions.clone();
            of.sessions = (0..200)
                .map(|at| {
                    let mut entry = some[at % some.len()].clone();
                    entry.item.id = format!("{at}-0123456789abcdef");
                    entry.item.title = "A title as long as most of them are".into();
                    entry.item.branch = Some("a-branch-with-a-name".into());
                    entry.used_at = Some(i64::try_from(at * 37 % 200).unwrap());
                    entry
                })
                .collect();
            of
        };
        let mut sidebar = sidebar(many());
        set(&mut sidebar, &["m", "n"].map(|id| (mac(id, id), true)));
        sidebar.came_from("m", many(), 100);
        sidebar.came_from("n", many(), 100);
        let json = serde_json::to_string(&many()).unwrap();
        for tab in [SidebarTab::Inbox, SidebarTab::Projects] {
            show(&mut sidebar, tab.clone());
            let mut times: Vec<_> = (0..200)
                .map(|_| {
                    let begun = std::time::Instant::now();
                    sidebar.came(serde_json::from_str(&json).unwrap());
                    let shown = sidebar.shown().unwrap();
                    assert!(shown.body.get().len() > 100_000);
                    begun.elapsed()
                })
                .collect();
            times.sort();
            let size = sidebar.shown().unwrap().body.get().len();
            println!(
                "{tab:?}: {:?} at most {:?}, {size} bytes",
                times[100], times[199]
            );
        }
    }
}
