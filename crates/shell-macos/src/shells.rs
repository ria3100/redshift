// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The shells that views show, on the main thread. Unlike the screens, a view asks here for what it
//! draws, each time that it is to draw (docs/ARCHITECTURE.md, “Bridge rules”).

use std::cell::{Cell as Slot, RefCell};
use std::ffi::c_void;
use std::time::Instant;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSResponder};
use redshift_os::after;
use redshift_protocol::contract::Action;
use redshift_protocol::message::{Fit, FromScreen, FromShell, Grid, Input, ToShell};
use redshift_vt::{
    CursorShape, Key, KeyAction, KeyEvent, MouseAction, MouseButton, MouseEvent, OptionKey, Unit,
};

use crate::keys::{Meaning, Scroll};
use crate::swift_ui::{
    Finding, defer_to_swift, guarded, passed, shell_changed, shell_finds, shell_takes_keyboard,
};
use crate::{app, cocoa, front, keys, run};
use redshift_screen::app::App;
use redshift_screen::hosts::HostId;
use redshift_screen::log;
use redshift_screen::paste;
use redshift_screen::pointer::{Pointer, Turn};
use redshift_screen::replica::{Cell, FoundSpan, Miss, News, Next, Replica, Row, argb};

/// What keys go to.
type Keyboard = Option<Retained<NSResponder>>;

struct Shown {
    id: u64,
    shell: String,
    replica: Replica,
    /// The view, which closes this before it is gone.
    view: *mut c_void,
    /// It has the focus of the window that keys go to.
    has_focus: bool,
    /// Keys that the program knows are held.
    held: Vec<Key>,
    pointer: Pointer,
    /// Where the page leads that the mouse was pressed on.
    pressed: Option<String>,
    /// What the view was told of last.
    link: (String, Vec<ShellSpan>),
    /// What the view was told of last.
    news: News,
    /// The field for a search in it has the keyboard.
    is_finding: bool,
    /// The user is in the middle of a word that an input method makes.
    is_composing: bool,
    /// Why something did not arrive, and how the user is told.
    missed: Option<(Miss, String)>,
}

/// The user is to type into a shell once a view shows it.
struct Awaited<K> {
    shell: String,
    /// What had the keyboard then.
    keyboard: K,
}

impl<K: PartialEq> Awaited<K> {
    /// Whether that still holds, now that the terminal shows `shell`.
    fn holds(&self, shell: Option<&str>) -> bool {
        shell == Some(&*self.shell)
    }

    /// Whether the view of `shell` gets the keyboard, which `now` has. The user has moved it if both that
    /// and what had it before are views that `can_have` it: the window has it when a view went away.
    fn gets(&self, shell: &str, now: &K, can_have: impl Fn(&K) -> bool) -> bool {
        let was_moved = *now != self.keyboard && can_have(now) && can_have(&self.keyboard);
        self.holds(Some(shell)) && !was_moved
    }
}

thread_local! {
    static SHOWN: RefCell<Vec<Shown>> = const { RefCell::new(Vec::new()) };
    static AWAITED: RefCell<Option<Awaited<Keyboard>>> = const { RefCell::new(None) };
    static NEXT_ID: Slot<u64> = const { Slot::new(1) };
}

/// Only for what [`crate::swift_ui::defer_to_swift`] runs.
pub(crate) fn hear(shell: &str, what: FromShell) {
    let heard = SHOWN.with_borrow_mut(|all| {
        let shown = all.iter_mut().find(|shown| shown.shell == shell)?;
        shown.replica.hear(what);
        shown.tell();
        Some((shown.view, shown.id, shown.replica.question()))
    });
    let Some((view, id, question)) = heard else {
        return;
    };
    shell_changed(view);
    if let Some((number, lines)) = question {
        // It runs a loop of its own.
        after(0.0, move || ask(id, number, lines));
    }
}

/// Asks whether to paste a text whose lines the program would run by itself.
fn ask(id: u64, number: u64, lines: usize) {
    let is_open = || on(id, |shown| shown.replica.awaits_answer(number)) == Some(true);
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if !is_open() {
        return;
    }
    let goes = front::ask(mtm, &paste::dialog(lines));
    if is_open() {
        on(id, |shown| shown.enter(Input::Answer { number, goes }));
    }
}

