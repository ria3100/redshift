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

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::NSView;
use objc2_core_foundation::{CFRunLoop, kCFRunLoopCommonModes};
use redshift_protocol::contract::{Action, GuardState, MachinesSnapshot, ReportSnapshot, Writing};
use redshift_protocol::message::Part;
use redshift_screen::address;
use redshift_screen::connection::State;
use redshift_screen::hosts::HostId;
use redshift_screen::log;
use redshift_screen::put_away::Shown;

/// Identifies one Swift view, so its actions reach its handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ViewId(u64);

enum Queued {
    /// With the machine, if it is about another than the view.
    Action(ViewId, Option<HostId>, Box<Action>),
    Closed(ViewId),
    Call(Box<dyn FnOnce()>),
}

type Run = dyn Fn(&HostId, Action);

/// Takes the actions of a view, which are about this host unless they come with another.
#[derive(Clone)]
struct Handler {
    host: HostId,
    run: Rc<Run>,
}

thread_local! {
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
    static QUEUE: RefCell<VecDeque<Queued>> = const { RefCell::new(VecDeque::new()) };
    static DRAIN_SCHEDULED: Cell<bool> = const { Cell::new(false) };
    static HANDLERS: RefCell<HashMap<ViewId, Handler>> = RefCell::new(HashMap::new());
}

/// Registers a new view and the handler for its actions.
fn register_view(host: HostId, run: impl Fn(&HostId, Action) + 'static) -> ViewId {
    let id = ViewId(NEXT_ID.replace(NEXT_ID.get() + 1));
    let handler = Handler {
        host,
        run: Rc::new(run),
    };
    HANDLERS.with_borrow_mut(|handlers| handlers.insert(id, handler));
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
        Queued::Action(view, about, action) => {
            let handler = HANDLERS.with_borrow(|handlers| handlers.get(&view).cloned());
            if let Some(handler) = handler {
                (handler.run)(about.as_ref().unwrap_or(&handler.host), *action);
            }
        }
        Queued::Closed(view) => {
            HANDLERS.with_borrow_mut(|handlers| handlers.remove(&view));
        }
        Queued::Call(call) => call(),
    }
}

/// What Swift passes as a pointer and a length. The pointer to nothing can be null.
///
/// # Safety
///
/// Unless `length` is 0, `bytes` points to that many readable bytes, which stay as they are while the
/// result is used.
pub(crate) unsafe fn passed<'a>(bytes: *const u8, length: usize) -> &'a [u8] {
    if length == 0 {
        return &[];
    }
    // SAFETY: The caller sees to it.
    unsafe { std::slice::from_raw_parts(bytes, length) }
}

/// Runs `f`, turning a panic into `fallback` and a log line.
pub(crate) fn guarded<R>(what: &str, fallback: R, f: impl FnOnce() -> R) -> R {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        log::could_not_for("do what Swift asked", format_args!("a panic in {what}"));
        fallback
    })
}

/// The only way Rust calls into Swift after a view exists: on a later turn of the main run loop,
/// in order with the queued actions.
pub(crate) fn defer_to_swift(call: impl FnOnce() + 'static) {
    enqueue(Queued::Call(Box::new(call)));
}

/// Whether an action from Swift like this, about `host`, was not run yet.
pub(crate) fn is_queued(host: &HostId, is_wanted: impl Fn(&Action) -> bool) -> bool {
    let is_of_host = |view: &ViewId, about: &Option<HostId>| {
        HANDLERS.with_borrow(|all| {
            let handler = all.get(view);
            handler.is_some_and(|handler| about.as_ref().unwrap_or(&handler.host) == host)
        })
    };
    QUEUE.with_borrow(|queue| {
        let mut queue = queue.iter();
        queue.any(|item| matches!(item, Queued::Action(view, about, action) if is_of_host(view, about) && is_wanted(action)))
    })
}

