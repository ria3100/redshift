// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a screen and the host say to each other, in envelopes ([`crate::envelope`]). What the
//! user does and sees is in [`crate::contract`]. A test compares all of it with [`PROTOCOL`].

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use redshift_core::id::new_id;
use redshift_vt::{CellSize, Colors, Edit, KeyEvent, MouseEvent, Rgb, Scheme, Size};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;

use crate::contract::{
    Action, ChangesSnapshot, ChatSnapshot, Departure, ErrandsSnapshot, LimitOffer,
    SettingsSnapshot, Sharing, SidePanel, SidebarSnapshot, Step, TerminalSnapshot, Writing,
};
use crate::link::{Sent, Way};

/// Both sides have to have the same. `Greet`, `Hello`, `Welcome`, `Bye` and `Ended` are read whatever it is,
/// so they stay as they are.
pub const PROTOCOL: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FromScreen {
    /// Goes first, once the host has greeted.
    Hello {
        protocol: u32,
        /// Of the app.
        version: String,
        /// That the user reads.
        language: String,
        /// That of [`ToScreen::Greet`].
        key: String,
    },
    /// Goes before `Hello` on a new connection: the last [`ToScreen::Ticket`] of the one that broke off.
    Return {
        ticket: String,
    },
    Act {
        action: Box<Action>,
        /// With what the user sends, which leaves its field.
        sent: Option<Revision>,
    },
    /// What the user is writing. It is never waited for.
    Write {
        session: String,
        writing: Writing,
        revision: Revision,
    },
    /// An [`FromScreen::Act`] with `sent` that was not answered before the connection broke off. If
    /// it did not arrive, it is not done, but its text goes back into its field: nobody knows whether
    /// the user still wants it.
    GiveBack {
        action: Box<Action>,
        sent: Revision,
    },
    /// From a command, which shows nothing: to be told a [`Report`].
    AskReport,
    /// From a command: other machines are to connect. Answered with a [`Report`] once it is known what
    /// came of it. Only debug builds do it.
    Share,
    /// From a command: the host is to end, but if something is at work only with `now`. Answered with
    /// [`ToScreen::Stopped`], or with a [`Report`] if it goes on.
    Stop {
        now: bool,
    },
    /// How the user has the screen before them changed.
    Seen {
        sight: Sight,
    },
    /// The user came back to the app.
    Activated,
    /// The window can be seen again, or an alert over it closed.
    CameForward,
    SidebarShown {
        is_shown: bool,
    },
    PanelShown {
        panel: Option<SidePanel>,
    },
    TerminalShown {
        is_shown: bool,
    },
    /// Their window was opened before.
    SettingsShown,
    /// The user chose the notification with this ID.
    OpenNotified {
        id: String,
    },
    /// The user answered the question `id`, or closed what they were told.
    Answered {
        id: String,
        answer: Answer,
    },
    /// The question with this ID did not open, as the user is asked whether to quit.
    Unasked {
        id: String,
    },
    /// The user is asked whether to quit; nothing else is to be asked.
    Hold,
    /// They do not quit.
    GoOn,
    /// The update with this number, and all before it, are shown.
    Ack {
        number: u64,
    },
    /// Whether the host still does its work. Answered with [`ToScreen::Pong`].
    Ping,
    /// Something from the host could not be read. The screen watches its shells anew.
    Lost,
    /// About the shell with this ID.
    Shell {
        shell: String,
        what: ToShell,
    },
    /// The window closes, but the host goes on. Answered with [`ToScreen::Parted`].
    Leave,
    /// The app is to be told once the work is done ([`ToScreen::Done`]), for this, or not any more. If
    /// it was asked for before, the wait begins anew.
    Depart {
        wish: Option<Wish>,
    },
    /// The app was told that ([`ToScreen::Done`]), but the user is in a sheet or a menu that only it
    /// knows of. [`Self::Depart`] comes again once they are not.
    InUse,
    /// The user quits, and all work ends.
    Bye,
}

impl FromScreen {
    /// The user did something, so they may want more.
    pub fn is_by_user(&self) -> bool {
        match self {
            Self::Act { .. }
            | Self::Write { .. }
            | Self::GiveBack { .. }
            | Self::Activated
            | Self::OpenNotified { .. }
            | Self::Answered { .. } => true,
            Self::Shell { what, .. } => {
                matches!(what, ToShell::Input { input } if !matches!(input, Input::Focus { .. }))
            }
            _ => false,
        }
    }
}

