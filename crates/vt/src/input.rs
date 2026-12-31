// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user does, as the bytes that the program in a terminal reads. They depend on what the
//! program asked the terminal for.

use std::ffi::{c_int, c_void};
use std::fmt;
use std::ptr::{NonNull, null, null_mut};

use serde::{Deserialize, Serialize};

use crate::{CellSize, Error, Terminal, check, sys};

/// The program wants to know where a paste begins and ends.
const BRACKETED_PASTE: u16 = 2004;
/// The program wants to hear when the terminal gets or loses the focus.
const REPORT_FOCUS: u16 = 1004;
/// The program wants to hear of clicks, of clicks and releases, of moves between them, and of all moves.
const REPORT_MOUSE: [u16; 4] = [9, 1000, 1002, REPORT_MOVES];
const REPORT_MOVES: u16 = 1003;
/// The wheel is the arrows for a program that has the whole screen.
const WHEEL_IS_ARROWS: u16 = 1007;
/// Enough for a key with all that can be told of it, unless it types a lot of text.
const USUAL_LENGTH: usize = 128;
/// Of a paste, besides its text.
const BRACKETS: usize = 12;

macro_rules! keys {
    ($($name:ident = $number:literal,)+) => {
        /// The place of a key, whatever the layout has there, by its name in the browser (`code` of
        /// `KeyboardEvent`). The numbers are those of the library.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        #[repr(i32)]
        pub enum Key {
            $($name = $number,)+
        }

        #[cfg(test)]
        const KEYS: &[Key] = &[$(Key::$name,)+];

        redshift_shape::describe! {
            structs {
                KeyEvent {
                    key: Key,
                    action: KeyAction,
                    modifiers: Modifiers,
                    text: String,
                    alone: Option<char>,
                    option: OptionKey,
                }
                Modifiers { shift: bool, control: bool, option: bool, command: bool, caps_lock: bool }
                MouseEvent {
                    action: MouseAction,
                    button: Option<MouseButton>,
                    modifiers: Modifiers,
                    at: (f32, f32),
                }
            }
            names {
                Key { $($name,)+ }
                KeyAction { Press, Repeat, Release }
                OptionKey { Types, IsMeta }
                Edit { WordLeft, WordRight, LineStart, LineEnd, DeleteToLineStart }
                MouseAction { Press, Release, Move }
                MouseButton { Left, Right, Middle, WheelUp, WheelDown }
            }
        }
    };
}

keys! {
    Unidentified = 0,
    Backquote = 1,
    Backslash = 2,
    BracketLeft = 3,
    BracketRight = 4,
    Comma = 5,
    Digit0 = 6,
    Digit1 = 7,
    Digit2 = 8,
    Digit3 = 9,
    Digit4 = 10,
    Digit5 = 11,
    Digit6 = 12,
    Digit7 = 13,
    Digit8 = 14,
    Digit9 = 15,
    Equal = 16,
    IntlBackslash = 17,
    IntlRo = 18,
    IntlYen = 19,
    A = 20,
    B = 21,
    C = 22,
    D = 23,
    E = 24,
    F = 25,
    G = 26,
    H = 27,
    I = 28,
    J = 29,
    K = 30,
    L = 31,
    M = 32,
    N = 33,
    O = 34,
    P = 35,
    Q = 36,
    R = 37,
    S = 38,
    T = 39,
    U = 40,
    V = 41,
    W = 42,
    X = 43,
    Y = 44,
    Z = 45,
    Minus = 46,
    Period = 47,
    Quote = 48,
    Semicolon = 49,
    Slash = 50,
    AltLeft = 51,
    AltRight = 52,
    Backspace = 53,
    CapsLock = 54,
    ContextMenu = 55,
    ControlLeft = 56,
    ControlRight = 57,
    Enter = 58,
    MetaLeft = 59,
    MetaRight = 60,
    ShiftLeft = 61,
    ShiftRight = 62,
    Space = 63,
    Tab = 64,
    Delete = 68,
    End = 69,
    Help = 70,
    Home = 71,
    PageDown = 73,
    PageUp = 74,
    ArrowDown = 75,
    ArrowLeft = 76,
    ArrowRight = 77,
    ArrowUp = 78,
    Numpad0 = 80,
    Numpad1 = 81,
    Numpad2 = 82,
    Numpad3 = 83,
    Numpad4 = 84,
    Numpad5 = 85,
    Numpad6 = 86,
    Numpad7 = 87,
    Numpad8 = 88,
    Numpad9 = 89,
    NumpadAdd = 90,
    NumpadClear = 92,
    NumpadComma = 94,
    NumpadDecimal = 95,
    NumpadDivide = 96,
    NumpadEnter = 97,
    NumpadEqual = 98,
    NumpadMultiply = 104,
    NumpadSubtract = 107,
    Escape = 120,
    F1 = 121,
    F2 = 122,
    F3 = 123,
    F4 = 124,
    F5 = 125,
    F6 = 126,
    F7 = 127,
    F8 = 128,
    F9 = 129,
    F10 = 130,
    F11 = 131,
    F12 = 132,
    F13 = 133,
    F14 = 134,
    F15 = 135,
    F16 = 136,
    F17 = 137,
    F18 = 138,
    F19 = 139,
    F20 = 140,
}

