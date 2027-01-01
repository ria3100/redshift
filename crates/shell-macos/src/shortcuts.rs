// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which keys do what on a Mac. The menu bar, what the screens say about keys, and what they do about
//! those that are in no menu all come from here.

use std::ffi::{CString, c_char, c_void};

use objc2::runtime::Sel;
use objc2::sel;
use objc2_app_kit::{NSEvent, NSEventModifierFlags};
use redshift_screen::menus::Command;
use redshift_vt::Key;

use crate::keys::named;
use crate::swift_ui::guarded;

const COMMAND: NSEventModifierFlags = NSEventModifierFlags::Command;
const CONTROL: NSEventModifierFlags = NSEventModifierFlags::Control;
const COMMAND_SHIFT: NSEventModifierFlags =
    NSEventModifierFlags(COMMAND.0 | NSEventModifierFlags::Shift.0);
const COMMAND_OPTION: NSEventModifierFlags =
    NSEventModifierFlags(COMMAND.0 | NSEventModifierFlags::Option.0);
const COMMAND_CONTROL: NSEventModifierFlags = NSEventModifierFlags(COMMAND.0 | CONTROL.0);

/// In the order in which macOS writes them.
const SYMBOLS: [(NSEventModifierFlags, char); 4] = [
    (NSEventModifierFlags::Control, '⌃'),
    (NSEventModifierFlags::Option, '⌥'),
    (NSEventModifierFlags::Shift, '⇧'),
    (NSEventModifierFlags::Command, '⌘'),
];

const RETURN: &str = "\r";
/// What AppKit has for ↑.
const UP: &str = "\u{f700}";
const DOWN: &str = "\u{f701}";
const ESCAPE: &str = "\u{1b}";
/// What Enter on the number pad types.
const ENTER: &str = "\u{3}";

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Does {
    Command(Command),
    Standard(Standard),
    /// In the message field, as the next two. None is in a menu.
    Send,
    SendLater,
    /// Where the insertion point is before all of the text.
    EditLastQueued,
    /// In the chat, for a question: the first for its first choice, and so on. In no menu either, as a
    /// shell needs them.
    PickChoice,
}

/// What macOS answers itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Standard {
    Hide,
    HideOthers,
    Quit,
    Close,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Minimize,
    FullScreen,
}

impl Standard {
    const ALL: [Self; 12] = [
        Self::Hide,
        Self::HideOthers,
        Self::Quit,
        Self::Close,
        Self::Undo,
        Self::Redo,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::SelectAll,
        Self::Minimize,
        Self::FullScreen,
    ];

    fn action(self) -> Sel {
        match self {
            Self::Hide => sel!(hide:),
            Self::HideOthers => sel!(hideOtherApplications:),
            Self::Quit => sel!(terminate:),
            Self::Close => sel!(performClose:),
            Self::Undo => sel!(undo:),
            Self::Redo => sel!(redo:),
            Self::Cut => sel!(cut:),
            Self::Copy => sel!(copy:),
            Self::Paste => sel!(pasteAsPlainText:),
            Self::SelectAll => sel!(selectAll:),
            Self::Minimize => sel!(performMiniaturize:),
            Self::FullScreen => sel!(toggleFullScreen:),
        }
    }

    pub(crate) fn of(action: Sel) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.action() == action)
    }
}

/// `key` is what the key types with the modifiers but Command, in lower case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stroke {
    pub(crate) key: &'static str,
    pub(crate) held: NSEventModifierFlags,
}

struct Shortcut {
    does: Does,
    /// The first is the one that is shown.
    strokes: &'static [Stroke],
}

const fn on(key: &'static str, held: NSEventModifierFlags) -> Stroke {
    Stroke { key, held }
}

const fn command(command: Command, strokes: &'static [Stroke]) -> Shortcut {
    Shortcut {
        does: Does::Command(command),
        strokes,
    }
}

const fn standard(standard: Standard, strokes: &'static [Stroke]) -> Shortcut {
    Shortcut {
        does: Does::Standard(standard),
        strokes,
    }
}

