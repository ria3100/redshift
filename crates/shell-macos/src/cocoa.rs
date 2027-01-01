// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Safe wrappers for Apple APIs that objc2 marks unsafe but whose preconditions always hold
//! given the argument types and AppKit guarantees.

use std::cell::RefCell;
use std::mem;
use std::ptr::{self, NonNull};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{
    NSAccessibility as _, NSAlert, NSAlertFirstButtonReturn, NSAutoresizingMaskOptions, NSButton,
    NSDatePicker, NSDatePickerElementFlags, NSDatePickerStyle, NSEvent, NSEventMask,
    NSEventModifierFlags, NSFont, NSFontWeightRegular, NSMenuItem, NSPasteboard,
    NSPasteboardTypeString, NSTextField, NSTextInputClient as _, NSTextView, NSView, NSWindow,
};
use objc2_foundation::{NSAppleEventDescriptor, NSDate, NSRange, NSSize, NSString};
use redshift_i18n::tr;
use redshift_os::after;
use redshift_protocol::message::Choice;

use crate::shells;

/// Width a time field gets beyond that of its first value, which may have fewer digits.
const TIME_ROOM: f64 = 24.0;
const TEXT_WIDTH: f64 = 260.0;
const OUTPUT_SIZE: NSSize = NSSize::new(440.0, 160.0);
/// The name under which macOS says why an app is to quit (`kAEQuitReason`).
const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");
/// The reasons of a logout, a restart and a shutdown (`kAELogOut` and those after it).
const ENDS_OF_LOGIN: [u32; 6] = [
    u32::from_be_bytes(*b"logo"),
    u32::from_be_bytes(*b"rlgo"),
    u32::from_be_bytes(*b"rrst"),
    u32::from_be_bytes(*b"rsdn"),
    u32::from_be_bytes(*b"rest"),
    u32::from_be_bytes(*b"shut"),
];
const TAB: u16 = 48;
const ESCAPE: u16 = 53;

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

/// Whether the app is asked to quit as the user logs out, restarts the Mac or shuts it down.
pub(crate) fn says_end_of_login(event: &NSAppleEventDescriptor) -> bool {
    // SAFETY: Takes a keyword, which is a `u32`, and returns a descriptor or nil.
    let reason: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![event, attributeDescriptorForKeyword: QUIT_REASON] };
    reason.is_some_and(|reason| {
        ENDS_OF_LOGIN.contains(&reason.typeCodeValue())
            || ENDS_OF_LOGIN.contains(&reason.enumCodeValue())
    })
}

pub(crate) fn copy(text: &str) {
    let clipboard = NSPasteboard::generalPasteboard();
    clipboard.clearContents();
    // SAFETY: The constant is initialized when AppKit is loaded.
    let kind = unsafe { NSPasteboardTypeString };
    clipboard.setString_forType(&NSString::from_str(text), kind);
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

/// Says something the user has to know; Esc and ⌘. close it too. Runs a nested event
/// loop, so hold no borrow.
pub(crate) fn tell(mtm: MainThreadMarker, title: &str, message: &str) {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    let ok = alert.buttons().firstObject();
    run_with_cancel(mtm, &alert, ok);
}

/// While it is there, the dialog of it is open.
struct Typed;

thread_local! {
    /// Whether the user changed what each open dialog had at first. One can open over another.
    static TYPED: RefCell<Vec<Box<dyn Fn() -> bool>>> = const { RefCell::new(Vec::new()) };
}

impl Typed {
    fn watch(is_other: impl Fn() -> bool + 'static) -> Self {
        TYPED.with_borrow_mut(|all| all.push(Box::new(is_other)));
        Self
    }
}

impl Drop for Typed {
    fn drop(&mut self) {
        TYPED.with_borrow_mut(Vec::pop);
    }
}

pub(crate) fn has_typed() -> bool {
    TYPED.with_borrow(|all| all.iter().any(|is_other| is_other()))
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
    let _typed = Typed::watch({
        let picker = picker.clone();
        let at_first = picker.dateValue();
        move || picker.dateValue() != at_first
    });
    (run_with_cancel(mtm, &alert, Some(cancel)) == NSAlertFirstButtonReturn)
        .then(|| picker.dateValue().timeIntervalSince1970() as i64)
}

/// Asks for a line of text, all of which is selected at first. Runs a nested event loop, so hold no
/// borrow.
pub(crate) fn ask_text(
    mtm: MainThreadMarker,
    title: &str,
    message: &str,
    label: &str,
    text: &str,
    button: &str,
) -> Option<String> {
    let field = NSTextField::textFieldWithString(&NSString::from_str(text), mtm);
    field.setUsesSingleLineMode(true);
    field.setAccessibilityLabel(Some(&NSString::from_str(label)));
    field.sizeToFit();
    field.setFrameSize(NSSize::new(TEXT_WIDTH, field.frame().size.height));
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    alert.setAccessoryView(Some(&field));
    alert.addButtonWithTitle(&NSString::from_str(button));
    let cancel = alert.addButtonWithTitle(&NSString::from_str(&tr!("dialog-cancel")));
    cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
    alert.window().setInitialFirstResponder(Some(&field));
    let _typed = Typed::watch({
        let (field, at_first) = (field.clone(), text.to_owned());
        move || field.stringValue().to_string() != at_first
    });
    (run_with_cancel(mtm, &alert, Some(cancel)) == NSAlertFirstButtonReturn)
        .then(|| field.stringValue().to_string())
}

#[expect(
    clippy::cast_precision_loss,
    reason = "seconds since 1970 are far below 2^52"
)]
fn date(seconds: i64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(seconds as f64)
}

