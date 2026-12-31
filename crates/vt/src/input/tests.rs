// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is expected is from the documents, not from the library: “XTerm Control Sequences”
//! (<https://invisible-island.net/xterm/ctlseqs/ctlseqs.html>) and the keyboard protocol of kitty
//! (<https://sw.kovidgoyal.net/kitty/keyboard-protocol/>).

use std::path::Path;

use super::*;
use crate::Size;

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
const CELL: CellSize = CellSize {
    width: 8,
    height: 16,
};

/// One of 100 to 40 whose program wrote `asked`.
fn terminal(asked: &str) -> Terminal {
    let size = Size {
        columns: 100,
        rows: 40,
    };
    let mut terminal = Terminal::new(size, 100).unwrap();
    terminal.write(asked.as_bytes());
    terminal
}

fn both(one: Modifiers, other: Modifiers) -> Modifiers {
    Modifiers {
        shift: one.shift || other.shift,
        control: one.control || other.control,
        option: one.option || other.option,
        command: one.command || other.command,
        caps_lock: one.caps_lock || other.caps_lock,
    }
}

fn press(key: Key, modifiers: Modifiers, text: &str, alone: &str) -> KeyEvent {
    KeyEvent {
        key,
        action: KeyAction::Press,
        modifiers,
        text: text.into(),
        alone: alone.chars().next(),
        option: OptionKey::Types,
    }
}

/// As text to read: a byte that is not ASCII, or controls something, as `\x…`.
fn shown(bytes: &[u8]) -> String {
    bytes.escape_ascii().to_string()
}

#[track_caller]
fn assert_types(asked: &str, option: OptionKey, cases: &[(KeyEvent, &[u8])]) {
    let mut keyboard = Keyboard::new().unwrap();
    let asking = terminal(asked);
    // A window that came later knows the same.
    let restored = Terminal::restore(&asking.snapshot().unwrap(), 100).unwrap();
    let mut wrong = Vec::new();
    for (at, (event, wanted)) in cases.iter().enumerate() {
        let event = KeyEvent {
            option,
            ..event.clone()
        };
        for terminal in [&asking, &restored] {
            let bytes = keyboard.encode(terminal, &event);
            if bytes != *wanted {
                wrong.push(format!("{at}: {}, not {}", shown(&bytes), shown(wanted)));
            }
        }
    }
    assert!(wrong.is_empty(), "{asked:?}\n{}", wrong.join("\n"));
}

/// Keys that type nothing: with nothing asked for, and with the keys of the cursor as an application
/// wants them (DECCKM).
const FUNCTIONS: [(Key, &[u8], &[u8]); 22] = [
    (Key::ArrowUp, b"\x1b[A", b"\x1bOA"),
    (Key::ArrowDown, b"\x1b[B", b"\x1bOB"),
    (Key::ArrowRight, b"\x1b[C", b"\x1bOC"),
    (Key::ArrowLeft, b"\x1b[D", b"\x1bOD"),
    (Key::Home, b"\x1b[H", b"\x1bOH"),
    (Key::End, b"\x1b[F", b"\x1bOF"),
    (Key::Delete, b"\x1b[3~", b"\x1b[3~"),
    (Key::PageUp, b"\x1b[5~", b"\x1b[5~"),
    (Key::PageDown, b"\x1b[6~", b"\x1b[6~"),
    (Key::F1, b"\x1bOP", b"\x1bOP"),
    (Key::F2, b"\x1bOQ", b"\x1bOQ"),
    (Key::F3, b"\x1bOR", b"\x1bOR"),
    (Key::F4, b"\x1bOS", b"\x1bOS"),
    (Key::F5, b"\x1b[15~", b"\x1b[15~"),
    (Key::F6, b"\x1b[17~", b"\x1b[17~"),
    (Key::F7, b"\x1b[18~", b"\x1b[18~"),
    (Key::F8, b"\x1b[19~", b"\x1b[19~"),
    (Key::F9, b"\x1b[20~", b"\x1b[20~"),
    (Key::F10, b"\x1b[21~", b"\x1b[21~"),
    (Key::F11, b"\x1b[23~", b"\x1b[23~"),
    (Key::F12, b"\x1b[24~", b"\x1b[24~"),
    (Key::Escape, b"\x1b", b"\x1b"),
];