/// Not here on purpose: allowing and denying, as what is asked is to be read before, and the steps
/// that make work public.
static TABLE: [Shortcut; 48] = [
    command(Command::OpenSettings, &[on(",", COMMAND)]),
    command(Command::QuitAndStop, &[on("q", COMMAND_OPTION)]),
    command(Command::NewSession, &[on("n", COMMAND)]),
    command(Command::NewSessionInFolder, &[on("n", COMMAND_SHIFT)]),
    command(Command::AddProject, &[on("o", COMMAND)]),
    command(Command::FindInChat, &[on("f", COMMAND)]),
    command(Command::FindNext, &[on("g", COMMAND)]),
    command(Command::FindPrevious, &[on("g", COMMAND_SHIFT)]),
    command(Command::ToggleSidebar, &[on("s", COMMAND_CONTROL)]),
    command(Command::ToggleChanges, &[on("d", COMMAND)]),
    command(
        Command::ToggleTerminal,
        // The second by its character: where it is differs between keyboards.
        &[on("d", COMMAND_SHIFT), on("`", CONTROL)],
    ),
    command(Command::GoToMessage, &[on("l", COMMAND)]),
    command(Command::NextWaiting, &[on("j", COMMAND)]),
    // What ⇧[ and ⇧] type: AppKit finds no item by the bracket and Shift.
    command(Command::PreviousSession, &[on("{", COMMAND)]),
    command(Command::NextSession, &[on("}", COMMAND)]),
    command(Command::PickAbove, &[on(UP, COMMAND_OPTION)]),
    command(Command::PickBelow, &[on(DOWN, COMMAND_OPTION)]),
    command(Command::SessionAt(1), &[on("1", COMMAND)]),
    command(Command::SessionAt(2), &[on("2", COMMAND)]),
    command(Command::SessionAt(3), &[on("3", COMMAND)]),
    command(Command::SessionAt(4), &[on("4", COMMAND)]),
    command(Command::SessionAt(5), &[on("5", COMMAND)]),
    command(Command::SessionAt(6), &[on("6", COMMAND)]),
    command(Command::SessionAt(7), &[on("7", COMMAND)]),
    command(Command::SessionAt(8), &[on("8", COMMAND)]),
    command(Command::SessionAt(9), &[on("9", COMMAND)]),
    command(Command::Stop, &[on(".", COMMAND)]),
    command(Command::SendNextQueued, &[on(RETURN, COMMAND_SHIFT)]),
    command(Command::ChooseEffort, &[on("e", COMMAND_SHIFT)]),
    command(Command::Archive, &[on("s", COMMAND_SHIFT)]),
    command(Command::RunFirstOperation, &[on("r", COMMAND)]),
    command(Command::StopOperations, &[on("r", COMMAND_OPTION)]),
    standard(Standard::Hide, &[on("h", COMMAND)]),
    standard(Standard::HideOthers, &[on("h", COMMAND_OPTION)]),
    standard(Standard::Quit, &[on("q", COMMAND)]),
    standard(Standard::Close, &[on("w", COMMAND)]),
    standard(Standard::Undo, &[on("z", COMMAND)]),
    standard(Standard::Redo, &[on("z", COMMAND_SHIFT)]),
    standard(Standard::Cut, &[on("x", COMMAND)]),
    standard(Standard::Copy, &[on("c", COMMAND)]),
    standard(Standard::Paste, &[on("v", COMMAND)]),
    standard(Standard::SelectAll, &[on("a", COMMAND)]),
    standard(Standard::Minimize, &[on("m", COMMAND)]),
    standard(Standard::FullScreen, &[on("f", COMMAND_CONTROL)]),
    Shortcut {
        does: Does::Send,
        strokes: &[on(RETURN, NSEventModifierFlags::empty())],
    },
    Shortcut {
        does: Does::SendLater,
        strokes: &[on(RETURN, COMMAND)],
    },
    Shortcut {
        does: Does::EditLastQueued,
        strokes: &[on(UP, NSEventModifierFlags::Option)],
    },
    Shortcut {
        does: Does::PickChoice,
        strokes: &[
            on("1", CONTROL),
            on("2", CONTROL),
            on("3", CONTROL),
            on("4", CONTROL),
            on("5", CONTROL),
            on("6", CONTROL),
            on("7", CONTROL),
            on("8", CONTROL),
            on("9", CONTROL),
        ],
    },
];