/// Keys that are held while another, or the mouse, is used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "any of them can be held")]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub option: bool,
    pub command: bool,
    /// It is on, held or not.
    pub caps_lock: bool,
}

impl Modifiers {
    fn bits(self) -> u16 {
        [
            (self.shift, sys::MODS_SHIFT),
            (self.control, sys::MODS_CTRL),
            (self.option, sys::MODS_ALT),
            (self.command, sys::MODS_SUPER),
            (self.caps_lock, sys::MODS_CAPS_LOCK),
        ]
        .into_iter()
        .filter_map(|(is_held, bit)| is_held.then_some(bit))
        .sum()
    }
}

/// What the Option key is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OptionKey {
    /// It types other characters.
    Types,
    /// Programs hear of it, as of Alt or Meta elsewhere.
    IsMeta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyAction {
    Press,
    Repeat,
    Release,
}

/// Its `Debug` says nothing of it, as it may be part of a password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyEvent {
    pub key: Key,
    pub action: KeyAction,
    pub modifiers: Modifiers,
    /// What it types with these modifiers, but as if Control were not held, nor Option if it
    /// [is Meta](OptionKey::IsMeta). Empty if that is no character.
    pub text: String,
    /// What the key types alone.
    pub alone: Option<char>,
    pub option: OptionKey,
}

impl fmt::Debug for KeyEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyEvent").finish_non_exhaustive()
    }
}

/// What a system has keys of its own for, wherever text is written. Its `Debug` says nothing of it.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edit {
    /// Goes to the beginning of this word, or of the one before.
    WordLeft,
    /// Goes to the end of this word, or of the next.
    WordRight,
    LineStart,
    LineEnd,
    DeleteToLineStart,
}

impl fmt::Debug for Edit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Edit").finish_non_exhaustive()
    }
}

/// Turns keys into what programs read.
#[derive(Debug)]
pub struct Keyboard {
    encoder: NonNull<c_void>,
    event: NonNull<c_void>,
}

// SAFETY: The library keeps nothing about threads; only one may use them at a time, which `&mut`
// makes sure of.
unsafe impl Send for Keyboard {}

impl Keyboard {
    /// # Errors
    ///
    /// There is no memory.
    pub fn new() -> Result<Self, Error> {
        let (mut encoder, mut event) = (null_mut(), null_mut());
        // SAFETY: The handles are written to places for them.
        let made = unsafe {
            check(sys::ghostty_key_encoder_new(null(), &raw mut encoder))
                .and_then(|()| check(sys::ghostty_key_event_new(null(), &raw mut event)))
        };
        match (made, NonNull::new(encoder), NonNull::new(event)) {
            (Ok(()), Some(encoder), Some(event)) => Ok(Self { encoder, event }),
            (made, ..) => {
                // SAFETY: Each is null or was made above, and is not used after this.
                unsafe {
                    sys::ghostty_key_event_free(event);
                    sys::ghostty_key_encoder_free(encoder);
                }
                Err(made.err().unwrap_or(Error::OutOfMemory))
            }
        }
    }

