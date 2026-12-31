// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Updates from within the app, by Sparkle. Only a release has it (`scripts/release.sh`), so it is
//! looked for and loaded when the app starts instead of being linked.

use std::cell::{OnceCell, RefCell};
use std::ptr::NonNull;

use block2::{DynBlock, RcBlock};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, NSObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, extern_class, msg_send, sel};
use objc2_app_kit::NSMenuItem;
use objc2_foundation::{NSBundle, NSError, NSInteger, ns_string};
use redshift_host::message::Work;
use redshift_host::tr;

use crate::app;
use crate::cocoa::{menu_item, tell};
use crate::quitting::{Answer, lines, stays};

/// `SPUUserUpdateChoice`. Of an update that is ready it says that it is dropped, and may be offered
/// again.
const SKIP: NSInteger = 0;
const INSTALL: NSInteger = 1;
/// One that is ready is installed when the app quits the next time.
const DISMISS: NSInteger = 2;
/// `SPUUserUpdateStage`: it is ready, and was before the user was told of it.
const INSTALLING: NSInteger = 2;

/// What Sparkle does with an update, by one of the choices.
type Choose = dyn Fn(NSInteger);

struct Updates {
    driver: Retained<UpdateDriver>,
    /// Sparkle's `SPUUpdater`.
    updater: Retained<AnyObject>,
}

thread_local! {
    /// If the app has Sparkle.
    static UPDATES: OnceCell<Option<Updates>> = const { OnceCell::new() };
    /// An update that is ready and waits for the work to be done.
    static WAITING: RefCell<Option<RcBlock<Choose>>> = const { RefCell::new(None) };
}

extern_class!(
    /// Sparkle's own windows. The class is there once Sparkle is loaded.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SPUStandardUserDriver"]
    struct StandardUserDriver;
);

define_class!(
    /// Asks about the work before Sparkle hears that the user wants to install an update. Once it
    /// has heard that, the update can only be put off, not dropped.
    // SAFETY: The superclass may be subclassed, and `UpdateDriver` does not implement `Drop`.
    #[unsafe(super(StandardUserDriver))]
    #[thread_kind = MainThreadOnly]
    #[name = "RedshiftUpdateDriver"]
    struct UpdateDriver;

    impl UpdateDriver {
        #[unsafe(method(showReadyToInstallAndRelaunch:))]
        fn show_ready(&self, reply: &DynBlock<Choose>) {
            let reply = asks_first(self.mtm(), reply, SKIP);
            // SAFETY: The superclass has this method, with this type.
            let () = unsafe { msg_send![super(self), showReadyToInstallAndRelaunch: &*reply] };
        }

        #[unsafe(method(showUpdateFoundWithAppcastItem:state:reply:))]
        fn show_found(&self, item: &AnyObject, state: &AnyObject, reply: &DynBlock<Choose>) {
            // SAFETY: `SPUUserUpdateState` has this property, of this type.
            let stage: NSInteger = unsafe { msg_send![state, stage] };
            let reply = if stage == INSTALLING {
                // Here `SKIP` would keep this version from being offered again.
                asks_first(self.mtm(), reply, DISMISS)
            } else {
                reply.copy()
            };
            // SAFETY: The superclass has this method, with these types.
            unsafe {
                let () = msg_send![
                    super(self),
                    showUpdateFoundWithAppcastItem: item,
                    state: state,
                    reply: &*reply,
                ];
            }
        }

        #[unsafe(method(checkForUpdates:))]
        fn check_for_updates(&self, _sender: Option<&AnyObject>) {
            with_updates(self.mtm(), |updates| {
                // SAFETY: Takes no arguments and returns nothing.
                let () = unsafe { msg_send![&updates.updater, checkForUpdates] };
            });
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, _item: &NSMenuItem) -> bool {
            with_updates(self.mtm(), |updates| {
                // SAFETY: `SPUUpdater` has this property, of this type.
                unsafe { msg_send![&updates.updater, canCheckForUpdates] }
            })
            .unwrap_or_default()
        }
    }
);

/// Passes a choice on to Sparkle, but to install only once the user agreed to what that cuts off.
/// `refused` is what Sparkle hears if the user cancels that.
fn asks_first(
    mtm: MainThreadMarker,
    reply: &DynBlock<Choose>,
    refused: NSInteger,
) -> RcBlock<Choose> {
    let reply = reply.copy();
    RcBlock::new(move |choice: NSInteger| {
        if choice != INSTALL {
            reply.call((choice,));
            return;
        }
        let answer = ask(mtm);
        if answer == Answer::Now {
            app::agree_to_update();
        }
        if let Some(choice) = choice_for(answer, refused) {
            reply.call((choice,));
        } else {
            WAITING.set(Some(reply.clone()));
            app::update_when_done();
        }
    })
}