#[test]
fn keys_that_type_nothing_are_those_of_xterm() {
    let usual = FUNCTIONS.map(|(key, usual, _)| (press(key, NONE, "", ""), usual));
    let of_application = FUNCTIONS.map(|(key, _, other)| (press(key, NONE, "", ""), other));
    assert_types("", OptionKey::Types, &usual);
    assert_types("\x1b[?1h", OptionKey::Types, &of_application);
    assert_types("\x1b[?1h\x1b[?1l", OptionKey::Types, &usual);
}

#[test]
fn held_keys_are_numbers_as_with_xterm() {
    let shift_control = both(SHIFT, CONTROL);
    // The same with DECCKM: a number needs the longer form.
    for asked in ["", "\x1b[?1h"] {
        assert_types(
            asked,
            OptionKey::Types,
            &[
                (press(Key::ArrowUp, SHIFT, "", ""), b"\x1b[1;2A"),
                (press(Key::ArrowUp, OPTION, "", ""), b"\x1b[1;3A"),
                (
                    press(Key::ArrowUp, both(SHIFT, OPTION), "", ""),
                    b"\x1b[1;4A",
                ),
                (press(Key::ArrowLeft, CONTROL, "", ""), b"\x1b[1;5D"),
                (press(Key::ArrowRight, shift_control, "", ""), b"\x1b[1;6C"),
                (
                    press(Key::ArrowDown, both(OPTION, CONTROL), "", ""),
                    b"\x1b[1;7B",
                ),
                (
                    press(Key::End, both(shift_control, OPTION), "", ""),
                    b"\x1b[1;8F",
                ),
                (press(Key::Home, SHIFT, "", ""), b"\x1b[1;2H"),
                (press(Key::F1, SHIFT, "", ""), b"\x1b[1;2P"),
                (press(Key::F5, SHIFT, "", ""), b"\x1b[15;2~"),
                (press(Key::Delete, CONTROL, "", ""), b"\x1b[3;5~"),
                (press(Key::PageUp, SHIFT, "", ""), b"\x1b[5;2~"),
            ],
        );
    }
}

#[test]
fn characters_and_control_are_as_kitty_describes_the_old_way() {
    let control = [
        (Key::A, "a", b"\x01"),
        (Key::C, "c", b"\x03"),
        (Key::D, "d", b"\x04"),
        (Key::I, "i", b"\x09"),
        (Key::Z, "z", b"\x1a"),
        (Key::BracketLeft, "[", b"\x1b"),
        (Key::Backslash, "\\", b"\x1c"),
        (Key::BracketRight, "]", b"\x1d"),
        (Key::Digit3, "3", b"\x1b"),
        (Key::Space, " ", b"\x00"),
    ]
    .map(|(key, text, wanted)| (press(key, CONTROL, text, text), wanted.as_slice()));
    assert_types("", OptionKey::Types, &control);
    let caps = Modifiers {
        caps_lock: true,
        ..NONE
    };
    assert_types(
        "",
        OptionKey::Types,
        &[
            (press(Key::A, NONE, "a", "a"), b"a"),
            (press(Key::A, SHIFT, "A", "a"), b"A"),
            (press(Key::A, caps, "A", "a"), b"A"),
            (press(Key::C, both(caps, CONTROL), "C", "c"), b"\x03"),
            (press(Key::Digit3, SHIFT, "#", "3"), b"#"),
            (press(Key::IntlYen, NONE, "¥", "¥"), "¥".as_bytes()),
            (press(Key::A, COMMAND, "a", "a"), b""),
        ],
    );
}