mod ffi {
    use std::ffi::{c_char, c_void};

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
        pub(super) fn redshift_ui_terminal_view(
            view: u64,
            json: *const u8,
            len: usize,
        ) -> *mut c_void;
        pub(super) fn redshift_ui_errands_view(
            view: u64,
            json: *const u8,
            len: usize,
        ) -> *mut c_void;
        pub(super) fn redshift_ui_pull_view(view: u64, json: *const u8, len: usize) -> *mut c_void;
        pub(super) fn redshift_ui_settings_view(
            view: u64,
            json: *const u8,
            len: usize,
        ) -> *mut c_void;
        pub(super) fn redshift_ui_report_view(
            view: u64,
            json: *const u8,
            len: usize,
        ) -> *mut c_void;
        pub(super) fn redshift_ui_preview_view() -> *mut c_void;
        pub(super) fn redshift_ui_blank_view(
            title: *const u8,
            len: usize,
            has_sidebar: bool,
        ) -> *mut c_void;
        pub(super) fn redshift_ui_forget_completions();
        pub(super) fn redshift_ui_has_unsaved_text() -> bool;
        pub(super) fn redshift_ui_preview(host: *mut c_void, path: *const u8, len: usize);
        pub(super) fn redshift_ui_preview_text(
            host: *mut c_void,
            text: *const u8,
            len: usize,
            is_cut: bool,
        );
        pub(super) fn redshift_ui_update(host: *mut c_void, json: *const u8, len: usize) -> bool;
        pub(super) fn redshift_ui_show_connection(
            host: *mut c_void,
            is_open: bool,
            is_missing: bool,
            silence: u8,
        );
        pub(super) fn redshift_ui_show_icons(
            machine: *const c_char,
            json: *const u8,
            len: usize,
        ) -> bool;
        pub(super) fn redshift_ui_show_machines(json: *const u8, len: usize);
        pub(super) fn redshift_ui_show_put_away(json: *const u8, len: usize, has_keys: bool);
        pub(super) fn redshift_ui_show_waiting_count(count: u32);
        pub(super) fn redshift_ui_show_not_done(host: *mut c_void, json: *const u8, len: usize);
        pub(super) fn redshift_ui_show_picture(
            path: *const u8,
            path_len: usize,
            data: *const u8,
            len: usize,
        );
        pub(super) fn redshift_ui_set_notifications_blocked(on: bool);
        pub(super) fn redshift_ui_show_draft(
            host: *mut c_void,
            json: *const u8,
            len: usize,
            goes_on: bool,
        ) -> bool;
        pub(super) fn redshift_ui_show_guard(
            host: *mut c_void,
            json: *const u8,
            len: usize,
        ) -> bool;
        pub(super) fn redshift_ui_show_waiting(host: *mut c_void);
        pub(super) fn redshift_ui_show_question(host: *mut c_void);
        pub(super) fn redshift_ui_choose_effort(host: *mut c_void);
        pub(super) fn redshift_ui_go_to_message();
        pub(super) fn redshift_ui_find(host: *mut c_void, step: u8);
        pub(super) fn redshift_ui_shell_changed(view: *mut c_void);
        pub(super) fn redshift_ui_shell_find(view: *mut c_void, step: u8);
        pub(super) fn redshift_ui_shell_take_keyboard(view: *mut c_void);
    }
}

/// Opens the design system's gallery in a debug build with `REDSHIFT_DEBUG_DESIGN`.
pub(crate) fn show_debug_gallery() {
    if cfg!(debug_assertions) && std::env::var_os("REDSHIFT_DEBUG_DESIGN").is_some() {
        // SAFETY: Takes nothing and is called on the main thread, where the queue runs.
        defer_to_swift(|| unsafe { ffi::redshift_ui_show_gallery() });
    }
}

/// How much of the window color the panels of all screens lay on the window's glass.
pub(crate) fn set_panel_opacity(opacity: f64) {
    // SAFETY: Takes a value and is called on the main thread, where the queue runs.
    defer_to_swift(move || unsafe { ffi::redshift_ui_set_panel_opacity(opacity) });
}

/// Shows a snapshot in the view that Swift made for its part. Only for what [`defer_to_swift`]
/// runs. Returns whether Swift could read it.
pub(crate) fn update(view: &NSView, json: &str) -> bool {
    // SAFETY: `view` is a host view Swift made, and `json` outlives the call.
    unsafe { ffi::redshift_ui_update(pointer(view), json.as_ptr(), json.len()) }
}

/// What `view` shows of the connection with its host. As [`update`], this and the next two are only
/// for what [`defer_to_swift`] runs.
pub(crate) fn show_connection(view: &NSView, state: State) {
    let silence = state.silence as u8;
    // SAFETY: `view` is a host view that Swift made.
    unsafe {
        ffi::redshift_ui_show_connection(pointer(view), state.is_open, state.is_missing, silence);
    };
}

