// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Redshift: coding agents by project and session. The macOS app (AppKit windows, SwiftUI screens).

#[macro_use]
mod i18n;

mod agent;
mod app;
mod attach;
mod bots;
mod changes;
mod check;
mod cocoa;
mod controller;
mod debug;
mod exchange;
mod front;
mod gate;
mod leftovers;
mod login_path;
mod memory;
mod menu;
mod notify;
mod operation;
mod places;
mod process;
mod profile;
mod publish;
mod relay;
mod rewind;
mod snapshot;
mod swift_ui;
mod updates;
mod watch;
mod window_glass;
mod work;

use objc2::MainThreadMarker;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use redshift_agent::{GATE_ARGUMENT, RELAY_ARGUMENT};

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    let first = arguments.next();
    if first.as_ref().is_some_and(|first| first == RELAY_ARGUMENT) {
        if let Some(socket) = arguments.next() {
            relay::carry(socket.as_ref());
        }
        return;
    }
    if first.is_some_and(|first| first == GATE_ARGUMENT) {
        let is_answered = arguments
            .next()
            .is_some_and(|socket| gate::ask(socket.as_ref()));
        std::process::exit(i32::from(!is_answered));
    }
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
