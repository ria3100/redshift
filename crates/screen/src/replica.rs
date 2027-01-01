// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a window has of a shell: a terminal that follows the one of the host, and which size the
//! window asks for. It knows of no view and no connection. What it has to say is in [`Replica::said`].

use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher as _, Hash as _, Hasher as _, RandomState};
use std::time::{Duration, Instant};

use redshift_core::address::{is_page, page_at};
use redshift_core::fold::byte_ranges;
use redshift_core::log;
use redshift_i18n::tr;
use redshift_protocol::message::{
    Bytes, Display, Fit, Found, FromShell, Grid, Input, Loss, Outcome, ToShell, Typed,
};
use redshift_vt::{
    Change, Cursor, Error, Key, KeyAction, KeyEvent, Mark, Modifiers, MouseAction, MouseButton,
    MouseEvent, OptionKey, Place, Rgb, RowId, Span, Style, Terminal, Unit, View,
};

use crate::contrast::{Contrast, is_shape, is_symbol};

/// Lines that left the screen; as many as the host keeps.
const HISTORY: usize = 10_000;
/// How long a program can have the window wait until it finished what it is changing.
const MOST_HELD: Duration = Duration::from_secs(1);
/// Lines that the field for a search covers.
const BAR_ROWS: u64 = 4;
/// Rows of a line that are looked through before and after what is seen.
const MOST_AROUND: u64 = 64;
/// Lines of a selection whose text is watched for changes.
const MOST_WATCHED: u32 = 1000;
/// The bits of a style that draw something without a character: struck through, above, and below.
const LINES: u16 = 0b111_1100_0000;

/// A line on the screen. Its cells are only there if they are not as they were the last time that a
/// line with this ID was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Row {
    pub id: RowId,
    /// 0 is the first that is seen.
    pub y: i32,
    /// Where its cells are among all.
    pub first: u32,
    pub count: u32,
    /// The cells that are selected, from the first to before the end.
    pub selected: [u16; 2],
    pub is_new: bool,
}

/// One that shows something. Colors are alpha, red, green and blue, and 0 if there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Cell {
    /// Where its text is among all, in UTF-8.
    pub text: u32,
    pub length: u32,
    pub foreground: u32,
    pub background: u32,
    /// Of the lines at the text.
    pub underline: u32,
    pub x: u16,
    /// [`Style::bits`].
    pub style: u16,
    pub is_wide: bool,
    /// A symbol that can reach into the next cell, which shows nothing.
    pub has_room: bool,
}

/// A page that something in the terminal leads to.
#[derive(Debug, PartialEq)]
pub struct Page {
    pub address: String,
    pub spans: Vec<Span>,
}

/// One of the places where the text is that the user looks for, as `RedshiftShellMark`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct FoundSpan {
    /// 0 is the first that is seen.
    pub row: i64,
    pub first: u16,
    /// Before this.
    pub end: u16,
    /// The user is at it.
    pub is_current: bool,
}

/// What the user is told of a search.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct News {
    pub text: String,
    pub total: u32,
    /// Counts all from 1; 0 if there is nothing.
    pub number: u32,
    /// The line where the user was taken. `None` if they stay where they are.
    pub line: Option<String>,
}

/// Whether the user is to be taken to what they look for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Going {
    /// They are there, or stay where they are.
    #[default]
    No,
    /// Once the host says where.
    Asked,
    /// Once the history is here.
    Lacks,
}

/// What the user looks for.
#[derive(Debug, Default)]
struct Search {
    /// Empty if they do not.
    text: String,
    /// Where they are in what was found, and whether a program had the whole screen then.
    here: Option<(Mark, bool)>,
    going: Going,
    news: Option<News>,
    /// What was found is another, or the user is elsewhere in it.
    is_new: bool,
}

/// What is to be drawn.
#[derive(Debug, Default)]
pub struct Frame {
    pub rows: Vec<Row>,
    pub cells: Vec<Cell>,
    pub text: String,
    pub found: Vec<FoundSpan>,
    pub cursor: Option<Cursor>,
    /// Of what is under a block cursor.
    pub cursor_text: u32,
    /// If a program chose one.
    pub background: u32,
    /// No line is as one that was there before.
    pub is_all_new: bool,
}

/// What came of [`Replica::go_on`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Nothing changed.
    Same,
    /// [`Replica::frame`] is another.
    Draw,
    /// Look again soon: a program has not finished what it is changing.
    Wait,
}

/// To the last [`ToShell::Watch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// What comes is from before it.
    Awaited,
    /// The first of `coming` is it, and does not wait for the user.
    Here,
    Shown,
}

pub struct Replica {
    terminal: Option<Terminal>,
    view: View,
    /// All there is came with the last [`Display::Whole`].
    has_history: bool,
    /// What the terminal has not taken in. While the user looks at the history, a snapshot waits here
    /// and all after it. The host sends no more than it says until it hears of them.
    coming: VecDeque<(u64, Display)>,
    answer: Answer,
    held_since: Option<Instant>,
    /// The lines of the last frame, each with the hash of its cells.
    known: HashMap<RowId, u64>,
    hasher: RandomState,
    is_all_new: bool,
    contrast: Contrast,
    frame: Frame,
    /// The user holds the mouse after a press that selects.
    selects: bool,
    search: Search,
    asks: Asks,
    entered: Entered,
    said: Vec<ToShell>,
}

/// Why something that the user typed or pasted here did not arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Miss {
    Dropped(Loss),
    NotConnected,
}

impl Miss {
    /// What the user reads of it.
    pub fn words(self) -> String {
        match self {
            Self::Dropped(Loss::NotRead) => tr!("terminal-lost-not-read"),
            Self::Dropped(Loss::TooLong) => tr!("terminal-lost-too-long"),
            Self::Dropped(Loss::Asking) => tr!("terminal-lost-asking"),
            Self::Dropped(Loss::Changed) => tr!("terminal-lost-changed"),
            Self::NotConnected => tr!("terminal-lost-connection"),
        }
    }
}

/// What becomes of what the user has for the program.
#[derive(Default)]
struct Entered {
    last_text: u64,
    /// The numbers of those that the host has not settled.
    texts: Vec<u64>,
    /// The host asks about the text with this number, which has so many lines.
    question: Option<(u64, usize)>,
    miss: Option<Miss>,
    /// The host says when that is over. Else it is with the next that is sent.
    awaits_taken: bool,
}

impl Entered {
    fn hear(&mut self, outcome: &Outcome) {
        match *outcome {
            Outcome::Asks { number, lines } => self.question = Some((number, lines)),
            Outcome::Settled { number } => self.texts.retain(|other| *other != number),
            Outcome::Dropped { loss } => {
                self.miss = Some(Miss::Dropped(loss));
                self.awaits_taken = true;
            }
            Outcome::Taken => self.miss = None,
        }
    }

    fn missed(&mut self, miss: Miss) {
        self.miss = Some(miss);
        self.awaits_taken = false;
    }
}

fn is_typed(input: &Input) -> bool {
    match input {
        Input::Key { event } => event.action != KeyAction::Release,
        Input::Edit { .. } | Input::Text { .. } => true,
        Input::Answer { .. } | Input::Mouse { .. } | Input::Focus { .. } => false,
    }
}

impl Replica {
    /// It watches from the start.
    pub fn new() -> Result<Self, Error> {
        let mut replica = Self {
            terminal: None,
            view: View::new()?,
            has_history: true,
            coming: VecDeque::new(),
            answer: Answer::Awaited,
            held_since: None,
            known: HashMap::new(),
            hasher: RandomState::new(),
            is_all_new: true,
            contrast: Contrast::new(),
            frame: Frame::default(),
            selects: false,
            search: Search::default(),
            asks: Asks::default(),
            entered: Entered::default(),
            said: Vec::new(),
        };
        replica.watch();
        Ok(replica)
    }

    /// What the host is to be told, in this order.
    pub fn said(&mut self) -> Vec<ToShell> {
        std::mem::take(&mut self.said)
    }