/// The connection with the host is. Only for what [`crate::swift_ui::defer_to_swift`] runs.
pub(crate) fn lost() {
    let views = SHOWN.with_borrow_mut(|all| {
        let views = all.iter_mut().map(|shown| {
            shown.replica.lost();
            shown.held.clear();
            shown.pointer.forget();
            shown.view
        });
        views.collect::<Vec<_>>()
    });
    for view in views {
        shell_changed(view);
    }
}

/// The host is another one, or something was lost on the way.
pub(crate) fn watch_again() {
    SHOWN.with_borrow_mut(|all| {
        for shown in all {
            shown.replica.watch();
            // A host that has just been reached knows nothing of it.
            if shown.has_focus {
                shown.enter(Input::Focus { is_focused: true });
            }
            shown.tell();
        }
    });
}

/// The user is to type into the shell, once a view shows it. Only for what
/// [`crate::swift_ui::defer_to_swift`] runs.
pub(crate) fn give_keyboard(shell: String) {
    let view = SHOWN.with_borrow(|all| {
        let shown = all.iter().find(|shown| shown.shell == shell);
        shown.map(|shown| shown.view)
    });
    match view {
        Some(view) => shell_takes_keyboard(view),
        None => AWAITED.set(Some(Awaited {
            shell,
            keyboard: app::keyboard(),
        })),
    }
}

/// Whether keys go to a shell.
pub(crate) fn has_focus() -> bool {
    SHOWN.with_borrow(|all| all.iter().any(|shown| shown.has_focus))
}

/// Whether the user works in a shell, so that they look for a text there.
pub(crate) fn can_find() -> bool {
    in_use().is_some()
}

/// Looks for a text in the shell that the user works in. Returns whether there is one.
pub(crate) fn find(step: Finding) -> bool {
    let id = in_use();
    if let Some(id) = id {
        defer_to_swift(move || {
            // It may have been closed since.
            let view = SHOWN.with_borrow(|all| {
                let shown = all.iter().find(|shown| shown.id == id);
                shown.map(|shown| shown.view)
            });
            if let Some(view) = view {
                shell_finds(view, step);
            }
        });
    }
    id.is_some()
}

fn in_use() -> Option<u64> {
    SHOWN.with_borrow(|all| {
        let shown = all.iter().find(|shown| shown.has_focus || shown.is_finding);
        shown.map(|shown| shown.id)
    })
}

/// Whether the user is in the middle of a word in a shell.
pub(crate) fn is_composing() -> bool {
    SHOWN.with_borrow(|all| all.iter().any(|shown| shown.is_composing))
}

impl Shown {
    /// Returns whether there is a host that takes it.
    fn enter(&mut self, input: Input) -> bool {
        let is_heard = run::with(App::is_welcome);
        if is_heard {
            self.replica.enter(input);
        } else {
            self.replica.miss(&input);
        }
        is_heard
    }

    fn press(&mut self, event: KeyEvent) -> KeyDone {
        let (key, action) = (event.key, event.action);
        // One that did something else when it was pressed, or in another view.
        if action == KeyAction::Release && !self.held.contains(&key) {
            return KeyDone::Nothing;
        }
        self.held.retain(|other| *other != key);
        match keys::meaning(event, self.replica.is_full_screen()) {
            Meaning::Enter(input) => {
                let is_key = matches!(input, Input::Key { .. });
                let is_heard = self.enter(input);
                if action == KeyAction::Release || !is_heard {
                    return KeyDone::Nothing;
                }
                if is_key {
                    self.held.push(key);
                }
                KeyDone::Typed
            }
            Meaning::Scroll(Scroll::PageUp) => KeyDone::PageUp,
            Meaning::Scroll(Scroll::PageDown) => KeyDone::PageDown,
            Meaning::Scroll(Scroll::Start) => KeyDone::Start,
            Meaning::Scroll(Scroll::End) => KeyDone::End,
            Meaning::Other => KeyDone::Other,
        }
    }

