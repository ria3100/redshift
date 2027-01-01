// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! For checking the app without its window in front: with `REDSHIFT_DEBUG_ACTIONS` set, a debug
//! build stays in the background and runs each line of its standard input as an action of a
//! screen (the JSON of `Action`). `write` also shows what it writes, as if typed. The line
//! `drafts` prints what the screen has of what the user is writing, `guard` what the user can do
//! about approvals, `show-waiting` scrolls to them, `message` goes to the message field, `find`,
//! `find next`, `find previous` and `report` (a problem) are those of the menu, `scrolled` prints how
//! far everything is that scrolls, `quit` quits, and `quit when done` does that once the work is done.
//!
//! For other machines: `machines` prints how it stands with them, `machines add <destination>` begins
//! to add one, `machines agree <fingerprint>` takes the key if it is this one, `machines cancel` gives
//! that up, and `machines remove <id>`, `machines connect <id>` and `machines start <id>` are about one in the
//! list.
//!
//! For the text fields of the window, without real keys: `fields` prints them and which one has the
//! keyboard, `focus <number>` gives it to one, `type <text>` types there (`\n` begins a line),
//! `erase` empties it, and `compose <text>` leaves that as an input method does before the user
//! accepts it.

use std::sync::LazyLock;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{
    NSApplication, NSScrollView, NSTextField, NSTextInputClient, NSTextView, NSView, NSWindow,
};
use objc2_foundation::{NSNotFound, NSRange, NSString};
use redshift_os::on_main;
use redshift_protocol::arguments::AS_FAR;
use redshift_protocol::contract::{Action, Departure, Writing};
use redshift_protocol::message::Wish;
use redshift_screen::app::{App, Event};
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
/// or `silenced`, when macOS lets no notifications through.
pub(crate) fn previews(setting: &str) -> bool {
    static LIST: LazyLock<String> =
        LazyLock::new(|| std::env::var("REDSHIFT_DEBUG_ACCESSIBILITY").unwrap_or_default());
    LIST.split(',').any(|part| part.trim() == setting)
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
                            agreed: run::with(|app| app.menus().work.programs()),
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
                    on_main(crate::views::show_waiting);
                    continue;
                }
                "message" => {
                    on_main(crate::swift_ui::go_to_message);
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
                    on_main(move || crate::views::find(step));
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
            if is_for_fields(&line) {
                on_main(move || defer_to_swift(move || use_fields(&line)));
                continue;
            }
            match serde_json::from_str::<Action>(&line) {
                Ok(Action::Write { session, writing }) => on_main(move || write(session, writing)),
                Ok(action) => on_main(move || crate::app::perform(action)),
                Err(error) => eprintln!("redshift: unreadable action: {error}"),
            }
        }
    });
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
        if !crate::views::show_draft(&session, writing.clone(), false) {
            eprintln!("redshift: the screen could not show that");
        }
        crate::app::perform(Action::Write { session, writing });
    });
}

fn is_for_fields(line: &str) -> bool {
    let word = line.split(' ').next();
    word.is_some_and(|word| ["fields", "focus", "type", "erase", "compose"].contains(&word))
}

fn use_fields(line: &str) {
    let Some(window) = crate::app::main_window() else {
        return;
    };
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
