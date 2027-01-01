// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! For checking the app without its window in front: with `REDSHIFT_DEBUG_ACTIONS` set, a debug
//! build stays in the background and runs each line of its standard input as an action of a
//! screen (the JSON of `Action`). `write` also shows what it writes, as if typed. The line
//! `drafts` prints what the screen has of what the user is writing, `guard` what the user can do
//! about approvals, `show-waiting` scrolls to them, `message` goes to the message field, `find`,
//! `find next`, `find previous` and `report` (a problem) are those of the menu, `scrolled` prints how
//! far everything is that scrolls, `scroll to end` shows the end of the settings, `quit` quits, and `quit when done` does that once the work is done.
//!
//! For other machines: `machines` prints how it stands with them, `machines add <destination>` begins
//! to add one, `machines agree <fingerprint>` takes the key if it is this one, `machines cancel` gives
//! that up, and `machines remove <id>`, `machines connect <id>` and `machines start <id>` are about one in the
//! list.
//!
//! For the text fields of the window, without real keys: `fields` prints them and which one has the
//! keyboard, `focus <number>` gives it to one, `type <text>` types there (`\n` begins a line),
//! `erase` empties it, and `compose <text>` leaves that as an input method does before the user
//! accepts it. An open sheet goes before the window.
//!
//! After `tell controls`, `controls` prints what VoiceOver finds in all windows, and `press <label>` presses the last of it
//! that is called so. `key return` and `key escape` go to the settings or their sheet, as if pressed.
//!
//! `edit key undo` presses ⌘Z in the window and `edit key <character>` that, and `edit menu` prints what is in that menu.

use std::sync::LazyLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, Message, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSScrollView, NSTextField,
    NSTextInputClient, NSTextView, NSView, NSWindow,
};
use objc2_foundation::{
    NSArray, NSNotFound, NSNumber, NSPoint, NSRange, NSRect, NSSize, NSString, ns_string,
};
use redshift_os::on_main;
use redshift_protocol::arguments::AS_FAR;
use redshift_protocol::contract::{Action, Departure, Writing};
use redshift_protocol::message::Wish;
use redshift_screen::app::{App, Event};
use redshift_screen::hosts::HostId;
use redshift_screen::{leaving, machine};

use crate::run;
use crate::swift_ui::{Finding, defer_to_swift};

pub(crate) fn reads_actions() -> bool {
    static READS: LazyLock<bool> = LazyLock::new(|| {
        cfg!(debug_assertions) && std::env::var_os("REDSHIFT_DEBUG_ACTIONS").is_some()
    });
    *READS
}

/// Whether this app counts as one on another Mac: the host goes on without it.
pub(crate) fn is_far() -> bool {
    AS_FAR.is_some_and(|far| std::env::args_os().any(|argument| argument == far))
}

/// Whether `REDSHIFT_DEBUG_ACCESSIBILITY` asks to look as with `setting` on (`opaque`, `contrast`),
/// or `silenced`, when macOS lets no notifications through. Only in a debug build.
pub(crate) fn previews(setting: &str) -> bool {
    static LIST: LazyLock<String> =
        LazyLock::new(|| std::env::var("REDSHIFT_DEBUG_ACCESSIBILITY").unwrap_or_default());
    cfg!(debug_assertions) && LIST.split(',').any(|part| part.trim() == setting)
}