/// Has all views draw these icons of the projects of `host`. Returns whether they could be read.
pub(crate) fn show_icons(host: &HostId, json: &str) -> bool {
    let machine = match host {
        HostId::Own => None,
        HostId::Machine(id) => CString::new(id.as_str()).ok(),
    };
    let machine = machine.as_ref().map_or(std::ptr::null(), |id| id.as_ptr());
    // SAFETY: `machine` and `json` outlive the call, which is on the main thread, where the queue runs.
    unsafe { ffi::redshift_ui_show_icons(machine, json.as_ptr(), json.len()) }
}

/// Has the chat say why the last thing that the user did does not come about.
pub(crate) fn show_not_done(chat: &NSView, words: Option<&str>) {
    let json = serde_json::json!(words).to_string();
    // SAFETY: `chat` is the host view that Swift made, and `json` outlives the call.
    unsafe { ffi::redshift_ui_show_not_done(pointer(chat), json.as_ptr(), json.len()) };
}

pub(crate) fn show_put_away(shown: Option<&Shown>) {
    let has_keys = shown.is_some_and(|shown| shown.has_keys);
    match serde_json::to_vec(&shown.map(|shown| &shown.notice)) {
        // SAFETY: `json` outlives the call, which is on the main thread, where the queue runs.
        Ok(json) => unsafe {
            ffi::redshift_ui_show_put_away(json.as_ptr(), json.len(), has_keys);
        },
        Err(error) => log::could_not_for("show what can be undone", error),
    }
}

/// How many other sessions wait for the user.
pub(crate) fn show_waiting_count(count: u32) {
    // SAFETY: This is the main thread, where the queue runs.
    unsafe { ffi::redshift_ui_show_waiting_count(count) };
}

/// Shows a small picture where the image at `path` is.
pub(crate) fn show_picture(path: String, data: Vec<u8>) {
    // SAFETY: `path` and `data` outlive the call, which is on the main thread, where the queue runs.
    defer_to_swift(move || unsafe {
        ffi::redshift_ui_show_picture(path.as_ptr(), path.len(), data.as_ptr(), data.len());
    });
}

/// The other machines, for the settings.
pub(crate) fn show_machines(machines: &MachinesSnapshot) {
    match serde_json::to_vec(machines) {
        // SAFETY: `json` outlives the call, which is on the main thread, where the queue runs.
        Ok(json) => unsafe { ffi::redshift_ui_show_machines(json.as_ptr(), json.len()) },
        Err(error) => log::could_not_for("show the other machines", error),
    }
}

/// Makes the content of the window that shows a file.
pub(crate) fn make_preview() -> Option<Retained<NSView>> {
    // SAFETY: Returns a +1 retained NSView, or null, and is called on the main thread.
    unsafe { Retained::from_raw(ffi::redshift_ui_preview_view().cast()) }
}

/// Makes what shows in the place of a chat until that comes. The sidebar is beside it or not.
pub(crate) fn make_blank(title: &str, has_sidebar: bool) -> Option<Retained<NSView>> {
    // SAFETY: Returns a +1 retained NSView, or null, and is called on the main thread; `title` outlives
    // the call.
    unsafe {
        let view = ffi::redshift_ui_blank_view(title.as_ptr(), title.len(), has_sidebar);
        Retained::from_raw(view.cast())
    }
}

/// What a host offered for what is typed is not for the chat of another.
pub(crate) fn forget_completions() {
    // SAFETY: Takes nothing and is called on the main thread, where the queue runs.
    unsafe { ffi::redshift_ui_forget_completions() };
}

/// Whether a sheet has something that the user typed and did not save.
pub(crate) fn has_unsaved_text() -> bool {
    // SAFETY: Takes nothing and is called on the main thread, as AppKit asks the app to quit there.
    unsafe { ffi::redshift_ui_has_unsaved_text() }
}

/// Shows the file at `path` in a view of [`make_preview`].
pub(crate) fn preview(view: &NSView, path: &str) {
    // SAFETY: `view` is of `make_preview`, and `path` outlives the call.
    unsafe { ffi::redshift_ui_preview(pointer(view), path.as_ptr(), path.len()) };
}

/// Shows `text` there, which is only the start of a file if it `is_cut`.
pub(crate) fn preview_text(view: &NSView, text: &str, is_cut: bool) {
    // SAFETY: `view` is of `make_preview`, and `text` outlives the call.
    unsafe { ffi::redshift_ui_preview_text(pointer(view), text.as_ptr(), text.len(), is_cut) };
}

