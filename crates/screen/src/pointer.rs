// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which of what the mouse and the wheel do in a view is for the program. It hears of the end of
//! what it heard the beginning of, and of nothing else.

use redshift_protocol::message::Input;
use redshift_vt::{
    Key, KeyAction, KeyEvent, Modifiers, MouseAction, MouseButton, MouseEvent, OptionKey, Terminal,
    Wheel,
};

/// More at once is of no use to anyone.
const MOST_LINES: f32 = 100.0;

#[derive(Default)]
pub struct Pointer {
    /// Buttons that the program knows are held.
    held: Vec<MouseButton>,
    /// Who the wheel is for until the fingers are lifted and it has come to rest.
    wheel: Option<Wheel>,
    /// The part of a line that it was turned beyond the last.
    rest: f32,
}

/// How the wheel was turned.
#[derive(Debug, Clone, Copy)]
pub struct Turn {
    /// It is not the same movement as before.
    pub is_new: bool,
    /// Up, if it is above 0.
    pub lines: f32,
    pub modifiers: Modifiers,
    pub at: (f32, f32),
}

impl Pointer {
    /// What the program is to be told, if it is for it.
    pub fn go(&mut self, terminal: &Terminal, event: MouseEvent) -> Option<Input> {
        let gives = || terminal.gives_mouse(event.modifiers);
        let is_told = match (event.action, event.button) {
            (MouseAction::Press, Some(button)) => {
                let gives = gives();
                self.held.retain(|other| *other != button);
                self.held.extend(gives.then_some(button));
                gives
            }
            (MouseAction::Release, Some(button)) => {
                let was_told = self.held.contains(&button);
                self.held.retain(|other| *other != button);
                was_told
            }
            (MouseAction::Move, Some(button)) => {
                self.held.contains(&button) && terminal.is_at_end()
            }
            (MouseAction::Move, None) => gives() && terminal.gives_all_moves(),
            (MouseAction::Press | MouseAction::Release, None) => false,
        };
        is_told.then(|| Input::Mouse {
            event: within(terminal, event),
        })
    }

    /// What the program is to be told. `None` if the view is to scroll.
    pub fn turn(&mut self, terminal: &Terminal, turn: Turn) -> Option<Vec<Input>> {
        let now = terminal.wheel(turn.modifiers);
        if turn.is_new || self.wheel.is_none() {
            self.wheel = Some(now);
            self.rest = 0.0;
        }
        if self.wheel == Some(Wheel::History) {
            return None;
        }
        // Another program does not get what is left of the movement.
        if self.wheel != Some(now) {
            return Some(Vec::new());
        }
        let turned = self.rest + turn.lines.clamp(-MOST_LINES, MOST_LINES);
        let lines = turned.trunc();
        self.rest = turned - lines;
        let is_up = lines > 0.0;
        let input = if now == Wheel::Arrows {
            arrow(is_up)
        } else {
            let button = if is_up {
                MouseButton::WheelUp
            } else {
                MouseButton::WheelDown
            };
            Input::Mouse {
                event: within(
                    terminal,
                    MouseEvent {
                        action: MouseAction::Press,
                        button: Some(button),
                        modifiers: turn.modifiers,
                        at: turn.at,
                    },
                ),
            }
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "it is within the most"
        )]
        let count = lines.abs() as usize;
        Some(vec![input; count])
    }

    /// The program does not hear of the end of anything.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

/// A button that is held can be moved out of the view.
fn within(terminal: &Terminal, event: MouseEvent) -> MouseEvent {
    let size = terminal.size();
    let clamp = |at: f32, cells: u16| at.clamp(0.0, (f32::from(cells) - 0.01).max(0.0));
    MouseEvent {
        at: (
            clamp(event.at.0, size.columns),
            clamp(event.at.1, size.rows),
        ),
        ..event
    }
}

fn arrow(is_up: bool) -> Input {
    Input::Key {
        event: KeyEvent {
            key: if is_up { Key::ArrowUp } else { Key::ArrowDown },
            action: KeyAction::Press,
            modifiers: Modifiers::default(),
            text: String::new(),
            alone: None,
            option: OptionKey::Types,
        },
    }
}

#[cfg(test)]
mod tests {
    use redshift_vt::Size;

    use super::*;