pub(crate) fn start() {
    if !reads_actions() {
        return;
    }
    std::thread::spawn(|| {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            match line.as_str() {
                "drafts" => {
                    on_main(|| eprintln!("drafts {}", run::with(App::debug_drafts)));
                    continue;
                }
                "quit when done" => {
                    on_main(|| {
                        let wish = Wish {
                            purpose: Departure::Quit,
                            agreed: run::with(|app| app.work().programs()),
                        };
                        run::tell(Event::Leaving(leaving::Event::Departs(wish)));
                    });
                    continue;
                }
                "guard" => {
                    on_main(|| eprintln!("guard {}", run::with(App::debug_guard)));
                    continue;
                }
                "show-waiting" => {
                    on_main(|| crate::views::show_waiting(&run::with(App::front)));
                    continue;
                }
                "message" => {
                    on_main(crate::swift_ui::go_to_message);
                    continue;
                }
                "scroll to end" => {
                    on_main(scroll_to_end);
                    continue;
                }
                "scrolled" => {
                    on_main(print_scrolled);
                    continue;
                }
                "find" | "find next" | "find previous" => {
                    let step = match line.as_str() {
                        "find" => Finding::Begin,
                        "find next" => Finding::Next,
                        _ => Finding::Previous,
                    };
                    on_main(move || crate::views::find(&run::with(App::front), step));
                    continue;
                }
                "report" => {
                    on_main(|| run::tell(Event::Reports));
                    continue;
                }
                "quit" => {
                    on_main(quit);
                    continue;
                }
                _ => {}
            }
            if let Some(about) = line.strip_prefix("machines") {
                let event = about_machines(about.trim());
                on_main(move || match event {
                    Some(event) => run::tell(Event::Machine(event)),
                    None => eprintln!("machines {}", run::with(App::debug_machines)),
                });
                continue;
            }
            if let Some(key) = line.strip_prefix("key ") {
                let character = if key == "return" { "\r" } else { "\u{1b}" };
                on_main(move || press_key(character));
                continue;
            }
            if line == "tell controls" {
                on_main(tell_controls);
                continue;
            }
            if line == "controls" {
                on_main(|| eprintln!("controls {}", serde_json::json!(controls(None))));
                continue;
            }
            if let Some(label) = line.strip_prefix("press ") {
                let label = label.to_owned();
                on_main(move || eprintln!("pressed {}", !controls(Some(&label)).is_empty()));
                continue;
            }
            if is_for_fields(&line) {
                on_main(move || defer_to_swift(move || use_fields(&line)));
                continue;
            }
            act(&line);
        }
    });
}

/// Does `on <ID of a machine, or own> <action>`, or an action at the host in front.
fn act(line: &str) {
    let on = line
        .strip_prefix("on ")
        .and_then(|rest| rest.split_once(' '));
    let (on, line) = on.map_or((None, line), |(id, action)| {
        let on = match id {
            "own" => HostId::Own,
            id => HostId::Machine(id.to_owned()),
        };
        (Some(on), action)
    });
    match serde_json::from_str::<Action>(line) {
        Ok(Action::Write { session, writing }) => on_main(move || write(session, writing)),
        Ok(action) => on_main(move || {
            let on = on.clone().unwrap_or_else(|| run::with(App::front));
            crate::app::perform(&on, action);
        }),
        Err(error) => eprintln!("redshift: unreadable action: {error}"),
    }
}

fn about_machines(line: &str) -> Option<machine::Event> {
    let (what, with) = line.split_once(' ').unwrap_or((line, ""));
    let with = with.to_owned();
    Some(match what {
        "add" => machine::Event::Adds { destination: with },
        "agree" => machine::Event::Agrees { fingerprint: with },
        "cancel" => machine::Event::StopsAdding,
        "remove" => machine::Event::Removes { id: with },
        "connect" => machine::Event::Connects { id: with },
        "start" => machine::Event::Starts { id: with },
        _ => return None,
    })
}

fn print_scrolled() {
    let content = crate::app::main_window().and_then(|window| window.contentView());
    let mut areas = Vec::new();
    if let Some(content) = content {
        find_scrolled(&content, &mut areas);
    }
    eprintln!("scrolled {}", serde_json::Value::from(areas));
}

/// In the settings.
fn scroll_to_end() {
    fn scroll(view: &NSView) {
        if let Some(area) = view.downcast_ref::<NSScrollView>()
            && let Some(whole) = area.documentView()
        {
            let end = whole.frame().size.height;
            whole.scrollRectToVisible(NSRect::new(
                NSPoint::new(0.0, end - 1.0),
                NSSize::new(1.0, 1.0),
            ));
        }
        for view in view.subviews() {
            scroll(&view);
        }
    }
    if let Some(content) = crate::app::settings_window().and_then(|window| window.contentView()) {
        scroll(&content);
    }
}