    fn point(&mut self, event: MouseEvent) -> bool {
        let terminal = self.replica.terminal();
        let input = terminal.and_then(|terminal| self.pointer.go(terminal, event));
        input.is_some_and(|input| self.enter(input))
    }

    /// Returns whether it was for the program. A page is opened if the button was pressed and
    /// released on it.
    fn click(&mut self, event: MouseEvent, unit: Unit) -> bool {
        let is_told = self.point(event);
        if !is_told && !self.follow(event) {
            self.replica.select(event, unit);
        }
        is_told
    }

    /// Returns whether it has to do with a page.
    fn follow(&mut self, event: MouseEvent) -> bool {
        if event.button != Some(MouseButton::Left) {
            return false;
        }
        let page = || self.replica.page_at(event.at).map(|page| page.address);
        match event.action {
            MouseAction::Press => {
                self.pressed = event.modifiers.command.then(page).flatten();
                self.pressed.is_some()
            }
            MouseAction::Move => self.pressed.is_some(),
            MouseAction::Release => {
                let is_same = self.pressed.is_some() && page() == self.pressed;
                let pressed = self.pressed.take();
                let is_taken = pressed.is_some();
                if let Some(address) = pressed.filter(|_| is_same) {
                    // Not within a call of Swift.
                    after(0.0, move || crate::front::open_url(&address));
                }
                is_taken
            }
        }
    }

    fn turn(&mut self, turn: Turn) -> bool {
        let terminal = self.replica.terminal();
        let told = terminal.and_then(|terminal| self.pointer.turn(terminal, turn));
        let is_told = told.is_some();
        for input in told.into_iter().flatten() {
            self.enter(input);
        }
        is_told
    }

    fn text(&mut self, text: String, is_pasted: bool) -> KeyDone {
        let input = self.replica.text(text, is_pasted);
        KeyDone::typed(input.is_some_and(|input| self.enter(input)))
    }

    /// How the user is told that something did not arrive. Empty if everything did.
    fn notice(&mut self) -> &str {
        let miss = self.replica.missed();
        if self.missed.as_ref().map(|(miss, _)| *miss) != miss {
            self.missed = miss.map(|miss| (miss, miss.words()));
        }
        self.missed.as_ref().map_or("", |(_, text)| text)
    }

    fn tell(&mut self) {
        for what in self.replica.said() {
            say(&self.shell, what);
        }
    }
}

fn say(shell: &str, what: ToShell) {
    let shell = shell.to_owned();
    run::send(FromScreen::Shell { shell, what });
}

fn on<T>(id: u64, f: impl FnOnce(&mut Shown) -> T) -> Option<T> {
    SHOWN.with_borrow_mut(|all| {
        let shown = all.iter_mut().find(|shown| shown.id == id)?;
        let done = f(shown);
        shown.tell();
        Some(done)
    })
}

// Entry points Swift calls (swift/UI/Bridge/redshift_ui.h).

#[repr(C)]
pub struct ShellFit {
    columns: u16,
    rows: u16,
    /// In pixels.
    cell_width: u32,
    cell_height: u32,
    is_dark: bool,
    /// The user wants more contrast than usual.
    is_strong: bool,
    /// Text, background, and the 16 that have names; each red, green and blue.
    colors: [[u8; 3]; 18],
}

#[repr(C)]
pub struct ShellFrame {
    rows: *const Row,
    row_count: usize,
    cells: *const Cell,
    cell_count: usize,
    text: *const u8,
    text_length: usize,
    found: *const FoundSpan,
    found_count: usize,
    /// Lines of the history and of the screen, the first that is seen, and how many are.
    total: u64,
    first: u64,
    seen: u64,
    columns: u16,
    cursor_x: u16,
    cursor_y: u16,
    /// 0 if there is none, 1 for a block, 2 for a bar, 3 for a line below.
    cursor_shape: u8,
    is_all_new: bool,
    cursor_color: u32,
    cursor_text: u32,
    background: u32,
    /// Why something that the user typed did not arrive, for them. Empty if everything did.
    notice: *const u8,
    notice_length: usize,
}

