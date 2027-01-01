// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the app does for the controller outside of its window's views: dialogs, the browser, the
//! Finder and the Dock.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly as _};
use objc2_app_kit::{
    NSAlertFirstButtonReturn, NSApplication, NSApplicationActivationOptions, NSEvent,
    NSModalResponseOK, NSOpenPanel, NSRequestUserAttentionType, NSRunningApplication, NSWindow,
    NSWorkspace,
};
use objc2_foundation::{NSArray, NSBundle, NSDefaultRunLoopMode, NSRunLoop, NSString, NSURL};
use redshift_i18n::tr;
use redshift_os::after;
use redshift_protocol::contract::Action;
use redshift_protocol::message::{Answer, Question};
use redshift_protocol::place;
use redshift_screen::about_host;
use redshift_screen::app::Event;
use redshift_screen::dialog::Dialog;
use redshift_screen::hosts::HostId;
use redshift_screen::log;
use redshift_screen::put_away::{KeysAt, Pressed};

use crate::app::{main_window, perform};
use crate::cocoa::{
    ask_text, ask_time, choose, confirm, has_typed, is_composing, tell, watch_keys,
};
use crate::shortcuts::{is_escape, is_undo};
use crate::{run, shells};

/// Seconds that another app has to end by itself.
const OLDER_WAIT: f64 = 5.0;

thread_local! {
    static IS_WATCHED: Cell<bool> = const { Cell::new(false) };
    /// When the user pressed a key in the app.
    static LAST_KEY: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The alert about a host that does not answer, while it is open.
    static SILENCE: RefCell<Option<Retained<NSWindow>>> = const { RefCell::new(None) };
}

/// Returns what the choice of the user stands for.
pub(crate) fn ask<A: Copy>(mtm: MainThreadMarker, dialog: &Dialog<A>) -> A {
    let choices: Vec<_> = dialog
        .choices
        .iter()
        .map(|(choice, _)| choice.clone())
        .collect();
    dialog.answer(choose(mtm, &dialog.title, &dialog.message, "", &choices))
}

/// As [`ask`], about the host.
pub(crate) fn ask_about_host(
    mtm: MainThreadMarker,
    question: &about_host::Question,
    facts: about_host::Facts,
) -> about_host::Answer {
    let dialog = question.dialog(facts);
    if !matches!(question, about_host::Question::Silence { .. }) {
        return ask(mtm, &dialog);
    }
    after(0.0, move || {
        SILENCE.set(NSApplication::sharedApplication(mtm).modalWindow());
    });
    let answer = ask(mtm, &dialog);
    SILENCE.take();
    answer
}

/// The host answered.
pub(crate) fn end_asking_about_silence() {
    let Some(alert) = SILENCE.with_borrow(Clone::clone) else {
        return;
    };
    let app = NSApplication::sharedApplication(alert.mtm());
    // Another dialog may be over it. Then it is ended with a later answer.
    if app.modalWindow().as_ref() == Some(&alert) {
        app.stopModalWithCode(NSAlertFirstButtonReturn);
    }
}

/// Notes when the user presses keys in the app, and tells of them.
pub(crate) fn watch_typing(mtm: MainThreadMarker) {
    watch_keys(move |key| {
        LAST_KEY.set(Some(Instant::now()));
        let at = keys_at(mtm, key);
        run::tell(Event::Pressed(Pressed {
            is_undo: is_undo(key),
            at,
        }));
        let takes_it = is_escape(key) && run::with(|app| app.takes_escape(at));
        if takes_it {
            perform(&HostId::Own, Action::LeavePicked);
        }
        takes_it
    });
}

fn keys_at(mtm: MainThreadMarker, key: &NSEvent) -> KeysAt {
    let window = key.window(mtm);
    let Some(window) = window.filter(|it| main_window().as_ref() == Some(it)) else {
        return KeysAt::Elsewhere;
    };
    if is_composing(&window) {
        KeysAt::Composing
    } else if shells::has_focus() {
        KeysAt::Shell
    } else {
        KeysAt::Window
    }
}

/// When the user pressed a key in the app.
pub(crate) fn typed_at() -> Option<Instant> {
    LAST_KEY.get()
}