/// Without, Control, Option, Shift, both with Shift, and Control with Option.
#[test]
fn the_keys_of_typewriters_are_as_kitty_describes_the_old_way() {
    let modifiers = [
        NONE,
        CONTROL,
        OPTION,
        SHIFT,
        both(CONTROL, SHIFT),
        both(OPTION, SHIFT),
        both(CONTROL, OPTION),
    ];
    let table: [(Key, &str, [&[u8]; 7]); 5] = [
        (
            Key::Enter,
            "",
            [b"\r", b"\r", b"\x1b\r", b"\r", b"\r", b"\x1b\r", b"\x1b\r"],
        ),
        (
            Key::Escape,
            "",
            [
                b"\x1b",
                b"\x1b",
                b"\x1b\x1b",
                b"\x1b",
                b"\x1b",
                b"\x1b\x1b",
                b"\x1b\x1b",
            ],
        ),
        (
            Key::Backspace,
            "",
            [
                b"\x7f",
                b"\x08",
                b"\x1b\x7f",
                b"\x7f",
                b"\x08",
                b"\x1b\x7f",
                b"\x1b\x08",
            ],
        ),
        (
            Key::Tab,
            "",
            [
                b"\t",
                b"\t",
                b"\x1b\t",
                b"\x1b[Z",
                b"\x1b[Z",
                b"\x1b\x1b[Z",
                b"\x1b\t",
            ],
        ),
        (
            Key::Space,
            " ",
            [b" ", b"\0", b"\x1b ", b" ", b"\0", b"\x1b ", b"\x1b\0"],
        ),
    ];
    for (key, text, wanted) in table {
        let cases: Vec<_> = modifiers
            .into_iter()
            .zip(wanted)
            .map(|(modifiers, wanted)| (press(key, modifiers, text, text), wanted))
            .collect();
        assert_types("", OptionKey::IsMeta, &cases);
    }
}

/// What was not asked for would be read as text, by shells for example.
#[test]
fn a_program_that_asked_for_nothing_gets_what_xterm_sends_by_itself() {
    let shift_control = both(SHIFT, CONTROL);
    let cases: [(KeyEvent, &[u8]); 9] = [
        (press(Key::C, shift_control, "C", "c"), b"\x03"),
        (press(Key::M, CONTROL, "m", "m"), b"\r"),
        (press(Key::I, shift_control, "I", "i"), b"\t"),
        (press(Key::Digit2, shift_control, "@", "2"), b"\0"),
        (press(Key::Minus, shift_control, "_", "-"), b"\x1f"),
        (press(Key::Slash, CONTROL, "/", "/"), b"\x1f"),
        (press(Key::Semicolon, CONTROL, ";", ";"), b";"),
        (press(Key::Digit1, CONTROL, "1", "1"), b"1"),
        (press(Key::Backspace, shift_control, "", ""), b"\x08"),
    ];
    assert_types("", OptionKey::Types, &cases);
    assert_types("\x1b[>4;2m\x1b[>4;0m", OptionKey::Types, &cases);
    assert_types("\x1b[>1u\x1b[<u", OptionKey::Types, &cases);
}

/// Of a Russian and a Japanese keyboard.
#[test]
fn control_goes_by_the_place_if_the_key_types_no_letter_of_ascii() {
    assert_types(
        "",
        OptionKey::Types,
        &[
            (press(Key::C, CONTROL, "с", "с"), b"\x03"),
            (press(Key::D, CONTROL, "в", "в"), b"\x04"),
            (press(Key::C, CONTROL, "そ", "そ"), b"\x03"),
            (press(Key::BracketRight, CONTROL, "[", "["), b"\x1b"),
        ],
    );
}

#[test]
fn option_types_or_is_meta() {
    let control_option = both(CONTROL, OPTION);
    let yen: KeyEvent = press(Key::IntlYen, OPTION, "\\", "¥");
    assert_types(
        "",
        OptionKey::Types,
        &[
            (press(Key::A, OPTION, "å", "a"), "å".as_bytes()),
            (yen, b"\\"),
            (press(Key::A, control_option, "a", "a"), b"\x01"),
            (press(Key::Backspace, OPTION, "", ""), b"\x1b\x7f"),
        ],
    );
    assert_types(
        "",
        OptionKey::IsMeta,
        &[
            (press(Key::A, OPTION, "a", "a"), b"\x1ba"),
            (press(Key::A, both(SHIFT, OPTION), "A", "a"), b"\x1bA"),
            (press(Key::Period, OPTION, ".", "."), b"\x1b."),
            (press(Key::A, control_option, "a", "a"), b"\x1b\x01"),
            (press(Key::Digit3, control_option, "3", "3"), b"\x1b\x1b"),
            (press(Key::Semicolon, control_option, ";", ";"), b"\x1b;"),
        ],
    );
    // What it typed is no key, so the program does not take it for one with Alt.
    for asked in ["\x1b[>4;2m", "\x1b[>1u", "\x1b[>31u"] {
        let typed = press(Key::L, OPTION, "@", "l");
        assert_types(asked, OptionKey::Types, &[(typed, b"@")]);
    }
}

