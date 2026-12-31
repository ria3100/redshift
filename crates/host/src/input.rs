// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is on its way to the programs of a shell: what users do there, in the bytes that the
//! terminal asks for, and what the terminal answers. Nothing of it is ever logged.

use std::collections::VecDeque;
use std::io::{ErrorKind, Write};
use std::mem;

use redshift_vt::{CellSize, Error, Keyboard, Mouse, Terminal, typed};

use crate::controller::screen::ScreenId;
use crate::message::{Input, Loss, Outcome, Typed};

/// Bytes that wait for a shell that does not read. Keys still find room behind the largest text.
const MOST_WAITING: usize = (16 << 20) + 2 * MOST_SMALL;
/// The same when an answer to a program, or a move of the mouse, is to be added. Neither can take the
/// room of what the user types.
const MOST_SMALL: usize = 64 * 1024;
/// Bytes of what a screen has for the shell while its user is asked.
const MOST_HELD: usize = 64 * 1024;
/// What one that is held costs besides its text.
const HELD_COST: usize = 32;
const LINE_ENDS: [char; 2] = ['\n', '\r'];
const INTERRUPT: &[u8] = b"\x03";
const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// To a program that asked, or of the mouse or the focus.
    Report,
    Key,
    /// The program may be told where it begins and ends.
    Text {
        is_bracketed: bool,
    },
}

struct Piece {
    bytes: Vec<u8>,
    /// So many have left.
    sent: usize,
    kind: Kind,
}

impl Piece {
    /// Leaves out what can be left out without another meaning for the rest. Returns whether anything
    /// stays.
    fn cut(&mut self) -> bool {
        match self.kind {
            Kind::Report => true,
            _ if self.sent == 0 => false,
            Kind::Key => true,
            Kind::Text { is_bracketed } => {
                let (start, end) = if is_bracketed {
                    (PASTE_START.len(), self.bytes.len() - PASTE_END.len())
                } else {
                    (0, self.bytes.len())
                };
                let is_inside = |byte: &u8| byte & 0xc0 == 0x80;
                let mut at = self.sent.max(start);
                while at < end && is_inside(&self.bytes[at]) {
                    at += 1;
                }
                if at < end {
                    self.bytes.drain(at..end);
                }
                self.sent < self.bytes.len()
            }
        }
    }
}

impl Loss {
    /// What the user is told.
    #[must_use]
    pub fn text(self) -> String {
        match self {
            Self::NotRead => tr!("terminal-lost-not-read"),
            Self::TooLong => tr!("terminal-lost-too-long"),
            Self::Asking => tr!("terminal-lost-asking"),
            Self::Changed => tr!("terminal-lost-changed"),
        }
    }
}

/// A text that the user is asked about.
struct Asked {
    screen: ScreenId,
    number: u64,
    text: Typed,
    was_full_screen: bool,
    /// What the screen had for the shell after it, in order.
    held: Vec<Input>,
    held_bytes: usize,
}

/// To a screen, about what it had for the shell.
pub(crate) type Outcomes = Vec<(ScreenId, Outcome)>;

pub(crate) struct Entry {
    waiting: VecDeque<Piece>,
    /// Bytes in `waiting` that have not left.
    length: usize,
    /// The other side still reads.
    is_open: bool,
    /// One of a screen at most.
    asked: Vec<Asked>,
    /// Screens that know that something was dropped.
    dropped: Vec<ScreenId>,
    /// Screens whose users can type in the shell now.
    focused: Vec<ScreenId>,
    keyboard: Keyboard,
    mouse: Mouse,
}