fn find_scrolled(view: &NSView, areas: &mut Vec<serde_json::Value>) {
    if let Some(area) = view.downcast_ref::<NSScrollView>()
        && let Some(whole) = area.documentView()
    {
        let (shown, whole) = (area.contentView().bounds(), whole.frame().size);
        if whole.width > shown.size.width + 1.0 || whole.height > shown.size.height + 1.0 {
            areas.push(serde_json::json!({
                "at": [shown.origin.x, shown.origin.y],
                "shown": [shown.size.width, shown.size.height],
                "whole": [whole.width, whole.height],
            }));
        }
    }
    for view in view.subviews() {
        find_scrolled(&view, areas);
    }
}

fn write(session: String, writing: Writing) {
    defer_to_swift(move || {
        let front = run::with(App::front);
        if !crate::views::show_draft(&front, &session, writing.clone(), false) {
            eprintln!("redshift: the screen could not show that");
        }
        crate::app::perform(&front, Action::Write { session, writing });
    });
}

fn press_key(character: &str) {
    let Some(window) = crate::app::settings_window() else {
        return;
    };
    let window = window.attachedSheet().unwrap_or(window);
    let text = NSString::from_str(character);
    let code = if character == "\r" { 36 } else { 53 };
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::ZERO, NSEventModifierFlags::empty(), 0.0,
        window.windowNumber(), None, &text, &text, false, code,
    );
    if let Some(event) = event
        && !window.performKeyEquivalent(&event)
    {
        window.sendEvent(&event);
    }
}

fn edit(what: &str, window: &NSWindow) {
    let app = NSApplication::sharedApplication(window.mtm());
    let Some(key) = what.strip_prefix("key ") else {
        eprintln!(
            "edit {}",
            serde_json::json!(crate::menu::edit_items(window.mtm()))
        );
        return;
    };
    let (key, held) = if key == "undo" {
        ("z", NSEventModifierFlags::Command)
    } else {
        (key, NSEventModifierFlags::empty())
    };
    let text = NSString::from_str(key);
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::ZERO, held, 0.0,
        window.windowNumber(), None, &text, &text, false, u16::from(key == "z") * 6,
    );
    if let Some(event) = event {
        app.postEvent_atStart(&event, false);
    }
}

/// Has SwiftUI tell what is in its views, which it does for VoiceOver alone.
fn tell_controls() {
    if let Some(mtm) = MainThreadMarker::new() {
        let (on, name) = (
            NSNumber::new_bool(true),
            ns_string!("AXEnhancedUserInterface"),
        );
        let app = NSApplication::sharedApplication(mtm);
        // SAFETY: The application has the method, which takes a value and a string.
        let () = unsafe { msg_send![&app, accessibilitySetValue: &*on, forAttribute: name] };
    }
}

/// The labels of what VoiceOver finds. Only the one that is pressed, if `pressed` is such a label.
fn controls(pressed: Option<&str>) -> Vec<String> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for window in NSApplication::sharedApplication(mtm).windows() {
        if let Some(content) = window.contentView().filter(|_| window.isVisible()) {
            find_hosts(&content, &mut found);
        }
    }
    let Some(pressed) = pressed else {
        return found.into_iter().map(|(label, _)| label).collect();
    };
    let wanted = found.into_iter().rev().find(|(label, item)| {
        // SAFETY: It was found to have the method, which takes nothing and returns a bool.
        label == pressed && unsafe { msg_send![&**item, accessibilityPerformPress] }
    });
    wanted.into_iter().map(|(label, _)| label).collect()
}

/// Plain views tell nothing of what is in them unless VoiceOver runs.
fn find_hosts(view: &NSView, found: &mut Vec<(String, Retained<AnyObject>)>) {
    let before = found.len();
    find_controls(view, found);
    if found.len() == before {
        for view in view.subviews() {
            find_hosts(&view, found);
        }
    }
}

fn find_controls(item: &AnyObject, found: &mut Vec<(String, Retained<AnyObject>)>) {
    // SAFETY: Every object has the method, which takes a selector.
    let has = |method: Sel| unsafe { msg_send![item, respondsToSelector: method] };
    let is_whole = has(sel!(accessibilityLabel))
        && has(sel!(accessibilityPerformPress))
        && has(sel!(accessibilityChildren));
    if !is_whole {
        return;
    }
    // SAFETY: It has the methods, which take nothing and return a string and an array, or nothing.
    let (label, children): (Option<Retained<NSString>>, Option<Retained<NSArray>>) = unsafe {
        (
            msg_send![item, accessibilityLabel],
            msg_send![item, accessibilityChildren],
        )
    };
    if let Some(label) = label {
        found.push((label.to_string(), item.retain()));
    }
    for child in children.iter().flatten() {
        find_controls(&child, found);
    }
}