/// Whether macOS lets no notifications of the app through, for the settings to tell.
pub(crate) fn set_notifications_blocked(on: bool) {
    // SAFETY: Takes a value and is called on the main thread.
    unsafe { ffi::redshift_ui_set_notifications_blocked(on) };
}

/// Shows what the user is writing. Returns whether the view could.
pub(crate) fn show_draft(view: &NSView, session: &str, writing: Writing, goes_on: bool) -> bool {
    let session = session.to_owned();
    match serde_json::to_vec(&Action::Write { session, writing }) {
        // SAFETY: `view` is a host view that Swift made, and `json` outlives the call.
        Ok(json) => unsafe {
            ffi::redshift_ui_show_draft(pointer(view), json.as_ptr(), json.len(), goes_on)
        },
        Err(error) => {
            log::could_not_for("show a draft", error);
            false
        }
    }
}

/// What the user can do about approvals in the chat now. Returns whether the view could show it.
pub(crate) fn show_guard(chat: &NSView, state: &GuardState) -> bool {
    match serde_json::to_vec(state) {
        // SAFETY: `chat` is the host view that Swift made, and `json` outlives the call.
        Ok(json) => unsafe {
            ffi::redshift_ui_show_guard(pointer(chat), json.as_ptr(), json.len())
        },
        Err(error) => {
            log::could_not_for("show what guards approvals", error);
            false
        }
    }
}

/// Shows something else in the report that `view` has. Returns whether the view could.
pub(crate) fn show_report(view: &NSView, report: &ReportSnapshot) -> bool {
    serde_json::to_string(report).is_ok_and(|json| update(view, &json))
}

/// Scrolls the chat to what waits for the user.
pub(crate) fn show_waiting(chat: Retained<NSView>) {
    // SAFETY: `chat` is the host view that Swift made, and is kept until then.
    defer_to_swift(move || unsafe { ffi::redshift_ui_show_waiting(pointer(&chat)) });
}

/// Takes the keyboard to the question that the keys are about.
pub(crate) fn show_question(chat: Retained<NSView>) {
    // SAFETY: `chat` is the host view that Swift made, and is kept until then.
    defer_to_swift(move || unsafe { ffi::redshift_ui_show_question(pointer(&chat)) });
}

/// Opens the choices of how much the agent thinks.
pub(crate) fn choose_effort(chat: Retained<NSView>) {
    // SAFETY: `chat` is the host view that Swift made, and is kept until then.
    defer_to_swift(move || unsafe { ffi::redshift_ui_choose_effort(pointer(&chat)) });
}

/// Takes the keyboard to the message field of the chat, if there is one.
pub(crate) fn go_to_message() {
    // SAFETY: Takes nothing and is called on the main thread, where the queue runs.
    defer_to_swift(|| unsafe { ffi::redshift_ui_go_to_message() });
}

/// What the user does about a text that they look for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Finding {
    /// Opens the field, or selects what is in it.
    Begin,
    Next,
    Previous,
}

/// Looks for a text in the conversation that `chat` shows.
pub(crate) fn find(chat: Retained<NSView>, step: Finding) {
    // SAFETY: `chat` is the host view that Swift made, and is kept until then.
    defer_to_swift(move || unsafe { ffi::redshift_ui_find(pointer(&chat), step as u8) });
}

/// There is something new in the shell that `view` shows, a view that `redshift_shell_open` was given
/// and that is not closed. Only for what [`defer_to_swift`] runs.
pub(crate) fn shell_changed(view: *mut std::ffi::c_void) {
    // SAFETY: The view is there until it closes the shell.
    unsafe { ffi::redshift_ui_shell_changed(view) };
}

/// Looks for a text in the shell that `view` shows, a view as for [`shell_changed`]. Only for what
/// [`defer_to_swift`] runs.
pub(crate) fn shell_finds(view: *mut std::ffi::c_void, step: Finding) {
    // SAFETY: The view is there until it closes the shell.
    unsafe { ffi::redshift_ui_shell_find(view, step as u8) };
}

/// The user is to type into the shell that `view` shows, a view as for [`shell_changed`]. Only for
/// what [`defer_to_swift`] runs.
pub(crate) fn shell_takes_keyboard(view: *mut std::ffi::c_void) {
    // SAFETY: The view is there until it closes the shell.
    unsafe { ffi::redshift_ui_shell_take_keyboard(view) };
}

