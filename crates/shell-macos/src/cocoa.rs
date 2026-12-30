// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Safe wrappers for Apple APIs that objc2 marks unsafe but whose preconditions always hold
//! given the argument types and AppKit guarantees.

use std::cell::Cell;
use std::ffi::c_void;
use std::fmt::Write as _;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAutoresizingMaskOptions, NSDatePicker,
    NSDatePickerElementFlags, NSDatePickerStyle, NSFont, NSFontWeightRegular, NSMenuItem,
    NSTextView, NSView, NSWindow,
};
use objc2_foundation::{
    NSDate, NSDateFormatter, NSDateFormatterStyle, NSOperationQueue, NSRange, NSSize, NSString,
    NSTimeZone, NSTimer,
};

use crate::controller::question::Choice;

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

/// Calls `f` once on the main thread after `seconds`, also while a menu or an alert is open.
pub(crate) fn after(seconds: f64, f: impl FnOnce() + 'static) {
    let f = Cell::new(Some(f));
    let block = RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| {
        if let Some(f) = f.take() {
            f();
        }
    });
    // SAFETY: The block runs once on the main run loop, which retains the non-repeating timer.
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(seconds, false, &block);
        objc2_foundation::NSRunLoop::mainRunLoop()
            .addTimer_forMode(&timer, objc2_foundation::NSRunLoopCommonModes);
    }
}

/// Runs `work` on the main thread, in the order it was sent.
pub(crate) fn on_main(work: impl FnOnce() + Send + 'static) {
    let work = Cell::new(Some(work));
    let block = RcBlock::new(move || {
        if let Some(work) = work.take() {
            work();
        }
    });
    // SAFETY: The main queue runs the block once on the main thread; the closure is Send.
    unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
}

/// The SHA-256 of `bytes` in hexadecimal.
pub(crate) fn sha256(bytes: &[u8]) -> String {
    unsafe extern "C" {
        fn CC_SHA256(data: *const c_void, length: u32, digest: *mut u8) -> *mut u8;
    }
    let mut digest = [0; 32];
    let length = u32::try_from(bytes.len()).expect("less than 4 GB is hashed");
    // SAFETY: It reads `length` bytes of `bytes` and writes the 32 bytes of a digest.
    unsafe { CC_SHA256(bytes.as_ptr().cast(), length, digest.as_mut_ptr()) };
    digest.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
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

/// Seconds that local time is ahead of UTC at a time.
pub(crate) fn time_offset(at: i64) -> i64 {
    let offset = NSTimeZone::localTimeZone().secondsFromGMTForDate(&date(at));
    i64::try_from(offset).unwrap_or_default()
}

/// As [`time_offset`], in the time zone with this name; as here if macOS does not know it.
pub(crate) fn time_offset_in(zone: &str, at: i64) -> i64 {
    let Some(zone) = NSTimeZone::timeZoneWithName(&NSString::from_str(zone)) else {
        return time_offset(at);
    };
    i64::try_from(zone.secondsFromGMTForDate(&date(at))).unwrap_or_default()
}

/// The name of the time zone that the Mac is in now.
pub(crate) fn time_zone() -> String {
    // Without this, a change while the app runs is not seen.
    NSTimeZone::resetSystemTimeZone();
    NSTimeZone::localTimeZone().name().to_string()
}

/// A day and time in the user's format.
pub(crate) fn short_time(at: i64) -> String {
    NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(
        &date(at),
        NSDateFormatterStyle::ShortStyle,
        NSDateFormatterStyle::ShortStyle,
    )
    .to_string()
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
