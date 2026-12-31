// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Whether the host goes on without a window, as the user lets other machines connect. That is so for
//! as long as they want a keeper ([`registration`]).

use std::cell::Cell;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::macos::process::own_program;
use crate::macos::{after, soon};
use crate::{controller, registration, serve};

/// Seconds between looks at what may change outside of the host.
const LOOK: f64 = 60.0;
/// An update takes the app away for a moment.
const GONE: Duration = Duration::from_secs(600);

thread_local! {
    static IS_ON: Cell<bool> = const { Cell::new(false) };
    static LOOKS: Cell<bool> = const { Cell::new(false) };
    /// Since when the app is not in its place.
    static GONE_SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub(crate) fn is_on() -> bool {
    IS_ON.get()
}

/// For a host that starts. It goes on meanwhile.
pub(crate) fn start() {
    if registration::is_wanted() {
        IS_ON.set(true);
        apart(registration::renew_own);
        look_later();
    }
}

/// As the user wants it. It counts at once, and is taken back if that fails.
pub(crate) fn set(on: bool) {
    if !cfg!(debug_assertions) {
        return;
    }
    settle(on);
    apart(move || registration::turn_own(on));
}

/// Whether the host stays though nobody has a window.
pub(crate) fn holds() -> bool {
    settle(registration::is_wanted());
    is_on()
}

fn settle(on: bool) {
    if IS_ON.replace(on) != on {
        controller::refresh_soon();
        if !on {
            serve::await_screen();
        }
    }
    if on {
        look_later();
    }
}

/// macOS is asked on another thread. What is noted then counts.
fn apart(work: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let started = std::thread::Builder::new()
        .name("registration".into())
        .spawn(move || {
            if let Err(error) = work() {
                eprintln!("redshift: the registration of the keeper: {error}");
            }
            soon(|| settle(registration::is_wanted()));
        });
    if let Err(error) = started {
        eprintln!("redshift: the registration of the keeper: {error}");
    }
}

fn look_later() {
    if !LOOKS.replace(true) {
        after(LOOK, || {
            LOOKS.set(false);
            look();
        });
    }
}

fn look() {
    if !holds() {
        return;
    }
    if own_program().is_ok_and(Path::exists) {
        GONE_SINCE.set(None);
        apart(registration::follow_own);
        return;
    }
    let since = GONE_SINCE.get().unwrap_or_else(Instant::now);
    GONE_SINCE.set(Some(since));
    if since.elapsed() >= GONE {
        serve::end_if_unused();
    }
}
