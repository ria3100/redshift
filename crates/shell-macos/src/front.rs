// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the app does for the controller outside of its window's views: dialogs, the browser, the
//! Finder and the Dock.

use std::cell::RefCell;

use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSModalResponseOK, NSOpenPanel, NSRequestUserAttentionType, NSWorkspace,
};
use objc2_foundation::{NSArray, NSString, NSURL};
use redshift_host::macos::after;
use redshift_host::message::{Answer, FromScreen, Question};
use redshift_host::tr;

use crate::cocoa::{ask_time, choose, confirm, tell};
use crate::{app, link};

thread_local! {
    /// The ID of the question whose dialog opens or is open.
    static ASKED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Opens a dialog in a turn of the run loop of its own: what the host sends still arrives while it
/// is open, and that can be the same question again.
pub(crate) fn ask(id: String, question: Question) {
    if ASKED.with_borrow(|asked| asked.as_ref() == Some(&id)) {
        return;
    }
    ASKED.set(Some(id.clone()));
    after(0.0, move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let message = if app::is_quitting() {
            FromScreen::Unasked(id)
        } else {
            let answer = answer_to(mtm, &question);
            FromScreen::Answered { id, answer }
        };
        ASKED.take();
        link::send(message);
    });
}

fn answer_to(mtm: MainThreadMarker, question: &Question) -> Answer {
    match question {
        Question::Notice { title, message } => {
            tell(mtm, title, message);
            Answer::Cancelled
        }
        Question::Confirm {
            title,
            message,
            button,
        } => {
            if confirm(mtm, title, message, button) {
                Answer::Confirmed
            } else {
                Answer::Cancelled
            }
        }
        Question::Choose {
            title,
            message,
            output,
            choices,
        } => Answer::Chosen(choose(mtm, title, message, output, choices)),
        Question::Time {
            title,
            button,
            first,
            suggested,
        } => {
            ask_time(mtm, title, button, *first, *suggested).map_or(Answer::Cancelled, Answer::Time)
        }
        Question::Files => {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseDirectories(true);
            panel.setAllowsMultipleSelection(true);
            panel.setPrompt(Some(&NSString::from_str(&tr!("attach-choose-button"))));
            paths_of(&panel)
        }
        Question::Folder => {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(false);
            panel.setCanChooseDirectories(true);
            panel.setCanCreateDirectories(true);
            panel.setPrompt(Some(&NSString::from_str(&tr!("dialog-add-project-button"))));
            panel.setMessage(Some(&NSString::from_str(&tr!(
                "dialog-add-project-message"
            ))));
            paths_of(&panel)
        }
    }
}

/// What the user chooses in the panel.
fn paths_of(panel: &NSOpenPanel) -> Answer {
    if panel.runModal() != NSModalResponseOK {
        return Answer::Cancelled;
    }
    let urls = panel.URLs();
    let paths = urls.iter().filter_map(|url| Some(url.path()?.to_string()));
    Answer::Paths(paths.collect())
}

pub(crate) fn open_url(url: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

pub(crate) fn reveal(path: &str) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    NSWorkspace::sharedWorkspace()
        .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
}

/// Bounces the Dock icon once, if another app is in front.
pub(crate) fn call_user() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm)
            .requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
    }
}
