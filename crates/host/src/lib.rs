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

use std::ffi::OsString;

use redshift_agent::{GATE_ARGUMENT, RELAY_ARGUMENT};
use redshift_core::log;
pub use redshift_os::process::leave_sockets;
pub use redshift_protocol::arguments::COMMAND_ARGUMENT;
use redshift_protocol::arguments::{CONNECT_ARGUMENT, HOST_ARGUMENT, KEEP_ARGUMENT};

mod attach;
mod command;
mod connect;
mod gate;
mod keep;
mod profile;
mod registration;
mod relay;
mod seek;
mod serve;
mod sharing;

mod admit;
mod agent;
mod bots;
mod carrier;
mod changes;
mod check;
mod checks;
mod context;
mod controller;
mod display;
mod error_log;
mod exchange;
mod github;
mod icon;
mod identity;
mod input;
mod leftovers;
mod line;
mod login_path;
mod lookout;
mod memory;
mod operation;
mod places;
mod process;
mod publish;
mod pull;
mod pulls;
mod quote;
mod remote_login;
mod rewind;
mod shell;
mod shells;
mod snapshot;
mod start;
mod sudden;
mod watch;
mod work;

/// Does what the arguments after the program ask of the host's side, and returns the exit code. `None`
/// if they ask for nothing of it.
pub fn run(arguments: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let mut arguments = arguments.into_iter();
    let first = arguments.next()?;
    if first == RELAY_ARGUMENT {
        if let Some(socket) = arguments.next() {
            relay::carry(socket.as_ref(), arguments.next().as_deref());
        }
        return Some(0);
    }
    if first == HOST_ARGUMENT {
        return Some(code_of(serve::run(), "the host cannot run"));
    }
    if first == KEEP_ARGUMENT {
        return Some(code_of(keep::run(arguments), "the host cannot be kept"));
    }
    if registration::ARGUMENT.is_some_and(|argument| first == argument) {
        return Some(registration::run(arguments.next().as_deref()));
    }
    if first == COMMAND_ARGUMENT {
        return Some(command::run(arguments));
    }
    if first == CONNECT_ARGUMENT {
        return Some(connect::run(
            arguments.next().as_deref(),
            arguments.next().as_deref(),
        ));
    }
    if first == GATE_ARGUMENT {
        let is_answered = arguments
            .next()
            .is_some_and(|socket| gate::ask(socket.as_ref(), arguments.next().as_deref()));
        return Some(i32::from(!is_answered));
    }
    None
}

fn code_of(result: std::io::Result<()>, failure: &str) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("redshift: {failure}: {error}");
            log::finish(log::Entry::Failed {
                fault: (&error).into(),
            });
            1
        }
    }
}