/// Shows the shell in `view` from now on, and in no other. Returns the ID for the other functions, or
/// 0.
///
/// # Safety
///
/// `shell` points to `length` readable bytes, if there are any, and `view` stays until `redshift_shell_close`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_open(
    shell: *const u8,
    length: usize,
    view: *mut c_void,
) -> u64 {
    guarded("redshift_shell_open", 0, || {
        // SAFETY: The caller passes `length` readable bytes.
        let shell = unsafe { passed(shell, length) };
        let shell = String::from_utf8_lossy(shell).into_owned();
        let replica = match Replica::new() {
            Ok(replica) => replica,
            Err(error) => {
                log::could_not_for("show a terminal", error);
                return 0;
            }
        };
        let id = NEXT_ID.replace(NEXT_ID.get() + 1);
        let mut shown = Shown {
            id,
            shell,
            replica,
            view,
            has_focus: false,
            held: Vec::new(),
            pointer: Pointer::default(),
            pressed: None,
            link: Default::default(),
            news: News::default(),
            is_finding: false,
            is_composing: false,
            missed: None,
        };
        shown.tell();
        SHOWN.with_borrow_mut(|all| {
            all.retain(|other| other.shell != shown.shell);
            all.push(shown);
        });
        id
    })
}

/// The tab that the terminal shows from now on is that of the shell, or of none without one.
///
/// # Safety
///
/// `shell` points to `length` readable bytes, if there are any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_tab(shell: *const u8, length: usize) {
    guarded("redshift_shell_tab", (), || {
        // SAFETY: The caller passes `length` readable bytes.
        let shell = String::from_utf8_lossy(unsafe { passed(shell, length) });
        let shell = (!shell.is_empty()).then_some(&*shell);
        AWAITED.with_borrow_mut(|awaited| awaited.take_if(|awaited| !awaited.holds(shell)));
    });
}

/// Whether the user is to type into the shell now that the view is in a window.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_takes_keyboard(id: u64) -> bool {
    guarded("redshift_shell_takes_keyboard", false, || {
        let shell = on(id, |shown| shown.shell.clone());
        let awaited = AWAITED.take();
        shell.zip(awaited).is_some_and(|(shell, awaited)| {
            awaited.gets(&shell, &app::keyboard(), |before| {
                before.as_deref().is_some_and(app::can_have_keyboard)
            })
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_close(id: u64) {
    guarded("redshift_shell_close", (), || {
        // It is gone already if the app ends.
        let gone = SHOWN.try_with(|all| {
            let mut all = all.borrow_mut();
            let at = all.iter().position(|shown| shown.id == id)?;
            Some(all.remove(at))
        });
        if let Ok(Some(shown)) = gone {
            say(&shown.shell, ToShell::Unwatch);
        }
    });
}

/// How the view would show the shell, whenever that changes.
///
/// # Safety
///
/// `fit` points to one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_fit(id: u64, fit: *const ShellFit) {
    guarded("redshift_shell_fit", (), || {
        // SAFETY: The caller passes one.
        let fit = unsafe { &*fit };
        let [foreground, background, named @ ..] = fit.colors;
        let grid = Grid {
            columns: fit.columns,
            rows: fit.rows,
            cell_width: fit.cell_width,
            cell_height: fit.cell_height,
        };
        let is_dark = fit.is_dark;
        on(id, |shown| {
            shown.replica.set_strong_contrast(fit.is_strong);
            shown.replica.set_fit(Fit {
                grid,
                is_dark,
                foreground,
                background,
                named,
            });
        });
    });
}

/// The view has nothing of the lines that it drew any more.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_draw_anew(id: u64) {
    guarded("redshift_shell_draw_anew", (), || {
        on(id, |shown| shown.replica.draw_anew());
    });
}

/// Whether keys go to the view now. The user goes on in one that gets them.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_focus(id: u64, has_focus: bool) {
    guarded("redshift_shell_focus", (), || {
        on(id, |shown| {
            if has_focus {
                shown.replica.focus();
            }
            shown.has_focus = has_focus;
            shown.held.clear();
            shown.enter(Input::Focus {
                is_focused: has_focus,
            });
        });
    });
}

/// What the view is to do about a key.
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum KeyDone {
    /// It is not for the shell.
    Other,
    /// Something was typed, so the view follows the end.
    Typed,
    Nothing,
    PageUp,
    PageDown,
    Start,
    End,
    /// The word that is not entered yet goes.
    Discard,
}

impl KeyDone {
    fn typed(is_heard: bool) -> Self {
        if is_heard { Self::Typed } else { Self::Nothing }
    }
}

/// The user presses or releases a key in the view.
///
/// # Safety
///
/// `event` points to an `NSEvent` of a key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_key(
    id: u64,
    event: *const c_void,
    option_is_meta: bool,
) -> KeyDone {
    guarded("redshift_shell_key", KeyDone::Other, || {
        let option = if option_is_meta {
            OptionKey::IsMeta
        } else {
            OptionKey::Types
        };
        // SAFETY: The caller passes one.
        let event = keys::read(unsafe { &*event.cast::<NSEvent>() }, option);
        on(id, |shown| shown.press(event)).unwrap_or(KeyDone::Other)
    })
}