/// Empty for what has no keys.
pub(crate) fn strokes(does: &Does) -> &'static [Stroke] {
    let found = TABLE.iter().find(|shortcut| shortcut.does == *does);
    found.map_or(&[], |shortcut| shortcut.strokes)
}

#[cfg(test)]
pub(crate) fn of_menus() -> impl Iterator<Item = &'static Does> {
    let all = TABLE.iter().map(|shortcut| &shortcut.does);
    all.filter(|does| {
        !matches!(
            does,
            Does::Send | Does::SendLater | Does::EditLastQueued | Does::PickChoice
        )
    })
}

impl Stroke {
    /// As macOS writes it in menus.
    fn text(self) -> String {
        let held = SYMBOLS.iter().filter(|(flag, _)| self.held.contains(*flag));
        let mut text: String = held.map(|(_, symbol)| symbol).collect();
        match self.key {
            RETURN => text.push('↩'),
            UP => text.push('↑'),
            DOWN => text.push('↓'),
            key => text.push_str(&key.to_uppercase()),
        }
        text
    }

    /// `typed` is without what the modifiers make of the key, but for Shift.
    fn is(self, typed: &str, held: NSEventModifierFlags) -> bool {
        (typed == self.key || self.key == RETURN && typed == ENTER)
            && of_shortcuts(held) == self.held
    }
}

/// Those of the modifiers that make a difference to what keys do.
fn of_shortcuts(held: NSEventModifierFlags) -> NSEventModifierFlags {
    let all = SYMBOLS.iter().map(|(flag, _)| *flag);
    held & all.fold(NSEventModifierFlags::empty(), |all, flag| all | flag)
}

/// The number of the choice that a key takes, from 1 on. It goes by the place in the row of digits,
/// where many keyboards type something else.
fn choice(key: Key, held: NSEventModifierFlags) -> Option<u8> {
    let digit = match key {
        Key::Digit1 => 1,
        Key::Digit2 => 2,
        Key::Digit3 => 3,
        Key::Digit4 => 4,
        Key::Digit5 => 5,
        Key::Digit6 => 6,
        Key::Digit7 => 7,
        Key::Digit8 => 8,
        Key::Digit9 => 9,
        _ => return None,
    };
    let stroke = strokes(&Does::PickChoice).get(usize::from(digit) - 1)?;
    (of_shortcuts(held) == stroke.held).then_some(digit)
}

/// `RedshiftShortcut` in `redshift_ui.h`: what the screens name keys for.
#[repr(u8)]
#[derive(Debug, Clone, Copy)]
#[cfg_attr(not(test), expect(dead_code, reason = "Swift makes them"))]
pub enum Named {
    Settings,
    AddProject,
    NewSession,
    Sidebar,
    Changes,
    Terminal,
    FindNext,
    FindPrevious,
    NextWaiting,
    Stop,
    RunFirst,
    Send,
    SendLater,
    EditLastQueued,
    SendNextQueued,
    ChooseEffort,
    Undo,
}

impl Named {
    fn does(self) -> Does {
        Does::Command(match self {
            Self::Settings => Command::OpenSettings,
            Self::AddProject => Command::AddProject,
            Self::NewSession => Command::NewSession,
            Self::Sidebar => Command::ToggleSidebar,
            Self::Changes => Command::ToggleChanges,
            Self::Terminal => Command::ToggleTerminal,
            Self::FindNext => Command::FindNext,
            Self::FindPrevious => Command::FindPrevious,
            Self::NextWaiting => Command::NextWaiting,
            Self::Stop => Command::Stop,
            Self::RunFirst => Command::RunFirstOperation,
            Self::SendNextQueued => Command::SendNextQueued,
            Self::ChooseEffort => Command::ChooseEffort,
            Self::Undo => return Does::Standard(Standard::Undo),
            Self::Send => return Does::Send,
            Self::SendLater => return Does::SendLater,
            Self::EditLastQueued => return Does::EditLastQueued,
        })
    }