/// What Sparkle hears at once, if anything.
fn choice_for(answer: Answer, refused: NSInteger) -> Option<NSInteger> {
    match answer {
        Answer::Now => Some(INSTALL),
        Answer::Cancel => Some(refused),
        Answer::WhenDone => None,
    }
}

/// Asks about what the update would cut off, if there is anything.
fn ask(mtm: MainThreadMarker) -> Answer {
    let work = app::work();
    if work.goes_on() {
        return app::ask_about_work(
            mtm,
            &tr!("update-title"),
            &question(&work),
            tr!("update-later"),
            tr!("update-now"),
        );
    }
    // The user has to know which commands are stopped.
    if let Some(stays) = stays(&work) {
        tell(mtm, &tr!("update-stays-title"), &stays);
    }
    if work.is_unsaved && !app::agrees_to_lose() {
        Answer::Cancel
    } else {
        Answer::Now
    }
}

fn question(work: &Work) -> String {
    let mut parts = lines(work);
    parts.push(if work.is_unsaved {
        tr!("update-message-unsaved")
    } else {
        tr!("update-message")
    });
    parts.join("\n")
}

/// The work is done, or the user does not wait for that.
pub(crate) fn go_on() {
    answer_waiting(INSTALL);
}

/// Sparkle installs the update when the app quits the next time.
pub(crate) fn forget() {
    answer_waiting(DISMISS);
}

fn answer_waiting(choice: NSInteger) {
    if let Some(reply) = WAITING.take() {
        redshift_os::after(0.0, move || reply.call((choice,)));
    }
}

/// Runs `action`; `None` for an app without Sparkle.
fn with_updates<T>(mtm: MainThreadMarker, action: impl FnOnce(&Updates) -> T) -> Option<T> {
    UPDATES.with(|updates| updates.get_or_init(|| load(mtm)).as_ref().map(action))
}

fn load(mtm: MainThreadMarker) -> Option<Updates> {
    let main = NSBundle::mainBundle();
    let url = main
        .privateFrameworksURL()?
        .URLByAppendingPathComponent(ns_string!("Sparkle.framework"))?;
    let framework = NSBundle::bundleWithURL(&url)?;
    // SAFETY: Sparkle's code may be loaded at any time; it is never unloaded.
    if !unsafe { framework.load() } {
        eprintln!("redshift: Sparkle could not be loaded");
        return None;
    }
    let class = AnyClass::get(c"SPUUpdater")?;
    AnyClass::get(c"SPUStandardUserDriver")?;
    let driver = UpdateDriver::alloc(mtm).set_ivars(());
    // SAFETY: The superclass's designated initializer takes these arguments; the delegate is
    // optional.
    let driver: Retained<UpdateDriver> = unsafe {
        msg_send![super(driver), initWithHostBundle: &*main, delegate: None::<&AnyObject>]
    };
    // SAFETY: The initializer takes these arguments, and may be used on the main thread, which
    // `mtm` proves. The driver is a user driver by its superclass, and the delegate is optional.
    let updater = unsafe {
        let updater: Allocated<AnyObject> = msg_send![class, alloc];
        msg_send![
            updater,
            initWithHostBundle: &*main,
            applicationBundle: &*main,
            userDriver: &*driver,
            delegate: None::<&AnyObject>,
        ]
    };
    Some(Updates { driver, updater })
}

/// Begins to look for updates, once the user has agreed to it; Sparkle asks at the second launch.
pub(crate) fn start(mtm: MainThreadMarker) {
    with_updates(mtm, |updates| {
        // SAFETY: It takes a pointer for the error, which may be null, and returns a bool.
        let has_started: bool =
            unsafe { msg_send![&updates.updater, startUpdater: None::<NonNull<*mut NSError>>] };
        if !has_started {
            eprintln!("redshift: Sparkle could not be started");
        }
    });
}

/// The command to look for one now, which the driver answers and validates.
pub(crate) fn command(mtm: MainThreadMarker) -> Option<Retained<NSMenuItem>> {
    with_updates(mtm, |updates| {
        let item = menu_item(mtm, &tr!("menu-updates"), Some(sel!(checkForUpdates:)), "");
        // SAFETY: The driver implements the action and is kept until the app quits.
        unsafe { item.setTarget(Some(&updates.driver)) };
        item
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_that_the_user_cancels_is_not_kept_for_later() {
        assert_eq!(choice_for(Answer::Cancel, SKIP), Some(SKIP));
        assert_eq!(choice_for(Answer::Now, SKIP), Some(INSTALL));
        assert_eq!(choice_for(Answer::WhenDone, SKIP), None);
    }

    #[test]
    fn the_question_says_that_only_updating_now_stops_the_work() {
        let mut work = Work {
            agents: 1,
            ..Work::default()
        };
        assert!(question(&work).ends_with(&tr!("update-message")));
        work.is_unsaved = true;
        assert!(question(&work).ends_with(&tr!("update-message-unsaved")));
    }
}
