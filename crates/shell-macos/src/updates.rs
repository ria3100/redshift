// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Updates from within the app, by Sparkle. Only a release has it (`scripts/release.sh`), so it is
//! looked for and loaded when the app starts instead of being linked.

use std::cell::OnceCell;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::NSMenuItem;
use objc2_foundation::{NSBundle, ns_string};
use redshift_host::tr;

use crate::cocoa::menu_item;

thread_local! {
    /// Sparkle's `SPUStandardUpdaterController`, if the app has it.
    static CONTROLLER: OnceCell<Option<Retained<AnyObject>>> = const { OnceCell::new() };
}

/// Runs `action` with the controller; `None` for an app without Sparkle.
fn with_controller<T>(_: MainThreadMarker, action: impl FnOnce(&AnyObject) -> T) -> Option<T> {
    CONTROLLER.with(|controller| controller.get_or_init(load).as_deref().map(action))
}

fn load() -> Option<Retained<AnyObject>> {
    let url = NSBundle::mainBundle()
        .privateFrameworksURL()?
        .URLByAppendingPathComponent(ns_string!("Sparkle.framework"))?;
    let framework = NSBundle::bundleWithURL(&url)?;
    // SAFETY: Sparkle's code may be loaded at any time; it is never unloaded.
    if !unsafe { framework.load() } {
        eprintln!("redshift: Sparkle could not be loaded");
        return None;
    }
    let class = AnyClass::get(c"SPUStandardUpdaterController")?;
    // SAFETY: The initializer takes these arguments, and may be used on the main thread, which the
    // caller proves. Delegates are optional.
    unsafe {
        let controller: Allocated<AnyObject> = msg_send![class, alloc];
        msg_send![
            controller,
            initWithStartingUpdater: false,
            updaterDelegate: None::<&AnyObject>,
            userDriverDelegate: None::<&AnyObject>,
        ]
    }
}

/// Begins to look for updates, once the user has agreed to it; Sparkle asks at the second launch.
pub(crate) fn start(mtm: MainThreadMarker) {
    with_controller(mtm, |controller| {
        // SAFETY: Takes no arguments and returns nothing.
        let () = unsafe { msg_send![controller, startUpdater] };
    });
}

/// The command to look for one now, which the controller answers and validates.
pub(crate) fn command(mtm: MainThreadMarker) -> Option<Retained<NSMenuItem>> {
    with_controller(mtm, |controller| {
        let item = menu_item(mtm, &tr!("menu-updates"), Some(sel!(checkForUpdates:)), "");
        // SAFETY: The controller implements the action and is kept until the app quits.
        unsafe { item.setTarget(Some(controller)) };
        item
    })
}
