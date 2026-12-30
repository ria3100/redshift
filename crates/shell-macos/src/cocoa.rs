// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Safe wrappers for Apple APIs that objc2 marks unsafe but whose preconditions always hold
//! given the argument types and AppKit guarantees.

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAutoresizingMaskOptions, NSDatePicker,
    NSDatePickerElementFlags, NSDatePickerStyle, NSFont, NSFontWeightRegular, NSMenuItem,
    NSTextView, NSView, NSWindow,
};
use objc2_foundation::{NSDate, NSRange, NSSize, NSString};
use redshift_host::controller::question::Choice;
use redshift_host::macos::after;
use redshift_host::tr;

/// Width a time field gets beyond that of its first value, which may have fewer digits.
const TIME_ROOM: f64 = 24.0;
const OUTPUT_SIZE: NSSize = NSSize::new(440.0, 160.0);

/// Menu item. Without a target, the action is sent along the responder chain.
pub(crate) fn menu_item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<Sel>,
    key: &str,
) -> Retained<NSMenuItem> {
    // SAFETY: AppKit checks that a responder implements the action before sending it.
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    }
}

/// Prevents AppKit from releasing the window on close, which would double-free with `Retained`.
pub(crate) fn keep_when_closed(window: &NSWindow) {
    // SAFETY: Setting false is always safe; only true risks a double release with `Retained`.
    unsafe { window.setReleasedWhenClosed(false) };
}

/// Adds `view` to `parent`, always as large as it.
pub(crate) fn fill(parent: &NSView, view: &NSView) {
    view.setFrame(parent.bounds());
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    parent.addSubview(view);
}

/// Says something the user has to know. Runs a nested event loop, so hold no borrow.
pub(crate) fn tell(mtm: MainThreadMarker, title: &str, message: &str) {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    alert.runModal();
}

/// Asks for a time after `first`; times are seconds since 1970. Runs a nested event loop, so hold
/// no borrow.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a date in seconds fits, and the rest of a second is dropped"
)]
pub(crate) fn ask_time(
    mtm: MainThreadMarker,
    title: &str,
    button: &str,
    first: i64,
    suggested: i64,
) -> Option<i64> {
    let picker = NSDatePicker::new(mtm);
    picker.setDatePickerStyle(NSDatePickerStyle::TextFieldAndStepper);
    picker.setDatePickerElements(
        NSDatePickerElementFlags::YearMonthDay | NSDatePickerElementFlags::HourMinute,
    );
    picker.setMinDate(Some(&date(first)));
    picker.setDateValue(&date(suggested));
    picker.sizeToFit();
    let mut size = picker.frame().size;
    size.width += TIME_ROOM;
    picker.setFrameSize(size);
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setAccessoryView(Some(&picker));
    alert.addButtonWithTitle(&NSString::from_str(button));
    let cancel = alert.addButtonWithTitle(&NSString::from_str(&tr!("dialog-cancel")));
    cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
    alert.window().setInitialFirstResponder(Some(&picker));
    (alert.runModal() == NSAlertFirstButtonReturn)
        .then(|| picker.dateValue().timeIntervalSince1970() as i64)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "seconds since 1970 are far below 2^52"
)]
fn date(seconds: i64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(seconds as f64)
}

/// Asks before something irreversible: Return and Esc cancel, and the button that goes on has no
/// key. Runs a nested event loop, so hold no borrow.
pub(crate) fn confirm(mtm: MainThreadMarker, title: &str, message: &str, button: &str) -> bool {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    let cancel = alert.addButtonWithTitle(&NSString::from_str(&tr!("dialog-cancel")));
    cancel.setKeyEquivalent(&NSString::from_str("\r"));
    let go_on = alert.addButtonWithTitle(&NSString::from_str(button));
    go_on.setHasDestructiveAction(true);
    go_on.setKeyEquivalent(&NSString::from_str(""));
    alert.runModal() == NSAlertFirstButtonReturn + 1
}

/// Asks what to do about something that wrote `output`, and returns the position of the answer.
/// Return stands for the first choice, which has to be a safe one. Runs a nested event loop, so
/// hold no borrow.
pub(crate) fn choose(
    mtm: MainThreadMarker,
    title: &str,
    message: &str,
    output: &str,
    choices: &[Choice],
) -> usize {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    for choice in choices {
        let (Choice::Safe(name) | Choice::Destructive(name)) = choice;
        let button = alert.addButtonWithTitle(&NSString::from_str(name));
        if matches!(choice, Choice::Destructive(_)) {
            button.setHasDestructiveAction(true);
            button.setKeyEquivalent(&NSString::from_str(""));
        }
    }
    if !output.is_empty() {
        let scroll = NSTextView::scrollableTextView(mtm);
        scroll.setFrameSize(OUTPUT_SIZE);
        if let Some(view) = scroll.documentView()
            && let Ok(text) = view.downcast::<NSTextView>()
        {
            text.setString(&NSString::from_str(output));
            text.setEditable(false);
            let size = NSFont::smallSystemFontSize();
            // SAFETY: A constant of AppKit.
            let weight = unsafe { NSFontWeightRegular };
            text.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(
                size, weight,
            )));
            text.scrollRangeToVisible(NSRange::new(text.string().length(), 0));
        }
        alert.setAccessoryView(Some(&scroll));
        // The alert gives the focus to the output as it opens, which would take the first Return.
        let window = alert.window();
        after(0.0, move || {
            window.makeFirstResponder(None);
        });
    }
    usize::try_from(alert.runModal() - NSAlertFirstButtonReturn).unwrap_or_default()
}