/// The name that a screen gives to how a field is from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    /// Random.
    pub id: String,
    /// The revisions that it comes from, the last one at last: the one that the host is known to
    /// have, and those sent since. If the field has none of them now, both texts are kept.
    pub after: Vec<String>,
}

impl Revision {
    #[must_use]
    pub fn new(after: Vec<String>) -> Self {
        Self {
            id: new_id(),
            after,
        }
    }
}

/// `S` is a snapshot as each side has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ToScreen<S = Snapshot> {
    /// Goes first. Only who hears this can say the `key`, so nothing is taken that was sent before.
    Greet {
        key: String,
    },
    /// Answers `Hello`. With another `protocol` than the screen's, nothing follows.
    Welcome {
        protocol: u32,
        version: String,
        /// Sessions that an agent works in.
        working: usize,
    },
    /// With this the app gets its screen back if the connection breaks off, once and for a while. It
    /// is a secret of the two.
    Ticket {
        ticket: String,
    },
    /// Another screen is open already, that of the process `app`. Nothing follows.
    Taken {
        app: i32,
    },
    /// The user opened the app once more.
    ComeForward,
    Pong,
    /// The [`Revision`] with this ID is saved. If it came with something that was sent, so is that.
    Kept {
        revision: String,
    },
    /// How a field is now that the screen has otherwise. It comes before a snapshot that shows it,
    /// and [`ToScreen::Kept`] follows.
    Draft {
        session: String,
        writing: Writing,
        revision: String,
        /// The last revision of the field that the host heard of on this connection. If the screen
        /// has sent another since, this is outdated, and what the host makes of both follows.
        heard: Option<String>,
        /// What the user did on this screen put text there, and they go on after it.
        goes_on: bool,
    },
    /// All that changed by then. To be answered with [`FromScreen::Ack`]; until then no other is made.
    Show {
        number: u64,
        snapshots: Vec<S>,
    },
    /// To be answered under `id`, also if nothing is to be decided.
    Ask {
        id: String,
        question: Question,
    },
    /// In the browser.
    OpenUrl {
        url: String,
    },
    /// The settings of macOS, at what starts at login.
    OpenLoginItems,
    /// Among the files of its folder.
    Reveal {
        path: String,
    },
    /// Text for the clipboard.
    Copy {
        text: String,
    },
    ToggleSidebar,
    /// It may be shown already.
    ShowSidebar,
    TogglePanel {
        panel: SidePanel,
    },
    /// It may be open already.
    ShowPanel {
        panel: SidePanel,
    },
    /// Only if it is the one that is open.
    ClosePanel {
        panel: SidePanel,
    },
    ToggleTerminal,
    /// It may be open already.
    ShowTerminal {
        /// That the user is to type into at once.
        shell: Option<String>,
    },
    /// Their snapshot comes too, if it did not before.
    ShowSettings,
    Notify {
        notification: Notification,
    },
    /// Takes back the notifications with these IDs.
    Withdraw {
        ids: Vec<String>,
    },
    /// Takes back all notifications but those with these IDs, which may not show.
    Standing {
        ids: Vec<String>,
    },
    /// Draws attention if another app is in front.
    CallUser,
    Menus {
        menus: Box<Menus>,
    },
    Report {
        report: Report,
    },
    /// From the shell with this ID, which the screen watches.
    Shell {
        shell: String,
        what: FromShell,
    },
    /// Something from the screen could not be read. It is to watch its shells anew, as it may have been
    /// something that is waited for.
    Lost,
    /// The user stopped the host from elsewhere. Nobody is to start another by themselves; a screen
    /// says [`FromScreen::Bye`] and goes too.
    Stopped,
    /// The host has all that came before [`FromScreen::Leave`], and goes on without the window.
    Parted,
    /// The work is done after [`FromScreen::Depart`].
    Done,
    /// All work ended after [`FromScreen::Bye`], and everything is saved.
    Ended,
}