    /// Begins anew: something was lost, or the host is another one.
    pub fn watch(&mut self) {
        self.coming.clear();
        self.answer = Answer::Awaited;
        self.said.push(ToShell::Watch);
        self.said.extend(self.asks.begin_anew());
        if !self.search.text.is_empty() {
            self.ask_for(self.search.text.clone());
        }
    }

    /// Nothing changes before [`Self::go_on`].
    pub fn hear(&mut self, what: FromShell) {
        match what {
            FromShell::Fitted { number, is_done } => {
                self.said.extend(self.asks.answered(number, is_done));
            }
            FromShell::Input { outcome } => self.entered.hear(&outcome),
            FromShell::Display { number, what } => {
                if self.answer == Answer::Awaited {
                    if !matches!(what, Display::Whole { .. }) {
                        return;
                    }
                    self.answer = Answer::Here;
                }
                self.coming.push_back((number, what));
            }
        }
    }

    /// How this window would show it.
    pub fn set_fit(&mut self, fit: Fit) {
        if self.asks.wanted.as_ref() == Some(&fit) {
            return;
        }
        let colors = fit.colors();
        let is_recolored = (self.asks.wanted.as_ref()).is_none_or(|old| old.colors() != colors);
        self.asks.wanted = Some(fit);
        self.asks.is_due = true;
        if is_recolored {
            self.recolor();
        }
        self.said.extend(self.asks.next());
    }

    /// Whether the user wants more contrast than usual.
    pub fn set_strong_contrast(&mut self, is_strong: bool) {
        self.is_all_new |= self.contrast.set_strong(is_strong);
    }

    /// The window has nothing of the lines that it drew any more: each comes with its cells again.
    pub fn draw_anew(&mut self) {
        self.is_all_new = true;
    }

    /// The user goes on in this window, which decides from now on.
    pub fn focus(&mut self) {
        self.said.extend(self.asks.take_over());
    }

    /// The user does something for the program in this window.
    pub fn enter(&mut self, input: Input) {
        if is_typed(&input) {
            if !self.entered.awaits_taken {
                self.entered.miss = None;
            }
            if !self.asks.decides {
                self.focus();
            }
            self.scroll_to_end();
        }
        if let Input::Text { number, .. } = &input {
            self.entered.texts.push(*number);
        }
        self.said.push(ToShell::Input { input });
    }

    /// The same without a host that takes it. It is not kept: later it could do something else.
    pub fn miss(&mut self, input: &Input) {
        if is_typed(input) {
            self.entered.missed(Miss::NotConnected);
        }
    }

    /// What it takes to enter `text`, if it is not too much.
    pub fn text(&mut self, text: String, is_pasted: bool) -> Option<Input> {
        let text = Typed(text);
        if !text.fits() {
            self.entered.missed(Miss::Dropped(Loss::TooLong));
            return None;
        }
        self.entered.last_text += 1;
        Some(Input::Text {
            number: self.entered.last_text,
            text,
            is_pasted,
        })
    }

    /// The connection is. Nobody knows whether what the host has not settled arrived.
    pub fn lost(&mut self) {
        self.entered.question = None;
        self.entered.awaits_taken = false;
        if !self.entered.texts.is_empty() {
            self.entered.texts.clear();
            self.entered.missed(Miss::NotConnected);
        }
    }

    /// What the user is to be asked: whether to paste the text with this number, which has so many
    /// lines.
    pub fn question(&mut self) -> Option<(u64, usize)> {
        self.entered.question.take()
    }

    pub fn awaits_answer(&self, number: u64) -> bool {
        self.entered.texts.contains(&number)
    }

    /// Why the last that the user had for the program did not arrive.
    pub fn missed(&self) -> Option<Miss> {
        self.entered.miss
    }

    /// The user has read that.
    pub fn forget_miss(&mut self) {
        self.entered.miss = None;
    }

    pub fn terminal(&self) -> Option<&Terminal> {
        self.terminal.as_ref()
    }

    pub fn is_full_screen(&self) -> bool {
        self.terminal.as_ref().is_some_and(Terminal::is_full_screen)
    }

    pub fn place(&self) -> Place {
        self.terminal.as_ref().map_or(
            Place {
                total: 0,
                first: 0,
                rows: 0,
            },
            Terminal::place,
        )
    }

    pub fn grid(&self) -> (u16, u16) {
        let size = self.terminal.as_ref().map(Terminal::size);
        size.map_or((0, 0), |size| (size.columns, size.rows))
    }

    /// Has the line `first` of all be the first that is seen.
    pub fn scroll_to(&mut self, first: u64) {
        if let Some(terminal) = &mut self.terminal {
            terminal.scroll_to(first);
        }
        self.see_to_history();
    }

    pub fn scroll_to_end(&mut self) {
        if let Some(terminal) = &mut self.terminal {
            terminal.scroll_to_end();
        }
    }

    /// The mouse does what is not for the program. `unit` is that of a press.
    pub fn select(&mut self, event: MouseEvent, unit: Unit) {
        let Some(terminal) = &mut self.terminal else {
            return;
        };
        // That opens the menu.
        if event.action == MouseAction::Press && event.modifiers.control {
            return;
        }
        let done = match (event.action, event.button) {
            (MouseAction::Press, Some(MouseButton::Left)) => {
                self.selects = true;
                terminal.begin_selection(event.at, unit)
            }
            (MouseAction::Move, Some(MouseButton::Left)) if self.selects => {
                terminal.drag_selection(event.at)
            }
            (MouseAction::Release, Some(MouseButton::Left)) => {
                self.selects = false;
                Ok(())
            }
            _ => Ok(()),
        };
        report("select in a terminal", done);
    }

    /// The page that is at a place, where it really leads.
    pub fn page_at(&self, at: (f32, f32)) -> Option<Page> {
        let line = report("read a terminal", self.terminal.as_ref()?.line_at(at)).flatten()?;
        if let Some((address, spans)) = line.link() {
            return is_page(address).then(|| Page {
                address: address.to_owned(),
                spans,
            });
        }
        let text = line.text()?;
        let place = page_at(text, line.at())?;
        Some(Page {
            address: text[place.clone()].to_owned(),
            spans: line.spans(place),
        })
    }

    pub fn select_all(&mut self) {
        if let Some(terminal) = &mut self.terminal {
            report("select in a terminal", terminal.select_all());
        }
    }

    /// The user looks for `text`, or for nothing any more if it is empty.
    pub fn find(&mut self, text: String) {
        if !text.is_empty() {
            self.search.going = Going::Asked;
        } else if self.search.text.is_empty() {
            return;
        } else {
            self.search.going = Going::No;
            self.search.news = None;
            self.forget_here();
        }
        self.search.text.clone_from(&text);
        self.search.is_new = true;
        self.ask_for(text);
    }

    pub fn find_beside(&mut self, forward: bool) {
        if !self.search.text.is_empty() {
            self.search.going = Going::Asked;
            self.said.push(ToShell::FindBeside { forward });
        }
    }

    /// From the last line that is seen on.
    fn ask_for(&mut self, text: String) {
        let place = self.place();
        let below = place.total.saturating_sub(place.first + place.rows);
        self.said.push(ToShell::Find { text, below });
    }

    /// What is new for the user of what they look for.
    pub fn news(&mut self) -> Option<News> {
        self.search.news.take()
    }

    fn forget_here(&mut self) {
        if let (Some((mark, _)), Some(terminal)) = (self.search.here.take(), &mut self.terminal) {
            terminal.unmark(mark);
        }
    }

