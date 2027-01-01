// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a screen and the host say to each other, in envelopes ([`crate::envelope`]). What the
//! user does and sees is in [`crate::contract`]. All of it is described in `protocol.json`.

use std::fmt;
use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use redshift_core::id::new_id;
use redshift_os::sha256;
use redshift_shape::{Body, Declared, Kind, Shape};
use redshift_vt::{CellSize, Colors, Edit, KeyEvent, MouseEvent, Rgb, Scheme, Size};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;

use crate::contract::{
    Action, AgentMode, BotAgentItem, BotEntry, BotSaved, BotSheet, ChangesSnapshot, ChatSnapshot,
    CommandSheet, DelegationChoice, Departure, EffortItem, ErrandsSnapshot, IconsSnapshot,
    LimitOffer, MemorySheet, ModelItem, PullSnapshot, PutAwayNotice, ScheduleHistory, ScheduleList,
    ScheduleSheet, SessionItem, SessionPlace, SettingsSnapshot, Sharing, SidePanel, SidebarGroup,
    SidebarPlace, Step, TerminalSnapshot, Writing,
};
use crate::envelope::HEADS;
use crate::link::{Sent, Way};

/// Goes up when something in `protocol.json` goes away, or is needed or meant in another way, and when
/// pieces begin in another way.
/// `Greet`, `Hello`, `Welcome`, `Bye` and `Ended` are read whatever it is, so they stay as they are.
pub const PROTOCOL: u32 = 1;
/// The oldest that is still understood.
const ACCEPTS: u32 = 1;