/// What a screen has for a shell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ToShell {
    /// To be told all that it shows and then what comes, also if it is told already. Until
    /// [`Display::Whole`] comes, what comes is from before.
    Watch,
    Unwatch,
    /// What the user does there.
    Input {
        input: Input,
    },
    /// How the screen that the user works in shows it. If that watches, it is answered with
    /// [`FromShell::Fitted`].
    Fit {
        number: u64,
        fit: Fit,
    },
    /// What had this number, and all before it, is shown.
    Ack {
        number: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FromShell {
    /// To be answered with [`ToShell::Ack`]. The number is higher than all before.
    Display { number: u64, what: Display },
    /// Answers [`ToShell::Fit`] with this number. If it changed the size, [`Display`] tells of that,
    /// and that can come later.
    Fitted { number: u64, is_done: bool },
    /// What came of [`ToShell::Input`].
    Input { outcome: Outcome },
}

/// What the user does in a shell. The host knows what the program there is to read of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Input {
    Key {
        event: KeyEvent,
    },
    Edit {
        edit: Edit,
    },
    /// From an input method or pasted, if it [fits](Typed::fits). Answered with [`Outcome::Settled`]
    /// and this number, which the screen has used for no other.
    Text {
        number: u64,
        text: Typed,
        is_pasted: bool,
    },
    /// Answers [`Outcome::Asks`].
    Answer {
        number: u64,
        goes: bool,
    },
    Mouse {
        event: MouseEvent,
    },
    /// Whether the user can type in the shell now.
    Focus {
        is_focused: bool,
    },
}

/// Only the screen that the input came from is told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Outcome {
    /// The program would run the lines of the text with this number by itself, so the user is to agree
    /// first. It waits, and all that the screen has for the shell after it, until
    /// [`Input::Answer`].
    Asks { number: u64, lines: usize },
    /// Nothing waits for the text with this number any more: the program gets it, or never will.
    Settled { number: u64 },
    /// Something was dropped, which the user is told until [`Self::Taken`].
    Dropped { loss: Loss },
    /// The first that was taken after something was dropped.
    Taken,
}

/// Why the program does not get what the user typed or pasted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Loss {
    /// It has not read what came before.
    NotRead,
    /// The text does not [fit](Typed::fits).
    TooLong,
    /// Too much came while the user was asked about a text.
    Asking,
    /// Another program has the screen since the user was asked.
    Changed,
}

/// Text of the user, in Base64. Its `Debug` only has the length, as it may be a password.
#[derive(Clone, PartialEq, Eq)]
pub struct Typed(pub String);

impl Typed {
    const MOST: usize = 16 << 20;

    /// Whether a shell takes that much at once.
    #[must_use]
    pub fn fits(&self) -> bool {
        self.0.len() <= Self::MOST
    }
}

impl fmt::Debug for Typed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Typed({} bytes)", self.0.len())
    }
}

impl Serialize for Typed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&BASE64.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Typed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Bytes(bytes) = Bytes::deserialize(deserializer)?;
        // The error itself has no part of the text.
        let text = String::from_utf8(bytes).map_err(|_| serde::de::Error::custom("not UTF-8"))?;
        Ok(Self(text))
    }
}

/// What a shell shows, one after the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Display {
    /// A snapshot of [`redshift_vt::Terminal`], in place of all before.
    Whole {
        snapshot: Bytes,
        /// All there is to be had. Else [`ToShell::Watch`] gets it, or it comes once programs are
        /// quiet.
        has_history: bool,
    },
    /// What programs wrote next.
    Bytes { bytes: Bytes },
    /// It has this size from here on.
    Size { grid: Grid },
}

/// In Base64.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bytes(pub Vec<u8>);

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&BASE64.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let bytes = BASE64.decode(text).map_err(serde::de::Error::custom)?;
        Ok(Self(bytes))
    }
}

/// The size of a terminal in cells, and that of a cell in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grid {
    pub columns: u16,
    pub rows: u16,
    pub cell_width: u32,
    pub cell_height: u32,
}

impl From<(Size, CellSize)> for Grid {
    fn from((size, cell): (Size, CellSize)) -> Self {
        Self {
            columns: size.columns,
            rows: size.rows,
            cell_width: cell.width,
            cell_height: cell.height,
        }
    }
}

impl From<Grid> for (Size, CellSize) {
    fn from(grid: Grid) -> Self {
        let size = Size {
            columns: grid.columns,
            rows: grid.rows,
        };
        let cell = CellSize {
            width: grid.cell_width,
            height: grid.cell_height,
        };
        (size, cell)
    }
}

/// The colors are red, green and blue, and those of [`Colors`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fit {
    pub grid: Grid,
    pub is_dark: bool,
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub named: [[u8; 3]; 16],
}

impl Fit {
    #[must_use]
    pub fn colors(&self) -> Colors {
        Colors {
            scheme: if self.is_dark {
                Scheme::Dark
            } else {
                Scheme::Light
            },
            foreground: Rgb(self.foreground),
            background: Rgb(self.background),
            named: self.named.map(Rgb),
        }
    }
}

