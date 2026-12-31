// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use redshift_vt::{
    Edit, Key, KeyAction, KeyEvent, Modifiers, MouseAction, MouseButton, MouseEvent, OptionKey,
    Size,
};

use super::*;

const WINDOW: ScreenId = ScreenId::WINDOW;
const OTHER: ScreenId = ScreenId::OTHER;
const CELL: CellSize = CellSize {
    width: 8,
    height: 16,
};
const BRACKETS: &str = "\x1b[?2004h";
const MOST_TEXT: usize = 16 << 20;

/// A program that reads only when it is told to.
struct Tried {
    entry: Entry,
    terminal: Terminal,
    outcomes: Outcomes,
}

/// Takes only so many bytes.
struct Side(usize, Vec<u8>);

impl Write for Side {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let length = bytes.len().min(self.0);
        if length == 0 {
            return Err(ErrorKind::WouldBlock.into());
        }
        self.0 -= length;
        self.1.extend(&bytes[..length]);
        Ok(length)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Tried {
    fn new(asked: &str) -> Self {
        let size = Size {
            columns: 80,
            rows: 24,
        };
        let mut terminal = Terminal::new(size, 100).unwrap();
        terminal.write(asked.as_bytes());
        Self {
            entry: Entry::new().unwrap(),
            terminal,
            outcomes: Vec::new(),
        }
    }

    fn take(&mut self, from: ScreenId, input: Input) {
        (self.entry).take(from, input, &self.terminal, CELL, &mut self.outcomes);
    }

    fn told(&mut self) -> Outcomes {
        mem::take(&mut self.outcomes)
    }

    fn read_some(&mut self, most: usize) -> Vec<u8> {
        let mut side = Side(most, Vec::new());
        self.entry.give(&mut side, &mut self.outcomes);
        let left = self.entry.waiting.iter();
        let left: usize = left.map(|piece| piece.bytes.len() - piece.sent).sum();
        assert_eq!(self.entry.length, left);
        side.1
    }

    fn read(&mut self) -> String {
        String::from_utf8(self.read_some(usize::MAX)).unwrap()
    }
}

fn key(key: Key, text: &str, modifiers: Modifiers) -> Input {
    Input::Key {
        event: KeyEvent {
            key,
            action: KeyAction::Press,
            modifiers,
            text: text.into(),
            alone: text.chars().next(),
            option: OptionKey::Types,
        },
    }
}

fn a() -> Input {
    key(Key::A, "a", Modifiers::default())
}

fn enter() -> Input {
    key(Key::Enter, "", Modifiers::default())
}

fn interrupt() -> Input {
    let modifiers = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    key(Key::C, "c", modifiers)
}

fn paste(number: u64, text: impl Into<String>) -> Input {
    Input::Text {
        number,
        text: Typed(text.into()),
        is_pasted: true,
    }
}

fn answer(number: u64, goes: bool) -> Input {
    Input::Answer { number, goes }
}

fn asks(number: u64, lines: usize) -> Outcome {
    Outcome::Asks { number, lines }
}

#[test]
fn all_that_is_typed_is_read_in_order_as_the_program_wants_it() {
    let mut tried = Tried::new("\x1b[?1h\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?1004h");
    tried.take(WINDOW, Input::Focus { is_focused: true });
    tried.take(WINDOW, a());
    tried.take(WINDOW, key(Key::ArrowUp, "", Modifiers::default()));
    tried.take(
        WINDOW,
        Input::Edit {
            edit: Edit::DeleteToLineStart,
        },
    );
    let typed = Input::Text {
        number: 1,
        text: Typed("漢字\u{1b}".into()),
        is_pasted: false,
    };
    tried.take(WINDOW, typed);
    tried.take(WINDOW, paste(2, "b\r\nc"));
    let click = MouseEvent {
        action: MouseAction::Press,
        button: Some(MouseButton::Left),
        modifiers: Modifiers::default(),
        at: (2.5, 0.5),
    };
    tried.take(WINDOW, Input::Mouse { event: click });
    let expected = "\x1b[Ia\x1bOA\x15漢字 \x1b[200~b\nc\x1b[201~\x1b[<0;3;1M";
    assert_eq!(tried.read(), expected);
    let settled = [1, 2].map(|number| (WINDOW, Outcome::Settled { number }));
    assert_eq!(tried.told(), settled);
}

#[test]
fn only_lines_that_would_run_are_asked_about() {
    for (asked, text, lines) in [
        ("", "ls", None),
        ("", "ls\n", Some(1)),
        ("", "a\nb\nc", Some(3)),
        ("", "a\r\nb\r\n", Some(2)),
        ("", "a\rb", Some(2)),
        ("", "\n", Some(1)),
        (BRACKETS, "a\nb\rc\n", None),
    ] {
        for is_pasted in [true, false] {
            let mut tried = Tried::new(asked);
            let input = Input::Text {
                number: 5,
                text: Typed(text.into()),
                is_pasted,
            };
            tried.take(WINDOW, input);
            let expected = lines.map_or(Outcome::Settled { number: 5 }, |lines| asks(5, lines));
            assert_eq!(tried.told(), [(WINDOW, expected)], "{text:?}");
            assert_eq!(tried.read().is_empty(), lines.is_some(), "{text:?}");
        }
    }
}

#[test]
fn what_comes_while_the_user_is_asked_follows_the_text() {
    let mut tried = Tried::new("");
    tried.take(WINDOW, paste(1, "one\ntwo"));
    tried.take(WINDOW, enter());
    tried.take(WINDOW, paste(2, "three\nfour"));
    tried.take(WINDOW, a());
    // Another screen, and another number, have no say in it.
    tried.take(OTHER, a());
    tried.take(OTHER, answer(1, true));
    tried.take(WINDOW, answer(2, true));
    assert_eq!(tried.read(), "a");
    assert_eq!(tried.told(), [(WINDOW, asks(1, 2))]);
    tried.take(WINDOW, answer(1, true));
    assert_eq!(tried.read(), "one\rtwo\r");
    let expected = [
        (WINDOW, Outcome::Settled { number: 1 }),
        (WINDOW, asks(2, 2)),
    ];
    assert_eq!(tried.told(), expected);
    tried.take(WINDOW, answer(2, true));
    assert_eq!(tried.read(), "three\rfoura");
    assert_eq!(tried.told(), [(WINDOW, Outcome::Settled { number: 2 })]);
}

#[test]
fn two_screens_are_asked_apart_also_with_the_same_number() {
    let mut tried = Tried::new("");
    tried.take(WINDOW, paste(1, "one\n"));
    tried.take(OTHER, paste(1, "two\n"));
    assert_eq!(tried.told(), [(WINDOW, asks(1, 1)), (OTHER, asks(1, 1))]);
    tried.take(OTHER, answer(1, true));
    tried.take(WINDOW, answer(1, false));
    assert_eq!(tried.read(), "two\r");
    let settled = Outcome::Settled { number: 1 };
    assert_eq!(tried.told(), [(OTHER, settled.clone()), (WINDOW, settled)]);
}

#[test]
fn nothing_goes_if_the_user_does_not_want_it() {
    let mut tried = Tried::new("");
    tried.take(WINDOW, paste(1, "rm x\n"));
    tried.take(WINDOW, enter());
    tried.take(WINDOW, paste(2, "y"));
    tried.take(WINDOW, answer(1, false));
    tried.take(WINDOW, answer(1, true));
    assert_eq!(tried.read(), "");
    let expected = [
        (WINDOW, asks(1, 1)),
        (WINDOW, Outcome::Settled { number: 1 }),
        (WINDOW, Outcome::Settled { number: 2 }),
    ];
    assert_eq!(tried.told(), expected);
    tried.take(WINDOW, a());
    assert_eq!(tried.read(), "a");
}

#[test]
fn the_text_goes_as_the_program_of_that_moment_wants_it() {
    let mut tried = Tried::new("");
    tried.take(WINDOW, paste(1, "a\n\x1b[201~"));
    tried.terminal.write(BRACKETS.as_bytes());
    tried.take(WINDOW, answer(1, true));
    assert_eq!(tried.read(), "\x1b[200~a\n [201~\x1b[201~");
    // The other way round, nobody was asked, and it may have been written for lines that wait.
    tried.terminal.write(b"\x1b[?2004l");
    tried.take(WINDOW, paste(2, "b\n"));
    tried.take(WINDOW, answer(2, true));
    assert_eq!(tried.read(), "b\r");
}

#[test]
fn nothing_goes_to_another_program_than_the_user_was_asked_about() {
    for (before, after) in [("", "\x1b[?1049h"), ("\x1b[?1049h", "\x1b[?1049l")] {
        let mut tried = Tried::new(before);
        tried.take(WINDOW, paste(1, "a\n"));
        tried.take(WINDOW, a());
        tried.terminal.write(after.as_bytes());
        tried.take(WINDOW, answer(1, true));
        assert_eq!(tried.read(), "");
        let expected = [
            (WINDOW, asks(1, 1)),
            (
                WINDOW,
                Outcome::Dropped {
                    loss: Loss::Changed,
                },
            ),
            (WINDOW, Outcome::Settled { number: 1 }),
        ];
        assert_eq!(tried.told(), expected);
        tried.take(WINDOW, a());
        assert_eq!(tried.told(), [(WINDOW, Outcome::Taken)]);
    }
}

#[test]
fn what_waits_for_an_answer_goes_with_the_screen_or_the_shell() {
    let large = || paste(1, "x\n".repeat(MOST_TEXT / 2));
    let mut tried = Tried::new("");
    tried.take(WINDOW, large());
    tried.take(WINDOW, a());
    tried.take(OTHER, paste(7, "y\n"));
    tried.told();
    tried.entry.leave(WINDOW, &tried.terminal);
    assert_eq!(tried.entry.asked.len(), 1);
    tried.take(WINDOW, answer(1, true));
    assert_eq!(tried.read(), "");
    assert_eq!(tried.told(), [], "nobody is there");

    tried.take(WINDOW, large());
    tried.take(WINDOW, paste(2, "z"));
    tried.told();
    tried.entry.close(&mut tried.outcomes);
    assert!(tried.entry.asked.is_empty() && tried.entry.is_empty());
    let settled = |screen, number| (screen, Outcome::Settled { number });
    let expected = [settled(OTHER, 7), settled(WINDOW, 1), settled(WINDOW, 2)];
    assert_eq!(tried.told(), expected);
    // Its tab says that it ended.
    tried.take(WINDOW, a());
    tried.take(WINDOW, paste(3, "a\n"));
    assert!(tried.entry.asked.is_empty() && tried.entry.is_empty());
    assert_eq!(tried.told(), [settled(WINDOW, 3)]);
}

#[test]
fn only_so_much_is_held_while_the_user_is_asked() {
    let mut tried = Tried::new("");
    tried.take(WINDOW, paste(1, "x\n"));
    tried.take(WINDOW, paste(2, "y".repeat(MOST_HELD)));
    let expected = [
        (WINDOW, asks(1, 1)),
        (WINDOW, Outcome::Dropped { loss: Loss::Asking }),
        (WINDOW, Outcome::Settled { number: 2 }),
    ];
    assert_eq!(tried.told(), expected);
    for _ in 0..MOST_HELD {
        tried.take(WINDOW, a());
    }
    assert!(tried.entry.asked[0].held.len() <= MOST_HELD / HELD_COST);
    tried.told();
    tried.take(WINDOW, answer(1, true));
    assert!(tried.read().starts_with("x\raaa"));
}

#[test]
fn the_largest_text_fits_and_leaves_room_for_keys() {
    let mut tried = Tried::new(BRACKETS);
    tried.take(WINDOW, paste(1, "x".repeat(MOST_TEXT)));
    tried.take(WINDOW, a());
    assert_eq!(tried.told(), [(WINDOW, Outcome::Settled { number: 1 })]);
    // Whole or not at all.
    tried.take(WINDOW, paste(2, "y".repeat(MOST_WAITING - MOST_TEXT)));
    tried.take(WINDOW, paste(3, "z".repeat(MOST_TEXT + 1)));
    let dropped = |loss| (WINDOW, Outcome::Dropped { loss });
    let expected = [
        dropped(Loss::NotRead),
        (WINDOW, Outcome::Settled { number: 2 }),
        dropped(Loss::TooLong),
        (WINDOW, Outcome::Settled { number: 3 }),
    ];
    assert_eq!(tried.told(), expected);
    // Another screen does not hear of it.
    tried.take(OTHER, a());
    assert_eq!(tried.told(), []);
    tried.take(WINDOW, a());
    assert_eq!(tried.told(), [(WINDOW, Outcome::Taken)]);
    let read = tried.read();
    assert_eq!(
        read.len(),
        MOST_TEXT + PASTE_START.len() + PASTE_END.len() + 3
    );
    assert!(read.ends_with("x\x1b[201~aaa"));
}

#[test]
fn answers_that_nobody_reads_leave_room_for_the_user() {
    let mut tried = Tried::new("\x1b[?1003h\x1b[?1006h");
    let mut number = 0_u8;
    while tried.entry.length + 7 <= MOST_SMALL {
        tried.entry.report(b"\x1b[1;1R!".to_vec());
        number = number.wrapping_add(1);
    }
    let before = tried.entry.length;
    tried.entry.report(b"\x1b[1;1R!".to_vec());
    let moves = MouseEvent {
        action: MouseAction::Move,
        button: None,
        modifiers: Modifiers::default(),
        at: (50.5, 20.5),
    };
    tried.take(WINDOW, Input::Mouse { event: moves });
    assert_eq!(tried.entry.length, before);
    tried.take(WINDOW, a());
    assert!(tried.read().ends_with("!a"));
    assert_eq!(tried.told(), []);
}

#[test]
fn an_interrupt_goes_before_what_was_not_read() {
    let mut tried = Tried::new("");
    tried.take(WINDOW, paste(1, "typed"));
    tried.entry.report(b"\x1b[1;1R".to_vec());
    tried.take(OTHER, a());
    tried.take(WINDOW, interrupt());
    tried.take(WINDOW, a());
    assert_eq!(tried.read(), "\x03\x1b[1;1Ra");

    // A key or an answer that has begun is read as a whole.
    tried.take(WINDOW, key(Key::Delete, "", Modifiers::default()));
    tried.take(WINDOW, a());
    assert_eq!(tried.read_some(2), b"\x1b[");
    tried.take(WINDOW, interrupt());
    assert_eq!(tried.read(), "3~\x03");
    tried.entry.report(b"\x1b[1;1R".to_vec());
    assert_eq!(tried.read_some(3), b"\x1b[1");
    tried.take(WINDOW, interrupt());
    assert_eq!(tried.read(), ";1R\x03");
}

#[test]
fn an_interrupt_ends_a_text_wherever_it_is() {
    let whole = "\x1b[200~あいう\x1b[201~";
    for at in 1..whole.len() {
        let mut tried = Tried::new(BRACKETS);
        tried.take(WINDOW, paste(1, "あいう"));
        let mut read = tried.read_some(at);
        tried.take(WINDOW, interrupt());
        read.extend(tried.read_some(usize::MAX));
        let read = String::from_utf8(read).unwrap();
        let inside = read.strip_prefix("\x1b[200~").unwrap();
        let inside = inside.strip_suffix("\x1b[201~\x03").unwrap();
        assert!("あいう".starts_with(inside), "{at}: {inside}");
        assert!(inside.len() < at.saturating_sub(6) + 3, "{at}: {inside}");
    }
    let mut tried = Tried::new("");
    tried.take(WINDOW, paste(1, "あい"));
    let mut read = tried.read_some(1);
    tried.take(WINDOW, interrupt());
    read.extend(tried.read_some(usize::MAX));
    assert_eq!(String::from_utf8(read).unwrap(), "あ\x03");
}

#[test]
fn a_program_that_has_a_key_of_its_own_for_it_is_not_interrupted() {
    let mut tried = Tried::new("\x1b[>1u");
    tried.take(WINDOW, a());
    tried.take(WINDOW, interrupt());
    assert_eq!(tried.read(), "a\x1b[99;5u");
}

#[test]
fn the_focus_is_that_of_all_screens() {
    let mut tried = Tried::new("\x1b[?1004h");
    tried.take(WINDOW, Input::Focus { is_focused: true });
    tried.take(OTHER, Input::Focus { is_focused: true });
    tried.take(WINDOW, Input::Focus { is_focused: false });
    tried.take(WINDOW, Input::Focus { is_focused: false });
    assert_eq!(tried.read(), "\x1b[I");
    tried.entry.leave(OTHER, &tried.terminal);
    tried.entry.leave(WINDOW, &tried.terminal);
    assert_eq!(tried.read(), "\x1b[O");
}

#[test]
fn what_the_user_types_is_in_no_log() {
    for input in [
        interrupt(),
        Input::Edit {
            edit: Edit::LineEnd,
        },
        paste(1, "secret"),
    ] {
        let text = format!("{input:?}");
        let tells = ["secret", "\"c\"", "'c'", "C,", "Line"];
        assert!(!tells.iter().any(|part| text.contains(part)), "{text}");
    }
}
