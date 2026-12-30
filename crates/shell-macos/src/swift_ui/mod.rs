// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Screens built in SwiftUI (`swift/UI`, module `RedshiftUI`), shown inside the window Rust owns.
//!
//! Rules at the boundary (docs/ARCHITECTURE.md):
//!
//! - Rust sends values. Calls into Swift go through [`defer_to_swift`], which runs them on a later
//!   turn of the main run loop, when no `RefCell` borrow can still be held. The one synchronous
//!   call makes a view, and Swift does not call back into Rust from it except for pure lookups.
//! - Swift sends typed [`Action`]s. `redshift_ui_action` only queues them; they run on a later turn.
//! - Queued work runs in every common run loop mode, so it keeps going inside a modal alert, menu
//!   tracking or a live resize that an earlier action started. Work runs in the order it was
//!   queued, each item once.
//! - Entry points catch panics, which would otherwise abort the app when they leave an
//!   `extern "C"` function. A panicking action is dropped and logged; the app keeps running.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, CString, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::NSView;
use objc2_core_foundation::{CFRunLoop, kCFRunLoopCommonModes};
use redshift_host::contract::{self, Action};

/// Identifies one Swift view, so its actions reach its handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ViewId(u64);

enum Queued {
    Action(ViewId, Box<Action>),
    Closed(ViewId),
    Call(Box<dyn FnOnce()>),
}

type Handler = Rc<dyn Fn(Action)>;

thread_local! {
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
    static QUEUE: RefCell<VecDeque<Queued>> = const { RefCell::new(VecDeque::new()) };
    static DRAIN_SCHEDULED: Cell<bool> = const { Cell::new(false) };
    static HANDLERS: RefCell<HashMap<ViewId, Handler>> = RefCell::new(HashMap::new());
}

/// Registers a new view and the handler for its actions.
fn register_view(handler: impl Fn(Action) + 'static) -> ViewId {
    let id = ViewId(NEXT_ID.replace(NEXT_ID.get() + 1));
    HANDLERS.with_borrow_mut(|handlers| handlers.insert(id, Rc::new(handler)));
    id
}

/// Closes a view from Rust: its actions are ignored from now on.
fn close_view(view: ViewId) {
    enqueue(Queued::Closed(view));
}

/// While the thread's locals are destroyed at exit, views and windows freed then still close their
/// views here; `item` is dropped, as no later turn would run it.
fn enqueue(item: Queued) {
    if QUEUE
        .try_with(|queue| queue.borrow_mut().push_back(item))
        .is_err()
    {
        return;
    }
    if DRAIN_SCHEDULED.try_with(|scheduled| !scheduled.replace(true)) == Ok(true) {
        schedule_drain();
    }
}

/// The run loop queued work runs on: the main one in the app, the test thread's in tests.
fn run_loop() -> Option<objc2_core_foundation::CFRetained<CFRunLoop>> {
    if cfg!(test) {
        CFRunLoop::current()
    } else {
        CFRunLoop::main()
    }
}

fn schedule_drain() {
    let Some(run_loop) = run_loop() else {
        DRAIN_SCHEDULED.set(false);
        return;
    };
    let block = RcBlock::new(|| {
        // Cleared first, so work queued by an item that runs a nested run loop schedules a drain
        // that runs inside it.
        DRAIN_SCHEDULED.set(false);
        drain();
    });
    // SAFETY: The run loop belongs to this thread and runs the block there; common modes include
    // the modal, event tracking and default modes.
    unsafe {
        let modes = kCFRunLoopCommonModes.map(|modes| &**modes);
        run_loop.perform_block(modes, Some(&block));
    }
    run_loop.wake_up();
}

/// Runs the queued work, each item with no borrow of the queue held.
fn drain() {
    while let Some((item, more)) = QUEUE.with_borrow_mut(|queue| {
        let item = queue.pop_front()?;
        Some((item, !queue.is_empty()))
    }) {
        // If this item runs a nested run loop, the rest of the queue runs inside it.
        if more && !DRAIN_SCHEDULED.replace(true) {
            schedule_drain();
        }
        guarded("queued work", (), || handle(item));
    }
}