    /// Takes the user there if they asked for that.
    fn show_found(&mut self, found: Found) {
        if found.text != self.search.text {
            return;
        }
        self.forget_here();
        self.search.is_new = true;
        let goes =
            self.search.going == Going::Lacks || self.search.going == Going::Asked && found.goes;
        let mut line = None;
        if let (Some(at), Some(terminal)) = (&found.at, &mut self.terminal) {
            let place = terminal.place();
            if let Some(row) = place.total.checked_sub(at.below + 1) {
                let is_full_screen = terminal.is_full_screen();
                let mark = report("mark a terminal", terminal.mark(row, at.column));
                self.search.here = mark.map(|mark| (mark, is_full_screen));
                if goes {
                    self.search.going = Going::No;
                    // The first lines can be under the field.
                    let top = place.first + BAR_ROWS.min(place.rows / 2);
                    if !(top..place.first + place.rows).contains(&row) {
                        terminal.scroll_to(row.saturating_sub(place.rows / 2));
                    }
                    line = Some(line_of(terminal, row).unwrap_or_default());
                }
            } else if goes {
                self.search.going = Going::Lacks;
            }
        } else if goes {
            self.search.going = Going::No;
        }
        self.search.news = Some(News {
            text: found.text,
            total: found.total,
            number: found.at.map_or(0, |at| at.number),
            // Nobody has asked yet about the one before.
            line: line.or_else(|| self.search.news.take()?.line),
        });
    }

    /// Where the text is in the lines that are seen.
    fn found_spans(&self) -> Result<Vec<FoundSpan>, Error> {
        let mut spans = Vec::new();
        let Some(terminal) = (self.terminal.as_ref()).filter(|_| !self.search.text.is_empty())
        else {
            return Ok(spans);
        };
        let here = self.search.here.as_ref();
        let here = here.filter(|(_, was_full)| *was_full == terminal.is_full_screen());
        let here = here.and_then(|(mark, _)| terminal.marked(mark));
        let place = terminal.place();
        // A part of the rows beside those can be seen too.
        let end = (place.first + place.rows + 1).min(place.total);
        let mut row = terminal.start_of(place.first.saturating_sub(1), MOST_AROUND)?;
        while row < end {
            let line = terminal.read_line(row, end + MOST_AROUND)?;
            for range in byte_ranges(&self.search.text, line.part()) {
                let is_current = here.is_some() && line.cell(range.start) == here;
                spans.extend(line.spans(range).iter().map(|span| FoundSpan {
                    row: span.row,
                    first: span.first,
                    end: span.end,
                    is_current,
                }));
            }
            row = line.rows().1.max(row) + 1;
        }
        Ok(spans)
    }

    pub fn has_selection(&self) -> bool {
        (self.terminal.as_ref()).is_some_and(|terminal| terminal.selected_lines() > 0)
    }

    pub fn selected_text(&self) -> Option<String> {
        let text = self.terminal.as_ref()?.selected_text();
        report("read a terminal", text).flatten()
    }

    /// The selection, if it is not to stay once a program writes something else there.
    fn watched(&self) -> Option<String> {
        let lines = self.terminal.as_ref()?.selected_lines();
        let is_watched = !self.selects && (1..=MOST_WATCHED).contains(&lines);
        is_watched.then(|| self.selected_text())?
    }

    /// As it was after the last [`Next::Draw`].
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Takes in what came, once the window is to show something new.
    pub fn go_on(&mut self, now: Instant) -> Next {
        self.take_in();
        self.see_to_history();
        let Some(terminal) = &mut self.terminal else {
            return Next::Same;
        };
        if terminal.is_held() {
            let since = *self.held_since.get_or_insert(now);
            if now.saturating_duration_since(since) < MOST_HELD {
                return Next::Wait;
            }
        } else {
            self.held_since = None;
        }
        match self.view.update(terminal) {
            Ok(change) => self.draw(change),
            Err(error) => {
                log::could_not_for("draw a terminal", error);
                Next::Same
            }
        }
    }

    fn is_at_end(&self) -> bool {
        self.terminal.as_ref().is_none_or(Terminal::is_at_end)
    }

    /// The user looks for what was not sent.
    fn see_to_history(&mut self) {
        if !self.has_history && self.answer != Answer::Awaited && !self.is_at_end() {
            self.watch();
        }
    }

    fn take_in(&mut self) {
        if self.coming.is_empty() {
            return;
        }
        let selected = self.watched();
        let mut shown = None;
        let is_going = self.search.going != Going::No;
        while let Some((_, what)) = self.coming.front() {
            if matches!(what, Display::Whole { .. })
                && self.answer != Answer::Here
                && !is_going
                && !self.is_at_end()
            {
                break;
            }
            let Some((number, what)) = self.coming.pop_front() else {
                break;
            };
            shown = Some(number);
            match (what, &mut self.terminal) {
                (
                    Display::Whole {
                        snapshot,
                        has_history,
                    },
                    _,
                ) => self.replace(&snapshot, has_history),
                (
                    Display::Bytes {
                        bytes: Bytes(bytes),
                    },
                    Some(terminal),
                ) => terminal.follow(&bytes),
                (Display::Size { grid }, Some(terminal)) => {
                    let (size, cell) = grid.into();
                    if let Err(error) = terminal.resize(size, cell) {
                        log::could_not_for("resize a terminal", error);
                    }
                    self.see_size();
                }
                (Display::Found { found }, Some(_)) => self.show_found(found),
                (_, None) => {}
            }
        }
        self.said
            .extend(shown.map(|number| ToShell::Ack { number }));
        if self.search.going == Going::Lacks && !self.has_history && self.answer != Answer::Awaited
        {
            self.watch();
        }
        // What is copied is what was chosen.
        if selected.is_some()
            && self.watched() != selected
            && let Some(terminal) = &mut self.terminal
        {
            terminal.clear_selection();
        }
    }

    fn replace(&mut self, Bytes(snapshot): &Bytes, has_history: bool) {
        self.answer = Answer::Shown;
        let place = self.place();
        let below = place.total.saturating_sub(place.first + place.rows);
        match Terminal::restore(snapshot, HISTORY) {
            Ok(mut terminal) => {
                if below > 0 {
                    let place = terminal.place();
                    terminal.scroll_to(place.total.saturating_sub(place.rows + below));
                }
                self.terminal = Some(terminal);
                self.search.here = None;
                self.has_history = has_history;
                self.recolor();
                self.see_size();
            }
            Err(error) => log::could_not_for("take over a terminal", error),
        }
    }

    fn see_size(&mut self) {
        let (columns, rows) = self.grid();
        self.said.extend(self.asks.see(columns, rows));
    }

    fn recolor(&mut self) {
        self.is_all_new = true;
        if let (Some(terminal), Some(fit)) = (&mut self.terminal, &self.asks.wanted)
            && let Err(error) = terminal.set_colors(&fit.colors())
        {
            log::could_not_for("give a terminal its colors", error);
        }
    }

    fn draw(&mut self, change: Change) -> Next {
        let cursor = self.view.cursor();
        let (foreground, background) = (self.view.foreground(), self.view.background());
        let usual = (self.asks.wanted.as_ref()).map(|fit| Rgb(fit.background));
        let own = if usual.is_some_and(|usual| usual != background) {
            argb(background)
        } else {
            0
        };
        // Lines that show the usual colors do not say that these changed.
        self.is_all_new |= own != self.frame.background;
        let is_same = change == Change::Nothing && !self.is_all_new && !self.search.is_new;
        if is_same && cursor == self.frame.cursor {
            return Next::Same;
        }
        self.search.is_new = false;
        self.frame.found =
            report("look through a terminal", self.found_spans()).unwrap_or_default();
        self.contrast.set_background(argb(background), own != 0);
        let under = (cursor.and_then(|cursor| cursor.color))
            .or_else(|| (self.asks.wanted.as_ref()).map(|fit| Rgb(fit.foreground)));
        let cursor_text =
            self.contrast
                .readable(argb(background), argb(under.unwrap_or(foreground)), false);
        let contrast = &mut self.contrast;
        let frame = &mut self.frame;
        frame.cursor_text = cursor_text;
        frame.rows.clear();
        frame.cells.clear();
        frame.text.clear();
        frame.cursor = cursor;
        frame.background = own;
        frame.is_all_new = std::mem::take(&mut self.is_all_new);
        let mut known = HashMap::new();
        let (before, hasher) = (&self.known, &self.hasher);
        let done = self.view.each_row(|row, mut cells| {
            let (first, text) = (frame.cells.len(), frame.text.len());
            let old = before.get(&row.id).copied().filter(|_| !frame.is_all_new);
            let mut hash = old;
            if row.is_changed || old.is_none() {
                let mut before = Before::Other;
                while let Some(cell) = cells.next() {
                    let shown = flat(&cell, (foreground, background), contrast, &mut frame.text);
                    let behind = shown.as_ref().map_or(0, |shown| shown.background);
                    // The second one is a space that programs use for this.
                    let is_blank = shown.as_ref().is_none_or(|shown| shown.length == 0)
                        || cell.text == "\u{2002}";
                    if let Before::Symbol(Some(at)) = before {
                        let symbol = &mut frame.cells[at];
                        symbol.has_room = is_blank && symbol.background == behind;
                    }
                    before = if is_blank || cell.is_wide || !is_symbol(cell.text) {
                        Before::Other
                    } else {
                        // Those next to each other have the same size.
                        let is_first = matches!(before, Before::Other);
                        Before::Symbol(is_first.then_some(frame.cells.len()))
                    };
                    frame.cells.extend(shown);
                }
                hash = Some(hash_of(hasher, &frame.cells[first..], &frame.text[text..]));
                // All are said to have changed when they only moved.
                if hash == old {
                    frame.cells.truncate(first);
                    frame.text.truncate(text);
                }
            }
            known.extend(hash.map(|hash| (row.id, hash)));
            frame.rows.push(Row {
                id: row.id,
                y: row.y,
                first: index(first),
                count: index(frame.cells.len() - first),
                selected: (row.selected).map_or([0; 2], |(first, last)| [first, last + 1]),
                is_new: hash != old,
            });
        });
        self.known = known;
        if let Err(error) = done {
            log::could_not_for("draw a terminal", error);
            self.is_all_new = true;
        }
        Next::Draw
    }
}