fn pointer(view: &NSView) -> *mut std::ffi::c_void {
    std::ptr::from_ref(view).cast_mut().cast()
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

/// Makes a view of Swift from its ID and the `len` bytes of the JSON that it shows first.
type Constructor = unsafe extern "C" fn(u64, *const u8, usize) -> *mut std::ffi::c_void;

impl SwiftView {
    /// Shows the snapshot `json` that `host` has for `part` first; its actions go to `handler`.
    pub(crate) fn new(
        host: HostId,
        part: Part,
        json: &str,
        handler: impl Fn(&HostId, Action) + 'static,
    ) -> Option<Self> {
        let constructor: Constructor = match part {
            Part::Sidebar => ffi::redshift_ui_sidebar_view,
            Part::Chat => ffi::redshift_ui_chat_view,
            Part::Changes => ffi::redshift_ui_changes_view,
            Part::Terminal => ffi::redshift_ui_terminal_view,
            Part::Errands => ffi::redshift_ui_errands_view,
            Part::Pull => ffi::redshift_ui_pull_view,
            Part::Settings => ffi::redshift_ui_settings_view,
            Part::Icons | Part::Unknown => return None,
        };
        Self::make(host, constructor, json, handler)
    }

    /// The report of a problem, which the app makes itself.
    pub(crate) fn of_report(
        report: &ReportSnapshot,
        handler: impl Fn(&HostId, Action) + 'static,
    ) -> Option<Self> {
        let json = serde_json::to_string(report).ok()?;
        Self::make(HostId::Own, ffi::redshift_ui_report_view, &json, handler)
    }

    fn make(
        host: HostId,
        constructor: Constructor,
        json: &str,
        handler: impl Fn(&HostId, Action) + 'static,
    ) -> Option<Self> {
        let id = register_view(host, handler);
        // SAFETY: The constructor reads `len` bytes of `json` and returns a +1 retained NSView, or
        // null.
        let view = unsafe {
            Retained::from_raw(constructor(id.0, json.as_ptr(), json.len()).cast::<NSView>())
        };
        let Some(view) = view else {
            log::could_not_for("make a view", "Swift could not read what it is to show");
            close_view(id);
            return None;
        };
        Some(Self { id, view })
    }
}

// Entry points Swift calls (swift/UI/Bridge/redshift_ui.h).

/// Queues an action from view `view`. `machine` is the ID of the one that it is about, or null if that is
/// the one of the view.
///
/// # Safety
///
/// `machine` is null or a C string, and `json` points to `len` readable bytes, if there are any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_action(
    view: u64,
    machine: *const c_char,
    json: *const u8,
    len: usize,
) {
    guarded("redshift_ui_action", (), || {
        // SAFETY: The caller passes `len` readable bytes.
        let bytes = unsafe { passed(json, len) };
        let about = (!machine.is_null()).then(|| {
            // SAFETY: The caller passes a C string if it is not null.
            let id = unsafe { CStr::from_ptr(machine) };
            HostId::Machine(id.to_string_lossy().into_owned())
        });
        match serde_json::from_slice::<Action>(bytes) {
            Ok(Action::Unknown) => log::could_not_for("read an action of Swift", "it is unknown"),
            Ok(action) => enqueue(Queued::Action(ViewId(view), about, Box::new(action))),
            Err(error) => log::could_not_for("read an action of Swift", error),
        }
    });
}

/// Puts `len` bytes of UTF-8 on the clipboard.
///
/// # Safety
///
/// `text` points to `len` readable bytes, if there are any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_copy(text: *const u8, len: usize) {
    guarded("redshift_ui_copy", (), || {
        // SAFETY: The caller passes `len` readable bytes.
        let bytes = unsafe { passed(text, len) };
        crate::front::copy(&String::from_utf8_lossy(bytes));
    });
}

/// Whether the address may be opened. A pure rule, so Swift may ask at any time.
///
/// # Safety
///
/// `address` points to `len` readable bytes, if there are any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_can_open(address: *const u8, len: usize) -> bool {
    guarded("redshift_ui_can_open", false, || {
        // SAFETY: The caller passes `len` readable bytes.
        let bytes = unsafe { passed(address, len) };
        std::str::from_utf8(bytes).is_ok_and(address::can_open)
    })
}