/// The same with a key before the menu takes it.
///
/// # Safety
///
/// `event` points to an `NSEvent` of a key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_key_equivalent(id: u64, event: *const c_void) -> KeyDone {
    guarded("redshift_shell_key_equivalent", KeyDone::Other, || {
        // SAFETY: The caller passes one.
        let event = unsafe { &*event.cast::<NSEvent>() };
        // As in Terminal, and not what stops the agent.
        if !cocoa::is_command_period(event) {
            return KeyDone::Other;
        }
        let done = on(id, |shown| {
            // As elsewhere, it cancels what is in front first.
            if shown.is_composing {
                KeyDone::Discard
            } else {
                KeyDone::typed(shown.enter(redshift_screen::replica::interrupt()))
            }
        });
        done.unwrap_or(KeyDone::Nothing)
    })
}

/// The mouse does something in the view at the place of a cell, counted from the top left of the
/// screen with parts of cells. Returns whether it was for the program; else it selects.
///
/// # Safety
///
/// `event` points to an `NSEvent` of a button or a move.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_mouse(
    id: u64,
    event: *const c_void,
    x: f32,
    y: f32,
) -> bool {
    guarded("redshift_shell_mouse", false, || {
        // SAFETY: The caller passes one.
        let event = unsafe { &*event.cast::<NSEvent>() };
        let unit = keys::unit_of(event);
        let event = keys::read_mouse(event, (x, y));
        event.and_then(|event| on(id, |shown| shown.click(event, unit))) == Some(true)
    })
}

/// The same with the wheel. `line` is how many points a line is high. The view scrolls if it was not
/// for the program.
///
/// # Safety
///
/// `event` points to an `NSEvent` of the wheel.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_wheel(
    id: u64,
    event: *const c_void,
    x: f32,
    y: f32,
    line: f64,
) -> bool {
    guarded("redshift_shell_wheel", false, || {
        // SAFETY: The caller passes one.
        let turn = keys::read_wheel(unsafe { &*event.cast::<NSEvent>() }, (x, y), line);
        on(id, |shown| shown.turn(turn)) == Some(true)
    })
}

