// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Redshift: coding agents by project and session. The macOS app (AppKit windows, SwiftUI screens).

mod app;
mod cocoa;
mod copies;
mod debug;
mod front;
mod keys;
mod menu;
mod notify;
mod preview;
mod run;
mod shells;
mod shortcuts;
mod swift_ui;
mod updates;
mod views;
mod window_glass;

use objc2::MainThreadMarker;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use redshift_protocol::place;
use redshift_screen::log::{self, Who};

fn main() {
    if let Some(code) = redshift_host::run(std::env::args_os().skip(1)) {
        std::process::exit(code);
    }
    redshift_host::leave_sockets();
    log::open(place::logs(), Who::App);
    let mtm = MainThreadMarker::new().expect("must run on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    // NSApplication holds its delegate weakly, so it is kept here until exit.
    let delegate = app::AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.setMainMenu(Some(&menu::build(mtm)));
    menu::set_undo(mtm, None);
    app.run();
}