#[test]
fn what_edits_text_elsewhere_does_in_a_shell() {
    let edits = [
        Edit::WordLeft,
        Edit::WordRight,
        Edit::LineStart,
        Edit::LineEnd,
        Edit::DeleteToLineStart,
    ];
    let of_shells: [&[u8]; 5] = [b"\x1bb", b"\x1bf", b"\x01", b"\x05", b"\x15"];
    let of_kitty: [&[u8]; 5] = [
        b"\x1b[1;3D",
        b"\x1b[1;3C",
        b"\x1b[H",
        b"\x1b[F",
        b"\x1b[117;5u",
    ];
    let mut keyboard = Keyboard::new().unwrap();
    for (asked, wanted) in [
        ("", of_shells),
        ("\x1b[?1h", of_shells),
        ("\x1b[>1u", of_kitty),
    ] {
        let terminal = terminal(asked);
        assert_eq!(edits.map(|edit| keyboard.edit(&terminal, edit)), wanted);
    }
    assert_eq!(format!("{:?}", Edit::LineEnd), "Edit { .. }");
}

/// `modifyOtherKeys` of xterm.
#[test]
fn a_program_can_ask_xterm_for_more() {
    let cases: [(KeyEvent, &[u8]); 8] = [
        (press(Key::A, NONE, "a", "a"), b"a"),
        (press(Key::Enter, NONE, "", ""), b"\r"),
        (press(Key::Tab, SHIFT, "", ""), b"\x1b[27;2;9~"),
        (press(Key::Tab, OPTION, "", ""), b"\x1b[27;3;9~"),
        (press(Key::Enter, SHIFT, "", ""), b"\x1b[27;2;13~"),
        (press(Key::I, CONTROL, "i", "i"), b"\x1b[27;5;105~"),
        (press(Key::Q, SHIFT, "Q", "q"), b"\x1b[27;2;81~"),
        (press(Key::Digit1, SHIFT, "!", "1"), b"!"),
    ];
    assert_types("\x1b[>4;2m", OptionKey::Types, &cases);
}

/// Its flag 1, to tell all keys apart.
#[test]
fn a_program_can_ask_for_the_keys_of_kitty() {
    let caps = Modifiers {
        caps_lock: true,
        ..NONE
    };
    let cases: [(KeyEvent, &[u8]); 16] = [
        (press(Key::A, NONE, "a", "a"), b"a"),
        (press(Key::A, SHIFT, "A", "a"), b"A"),
        (press(Key::Enter, NONE, "", ""), b"\r"),
        (press(Key::Tab, NONE, "", ""), b"\t"),
        (press(Key::Backspace, NONE, "", ""), b"\x7f"),
        (press(Key::Escape, NONE, "", ""), b"\x1b[27u"),
        (press(Key::Enter, SHIFT, "", ""), b"\x1b[13;2u"),
        (press(Key::C, CONTROL, "c", "c"), b"\x1b[99;5u"),
        (press(Key::A, both(SHIFT, CONTROL), "A", "a"), b"\x1b[97;6u"),
        (press(Key::C, both(caps, CONTROL), "C", "c"), b"\x1b[99;69u"),
        (press(Key::ArrowUp, CONTROL, "", ""), b"\x1b[1;5A"),
        (press(Key::Home, NONE, "", ""), b"\x1b[H"),
        (press(Key::F3, NONE, "", ""), b"\x1b[13~"),
        (press(Key::F5, SHIFT, "", ""), b"\x1b[15;2~"),
        (press(Key::F13, NONE, "", ""), b"\x1b[57376u"),
        (press(Key::NumpadEnter, NONE, "", ""), b"\x1b[57414u"),
    ];
    assert_types("\x1b[>1u", OptionKey::Types, &cases);
    let meta = [(press(Key::A, OPTION, "a", "a"), b"\x1b[97;3u" as &[u8])];
    assert_types("\x1b[>1u", OptionKey::IsMeta, &meta);
}