/// The user enters a text in the view, by pasting it or with an input method.
///
/// # Safety
///
/// `text` points to `length` readable bytes, if there are any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_text(
    id: u64,
    text: *const u8,
    length: usize,
    is_pasted: bool,
) -> KeyDone {
    guarded("redshift_shell_text", KeyDone::Nothing, || {
        // SAFETY: The caller passes that many bytes.
        let text = unsafe { passed(text, length) };
        if text.is_empty() {
            return KeyDone::Nothing;
        }
        let text = String::from_utf8_lossy(text).into_owned();
        on(id, |shown| shown.text(text, is_pasted)).unwrap_or(KeyDone::Nothing)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_has_selection(id: u64) -> bool {
    guarded("redshift_shell_has_selection", false, || {
        on(id, |shown| shown.replica.has_selection()) == Some(true)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_select_all(id: u64) {
    guarded("redshift_shell_select_all", (), || {
        on(id, |shown| shown.replica.select_all());
    });
}

/// Cells side by side, as `RedshiftShellSpan`.
#[repr(C)]
#[derive(Clone, Copy)]
struct ShellSpan {
    row: i64,
    first: u16,
    end: u16,
}

/// `RedshiftShellLink`.
#[repr(C)]
pub struct ShellLink {
    address: *const u8,
    length: usize,
    spans: *const ShellSpan,
    span_count: usize,
}

/// The page that is at a place, counted in cells from the top left of the screen. Returns whether there
/// is one.
///
/// # Safety
///
/// `link` points to a place for one. What it points to then is there until the next call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_link(
    id: u64,
    x: f32,
    y: f32,
    link: *mut ShellLink,
) -> bool {
    guarded("redshift_shell_link", false, || {
        let found = on(id, |shown| {
            let page = shown.replica.page_at((x, y))?;
            let spans = page.spans.iter().map(|span| ShellSpan {
                row: span.row,
                first: span.first,
                end: span.end,
            });
            shown.link = (page.address, spans.collect());
            let (address, spans) = &shown.link;
            Some(ShellLink {
                address: address.as_ptr(),
                length: address.len(),
                spans: spans.as_ptr(),
                span_count: spans.len(),
            })
        });
        let Some(found) = found.flatten() else {
            return false;
        };
        // SAFETY: The caller passes a place for one.
        unsafe { link.write(found) };
        true
    })
}

/// Copies what is selected.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_copy(id: u64) {
    guarded("redshift_shell_copy", (), || {
        if let Some(text) = on(id, |shown| shown.replica.selected_text()).flatten() {
            crate::front::copy(&text);
        }
    });
}

/// Puts what is selected into the message of the session.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_quote(id: u64) {
    guarded("redshift_shell_quote", (), || {
        let chosen = on(id, |shown| {
            let text = shown.replica.selected_text()?;
            Some((shown.shell.clone(), text))
        });
        if let Some((shell, text)) = chosen.flatten() {
            // Not within a call of Swift.
            after(0.0, move || {
                app::perform(&HostId::Own, Action::QuoteShell { shell, text });
            });
        }
    });
}

/// The user looks for a text in the shell. Without one that ends.
///
/// # Safety
///
/// `text` points to `length` readable bytes, if there are any.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_find(id: u64, text: *const u8, length: usize) {
    guarded("redshift_shell_find", (), || {
        // SAFETY: The caller passes that many bytes.
        let text = String::from_utf8_lossy(unsafe { passed(text, length) }).into_owned();
        on(id, |shown| shown.replica.find(text));
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_find_beside(id: u64, forward: bool) {
    guarded("redshift_shell_find_beside", (), || {
        on(id, |shown| shown.replica.find_beside(forward));
    });
}

/// Whether the field for that has the keyboard.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_finding(id: u64, is_finding: bool) {
    guarded("redshift_shell_finding", (), || {
        on(id, |shown| shown.is_finding = is_finding);
    });
}

/// `RedshiftShellFound`.
#[repr(C)]
pub struct ShellFound {
    text: *const u8,
    length: usize,
    total: u32,
    number: u32,
    is_moved: bool,
    line: *const u8,
    line_length: usize,
}

/// Returns whether there is something new. What it points to is there until the next call.
///
/// # Safety
///
/// `found` points to a place for one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_found(id: u64, found: *mut ShellFound) -> bool {
    guarded("redshift_shell_found", false, || {
        let news = on(id, |shown| {
            shown.news = shown.replica.news()?;
            let news = &shown.news;
            let line = news.line.as_deref().unwrap_or_default();
            Some(ShellFound {
                text: news.text.as_ptr(),
                length: news.text.len(),
                total: news.total,
                number: news.number,
                is_moved: news.line.is_some(),
                line: line.as_ptr(),
                line_length: line.len(),
            })
        });
        let Some(news) = news.flatten() else {
            return false;
        };
        // SAFETY: The caller passes a place for one.
        unsafe { found.write(news) };
        true
    })
}

/// Whether the user is in the middle of a word that an input method makes.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_compose(id: u64, is_composing: bool) {
    guarded("redshift_shell_compose", (), || {
        on(id, |shown| shown.is_composing = is_composing);
    });
}

/// The user has read the notice.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_close_notice(id: u64) {
    guarded("redshift_shell_close_notice", (), || {
        on(id, |shown| shown.replica.forget_miss());
    });
}

/// Has the line `first` of all be the first that is seen.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_scroll(id: u64, first: u64) {
    guarded("redshift_shell_scroll", (), || {
        on(id, |shown| shown.replica.scroll_to(first));
    });
}