/// What goes on in the host.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// That are connected.
    pub screens: usize,
    pub work: Work,
    /// Whether other machines can connect; `None` where that is not offered.
    pub sharing: Option<Sharing>,
}

/// What the app is to do once the work is done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wish {
    pub purpose: Departure,
    /// The programs in shells that the user agreed to end ([`Running::id`]). Others are waited for.
    pub agreed: Vec<String>,
}

/// A program that runs in a shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    /// Of this one only, also among hosts.
    pub id: String,
    pub name: String,
}

/// What would be cut off if the host ended now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Work {
    /// Sessions that an agent works in, also if it waits for the user.
    pub agents: usize,
    /// Those of them where it waits for the user.
    pub waiting: usize,
    /// The names of the commands that run and end by themselves.
    pub runs: Vec<String>,
    /// The names of those that do not.
    pub stays: Vec<String>,
    /// The programs in each shell in which some run. They may never end, but can have what the user did
    /// not save.
    pub shells: Vec<Vec<Running>>,
    /// Something else goes on, such as a deletion.
    pub has_others: bool,
    /// Sessions that go on by themselves once a usage limit is reset. After a restart the user is
    /// asked about them, so those that a watch goes on with do not count.
    pub booked: usize,
    /// Some changes cannot be saved now, and would be lost.
    pub is_unsaved: bool,
}

impl Work {
    /// Whether there is something that ends by itself or once the user answered.
    #[must_use]
    pub fn goes_on(&self) -> bool {
        self.agents > 0 || !self.runs.is_empty() || self.has_others
    }

    /// Whether something runs that would be cut off, also if it may never end.
    #[must_use]
    pub fn has_running(&self) -> bool {
        self.goes_on() || !self.shells.is_empty()
    }

    /// The IDs of the programs in shells.
    #[must_use]
    pub fn programs(&self) -> Vec<String> {
        let all = self.shells.iter().flatten();
        all.map(|program| program.id.clone()).collect()
    }

    /// The names of the programs, together for each shell.
    #[must_use]
    pub fn in_shells(&self) -> Vec<String> {
        let names = |programs: &Vec<Running>| {
            let names: Vec<&str> = programs.iter().map(|program| &*program.name).collect();
            names.join(", ")
        };
        self.shells.iter().map(names).collect()
    }

    /// Whether the user is to agree before it is cut off.
    #[must_use]
    pub fn needs_consent(&self) -> bool {
        self.has_running() || self.is_unsaved
    }
}

impl Sent for FromScreen {
    fn way(&self) -> Way {
        match self {
            Self::Ping => Way::First,
            Self::Shell { .. } => Way::Beside,
            // The host lets go of the connection then.
            Self::Leave | Self::Bye => Way::Last,
            _ => Way::InOrder,
        }
    }

    fn opens(&self) -> bool {
        matches!(self, Self::Hello { .. })
    }
}

impl<S> Sent for ToScreen<S> {
    fn way(&self) -> Way {
        match self {
            Self::Pong => Way::First,
            Self::Shell { .. } => Way::Beside,
            _ => Way::InOrder,
        }
    }

    fn opens(&self) -> bool {
        matches!(self, Self::Welcome { .. })
    }
}

/// What a part of the screen shows from now on, without what it has already.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "part", rename_all = "camelCase")]
pub enum Snapshot {
    Sidebar { body: Box<SidebarSnapshot> },
    Chat { body: Box<ChatSnapshot> },
    Changes { body: ChangesSnapshot },
    Terminal { body: TerminalSnapshot },
    Errands { body: ErrandsSnapshot },
    Settings { body: SettingsSnapshot },
}

/// A [`Snapshot`] as a screen gets it: `body` goes on to the part as it is.
#[derive(Debug, Clone, Deserialize)]
pub struct Shown {
    pub part: Part,
    pub body: Box<RawValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    Sidebar,
    Chat,
    Changes,
    Terminal,
    Errands,
    Settings,
}

/// How the user has a screen before them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sight {
    /// Its app is in front.
    pub is_active: bool,
    /// So is the app, and the user can see the window.
    pub in_view: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    /// A new one takes the place of the last with the same.
    pub id: String,
    pub title: String,
    pub project: String,
    pub text: String,
    pub has_sound: bool,
}