fn handle(item: Queued) {
    match item {
        Queued::Action(view, action) => {
            let handler = HANDLERS.with_borrow(|handlers| handlers.get(&view).cloned());
            if let Some(handler) = handler {
                handler(*action);
            }
        }
        Queued::Closed(view) => {
            HANDLERS.with_borrow_mut(|handlers| handlers.remove(&view));
        }
        Queued::Call(call) => call(),
    }
}

/// Runs `f`, turning a panic into `fallback` and a log line.
fn guarded<R>(what: &str, fallback: R, f: impl FnOnce() -> R) -> R {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        eprintln!("swift_ui: a panic in {what} was caught at the boundary");
        fallback
    })
}

/// The only way Rust calls into Swift after a view exists: on a later turn of the main run loop,
/// in order with the queued actions.
pub(crate) fn defer_to_swift(call: impl FnOnce() + 'static) {
    enqueue(Queued::Call(Box::new(call)));
}

mod ffi {
    use std::ffi::c_void;

    unsafe extern "C" {
        pub(super) fn redshift_ui_show_gallery();
        pub(super) fn redshift_ui_set_panel_opacity(opacity: f64);
        pub(super) fn redshift_ui_sidebar_view(
            view: u64,
            json: *const u8,
            len: usize,
        ) -> *mut c_void;
        pub(super) fn redshift_ui_chat_view(view: u64, json: *const u8, len: usize) -> *mut c_void;
        pub(super) fn redshift_ui_changes_view(
            view: u64,
            json: *const u8,
            len: usize,
        ) -> *mut c_void;
        pub(super) fn redshift_ui_output_view(
            view: u64,
            json: *const u8,
            len: usize,
        ) -> *mut c_void;
        pub(super) fn redshift_ui_errands_view(
            view: u64,
            json: *const u8,
            len: usize,
        ) -> *mut c_void;
        pub(super) fn redshift_ui_settings_view(
            view: u64,
            json: *const u8,
            len: usize,
        ) -> *mut c_void;
        pub(super) fn redshift_ui_update(host: *mut c_void, json: *const u8, len: usize);
    }
}

/// Opens the design system's gallery when `REDSHIFT_DEBUG_DESIGN` is set (for development).
pub(crate) fn show_debug_gallery() {
    if std::env::var_os("REDSHIFT_DEBUG_DESIGN").is_some() {
        // SAFETY: Takes nothing and is called on the main thread, where the queue runs.
        defer_to_swift(|| unsafe { ffi::redshift_ui_show_gallery() });
    }
}

/// How much of the window color the panels of all screens lay on the window's glass.
pub(crate) fn set_panel_opacity(opacity: f64) {
    // SAFETY: Takes a value and is called on the main thread, where the queue runs.
    defer_to_swift(move || unsafe { ffi::redshift_ui_set_panel_opacity(opacity) });
}

/// Sends `snapshot` to the Swift screen whose host view is `host`.
pub(crate) fn update_host(host: Retained<NSView>, snapshot: &impl serde::Serialize) {
    let Ok(json) = serde_json::to_vec(snapshot) else {
        return;
    };
    defer_to_swift(move || {
        // SAFETY: `host` is a host view Swift made, kept alive by this closure; `json` outlives
        // the call.
        unsafe {
            ffi::redshift_ui_update(
                Retained::as_ptr(&host).cast_mut().cast(),
                json.as_ptr(),
                json.len(),
            );
        }
    });
}

/// A Swift view placed in an AppKit hierarchy. Dropping it closes the view.
pub(crate) struct SwiftView {
    id: ViewId,
    pub(crate) view: Retained<NSView>,
}

impl Drop for SwiftView {
    fn drop(&mut self) {
        close_view(self.id);
    }
}

impl SwiftView {
    /// Sends a new snapshot; Swift applies it on a later turn.
    pub(crate) fn update(&self, snapshot: &impl serde::Serialize) {
        update_host(self.view.clone(), snapshot);
    }
}

