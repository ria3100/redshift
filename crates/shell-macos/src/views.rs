// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The SwiftUI views of the window and the settings, and what they show.

use std::cell::RefCell;
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2_app_kit::NSView;
use redshift_host::contract::{Action, Insertion, SidePanel, WrittenComment};
use redshift_host::message::{Part, Shown};

use crate::link::Silence;
use crate::swift_ui::SwiftView;

/// The parts of the window.
const WINDOW: [Part; 5] = [
    Part::Sidebar,
    Part::Chat,
    Part::Changes,
    Part::Terminal,
    Part::Errands,
];

thread_local! {
    static VIEWS: RefCell<HashMap<Part, SwiftView>> = RefCell::default();
    /// What came for parts that have no view yet.
    static EARLY: RefCell<HashMap<Part, Shown>> = RefCell::default();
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
    let view = VIEWS.with_borrow(|views| Some(views.get(&shown.part)?.view.clone()));
    if let Some(view) = view {
        crate::swift_ui::update(&view, shown.body.get())
    } else {
        EARLY.with_borrow_mut(|early| early.insert(shown.part, shown));
        true
    }
}

/// Whether what shows can still change, and the user can do something.
pub(crate) fn set_connected(on: bool) {
    crate::swift_ui::set_connected(on);
}

pub(crate) fn set_silence(silence: Silence) {
    crate::swift_ui::set_silence(silence);
}

/// The host is another one, which knows nothing of messages that the user was starting over from:
/// what they wrote for those goes to the drafts of their sessions.
pub(crate) fn let_go_of_redos() {
    on_view(Part::Chat, crate::swift_ui::let_go_of_redos);
}

/// Puts text after what the user is writing.
pub(crate) fn insert(insertion: &Insertion) {
    on_view(Part::Chat, |view| {
        crate::swift_ui::insert(view, insertion, false);
    });
}

/// Puts back what the user wrote, and tells them that it may have arrived.
pub(crate) fn give_back(action: Action) {
    match action {
        Action::Send {
            session,
            text,
            mentions,
        }
        | Action::Queue {
            session,
            text,
            mentions,
        } => {
            let insertion = Insertion {
                session,
                text,
                mentions,
            };
            on_view(Part::Chat, |view| {
                crate::swift_ui::insert(view, &insertion, true);
            });
        }
        comment => on_view(Part::Changes, |view| {
            crate::swift_ui::give_back_comment(view, &comment);
        }),
    }
}

/// Puts back a comment that the user was writing in a window before.
pub(crate) fn insert_comment(comment: &WrittenComment) {
    on_view(Part::Changes, |view| {
        crate::swift_ui::insert_comment(view, comment);
    });
}

/// Has the views send `Action::Leave` with what the user is writing. Returns whether there are any.
pub(crate) fn leave() -> bool {
    let view = |part| VIEWS.with_borrow(|views| Some(views.get(&part)?.view.clone()));
    let Some((chat, changes)) = view(Part::Chat).zip(view(Part::Changes)) else {
        return false;
    };
    crate::swift_ui::leave(&chat, &changes);
    true
}

fn on_view(part: Part, f: impl FnOnce(&NSView)) {
    let view = VIEWS.with_borrow(|views| Some(views.get(&part)?.view.clone()));
    if let Some(view) = view {
        f(&view);
    }
}

/// Makes the views of the window once there is something to show in each, which send what the user
/// does to `perform`; the caller puts them into it.
pub(crate) fn make(perform: fn(Action)) -> Option<Views> {
    let is_ready = EARLY.with_borrow(|early| WINDOW.iter().all(|part| early.contains_key(part)));
    if !is_ready {
        return None;
    }
    let [sidebar, chat, changes, terminal, errands] = WINDOW.map(|part| make_part(part, perform));
    Some(Views {
        sidebar: sidebar?,
        chat: chat?,
        beside: vec![
            (SidePanel::Changes, changes?),
            (SidePanel::Errand, errands?),
        ],
        terminal: terminal?,
    })
}

/// Makes the content of the settings window, once there is something to show in it.
pub(crate) fn make_settings(perform: fn(Action)) -> Option<Retained<NSView>> {
    make_part(Part::Settings, perform)
}

fn make_part(part: Part, perform: fn(Action)) -> Option<Retained<NSView>> {
    let first = EARLY.with_borrow_mut(|early| early.remove(&part))?;
    let view = SwiftView::new(part, first.body.get(), perform)?;
    let content = view.view.clone();
    VIEWS.with_borrow_mut(|views| views.insert(part, view));
    Some(content)
}
