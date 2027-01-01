// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Whether the host goes on without a window, as the user lets other machines connect. That is so for
//! as long as they want a keeper ([`registration`]).

use std::cell::Cell;
use std::path::Path;
use std::time::{Duration, Instant};

use redshift_core::log;
use redshift_os::process::own_program;
use redshift_os::{after, soon};
use redshift_protocol::marks;

use crate::registration::Standing;
use crate::{controller, registration, remote_login, serve};
use redshift_protocol::contract::{Sharing, SharingState};

/// Seconds between looks at what may change outside of the host.
const LOOK: f64 = 60.0;
/// An update takes the app away for a moment.
const GONE: Duration = Duration::from_secs(600);

thread_local! {
    static IS_ON: Cell<bool> = const { Cell::new(false) };
    static STATE: Cell<State> = const { Cell::new(State::Ready) };
    /// The number of the work on another thread that was begun last. Only what comes of that counts.
    static WORK: Cell<u64> = const { Cell::new(0) };
    static UNDERWAY: Cell<Option<Work>> = const { Cell::new(None) };
    static LOOKS: Cell<bool> = const { Cell::new(false) };
    /// Since when the app is not in its place.
    static GONE_SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The app whose window came last.
    static WINDOW: Cell<Option<i32>> = const { Cell::new(None) };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// There is nothing to tell.
    Ready,
    Preparing,
    NeedsApproval,
    /// It could not be turned on, and is off.
    Failed,
    /// It could not be turned off, and is still on.
    Kept,
    /// It is on, but macOS does not start the host at login.
    Missing,
}

/// What another thread does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    TurnOn,
    TurnOff,
    Renew,
    Look,
}

pub(crate) fn is_on() -> bool {
    IS_ON.get()
}

/// For the settings, which have it only in debug builds.
pub(crate) fn item() -> Option<Sharing> {
    cfg!(debug_assertions).then(|| Sharing {
        on: is_on(),
        state: match STATE.get() {
            State::Ready => SharingState::Ready,
            State::Preparing => SharingState::Preparing,
            State::NeedsApproval => SharingState::NeedsApproval,
            State::Failed => SharingState::Failed,
            State::Kept => SharingState::Kept,
            State::Missing => SharingState::Missing,
        },
        fingerprint: remote_login::fingerprint(),
    })
}

/// For a host that starts. It goes on meanwhile.
pub(crate) fn start() {
    if marks::is_shared() {
        renew();
    }
}

/// As the user wants it. It counts at once, and is taken back if that fails.
pub(crate) fn set(on: bool) {
    if !cfg!(debug_assertions) {
        return;
    }
    settle(on, if on { State::Preparing } else { State::Ready });
    apart(if on { Work::TurnOn } else { Work::TurnOff });
}

/// For a command. What is tried already is not begun anew, however many ask.
pub(crate) fn turn_on() {
    if !matches!(UNDERWAY.get(), Some(Work::TurnOn | Work::Renew)) {
        set(true);
    }
}

/// Whether it is not known yet what comes of the last change.
pub(crate) fn is_at_work() -> bool {
    UNDERWAY.get().is_some()
}

/// Whether the host stays though nobody has a window.
pub(crate) fn holds() -> bool {
    // What is noted may be about to change.
    if !is_at_work() {
        let on = marks::is_shared();
        if on != is_on() {
            settle(on, State::Ready);
        }
    }
    is_on()
}

/// The user may come from the settings of macOS.
pub(crate) fn settings_shown() {
    if !is_at_work() && holds() {
        apart(Work::Look);
    }
}

/// The app with the process `pid` has the window. What failed is tried again once for each app, but
/// not when it only connects again.
pub(crate) fn window_came(pid: i32) {
    if WINDOW.replace(Some(pid)) != Some(pid) && STATE.get() == State::Missing && holds() {
        renew();
    }
}

fn renew() {
    settle(true, State::Preparing);
    apart(Work::Renew);
}

fn settle(on: bool, state: State) {
    let was_on = IS_ON.replace(on);
    if STATE.replace(state) != state || was_on != on {
        controller::refresh_soon();
    }
    if on {
        look_later();
    } else if was_on {
        soon(serve::let_go_of_far);
        serve::await_screen();
    }
}