fn is_for_fields(line: &str) -> bool {
    let word = line.split(' ').next();
    word.is_some_and(|word| ["fields", "focus", "type", "erase", "compose", "edit"].contains(&word))
}

fn use_fields(line: &str) {
    let Some(main) = crate::app::main_window() else {
        return;
    };
    if let Some(what) = line.strip_prefix("edit ") {
        return edit(what, &main);
    }
    let windows = NSApplication::sharedApplication(main.mtm()).windows();
    let sheet = windows.iter().find_map(|window| window.attachedSheet());
    let window = sheet.unwrap_or(main);
    let mut fields = Vec::new();
    if let Some(content) = window.contentView() {
        find_fields(&content, &mut fields);
    }
    let (what, with) = line.split_once(' ').unwrap_or((line, ""));
    let typed_in = window.firstResponder();
    let typed_in = typed_in.and_then(|responder| responder.downcast::<NSTextView>().ok());
    let text = NSString::from_str(&with.replace("\\n", "\n"));
    let here = NSRange::new(NSNotFound.unsigned_abs(), 0);
    match (what, typed_in) {
        ("focus", _) => {
            let field = with.parse().ok().and_then(|index: usize| fields.get(index));
            window.makeFirstResponder(field.map(|field| &***field));
        }
        // SAFETY: It takes a string.
        ("type", Some(view)) => unsafe { view.insertText_replacementRange(&text, here) },
        ("erase", Some(view)) => {
            let all = NSRange::new(0, view.string().length());
            // SAFETY: It takes a string.
            unsafe { view.insertText_replacementRange(&NSString::new(), all) };
        }
        ("compose", Some(view)) => {
            let end = NSRange::new(text.length(), 0);
            // SAFETY: It takes a string.
            unsafe { view.setMarkedText_selectedRange_replacementRange(&text, end, here) };
        }
        _ => print_fields(&window, &fields),
    }
}

fn find_fields(view: &NSView, fields: &mut Vec<Retained<NSView>>) {
    let text = view.downcast_ref::<NSTextView>();
    let field = view.downcast_ref::<NSTextField>();
    if text.is_some_and(|text| text.isEditable() && !text.isFieldEditor())
        || field.is_some_and(NSTextField::isEditable)
    {
        fields.push(view.retain());
    }
    for view in view.subviews() {
        find_fields(&view, fields);
    }
}

fn print_fields(window: &NSWindow, fields: &[Retained<NSView>]) {
    let keyboard = window.firstResponder();
    let keyboard = keyboard.and_then(|responder| responder.downcast::<NSTextView>().ok());
    let describe = |view: &NSTextView| {
        let (selected, marked) = (view.selectedRange(), view.markedRange());
        serde_json::json!({
            "text": view.string().to_string(),
            "cursor": [selected.location, selected.length],
            "composed": if view.hasMarkedText() { marked.length } else { 0 },
            "height": view.enclosingScrollView().map(|scroll| scroll.frame().size.height),
        })
    };
    let index = keyboard.as_ref().and_then(|keyboard| {
        fields.iter().position(|field| {
            keyboard.isDescendantOf(field) || (keyboard.isFieldEditor() && has_editor(field))
        })
    });
    let all: Vec<_> = fields
        .iter()
        .map(|field| match field.downcast_ref::<NSTextView>() {
            Some(view) => describe(view),
            None => serde_json::json!({}),
        })
        .collect();
    let line = serde_json::json!({
        "fields": all,
        "keyboard": index,
        "typed": keyboard.as_deref().map(describe),
    });
    eprintln!("fields {line}");
}

/// The window's one editor for small fields is in this one.
fn has_editor(field: &NSView) -> bool {
    let field = field.downcast_ref::<NSTextField>();
    field.is_some_and(|field| field.currentEditor().is_some())
}

fn quit() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).terminate(None);
    }
}
