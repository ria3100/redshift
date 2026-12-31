// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Notifications of macOS, one per session: a new one takes the place of the last. macOS asks the
//! user for permission at the first one; without it they are dropped.

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::ptr::NonNull;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNNotificationSound, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use redshift_os::on_main;
use redshift_protocol::message::Notification;

use crate::views;

const SETTINGS: &str = "x-apple.systempreferences:com.apple.Notifications-Settings.extension";

thread_local! {
    /// The center holds its delegate weakly.
    static DELEGATE: OnceCell<Retained<Delegate>> = const { OnceCell::new() };
    /// The IDs of those that were not withdrawn.
    static WANTED: RefCell<HashSet<String>> = RefCell::default();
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

pub(crate) fn post(notification: Notification) {
    WANTED.with_borrow_mut(|wanted| wanted.insert(notification.id.clone()));
    let Some(center) = center() else {
        if crate::debug::reads_actions() {
            let Notification {
                title,
                project,
                text,
                has_sound,
                ..
            } = notification;
            let silent = if has_sound { "" } else { " | silent" };
            eprintln!("redshift: notification: {title} | {project} | {text}{silent}");
        }
        return;
    };
    let content = std::cell::Cell::new(Some(notification));
    let answered = RcBlock::new(move |granted: Bool, _: *mut NSError| {
        if granted.as_bool()
            && let Some(notification) = content.take()
        {
            on_main(move || {
                // The user may have taken their time to answer.
                if WANTED.with_borrow(|wanted| wanted.contains(&notification.id)) {
                    show(&notification);
                }
            });
        }
    });
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &answered,
    );
}

fn show(notification: &Notification) {
    let Some(center) = center() else {
        return;
    };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&notification.title));
    content.setSubtitle(&NSString::from_str(&notification.project));
    content.setBody(&NSString::from_str(&notification.text));
    if notification.has_sound {
        content.setSound(Some(&UNNotificationSound::defaultSound()));
    }
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&notification.id),
        &content,
        None,
    );
    center.addNotificationRequest_withCompletionHandler(&request, None);
}

/// Has the settings say whether macOS lets notifications through. The user is not asked for that.
pub(crate) fn look() {
    let Some(center) = center() else {
        return views::set_notifications_blocked(crate::debug::previews("silenced"));
    };
    let heard = RcBlock::new(|settings: NonNull<UNNotificationSettings>| {
        // SAFETY: macOS passes settings that are there during the call.
        let status = unsafe { settings.as_ref() }.authorizationStatus();
        on_main(move || {
            views::set_notifications_blocked(status == UNAuthorizationStatus::Denied);
        });
    });
    center.getNotificationSettingsWithCompletionHandler(&heard);
}

/// Opens the settings of macOS for the app's notifications.
pub(crate) fn open_settings() {
    let id = NSBundle::mainBundle().bundleIdentifier();
    let id = id.map_or_default(|id| format!("?id={id}"));
    let url = format!("{SETTINGS}{id}");
    if crate::debug::reads_actions() {
        eprintln!("redshift: settings: {url}");
    } else {
        crate::front::open_own(&url);
    }
}

pub(crate) fn withdraw_others(standing: &[String]) {
    let mut old = WANTED.with_borrow(Clone::clone);
    old.retain(|id| !standing.contains(id));
    if !old.is_empty() {
        withdraw(&old.into_iter().collect::<Vec<_>>());
    }
}

pub(crate) fn withdraw(old: &[String]) {
    WANTED.with_borrow_mut(|wanted| wanted.retain(|id| !old.contains(id)));
    let Some(center) = center() else {
        if crate::debug::reads_actions() {
            eprintln!("redshift: notifications withdrawn: {}", old.len());
        }
        return;
    };
    let ids: Vec<_> = old.iter().map(|id| NSString::from_str(id)).collect();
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
            let id = response.notification().request().identifier().to_string();
            on_main(move || crate::app::open_notified(id));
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