/// Its flags 2, 4, 8 and 16.
#[test]
fn a_program_can_ask_for_all_of_a_key() {
    let of = |action, event| KeyEvent { action, ..event };
    let control_a = || press(Key::A, CONTROL, "a", "a");
    let shift_a = || press(Key::A, SHIFT, "A", "a");
    assert_types(
        "\x1b[>3u",
        OptionKey::Types,
        &[
            (control_a(), b"\x1b[97;5u"),
            (of(KeyAction::Repeat, control_a()), b"\x1b[97;5:2u"),
            (of(KeyAction::Release, control_a()), b"\x1b[97;5:3u"),
            (of(KeyAction::Release, press(Key::Enter, NONE, "", "")), b""),
        ],
    );
    assert_types(
        "\x1b[>5u",
        OptionKey::Types,
        &[
            (
                press(Key::A, both(SHIFT, CONTROL), "A", "a"),
                b"\x1b[97:65;6u",
            ),
            (press(Key::C, CONTROL, "с", "с"), b"\x1b[1089::99;5u"),
        ],
    );
    assert_types(
        "\x1b[>9u",
        OptionKey::Types,
        &[
            (shift_a(), b"\x1b[97;2u"),
            (press(Key::Enter, NONE, "", ""), b"\x1b[13u"),
            (press(Key::ShiftLeft, SHIFT, "", ""), b"\x1b[57441;2u"),
        ],
    );
    assert_types(
        "\x1b[>25u",
        OptionKey::Types,
        &[(shift_a(), b"\x1b[97;2;65u")],
    );
}

#[test]
fn only_a_program_that_asked_hears_of_a_key_that_is_let_go() {
    let release = |event| KeyEvent {
        action: KeyAction::Release,
        ..event
    };
    let nothing: &[u8] = b"";
    for asked in ["", "\x1b[>4;2m", "\x1b[>1u"] {
        let cases = [
            release(press(Key::A, NONE, "a", "a")),
            release(press(Key::I, CONTROL, "i", "i")),
            release(press(Key::Enter, SHIFT, "", "")),
        ];
        assert_types(
            asked,
            OptionKey::Types,
            &cases.map(|event| (event, nothing)),
        );
    }
}

/// A Mac has no Num Lock, and digits are what is wanted of them.
#[test]
fn the_keypad_types_digits_unless_a_program_insists() {
    let five = || press(Key::Numpad5, NONE, "5", "5");
    let enter = || press(Key::NumpadEnter, NONE, "", "");
    assert_types("", OptionKey::Types, &[(five(), b"5"), (enter(), b"\r")]);
    assert_types(
        "\x1b=",
        OptionKey::Types,
        &[(five(), b"5"), (enter(), b"\r")],
    );
    let insists = "\x1b=\x1b[?1035l";
    assert_types(
        insists,
        OptionKey::Types,
        &[(five(), b"\x1bOu"), (enter(), b"\x1bOM")],
    );
}

#[test]
fn what_is_typed_is_not_told_to_a_log() {
    let event = press(Key::S, SHIFT, "S", "s");
    assert_eq!(format!("{event:?}"), "KeyEvent { .. }");
}

#[test]
fn a_key_with_much_text_is_whole() {
    let text = "あ".repeat(USUAL_LENGTH);
    let event = press(Key::Unidentified, NONE, &text, "");
    assert_types("", OptionKey::Types, &[(event, text.as_bytes())]);
}

#[test]
fn the_keys_are_numbered_as_in_the_header() {
    let header = Path::new(env!("LIBGHOSTTY_VT")).join("Headers/ghostty/vt/key/event.h");
    let header = std::fs::read_to_string(header).unwrap();
    let plain = |name: &str| name.replace('_', "").to_lowercase();
    let known: Vec<_> = header
        .lines()
        .filter_map(|line| line.trim().strip_prefix("GHOSTTY_KEY_")?.strip_suffix(','))
        .filter_map(|line| line.split_once(" = "))
        .map(|(name, number)| (plain(name), number.to_owned()))
        .collect();
    for key in KEYS {
        let here = (plain(&format!("{key:?}")), (*key as c_int).to_string());
        assert!(known.contains(&here), "not in the header: {here:?}");
    }
}