impl Entry {
    pub(crate) fn new() -> Result<Self, Error> {
        Ok(Self {
            waiting: VecDeque::new(),
            length: 0,
            is_open: true,
            asked: Vec::new(),
            dropped: Vec::new(),
            focused: Vec::new(),
            keyboard: Keyboard::new()?,
            mouse: Mouse::new()?,
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub(crate) fn take(
        &mut self,
        from: ScreenId,
        input: Input,
        terminal: &Terminal,
        cell: CellSize,
        outcomes: &mut Outcomes,
    ) {
        if !self.is_open {
            settle(from, &input, outcomes);
            return;
        }
        match input {
            Input::Answer { number, goes } => {
                self.answered(from, (number, goes), terminal, cell, outcomes);
            }
            Input::Focus(has_focus) => self.focus(from, has_focus, terminal),
            input if self.is_asked(from) => self.hold(from, input, outcomes),
            Input::Key(event) => {
                let bytes = self.keyboard.encode(terminal, &event);
                self.type_key(from, bytes, outcomes);
            }
            Input::Edit(edit) => {
                let bytes = self.keyboard.edit(terminal, edit);
                self.type_key(from, bytes, outcomes);
            }
            Input::Text {
                number,
                text,
                is_pasted,
            } => {
                let has_line_end = text.0.contains(LINE_ENDS);
                // An input method can type lines too, which are no other than pasted ones.
                let is_plain = !is_pasted && !has_line_end;
                if !text.fits() {
                    self.drop_input(from, Loss::TooLong, outcomes);
                } else if has_line_end && !terminal.is_bracketing() {
                    let lines = lines(&text.0);
                    outcomes.push((from, Outcome::Asks { number, lines }));
                    self.asked.push(Asked {
                        screen: from,
                        number,
                        text,
                        was_full_screen: terminal.is_full_screen(),
                        held: Vec::new(),
                        held_bytes: 0,
                    });
                    return;
                } else if is_plain {
                    let kind = Kind::Text {
                        is_bracketed: false,
                    };
                    self.type_bytes(from, typed(&text.0), kind, outcomes);
                } else {
                    self.paste(from, &text, terminal, outcomes);
                }
                outcomes.push((from, Outcome::Settled(number)));
            }
            Input::Mouse(event) => {
                let bytes = self.mouse.encode(terminal, cell, event);
                self.report(bytes);
            }
        }
    }

    /// What a terminal has for the program that asked it.
    pub(crate) fn report(&mut self, bytes: Vec<u8>) {
        if self.is_open && self.length + bytes.len() <= MOST_SMALL {
            self.add(self.waiting.len(), bytes, Kind::Report);
        }
    }

    /// The screen is gone, or shows the shell no more. What it asked is not to be answered.
    pub(crate) fn leave(&mut self, screen: ScreenId, terminal: &Terminal) {
        self.asked.retain(|asked| asked.screen != screen);
        self.dropped.retain(|other| *other != screen);
        self.focus(screen, false, terminal);
    }

    /// Writes as much as `side` takes without waiting.
    pub(crate) fn give(&mut self, side: &mut impl Write, outcomes: &mut Outcomes) {
        while let Some(piece) = self.waiting.front_mut() {
            match side.write(&piece.bytes[piece.sent..]) {
                Ok(length) if length > 0 => {
                    self.length -= length;
                    piece.sent += length;
                    if piece.sent == piece.bytes.len() {
                        self.waiting.pop_front();
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => return,
                _ => self.close(outcomes),
            }
        }
    }

    /// Nobody reads any more. There can still be something that was written.
    pub(crate) fn close(&mut self, outcomes: &mut Outcomes) {
        self.is_open = false;
        self.waiting = VecDeque::new();
        self.length = 0;
        self.focused.clear();
        for asked in mem::take(&mut self.asked) {
            asked.settle(outcomes);
        }
    }

    fn is_asked(&self, screen: ScreenId) -> bool {
        self.asked.iter().any(|asked| asked.screen == screen)
    }

    fn hold(&mut self, from: ScreenId, input: Input, outcomes: &mut Outcomes) {
        // Where the mouse was means nothing later.
        if matches!(input, Input::Mouse(_)) {
            return;
        }
        let Some(asked) = self.asked.iter_mut().find(|asked| asked.screen == from) else {
            return;
        };
        let cost = HELD_COST
            + match &input {
                Input::Key(event) => event.text.len(),
                Input::Text { text, .. } => text.0.len(),
                _ => 0,
            };
        if asked.held_bytes + cost <= MOST_HELD {
            asked.held_bytes += cost;
            asked.held.push(input);
        } else {
            self.drop_input(from, Loss::Asking, outcomes);
            settle(from, &input, outcomes);
        }
    }

    fn answered(
        &mut self,
        from: ScreenId,
        (number, goes): (u64, bool),
        terminal: &Terminal,
        cell: CellSize,
        outcomes: &mut Outcomes,
    ) {
        let is_it = |asked: &Asked| (asked.screen, asked.number) == (from, number);
        let Some(at) = self.asked.iter().position(is_it) else {
            return;
        };
        let asked = self.asked.swap_remove(at);
        let has_changed = asked.was_full_screen != terminal.is_full_screen();
        if goes && has_changed {
            self.drop_input(from, Loss::Changed, outcomes);
        }
        if !goes || has_changed {
            asked.settle(outcomes);
            return;
        }
        self.paste(from, &asked.text, terminal, outcomes);
        outcomes.push((from, Outcome::Settled(number)));
        for input in asked.held {
            self.take(from, input, terminal, cell, outcomes);
        }
    }

    fn paste(
        &mut self,
        from: ScreenId,
        text: &Typed,
        terminal: &Terminal,
        outcomes: &mut Outcomes,
    ) {
        let kind = Kind::Text {
            is_bracketed: terminal.is_bracketing(),
        };
        self.type_bytes(from, terminal.paste(&text.0), kind, outcomes);
    }

    fn type_key(&mut self, from: ScreenId, bytes: Vec<u8>, outcomes: &mut Outcomes) {
        // It is to reach a program that does not read, and what was typed before is not wanted then.
        // Written in another way, it is a key as others are for the program.
        if bytes == INTERRUPT {
            self.waiting.retain_mut(Piece::cut);
            self.length = self.waiting.iter().map(|it| it.bytes.len() - it.sent).sum();
            let is_begun = self.waiting.front().is_some_and(|piece| piece.sent > 0);
            self.add(usize::from(is_begun), bytes, Kind::Key);
            self.taken(from, outcomes);
        } else {
            self.type_bytes(from, bytes, Kind::Key, outcomes);
        }
    }

    /// All of it or nothing: half a command can do something else.
    fn type_bytes(&mut self, from: ScreenId, bytes: Vec<u8>, kind: Kind, outcomes: &mut Outcomes) {
        if bytes.is_empty() {
            return;
        }
        if self.length + bytes.len() > MOST_WAITING {
            self.drop_input(from, Loss::NotRead, outcomes);
        } else {
            self.add(self.waiting.len(), bytes, kind);
            self.taken(from, outcomes);
        }
    }

    fn add(&mut self, at: usize, bytes: Vec<u8>, kind: Kind) {
        if !bytes.is_empty() {
            self.length += bytes.len();
            let piece = Piece {
                bytes,
                sent: 0,
                kind,
            };
            self.waiting.insert(at, piece);
        }
    }

    fn taken(&mut self, screen: ScreenId, outcomes: &mut Outcomes) {
        if let Some(at) = self.dropped.iter().position(|other| *other == screen) {
            self.dropped.swap_remove(at);
            outcomes.push((screen, Outcome::Taken));
        }
    }

    fn drop_input(&mut self, from: ScreenId, loss: Loss, outcomes: &mut Outcomes) {
        if !self.dropped.contains(&from) {
            self.dropped.push(from);
        }
        outcomes.push((from, Outcome::Dropped(loss)));
    }

    /// The program hears of the first screen that gets the focus and the last that loses it.
    fn focus(&mut self, screen: ScreenId, has_focus: bool, terminal: &Terminal) {
        let was_seen = !self.focused.is_empty();
        self.focused.retain(|other| *other != screen);
        if has_focus {
            self.focused.push(screen);
        }
        if was_seen == self.focused.is_empty() {
            self.report(terminal.report_focus(!was_seen));
        }
    }
}

impl Asked {
    fn settle(self, outcomes: &mut Outcomes) {
        outcomes.push((self.screen, Outcome::Settled(self.number)));
        for input in &self.held {
            settle(self.screen, input, outcomes);
        }
    }
}

/// `input` is never going to be read.
fn settle(from: ScreenId, input: &Input, outcomes: &mut Outcomes) {
    if let Input::Text { number, .. } = input {
        outcomes.push((from, Outcome::Settled(*number)));
    }
}

fn lines(text: &str) -> usize {
    text.replace("\r\n", "\n")
        .split_terminator(LINE_ENDS)
        .count()
}

#[cfg(test)]
mod tests;