/// The line that has the row, as far as it is near.
fn line_of(terminal: &Terminal, row: u64) -> Option<String> {
    let first = report("read a terminal", terminal.start_of(row, MOST_AROUND))?;
    let line = report(
        "read a terminal",
        terminal.read_line(first, row + MOST_AROUND),
    )?;
    Some(line.part().trim_start().to_owned())
}

fn report<T>(what: &'static str, done: Result<T, Error>) -> Option<T> {
    done.inspect_err(|error| log::could_not_for(what, error))
        .ok()
}

/// What is to the left of a cell.
#[derive(Clone, Copy)]
enum Before {
    /// Its place among the cells, if it may get room.
    Symbol(Option<usize>),
    Other,
}

fn hash_of(hasher: &RandomState, cells: &[Cell], text: &str) -> u64 {
    let mut hasher = hasher.build_hasher();
    for cell in cells {
        // Where the text is says nothing about how it looks.
        let place = u64::from(cell.x) << 32
            | u64::from(cell.style) << 8
            | u64::from(cell.has_room) << 1
            | u64::from(cell.is_wide);
        hasher.write_u64(place);
        hasher.write_u64(u64::from(cell.foreground) << 32 | u64::from(cell.background));
        hasher.write_u64(u64::from(cell.underline) << 32 | u64::from(cell.length));
    }
    text.hash(&mut hasher);
    hasher.finish()
}

/// `None` if there is nothing to see.
fn flat(
    cell: &redshift_vt::Cell<'_>,
    (usual, behind): (Rgb, Rgb),
    contrast: &mut Contrast,
    text: &mut String,
) -> Option<Cell> {
    let style = cell.style;
    let is_inverse = style.has(Style::INVERSE);
    let (mut foreground, mut background) = (
        argb(cell.foreground.unwrap_or(usual)),
        cell.background.map_or(0, argb),
    );
    if is_inverse {
        let other = argb(cell.background.unwrap_or(behind));
        background = std::mem::replace(&mut foreground, other);
    }
    let is_hidden = style.has(Style::INVISIBLE);
    let written = if is_hidden || cell.text == " " {
        ""
    } else {
        cell.text
    };
    let shown = if is_hidden { 0 } else { style.bits() };
    let is_blank = written.is_empty() && shown & LINES == 0;
    if !(is_blank || is_shape(written)) {
        foreground = contrast.readable(foreground, background, style.has(Style::FAINT));
    }
    if is_blank && background == 0 {
        return None;
    }
    let at = index(text.len());
    text.push_str(written);
    Some(Cell {
        text: at,
        length: index(written.len()),
        foreground,
        background,
        underline: cell.underline.map_or(foreground, argb),
        x: cell.x,
        style: shown,
        is_wide: cell.is_wide,
        has_room: false,
    })
}

pub fn argb(Rgb([red, green, blue]): Rgb) -> u32 {
    u32::from_be_bytes([0xff, red, green, blue])
}

