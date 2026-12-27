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
mod cocoa;
mod controller;
mod debug;
mod leftovers;
mod memory;
mod menu;
mod notify;
mod operation;
mod process;
mod profile;
mod publish;
mod rewind;
mod snapshot;
mod swift_ui;
mod watch;
mod window_glass;
mod work;

use objc2::MainThreadMarker;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

fn main() {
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
