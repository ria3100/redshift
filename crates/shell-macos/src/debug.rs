// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! For checking the app without its window in front: with `REDSHIFT_DEBUG_ACTIONS` set, a debug
//! build stays in the background and runs each line of its standard input as an action of a
//! screen (the JSON of `Action`).

use std::sync::LazyLock;

use redshift_host::contract::Action;
use redshift_host::macos::on_main;
use redshift_host::socket::AS_FAR;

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

/// Whether `REDSHIFT_DEBUG_ACCESSIBILITY` asks to look as with `setting` on (`opaque`, `contrast`).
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
            match serde_json::from_str::<Action>(&line) {
                Ok(action) => on_main(move || crate::app::perform(action)),
                Err(error) => eprintln!("redshift: unreadable action: {error}"),
            }
        }
    });
}