    /// Nothing, if the program in `terminal` is not to hear of it.
    pub fn encode(&mut self, terminal: &Terminal, event: &KeyEvent) -> Vec<u8> {
        let knows_all_keys = terminal.knows_all_keys();
        let typed = typed_by_option(event);
        let event = typed.as_ref().unwrap_or(event);
        let bytes = self.encode_as_asked(terminal, event);
        if knows_all_keys || !is_beyond_xterm(&bytes) || self.is_asked_for_more(terminal) {
            return bytes;
        }
        if event.key == Key::Tab && event.modifiers.shift {
            let is_meta = event.modifiers.option;
            return if is_meta {
                b"\x1b\x1b[Z" as &[u8]
            } else {
                b"\x1b[Z"
            }
            .to_vec();
        }
        control_character(event).unwrap_or_else(|| self.encode_as_asked(terminal, &simpler(event)))
    }

    /// The keys that shells have for `edit`. A program that knows all keys has its own for words, and
    /// for lines gets those that other keyboards have.
    pub fn edit(&mut self, terminal: &Terminal, edit: Edit) -> Vec<u8> {
        const OPTION: Modifiers = Modifiers {
            shift: false,
            control: false,
            option: true,
            command: false,
            caps_lock: false,
        };
        const CONTROL: Modifiers = Modifiers {
            control: true,
            option: false,
            ..OPTION
        };
        const NONE: Modifiers = Modifiers {
            control: false,
            ..CONTROL
        };
        let knows_all_keys = terminal.knows_all_keys();
        let (key, modifiers, text) = match edit {
            Edit::WordLeft if knows_all_keys => (Key::ArrowLeft, OPTION, ""),
            Edit::WordRight if knows_all_keys => (Key::ArrowRight, OPTION, ""),
            Edit::LineStart if knows_all_keys => (Key::Home, NONE, ""),
            Edit::LineEnd if knows_all_keys => (Key::End, NONE, ""),
            Edit::WordLeft => (Key::B, OPTION, "b"),
            Edit::WordRight => (Key::F, OPTION, "f"),
            Edit::LineStart => (Key::A, CONTROL, "a"),
            Edit::LineEnd => (Key::E, CONTROL, "e"),
            Edit::DeleteToLineStart => (Key::U, CONTROL, "u"),
        };
        let event = KeyEvent {
            key,
            action: KeyAction::Press,
            modifiers,
            text: text.into(),
            alone: text.chars().next(),
            option: OptionKey::IsMeta,
        };
        self.encode(terminal, &event)
    }

    /// Whether the program asked xterm for more than the usual keys (`modifyOtherKeys`). The library
    /// does not tell, but then writes Control-C in another way.
    fn is_asked_for_more(&mut self, terminal: &Terminal) -> bool {
        let interrupt = KeyEvent {
            key: Key::C,
            action: KeyAction::Press,
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
            text: "c".into(),
            alone: Some('c'),
            option: OptionKey::Types,
        };
        self.encode_as_asked(terminal, &interrupt) != b"\x03"
    }

    fn encode_as_asked(&mut self, terminal: &Terminal, event: &KeyEvent) -> Vec<u8> {
        // The text has nothing but what these made of it.
        let consumed = Modifiers {
            shift: event.modifiers.shift,
            option: event.modifiers.option && event.option == OptionKey::Types,
            ..Modifiers::default()
        };
        let is_meta = match event.option {
            OptionKey::Types => sys::OPTION_AS_ALT_FALSE,
            OptionKey::IsMeta => sys::OPTION_AS_ALT_TRUE,
        };
        let action = match event.action {
            KeyAction::Press => sys::KEY_ACTION_PRESS,
            KeyAction::Repeat => sys::KEY_ACTION_REPEAT,
            KeyAction::Release => sys::KEY_ACTION_RELEASE,
        };
        let (keys, encoder) = (self.event.as_ptr(), self.encoder.as_ptr());
        // SAFETY: All handles are valid. The option has the type that the header names. The text is
        // there until it is taken away again. None of it fails with valid handles and known values.
        unsafe {
            sys::ghostty_key_encoder_set_from_terminal(encoder, terminal.handle.as_ptr());
            sys::ghostty_key_encoder_set(
                encoder,
                sys::KEY_ENCODER_OPT_OPTION_AS_ALT,
                (&raw const is_meta).cast(),
            );
            sys::ghostty_key_event_set_action(keys, action);
            sys::ghostty_key_event_set_key(keys, event.key as c_int);
            sys::ghostty_key_event_set_mods(keys, event.modifiers.bits());
            sys::ghostty_key_event_set_consumed_mods(keys, consumed.bits());
            sys::ghostty_key_event_set_unshifted_codepoint(keys, event.alone.map_or(0, u32::from));
            sys::ghostty_key_event_set_utf8(keys, sys::Text::of(&event.text));
            let bytes = written(|bytes, capacity, length| {
                sys::ghostty_key_encoder_encode(encoder, keys, bytes, capacity, length)
            });
            sys::ghostty_key_event_set_utf8(keys, sys::Text::of(""));
            bytes
        }
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        // SAFETY: The handles are valid, and not used after this.
        unsafe {
            sys::ghostty_key_event_free(self.event.as_ptr());
            sys::ghostty_key_encoder_free(self.encoder.as_ptr());
        }
    }
}