/// Whether the user is in a dialog, a sheet or a menu, or in the middle of a word.
pub(crate) fn is_busy(mtm: MainThreadMarker) -> bool {
    let app = NSApplication::sharedApplication(mtm);
    let windows = app.windows();
    let has_sheet = || {
        windows
            .iter()
            .any(|window| window.attachedSheet().is_some())
    };
    let is_composing = || windows.iter().any(|window| is_composing(&window));
    // SAFETY: A constant of Foundation.
    let usual = unsafe { NSDefaultRunLoopMode };
    NSRunLoop::currentRunLoop().currentMode().as_deref() != Some(usual)
        || app.modalWindow().is_some()
        || has_sheet()
        || is_composing()
}

/// Whether the user typed something in a sheet or a dialog that quitting would lose. What they write to
/// an agent is with the host.
pub(crate) fn has_unsaved_text(mtm: MainThreadMarker) -> bool {
    let windows = NSApplication::sharedApplication(mtm).windows();
    let mut sheets = windows.iter().filter_map(|window| window.attachedSheet());
    sheets.any(|sheet| is_composing(&sheet)) || has_typed() || crate::swift_ui::has_unsaved_text()
}

/// Tells the user once if an app without a host has the same data: it does not know of the lock, and
/// both would write. Ending it is up to them.
pub(crate) fn watch_for_older() {
    if !place::is_usual() || IS_WATCHED.replace(true) {
        return;
    }
    // One that is opened at the same time finds this one and ends.
    after(OLDER_WAIT, || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(id) = NSBundle::mainBundle().bundleIdentifier() else {
            return;
        };
        let own = NSRunningApplication::currentApplication().processIdentifier();
        let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&id);
        if apps.iter().any(|app| app.processIdentifier() != own) {
            tell(mtm, &tr!("host-older-title"), &tr!("host-older-message"));
        }
    });
}

/// Another app shows the same data already. The user may have meant that.
pub(crate) fn bring_forward(pid: i32) {
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        app.activateWithOptions(NSApplicationActivationOptions::empty());
    }
}

pub(crate) fn answer_to(mtm: MainThreadMarker, question: &Question) -> Answer {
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
        } => Answer::Chosen {
            index: choose(mtm, title, message, output, choices),
        },
        Question::Time {
            title,
            button,
            first,
            suggested,
        } => ask_time(mtm, title, button, *first, *suggested)
            .map_or(Answer::Cancelled, |seconds| Answer::Time { seconds }),
        Question::Text {
            title,
            message,
            label,
            text,
            button,
        } => ask_text(mtm, title, message, label, text, button)
            .map_or(Answer::Cancelled, |text| Answer::Text { text }),
        Question::Unknown => {
            let message = tr!("host-question-unknown-message");
            tell(mtm, &tr!("host-question-unknown-title"), &message);
            Answer::Cancelled
        }
        Question::Files => {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseDirectories(true);
            panel.setAllowsMultipleSelection(true);
            panel.setPrompt(Some(&NSString::from_str(&tr!("attach-choose-button"))));
            paths_of(&panel)
        }
        Question::Folder { message, button } => {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(false);
            panel.setCanChooseDirectories(true);
            panel.setCanCreateDirectories(true);
            panel.setPrompt(Some(&NSString::from_str(button)));
            panel.setMessage(Some(&NSString::from_str(message)));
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
    Answer::Paths {
        paths: paths.collect(),
    }
}

/// Opens a page or a mail. The address can be from what others wrote.
pub(crate) fn open_url(url: &str) {
    if !redshift_screen::address::can_open(url) {
        log::could_not_for("open an address", format_args!("{url:?}"));
    } else if crate::debug::reads_actions() {
        eprintln!("redshift: opened: {url}");
    } else {
        open_own(url);
    }
}

/// Opens what only the app itself chose.
pub(crate) fn open_own(url: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

/// Opens it in the Finder.
pub(crate) fn open_folder(path: &Path) {
    if crate::debug::reads_actions() {
        eprintln!("redshift: opened: {}", path.display());
        return;
    }
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    if !NSWorkspace::sharedWorkspace().openURL(&url) {
        log::could_not_for("open a folder", path.display());
    }
}

pub(crate) fn reveal(path: &str) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    NSWorkspace::sharedWorkspace()
        .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
}

/// The one place that writes to the clipboard. A build that is run by actions leaves the user's alone.
pub(crate) fn copy(text: &str) {
    if crate::debug::reads_actions() {
        eprintln!("redshift: copied: {text}");
        return;
    }
    crate::cocoa::copy(text);
}

/// Bounces the Dock icon once, if another app is in front.
pub(crate) fn call_user() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm)
            .requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
    }
}