/// What a dialog shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Question {
    /// Something that the user has to know.
    Notice { title: String, message: String },
    /// Whether to go on with something irreversible.
    Confirm {
        title: String,
        message: String,
        button: String,
    },
    /// What to do about something that wrote `output`. The first choice is a safe one.
    Choose {
        title: String,
        message: String,
        output: String,
        choices: Vec<Choice>,
    },
    /// A time from `first` on, in seconds since 1970.
    Time {
        title: String,
        button: String,
        first: i64,
        suggested: i64,
    },
    /// A line of text, which is `text` at first.
    Text {
        title: String,
        message: String,
        label: String,
        text: String,
        button: String,
    },
    /// Files and folders to attach.
    Files,
    /// The folder of a project.
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Choice {
    Safe {
        label: String,
    },
    /// A safe one that Esc and ⌘. stand for. Without it they do nothing.
    Cancel {
        label: String,
    },
    Destructive {
        label: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Answer {
    /// Also when there was nothing to decide.
    Cancelled,
    Confirmed,
    /// The position of the choice.
    Chosen {
        index: usize,
    },
    /// Seconds since 1970.
    Time {
        seconds: i64,
    },
    Text {
        text: String,
    },
    Paths {
        paths: Vec<String>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is about another menu item"
)]
pub struct Menus {
    pub work: Work,
    /// The host goes on without the window.
    pub is_shared: bool,
    pub has_projects: bool,
    pub shows_schedules: bool,
    /// Another session than the selected one waits for the user.
    pub others_wait: bool,
    /// The sidebar shows another session than the selected one.
    pub has_beside: bool,
    pub selected: Option<Selected>,
}

/// The selected session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is about another menu item"
)]
pub struct Selected {
    pub session: String,
    pub project: String,
    /// Something was said that a text can be looked for in.
    pub can_find: bool,
    pub is_working: bool,
    /// The user stopped it, and it has not ended.
    pub is_stopping: bool,
    pub can_force_stop: bool,
    pub has_queue_on_hold: bool,
    /// It goes on only after the usage limit is reset.
    pub queue_awaits_reset: bool,
    /// It goes on by itself after the usage limit, unless the user says that it is not to.
    pub is_booked: bool,
    /// How it can go on after the usage limit.
    pub limit_offer: Option<LimitOffer>,
    /// The agent can try to go on before the usage limit is reset.
    pub can_try: bool,
    /// The app ended while the agent worked, and it can go on.
    pub can_continue: bool,
    /// The errand of the last worker that works in it.
    pub worker: Option<String>,
    pub asks_to_go_on: bool,
    /// Only a new conversation can go on.
    pub is_lost: bool,
    /// The last time it started over can be undone.
    pub can_undo: bool,
    /// Those of its project.
    pub operations: Vec<Operation>,
    pub can_run: bool,
    /// The runs that can be stopped.
    pub runs: Vec<String>,
    /// Neither is it being deleted, nor does it start over just now.
    pub can_delete: bool,
    pub can_mark_unread: bool,
    pub is_archived: bool,
    pub can_archive: bool,
    /// Commands run there, which archiving it stops.
    pub archive_stops: bool,
    pub can_rename: bool,
    /// It has a folder to copy the path of.
    pub has_folder: bool,
    /// The Finder of this screen's Mac can show it.
    pub can_reveal: bool,
    pub is_snoozed: bool,
    pub can_snooze: bool,
    pub is_watched: bool,
    pub can_watch: bool,
    pub pushes_itself: bool,
    pub can_resume_watch: bool,
    pub can_retry_watch: bool,
    /// Its branch has a pull request, open or not.
    pub has_pull: bool,
    /// What can be done about its branch now.
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    pub id: String,
    pub name: String,
}

#[cfg(test)]
mod tests {
    use redshift_vt::{Key, KeyAction, Modifiers, MouseAction, MouseButton, OptionKey};

    use super::*;
    use redshift_os::sha256;
    use redshift_shape::description;

    /// What the types looked like with [`PROTOCOL`].
    const SHAPE: (u32, &str) = (
        1,
        "363f839243734ef1131491f9b1a746385720b77636a94667596ee304e029977b",
    );