/// Has the view see the end, also of what comes later.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_shell_scroll_to_end(id: u64) {
    guarded("redshift_shell_scroll_to_end", (), || {
        on(id, |shown| shown.replica.scroll_to_end());
    });
}

/// Takes in what came, for the view to draw. Returns 0 if `frame` is as the last one, 1 if it is
/// another, and 2 if it is as the last one but the view is to ask again soon. What it points to is
/// there until the next call for the shell.
///
/// # Safety
///
/// `frame` points to a place for one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_shell_frame(id: u64, frame: *mut ShellFrame) -> u8 {
    guarded("redshift_shell_frame", 0, || {
        let taken = on(id, |shown| {
            let next = shown.replica.go_on(Instant::now());
            (next, flat(shown))
        });
        let Some((next, flat)) = taken else {
            return 0;
        };
        // SAFETY: The caller has a place for it.
        unsafe { frame.write(flat) };
        match next {
            Next::Same => 0,
            Next::Draw => 1,
            Next::Wait => 2,
        }
    })
}

fn flat(shown: &mut Shown) -> ShellFrame {
    let notice = shown.notice();
    let (notice, notice_length) = (notice.as_ptr(), notice.len());
    let replica = &shown.replica;
    let (frame, place) = (replica.frame(), replica.place());
    let cursor = frame.cursor;
    ShellFrame {
        rows: frame.rows.as_ptr(),
        row_count: frame.rows.len(),
        cells: frame.cells.as_ptr(),
        cell_count: frame.cells.len(),
        text: frame.text.as_ptr(),
        text_length: frame.text.len(),
        found: frame.found.as_ptr(),
        found_count: frame.found.len(),
        total: place.total,
        first: place.first,
        seen: place.rows,
        columns: replica.grid().0,
        cursor_x: cursor.map_or(0, |cursor| cursor.x),
        cursor_y: cursor.map_or(0, |cursor| cursor.y),
        cursor_shape: cursor.map_or(0, |cursor| match cursor.shape {
            _ if !cursor.is_shown => 0,
            CursorShape::Block => 1,
            CursorShape::Bar => 2,
            CursorShape::Underline => 3,
        }),
        is_all_new: frame.is_all_new,
        cursor_color: cursor.and_then(|cursor| cursor.color).map_or(0, argb),
        cursor_text: frame.cursor_text,
        background: frame.background,
        notice,
        notice_length,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn awaited() -> Awaited<&'static str> {
        Awaited {
            shell: "a".into(),
            keyboard: "message",
        }
    }

    #[test]
    fn a_shell_is_awaited_only_while_its_tab_is_the_one_shown() {
        assert!(awaited().holds(Some("a")));
        assert!(!awaited().holds(Some("b")), "another tab or session");
        assert!(!awaited().holds(None), "it was closed");
    }

    #[test]
    fn a_shell_does_not_take_the_keyboard_from_where_the_user_put_it() {
        assert!(awaited().gets("a", &"message", |_| true));
        assert!(!awaited().gets("b", &"message", |_| true));
        assert!(!awaited().gets("a", &"sidebar", |_| true));
        assert!(
            awaited().gets("a", &"sidebar", |what| *what != "message"),
            "what had it is gone"
        );
        assert!(
            awaited().gets("a", &"window", |what| *what != "window"),
            "nobody moved it"
        );
    }
}
