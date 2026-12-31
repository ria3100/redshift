// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Redshift: coding agents by project and session. The macOS app (AppKit windows, SwiftUI screens).

mod app;
mod cocoa;
mod contrast;
mod debug;
mod drafts;
mod front;
mod guard;
mod keys;
mod link;
mod menu;
mod notify;
mod pointer;
mod quitting;
mod replica;
mod shells;
mod swift_ui;
mod updates;
mod views;
mod window_glass;

use objc2::MainThreadMarker;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use redshift_agent::{GATE_ARGUMENT, RELAY_ARGUMENT};
use redshift_host::{command, connect, gate, keep, registration, relay, serve};
use redshift_protocol::arguments::{
    COMMAND_ARGUMENT, CONNECT_ARGUMENT, HOST_ARGUMENT, KEEP_ARGUMENT,
};

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    let first = arguments.next();
    if first.as_ref().is_some_and(|first| first == RELAY_ARGUMENT) {
        if let Some(socket) = arguments.next() {
            relay::carry(socket.as_ref(), arguments.next().as_deref());
        }
        return;
    }
    if first.as_ref().is_some_and(|first| first == HOST_ARGUMENT) {
        if let Err(error) = serve::run() {
            eprintln!("redshift: the host cannot run: {error}");
            std::process::exit(1);
        }
        return;
    }
    if first.as_ref().is_some_and(|first| first == KEEP_ARGUMENT) {
        if let Err(error) = keep::run(arguments) {
            eprintln!("redshift: the host cannot be kept: {error}");
            std::process::exit(1);
        }
        return;
    }
    if let (Some(first), Some(argument)) = (&first, registration::ARGUMENT)
        && first == argument
    {
        std::process::exit(registration::run(arguments.next().as_deref()));
    }
    if first
        .as_ref()
        .is_some_and(|first| first == COMMAND_ARGUMENT)
    {
        std::process::exit(command::run(arguments));
    }
    if first
        .as_ref()
        .is_some_and(|first| first == CONNECT_ARGUMENT)
    {
        std::process::exit(connect::run());
    }
    if first.is_some_and(|first| first == GATE_ARGUMENT) {
        let is_answered = arguments
            .next()
            .is_some_and(|socket| gate::ask(socket.as_ref(), arguments.next().as_deref()));
        std::process::exit(i32::from(!is_answered));
    }
    redshift_host::leave_sockets();
    let mtm = MainThreadMarker::new().expect("must run on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    // NSApplication holds its delegate weakly, so it is kept here until exit.
    let delegate = app::AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.setMainMenu(Some(&menu::build(
        mtm,
        ProtocolObject::from_ref(&*delegate),
    )));
    app.run();
}