    /// The declarations in this file.
    fn declarations() -> &'static str {
        let source = include_str!("message.rs");
        &source[..source.find("#[cfg(test)]").expect("these tests")]
    }

    /// Without comments and layout.
    fn bare(source: &str) -> String {
        let lines = source.lines().map(str::trim);
        let lines = lines.filter(|line| !line.starts_with("//"));
        lines.flat_map(str::split_whitespace).collect()
    }

    /// Of the types that are not declared here.
    fn samples() -> String {
        let modifiers = Modifiers::default();
        let key = Input::Key {
            event: KeyEvent {
                key: Key::A,
                action: KeyAction::Press,
                modifiers,
                text: "a".into(),
                alone: Some('a'),
                option: OptionKey::Types,
            },
        };
        let mouse = Input::Mouse {
            event: MouseEvent {
                action: MouseAction::Press,
                button: Some(MouseButton::Left),
                modifiers,
                at: (0.5, 0.5),
            },
        };
        serde_json::to_string(&[
            key,
            mouse,
            Input::Edit {
                edit: Edit::WordLeft,
            },
        ])
        .unwrap()
    }

    /// The host lets go of the connection with these, so they wait for what goes beside too.
    #[test]
    fn what_ends_the_connection_goes_last() {
        let write = FromScreen::Write {
            session: "a".into(),
            writing: Writing::Comment { comment: None },
            revision: Revision::new(Vec::new()),
        };
        let shell = FromScreen::Shell {
            shell: "s".into(),
            what: ToShell::Watch,
        };
        for (message, way) in [
            (FromScreen::Bye, Way::Last),
            (FromScreen::Leave, Way::Last),
            (write, Way::InOrder),
            (FromScreen::Hold, Way::InOrder),
            (FromScreen::Ping, Way::First),
            (shell, Way::Beside),
        ] {
            assert_eq!(message.way(), way, "{message:?}");
        }
    }

    /// Apps and hosts of any version have to understand these.
    #[test]
    fn what_other_versions_read_stays_as_it_is() {
        let hello = FromScreen::Hello {
            protocol: 7,
            version: "1.2.3".into(),
            language: "ja".into(),
            key: "k".into(),
        };
        let from_screen = [
            (
                hello,
                r#"{"hello":{"protocol":7,"version":"1.2.3","language":"ja","key":"k"}}"#,
            ),
            (FromScreen::Bye, r#""bye""#),
        ];
        for (message, json) in from_screen {
            assert_eq!(serde_json::to_string(&message).unwrap(), json);
            assert_eq!(serde_json::from_str::<FromScreen>(json).unwrap(), message);
        }
        let welcome = ToScreen::<()>::Welcome {
            protocol: 7,
            version: "1.2.3".into(),
            working: 2,
        };
        let greet = ToScreen::Greet { key: "k".into() };
        let to_screen = [
            (greet, r#"{"greet":{"key":"k"}}"#),
            (
                welcome,
                r#"{"welcome":{"protocol":7,"version":"1.2.3","working":2}}"#,
            ),
            (ToScreen::Ended, r#""ended""#),
        ];
        for (message, json) in to_screen {
            assert_eq!(serde_json::to_string(&message).unwrap(), json);
            assert_eq!(serde_json::from_str::<ToScreen<()>>(json).unwrap(), message);
        }
    }

    #[test]
    fn what_shells_write_goes_as_it_is() {
        let bytes = Bytes((0..=u8::MAX).collect());
        let json = serde_json::to_string(&bytes).unwrap();
        assert!(json.starts_with(r#""AAECAwQF"#), "{json}");
        assert_eq!(serde_json::from_str::<Bytes>(&json).unwrap(), bytes);
        assert!(serde_json::from_str::<Bytes>(r#""?""#).is_err());
    }

    #[test]
    fn what_the_user_does_arrives_as_it_was() {
        let text = Input::Text {
            number: 1,
            text: Typed("a\n\u{1b}漢".into()),
            is_pasted: true,
        };
        let json = serde_json::to_string(&text).unwrap();
        assert_eq!(serde_json::from_str::<Input>(&json).unwrap(), text);
        let samples = serde_json::from_str::<Vec<Input>>(&samples()).unwrap();
        assert_eq!(samples.len(), 3);
        // Also the largest, if it only has what JSON writes longer.
        let largest = Typed("\u{1}".repeat(Typed::MOST));
        assert!(largest.fits() && !Typed("x".repeat(Typed::MOST + 1)).fits());
        let length = serde_json::to_string(&largest).unwrap().len();
        assert!(length + 1024 < crate::envelope::FROM_SCREEN);
        assert!(serde_json::from_str::<Typed>(r#""/w==""#).is_err());
    }

    #[test]
    fn another_shape_has_another_protocol() {
        let contract = description(PROTOCOL, &crate::contract::declared());
        let declared = [contract, bare(declarations()), samples()];
        let shape = sha256(declared.concat().as_bytes());
        assert_eq!(
            SHAPE,
            (PROTOCOL, shape.as_str()),
            "raise PROTOCOL, unless it was since the last release, and note the shape"
        );
    }
}
