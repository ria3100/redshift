// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! For checking the app without its window in front: with `REDSHIFT_DEBUG_ACTIONS` set, a debug
//! build stays in the background and runs each line of its standard input as an action of a
//! screen (the JSON of `Action`). `write` also shows what it writes, as if typed. The line
//! `drafts` prints what the screen has of what the user is writing, `guard` what the user can do
//! about approvals, `show-waiting` scrolls to them, `quit` quits, and `quit when done` does that
//! once the work is done.

use std::sync::LazyLock;

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use redshift_host::contract::{Action, Writing};
use redshift_host::socket::AS_FAR;
use redshift_os::on_main;

use crate::swift_ui::defer_to_swift;

pub(crate) fn reads_actions() -> bool {
    static READS: LazyLock<bool> = LazyLock::new(|| {
        cfg!(debug_assertions) && std::env::var_os("REDSHIFT_DEBUG_ACTIONS").is_some()
    });
    *READS
}

/// Whether this app counts as one on another Mac: the host goes on without it.
pub(crate) fn is_far() -> bool {
    AS_FAR.is_some_and(|far| std::env::args_os().any(|argument| argument == far))
}

/// Whether `REDSHIFT_DEBUG_ACCESSIBILITY` asks to look as with `setting` on (`opaque`, `contrast`),
/// or `silenced`, when macOS lets no notifications through.
pub(crate) fn previews(setting: &str) -> bool {
    static LIST: LazyLock<String> =
        LazyLock::new(|| std::env::var("REDSHIFT_DEBUG_ACCESSIBILITY").unwrap_or_default());
    LIST.split(',').any(|part| part.trim() == setting)
}

pub(crate) fn start() {
    if !reads_actions() {
        return;
    }
    std::thread::spawn(|| {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            match line.as_str() {
                "drafts" => {
                    on_main(|| eprintln!("drafts {}", crate::drafts::debug()));
                    continue;
                }
                "quit when done" => {
                    on_main(crate::app::quit_when_done);
                    continue;
                }
                "guard" => {
                    on_main(|| eprintln!("guard {}", crate::guard::debug()));
                    continue;
                }
                "show-waiting" => {
                    on_main(crate::views::show_waiting);
                    continue;
                }
                "quit" => {
                    on_main(quit);
                    continue;
                }
                _ => {}
            }
            match serde_json::from_str::<Action>(&line) {
                Ok(Action::Write { session, writing }) => on_main(move || write(session, writing)),
                Ok(action) => on_main(move || crate::app::perform(action)),
                Err(error) => eprintln!("redshift: unreadable action: {error}"),
            }
        }
    });
}

fn write(session: String, writing: Writing) {
    defer_to_swift(move || {
        if !crate::views::show_draft(&session, writing.clone()) {
            eprintln!("redshift: the screen could not show that");
        }
        crate::app::perform(Action::Write { session, writing });
    });
}

fn quit() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).terminate(None);
    }
}