/// The place of the file that a link to `text` leads to, or that `text` means as code. Null if it means
/// none. Free the result with `redshift_ui_free_string`.
///
/// # Safety
///
/// `text` points to `len` readable bytes, if there are any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_file_in(
    text: *const u8,
    len: usize,
    is_link: bool,
) -> *mut c_char {
    guarded("redshift_ui_file_in", std::ptr::null_mut(), || {
        // SAFETY: The caller passes `len` readable bytes.
        let text = std::str::from_utf8(unsafe { passed(text, len) }).unwrap_or_default();
        let place = if is_link {
            address::file_of_link(text)
        } else {
            address::file_in_code(text).map(str::to_owned)
        };
        let place = place.and_then(|place| CString::new(place).ok());
        place.map_or(std::ptr::null_mut(), CString::into_raw)
    })
}

/// Opens the address on a later turn of the main run loop, if it may be opened.
///
/// # Safety
///
/// `address` points to `len` readable bytes, if there are any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_open(address: *const u8, len: usize) {
    guarded("redshift_ui_open", (), || {
        // SAFETY: The caller passes `len` readable bytes.
        let bytes = unsafe { passed(address, len) };
        let address = String::from_utf8_lossy(bytes).into_owned();
        redshift_os::on_main(move || crate::front::open_url(&address));
    });
}

/// The user sees an image that goes with a message of the session. Queued.
///
/// # Safety
///
/// Both point to as many readable bytes as said, if there are any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_sees_image(
    session: *const u8,
    session_len: usize,
    path: *const u8,
    path_len: usize,
) {
    guarded("redshift_ui_sees_image", (), || {
        // SAFETY: The caller passes as many readable bytes as it says.
        let (session, path) = unsafe { (passed(session, session_len), passed(path, path_len)) };
        let [session, path] =
            [session, path].map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        let sees = redshift_screen::app::Event::SeesImage { session, path };
        enqueue(Queued::Call(Box::new(move || crate::run::tell(sees))));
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
                let mut fluent = redshift_i18n::FluentArgs::new();
                for (name, value) in map {
                    match value {
                        serde_json::Value::Number(n) => {
                            fluent.set(name, n.as_f64().unwrap_or_default());
                        }
                        serde_json::Value::String(s) => fluent.set(name, s),
                        other => fluent.set(name, other.to_string()),
                    }
                }
                redshift_i18n::text(&key, Some(&fluent))
            }
            None => redshift_i18n::text(&key, None),
        };
        CString::new(text).unwrap_or_default().into_raw()
    })
}

/// `text` with every character that would not show as its code, or null if it has none. A pure
/// lookup, as `redshift_ui_text`. Free the result with `redshift_ui_free_string`.
///
/// # Safety
///
/// `text` points to `len` readable bytes, if there are any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_visible(text: *const u8, len: usize) -> *mut c_char {
    guarded("redshift_ui_visible", std::ptr::null_mut(), || {
        // SAFETY: The caller passes readable bytes.
        let text = String::from_utf8_lossy(unsafe { passed(text, len) });
        match redshift_screen::visible(&text) {
            Cow::Borrowed(_) => std::ptr::null_mut(),
            Cow::Owned(shown) => CString::new(shown).unwrap_or_default().into_raw(),
        }
    })
}

/// Frees a string from `redshift_ui_text`, `redshift_ui_visible` or `redshift_ui_file_in`.
///
/// # Safety
///
/// `text` came from one of them and is freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_free_string(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: The caller passes a string from CString::into_raw, once.
        drop(unsafe { CString::from_raw(text) });
    }
}

/// `RedshiftTyped` in `redshift_ui.h`.
#[repr(C)]
pub struct Typed {
    start: usize,
    is_command: bool,
    needs_space: bool,
}

/// What can be completed at the end of the text `before` an insertion point. Returns whether there is
/// something, and writes only then. A pure lookup, as `redshift_ui_text`.
///
/// # Safety
///
/// `before` points to `len` readable bytes, if there are any, and `typed` to a writable `Typed`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_typed(
    before: *const u8,
    len: usize,
    typed: *mut Typed,
) -> bool {
    guarded("redshift_ui_typed", false, || {
        // SAFETY: The caller passes `len` readable bytes.
        let before = unsafe { passed(before, len) };
        let found = std::str::from_utf8(before).ok();
        let Some(found) = found.and_then(redshift_screen::typing::typed) else {
            return false;
        };
        let found = Typed {
            start: found.start,
            is_command: found.is_command,
            needs_space: found.needs_space,
        };
        // SAFETY: The caller passes a place to write to.
        unsafe { typed.write(found) };
        true
    })
}