/// macOS is asked on another thread. Where the registration stands then counts.
fn apart(work: Work) {
    let number = WORK.get() + 1;
    WORK.set(number);
    UNDERWAY.set(Some(work));
    let started = std::thread::Builder::new()
        .name("registration".into())
        .spawn(move || {
            let done = match work {
                Work::TurnOn => registration::turn_own(true),
                Work::TurnOff => registration::turn_own(false),
                Work::Renew => registration::renew_own(),
                Work::Look => registration::follow_own(),
            };
            let failed = done.inspect_err(|error| complain(error)).is_err();
            let standing = registration::own_standing().inspect_err(|error| complain(error));
            soon(move || worked(number, work, failed, standing.ok()));
        });
    if let Err(error) = started {
        complain(&error.to_string());
        worked(number, work, true, None);
    }
}

fn complain(error: &str) {
    log::could_not_for("register the keeper", error);
}

fn worked(number: u64, work: Work, failed: bool, standing: Option<Standing>) {
    if WORK.get() != number {
        return;
    }
    UNDERWAY.set(None);
    let standing = standing.unwrap_or_else(|| {
        if marks::is_shared() {
            Standing::Missing
        } else {
            Standing::Off
        }
    });
    let (on, state) = outcome(STATE.get(), work, failed, standing);
    settle(on, state);
}

/// Whether it is on and what to tell, after `work` that began in `state`. What the user has to know
/// for it to work goes before what could not be done.
fn outcome(state: State, work: Work, failed: bool, standing: Standing) -> (bool, State) {
    match standing {
        Standing::Off if failed && work == Work::TurnOn => (false, State::Failed),
        Standing::Off => (false, State::Ready),
        Standing::Missing => (true, State::Missing),
        Standing::NeedsApproval => (true, State::NeedsApproval),
        Standing::Done if failed && work == Work::TurnOff => (true, State::Kept),
        // It is told until the user tries again.
        Standing::Done if state == State::Kept && work == Work::Look => (true, State::Kept),
        Standing::Done => (true, State::Ready),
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
    look_later();
    if own_program().is_ok_and(Path::exists) {
        GONE_SINCE.set(None);
        if !is_at_work() {
            apart(Work::Look);
        }
        return;
    }
    let since = GONE_SINCE.get().unwrap_or_else(Instant::now);
    GONE_SINCE.set(Some(since));
    if since.elapsed() >= GONE {
        serve::end_if_unused();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_of_it_is_told() {
        use State::{Failed, Kept, Missing, NeedsApproval, Preparing, Ready};
        use Work::{Look, Renew, TurnOff, TurnOn};
        for (state, work, failed, standing, expected) in [
            (Preparing, TurnOn, false, Standing::Done, (true, Ready)),
            (
                Preparing,
                TurnOn,
                false,
                Standing::NeedsApproval,
                (true, NeedsApproval),
            ),
            (Preparing, TurnOn, true, Standing::Off, (false, Failed)),
            (Ready, TurnOff, false, Standing::Off, (false, Ready)),
            (Ready, TurnOff, true, Standing::Done, (true, Kept)),
            (
                Ready,
                TurnOff,
                true,
                Standing::NeedsApproval,
                (true, NeedsApproval),
            ),
            (Ready, TurnOff, true, Standing::Missing, (true, Missing)),
            // It is not forgotten with the next look, but once something else is to be told.
            (Kept, Look, false, Standing::Done, (true, Kept)),
            (Kept, Look, true, Standing::Done, (true, Kept)),
            (
                Kept,
                Look,
                false,
                Standing::NeedsApproval,
                (true, NeedsApproval),
            ),
            (Kept, Look, false, Standing::Off, (false, Ready)),
            // The permission was given, or taken away.
            (NeedsApproval, Look, false, Standing::Done, (true, Ready)),
            (Ready, Look, false, Standing::Off, (false, Ready)),
            // After an update.
            (Preparing, Renew, true, Standing::Missing, (true, Missing)),
        ] {
            let came = outcome(state, work, failed, standing);
            assert_eq!(came, expected, "{state:?} {work:?} {failed} {standing:?}");
        }
    }
}