fn mouse(action: MouseAction, button: Option<MouseButton>, at: (f32, f32)) -> MouseEvent {
    MouseEvent {
        action,
        button,
        modifiers: NONE,
        at,
    }
}

/// What a program reads of all `events`.
fn heard(asked: &str, events: &[MouseEvent]) -> String {
    let (mut mouse, terminal) = (Mouse::new().unwrap(), terminal(asked));
    let bytes = events
        .iter()
        .map(|event| mouse.encode(&terminal, CELL, *event));
    shown(&bytes.collect::<Vec<_>>().concat())
}

/// A click in the third column of the second row, and a drag to the next column.
fn drag() -> [MouseEvent; 4] {
    let left = Some(MouseButton::Left);
    [
        mouse(MouseAction::Press, left, (2.5, 1.5)),
        mouse(MouseAction::Move, left, (2.9, 1.5)),
        mouse(MouseAction::Move, left, (3.1, 1.5)),
        mouse(MouseAction::Release, left, (3.1, 1.5)),
    ]
}

#[test]
fn a_program_hears_of_the_mouse_what_it_asked_for() {
    assert_eq!(heard("", &drag()), "");
    // X10, clicks, those with moves between, and all moves.
    assert_eq!(heard("\x1b[?9h", &drag()), r#"\x1b[M #\""#);
    assert_eq!(heard("\x1b[?1000h", &drag()), r#"\x1b[M #\"\x1b[M#$\""#);
    assert_eq!(
        heard("\x1b[?1002h", &drag()),
        r#"\x1b[M #\"\x1b[M@$\"\x1b[M#$\""#
    );
    let hover = [mouse(MouseAction::Move, None, (0.0, 0.0))];
    assert_eq!(heard("\x1b[?1002h", &hover), "");
    assert_eq!(heard("\x1b[?1003h", &hover), r"\x1b[MC!!");
}

#[test]
fn the_mouse_is_told_in_the_way_that_was_asked_for() {
    let sgr = r"\x1b[<0;3;2M\x1b[<32;4;2M\x1b[<0;4;2m";
    assert_eq!(heard("\x1b[?1002h\x1b[?1006h", &drag()), sgr);
    let urxvt = r"\x1b[32;3;2M\x1b[64;4;2M\x1b[35;4;2M";
    assert_eq!(heard("\x1b[?1002h\x1b[?1015h", &drag()), urxvt);
    // The 97th column is 32 + 97 = 129, as UTF-8.
    let far = [mouse(
        MouseAction::Press,
        Some(MouseButton::Left),
        (96.5, 0.5),
    )];
    assert_eq!(heard("\x1b[?1000h\x1b[?1005h", &far), r"\x1b[M \xc2\x81!");
    assert_eq!(heard("\x1b[?1000h\x1b[?1016h", &far), r"\x1b[<0;772;8M");
}

#[test]
fn buttons_the_wheel_and_held_keys_have_the_numbers_of_xterm() {
    let press = |button| mouse(MouseAction::Press, Some(button), (0.5, 0.5));
    let with = |modifiers| MouseEvent {
        modifiers,
        ..press(MouseButton::Left)
    };
    for (event, number) in [
        (press(MouseButton::Left), 0),
        (press(MouseButton::Middle), 1),
        (press(MouseButton::Right), 2),
        (press(MouseButton::WheelUp), 64),
        (press(MouseButton::WheelDown), 65),
        (with(SHIFT), 4),
        (with(OPTION), 8),
        (with(CONTROL), 16),
    ] {
        let wanted = format!(r"\x1b[<{number};1;1M");
        assert_eq!(heard("\x1b[?1000h\x1b[?1006h", &[event]), wanted);
    }
}

#[test]
fn a_drag_out_of_the_terminal_stays_at_its_edge() {
    let left = Some(MouseButton::Left);
    let events = [
        mouse(MouseAction::Press, left, (2.5, 1.5)),
        mouse(MouseAction::Move, left, (-3.0, 90.0)),
        mouse(MouseAction::Release, left, (300.0, -8.0)),
    ];
    let wanted = r"\x1b[<0;3;2M\x1b[<32;1;40M\x1b[<0;100;1m";
    assert_eq!(heard("\x1b[?1002h\x1b[?1006h", &events), wanted);
}

#[test]
fn a_paste_ends_its_lines_as_the_return_key_does() {
    let terminal = terminal("");
    assert!(!terminal.is_bracketing());
    assert_eq!(shown(&terminal.paste("a\nb\r\nc\n")), r"a\rb\rc\r");
    assert_eq!(terminal.paste(""), b"");
}

#[test]
fn a_program_can_ask_where_a_paste_begins_and_ends() {
    let terminal = terminal("\x1b[?2004h");
    assert!(terminal.is_bracketing());
    assert_eq!(
        shown(&terminal.paste("a\nb\r\nc")),
        r"\x1b[200~a\nb\nc\x1b[201~"
    );
    assert_eq!(terminal.paste(""), b"");
}

#[test]
fn nothing_in_a_paste_is_a_key_or_a_command() {
    let hostile = "a\x1b[201~\x03\x04\x7f\u{9b}201~\tb";
    let harmless = r"a [201~    201~\tb";
    let bracketed = format!(r"\x1b[200~{harmless}\x1b[201~");
    assert_eq!(shown(&terminal("").paste(hostile)), harmless);
    assert_eq!(shown(&terminal("\x1b[?2004h").paste(hostile)), bracketed);
}

#[test]
fn a_program_hears_of_the_focus_if_it_asked() {
    let focus = |asked| [true, false].map(|has_focus| terminal(asked).report_focus(has_focus));
    assert_eq!(focus(""), [b"", b""]);
    assert_eq!(focus("\x1b[?1004h"), [b"\x1b[I", b"\x1b[O"]);
}

#[test]
fn an_editor_has_the_whole_screen() {
    assert!(!terminal("").is_full_screen());
    assert!(terminal("\x1b[?1049h").is_full_screen());
    assert!(!terminal("\x1b[?1049h\x1b[?1049l").is_full_screen());
}

#[test]
fn the_mouse_is_for_the_user_in_the_history_and_with_shift_or_command() {
    let caps = Modifiers {
        caps_lock: true,
        ..NONE
    };
    for asked in ["\x1b[?9h", "\x1b[?1000h", "\x1b[?1002h", "\x1b[?1003h"] {
        let mut terminal = terminal(asked);
        for held in [NONE, CONTROL, OPTION, caps] {
            assert!(terminal.gives_mouse(held), "{asked:?}");
            assert_eq!(terminal.wheel(held), Wheel::Mouse);
        }
        for held in [SHIFT, COMMAND, both(SHIFT, CONTROL)] {
            assert!(!terminal.gives_mouse(held), "{asked:?}");
            assert_eq!(terminal.wheel(held), Wheel::History);
        }
        assert_eq!(terminal.gives_all_moves(), asked == "\x1b[?1003h");
        terminal.write("\r\n".repeat(200).as_bytes());
        assert!(terminal.gives_mouse(NONE));
        terminal.scroll_to(0);
        assert!(!terminal.gives_mouse(NONE));
        assert_eq!(terminal.wheel(NONE), Wheel::History);
    }
}

#[test]
fn the_wheel_is_the_arrows_only_where_there_is_no_history() {
    for (asked, wanted) in [
        ("", Wheel::History),
        ("\x1b[?1007h", Wheel::History),
        ("\x1b[?1049h", Wheel::Arrows),
        ("\x1b[?1049h\x1b[?1007l", Wheel::History),
        ("\x1b[?1049h\x1b[?1000h", Wheel::Mouse),
    ] {
        let terminal = terminal(asked);
        let restored = Terminal::restore(&terminal.snapshot().unwrap(), 100).unwrap();
        for terminal in [terminal, restored] {
            assert_eq!(terminal.wheel(NONE), wanted, "{asked:?}");
            assert_eq!(terminal.wheel(SHIFT), Wheel::History, "{asked:?}");
        }
    }
}
