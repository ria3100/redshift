// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the app does for the controller outside of its window's views: dialogs, the browser, the
//! Finder and the Dock.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly as _};
use objc2_app_kit::{
    NSAlertFirstButtonReturn, NSApplication, NSApplicationActivationOptions, NSModalResponseOK,
    NSOpenPanel, NSRequestUserAttentionType, NSRunningApplication, NSWindow, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSBundle, NSDefaultRunLoopMode, NSProcessInfo, NSRunLoop, NSString, NSURL,
};
use redshift_i18n::tr;
use redshift_os::after;
use redshift_protocol::message::{Answer, Choice, FromScreen, Question};
use redshift_protocol::{marks, place};

use crate::cocoa::{ask_text, ask_time, choose, confirm, is_composing, tell, watch_keys};
use crate::link::{Agents, Other, Trouble};
use crate::{app, link};

/// Seconds that another app has to end by itself.
const OLDER_WAIT: f64 = 5.0;
/// Seconds after a key until the user is not typing any more.
const TYPING: f64 = 1.5;

thread_local! {
    static IS_WATCHED: Cell<bool> = const { Cell::new(false) };
    /// When the user pressed a key in the app, in seconds since the Mac started.
    static LAST_KEY: Cell<Option<f64>> = const { Cell::new(None) };
    /// The ID of the question whose dialog opens or is open.
    static ASKED: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The alert about a host that does not answer, while it is open.
    static SILENCE: RefCell<Option<Retained<NSWindow>>> = const { RefCell::new(None) };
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

/// Asks whether to try again without a connection. Else the app quits: it has nothing to show.
pub(crate) fn explain(trouble: Trouble) {
    after(0.0, move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let message = match trouble {
            Trouble::NoHost => tr!("host-missing-message"),
            Trouble::Stuck => tr!("host-stuck-message"),
            Trouble::Stranger => tr!("host-stranger-message"),
            Trouble::Other(other) => return offer_to_replace(mtm, other),
        };
        let choices = [tr!("host-retry"), tr!("dialog-quit-button")].map(Choice::Safe);
        if !app::is_ending() && choose(mtm, &tr!("host-missing-title"), &message, "", &choices) == 0
        {
            link::connect();
        } else {
            app::quit_without_host();
        }
    });
}

/// As [`ask_about_silence`], but the user did not ask for it: a key that they press for something else
/// would answer it.
pub(crate) fn offer_to_end_silence() {
    if !has_typed() {
        ask_about_silence();
    }
}

/// Asks whether to end a host that does not answer. Does nothing while it would be in the way.
pub(crate) fn ask_about_silence() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if app::is_quitting() || is_busy(mtm) {
        return;
    }
    let mut message = tr!("host-silent-message");
    if marks::is_shared() {
        message = format!("{message}\n\n{}", tr!("host-silent-shared"));
    }
    after(0.0, move || {
        SILENCE.set(NSApplication::sharedApplication(mtm).modalWindow());
    });
    let choices = [
        Choice::Cancel(tr!("host-silent-wait")),
        Choice::Destructive(tr!("host-silent-restart")),
    ];
    let answer = choose(mtm, &tr!("host-silent-title"), &message, "", &choices);
    SILENCE.take();
    if !link::is_silent() || app::is_quitting() {
        return;
    }
    if answer == 1 {
        link::restart();
    } else {
        link::wait_for_answer();
    }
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

/// Notes when the user presses keys in the app.
pub(crate) fn watch_typing() {
    watch_keys(|key| LAST_KEY.set(Some(key.timestamp())));
}

fn has_typed() -> bool {
    let now = NSProcessInfo::processInfo().systemUptime();
    LAST_KEY.get().is_some_and(|last| now - last < TYPING)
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

/// Another host has the data. It may be at work, so it is only ended if the user says so twice.
fn offer_to_replace(mtm: MainThreadMarker, other: Other) {
    if app::is_ending() {
        return app::quit_without_host();
    }
    // The app that it is from.
    let program = other.host.program();
    let bundle = program.ancestors().find(|folder| {
        let extension = folder.extension();
        extension.is_some_and(|extension| extension == "app")
    });
    let program = bundle.unwrap_or(program).display().to_string();
    let message = tr!("host-other-message", program = program);
    let choices = [
        Choice::Safe(tr!("host-retry")),
        Choice::Destructive(tr!("host-other-end")),
        Choice::Safe(tr!("dialog-quit-button")),
    ];
    match choose(mtm, &tr!("host-other-title"), &message, "", &choices) {
        0 => link::connect(),
        1 => {
            let message = match other.agents {
                Agents::Working(0) | Agents::Running(0) => tr!("host-other-idle"),
                Agents::Working(count) => tr!("host-other-working", count = count),
                Agents::Running(count) => tr!("host-other-running", count = count),
            };
            let button = tr!("host-other-end-button");
            if confirm(mtm, &tr!("host-other-end-title"), &message, &button) {
                link::replace(other.host);
            } else {
                explain(Trouble::Other(other));
            }
        }
        _ => app::quit_without_host(),
    }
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
        Question::Text {
            title,
            message,
            label,
            text,
            button,
        } => ask_text(mtm, title, message, label, text, button)
            .map_or(Answer::Cancelled, Answer::Text),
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

/// Opens a page or a mail. The address can be from what others wrote.
pub(crate) fn open_url(url: &str) {
    if !redshift_core::address::can_open(url) {
        eprintln!("redshift: not opened: {url:?}");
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