/// The window's sidebar; its actions go to `handler`.
pub(crate) fn make_sidebar_view(
    snapshot: &contract::SidebarSnapshot,
    handler: impl Fn(Action) + 'static,
) -> Option<SwiftView> {
    make_view(snapshot, handler, ffi::redshift_ui_sidebar_view)
}

/// The chat beside it; its actions go to `handler`.
pub(crate) fn make_chat_view(
    snapshot: &contract::ChatSnapshot,
    handler: impl Fn(Action) + 'static,
) -> Option<SwiftView> {
    make_view(snapshot, handler, ffi::redshift_ui_chat_view)
}

/// The changes beside the chat; its actions go to `handler`.
pub(crate) fn make_changes_view(
    snapshot: &contract::ChangesSnapshot,
    handler: impl Fn(Action) + 'static,
) -> Option<SwiftView> {
    make_view(snapshot, handler, ffi::redshift_ui_changes_view)
}

/// The output of operations, in the place of the changes; its actions go to `handler`.
pub(crate) fn make_output_view(
    snapshot: &contract::OutputSnapshot,
    handler: impl Fn(Action) + 'static,
) -> Option<SwiftView> {
    make_view(snapshot, handler, ffi::redshift_ui_output_view)
}

/// What bots do for the agent, in the same place; its actions go to `handler`.
pub(crate) fn make_errands_view(
    snapshot: &contract::ErrandsSnapshot,
    handler: impl Fn(Action) + 'static,
) -> Option<SwiftView> {
    make_view(snapshot, handler, ffi::redshift_ui_errands_view)
}

/// The content of the settings window; its actions go to `handler`.
pub(crate) fn make_settings_view(
    snapshot: &contract::SettingsSnapshot,
    handler: impl Fn(Action) + 'static,
) -> Option<SwiftView> {
    make_view(snapshot, handler, ffi::redshift_ui_settings_view)
}

/// `constructor` takes a view ID and a JSON snapshot.
fn make_view(
    snapshot: &impl serde::Serialize,
    handler: impl Fn(Action) + 'static,
    constructor: unsafe extern "C" fn(u64, *const u8, usize) -> *mut c_void,
) -> Option<SwiftView> {
    let id = register_view(handler);
    let view = serde_json::to_vec(snapshot).ok().and_then(|json| {
        // SAFETY: The constructor reads `len` bytes of `json` and returns a +1 retained NSView,
        // or null.
        unsafe { Retained::from_raw(constructor(id.0, json.as_ptr(), json.len()).cast::<NSView>()) }
    });
    let Some(view) = view else {
        eprintln!(
            "swift_ui: no view for {}",
            std::any::type_name_of_val(snapshot)
        );
        close_view(id);
        return None;
    };
    Some(SwiftView { id, view })
}

// Entry points Swift calls (swift/UI/Bridge/redshift_ui.h).

/// Queues an action from view `view`.
///
/// # Safety
///
/// `json` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_action(view: u64, json: *const u8, len: usize) {
    guarded("redshift_ui_action", (), || {
        // SAFETY: The caller passes `len` readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(json, len) };
        match serde_json::from_slice::<Action>(bytes) {
            Ok(action) => enqueue(Queued::Action(ViewId(view), Box::new(action))),
            Err(error) => eprintln!("swift_ui: unreadable action: {error}"),
        }
    });
}

/// Queues the end of view `view`.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_ui_view_closed(view: u64) {
    guarded("redshift_ui_view_closed", (), || {
        enqueue(Queued::Closed(ViewId(view)));
    });
}

