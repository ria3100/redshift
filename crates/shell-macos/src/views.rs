// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The SwiftUI views of the window and the settings, and what they show.

use std::cell::RefCell;
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2_app_kit::NSView;
use redshift_protocol::contract::{Action, GuardState, ReportSnapshot, SidePanel, Writing};
use redshift_protocol::message::{Part, Shown};
use redshift_screen::connection::State;
use redshift_screen::hosts::HostId;

use crate::swift_ui::{Finding, SwiftView};

/// The parts of the window.
const WINDOW: [Part; 6] = [
    Part::Sidebar,
    Part::Chat,
    Part::Changes,
    Part::Terminal,
    Part::Errands,
    Part::Pull,
];

thread_local! {
    /// Each host has its own, as what it sends next may only be what changed.
    static VIEWS: RefCell<HashMap<(HostId, Part), SwiftView>> = RefCell::default();
    /// What came for parts that have no view yet.
    static EARLY: RefCell<HashMap<(HostId, Part), Shown>> = RefCell::default();
    /// For views that are made later.
    static STATES: RefCell<HashMap<HostId, State>> = RefCell::default();
    static REPORT: RefCell<Option<SwiftView>> = const { RefCell::new(None) };
}

/// The views of the window.
pub(crate) struct Views {
    pub(crate) sidebar: Retained<NSView>,
    pub(crate) chat: Retained<NSView>,
    /// Those that share the column beside the chat.
    pub(crate) beside: Vec<(SidePanel, Retained<NSView>)>,
    /// Below both.
    pub(crate) terminal: Retained<NSView>,
}

fn view(host: &HostId, part: Part) -> Option<Retained<NSView>> {
    VIEWS.with_borrow(|views| Some(views.get(&(host.clone(), part))?.view.clone()))
}

fn chat(host: &HostId) -> Option<Retained<NSView>> {
    view(host, Part::Chat)
}

/// Shows something else of `host` in a part. If that has no view yet, it is kept for it. Returns
/// whether it could be read.
pub(crate) fn show(host: &HostId, shown: Shown) -> bool {
    if shown.part == Part::Unknown {
        return true;
    }
    if shown.part == Part::Icons {
        return crate::swift_ui::show_icons(shown.body.get());
    }
    if let Some(view) = view(host, shown.part) {
        crate::swift_ui::update(&view, shown.body.get())
    } else {
        EARLY.with_borrow_mut(|early| early.insert((host.clone(), shown.part), shown));
        true
    }
}

/// What is so of the connection with `host`, in all its views.
pub(crate) fn show_connection(host: &HostId, state: State) {
    STATES.with_borrow_mut(|states| states.insert(host.clone(), state));
    let of_host =
        |((of, _), view): (&(HostId, Part), &SwiftView)| (of == host).then(|| view.view.clone());
    let views: Vec<_> = VIEWS.with_borrow(|views| views.iter().filter_map(of_host).collect());
    for view in views {
        crate::swift_ui::show_connection(&view, state);
    }
}

/// Why the last thing that the user did at `host` does not come about.
pub(crate) fn show_not_done(host: &HostId, words: Option<&str>) {
    if let Some(chat) = chat(host) {
        crate::swift_ui::show_not_done(&chat, words);
    }
}

/// Whether macOS lets no notifications of the app through.
pub(crate) fn set_notifications_blocked(on: bool) {
    crate::swift_ui::set_notifications_blocked(on);
}

/// Shows what the user is writing in the place of what they had there. Returns `false` if that is not
/// possible now, as while an input method composes a text. The insertion point goes after what is new
/// if the user `goes_on` there.
pub(crate) fn show_draft(host: &HostId, session: &str, writing: Writing, goes_on: bool) -> bool {
    let part = match writing {
        Writing::Comment { .. } => Part::Changes,
        Writing::Reply { .. } => Part::Pull,
        _ => Part::Chat,
    };
    view(host, part)
        .is_some_and(|view| crate::swift_ui::show_draft(&view, session, writing, goes_on))
}

/// What the user can do about approvals now. Returns `false` if there is no chat yet.
pub(crate) fn show_guard(host: &HostId, state: &GuardState) -> bool {
    chat(host).is_some_and(|chat| crate::swift_ui::show_guard(&chat, state))
}

/// Scrolls the chat to what waits for the user. The keyboard goes to a question, never to an approval.
pub(crate) fn show_waiting(host: &HostId) {
    if let Some(chat) = chat(host) {
        crate::swift_ui::show_waiting(chat);
    }
}

/// Takes the keyboard to the question that the keys are about.
pub(crate) fn show_question(host: &HostId) {
    if let Some(chat) = chat(host) {
        crate::swift_ui::show_question(chat);
    }
}

/// Opens the choices of how much the agent thinks.
pub(crate) fn choose_effort(host: &HostId) {
    if let Some(chat) = chat(host) {
        crate::swift_ui::choose_effort(chat);
    }
}

/// Looks for a text in the shell that the user works in, else in the conversation of the chat of
/// `host`.
pub(crate) fn find(host: &HostId, step: Finding) {
    if crate::shells::find(step) {
        return;
    }
    if let Some(chat) = chat(host) {
        crate::swift_ui::find(chat, step);
    }
}

/// Makes the views of the window for `host` once there is something to show in each, which send what
/// the user does to `perform`; the caller puts them into it.
pub(crate) fn make(host: &HostId, perform: fn(&HostId, Action)) -> Option<Views> {
    let is_ready = EARLY.with_borrow(|early| {
        let mut parts = WINDOW.iter();
        parts.all(|part| early.contains_key(&(host.clone(), *part)))
    });
    if !is_ready {
        return None;
    }
    let [sidebar, chat, changes, terminal, errands, pull] =
        WINDOW.map(|part| make_part(host, part, perform));
    Some(Views {
        sidebar: sidebar?,
        chat: chat?,
        beside: vec![
            (SidePanel::Changes, changes?),
            (SidePanel::Errand, errands?),
            (SidePanel::Pull, pull?),
        ],
        terminal: terminal?,
    })
}

/// Makes the content of the settings window, once there is something to show in it.
pub(crate) fn make_settings(perform: fn(&HostId, Action)) -> Option<Retained<NSView>> {
    make_part(&HostId::Own, Part::Settings, perform)
}

/// Shows the report of a problem. Returns `false` if it has no view yet.
pub(crate) fn show_report(report: &ReportSnapshot) -> bool {
    let view = REPORT.with_borrow(|shown| Some(shown.as_ref()?.view.clone()));
    view.is_some_and(|view| crate::swift_ui::show_report(&view, report))
}

/// Makes the content of the window with the report of a problem.
pub(crate) fn make_report(
    report: &ReportSnapshot,
    perform: fn(&HostId, Action),
) -> Option<Retained<NSView>> {
    let view = SwiftView::of_report(report, move |action| perform(&HostId::Own, action))?;
    let content = view.view.clone();
    REPORT.set(Some(view));
    Some(content)
}

fn make_part(host: &HostId, part: Part, perform: fn(&HostId, Action)) -> Option<Retained<NSView>> {
    let key = (host.clone(), part);
    let first = EARLY.with_borrow_mut(|early| early.remove(&key))?;
    let on = host.clone();
    let run = move |action| perform(&on, action);
    let view = SwiftView::new(host.clone(), part, first.body.get(), run)?;
    let content = view.view.clone();
    if let Some(state) = STATES.with_borrow(|states| states.get(host).copied()) {
        crate::swift_ui::show_connection(&content, state);
    }
    VIEWS.with_borrow_mut(|views| views.insert(key, view));
    Some(content)
}