    fn text(self) -> String {
        let first = strokes(&self.does()).first();
        first.map_or_else(String::new, |stroke| stroke.text())
    }
}

/// The keys as they are shown, as "⇧⌘D". A pure lookup, so Swift may call it at any time. Free the
/// result with `redshift_ui_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_ui_shortcut(which: Named) -> *mut c_char {
    guarded("redshift_ui_shortcut", std::ptr::null_mut(), || {
        CString::new(which.text()).unwrap_or_default().into_raw()
    })
}

/// Whether the event of a key is of those of Undo, also where the keyboard layout has the letter only
/// with ⌘.
pub(crate) fn is_undo(event: &NSEvent) -> bool {
    let held = event.modifierFlags();
    let typed = [event.charactersIgnoringModifiers(), event.characters()];
    let mut typed = typed.into_iter().flatten();
    let strokes = strokes(&Does::Standard(Standard::Undo));
    typed.any(|typed| strokes.iter().any(|it| it.is(&typed.to_string(), held)))
}

/// Whether the event is of Esc alone.
pub(crate) fn is_escape(event: &NSEvent) -> bool {
    let typed = event.charactersIgnoringModifiers();
    typed.is_some_and(|typed| typed.to_string() == ESCAPE)
        && of_shortcuts(event.modifierFlags()).is_empty()
}

/// Whether the event is of these keys.
///
/// # Safety
///
/// `event` points to an `NSEvent` of a key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_shortcut_matches(which: Named, event: *const c_void) -> bool {
    guarded("redshift_ui_shortcut_matches", false, || {
        // SAFETY: The caller passes one.
        let event = unsafe { &*event.cast::<NSEvent>() };
        let typed = event.charactersIgnoringModifiers();
        let typed = typed.map_or_default(|typed| typed.to_string());
        let mut strokes = strokes(&which.does()).iter();
        strokes.any(|stroke| stroke.is(&typed, event.modifierFlags()))
    })
}

/// The keys for a choice of a question by its `number`, which counts from 1, as [`redshift_ui_shortcut`].
/// Null if it has none.
#[unsafe(no_mangle)]
pub extern "C" fn redshift_ui_choice_shortcut(number: usize) -> *mut c_char {
    guarded("redshift_ui_choice_shortcut", std::ptr::null_mut(), || {
        let index = number.checked_sub(1);
        let stroke = index.and_then(|index| strokes(&Does::PickChoice).get(index));
        stroke.map_or(std::ptr::null_mut(), |stroke| {
            CString::new(stroke.text()).unwrap_or_default().into_raw()
        })
    })
}

