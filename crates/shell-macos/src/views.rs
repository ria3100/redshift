// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The SwiftUI views of the window and the settings, and what they show.

use std::cell::RefCell;
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2_app_kit::NSView;
use redshift_host::contract::{Action, SidePanel};
use redshift_host::message::{Part, Shown};

use crate::swift_ui::SwiftView;

/// The parts of the window.
const WINDOW: [Part; 5] = [
    Part::Sidebar,
    Part::Chat,
    Part::Changes,
    Part::Output,
    Part::Errands,
];

thread_local! {
    static VIEWS: RefCell<HashMap<Part, SwiftView>> = RefCell::default();
    /// What came for parts that have no view yet.
    static EARLY: RefCell<HashMap<Part, Shown>> = RefCell::default();
}

/// The views of the window's columns, from the left.
pub(crate) struct Columns {
    pub(crate) sidebar: Retained<NSView>,
    pub(crate) chat: Retained<NSView>,
    /// Those that share the last one.
    pub(crate) beside: Vec<(SidePanel, Retained<NSView>)>,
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

/// Makes the views of the window once there is something to show in each, which send what the user
/// does to `perform`; the caller puts them into it.
pub(crate) fn make(perform: fn(Action)) -> Option<Columns> {
    let is_ready = EARLY.with_borrow(|early| WINDOW.iter().all(|part| early.contains_key(part)));
    if !is_ready {
        return None;
    }
    let [sidebar, chat, changes, output, errands] = WINDOW.map(|part| make_part(part, perform));
    Some(Columns {
        sidebar: sidebar?,
        chat: chat?,
        beside: vec![
            (SidePanel::Changes, changes?),
            (SidePanel::Output, output?),
            (SidePanel::Errand, errands?),
        ],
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
