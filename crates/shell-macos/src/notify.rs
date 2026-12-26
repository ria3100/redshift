// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Notifications of macOS, one per session: a new one takes the place of the last. macOS asks the
//! user for permission at the first one; without it they are dropped.

use std::cell::OnceCell;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use crate::cocoa::on_main;
use crate::controller::attention::is_notified;

thread_local! {
    /// The center holds its delegate weakly.
    static DELEGATE: OnceCell<Retained<Delegate>> = const { OnceCell::new() };
}

/// `None` where notifications would fail or disturb: outside of an .app, and in a build that is run
/// by actions.
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    let usable =
        NSBundle::mainBundle().bundleIdentifier().is_some() && !crate::debug::reads_actions();
    usable.then(UNUserNotificationCenter::currentNotificationCenter)
}

/// Has to run before the app has finished launching, which a click may have caused.
pub(crate) fn start() {
    let Some(center) = center() else {
        return;
    };
    DELEGATE.with(|kept| {
        let delegate = kept.get_or_init(Delegate::new);
        center.setDelegate(Some(ProtocolObject::from_ref(&**delegate)));
    });
    // What an earlier run said may no longer be so.
    center.removeAllDeliveredNotifications();
}

pub(crate) fn post(session: String, title: String, project: String, text: String) {
    let Some(center) = center() else {
        if crate::debug::reads_actions() {
            eprintln!("redshift: notification: {title} | {project} | {text}");
        }
        return;
    };
    let content = std::cell::Cell::new(Some((session, title, project, text)));
    let answered = RcBlock::new(move |granted: Bool, _: *mut NSError| {
        if granted.as_bool()
            && let Some((session, title, project, text)) = content.take()
        {
            on_main(move || {
                // The user may have taken their time to answer.
                if is_notified(&session) {
                    show(&session, &title, &project, &text);
                }
            });
        }
    });
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &answered,
    );
}

fn show(session: &str, title: &str, project: &str, text: &str) {
    let Some(center) = center() else {
        return;
    };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setSubtitle(&NSString::from_str(project));
    content.setBody(&NSString::from_str(text));
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(session),
        &content,
        None,
    );
    center.addNotificationRequest_withCompletionHandler(&request, None);
}

pub(crate) fn withdraw(sessions: &[String]) {
    let Some(center) = center() else {
        if crate::debug::reads_actions() {
            eprintln!("redshift: notifications withdrawn: {}", sessions.len());
        }
        return;
    };
    let ids: Vec<_> = sessions.iter().map(|id| NSString::from_str(id)).collect();
    let ids = NSArray::from_retained_slice(&ids);
    center.removePendingNotificationRequestsWithIdentifiers(&ids);
    center.removeDeliveredNotificationsWithIdentifiers(&ids);
}

define_class!(
    #[unsafe(super(NSObject))]
    // macOS may call it on any thread.
    #[thread_kind = AnyThread]
    #[name = "RedshiftNotificationDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        /// Only asked while the app is in front, with another session open.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let session = response.notification().request().identifier().to_string();
            on_main(move || crate::app::open_session(session));
            done.call(());
        }
    }
);

impl Delegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}
