// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The SwiftUI views of the window and the settings, and what they show.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2_app_kit::NSView;
use redshift_host::contract::{Action, SidePanel};
use redshift_host::controller::screen::ScreenId;
use redshift_host::controller::to_screen::Snapshot;
use redshift_host::controller::{open_screen, open_settings};

use crate::swift_ui::{
    SwiftView, make_changes_view, make_chat_view, make_errands_view, make_output_view,
    make_settings_view, make_sidebar_view,
};

struct Views {
    sidebar: SwiftView,
    chat: SwiftView,
    changes: SwiftView,
    output: SwiftView,
    errands: SwiftView,
    /// Once they were opened.
    settings: Option<SwiftView>,
}

thread_local! {
    static VIEWS: RefCell<Option<Views>> = const { RefCell::new(None) };
}

/// The views of the window's columns, from the left.
pub(crate) struct Columns {
    pub(crate) sidebar: Retained<NSView>,
    pub(crate) chat: Retained<NSView>,
    /// Those that share the last one.
    pub(crate) beside: Vec<(SidePanel, Retained<NSView>)>,
}

/// Makes the views of the window, which send what the user does to `perform`; the caller puts them
/// into it.
pub(crate) fn make(at: ScreenId, perform: fn(Action)) -> Option<Columns> {
    let first = open_screen(at)?;
    let views = Views {
        sidebar: make_sidebar_view(&first.sidebar, perform)?,
        chat: make_chat_view(&first.chat, perform)?,
        changes: make_changes_view(&first.changes, perform)?,
        output: make_output_view(&first.output, perform)?,
        errands: make_errands_view(&first.errands, perform)?,
        settings: None,
    };
    let columns = Columns {
        sidebar: views.sidebar.view.clone(),
        chat: views.chat.view.clone(),
        beside: vec![
            (SidePanel::Changes, views.changes.view.clone()),
            (SidePanel::Output, views.output.view.clone()),
            (SidePanel::Errand, views.errands.view.clone()),
        ],
    };
    VIEWS.set(Some(views));
    Some(columns)
}

/// Makes the content of the settings window.
pub(crate) fn make_settings(at: ScreenId, perform: fn(Action)) -> Option<Retained<NSView>> {
    let view = make_settings_view(&open_settings(at)?, perform)?;
    let content = view.view.clone();
    VIEWS.with_borrow_mut(|views| views.as_mut()?.settings.replace(view));
    Some(content)
}

/// Shows something else in one of the views.
pub(crate) fn update(snapshot: Snapshot) {
    VIEWS.with_borrow(|views| {
        let Some(views) = views else {
            return;
        };
        match snapshot {
            Snapshot::Sidebar(sidebar) => views.sidebar.update(&*sidebar),
            Snapshot::Chat(chat) => views.chat.update(&*chat),
            Snapshot::Changes(changes) => views.changes.update(&changes),
            Snapshot::Output(output) => views.output.update(&output),
            Snapshot::Errands(errands) => views.errands.update(&errands),
            Snapshot::Settings(settings) => {
                if let Some(view) = &views.settings {
                    view.update(&settings);
                }
            }
        }
    });
}
