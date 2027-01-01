// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Every request to quit, before AppKit takes it. AppKit drops one while a sheet or a dialog is open,
//! and SwiftUI closes its sheets with what was typed in them as soon as `terminate:` goes on, also if
//! the app then does not quit. So whether it quits is decided first.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSAppleEventManagerSuspensionID,
};
use redshift_screen::leaving::{How, Reply};

use crate::cocoa::says_end_of_login;
use crate::{front, run};

/// `kCoreEventClass` and `kAEQuitApplication`, which the Dock, scripts and a logout send.
const CORE_EVENTS: u32 = u32::from_be_bytes(*b"aevt");
const QUIT: u32 = u32::from_be_bytes(*b"quit");
/// `keyErrorNumber`
const ERROR: u32 = u32::from_be_bytes(*b"errn");
/// `userCanceledErr`, which has a logout stop.
const CANCELED: i32 = -128;

thread_local! {
    /// The next request is to end all work too.
    static ENDS_ALL: Cell<bool> = const { Cell::new(false) };
    /// What was decided, for AppKit to hear.
    static DECIDED: RefCell<Option<Reply>> = const { RefCell::new(None) };
    /// Who sent these events waits to hear that the app quits.
    static WAIT: RefCell<Vec<NSAppleEventManagerSuspensionID>> = const { RefCell::new(Vec::new()) };
    /// AppKit has the app quit.
    static GOES: Cell<bool> = const { Cell::new(false) };
}

define_class!(
    #[unsafe(super(NSApplication))]
    #[thread_kind = MainThreadOnly]
    #[name = "RedshiftApplication"]
    struct Application;

    impl Application {
        #[unsafe(method(terminate:))]
        fn terminate(&self, sender: Option<&AnyObject>) {
            if decides_to_quit(self.mtm(), false) {
                self.go_on(sender);
            }
        }

        #[unsafe(method(quitWithEvent:reply:))]
        fn quit_with_event(&self, event: &NSAppleEventDescriptor, reply: &NSAppleEventDescriptor) {
            if !decides_to_quit(self.mtm(), says_end_of_login(event)) {
                return answer(reply, CANCELED);
            }
            let manager = NSAppleEventManager::sharedAppleEventManager();
            WAIT.with_borrow_mut(|all| all.push(manager.suspendCurrentAppleEvent()));
            self.go_on(None);
        }
    }
);

impl Application {
    /// Does not return if the app quits, unless it is about to already.
    fn go_on(&self, sender: Option<&AnyObject>) {
        if GOES.replace(true) {
            return;
        }
        for window in self.windows() {
            window.setPreventsApplicationTerminationWhenModal(false);
        }
        // SAFETY: The method of NSApplication, which takes any sender.
        let () = unsafe { msg_send![super(self), terminate: sender] };
        GOES.set(false);
        resume(CANCELED);
    }
}

fn answer(reply: &NSAppleEventDescriptor, error: i32) {
    let error = NSAppleEventDescriptor::descriptorWithInt32(error);
    // SAFETY: `setParamDescriptor:forKeyword:` takes a descriptor and a code of four characters.
    unsafe { msg_send![reply, setParamDescriptor: &*error, forKeyword: ERROR] }
}

fn resume(error: i32) {
    for id in WAIT.take() {
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: `id` is of an event that was suspended, and is used up by this.
        unsafe {
            answer(&manager.replyAppleEventForSuspensionID(id), error);
            manager.resumeWithSuspensionID(id);
        }
    }
}

fn decides_to_quit(mtm: MainThreadMarker, is_logout: bool) -> bool {
    let how = How {
        ends_all: ENDS_ALL.take(),
        is_logout,
        loses_text: front::has_unsaved_text(mtm),
    };
    let reply = run::asked_to_quit(mtm, how);
    let quits = matches!(reply, Reply::Now | Reply::Later);
    DECIDED.set(quits.then_some(reply));
    quits
}

/// The application, which has to be made before anything else asks for it.
pub(crate) fn make(_: MainThreadMarker) -> Retained<NSApplication> {
    // SAFETY: On the main thread. It makes one of the class that is asked first, a kind of NSApplication.
    unsafe { msg_send![Application::class(), sharedApplication] }
}

/// Takes the events from AppKit, which has set itself up for them by now.
pub(crate) fn take_quit_events(app: &NSApplication) {
    let manager = NSAppleEventManager::sharedAppleEventManager();
    // SAFETY: The application lives as long as the process, and the method takes two descriptors.
    unsafe {
        let () = msg_send![
            &manager,
            setEventHandler: app,
            andSelector: sel!(quitWithEvent:reply:),
            forEventClass: CORE_EVENTS,
            andEventID: QUIT,
        ];
    }
}

pub(crate) fn quit(mtm: MainThreadMarker, ends_all: bool) {
    ENDS_ALL.set(ends_all);
    NSApplication::sharedApplication(mtm).terminate(None);
}

/// For AppKit, which asks once it was decided.
pub(crate) fn decided() -> NSApplicationTerminateReply {
    match DECIDED.take() {
        Some(Reply::Now) => NSApplicationTerminateReply::TerminateNow,
        Some(Reply::Later) => NSApplicationTerminateReply::TerminateLater,
        _ => NSApplicationTerminateReply::TerminateCancel,
    }
}

/// The app ends now.
pub(crate) fn ends() {
    resume(0);
}