/// Asks before something irreversible: Return, Esc and ⌘. cancel, and the button that goes on has
/// no key. Runs a nested event loop, so hold no borrow.
pub(crate) fn confirm(mtm: MainThreadMarker, title: &str, message: &str, button: &str) -> bool {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    let cancel = alert.addButtonWithTitle(&NSString::from_str(&tr!("dialog-cancel")));
    cancel.setKeyEquivalent(&NSString::from_str("\r"));
    let go_on = alert.addButtonWithTitle(&NSString::from_str(button));
    go_on.setHasDestructiveAction(true);
    go_on.setKeyEquivalent(&NSString::from_str(""));
    run_with_cancel(mtm, &alert, Some(cancel)) == NSAlertFirstButtonReturn + 1
}

/// Runs the alert with Esc and ⌘. pressing `cancel`, whatever its one key equivalent is and whether
/// or not the menu has ⌘. too. Without it, they do nothing.
fn run_with_cancel(
    mtm: MainThreadMarker,
    alert: &NSAlert,
    cancel: Option<Retained<NSButton>>,
) -> isize {
    let window = alert.window();
    let Some(cancel) = cancel else {
        return alert.runModal();
    };
    let press = RcBlock::new(move |event: NonNull<NSEvent>| {
        // SAFETY: AppKit passes a valid event.
        let key = unsafe { event.as_ref() };
        // Esc is for the input method first.
        if key.window(mtm).as_ref() != Some(&window) || !cancels(key) || is_composing(&window) {
            return event.as_ptr();
        }
        // SAFETY: The button takes any sender, and none is one.
        unsafe { cancel.performClick(None) };
        ptr::null_mut()
    });
    // SAFETY: The block returns the event that it was given, or null.
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &press)
    };
    let answer = alert.runModal();
    if let Some(monitor) = monitor {
        // SAFETY: It is what adding the monitor returned, and it is removed once.
        unsafe { NSEvent::removeMonitor(&monitor) };
    }
    answer
}

/// Whether it is Esc or ⌘., also where the keyboard layout has the period only with ⌘ or Shift.
fn cancels(key: &NSEvent) -> bool {
    if held(key).is_empty() {
        return key.keyCode() == ESCAPE;
    }
    is_command_period(key)
}

pub(crate) fn is_command_period(key: &NSEvent) -> bool {
    let is_period =
        |text: Option<Retained<NSString>>| text.is_some_and(|text| text.to_string() == ".");
    held(key) == NSEventModifierFlags::Command
        && (is_period(key.characters()) || is_period(key.charactersIgnoringModifiers()))
}

/// Of those that make another key of it.
fn held(key: &NSEvent) -> NSEventModifierFlags {
    key.modifierFlags()
        & (NSEventModifierFlags::Command
            | NSEventModifierFlags::Control
            | NSEventModifierFlags::Option)
}

/// Calls `pressed` with each key that is pressed in the app from now on, before anything takes it:
/// also those that an input method gets. If it returns `true`, nothing else gets the key.
pub(crate) fn watch_keys(pressed: impl Fn(&NSEvent) -> bool + 'static) {
    let press = RcBlock::new(move |event: NonNull<NSEvent>| {
        // SAFETY: AppKit passes a valid event.
        if pressed(unsafe { event.as_ref() }) {
            std::ptr::null_mut()
        } else {
            event.as_ptr()
        }
    });
    // SAFETY: The block returns the event that it was given, or null.
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &press)
    };
    // It stays as long as the app.
    mem::forget(monitor);
}

/// Has Tab and ⇧Tab follow the controls that are there when they are pressed, in the app's windows
/// and their sheets. A window alone does not notice a control that SwiftUI draws by itself.
pub(crate) fn keep_tab_order(mtm: MainThreadMarker) {
    watch_keys(move |key| {
        if let Some(window) = key.window(mtm)
            && moves_focus(key, &window)
        {
            // The order follows from where the controls are.
            window.layoutIfNeeded();
            window.recalculateKeyViewLoop();
        }
        false
    });
}

