// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the app does for the controller outside of its window's views: dialogs, the browser, the
//! Finder and the Dock.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly as _};
use objc2_app_kit::{
    NSAlertFirstButtonReturn, NSApplication, NSApplicationActivationOptions, NSModalResponseOK,
    NSOpenPanel, NSRequestUserAttentionType, NSRunningApplication, NSWindow, NSWorkspace,
};
use objc2_foundation::{NSArray, NSBundle, NSDefaultRunLoopMode, NSRunLoop, NSString, NSURL};
use redshift_i18n::tr;
use redshift_os::after;
use redshift_protocol::message::{Answer, Choice, Question};
use redshift_protocol::place;
use redshift_screen::app::{App, Event};
use redshift_screen::connection::{self, Agents, Quits, Trouble, Who};
use redshift_screen::dialog::Dialog;
use redshift_screen::wire::Wire;
use redshift_screen::{leaving, quitting};

use crate::cocoa::{ask_text, ask_time, choose, confirm, is_composing, tell, watch_keys};
use crate::run;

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
pub(crate) fn ask(mtm: MainThreadMarker, dialog: &Dialog) -> quitting::Answer {
    let choices: Vec<_> = dialog
        .choices
        .iter()
        .map(|(choice, _)| choice.clone())
        .collect();
    dialog.answer(choose(mtm, &dialog.title, &dialog.message, "", &choices))
}

/// Asks whether to try again without a connection. Else the app quits: it has nothing to show.
pub(crate) fn explain(trouble: Trouble) {
    after(0.0, move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        if run::with(App::quits) == Quits::Ends {
            return quit();
        }
        let message = match trouble {
            Trouble::Other { program, agents } => return offer_to_replace(mtm, program, agents),
            Trouble::Stranger => Some(tr!("host-stranger-message")),
            Trouble::NoHost => None,
            Trouble::Stuck => {
                run::pid(Who::Last).map(|pid| tr!("host-stuck-message", pid = pid.to_string()))
            }
            Trouble::OtherStuck(who) => {
                run::pid(who).map(|pid| tr!("host-other-stuck-message", pid = pid.to_string()))
            }
        };
        let message = message.unwrap_or_else(|| tr!("host-missing-message"));
        let choices = [tr!("host-retry"), tr!("dialog-quit-button")].map(Choice::Safe);
        if choose(mtm, &tr!("host-missing-title"), &message, "", &choices) == 0 {
            run::connect();
        } else {
            quit();
        }
    });
}

fn quit() {
    run::tell(Event::Leaving(leaving::Event::Leaves));
}

/// Asks whether to end a host that does not answer.
pub(crate) fn ask_about_silence(mtm: MainThreadMarker, is_shared: bool) {
    let mut message = tr!("host-silent-message");
    if is_shared {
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
    // If it answered meanwhile, nothing comes of this.
    run::tell(Event::Connection(if answer == 1 {
        connection::Event::Restarts(run::own_host())
    } else {
        connection::Event::Waits
    }));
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
    watch_keys(|_| LAST_KEY.set(Some(Instant::now())));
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

/// Another host has the data. It may be at work, so it is only ended if the user says so twice.
fn offer_to_replace(mtm: MainThreadMarker, program: PathBuf, agents: Agents) {
    // The app that it is from.
    let bundle = program.ancestors().find(|folder| {
        let extension = folder.extension();
        extension.is_some_and(|extension| extension == "app")
    });
    let shown = bundle.unwrap_or(&program).display().to_string();
    let message = tr!("host-other-message", program = shown);
    let choices = [
        Choice::Safe(tr!("host-retry")),
        Choice::Destructive(tr!("host-other-end")),
        Choice::Safe(tr!("dialog-quit-button")),
    ];
    match choose(mtm, &tr!("host-other-title"), &message, "", &choices) {
        0 => run::connect(),
        1 => {
            // One that cannot say how many work is told of by how many run.
            let count = match agents {
                Agents::Working(count) => count,
                Agents::Running => Wire::running_agents(),
            };
            let message = match agents {
                _ if count == 0 => tr!("host-other-idle"),
                Agents::Working(_) => tr!("host-other-working", count = count),
                Agents::Running => tr!("host-other-running", count = count),
            };
            let button = tr!("host-other-end-button");
            if confirm(mtm, &tr!("host-other-end-title"), &message, &button) {
                let own = run::own_host();
                run::tell(Event::Connection(connection::Event::Replaces(own)));
            } else {
                explain(Trouble::Other { program, agents });
            }
        }
        _ => quit(),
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
    if !redshift_screen::address::can_open(url) {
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