/// How often a text is in `whole`, by the rule that the host counts by. Writes where the first `room`
/// of them are, each as its start and its length in UTF-16 units. A pure lookup, as
/// `redshift_ui_text`.
///
/// # Safety
///
/// `text` and `whole` point to as many readable bytes as their lengths say, if there are any, and
/// `places` to `room` writable ones.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_places(
    text: *const u8,
    text_len: usize,
    whole: *const u8,
    whole_len: usize,
    places: *mut [u32; 2],
    room: usize,
) -> usize {
    guarded("redshift_ui_places", 0, || {
        // SAFETY: The caller passes readable bytes.
        let (text, whole) = unsafe { (passed(text, text_len), passed(whole, whole_len)) };
        let text = String::from_utf8_lossy(text);
        let ranges = redshift_screen::fold::ranges(&text, &String::from_utf8_lossy(whole));
        for (index, range) in ranges.iter().take(room).enumerate() {
            let place = [range.start, range.len()].map(|it| u32::try_from(it).unwrap_or(u32::MAX));
            // SAFETY: `index` is less than `room`.
            unsafe { places.add(index).write(place) };
        }
        ranges.len()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue_from_swift(view: ViewId, action: &Action) {
        let json = serde_json::to_vec(action).unwrap();
        // SAFETY: `json` is readable for its length.
        unsafe { redshift_ui_action(view.0, std::ptr::null(), json.as_ptr(), json.len()) };
    }

    #[test]
    fn swift_gets_as_many_places_as_it_has_room_for() {
        let (text, whole) = ("か", "カx\u{ff76}か");
        let mut places = [[9; 2]; 3];
        // SAFETY: All are readable for their lengths, and `places` has more room than it is said to.
        let count = unsafe {
            redshift_ui_places(
                text.as_ptr(),
                text.len(),
                whole.as_ptr(),
                whole.len(),
                places.as_mut_ptr(),
                2,
            )
        };
        assert_eq!((count, places), (3, [[0, 1], [2, 1], [9, 9]]));
    }

    #[test]
    fn actions_wait_for_borrows_to_end() {
        let state = Rc::new(RefCell::new(0));
        let shared = state.clone();
        let view = register_view(HostId::Own, move |_, _| *shared.borrow_mut() += 1);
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

    #[test]
    fn what_waits_for_one_host_does_not_for_another() {
        let other = HostId::Machine("m".into());
        let view = register_view(other.clone(), |_, _| {});
        queue_from_swift(view, &Action::AddProject);
        assert!(is_queued(&other, |action| *action == Action::AddProject));
        assert!(!is_queued(&HostId::Own, |_| true));
        drain();
        assert!(!is_queued(&other, |_| true));
    }

    #[test]
    fn an_action_goes_to_the_machine_that_it_is_about() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let view = register_view(HostId::Own, move |on, _| log.borrow_mut().push(on.clone()));
        let json = serde_json::to_string(&Action::AddProject).unwrap();
        for machine in [c"m".as_ptr(), std::ptr::null()] {
            // SAFETY: `machine` is null or a C string, and `json` is readable for its length.
            unsafe { redshift_ui_action(view.0, machine, json.as_ptr(), json.len()) };
        }
        let other = HostId::Machine("m".into());
        assert!(is_queued(&other, |_| true) && is_queued(&HostId::Own, |_| true));
        drain();
        assert_eq!(*seen.borrow(), [other, HostId::Own]);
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
        let id = register_view(HostId::Own, move |_, action| match action {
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
        let view = register_view(HostId::Own, |_, action| {
            assert!(action != Action::AddProject, "deliberate test panic");
        });
        let after = Rc::new(Cell::new(false));
        let flag = after.clone();
        let next = register_view(HostId::Own, move |_, _| flag.set(true));
        queue_from_swift(view, &Action::AddProject);
        queue_from_swift(next, &Action::NextWaiting);
        drain();
        assert!(after.get(), "actions after the panic still run");
    }

    #[test]
    fn unreadable_actions_are_dropped() {
        let json = br#"{"type":"noSuchAction"}"#;
        // SAFETY: `json` is readable for its length.
        unsafe { redshift_ui_action(1, std::ptr::null(), json.as_ptr(), json.len()) };
        assert!(QUEUE.with_borrow(VecDeque::is_empty), "nothing queued");
    }
}