    const LEFT: Option<MouseButton> = Some(MouseButton::Left);
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        control: false,
        option: false,
        command: false,
        caps_lock: false,
    };

    fn terminal(asked: &str) -> Terminal {
        let size = Size {
            columns: 40,
            rows: 6,
        };
        let mut terminal = Terminal::new(size, 100).unwrap();
        terminal.write("\r\n".repeat(50).as_bytes());
        terminal.write(asked.as_bytes());
        terminal
    }

    fn mouse(action: MouseAction, button: Option<MouseButton>) -> MouseEvent {
        MouseEvent {
            action,
            button,
            modifiers: Modifiers::default(),
            at: (1.5, 2.5),
        }
    }

    fn turn(is_new: bool, lines: f32) -> Turn {
        Turn {
            is_new,
            lines,
            modifiers: Modifiers::default(),
            at: (1.5, 2.5),
        }
    }

    #[test]
    fn who_hears_of_a_press_hears_of_its_end() {
        let mut pointer = Pointer::default();
        let mut terminal = terminal("\x1b[?1002h");
        let held = |event| MouseEvent {
            modifiers: SHIFT,
            ..event
        };
        let (press, drag, release) = (
            mouse(MouseAction::Press, LEFT),
            mouse(MouseAction::Move, LEFT),
            mouse(MouseAction::Release, LEFT),
        );
        // Shift that is pressed later makes no difference.
        for event in [press, held(drag), held(release)] {
            assert_eq!(pointer.go(&terminal, event), Some(Input::Mouse { event }));
        }
        for event in [release, drag, held(press), drag, release] {
            assert_eq!(pointer.go(&terminal, event), None);
        }
        // The lines that are seen are others now, but the button is not to stay held.
        assert!(pointer.go(&terminal, press).is_some());
        terminal.scroll_to(0);
        assert_eq!(pointer.go(&terminal, drag), None);
        assert!(pointer.go(&terminal, release).is_some());
        assert_eq!(pointer.go(&terminal, press), None);
    }

    #[test]
    fn moves_without_a_button_are_only_for_who_wants_them() {
        let mut pointer = Pointer::default();
        let hover = mouse(MouseAction::Move, None);
        assert_eq!(pointer.go(&terminal("\x1b[?1002h"), hover), None);
        assert!(pointer.go(&terminal("\x1b[?1003h"), hover).is_some());
    }

    #[test]
    fn a_place_out_of_the_view_is_the_nearest_in_it() {
        let mut pointer = Pointer::default();
        let terminal = terminal("\x1b[?1000h");
        for (at, wanted) in [
            ((-3.0, 2.5), (0, 2)),
            ((50.0, 90.0), (39, 5)),
            ((39.9, 0.0), (39, 0)),
        ] {
            let press = MouseEvent {
                at,
                ..mouse(MouseAction::Press, LEFT)
            };
            let Some(Input::Mouse { event }) = pointer.go(&terminal, press) else {
                panic!("{at:?}");
            };
            #[expect(clippy::cast_possible_truncation, reason = "a cell")]
            let cell = (event.at.0 as i32, event.at.1 as i32);
            assert_eq!(cell, wanted);
        }
    }

    #[test]
    fn the_wheel_is_told_in_whole_lines() {
        let mut pointer = Pointer::default();
        let terminal = terminal("\x1b[?1000h");
        let mut count = |is_new, lines| {
            let told = pointer.turn(&terminal, turn(is_new, lines)).unwrap();
            told.len()
        };
        assert_eq!([count(true, 0.6), count(false, 0.6)], [0, 1]);
        assert_eq!(count(false, 2.9), 3);
        assert_eq!(count(true, 0.9), 0, "nothing is left of the last");
        assert_eq!(count(true, -2.0), 2);
        assert_eq!(count(true, f32::MAX), 100);
    }

    #[test]
    fn a_movement_stays_with_whom_it_began() {
        let mut pointer = Pointer::default();
        let mut terminal = terminal("\x1b[?1000h");
        terminal.scroll_to(0);
        assert_eq!(pointer.turn(&terminal, turn(true, -9.0)), None);
        terminal.scroll_to_end();
        assert_eq!(pointer.turn(&terminal, turn(false, -9.0)), None);
        let up = pointer.turn(&terminal, turn(true, 1.0)).unwrap();
        assert!(matches!(
            up[..],
            [Input::Mouse {
                event: MouseEvent {
                    button: Some(MouseButton::WheelUp),
                    ..
                }
            }]
        ));
        // It ended, and another began.
        terminal.write(b"\x1b[?1000l\x1b[?1049h");
        assert_eq!(pointer.turn(&terminal, turn(false, 9.0)), Some(Vec::new()));
        let arrows = pointer.turn(&terminal, turn(true, -2.0));
        assert_eq!(arrows, Some(vec![arrow(false); 2]));
        terminal.write(b"\x1b[?1049l");
        assert_eq!(pointer.turn(&terminal, turn(false, 9.0)), Some(Vec::new()));
        assert_eq!(pointer.turn(&terminal, turn(true, 9.0)), None);
    }
}
