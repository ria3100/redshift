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

use crate::app::{self, Work};
use crate::cocoa::{choose, menu_item, tell};

thread_local! {
    /// Sparkle's `SPUStandardUpdaterController`, if the app has it.
    static CONTROLLER: OnceCell<Option<Retained<AnyObject>>> = const { OnceCell::new() };
    /// Sparkle does not keep it.
    static DELEGATE: OnceCell<Retained<UpdaterDelegate>> = const { OnceCell::new() };
    static WAITING: RefCell<Option<Waiting>> = const { RefCell::new(None) };
}

/// An update that is ready and goes on once nothing works.
struct Waiting {
    install: RcBlock<dyn Fn()>,
    /// The commands that the user knows will be stopped.
    told: Vec<String>,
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

impl Work {
    fn ends_by_itself(&self) -> bool {
        self.agents > 0 || self.runs > 0
    }
}

fn postpones(mtm: MainThreadMarker, install: &DynBlock<dyn Fn()>) -> bool {
    let work = app::work();
    if !work.ends_by_itself() {
        tell_of_stays(mtm, &work.stays);
        return false;
    }
    let mut message = Vec::new();
    if work.agents > 0 {
        message.push(tr!("update-agents", count = work.agents));
    }
    if work.runs > 0 {
        message.push(tr!("update-runs", count = work.runs));
    }
    message.push(tr!("update-quits"));
    if !work.stays.is_empty() {
        message.push(String::new());
        message.push(tr!("update-stays", names = work.stays.join("\n")));
    }
    let message = message.join("\n");
    let choices = [
        Choice::Cancel(tr!("update-later")),
        Choice::Destructive(tr!("update-now")),
    ];
    if choose(mtm, &tr!("update-title"), &message, "", &choices) == 1 {
        app::agree_to_quit();
        return false;
    }
    WAITING.set(Some(Waiting {
        install: install.copy(),
        told: work.stays,
    }));
    // The work may have ended while the user was asked.
    redshift_host::macos::after(0.0, go_on_if_idle);
    true
}

/// Commands that do not end by themselves are stopped, and the user has to know which.
fn tell_of_stays(mtm: MainThreadMarker, names: &[String]) {
    if !names.is_empty() {
        let message = tr!("update-stays", names = names.join("\n"));
        tell(mtm, &tr!("update-stays-title"), &message);
    }
}

/// Installs an update that waited for the work to end.
pub(crate) fn go_on_if_idle() {
    if app::is_quitting() || WAITING.with_borrow(Option::is_none) {
        return;
    }
    let work = app::work();
    if work.ends_by_itself() {
        return;
    }
    let Some((mtm, waiting)) = MainThreadMarker::new().zip(WAITING.take()) else {
        return;
    };
    let mut names = work.stays;
    names.retain(|name| !waiting.told.contains(name));
    redshift_host::macos::after(0.0, move || {
        tell_of_stays(mtm, &names);
        waiting.install.call(());
    });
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
