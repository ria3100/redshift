// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Updates from within the app, by Sparkle. Only a release has it (`scripts/release.sh`), so it is
//! looked for and loaded when the app starts instead of being linked.

use std::cell::{OnceCell, RefCell};

use block2::{DynBlock, RcBlock};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, NSObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSMenuItem;
use objc2_foundation::{NSBundle, ns_string};
use redshift_host::message::Choice;
use redshift_host::tr;

use crate::app;
use crate::cocoa::{choose, menu_item, tell};
use crate::quitting::{lines, stays};

thread_local! {
    /// Sparkle's `SPUStandardUpdaterController`, if the app has it.
    static CONTROLLER: OnceCell<Option<Retained<AnyObject>>> = const { OnceCell::new() };
    /// Sparkle does not keep it.
    static DELEGATE: OnceCell<Retained<UpdaterDelegate>> = const { OnceCell::new() };
    /// Installs an update that is ready and waits for the work to be done.
    static WAITING: RefCell<Option<RcBlock<dyn Fn()>>> = const { RefCell::new(None) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RedshiftUpdaterDelegate"]
    pub(crate) struct UpdaterDelegate;

    impl UpdaterDelegate {
        /// The user chose to install the update and to open the app again.
        #[unsafe(method(updater:shouldPostponeRelaunchForUpdate:untilInvokingBlock:))]
        fn should_postpone(
            &self,
            _updater: &AnyObject,
            _update: &AnyObject,
            install: &DynBlock<dyn Fn()>,
        ) -> bool {
            postpones(self.mtm(), install)
        }
    }
);

fn postpones(mtm: MainThreadMarker, install: &DynBlock<dyn Fn()>) -> bool {
    let work = app::work();
    if !work.goes_on() {
        // The user has to know which commands are stopped.
        if let Some(stays) = stays(&work) {
            tell(mtm, &tr!("update-stays-title"), &stays);
        }
        app::agree_to_update();
        return false;
    }
    let message = format!("{}\n\n{}", lines(&work).join("\n"), tr!("update-quits"));
    let choices = [
        Choice::Cancel(tr!("update-later")),
        Choice::Destructive(tr!("update-now")),
    ];
    if choose(mtm, &tr!("update-title"), &message, "", &choices) == 1 {
        app::agree_to_update();
        return false;
    }
    WAITING.set(Some(install.copy()));
    app::update_when_done();
    true
}

/// The work is done, or the user does not wait for that.
pub(crate) fn go_on() {
    if let Some(install) = WAITING.take() {
        redshift_os::after(0.0, move || install.call(()));
    }
}

/// Sparkle installs the update when the app quits the next time.
pub(crate) fn forget() {
    WAITING.take();
}

/// Runs `action` with the controller; `None` for an app without Sparkle.
fn with_controller<T>(_: MainThreadMarker, action: impl FnOnce(&AnyObject) -> T) -> Option<T> {
    CONTROLLER.with(|controller| controller.get_or_init(load).as_deref().map(action))
}

fn delegate() -> Option<Retained<UpdaterDelegate>> {
    let mtm = MainThreadMarker::new()?;
    let make = || {
        let this = UpdaterDelegate::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    };
    Some(DELEGATE.with(|delegate| delegate.get_or_init(make).clone()))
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
    let delegate = delegate()?;
    // SAFETY: The initializer takes these arguments, and may be used on the main thread, which the
    // caller proves. The delegate is kept until the app quits, and the other is optional.
    unsafe {
        let controller: Allocated<AnyObject> = msg_send![class, alloc];
        msg_send![
            controller,
            initWithStartingUpdater: false,
            updaterDelegate: &*delegate,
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