fn index(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

/// Asks the host for the size and the colors of this window: one at a time, and only if something
/// changed here. What other windows do never has it ask, or two would go on taking turns.
#[derive(Default)]
struct Asks {
    wanted: Option<Fit>,
    /// `wanted` changed, or the window took over, since the last one was asked for.
    is_due: bool,
    /// The size is the one that this window asked for last.
    decides: bool,
    last: Option<Fit>,
    is_refused: bool,
    /// The number of the one that is not answered.
    open: Option<u64>,
    number: u64,
}

impl Asks {
    fn next(&mut self) -> Option<ToShell> {
        if self.open.is_some() || !self.is_due || !self.decides {
            return None;
        }
        self.is_due = false;
        let fit = self.wanted.clone()?;
        if self.is_refused && self.last.as_ref() == Some(&fit) {
            return None;
        }
        self.is_refused = false;
        self.last = Some(fit.clone());
        self.number += 1;
        self.open = Some(self.number);
        let number = self.number;
        Some(ToShell::Fit { number, fit })
    }

    fn take_over(&mut self) -> Option<ToShell> {
        self.decides = true;
        self.is_due = true;
        self.next()
    }

    fn answered(&mut self, number: u64, is_done: bool) -> Option<ToShell> {
        // Another one is from before the shell was watched anew.
        if self.open != Some(number) {
            return None;
        }
        self.open = None;
        self.is_refused = !is_done;
        self.next()
    }

    /// The terminal has this size now, whoever asked for it.
    fn see(&mut self, columns: u16, rows: u16) -> Option<ToShell> {
        let is_own = |Grid {
                          columns: own,
                          rows: high,
                          ..
                      }: Grid| (own, high) == (columns, rows);
        self.decides = (self.last.as_ref()).is_some_and(|last| is_own(last.grid));
        self.next()
    }

    /// The question or its answer may be lost.
    fn begin_anew(&mut self) -> Option<ToShell> {
        self.open.take()?;
        self.take_over()
    }
}

/// Stops a program, as Control-C does.
pub fn interrupt() -> Input {
    Input::Key {
        event: KeyEvent {
            key: Key::C,
            action: KeyAction::Press,
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
            text: "c".into(),
            alone: Some('c'),
            option: OptionKey::Types,
        },
    }
}

#[cfg(test)]
mod tests {
    use redshift_protocol::message::FoundAt;
    use redshift_vt::{CellSize, Size, screen_length};

    use super::*;

    const MOST_AHEAD: usize = 256 * 1024;

    fn fit(columns: u16) -> Fit {
        Fit {
            grid: Grid {
                columns,
                rows: 6,
                cell_width: 8,
                cell_height: 16,
            },
            is_dark: true,
            foreground: [250; 3],
            background: [10; 3],
            named: [[160; 3]; 16],
        }
    }

    /// The host as far as windows see it, with one window that may fall behind.
    struct Host {
        terminal: Terminal,
        number: u64,
        /// Bytes that are not shown, by number.
        on_way: Vec<(u64, usize)>,
        is_behind: bool,
    }

    impl Host {
        fn new() -> Self {
            let terminal = Terminal::new(fit(40).grid.into_size(), HISTORY).unwrap();
            Self {
                terminal,
                number: 0,
                on_way: Vec::new(),
                is_behind: false,
            }
        }

        fn show(&mut self, cost: usize, what: Display) -> FromShell {
            self.number += 1;
            self.on_way.push((self.number, cost));
            let number = self.number;
            FromShell::Display { number, what }
        }

        fn whole(&mut self, has_history: bool) -> FromShell {
            let mut snapshot = self.terminal.snapshot().unwrap();
            if !has_history {
                snapshot.truncate(screen_length(&snapshot).unwrap());
            }
            self.is_behind = false;
            let snapshot = Bytes(snapshot);
            let what = Display::Whole {
                snapshot,
                has_history,
            };
            self.show(0, what)
        }

        fn write(&mut self, bytes: &[u8]) -> Option<FromShell> {
            self.terminal.write(bytes);
            let ahead: usize = self.on_way.iter().map(|(_, cost)| cost).sum();
            self.is_behind |= ahead + bytes.len() > MOST_AHEAD;
            (!self.is_behind).then(|| {
                self.show(
                    bytes.len(),
                    Display::Bytes {
                        bytes: Bytes(bytes.into()),
                    },
                )
            })
        }

        fn take(&mut self, said: ToShell) -> Vec<FromShell> {
            match said {
                ToShell::Watch => {
                    self.on_way.clear();
                    vec![self.whole(true)]
                }
                ToShell::Ack { number } => {
                    self.on_way.retain(|(other, _)| *other > number);
                    let is_due = self.is_behind && self.on_way.is_empty();
                    is_due.then(|| self.whole(false)).into_iter().collect()
                }
                ToShell::Fit { number, fit } => {
                    let (size, cell): (Size, CellSize) = fit.grid.into();
                    let is_new = self.terminal.size() != size;
                    let is_done = self.terminal.resize(size, cell).is_ok();
                    let mut told = vec![FromShell::Fitted { number, is_done }];
                    if is_done && is_new && !self.is_behind {
                        told.push(self.show(64, Display::Size { grid: fit.grid }));
                    }
                    told
                }
                ToShell::Unwatch
                | ToShell::Input { .. }
                | ToShell::Find { .. }
                | ToShell::FindBeside { .. } => Vec::new(),
            }
        }

        /// Until neither has anything for the other. Returns what the window said.
        fn settle(&mut self, replica: &mut Replica) -> Vec<ToShell> {
            let mut all = Vec::new();
            for _ in 0..20 {
                replica.go_on(Instant::now());
                let said = replica.said();
                if said.is_empty() {
                    return all;
                }
                for what in said {
                    all.push(what.clone());
                    for told in self.take(what) {
                        replica.hear(told);
                    }
                }
            }
            panic!("they do not come to an end: {all:?}");
        }
    }

    trait IntoSize {
        fn into_size(self) -> Size;
    }

    impl IntoSize for Grid {
        fn into_size(self) -> Size {
            let (size, _): (Size, CellSize) = self.into();
            size
        }
    }

    /// A window that has all of the host's.
    fn both() -> (Host, Replica) {
        let (mut host, mut replica) = (Host::new(), Replica::new().unwrap());
        replica.set_fit(fit(40));
        host.settle(&mut replica);
        (host, replica)
    }

    fn lines(replica: &Replica) -> Vec<String> {
        let frame = replica.frame();
        let text = |row: &Row| {
            let (first, count) = (row.first as usize, row.count as usize);
            let cells = &frame.cells[first..first + count];
            let mut line = String::new();
            for cell in cells {
                let at = cell.text as usize;
                let gap = usize::from(cell.x) - line.chars().count();
                line.extend(std::iter::repeat_n(' ', gap));
                line.push_str(&frame.text[at..at + cell.length as usize]);
            }
            line
        };
        frame.rows.iter().map(text).collect()
    }

    fn new(replica: &Replica) -> usize {
        let rows = replica.frame().rows.iter();
        rows.filter(|row| row.is_new).count()
    }

    fn sizes(said: &[ToShell]) -> Vec<u16> {
        let columns = said.iter().filter_map(|what| match what {
            ToShell::Fit { fit, .. } => Some(fit.grid.columns),
            _ => None,
        });
        columns.collect()
    }

    #[test]
    fn each_reason_that_something_did_not_arrive_has_its_own_words() {
        let all = [
            Miss::Dropped(Loss::NotRead),
            Miss::Dropped(Loss::TooLong),
            Miss::Dropped(Loss::Asking),
            Miss::Dropped(Loss::Changed),
            Miss::NotConnected,
        ];
        let words: std::collections::HashSet<_> = all.map(Miss::words).into();
        assert_eq!(words.len(), all.len());
        assert!(!words.contains(""));
    }

    #[test]
    fn it_shows_what_the_host_has_and_says_so_once_it_does() {
        let (mut host, mut replica) = both();
        for told in [host.write(b"one\r\n"), host.write(b"two")] {
            replica.hear(told.unwrap());
        }
        assert_eq!(replica.said(), [], "nothing is shown yet");
        assert_eq!(replica.go_on(Instant::now()), Next::Draw);
        assert_eq!(
            replica.said(),
            [ToShell::Ack {
                number: host.number
            }]
        );
        assert_eq!(lines(&replica)[..2], ["one", "two"]);
        assert_eq!(replica.go_on(Instant::now()), Next::Same);
        assert_eq!(replica.said(), []);

        // Only what is new has cells.
        replica.hear(host.write(b"!\r\n").unwrap());
        replica.go_on(Instant::now());
        assert_eq!(new(&replica), 1);
        replica.hear(host.write(b"\x1b[1;1H").unwrap());
        assert_eq!(
            replica.go_on(Instant::now()),
            Next::Draw,
            "the cursor moved"
        );
        assert_eq!(
            replica.frame().cursor.map(|cursor| (cursor.x, cursor.y)),
            Some((0, 0))
        );
    }

    fn mouse(replica: &mut Replica, action: MouseAction, at: (f32, f32)) {
        let event = MouseEvent {
            action,
            button: Some(MouseButton::Left),
            modifiers: redshift_vt::Modifiers::default(),
            at,
        };
        replica.select(event, Unit::Character);
    }

    #[test]
    fn what_is_selected_stays_until_a_program_changes_it() {
        let (mut host, mut replica) = both();
        replica.hear(host.write(b"one\r\ntwo\r\nthree\r\n").unwrap());
        host.settle(&mut replica);
        mouse(&mut replica, MouseAction::Move, (2.5, 1.5));
        assert!(!replica.has_selection(), "it was not pressed there");
        mouse(&mut replica, MouseAction::Press, (1.1, 0.5));
        mouse(&mut replica, MouseAction::Move, (1.9, 1.5));
        assert_eq!(replica.go_on(Instant::now()), Next::Draw);
        let selected = |replica: &Replica| -> Vec<[u16; 2]> {
            let rows = replica.frame().rows.iter().map(|row| row.selected);
            rows.filter(|[first, end]| end > first).collect()
        };
        assert_eq!(selected(&replica), [[1, 40], [0, 2]]);
        assert_eq!(new(&replica), 0, "the lines look the same");
        mouse(&mut replica, MouseAction::Release, (1.9, 1.5));
        mouse(&mut replica, MouseAction::Move, (4.0, 2.5));
        assert_eq!(replica.selected_text().as_deref(), Some("ne\ntw"));

        let more = "more\r\n".repeat(9);
        replica.hear(host.write(more.as_bytes()).unwrap());
        host.settle(&mut replica);
        assert_eq!(replica.selected_text().as_deref(), Some("ne\ntw"));
        replica.select_all();
        assert!(replica.selected_text().unwrap().starts_with("one\ntwo"));
        replica.hear(host.write(b"\x1b[2;1Hother").unwrap());
        host.settle(&mut replica);
        assert!(!replica.has_selection(), "it is not what the user chose");
        assert_eq!(selected(&replica), [[0; 2]; 0]);
    }

    #[test]
    fn only_pages_are_links_and_a_program_cannot_say_another() {
        let (mut host, mut replica) = both();
        let link = |to: &str| format!("\x1b]8;;{to}\x1b\\https://a.b\x1b]8;;\x1b\\\r\n");
        let text = format!(
            "https://a.b\r\n{}{}{}mailto:a@b.c",
            link("https://c.d"),
            link("file:///c"),
            link("https://a.b@c.d")
        );
        replica.hear(host.write(text.as_bytes()).unwrap());
        host.settle(&mut replica);
        let pages = [0.5, 1.5, 2.5, 3.5, 4.5, 5.5].map(|y| replica.page_at((3.5, y)));
        let addresses = pages.map(|page| page.map(|page| page.address));
        let page = |address: &str| Some(address.to_owned());
        let wanted = [
            page("https://a.b"),
            page("https://c.d"),
            None,
            None,
            None,
            None,
        ];
        assert_eq!(addresses, wanted);
    }

    #[test]
    fn lines_that_only_moved_come_without_cells() {
        let (mut host, mut replica) = both();
        for number in 0..100 {
            replica.hear(host.write(format!("line {number}\r\n").as_bytes()).unwrap());
        }
        host.settle(&mut replica);
        for (first, count) in [(50, 8), (49, 1), (47, 2), (48, 1)] {
            replica.scroll_to(first);
            assert_eq!(replica.go_on(Instant::now()), Next::Draw);
            assert_eq!(new(&replica), count, "at {first}");
        }
        replica.scroll_to_end();
        replica.go_on(Instant::now());
        replica.hear(host.write(b"a\r\nb\r\n").unwrap());
        replica.go_on(Instant::now());
        assert_eq!(new(&replica), 3);
    }

    /// Such as with a font for a display of another scale.
    #[test]
    fn a_window_that_draws_anew_gets_all_lines() {
        let (mut host, mut replica) = both();
        replica.hear(host.write(b"one\r\ntwo").unwrap());
        replica.go_on(Instant::now());
        for _ in 0..2 {
            assert_eq!(replica.go_on(Instant::now()), Next::Same);
            // Neither its size nor what is there is another, and it decides nothing.
            replica.draw_anew();
            assert_eq!(replica.go_on(Instant::now()), Next::Draw);
            assert!(replica.frame().is_all_new);
            assert_eq!(new(&replica), replica.frame().rows.len());
            assert_eq!(lines(&replica)[..2], ["one", "two"]);
        }
        // A program that is about to change something does not have it forgotten.
        let now = Instant::now();
        replica.hear(host.write(b"\x1b[?2026h").unwrap());
        replica.draw_anew();
        assert_eq!(replica.go_on(now), Next::Wait);
        replica.hear(host.write(b"!\x1b[?2026l").unwrap());
        assert_eq!(replica.go_on(now), Next::Draw);
        assert_eq!(new(&replica), replica.frame().rows.len());
        assert_eq!(sizes(&replica.said()), [0; 0]);
    }

    #[test]
    fn what_is_from_before_it_watched_anew_is_left_out() {
        let (mut host, mut replica) = both();
        let late = host.write(b"lost\r\n").unwrap();
        replica.watch();
        replica.hear(late);
        assert_eq!(replica.go_on(Instant::now()), Next::Same);
        assert_eq!(
            host.settle(&mut replica),
            [
                ToShell::Watch,
                ToShell::Ack {
                    number: host.number
                }
            ]
        );
        assert_eq!(lines(&replica)[0], "lost");
        assert_eq!(replica.terminal.unwrap().place(), host.terminal.place());
    }

    #[test]
    fn who_looks_at_the_history_goes_on_doing_so_and_sees_all_at_the_end() {
        let (mut host, mut replica) = both();
        for number in 0..500 {
            replica.hear(host.write(format!("line {number}\r\n").as_bytes()).unwrap());
        }
        host.settle(&mut replica);
        replica.scroll_to(100);
        replica.go_on(Instant::now());
        assert_eq!(lines(&replica)[1], "line 100");
        // What programs write is taken in as long as there is no gap.
        let more = host.write(b"more\r\n").unwrap();
        replica.hear(more);
        assert_eq!(
            host.settle(&mut replica),
            [ToShell::Ack {
                number: host.number
            }]
        );
        assert_eq!(replica.place().first, 100);
        // It falls behind: a snapshot would take away what the user looks at.
        for _ in 0..100 {
            if let Some(told) = host.write(&format!("{:38}\r\n", "flood").repeat(100).into_bytes())
            {
                replica.hear(told);
            }
        }
        assert!(host.is_behind);
        host.settle(&mut replica);
        assert!(!host.on_way.is_empty(), "the snapshot is not shown");
        replica.go_on(Instant::now());
        assert_eq!(
            (replica.place().first, &*lines(&replica)[0]),
            (100, "line 99")
        );

        // Meanwhile the window gets another size, more than once.
        replica.focus();
        let mut said = host.settle(&mut replica);
        for columns in [50, 60, 70] {
            replica.set_fit(fit(columns));
            said.extend(host.settle(&mut replica));
        }
        assert_eq!(sizes(&said), [40, 50, 60, 70]);
        assert_eq!(replica.grid().0, 40, "only what is shown changes it");
        replica.hear(host.write(b"last").unwrap());
        replica.scroll_to_end();
        host.settle(&mut replica);
        host.settle(&mut replica);
        assert_eq!(replica.grid().0, 70);
        assert_eq!(host.on_way, []);
        replica.hear(host.write(b"!").unwrap());
        host.settle(&mut replica);
        assert_eq!(replica.terminal.unwrap().size(), host.terminal.size());
    }

    fn found(number: u32, below: u64, goes: bool) -> Display {
        let at = Some(FoundAt {
            number,
            below,
            column: 0,
        });
        Display::Found {
            found: Found {
                text: "line".into(),
                total: 3000,
                at,
                goes,
            },
        }
    }

    /// The row of the place where the user is, among those that are marked.
    fn marked(replica: &Replica) -> (usize, Vec<i64>) {
        let found = &replica.frame().found;
        let current = found.iter().filter(|span| span.is_current);
        (found.len(), current.map(|span| span.row).collect())
    }

    #[test]
    fn the_user_is_taken_to_what_they_look_for() {
        let (mut host, mut replica) = both();
        for number in 0..100 {
            replica.hear(host.write(format!("line {number}\r\n").as_bytes()).unwrap());
        }
        host.settle(&mut replica);
        replica.find("line".into());
        let below = 0;
        let text = "line".into();
        assert_eq!(host.settle(&mut replica), [ToShell::Find { text, below }]);
        assert_eq!(marked(&replica), (6, vec![]), "at once");
        replica.hear(host.show(64, found(100, 1, true)));
        host.settle(&mut replica);
        assert_eq!(marked(&replica), (6, vec![4]));
        assert!(replica.is_at_end(), "it was seen already");
        let news = replica.news().unwrap();
        assert_eq!((news.number, news.total), (100, 3000));
        assert_eq!(news.line.as_deref(), Some("line 99"));
        assert_eq!(replica.news(), None);

        replica.find_beside(false);
        replica.hear(host.show(64, found(50, 51, true)));
        host.settle(&mut replica);
        assert_eq!(marked(&replica), (8, vec![3]));
        assert_eq!(lines(&replica)[4], "line 49");
        // Then only the user moves.
        replica.news();
        replica.hear(host.write(b"line\r\n").unwrap());
        replica.hear(host.show(64, found(50, 52, false)));
        host.settle(&mut replica);
        assert_eq!((marked(&replica), lines(&replica).len()), ((8, vec![3]), 8));
        assert_eq!(replica.news().unwrap().line, None);
        replica.scroll_to(90);
        replica.hear(host.show(64, found(51, 51, false)));
        host.settle(&mut replica);
        assert_eq!((replica.place().first, marked(&replica).1), (90, vec![]));

        replica.find(String::new());
        let said = host.settle(&mut replica);
        assert!(matches!(&said[..], [ToShell::Find { text, .. }] if text.is_empty()));
        assert_eq!(marked(&replica), (0, vec![]));
        replica.find(String::new());
        assert_eq!(replica.said(), []);
    }

    #[test]
    fn what_was_not_sent_is_awaited_and_then_shown() {
        let (mut host, mut replica) = both();
        for number in 0..3000 {
            host.terminal.write(format!("line {number}\r\n").as_bytes());
        }
        let whole = host.whole(false);
        replica.hear(whole);
        host.settle(&mut replica);
        replica.find("line".into());
        host.settle(&mut replica);
        replica.hear(host.show(64, found(11, 2990, true)));
        let said = host.settle(&mut replica);
        let asks = said.iter().filter(|what| **what == ToShell::Watch).count();
        assert_eq!(asks, 1, "{said:?}");
        assert!(said.iter().any(|what| matches!(what, ToShell::Find { .. })));
        assert_eq!(marked(&replica).1, vec![0; 0]);
        replica.hear(host.show(64, found(11, 2990, false)));
        host.settle(&mut replica);
        assert_eq!(marked(&replica), (8, vec![3]));
        assert_eq!(lines(&replica)[4], "line 10");

        // While the user looks at the history, a snapshot waits, but not for the next place.
        let whole = host.whole(true);
        replica.hear(whole);
        host.settle(&mut replica);
        assert_eq!(host.on_way.len(), 1);
        replica.find_beside(true);
        replica.hear(host.show(64, found(2000, 1001, true)));
        host.settle(&mut replica);
        assert_eq!(host.on_way, []);
        assert_eq!(lines(&replica)[4], "line 1999");
    }

    #[test]
    fn who_looks_for_a_history_that_was_not_sent_gets_it() {
        let (mut host, mut replica) = both();
        for number in 0..3000 {
            host.terminal.write(format!("line {number}\r\n").as_bytes());
        }
        let whole = host.whole(false);
        replica.hear(whole);
        host.settle(&mut replica);
        let place = replica.place();
        assert!(place.total < 1000, "{place:?}");
        replica.scroll_to(place.total - place.rows - 20);
        // Another without one, sent before the host heard of it.
        let whole = host.whole(false);
        replica.hear(whole);
        let said = host.settle(&mut replica);
        assert!(said.contains(&ToShell::Watch));
        let place = replica.place();
        assert!(place.total > 3000, "{place:?}");
        assert_eq!(place.total - place.rows - place.first, 20);
        replica.go_on(Instant::now());
        assert!(replica.has_history);
    }

    #[test]
    fn a_size_is_asked_for_only_by_the_window_that_is_used() {
        let (mut host, mut one) = both();
        let mut two = Replica::new().unwrap();
        two.set_fit(fit(60));
        two.said();
        two.hear(host.whole(true));
        two.go_on(Instant::now());
        one.said();
        two.said();
        // Both hear of each size, and nothing comes of that by itself.
        let mut pass = |one: &mut Replica, two: &mut Replica| {
            let mut asked = 0;
            for _ in 0..10 {
                for who in 0..2 {
                    let said = if who == 0 { one.said() } else { two.said() };
                    for what in said {
                        let ToShell::Fit { number, fit } = what else {
                            continue;
                        };
                        asked += 1;
                        let size = host.show(64, Display::Size { grid: fit.grid });
                        let own = if who == 0 { &mut *one } else { &mut *two };
                        own.hear(FromShell::Fitted {
                            number,
                            is_done: true,
                        });
                        for replica in [&mut *one, &mut *two] {
                            replica.hear(size.clone());
                            replica.go_on(Instant::now());
                        }
                    }
                }
            }
            asked
        };
        assert_eq!(pass(&mut one, &mut two), 0);
        for _ in 0..5 {
            one.focus();
            assert_eq!(pass(&mut one, &mut two), 1);
            assert_eq!((one.grid().0, two.grid().0), (40, 40));
            // This one is not used, whatever becomes of its size.
            two.set_fit(fit(61));
            two.set_fit(fit(60));
            assert_eq!(pass(&mut one, &mut two), 0);
            two.enter(interrupt());
            two.enter(interrupt());
            assert_eq!(pass(&mut one, &mut two), 1);
            assert_eq!((one.grid().0, two.grid().0), (60, 60));
        }
    }

    #[test]
    fn the_window_goes_to_the_end_when_the_user_types_but_not_for_the_rest() {
        let (mut host, mut replica) = both();
        replica.hear(host.write("line\r\n".repeat(50).as_bytes()).unwrap());
        host.settle(&mut replica);
        let release = || {
            let Input::Key { event } = interrupt() else {
                unreachable!()
            };
            Input::Key {
                event: redshift_vt::KeyEvent {
                    action: KeyAction::Release,
                    ..event
                },
            }
        };
        replica.scroll_to(3);
        for input in [release(), Input::Focus { is_focused: true }] {
            replica.enter(input.clone());
            assert_eq!(replica.said(), [ToShell::Input { input }]);
            assert_eq!(replica.place().first, 3);
        }
        replica.enter(interrupt());
        assert!(replica.is_at_end());
        // The program is to know the size when it reads the key.
        let said = replica.said();
        assert!(matches!(
            said[..],
            [
                ToShell::Fit { .. },
                ToShell::Input {
                    input: Input::Key { .. }
                }
            ]
        ));

        assert!(!replica.is_full_screen());
        replica.hear(host.write(b"\x1b[?1049h").unwrap());
        replica.go_on(Instant::now());
        assert!(replica.is_full_screen());
    }

    #[test]
    fn the_user_is_told_what_did_not_arrive_until_something_does() {
        let (_, mut replica) = both();
        let dropped = |loss| FromShell::Input {
            outcome: Outcome::Dropped { loss },
        };
        replica.enter(interrupt());
        assert_eq!(replica.missed(), None);
        replica.hear(dropped(Loss::NotRead));
        assert_eq!(replica.missed(), Some(Miss::Dropped(Loss::NotRead)));
        // Sent is not taken.
        replica.enter(interrupt());
        assert_eq!(replica.missed(), Some(Miss::Dropped(Loss::NotRead)));
        replica.hear(FromShell::Input {
            outcome: Outcome::Taken,
        });
        assert_eq!(replica.missed(), None);
        replica.hear(dropped(Loss::NotRead));
        replica.forget_miss();
        assert_eq!(replica.missed(), None);

        // The host cannot tell of these.
        replica.miss(&Input::Focus { is_focused: true });
        assert_eq!(replica.missed(), None);
        replica.miss(&interrupt());
        assert_eq!(replica.missed(), Some(Miss::NotConnected));
        replica.enter(Input::Focus { is_focused: true });
        assert_eq!(replica.missed(), Some(Miss::NotConnected));
        replica.enter(interrupt());
        assert_eq!(replica.missed(), None);
        assert_eq!(replica.text("a".repeat((16 << 20) + 1), true), None);
        assert_eq!(replica.missed(), Some(Miss::Dropped(Loss::TooLong)));

        // Another host does not know what the last one dropped.
        replica.hear(dropped(Loss::Asking));
        replica.lost();
        replica.enter(interrupt());
        assert_eq!(replica.missed(), None);
    }

    #[test]
    fn a_text_is_open_until_the_host_settles_it() {
        let (_, mut replica) = both();
        let paste = |replica: &mut Replica| {
            let input = replica.text("one\ntwo".into(), true).unwrap();
            let &Input::Text { number, .. } = &input else {
                unreachable!()
            };
            replica.enter(input);
            number
        };
        let first = paste(&mut replica);
        let asks = FromShell::Input {
            outcome: Outcome::Asks {
                number: first,
                lines: 2,
            },
        };
        replica.hear(asks.clone());
        assert_eq!(replica.question(), Some((first, 2)));
        assert_eq!(replica.question(), None, "it is asked once");
        assert!(replica.awaits_answer(first));
        replica.hear(FromShell::Input {
            outcome: Outcome::Settled { number: first },
        });
        assert!(!replica.awaits_answer(first));
        replica.lost();
        assert_eq!(replica.missed(), None);

        let second = paste(&mut replica);
        assert_ne!(first, second);
        replica.hear(asks);
        replica.lost();
        assert_eq!(replica.question(), None);
        assert!(!replica.awaits_answer(second));
        assert_eq!(replica.missed(), Some(Miss::NotConnected));
        assert_ne!(paste(&mut replica), second);
    }

    #[test]
    fn it_asks_for_one_size_at_a_time_and_then_for_the_last() {
        let (_, mut replica) = both();
        replica.focus();
        for columns in 41..80 {
            replica.set_fit(fit(columns));
        }
        assert_eq!(sizes(&replica.said()), [40]);
        let answer = |number, is_done| FromShell::Fitted { number, is_done };
        replica.hear(answer(7, true));
        assert_eq!(replica.said(), [], "that was not asked for");
        replica.hear(answer(1, true));
        assert_eq!(sizes(&replica.said()), [79]);
        replica.hear(answer(1, true));
        assert_eq!(replica.said(), []);
        // It cannot be had, and is not asked for again.
        replica.hear(answer(2, false));
        replica.focus();
        replica.enter(interrupt());
        replica.set_fit(fit(79));
        assert_eq!(replica.said(), [ToShell::Input { input: interrupt() }]);
        replica.set_fit(fit(78));
        assert_eq!(sizes(&replica.said()), [78]);
        // What is lost is asked for once more, and an answer from before does not count.
        replica.set_fit(fit(77));
        replica.watch();
        assert_eq!(
            replica.said(),
            [
                ToShell::Watch,
                ToShell::Fit {
                    number: 4,
                    fit: fit(77)
                }
            ]
        );
        replica.set_fit(fit(76));
        replica.hear(answer(3, true));
        assert_eq!(replica.said(), []);
        replica.hear(answer(4, true));
        assert_eq!(sizes(&replica.said()), [76]);
    }

    #[test]
    fn a_program_can_have_it_wait_but_not_for_long() {
        let (mut host, mut replica) = both();
        let now = Instant::now();
        replica.hear(host.write(b"\x1b[?2026hhalf").unwrap());
        assert_eq!(replica.go_on(now), Next::Wait);
        assert_eq!(
            replica.said(),
            [ToShell::Ack {
                number: host.number
            }]
        );
        assert_eq!(replica.go_on(now + MOST_HELD / 2), Next::Wait);
        assert_eq!(lines(&replica)[0], "");
        assert_eq!(replica.go_on(now + MOST_HELD), Next::Draw);
        assert_eq!(lines(&replica)[0], "half");
        replica.hear(host.write(b" done\x1b[?2026l").unwrap());
        assert_eq!(replica.go_on(now + MOST_HELD), Next::Draw);
        assert_eq!(lines(&replica)[0], "half done");
    }

    #[test]
    fn colors_are_ready_to_draw() {
        let (mut host, mut replica) = both();
        let written = "a\x1b[7mb\x1b[0;2;31mc\x1b[0;8;44md\x1b[0;4m \x1b[0m \x1b[42m \x1b[0m日";
        replica.hear(host.write(written.as_bytes()).unwrap());
        replica.go_on(Instant::now());
        let frame = replica.frame();
        let cells: Vec<_> = (frame.cells.iter())
            .map(|cell| (cell.x, cell.length, cell.foreground, cell.background))
            .collect();
        let (text, page, red) = (0xfffa_fafa, 0xff0a_0a0a, 0x80a0_a0a0);
        let expected = [
            (0, 1, text, 0),
            (1, 1, page, text),
            (2, 1, red, 0),
            (3, 0, text, 0xffa0_a0a0),
            (4, 0, text, 0),
            (6, 0, text, 0xffa0_a0a0),
            (7, 3, text, 0),
        ];
        assert_eq!(cells, expected);
        assert!(frame.cells[6].is_wide);
        assert_eq!(frame.background, 0);
        replica.hear(host.write(b"\x1b]11;#ffffff\x07").unwrap());
        replica.go_on(Instant::now());
        assert!(replica.frame().is_all_new);
        assert_eq!(replica.frame().background, 0xffff_ffff);
    }

    #[test]
    fn a_symbol_has_room_if_nothing_is_next_to_it() {
        let last = "\x1b[999C\x1b[D";
        for (written, wanted) in [
            ("S", &[true][..]),
            ("S x", &[true]),
            ("xS x", &[true]),
            ("S\u{2002}x", &[true]),
            ("Sx", &[false]),
            ("S\u{a0}", &[false]),
            ("S日", &[false]),
            ("SS ", &[false, false]),
            ("S S", &[true, true]),
            // Separators are no symbols, and are something to see.
            ("\u{e0b0} ", &[]),
            ("S\u{e0b0}", &[false]),
            // Colors: none, the same, another, and one that is only next to it.
            ("\x1b[44mS ", &[true]),
            ("\x1b[44mS\x1b[48;2;9;9;9m ", &[false]),
            ("\x1b[44mS\x1b[0m ", &[false]),
            ("S\x1b[7m ", &[false]),
            ("\x1b[7mS ", &[true]),
            // Lines are drawn over it.
            ("\x1b[4mS ", &[true]),
            ("\x1b[8mS ", &[]),
            (&format!("{last} S"), &[false]),
        ] {
            let (mut host, mut replica) = both();
            let written = written.replace('S', "\u{f09b}");
            replica.hear(host.write(written.as_bytes()).unwrap());
            replica.go_on(Instant::now());
            let frame = replica.frame();
            let cells = frame.cells.iter().filter(|cell| {
                let at = cell.text as usize..(cell.text + cell.length) as usize;
                &frame.text[at] == "\u{f09b}"
            });
            let rooms: Vec<_> = cells.map(|cell| cell.has_room).collect();
            assert_eq!(rooms, wanted, "{written:?}");
            let others = frame.cells.iter().filter(|cell| cell.has_room).count();
            assert_eq!(others, wanted.iter().filter(|room| **room).count());
        }
    }

    #[test]
    fn a_symbol_is_drawn_anew_when_only_its_neighbor_changes() {
        let (mut host, mut replica) = both();
        replica.hear(host.write("\u{f09b}".as_bytes()).unwrap());
        replica.go_on(Instant::now());
        for (written, has_room) in [("x", false), ("\x08 ", true), ("\x08\x1b[44m ", false)] {
            replica.hear(host.write(written.as_bytes()).unwrap());
            replica.go_on(Instant::now());
            let frame = replica.frame();
            assert!(frame.rows.iter().any(|row| row.is_new && row.y == 0));
            assert_eq!(frame.cells[0].has_room, has_room, "{written:?}");
        }
    }

    /// Nothing that a program writes has the window do or say anything.
    #[test]
    fn nothing_comes_of_what_programs_ask() {
        let (mut host, mut replica) = both();
        let asks =
            b"\x1b[6n\x1b[c\x1b]11;?\x07\x1b]52;c;aGk=\x07\x1b]0;title\x07\x07\x1b[?2048h\x1b[18t";
        replica.hear(host.write(asks).unwrap());
        assert_eq!(
            host.settle(&mut replica),
            [ToShell::Ack {
                number: host.number
            }]
        );
    }

    #[test]
    fn colors_that_cannot_be_read_are_changed_but_not_shapes() {
        let (mut host, mut replica) = both();
        let dark = "\x1b[38;2;30;30;60m";
        let written = format!("{dark}a█─\x1b[7mb\x1b[0m\x1b[107m \x1b[30;40mc");
        replica.hear(host.write(written.as_bytes()).unwrap());
        replica.go_on(Instant::now());
        let colors = |replica: &Replica| -> Vec<_> {
            let cells = replica.frame().cells.iter();
            cells.map(|cell| cell.foreground).collect()
        };
        let own = 0xff1e_1e3c;
        let first = colors(&replica);
        assert_ne!(first[0], own);
        assert_eq!(first[1..3], [own, own]);
        assert_ne!(first[3], own, "it is on that color");
        assert_eq!(
            first[5], 0xffa0_a0a0,
            "text in the color of its background is hidden"
        );

        // More, once the user wants more.
        replica.set_strong_contrast(true);
        assert_eq!(replica.go_on(Instant::now()), Next::Draw);
        assert!(colors(&replica)[0] > first[0]);
        replica.set_strong_contrast(true);
        assert_eq!(replica.go_on(Instant::now()), Next::Same);

        // What is under the cursor can be read, whatever color that has.
        replica.hear(host.write(b"\x1b]12;#202020\x07").unwrap());
        replica.go_on(Instant::now());
        let frame = replica.frame();
        assert_eq!(frame.cursor.unwrap().color, Some(Rgb([0x20; 3])));
        assert!(frame.cursor_text & 0xff > 0x70, "{:x}", frame.cursor_text);
    }
}
