// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What Redshift does: its state, the sessions and what works in them. It shows nothing itself and
//! relies on no screen; the app sends it what the user does, and is told what to show.
//! What it needs of macOS is in [`redshift_os`].

// For its `eprintln!`, which takes the place of the one of `std`.
#[macro_use]
extern crate redshift_os;

// Before what uses `tr!`.
#[macro_use]
extern crate redshift_i18n;

pub use redshift_os::process::leave_sockets;

mod attach;
pub mod command;
pub mod connect;
pub mod gate;
pub mod keep;
mod profile;
pub mod registration;
pub mod relay;
pub mod serve;
mod sharing;

mod admit;
mod agent;
mod bots;
mod changes;
mod check;
mod checks;
mod controller;
mod display;
mod exchange;
mod github;
mod input;
mod leftovers;
mod line;
mod login_path;
mod memory;
mod operation;
mod places;
mod process;
mod publish;
mod remote_login;
mod rewind;
mod shell;
mod shells;
mod snapshot;
mod watch;
mod work;