/// The UI string `key` in the app's language, with Fluent arguments from a JSON object. A pure
/// lookup, so Swift may call it at any time. Free the result with `redshift_ui_free_string`.
///
/// # Safety
///
/// `key` is a NUL-terminated string; `args` is null or one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_text(key: *const c_char, args: *const c_char) -> *mut c_char {
    guarded("redshift_ui_text", std::ptr::null_mut(), || {
        // SAFETY: The caller passes NUL-terminated strings.
        let key = unsafe { CStr::from_ptr(key) }.to_string_lossy();
        let args = (!args.is_null())
            .then(|| {
                // SAFETY: As above.
                unsafe { CStr::from_ptr(args) }
                    .to_string_lossy()
                    .into_owned()
            })
            .and_then(|json| {
                serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&json).ok()
            });
        let text = match args {
            Some(map) => {
                let mut fluent = redshift_host::i18n::FluentArgs::new();
                for (name, value) in map {
                    match value {
                        serde_json::Value::Number(n) => {
                            fluent.set(name, n.as_f64().unwrap_or_default());
                        }
                        serde_json::Value::String(s) => fluent.set(name, s),
                        other => fluent.set(name, other.to_string()),
                    }
                }
                redshift_host::i18n::text(&key, Some(&fluent))
            }
            None => redshift_host::i18n::text(&key, None),
        };
        CString::new(text).unwrap_or_default().into_raw()
    })
}

/// Frees a string from `redshift_ui_text`.
///
/// # Safety
///
/// `text` came from `redshift_ui_text` and is freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_free_string(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: The caller passes a string from CString::into_raw, once.
        drop(unsafe { CString::from_raw(text) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue_from_swift(view: ViewId, action: &Action) {
        let json = serde_json::to_vec(action).unwrap();
        // SAFETY: `json` is readable for its length.
        unsafe { redshift_ui_action(view.0, json.as_ptr(), json.len()) };
    }

    #[test]
    fn actions_wait_for_borrows_to_end() {
        let state = Rc::new(RefCell::new(0));
        let shared = state.clone();
        let view = register_view(move |_| *shared.borrow_mut() += 1);
        {
            let _borrow = state.borrow_mut();
            queue_from_swift(view, &Action::AddProject);
        }
        assert_eq!(*state.borrow(), 0, "only queued");
        drain();
        assert_eq!(*state.borrow(), 1);
        close_view(view);
        queue_from_swift(view, &Action::AddProject);
        drain();
        assert_eq!(*state.borrow(), 1, "a closed view asks for nothing");
    }

    /// Work queued before an action that opens a nested run loop runs inside it, even when
    /// nothing new is queued meanwhile.
    #[test]
    fn queued_work_runs_inside_a_nested_loop_it_waits_behind() {
        use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};
        fn run(seconds: f64) {
            // SAFETY: Reads a Foundation constant.
            let mode = unsafe { NSDefaultRunLoopMode };
            NSRunLoop::currentRunLoop()
                .runMode_beforeDate(mode, &NSDate::dateWithTimeIntervalSinceNow(seconds));
        }
        let log = Rc::new(RefCell::new(Vec::new()));
        let seen = log.clone();
        let id = register_view(move |action| match action {
            Action::AddProject => {
                seen.borrow_mut().push("open");
                run(0.2);
                seen.borrow_mut().push("closed");
            }
            Action::NextWaiting => seen.borrow_mut().push("next"),
            _ => {}
        });
        queue_from_swift(id, &Action::AddProject);
        queue_from_swift(id, &Action::NextWaiting);
        run(0.5);
        assert_eq!(*log.borrow(), vec!["open", "next", "closed"]);
    }

    #[test]
    fn a_panicking_action_is_contained() {
        let view = register_view(|action| {
            assert!(action != Action::AddProject, "deliberate test panic");
        });
        let after = Rc::new(Cell::new(false));
        let flag = after.clone();
        let next = register_view(move |_| flag.set(true));
        queue_from_swift(view, &Action::AddProject);
        queue_from_swift(next, &Action::NextWaiting);
        drain();
        assert!(after.get(), "actions after the panic still run");
    }

    #[test]
    fn unreadable_actions_are_dropped() {
        let json = br#"{"type":"noSuchAction"}"#;
        // SAFETY: `json` is readable for its length.
        unsafe { redshift_ui_action(1, json.as_ptr(), json.len()) };
        assert!(QUEUE.with_borrow(VecDeque::is_empty), "nothing queued");
    }
}