/// Whether the user is in the middle of a word that an input method makes.
pub(crate) fn is_composing(window: &NSWindow) -> bool {
    let responder = window.firstResponder();
    let text = responder.and_then(|responder| responder.downcast::<NSTextView>().ok());
    text.is_some_and(|text| text.hasMarkedText()) || shells::is_composing()
}

fn moves_focus(key: &NSEvent, window: &NSWindow) -> bool {
    // In a shell Tab is for the program.
    let wanted = if shells::has_focus() {
        NSEventModifierFlags::Control
    } else {
        NSEventModifierFlags::empty()
    };
    key.keyCode() == TAB
        && held(key) == wanted
        && (window.autorecalculatesKeyViewLoop() || window.sheetParent().is_some())
        && !is_composing(window)
}

/// Asks what to do about something that wrote `output`, and returns the position of the answer.
/// Return stands for the first choice, which has to be a safe one, and Esc and ⌘. for the one that
/// is `Cancel`, if any. Runs a nested event loop, so hold no borrow.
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
    let mut cancel = None;
    for choice in choices {
        let (Choice::Safe { label: name }
        | Choice::Cancel { label: name }
        | Choice::Destructive { label: name }) = choice;
        let button = alert.addButtonWithTitle(&NSString::from_str(name));
        match choice {
            Choice::Safe { .. } => {}
            Choice::Cancel { .. } => cancel = Some(button),
            Choice::Destructive { .. } => {
                button.setHasDestructiveAction(true);
                button.setKeyEquivalent(&NSString::from_str(""));
            }
        }
    }
    // One that is named Cancel only gets Esc by itself.
    if let Some(first) = alert.buttons().firstObject() {
        first.setKeyEquivalent(&NSString::from_str("\r"));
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
    let answer = run_with_cancel(mtm, &alert, cancel);
    usize::try_from(answer - NSAlertFirstButtonReturn).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use objc2::ClassType as _;
    use objc2_app_kit::NSEventType;
    use objc2_foundation::NSPoint;

    use super::*;

    #[test]
    fn only_esc_and_command_period_cancel() {
        let none = NSEventModifierFlags::empty();
        let command = NSEventModifierFlags::Command;
        let shift = NSEventModifierFlags::Shift;
        let caps_lock = NSEventModifierFlags::CapsLock;
        let option = NSEventModifierFlags::Option;
        for (code, modifiers, characters, plain, expected) in [
            (ESCAPE, none, "\u{1b}", "\u{1b}", true),
            (ESCAPE, caps_lock, "\u{1b}", "\u{1b}", true),
            (47, command, ".", ".", true),
            (47, command, ".", "る", true),
            (43, command | shift, ".", ".", true),
            (47, none, ".", ".", false),
            (47, command | option, ".", ".", false),
            (ESCAPE, command | option, "\u{1b}", "\u{1b}", false),
            (36, none, "\r", "\r", false),
            (12, command, "q", "q", false),
        ] {
            let key = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown,
                NSPoint::ZERO,
                modifiers,
                0.0,
                0,
                None,
                &NSString::from_str(characters),
                &NSString::from_str(plain),
                false,
                code,
            )
            .unwrap();
            assert_eq!(cancels(&key), expected, "{code} {characters:?} {plain:?}");
        }
    }

    #[test]
    fn a_logout_is_told_from_the_user_quitting() {
        let event = |reason: Option<&[u8; 4]>| {
            let (class, quit) = (u32::from_be_bytes(*b"aevt"), u32::from_be_bytes(*b"quit"));
            // SAFETY: The types are those of the method, and it takes an event without a target.
            let event: Retained<NSAppleEventDescriptor> = unsafe {
                msg_send![
                    NSAppleEventDescriptor::class(),
                    appleEventWithEventClass: class,
                    eventID: quit,
                    targetDescriptor: None::<&NSAppleEventDescriptor>,
                    returnID: -1_i16,
                    transactionID: 0_i32,
                ]
            };
            if let Some(reason) = reason {
                let reason = u32::from_be_bytes(*reason);
                let reason = NSAppleEventDescriptor::descriptorWithEnumCode(reason);
                // SAFETY: Takes a descriptor and a keyword, which is a `u32`.
                unsafe {
                    let () = msg_send![&event, setAttributeDescriptor: &*reason, forKeyword: QUIT_REASON];
                }
            }
            event
        };
        for reason in [b"logo", b"rlgo", b"rrst", b"rsdn", b"rest", b"shut"] {
            assert!(says_end_of_login(&event(Some(reason))));
        }
        assert!(!says_end_of_login(&event(None)), "the Dock or a script");
        assert!(!says_end_of_login(&event(Some(b"quia"))), "all apps quit");
    }
}