redshift_shape::contract! {
    structs {
        /// What a build can say and hear. Two of them compare it before anything else.
        #[derive(Eq)]
        struct Speaks {
            /// The newest [`PROTOCOL`] that it knows, and the oldest.
            protocol: u32,
            accepts: u32,
            /// The hash of `protocol.json` and of how pieces begin.
            shape: String,
            /// Names of what was added without another number, for what the other side has to know of
            /// before it uses that.
            abilities: Vec<String>,
        }

        /// The name that a screen gives to how a field is from now on.
        #[derive(Eq)]
        struct Revision {
            /// Random.
            id: String,
            /// The revisions that it comes from, the last one at last: the one that the host is known to
            /// have, and those sent since. If the field has none of them now, both texts are kept.
            after: Vec<String>,
        }

        /// The size of a terminal in cells, and that of a cell in pixels.
        #[derive(Copy, Eq)]
        struct Grid {
            columns: u16,
            rows: u16,
            cell_width: u32,
            cell_height: u32,
        }

        /// The colors are red, green and blue, and those of [`Colors`].
        #[derive(Eq)]
        struct Fit {
            grid: Grid,
            is_dark: bool,
            foreground: [u8; 3],
            background: [u8; 3],
            named: [[u8; 3]; 16],
        }

        /// Of a text that is looked for in a shell.
        #[derive(Eq)]
        struct Found {
            /// What was looked for.
            text: String,
            total: u32,
            /// Where the user is. `None` if there is nothing.
            at: Option<FoundAt>,
            /// The user asked to be taken there.
            goes: bool,
        }

        #[derive(Eq)]
        struct FoundAt {
            /// Counts all from 1.
            number: u32,
            /// The rows that are below the one where it begins.
            below: u64,
            column: u16,
        }

        /// What goes on in the host.
        #[derive(Default)]
        struct Report {
            /// That are connected.
            screens: usize,
            work: Work,
            /// Whether other machines can connect; `None` where that is not offered.
            sharing: Option<Sharing>,
        }

        /// What the app is to do once the work is done.
        struct Wish {
            purpose: Departure,
            /// The programs in shells that the user agreed to end ([`Running::id`]). Others are waited for.
            agreed: Vec<String>,
        }

        /// A program that runs in a shell.
        #[derive(Eq)]
        struct Running {
            /// Of this one only, also among hosts.
            id: String,
            name: String,
        }

        /// What would be cut off if the host ended now.
        #[derive(Default, Eq)]
        struct Work {
            /// Sessions that an agent works in, also if it waits for the user.
            agents: usize,
            /// Those of them where it waits for the user.
            waiting: usize,
            /// The names of the commands that run and end by themselves.
            runs: Vec<String>,
            /// The names of those that do not.
            stays: Vec<String>,
            /// The programs in each shell in which some run. They may never end, but can have what the user did
            /// not save.
            shells: Vec<Vec<Running>>,
            /// Something else goes on, such as a deletion.
            has_others: bool,
            /// Sessions that go on by themselves once a usage limit is reset. After a restart the user is
            /// asked about them, so those that a watch goes on with do not count.
            booked: usize,
            /// Some changes cannot be saved now, and would be lost.
            is_unsaved: bool,
        }

        /// What the sidebar shows, not yet in lists: the screen makes those, as it may show those of
        /// other hosts with them ([`crate::contract::SidebarSnapshot`]).
        struct SidebarEntries {
            /// In no order that counts, but for those that are equal by all that [`SessionEntry`] has.
            sessions: Vec<SessionEntry>,
            /// Likewise.
            projects: Vec<ProjectEntry>,
            bots: Vec<BotEntry>,
            /// Where a project keeps its own, in its folder.
            bots_folder: String,
            /// The project new sessions go to.
            project: Option<String>,
            bot_sheet: Option<BotSheet>,
            bot_saved: Option<BotSaved>,
            /// For the editor of a bot.
            bot_agents: Vec<BotAgentItem>,
            /// The schedules take the place of all else there.
            place: SidebarPlace,
            /// Something keeps a schedule from running.
            schedule_trouble: bool,
            /// While they are shown.
            schedules: Option<ScheduleList>,
            schedule_sheet: Option<ScheduleSheet>,
            schedule_history: Option<ScheduleHistory>,
            /// These two come with the chat instead, where that shows them.
            memory: Option<MemorySheet>,
            commands: Option<CommandSheet>,
            selected: Option<String>,
        }

        /// A session, and where the sidebar lists it.
        struct SessionEntry {
            item: SessionItem,
            /// In the inbox.
            group: SidebarGroup,
            /// There the smaller comes first.
            rank: u32,
            /// Of the same rank the later comes first, in seconds since 1970, and before it those
            /// without a time.
            at: Option<i64>,
            /// When the user said something in it last. `None` if nobody did.
            used_at: Option<i64>,
        }

        struct ProjectEntry {
            id: String,
            name: String,
            monogram: String,
            /// That of [`crate::contract::IconImage`].
            icon: Option<String>,
            /// Abbreviated with a tilde.
            path: String,
            /// The later comes first, and those without a time at last.
            used_at: Option<i64>,
            /// How many of its sessions are not sent, as they are put away and
            /// [`FromScreen::Opened`] does not name them. One that is selected is sent all the same.
            unsent_inactive: u32,
            unsent_archived: u32,
            /// The same for the copy of the repository on another machine, with which it is shown as one.
            /// Nobody is shown it.
            same: Option<String>,
            /// Its worktrees are looked at before the user is asked whether to remove it, which takes long.
            checks_worktrees: bool,
            /// All of its sessions can be deleted.
            can_remove: bool,
            /// Its folder is not there, so the user can choose it again.
            is_missing: bool,
        }

        /// How the user has a screen before them.
        #[derive(Copy, Default, Eq)]
        struct Sight {
            /// Its app is in front.
            is_active: bool,
            /// So is the app, and the user can see the window.
            in_view: bool,
        }

        #[derive(Eq)]
        struct Notification {
            /// A new one takes the place of the last with the same.
            id: String,
            title: String,
            project: String,
            text: String,
            has_sound: bool,
            /// What it tells of: more than one kind if it stands for several. A screen on another machine
            /// gets those too that the user of this one turned off.
            kinds: Vec<NoticeKind>,
        }

        #[derive(Default)]
        struct Menus {
            work: Work,
            /// The host goes on without the window.
            is_shared: bool,
            projects: Vec<ProjectOption>,
            shows_schedules: bool,
            selected: Option<Selected>,
            agents: Vec<FoundAgent>,
            /// For some seconds after the user archived or snoozed something on this screen.
            put_away: Option<PutAwayNotice>,
        }

        /// An agent as the host found it, for a report of a problem.
        #[derive(Eq)]
        struct FoundAgent {
            name: String,
            /// `None` if it is not known.
            version: Option<String>,
            is_missing: bool,
        }

        /// The selected session.
        #[derive(Default)]
        struct Selected {
            session: String,
            project: String,
            /// Something was said that a text can be looked for in.
            can_find: bool,
            /// It works, and not only until it is deleted.
            is_working: bool,
            /// The user stopped it, and it has not ended.
            is_stopping: bool,
            can_force_stop: bool,
            has_queue_on_hold: bool,
            /// The first message that waits, if it can be said now without a word on what the agent asks.
            next_queued: Option<String>,
            /// It goes on only after the usage limit is reset.
            queue_awaits_reset: bool,
            /// It goes on by itself after the usage limit or asks whether to, and the user can say no.
            can_decline_resume: bool,
            /// How it can go on after the usage limit.
            limit_offer: Option<LimitOffer>,
            /// The agent can try to go on before the usage limit is reset.
            can_try: bool,
            /// The app ended while the agent worked, and it can go on.
            can_continue: bool,
            /// The last bot or worker there that can be stopped alone.
            errand: Option<ErrandToStop>,
            asks_to_go_on: bool,
            /// Only a new conversation can go on.
            is_lost: bool,
            /// The last time it started over can be undone.
            can_undo: bool,
            /// What is about to start over, which the user can leave.
            redo: Option<RedoKind>,
            /// Those of its project.
            operations: Vec<Named>,
            can_run: bool,
            /// The runs that can be stopped.
            runs: Vec<String>,
            /// Those that can run again, the last one first.
            runs_again: Vec<Named>,
            /// Those whose output can go into the message, the last one first.
            runs_to_quote: Vec<Named>,
            /// What bots and workers were asked, the last one first.
            errands: Vec<Named>,
            /// Neither is it being deleted, nor does it start over just now.
            can_delete: bool,
            can_mark_unread: bool,
            is_archived: bool,
            can_archive: bool,
            /// Commands run there, which archiving it stops.
            archive_stops: bool,
            can_rename: bool,
            /// It has a folder to copy the path of.
            has_folder: bool,
            /// The Finder of this screen's Mac can show it.
            can_reveal: bool,
            is_snoozed: bool,
            can_snooze: bool,
            is_watched: bool,
            can_watch: bool,
            /// The chat asks whether to watch its pull request.
            offers_watch: bool,
            pushes_itself: bool,
            can_resume_watch: bool,
            can_retry_watch: bool,
            /// Its branch has a pull request, open or not.
            has_pull: bool,
            /// Its pull request that was merged, for which the chat offers to archive it.
            merged: Option<u32>,
            /// What can be done about its branch now.
            steps: Vec<Step>,
            /// Its bot, while that is there and can be read.
            bot: Option<SelectedBot>,
            setup: Option<Setup>,
        }

        /// How the agent of a session works, and what else the user can choose.
        struct Setup {
            /// The ID of the agent.
            agent: String,
            agents: Vec<AgentOption>,
            /// This version knows the agent, so the conversation can go on.
            can_go_on: bool,
            /// `None` is the default.
            model: Option<String>,
            /// Empty until they are known.
            models: Vec<ModelItem>,
            /// `None` is the default.
            effort: Option<String>,
            /// Those that the model has.
            efforts: Vec<EffortItem>,
            mode: AgentMode,
            modes: Vec<AgentMode>,
            /// `None` if the agent cannot leave work to workers.
            delegation: Option<DelegationChoice>,
            can_choose_delegation: bool,
            place: SessionPlace,
            can_choose_place: bool,
        }

        struct AgentOption {
            id: String,
            name: String,
            can_be_chosen: bool,
        }

        #[derive(Eq)]
        struct SelectedBot {
            /// `None` for one of the user's own.
            project: Option<String>,
            bot: String,
        }

        #[derive(Eq)]
        struct ErrandToStop {
            id: String,
            /// Also for a worker that is a bot.
            is_worker: bool,
        }

        #[derive(Eq)]
        struct Named {
            id: String,
            name: String,
        }

        struct ProjectOption {
            id: String,
            name: String,
            path: String,
            /// Neither is it going already, nor are its worktrees being looked at for that.
            can_be_removed: bool,
        }
    }

    enums {
        /// What a screen has for a shell.
        enum ToShell {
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
            /// To be told of the places where `text` is, with [`Display::Found`] now and whenever that
            /// is another. It begins with the last one that is no less than `below` rows above the last
            /// row. Without a text it ends.
            Find {
                text: String,
                below: u64,
            },
            /// Goes to the next place, or to the one before.
            FindBeside {
                forward: bool,
            },
        }

        #[derive(Eq)]
        enum FromShell {
            /// To be answered with [`ToShell::Ack`]. The number is higher than all before.
            Display { number: u64, what: Display },
            /// Answers [`ToShell::Fit`] with this number. If it changed the size, [`Display`] tells of that,
            /// and that can come later.
            Fitted { number: u64, is_done: bool },
            /// What came of [`ToShell::Input`].
            Input { outcome: Outcome },
        }

        /// What the user does in a shell. The host knows what the program there is to read of it.
        enum Input {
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
        #[derive(Eq)]
        enum Outcome {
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

        /// What a shell shows, one after the other.
        #[derive(Eq)]
        enum Display {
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
            /// What there is of [`ToShell::Find`] in what was told before this, with the history that
            /// [`Self::Whole`] may have left out.
            Found { found: Found },
        }

        /// What a part of the screen shows from now on, without what it has already.
        enum Snapshot {
            Icons { body: IconsSnapshot },
            Sidebar { body: Box<SidebarEntries> },
            Chat { body: Box<ChatSnapshot> },
            Changes { body: ChangesSnapshot },
            Terminal { body: TerminalSnapshot },
            Errands { body: ErrandsSnapshot },
            Pull { body: Box<PullSnapshot> },
            Settings { body: SettingsSnapshot },
        }

        /// Why an action is not done. The words are up to the screen, which takes a reason that only a
        /// later version knows for the most general one.
        #[derive(Copy, Eq)]
        enum Refusal else Busy {
            /// The host does not know the action.
            Unknown,
            /// What it is about is not there any more, which the screen shows by itself.
            Gone,
            /// It can only be done on the machine that the host runs on.
            Elsewhere,
            /// The screen had not shown yet what it answers.
            NotShown,
            /// There is no such file, or it is a folder or the like.
            NoFile,
            /// The file is not in the folder of the session.
            Outside,
            /// It cannot be done now.
            #[serde(other)]
            Busy,
        }

        /// What the user can turn the notifications of on and off.
        #[derive(Copy, Eq)]
        enum NoticeKind else Unknown {
            /// Something waits for the user.
            Answer,
            Done,
            Failure,
            /// Never sent.
            #[serde(other)]
            Unknown,
        }

        /// How the user gets to see what is in a file.
        #[derive(Eq)]
        enum Showing {
            /// As the text it consists of, whatever its name says.
            Text,
            /// As macOS shows a file with this extension, which is empty for none.
            Preview {
                extension: String,
                /// The user chose the file. So it is shown where it is if it is a folder or too large to be
                /// copied.
                is_chosen: bool,
            },
        }

        /// What a dialog shows.
        #[derive(Eq)]
        enum Question else Unknown {
            /// Something that the user has to know.
            Notice { title: String, message: String },
            /// Whether to go on with something irreversible.
            Confirm {
                title: String,
                message: String,
                button: String,
            },
            /// What to do about `output`, which something wrote or the user is about to send. The first
            /// choice is a safe one.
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
            Folder { message: String, button: String },
            /// Never sent.
            #[serde(other)]
            Unknown,
        }

        #[derive(Eq)]
        enum Choice {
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

        #[derive(Eq)]
        enum Answer {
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

        /// The projects whose sessions are sent also if they are put away.
        #[derive(Eq)]
        enum Listed {
            All,
            Of { projects: Vec<String> },
        }
    }

    messages {
        enum FromScreen {
            /// Goes first, once the host has greeted.
            Hello {
                speaks: Speaks,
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
            /// Goes before `Hello` too: the last [`ToScreen::Sheets`], for a host that does not know the screen.
            Reopen {
                kept: String,
            },
            Act {
                /// Goes up with every action on the connection, for [`ToScreen::Refused`].
                number: u32,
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
                /// Another than it had.
                number: u32,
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
            /// Whether the window shows a session of this host, and not one of another. Until this comes on
            /// a connection it does not. Then the user sees nothing of the selected session, and only the
            /// icons, the sidebar, the menus and the settings are sent.
            Front {
                is_front: bool,
            },
            /// Which lists of what is put away show in the sidebar. Until this comes none does.
            Opened {
                inactive: Listed,
                archived: Listed,
            },
            /// Where the user goes on to, or that there is nothing. It answers a sidebar without a selected
            /// session, which comes when that was archived or deleted, or with a new connection. Until then
            /// nothing else is sent of what the window shows of a session.
            GoOnTo {
                session: Option<String>,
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
            /// Answers [`ToScreen::Ping`].
            Pong,
            /// For a small picture of an image that goes with a message of the session. Always answered with
            /// [`ToScreen::Picture`].
            AskPicture {
                session: String,
                path: String,
            },
            /// Bytes of what [`Action::Bring`] told of, from `at` on and in order. There are `of` in all.
            Portion {
                id: String,
                at: u64,
                of: u64,
                data: Bytes,
            },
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

        /// `S` is a snapshot as each side has it.
        enum ToScreen<S = Snapshot> {
            /// Goes first. Only who hears this can say the `key`, so nothing is taken that was sent before.
            Greet {
                key: String,
            },
            /// Answers `Hello`. If the two do not [understand each other](Speaks::understands), nothing follows.
            Welcome {
                speaks: Speaks,
                version: String,
                /// Sessions that an agent works in.
                working: usize,
                /// What the user calls the machine, for an app on another one.
                machine: Option<String>,
                /// Random, and other on each machine: an app finds out with it that two addresses are of one
                /// host. Nobody is shown it.
                host: Option<String>,
                /// What its clock shows, in seconds since 1970.
                now: Option<i64>,
            },
            /// With this the app gets its screen back if the connection breaks off, once and for a while. It
            /// is a secret of the two.
            Ticket {
                ticket: String,
            },
            /// The sheets that are open and can be edited, each as it was opened. Only a host reads this: with
            /// it the next one goes on with them, and what the user typed there can be saved.
            Sheets {
                kept: Option<String>,
            },
            /// Another screen is open already, that of the process `app`. Nothing follows.
            Taken {
                app: i32,
            },
            /// The user opened the app once more.
            ComeForward,
            /// Answers [`FromScreen::Ping`].
            Pong,
            /// Whether the other machine can still be reached. Its link answers, so this says nothing of
            /// the app there.
            Ping,
            /// Answers [`FromScreen::AskPicture`]: a PNG or JPEG, or `None` if there is none to show.
            Picture {
                path: String,
                data: Option<Bytes>,
            },
            /// Nothing more is needed of what [`Action::Bring`] told of: it goes with the message, or the
            /// snapshot tells why it does not.
            Brought {
                id: String,
            },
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
            /// What is in a file, in a window that only shows it. `title` is for that window.
            ShowFile {
                path: String,
                title: String,
                how: Showing,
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
            /// The action with that number is not done.
            Refused {
                number: u32,
                why: Refusal,
            },
            /// The action with that number began this session, or took one that nothing was said in yet.
            /// It may come long after the action.
            Began {
                number: u32,
                session: String,
            },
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
    }

    names {
        /// What is started over: the conversation from a message on, or the last time that was done.
        enum RedoKind {
            Message,
            Undo,
        }

        /// Why the program does not get what the user typed or pasted.
        enum Loss {
            /// It has not read what came before.
            NotRead,
            /// The text does not [fit](Typed::fits).
            TooLong,
            /// Too much came while the user was asked about a text.
            Asking,
            /// Another program has the screen since the user was asked.
            Changed,
        }
    }
}

/// All types that a screen and the host say something with.
#[must_use]
pub fn all_declared() -> Vec<Declared> {
    let written = [("Typed", "UTF-8 in Base64"), ("Bytes", "bytes in Base64")];
    let written = written.map(|(name, how)| Declared {
        name,
        body: Body::Written(how),
    });
    [
        declared(),
        crate::contract::declared(),
        redshift_vt::declared(),
        written.into(),
    ]
    .concat()
}

impl Speaks {
    /// Of this build.
    #[must_use]
    pub fn own() -> Self {
        static SHAPE: LazyLock<String> =
            LazyLock::new(|| sha256(&[&include_bytes!("../protocol.json")[..], &HEADS].concat()));
        Self {
            protocol: PROTOCOL,
            accepts: ACCEPTS,
            shape: SHAPE.clone(),
            abilities: Vec::new(),
        }
    }

    /// Whether there is a protocol that both know. With one number the shape has to be the same too,
    /// as it changes without another number until the first release.
    #[must_use]
    pub fn understands(&self, other: &Self) -> bool {
        let newest = self.protocol.min(other.protocol);
        newest >= self.accepts.max(other.accepts)
            && (self.protocol != other.protocol || self.shape == other.shape)
    }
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

impl Revision {
    #[must_use]
    pub fn new(after: Vec<String>) -> Self {
        Self {
            id: new_id(),
            after,
        }
    }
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

impl Shape for Typed {
    fn kind() -> Kind {
        Kind::Named("Typed")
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

/// In Base64.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bytes(pub Vec<u8>);

impl Shape for Bytes {
    fn kind() -> Kind {
        Kind::Named("Bytes")
    }
}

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
    type Answer = ToScreen;

    fn way(&self) -> Way {
        match self {
            Self::Ping | Self::Pong => Way::First,
            Self::Shell { .. } => Way::Beside,
            Self::Portion { .. } => Way::Bulk,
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
    type Answer = FromScreen;

    fn answer(&self) -> Option<FromScreen> {
        matches!(self, Self::Ping).then_some(FromScreen::Pong)
    }

    fn way(&self) -> Way {
        match self {
            Self::Ping | Self::Pong => Way::First,
            Self::Shell { .. } => Way::Beside,
            Self::Picture { .. } => Way::Bulk,
            _ => Way::InOrder,
        }
    }

    fn opens(&self) -> bool {
        matches!(self, Self::Welcome { .. })
    }
}

/// A [`Snapshot`] as a screen gets it: `body` goes on to the part as it is.
#[derive(Debug, Clone, Deserialize)]
pub struct Shown {
    #[serde(rename = "type")]
    pub part: Part,
    pub body: Box<RawValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    /// Of projects, for all the others.
    Icons,
    Sidebar,
    Chat,
    Changes,
    Terminal,
    Errands,
    Pull,
    Settings,
    /// Of a later version, and shown by nobody here.
    #[serde(other)]
    Unknown,
}

impl Refusal {
    /// For the log.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Gone => "gone",
            Self::Elsewhere => "elsewhere",
            Self::NotShown => "not shown",
            Self::NoFile => "no file",
            Self::Outside => "outside",
            Self::Busy => "busy",
        }
    }
}

#[cfg(test)]
mod tests {
    use redshift_shape::Readable as _;

    use super::*;

    /// The host lets go of the connection with these, so they wait for what goes beside too.
    #[test]
    fn what_ends_the_connection_goes_last() {
        let write = FromScreen::Write {
            session: "a".into(),
            writing: Writing::Again {
                redo: "r".into(),
                text: String::new(),
                mentions: Vec::new(),
            },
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
            (FromScreen::Pong, Way::First),
            (shell, Way::Beside),
        ] {
            assert_eq!(message.way(), way, "{message:?}");
        }
    }

    /// Another machine is asked by the host, and the main thread of the host by the app.
    #[test]
    fn only_the_question_of_the_host_is_answered_by_the_link() {
        assert_eq!(ToScreen::<()>::Ping.answer(), Some(FromScreen::Pong));
        assert_eq!(ToScreen::<()>::Ping.way(), Way::First);
        assert_eq!(ToScreen::<()>::Pong.answer(), None);
        assert_eq!(FromScreen::Ping.answer(), None);
    }

    #[test]
    fn a_picture_goes_by_itself_and_the_question_in_order() {
        let (session, path) = ("a".to_owned(), "p".to_owned());
        let asks = FromScreen::AskPicture {
            session,
            path: path.clone(),
        };
        assert_eq!(asks.way(), Way::InOrder);
        assert!(!asks.is_by_user());
        let picture = ToScreen::<()>::Picture { path, data: None };
        assert_eq!(picture.way(), Way::Bulk);
    }

    /// Apps and hosts of any version have to understand these.
    #[test]
    fn what_other_versions_read_stays_as_it_is() {
        let speaks = Speaks {
            protocol: 7,
            accepts: 6,
            shape: "s".into(),
            abilities: vec!["a".into()],
        };
        let hello = FromScreen::Hello {
            speaks: speaks.clone(),
            version: "1.2.3".into(),
            language: "ja".into(),
            key: "k".into(),
        };
        let from_screen = [
            (
                hello,
                r#"{"type":"hello","speaks":{"protocol":7,"accepts":6,"shape":"s","abilities":["a"]},"version":"1.2.3","language":"ja","key":"k"}"#,
            ),
            (FromScreen::Bye, r#"{"type":"bye"}"#),
        ];
        for (message, json) in from_screen {
            assert_eq!(serde_json::to_string(&message).unwrap(), json);
            assert_eq!(FromScreen::read(json.as_bytes()).unwrap(), message);
        }
        let welcome = ToScreen::<()>::Welcome {
            speaks: speaks.clone(),
            version: "1.2.3".into(),
            working: 2,
            machine: None,
            host: None,
            now: None,
        };
        let greet = ToScreen::Greet { key: "k".into() };
        let to_screen = [
            (greet, r#"{"type":"greet","key":"k"}"#),
            (
                welcome,
                r#"{"type":"welcome","speaks":{"protocol":7,"accepts":6,"shape":"s","abilities":["a"]},"version":"1.2.3","working":2,"machine":null,"host":null,"now":null}"#,
            ),
            (ToScreen::Ended, r#"{"type":"ended"}"#),
        ];
        for (message, json) in to_screen {
            assert_eq!(serde_json::to_string(&message).unwrap(), json);
            assert_eq!(ToScreen::<()>::read(json.as_bytes()).unwrap(), message);
        }
    }

    #[test]
    fn two_builds_understand_each_other_if_they_share_a_protocol() {
        let speaks = |accepts, protocol, shape: &str| Speaks {
            protocol,
            accepts,
            shape: shape.into(),
            abilities: Vec::new(),
        };
        let own = speaks(2, 3, "a");
        for (other, expected) in [
            (speaks(2, 3, "a"), true),
            (speaks(3, 3, "a"), true),
            (speaks(3, 3, "b"), false),
            (speaks(1, 2, "b"), true),
            (speaks(3, 5, "b"), true),
            (speaks(1, 1, "a"), false),
            (speaks(4, 5, "a"), false),
        ] {
            assert_eq!(own.understands(&other), expected, "{other:?}");
            assert_eq!(other.understands(&own), expected, "{other:?}");
        }
        assert!(Speaks::own().understands(&Speaks::own()));
    }

    /// Also in another order than ours.
    #[test]
    fn a_snapshot_goes_on_as_it_came() {
        let body = r#"{ "b": 1.50, "a": [ "\u0041" ], "a": null }"#;
        for json in [
            format!(
                r#"{{"type":"show","number":7,"snapshots":[{{"type":"chat","body":{body}}}]}}"#
            ),
            format!(
                r#"{{"snapshots":[{{"body":{body},"type":"chat"}}],"number":7,"type":"show"}}"#
            ),
        ] {
            let ToScreen::Show { number, snapshots } =
                ToScreen::<Shown>::read(json.as_bytes()).unwrap()
            else {
                panic!("{json}");
            };
            assert_eq!((number, snapshots[0].part), (7, Part::Chat));
            assert_eq!(snapshots[0].body.get(), body);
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
        // Also the largest, if it only has what JSON writes longer.
        let largest = Typed("\u{1}".repeat(Typed::MOST));
        assert!(largest.fits() && !Typed("x".repeat(Typed::MOST + 1)).fits());
        let length = serde_json::to_string(&largest).unwrap().len();
        assert!(length + 1024 < crate::envelope::FROM_SCREEN);
        assert!(serde_json::from_str::<Typed>(r#""/w==""#).is_err());
    }
}