/// The number of the choice whose keys the event is of, or 0.
///
/// # Safety
///
/// `event` points to an `NSEvent` of a key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn redshift_ui_choice(event: *const c_void) -> u8 {
    guarded("redshift_ui_choice", 0, || {
        // SAFETY: The caller passes one.
        let event = unsafe { &*event.cast::<NSEvent>() };
        choice(named(event.keyCode()), event.modifierFlags()).unwrap_or(0)
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use objc2_app_kit::NSEventType;
    use objc2_foundation::{NSPoint, NSString};
    use redshift_vt::{KeyAction, KeyEvent, Modifiers, OptionKey};

    use super::*;
    use crate::keys::{Meaning, meaning};

    const NAMED: [(Named, &str); 17] = [
        (Named::Settings, "⌘,"),
        (Named::AddProject, "⌘O"),
        (Named::NewSession, "⌘N"),
        (Named::Sidebar, "⌃⌘S"),
        (Named::Changes, "⌘D"),
        (Named::Terminal, "⇧⌘D"),
        (Named::FindNext, "⌘G"),
        (Named::FindPrevious, "⇧⌘G"),
        (Named::NextWaiting, "⌘J"),
        (Named::Stop, "⌘."),
        (Named::RunFirst, "⌘R"),
        (Named::Send, "↩"),
        (Named::SendLater, "⌘↩"),
        (Named::EditLastQueued, "⌥↑"),
        (Named::SendNextQueued, "⇧⌘↩"),
        (Named::ChooseEffort, "⇧⌘E"),
        (Named::Undo, "⌘Z"),
    ];

    #[test]
    fn no_keys_and_nothing_that_is_done_are_there_twice() {
        let mut taken: Vec<Stroke> = Vec::new();
        for (index, shortcut) in TABLE.iter().enumerate() {
            let does = &shortcut.does;
            assert!(
                !TABLE[..index].iter().any(|it| it.does == *does),
                "{does:?}"
            );
            assert!(!shortcut.strokes.is_empty(), "{does:?}");
            for stroke in shortcut.strokes {
                assert!(!taken.contains(stroke), "{does:?}");
                taken.push(*stroke);
            }
        }
    }

    #[test]
    fn what_macos_does_with_keys_elsewhere_stays() {
        // Its services look for man pages by these.
        for key in ["m", "a"] {
            let stroke = on(key, COMMAND_SHIFT);
            assert!(
                !TABLE.iter().any(|it| it.strokes.contains(&stroke)),
                "{key}"
            );
        }
    }

    /// The menu takes its keys before a shell gets them.
    #[test]
    fn the_menu_takes_nothing_from_a_shell() {
        for stroke in of_menus().flat_map(strokes) {
            let event = KeyEvent {
                key: key(stroke.key),
                action: KeyAction::Press,
                modifiers: Modifiers {
                    shift: stroke.held.contains(NSEventModifierFlags::Shift),
                    control: stroke.held.contains(CONTROL),
                    option: stroke.held.contains(NSEventModifierFlags::Option),
                    command: stroke.held.contains(COMMAND),
                    caps_lock: false,
                },
                text: String::new(),
                alone: stroke.key.chars().next(),
                option: OptionKey::Types,
            };
            // ⌘. is not the menu's there either: the view takes it first.
            let is_known = *stroke == on("`", CONTROL);
            let is_free = meaning(event, false) == Meaning::Other;
            assert_eq!(is_free, !is_known, "{}", stroke.text());
        }
    }

    fn key(typed: &str) -> Key {
        match typed {
            "1" => Key::Digit1,
            "2" => Key::Digit2,
            "3" => Key::Digit3,
            "4" => Key::Digit4,
            "5" => Key::Digit5,
            "6" => Key::Digit6,
            "7" => Key::Digit7,
            "8" => Key::Digit8,
            "9" => Key::Digit9,
            "a" => Key::A,
            "c" => Key::C,
            "d" => Key::D,
            "e" => Key::E,
            "f" => Key::F,
            "g" => Key::G,
            "h" => Key::H,
            "j" => Key::J,
            "l" => Key::L,
            "m" => Key::M,
            "n" => Key::N,
            "o" => Key::O,
            "q" => Key::Q,
            "r" => Key::R,
            "s" => Key::S,
            "v" => Key::V,
            "w" => Key::W,
            "x" => Key::X,
            "z" => Key::Z,
            "{" => Key::BracketLeft,
            "}" => Key::BracketRight,
            "," => Key::Comma,
            "." => Key::Period,
            "`" => Key::Backquote,
            RETURN => Key::Enter,
            UP => Key::ArrowUp,
            DOWN => Key::ArrowDown,
            _ => panic!("which key is {typed}?"),
        }
    }

    #[test]
    fn keys_are_written_as_in_menus() {
        for (named, text) in NAMED {
            assert_eq!(named.text(), text, "{named:?}");
        }
        // The item of macOS that `menu.rs` hides has the same.
        let quit = strokes(&Does::Command(Command::QuitAndStop))[0];
        assert_eq!(quit.text(), "⌥⌘Q");
        let all = SYMBOLS.map(|(flag, _)| flag.0).iter().sum();
        assert_eq!(on("a", NSEventModifierFlags(all)).text(), "⌃⌥⇧⌘A");
    }

    #[test]
    fn the_header_names_them_in_the_same_order() {
        let header = include_str!("../swift/UI/Bridge/redshift_ui.h");
        let read = header.lines().filter_map(|line| {
            let name = line.trim().strip_prefix("RedshiftShortcut")?;
            name.strip_suffix(',')
        });
        let names = NAMED.map(|(named, _)| format!("{named:?}"));
        assert_eq!(read.collect::<Vec<_>>(), names);
        for (place, (named, _)) in NAMED.iter().enumerate() {
            assert_eq!(*named as usize, place);
        }
    }

    #[test]
    fn return_with_command_only_sends_later() {
        let later = strokes(&Does::SendLater)[0];
        let caps_lock = NSEventModifierFlags::CapsLock;
        // As AppKit has it for a key of the number pad.
        let of_pad = NSEventModifierFlags::NumericPad;
        assert!(later.is(RETURN, COMMAND));
        assert!(later.is(RETURN, COMMAND | caps_lock));
        assert!(later.is(ENTER, COMMAND | of_pad));
        assert!(!later.is("j", COMMAND));
        for held in [
            NSEventModifierFlags::empty(),
            COMMAND_SHIFT,
            COMMAND_OPTION,
            COMMAND_CONTROL,
            CONTROL,
        ] {
            assert!(!later.is(RETURN, held), "{held:?}");
        }
    }

    #[test]
    fn an_event_of_a_key_is_read() {
        let event = |typed: &str, held| {
            let typed = NSString::from_str(typed);
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown, NSPoint::ZERO, held, 0.0, 0, None, &typed, &typed, false, 0,
            )
            .unwrap()
        };
        let matches = |named, event: &NSEvent| {
            // SAFETY: It is an event of a key.
            unsafe { redshift_ui_shortcut_matches(named, std::ptr::from_ref(event).cast()) }
        };
        assert!(matches(Named::SendLater, &event(RETURN, COMMAND)));
        assert!(!matches(Named::SendLater, &event(RETURN, COMMAND_SHIFT)));
        assert!(!matches(Named::Send, &event(RETURN, COMMAND)));
        assert!(matches(Named::Terminal, &event("`", CONTROL)));
        // AppKit marks arrows with these two.
        let of_arrows = NSEventModifierFlags::Function | NSEventModifierFlags::NumericPad;
        let option = NSEventModifierFlags::Option;
        assert!(matches(
            Named::EditLastQueued,
            &event(UP, of_arrows | option)
        ));
        assert!(!matches(Named::EditLastQueued, &event(UP, of_arrows)));
    }

    #[test]
    fn a_choice_is_taken_by_the_place_of_its_digit() {
        let caps_lock = NSEventModifierFlags::CapsLock;
        assert_eq!(choice(Key::Digit1, CONTROL), Some(1));
        assert_eq!(choice(Key::Digit9, CONTROL | caps_lock), Some(9));
        assert_eq!(choice(Key::Digit0, CONTROL), None);
        assert_eq!(choice(Key::A, CONTROL), None);
        for held in [NSEventModifierFlags::empty(), COMMAND, COMMAND_CONTROL] {
            assert_eq!(choice(Key::Digit1, held), None, "{held:?}");
        }
        let shown = strokes(&Does::PickChoice).iter().map(|it| it.text());
        let expected = (1..=9).map(|digit| format!("⌃{digit}"));
        assert!(shown.eq(expected));
    }

    /// They would not follow the table.
    #[test]
    fn no_text_names_keys_itself() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut read = 0;
        for (folder, ending, comment) in [
            ("../i18n/locales", "ftl", "#"),
            ("swift/UI/Sources", "swift", "//"),
        ] {
            for file in files(&here.join(folder)) {
                if file.extension().is_none_or(|it| it != ending) {
                    continue;
                }
                read += 1;
                let text = std::fs::read_to_string(&file).unwrap();
                for line in text.lines() {
                    let said = line.split(comment).next().unwrap_or_default();
                    let symbol = said.contains(['⌘', '⌃', '⌥', '⇧', '↩', '⎋', '⌫']);
                    assert!(!symbol, "{}: {line}", file.display());
                }
            }
        }
        assert!(read > 40, "{read}");
    }

    fn files(folder: &Path) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(folder).unwrap();
        let paths = entries.map(|entry| entry.unwrap().path());
        paths
            .flat_map(|path| {
                if path.is_dir() {
                    files(&path)
                } else {
                    vec![path]
                }
            })
            .collect()
    }
}
