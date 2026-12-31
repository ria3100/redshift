// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the keys and the mouse of a Mac are to a shell. Which bytes come of them is up to the host.

use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventPhase, NSEventType};
use redshift_protocol::message::Input;
use redshift_vt::{
    Edit, Key, KeyAction, KeyEvent, Modifiers, MouseAction, MouseButton, MouseEvent, OptionKey,
    Unit,
};

use crate::pointer::Turn;

/// Of the buttons that are neither left nor right.
const MIDDLE_NUMBER: isize = 2;

/// What a key is for that is pressed or released while a shell has the focus.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Meaning {
    /// For the program.
    Enter(Input),
    Scroll(Scroll),
    /// Not for the shell.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scroll {
    PageUp,
    PageDown,
    Start,
    End,
}

pub(crate) fn read(event: &NSEvent, option: OptionKey) -> KeyEvent {
    let flags = event.modifierFlags();
    let with = |flags| {
        let typed = event.charactersByApplyingModifiers(flags);
        text(&typed.map_or_default(|typed| typed.to_string()))
    };
    let action = if event.r#type() == NSEventType::KeyUp {
        KeyAction::Release
    } else if event.isARepeat() {
        KeyAction::Repeat
    } else {
        KeyAction::Press
    };
    KeyEvent {
        key: named(event.keyCode()),
        action,
        modifiers: held(event),
        text: with(of_text(flags, option)),
        alone: with(NSEventModifierFlags::empty()).chars().next(),
        option,
    }
}

/// Those of the modifiers that make a difference to the text of a key.
fn of_text(held: NSEventModifierFlags, option: OptionKey) -> NSEventModifierFlags {
    let mut of_text = NSEventModifierFlags::Shift | NSEventModifierFlags::CapsLock;
    if option == OptionKey::Types {
        of_text |= NSEventModifierFlags::Option;
    }
    held & of_text
}

fn held(event: &NSEvent) -> Modifiers {
    let flags = event.modifierFlags();
    Modifiers {
        shift: flags.contains(NSEventModifierFlags::Shift),
        control: flags.contains(NSEventModifierFlags::Control),
        option: flags.contains(NSEventModifierFlags::Option),
        command: flags.contains(NSEventModifierFlags::Command),
        caps_lock: flags.contains(NSEventModifierFlags::CapsLock),
    }
}

/// What the mouse does at the place `at`. `None` for a button that programs know nothing of.
pub(crate) fn read_mouse(event: &NSEvent, at: (f32, f32)) -> Option<MouseEvent> {
    const LEFT: Option<MouseButton> = Some(MouseButton::Left);
    const RIGHT: Option<MouseButton> = Some(MouseButton::Right);
    const MIDDLE: Option<MouseButton> = Some(MouseButton::Middle);
    let (action, button) = match event.r#type() {
        NSEventType::LeftMouseDown => (MouseAction::Press, LEFT),
        NSEventType::LeftMouseDragged => (MouseAction::Move, LEFT),
        NSEventType::LeftMouseUp => (MouseAction::Release, LEFT),
        NSEventType::RightMouseDown => (MouseAction::Press, RIGHT),
        NSEventType::RightMouseDragged => (MouseAction::Move, RIGHT),
        NSEventType::RightMouseUp => (MouseAction::Release, RIGHT),
        NSEventType::MouseMoved => (MouseAction::Move, None),
        _ if event.buttonNumber() != MIDDLE_NUMBER => return None,
        NSEventType::OtherMouseDown => (MouseAction::Press, MIDDLE),
        NSEventType::OtherMouseDragged => (MouseAction::Move, MIDDLE),
        NSEventType::OtherMouseUp => (MouseAction::Release, MIDDLE),
        _ => return None,
    };
    Some(MouseEvent {
        action,
        button,
        modifiers: held(event),
        at,
    })
}

/// What a press selects: more with each of several in a row.
pub(crate) fn unit_of(event: &NSEvent) -> Unit {
    // Only events of buttons have a number.
    if event.r#type() != NSEventType::LeftMouseDown {
        return Unit::Character;
    }
    match event.clickCount() {
        ..=1 => Unit::Character,
        2 => Unit::Word,
        _ => Unit::Line,
    }
}

