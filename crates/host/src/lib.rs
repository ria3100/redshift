// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What Redshift does: its state, the sessions and what works in them. It shows nothing itself and
//! relies on no screen; the app sends it what the user does, and is told what to show.
//! What it needs of macOS is in [`macos`].

/// As the one of `std`, but goes on if nobody takes what is logged any more: the host outlives the
/// app, and the terminal that this may be from.
macro_rules! eprintln {
    ($($argument:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($argument)*);
    }};
}

// Before what uses `tr!`.
#[macro_use]
pub mod i18n;

/// Makes this program the host.
pub const HOST_ARGUMENT: &str = "--host";

/// After [`HOST_ARGUMENT`]: the keeper started it, not the user.
pub(crate) const KEPT_ARGUMENT: &str = "--kept";

/// Makes this program the keeper ([`keep`]).
pub const KEEP_ARGUMENT: &str = "--keep";

/// Makes this program a command about the host ([`command`]).
pub const COMMAND_ARGUMENT: &str = "host";

pub use macos::process::leave_sockets;

pub mod attach;
pub mod command;
pub mod contract;
pub mod envelope;
pub mod gate;
pub mod keep;
pub mod link;
pub mod macos;
pub mod message;
pub mod profile;
pub mod registration;
pub mod relay;
pub mod serve;
mod sharing;
pub mod socket;

mod agent;
mod bots;
mod changes;
mod check;
mod checks;
mod controller;
#[cfg_attr(not(test), expect(dead_code, reason = "no shell is started yet"))]
mod display;
mod exchange;
mod github;
#[cfg_attr(not(test), expect(dead_code, reason = "no shell is started yet"))]
mod input;
mod leftovers;
#[cfg_attr(not(test), expect(dead_code, reason = "no shell is started yet"))]
mod line;
mod login_path;
mod memory;
mod operation;
mod places;
mod process;
mod publish;
mod rest;
mod rewind;
mod shells;
mod snapshot;
mod update;
mod watch;
mod work;