/// Where Option [types](OptionKey::Types), what it typed is text without a key, as from an input
/// method.
fn typed_by_option(event: &KeyEvent) -> Option<KeyEvent> {
    let held = event.modifiers;
    let has_typed = held.option && !held.control && !held.command && !event.text.is_empty();
    (has_typed && event.option == OptionKey::Types).then(|| KeyEvent {
        key: Key::Unidentified,
        modifiers: Modifiers::default(),
        alone: None,
        ..event.clone()
    })
}

/// Whether it is a sequence that programs do not expect unless they asked for it: `CSI … u` or
/// `CSI 27 ; … ~`.
fn is_beyond_xterm(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x1b[27;") || (bytes.starts_with(b"\x1b[") && bytes.ends_with(b"u"))
}

/// What Control makes of a character that is typed, as xterm has it. Shift makes no difference to that.
fn control_character(event: &KeyEvent) -> Option<Vec<u8>> {
    let character = event.text.chars().next().filter(char::is_ascii)?;
    if !event.modifiers.control {
        return None;
    }
    let byte = match u8::try_from(character).ok()? {
        byte @ (b'@'..=b'_' | b'a'..=b'z') => byte & 0x1f,
        byte => byte,
    };
    let is_meta = event.modifiers.option && event.option == OptionKey::IsMeta;
    Some(if is_meta {
        vec![0x1b, byte]
    } else {
        vec![byte]
    })
}

/// The key without those that xterm does not tell apart with it.
fn simpler(event: &KeyEvent) -> KeyEvent {
    let modifiers = Modifiers {
        shift: false,
        control: event.modifiers.control && event.key == Key::Backspace,
        ..event.modifiers
    };
    KeyEvent {
        modifiers,
        ..event.clone()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseAction {
    Press,
    Release,
    Move,
}

/// The wheel is turned by pressing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    WheelUp,
    WheelDown,
}

/// Who the wheel is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wheel {
    /// The program, which asked for the mouse.
    Mouse,
    /// The program, which gets arrows.
    Arrows,
    /// The user, who looks at the history.
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MouseEvent {
    pub action: MouseAction,
    /// What is pressed, released or held.
    pub button: Option<MouseButton>,
    pub modifiers: Modifiers,
    /// In cells from the top left of the screen, with parts of them.
    pub at: (f32, f32),
}

/// Turns what the mouse does into what programs read.
#[derive(Debug)]
pub struct Mouse {
    encoder: NonNull<c_void>,
    event: NonNull<c_void>,
}

// SAFETY: As for `Keyboard`.
unsafe impl Send for Mouse {}

impl Mouse {
    /// # Errors
    ///
    /// There is no memory.
    pub fn new() -> Result<Self, Error> {
        let (mut encoder, mut event) = (null_mut(), null_mut());
        // SAFETY: The handles are written to places for them.
        let made = unsafe {
            check(sys::ghostty_mouse_encoder_new(null(), &raw mut encoder))
                .and_then(|()| check(sys::ghostty_mouse_event_new(null(), &raw mut event)))
        };
        match (made, NonNull::new(encoder), NonNull::new(event)) {
            (Ok(()), Some(encoder), Some(event)) => {
                let mouse = Self { encoder, event };
                // SAFETY: The option has the type that the header names.
                unsafe { mouse.set(sys::MOUSE_ENCODER_OPT_TRACK_LAST_CELL, &true) };
                Ok(mouse)
            }
            (made, ..) => {
                // SAFETY: Each is null or was made above, and is not used after this.
                unsafe {
                    sys::ghostty_mouse_event_free(event);
                    sys::ghostty_mouse_encoder_free(encoder);
                }
                Err(made.err().unwrap_or(Error::OutOfMemory))
            }
        }
    }

    /// # Safety
    ///
    /// `T` has to be what the library takes for `option`.
    unsafe fn set<T>(&self, option: c_int, value: &T) {
        let value = std::ptr::from_ref(value).cast();
        // SAFETY: The handle is valid; the caller sees to the value.
        unsafe { sys::ghostty_mouse_encoder_set(self.encoder.as_ptr(), option, value) };
    }

    /// Nothing, if the program in `terminal` is not to hear of it. A move within a cell is told once.
    pub fn encode(&mut self, terminal: &Terminal, cell: CellSize, event: MouseEvent) -> Vec<u8> {
        let screen = terminal.size();
        let cell = CellSize {
            width: cell.width.max(1),
            height: cell.height.max(1),
        };
        let size = sys::MouseSize {
            size: size_of::<sys::MouseSize>(),
            screen_width: cell.width * u32::from(screen.columns),
            screen_height: cell.height * u32::from(screen.rows),
            cell_width: cell.width,
            cell_height: cell.height,
            ..sys::MouseSize::default()
        };
        let is_held = event.button.is_some() && event.action != MouseAction::Release;
        let action = match event.action {
            MouseAction::Press => sys::MOUSE_ACTION_PRESS,
            MouseAction::Release => sys::MOUSE_ACTION_RELEASE,
            MouseAction::Move => sys::MOUSE_ACTION_MOTION,
        };
        let button = event.button.map(|button| match button {
            MouseButton::Left => sys::MOUSE_BUTTON_LEFT,
            MouseButton::Right => sys::MOUSE_BUTTON_RIGHT,
            MouseButton::Middle => sys::MOUSE_BUTTON_MIDDLE,
            MouseButton::WheelUp => sys::MOUSE_BUTTON_FOUR,
            MouseButton::WheelDown => sys::MOUSE_BUTTON_FIVE,
        });
        #[expect(clippy::cast_precision_loss, reason = "cells are small")]
        let place = sys::MousePosition {
            x: event.at.0 * cell.width as f32,
            y: event.at.1 * cell.height as f32,
        };
        let (mouse, encoder) = (self.event.as_ptr(), self.encoder.as_ptr());
        // SAFETY: All handles are valid, and the options have the types that the header names. None
        // of it fails with valid handles and known values.
        unsafe {
            sys::ghostty_mouse_encoder_set_from_terminal(encoder, terminal.handle.as_ptr());
            self.set(sys::MOUSE_ENCODER_OPT_SIZE, &size);
            self.set(sys::MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED, &is_held);
            sys::ghostty_mouse_event_set_action(mouse, action);
            match button {
                Some(button) => sys::ghostty_mouse_event_set_button(mouse, button),
                None => sys::ghostty_mouse_event_clear_button(mouse),
            };
            sys::ghostty_mouse_event_set_mods(mouse, event.modifiers.bits());
            sys::ghostty_mouse_event_set_position(mouse, place);
            written(|bytes, capacity, length| {
                sys::ghostty_mouse_encoder_encode(encoder, mouse, bytes, capacity, length)
            })
        }
    }
}

impl Drop for Mouse {
    fn drop(&mut self) {
        // SAFETY: The handles are valid, and not used after this.
        unsafe {
            sys::ghostty_mouse_event_free(self.event.as_ptr());
            sys::ghostty_mouse_encoder_free(self.encoder.as_ptr());
        }
    }
}

impl Terminal {
    /// Whether the program asked for the keys of kitty.
    fn knows_all_keys(&self) -> bool {
        let mut flags = 0_u8;
        // SAFETY: The value has the type that the header names, and it does not fail.
        unsafe { self.get(sys::DATA_KITTY_KEYBOARD_FLAGS, &mut flags) };
        flags != 0
    }

    /// Whether the program has the whole screen for itself, without history, as editors do.
    pub fn is_full_screen(&self) -> bool {
        let mut screen = sys::SCREEN_PRIMARY;
        // SAFETY: The value has the type that the header names, and it does not fail.
        unsafe { self.get(sys::DATA_ACTIVE_SCREEN, &mut screen) };
        screen != sys::SCREEN_PRIMARY
    }

    /// Whether what the mouse does with these keys held is for the program. It is not with those that
    /// are for the user: Shift and Command. Nor while the user looks at the history, as the program
    /// knows nothing of the lines there.
    pub fn gives_mouse(&self, held: Modifiers) -> bool {
        let is_for_user = held.shift || held.command;
        !is_for_user && REPORT_MOUSE.iter().any(|mode| self.has_mode(*mode)) && self.is_at_end()
    }

    /// Whether the program wants to hear of the mouse also if no button is held.
    pub fn gives_all_moves(&self) -> bool {
        self.has_mode(REPORT_MOVES)
    }

    /// What the wheel does with these keys held.
    pub fn wheel(&self, held: Modifiers) -> Wheel {
        if self.gives_mouse(held) {
            Wheel::Mouse
        } else if self.is_full_screen()
            && self.has_mode(WHEEL_IS_ARROWS)
            && !held.shift
            && !held.command
        {
            Wheel::Arrows
        } else {
            Wheel::History
        }
    }

    /// Whether the last lines are seen.
    pub fn is_at_end(&self) -> bool {
        let place = self.place();
        place.first + place.rows >= place.total
    }

    /// Whether the program can tell a paste from typing, and so does not run its lines by itself.
    pub fn is_bracketing(&self) -> bool {
        self.has_mode(BRACKETED_PASTE)
    }

    /// What the program reads if `text` is pasted. Nothing in it acts as a key but the ends of lines,
    /// if the program is not [bracketing](Self::is_bracketing).
    pub fn paste(&self, text: &str) -> Vec<u8> {
        let mut text = harmless(&text.replace("\r\n", "\n")).into_bytes();
        if text.is_empty() {
            return text;
        }
        let mut bytes = vec![0; text.len() + BRACKETS];
        let mut length = 0;
        // SAFETY: Both have the lengths that are named, and the length is written to a place for one.
        // It fails only if there is no room.
        unsafe {
            sys::ghostty_paste_encode(
                text.as_mut_ptr().cast(),
                text.len(),
                self.is_bracketing(),
                bytes.as_mut_ptr(),
                bytes.len(),
                &raw mut length,
            );
        }
        bytes.truncate(length);
        bytes
    }

    /// What the program reads when the terminal gets the focus, or loses it. Nothing, if it did not ask.
    pub fn report_focus(&self, has_focus: bool) -> Vec<u8> {
        if !self.has_mode(REPORT_FOCUS) {
            return Vec::new();
        }
        let event = if has_focus {
            sys::FOCUS_GAINED
        } else {
            sys::FOCUS_LOST
        };
        // SAFETY: It writes no more than there is room for, and the length to a place for one.
        written(|bytes, capacity, length| unsafe {
            sys::ghostty_focus_encode(event, bytes, capacity, length)
        })
    }
}

/// What a program reads of `text` that did not come from a key.
pub fn typed(text: &str) -> Vec<u8> {
    harmless(text).into_bytes()
}

/// `text` without what programs take for keys or commands: all control characters but tabs and the
/// ends of lines are spaces.
fn harmless(text: &str) -> String {
    let is_kept = |c: char| !c.is_control() || matches!(c, '\t' | '\n' | '\r');
    text.chars()
        .map(|c| if is_kept(c) { c } else { ' ' })
        .collect()
}

/// What `encode` writes, which takes a place, how much fits there, and where to tell the length.
fn written(mut encode: impl FnMut(*mut u8, usize, *mut usize) -> c_int) -> Vec<u8> {
    let mut bytes = vec![0; USUAL_LENGTH];
    let mut length = 0;
    let mut code = encode(bytes.as_mut_ptr(), bytes.len(), &raw mut length);
    if code == sys::OUT_OF_SPACE {
        bytes.resize(length, 0);
        code = encode(bytes.as_mut_ptr(), bytes.len(), &raw mut length);
    }
    bytes.truncate(if code == sys::SUCCESS { length } else { 0 });
    bytes
}

#[cfg(test)]
mod tests;