/// How the wheel is turned. A line is `line` points high.
pub(crate) fn read_wheel(event: &NSEvent, at: (f32, f32), line: f64) -> Turn {
    let (phase, momentum) = (event.phase(), event.momentumPhase());
    // A wheel with notches has no phases: each is a movement.
    let is_new = phase.intersects(NSEventPhase::MayBegin | NSEventPhase::Began)
        || (phase.is_empty() && momentum.is_empty());
    let turned = event.scrollingDeltaY();
    let lines = if event.hasPreciseScrollingDeltas() {
        turned / line.max(1.0)
    } else if turned == 0.0 {
        0.0
    } else {
        // One that is turned slowly tells of less than a line.
        turned.signum() * turned.abs().round().max(1.0)
    };
    #[expect(clippy::cast_possible_truncation, reason = "a few lines")]
    let lines = lines as f32;
    Turn {
        is_new,
        lines,
        modifiers: held(event),
        at,
    }
}

/// `typed` without what stands for keys that type nothing: controls, and the private characters that
/// `AppKit` has for the arrows and others.
fn text(typed: &str) -> String {
    let is_none = |char: char| char.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&char);
    if typed.contains(is_none) {
        String::new()
    } else {
        typed.to_owned()
    }
}

/// `is_full_screen`: the program has the whole screen, without a history to scroll in.
pub(crate) fn meaning(event: KeyEvent, is_full_screen: bool) -> Meaning {
    let held = Modifiers {
        caps_lock: false,
        ..event.modifiers
    };
    let none = Modifiers::default();
    if event.action == KeyAction::Release {
        return Meaning::Enter(Input::Key(event));
    }
    let option = Modifiers {
        option: true,
        ..none
    };
    let command = Modifiers {
        command: true,
        ..none
    };
    let edit = match event.key {
        Key::ArrowLeft if held == option => Some(Edit::WordLeft),
        Key::ArrowRight if held == option => Some(Edit::WordRight),
        Key::ArrowLeft if held == command => Some(Edit::LineStart),
        Key::ArrowRight if held == command => Some(Edit::LineEnd),
        Key::Backspace if held == command => Some(Edit::DeleteToLineStart),
        _ => None,
    };
    if let Some(edit) = edit {
        return Meaning::Enter(Input::Edit(edit));
    }
    if held.command {
        return Meaning::Other;
    }
    let shift = Modifiers {
        shift: true,
        ..none
    };
    if held == shift && !is_full_screen {
        match event.key {
            Key::PageUp => return Meaning::Scroll(Scroll::PageUp),
            Key::PageDown => return Meaning::Scroll(Scroll::PageDown),
            Key::Home => return Meaning::Scroll(Scroll::Start),
            Key::End => return Meaning::Scroll(Scroll::End),
            _ => {}
        }
    }
    Meaning::Enter(Input::Key(event))
}

/// Stops a program, as Control-C does.
pub(crate) fn interrupt() -> Input {
    Input::Key(KeyEvent {
        key: Key::C,
        action: KeyAction::Press,
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
        text: "c".into(),
        alone: Some('c'),
        option: OptionKey::Types,
    })
}

