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
    static VIEWS: RefCell<HashMap<Part, SwiftView>> = RefCell::default();
    /// What came for parts that have no view yet.
    static EARLY: RefCell<HashMap<Part, Shown>> = RefCell::default();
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

/// Shows something else in a part. If that has no view yet, it is kept for it. Returns whether it
/// could be read.
pub(crate) fn show(shown: Shown) -> bool {
    if shown.part == Part::Unknown {
        return true;
    }
    if shown.part == Part::Icons {
        return crate::swift_ui::show_icons(shown.body.get());
    }
    let view = VIEWS.with_borrow(|views| Some(views.get(&shown.part)?.view.clone()));
    if let Some(view) = view {
        crate::swift_ui::update(&view, shown.body.get())
    } else {
        EARLY.with_borrow_mut(|early| early.insert(shown.part, shown));
        true
    }
}

pub(crate) fn show_connection(state: State) {
    crate::swift_ui::show_connection(state);
}

/// Whether macOS lets no notifications of the app through.
pub(crate) fn set_notifications_blocked(on: bool) {
    crate::swift_ui::set_notifications_blocked(on);
}

/// Shows what the user is writing in the place of what they had there. Returns `false` if that is not
/// possible now, as while an input method composes a text. The insertion point goes after what is new
/// if the user `goes_on` there.
pub(crate) fn show_draft(session: &str, writing: Writing, goes_on: bool) -> bool {
    let part = match writing {
        Writing::Comment { .. } => Part::Changes,
        Writing::Reply { .. } => Part::Pull,
        _ => Part::Chat,
    };
    let view = VIEWS.with_borrow(|views| Some(views.get(&part)?.view.clone()));
    view.is_some_and(|view| crate::swift_ui::show_draft(&view, session, writing, goes_on))
}

/// What the user can do about approvals now. Returns `false` if there is no chat yet.
pub(crate) fn show_guard(state: &GuardState) -> bool {
    let chat = VIEWS.with_borrow(|views| Some(views.get(&Part::Chat)?.view.clone()));
    chat.is_some_and(|chat| crate::swift_ui::show_guard(&chat, state))
}

/// Scrolls the chat to what waits for the user. The keyboard goes to a question, never to an approval.
pub(crate) fn show_waiting() {
    if let Some(chat) = VIEWS.with_borrow(|views| Some(views.get(&Part::Chat)?.view.clone())) {
        crate::swift_ui::show_waiting(chat);
    }
}

/// Takes the keyboard to the question that the keys are about.
pub(crate) fn show_question() {
    if let Some(chat) = VIEWS.with_borrow(|views| Some(views.get(&Part::Chat)?.view.clone())) {
        crate::swift_ui::show_question(chat);
    }
}

/// Opens the choices of how much the agent thinks.
pub(crate) fn choose_effort() {
    if let Some(chat) = VIEWS.with_borrow(|views| Some(views.get(&Part::Chat)?.view.clone())) {
        crate::swift_ui::choose_effort(chat);
    }
}

/// Looks for a text in the shell that the user works in, else in the conversation of the chat.
pub(crate) fn find(step: Finding) {
    if crate::shells::find(step) {
        return;
    }
    if let Some(chat) = VIEWS.with_borrow(|views| Some(views.get(&Part::Chat)?.view.clone())) {
        crate::swift_ui::find(chat, step);
    }
}

/// Makes the views of the window once there is something to show in each, which send what the user
/// does to `perform`; the caller puts them into it.
pub(crate) fn make(perform: fn(Action)) -> Option<Views> {
    let is_ready = EARLY.with_borrow(|early| WINDOW.iter().all(|part| early.contains_key(part)));
    if !is_ready {
        return None;
    }
    let [sidebar, chat, changes, terminal, errands, pull] =
        WINDOW.map(|part| make_part(part, perform));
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
pub(crate) fn make_settings(perform: fn(Action)) -> Option<Retained<NSView>> {
    make_part(Part::Settings, perform)
}

/// Shows the report of a problem. Returns `false` if it has no view yet.
pub(crate) fn show_report(report: &ReportSnapshot) -> bool {
    let view = REPORT.with_borrow(|shown| Some(shown.as_ref()?.view.clone()));
    view.is_some_and(|view| crate::swift_ui::show_report(&view, report))
}

/// Makes the content of the window with the report of a problem.
pub(crate) fn make_report(
    report: &ReportSnapshot,
    perform: fn(Action),
) -> Option<Retained<NSView>> {
    let view = SwiftView::of_report(report, perform)?;
    let content = view.view.clone();
    REPORT.set(Some(view));
    Some(content)
}

fn make_part(part: Part, perform: fn(Action)) -> Option<Retained<NSView>> {
    let first = EARLY.with_borrow_mut(|early| early.remove(&part))?;
    let view = SwiftView::new(part, first.body.get(), perform)?;
    let content = view.view.clone();
    VIEWS.with_borrow_mut(|views| views.insert(part, view));
    Some(content)
}