/// By the virtual key code that macOS has for it (`kVK_…`).
#[expect(clippy::too_many_lines, reason = "a table")]
fn named(code: u16) -> Key {
    match code {
        0x00 => Key::A,
        0x01 => Key::S,
        0x02 => Key::D,
        0x03 => Key::F,
        0x04 => Key::H,
        0x05 => Key::G,
        0x06 => Key::Z,
        0x07 => Key::X,
        0x08 => Key::C,
        0x09 => Key::V,
        0x0A => Key::IntlBackslash,
        0x0B => Key::B,
        0x0C => Key::Q,
        0x0D => Key::W,
        0x0E => Key::E,
        0x0F => Key::R,
        0x10 => Key::Y,
        0x11 => Key::T,
        0x12 => Key::Digit1,
        0x13 => Key::Digit2,
        0x14 => Key::Digit3,
        0x15 => Key::Digit4,
        0x16 => Key::Digit6,
        0x17 => Key::Digit5,
        0x18 => Key::Equal,
        0x19 => Key::Digit9,
        0x1A => Key::Digit7,
        0x1B => Key::Minus,
        0x1C => Key::Digit8,
        0x1D => Key::Digit0,
        0x1E => Key::BracketRight,
        0x1F => Key::O,
        0x20 => Key::U,
        0x21 => Key::BracketLeft,
        0x22 => Key::I,
        0x23 => Key::P,
        0x24 => Key::Enter,
        0x25 => Key::L,
        0x26 => Key::J,
        0x27 => Key::Quote,
        0x28 => Key::K,
        0x29 => Key::Semicolon,
        0x2A => Key::Backslash,
        0x2B => Key::Comma,
        0x2C => Key::Slash,
        0x2D => Key::N,
        0x2E => Key::M,
        0x2F => Key::Period,
        0x30 => Key::Tab,
        0x31 => Key::Space,
        0x32 => Key::Backquote,
        0x33 => Key::Backspace,
        0x35 => Key::Escape,
        0x36 => Key::MetaRight,
        0x37 => Key::MetaLeft,
        0x38 => Key::ShiftLeft,
        0x39 => Key::CapsLock,
        0x3A => Key::AltLeft,
        0x3B => Key::ControlLeft,
        0x3C => Key::ShiftRight,
        0x3D => Key::AltRight,
        0x3E => Key::ControlRight,
        0x40 => Key::F17,
        0x41 => Key::NumpadDecimal,
        0x43 => Key::NumpadMultiply,
        0x45 => Key::NumpadAdd,
        0x47 => Key::NumpadClear,
        0x4B => Key::NumpadDivide,
        0x4C => Key::NumpadEnter,
        0x4E => Key::NumpadSubtract,
        0x4F => Key::F18,
        0x50 => Key::F19,
        0x51 => Key::NumpadEqual,
        0x52 => Key::Numpad0,
        0x53 => Key::Numpad1,
        0x54 => Key::Numpad2,
        0x55 => Key::Numpad3,
        0x56 => Key::Numpad4,
        0x57 => Key::Numpad5,
        0x58 => Key::Numpad6,
        0x59 => Key::Numpad7,
        0x5A => Key::F20,
        0x5B => Key::Numpad8,
        0x5C => Key::Numpad9,
        0x5D => Key::IntlYen,
        0x5E => Key::IntlRo,
        0x5F => Key::NumpadComma,
        0x60 => Key::F5,
        0x61 => Key::F6,
        0x62 => Key::F7,
        0x63 => Key::F3,
        0x64 => Key::F8,
        0x65 => Key::F9,
        0x67 => Key::F11,
        0x69 => Key::F13,
        0x6A => Key::F16,
        0x6B => Key::F14,
        0x6D => Key::F10,
        0x6E => Key::ContextMenu,
        0x6F => Key::F12,
        0x71 => Key::F15,
        0x72 => Key::Help,
        0x73 => Key::Home,
        0x74 => Key::PageUp,
        0x75 => Key::Delete,
        0x76 => Key::F4,
        0x77 => Key::End,
        0x78 => Key::F2,
        0x79 => Key::PageDown,
        0x7A => Key::F1,
        0x7B => Key::ArrowLeft,
        0x7C => Key::ArrowRight,
        0x7D => Key::ArrowDown,
        0x7E => Key::ArrowUp,
        _ => Key::Unidentified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers {
        shift: false,
        control: false,
        option: false,
        command: false,
        caps_lock: false,
    };
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        ..NONE
    };
    const CONTROL: Modifiers = Modifiers {
        control: true,
        ..NONE
    };
    const OPTION: Modifiers = Modifiers {
        option: true,
        ..NONE
    };
    const COMMAND: Modifiers = Modifiers {
        command: true,
        ..NONE
    };

    fn event(key: Key, modifiers: Modifiers) -> KeyEvent {
        KeyEvent {
            key,
            action: KeyAction::Press,
            modifiers,
            text: String::new(),
            alone: None,
            option: OptionKey::Types,
        }
    }

    #[test]
    fn option_makes_no_other_text_where_it_is_meta() {
        let (shift, option) = (NSEventModifierFlags::Shift, NSEventModifierFlags::Option);
        let held = shift | option | NSEventModifierFlags::Control;
        assert_eq!(of_text(held, OptionKey::Types), shift | option);
        assert_eq!(of_text(held, OptionKey::IsMeta), shift, "still a capital");
    }

    #[test]
    fn keys_that_type_nothing_have_no_text() {
        for (typed, wanted) in [
            ("a", "a"),
            ("漢", "漢"),
            ("\u{f700}", ""),
            ("\r", ""),
            ("\u{7f}", ""),
            ("\u{1b}", ""),
            ("\t", ""),
            ("\u{19}", ""),
        ] {
            assert_eq!(text(typed), wanted, "{typed:?}");
        }
    }

    #[test]
    fn keys_of_a_mac_that_edit_text_do_so_in_a_shell() {
        for (key, modifiers, wanted) in [
            (Key::ArrowLeft, OPTION, Edit::WordLeft),
            (Key::ArrowRight, OPTION, Edit::WordRight),
            (Key::ArrowLeft, COMMAND, Edit::LineStart),
            (Key::ArrowRight, COMMAND, Edit::LineEnd),
            (Key::Backspace, COMMAND, Edit::DeleteToLineStart),
        ] {
            let caps = Modifiers {
                caps_lock: true,
                ..modifiers
            };
            for modifiers in [modifiers, caps] {
                let meaning = meaning(event(key, modifiers), true);
                assert_eq!(meaning, Meaning::Enter(Input::Edit(wanted)));
            }
        }
    }

    #[test]
    fn a_shell_gets_all_keys_but_those_of_the_app_and_the_window() {
        let both = |one: Modifiers, two: Modifiers| Modifiers {
            shift: one.shift || two.shift,
            control: one.control || two.control,
            option: one.option || two.option,
            command: one.command || two.command,
            caps_lock: false,
        };
        for (key, modifiers) in [
            (Key::Tab, NONE),
            (Key::Tab, SHIFT),
            (Key::Escape, NONE),
            (Key::C, CONTROL),
            (Key::ArrowLeft, both(OPTION, SHIFT)),
            (Key::Backspace, OPTION),
            (Key::PageUp, NONE),
            (Key::PageUp, CONTROL),
        ] {
            let event = event(key, modifiers);
            let wanted = Meaning::Enter(Input::Key(event.clone()));
            assert_eq!(meaning(event, false), wanted, "{key:?}");
        }
        for (key, modifiers) in [
            (Key::V, COMMAND),
            (Key::ArrowUp, COMMAND),
            (Key::ArrowLeft, both(COMMAND, SHIFT)),
            (Key::Tab, both(COMMAND, CONTROL)),
        ] {
            assert_eq!(meaning(event(key, modifiers), false), Meaning::Other);
        }
    }

    #[test]
    fn the_history_is_scrolled_unless_the_program_has_the_whole_screen() {
        for (key, wanted) in [
            (Key::PageUp, Scroll::PageUp),
            (Key::PageDown, Scroll::PageDown),
            (Key::Home, Scroll::Start),
            (Key::End, Scroll::End),
        ] {
            let event = event(key, SHIFT);
            assert_eq!(meaning(event.clone(), false), Meaning::Scroll(wanted));
            let enters = Meaning::Enter(Input::Key(event.clone()));
            assert_eq!(meaning(event, true), enters);
        }
    }

    #[test]
    fn codes_are_places_on_the_keyboard() {
        for (code, key) in [
            (0x00, Key::A),
            (0x24, Key::Enter),
            (0x4C, Key::NumpadEnter),
            (0x5D, Key::IntlYen),
            (0x7E, Key::ArrowUp),
            (0x66, Key::Unidentified),
        ] {
            assert_eq!(named(code), key);
        }
    }
}
