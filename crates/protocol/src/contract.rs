// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Types passed between the host and the Swift UI, as JSON. Each type is declared once here; the
//! `contract!` macro also produces its Swift `Codable` declaration, which a test writes to
//! `crates/shell-macos/swift/UI/Generated/Contract.swift`.

#[cfg(test)]
use std::fmt::Write as _;

/// The Swift spelling of a contract field's type.
#[cfg(test)]
pub(crate) trait SwiftType {
    fn swift() -> String;
}

macro_rules! swift_primitive {
    ($($rust:ty => $swift:literal),* $(,)?) => {
        $(#[cfg(test)]
        impl SwiftType for $rust {
            fn swift() -> String { $swift.to_owned() }
        })*
    };
}

swift_primitive!(String => "String", bool => "Bool", u32 => "UInt32", u64 => "UInt64", i64 => "Int64", f64 => "Double");

#[cfg(test)]
impl<T: SwiftType> SwiftType for Vec<T> {
    fn swift() -> String {
        format!("[{}]", T::swift())
    }
}

#[cfg(test)]
impl<T: SwiftType> SwiftType for Option<T> {
    fn swift() -> String {
        format!("{}?", T::swift())
    }
}

/// `snake_case` or `PascalCase` to `lowerCamelCase`, as serde's `camelCase` spells it.
#[cfg(test)]
fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for (index, c) in name.chars().enumerate() {
        if c == '_' {
            upper = true;
        } else if index == 0 {
            out.extend(c.to_lowercase());
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
fn swift_struct(name: &str, fields: &[(&str, String)]) -> String {
    let mut out = format!("nonisolated public struct {name}: Codable, Hashable, Sendable {{\n");
    for (field, ty) in fields {
        let _ = writeln!(out, "    public var {}: {ty}", camel(field));
    }
    let parameters: Vec<String> = fields
        .iter()
        .map(|(field, ty)| format!("{}: {ty}", camel(field)))
        .collect();
    let _ = writeln!(out, "\n    public init({}) {{", parameters.join(", "));
    for (field, _) in fields {
        let field = camel(field);
        let _ = writeln!(out, "        self.{field} = {field}");
    }
    out += "    }\n}\n";
    out
}

/// A Swift enum with associated values, coded like serde's internally tagged enum
/// (`{"type": "variantName", "field": …}`).
#[cfg(test)]
fn swift_enum(name: &str, variants: &[(&str, Vec<(&str, String)>)]) -> String {
    let mut out = format!("nonisolated public enum {name}: Codable, Hashable, Sendable {{\n");
    for (variant, fields) in variants {
        let case = camel(variant);
        if fields.is_empty() {
            let _ = writeln!(out, "    case {case}");
        } else {
            let fields: Vec<String> = fields
                .iter()
                .map(|(field, ty)| format!("{}: {ty}", camel(field)))
                .collect();
            let _ = writeln!(out, "    case {case}({})", fields.join(", "));
        }
    }
    let mut keys: Vec<String> = variants
        .iter()
        .flat_map(|(_, fields)| fields.iter().map(|(field, _)| camel(field)))
        .collect();
    keys.sort();
    keys.dedup();
    keys.insert(0, "type".to_owned());
    let _ = writeln!(
        out,
        "\n    private enum CodingKeys: String, CodingKey {{\n        case {}\n    }}",
        keys.join(", ")
    );

    out += "\n    public init(from decoder: any Decoder) throws {\n";
    out += "        let container = try decoder.container(keyedBy: CodingKeys.self)\n";
    out += "        switch try container.decode(String.self, forKey: .type) {\n";
    for (variant, fields) in variants {
        let case = camel(variant);
        let _ = writeln!(out, "        case \"{case}\":");
        if fields.is_empty() {
            let _ = writeln!(out, "            self = .{case}");
        } else {
            let values: Vec<String> = fields
                .iter()
                .map(|(field, ty)| {
                    let key = camel(field);
                    match ty.strip_suffix('?') {
                        Some(inner) => format!(
                            "{key}: try container.decodeIfPresent({inner}.self, forKey: .{key})"
                        ),
                        None => format!("{key}: try container.decode({ty}.self, forKey: .{key})"),
                    }
                })
                .collect();
            let _ = writeln!(out, "            self = .{case}({})", values.join(", "));
        }
    }
    out += "        case let other:\n";
    out += "            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: \"unknown \\(other)\")\n";
    out += "        }\n    }\n";

    out += "\n    public func encode(to encoder: any Encoder) throws {\n";
    out += "        var container = encoder.container(keyedBy: CodingKeys.self)\n";
    out += "        switch self {\n";
    for (variant, fields) in variants {
        let case = camel(variant);
        if fields.is_empty() {
            let _ = writeln!(out, "        case .{case}:");
        } else {
            let bindings: Vec<String> = fields.iter().map(|(field, _)| camel(field)).collect();
            let _ = writeln!(out, "        case let .{case}({}):", bindings.join(", "));
        }
        let _ = writeln!(
            out,
            "            try container.encode(\"{case}\", forKey: .type)"
        );
        for (field, ty) in fields {
            let key = camel(field);
            let method = if ty.ends_with('?') {
                "encodeIfPresent"
            } else {
                "encode"
            };
            let _ = writeln!(
                out,
                "            try container.{method}({key}, forKey: .{key})"
            );
        }
    }
    out += "        }\n    }\n}\n";
    out
}

macro_rules! contract {
    (
        structs { $( $(#[$smeta:meta])* struct $name:ident { $( $(#[$fmeta:meta])* $field:ident : $ty:ty ),* $(,)? } )* }
        enums { $( $(#[$emeta:meta])* enum $ename:ident { $( $(#[$vmeta:meta])* $variant:ident $( { $( $vfield:ident : $vty:ty ),* $(,)? } )? ),* $(,)? } )* }
    ) => {
        $(
            #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            $(#[$smeta])*
            pub struct $name { $( $(#[$fmeta])* pub $field: $ty, )* }

            #[cfg(test)]
            impl SwiftType for $name {
                fn swift() -> String { stringify!($name).to_owned() }
            }
        )*
        $(
            #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
            #[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
            $(#[$emeta])*
            pub enum $ename { $( $(#[$vmeta])* $variant $( { $( $vfield: $vty ),* } )?, )* }

            #[cfg(test)]
            impl SwiftType for $ename {
                fn swift() -> String { stringify!($ename).to_owned() }
            }
        )*

        /// The Swift declarations of every contract type.
        #[cfg(test)]
        pub(crate) fn swift_source() -> String {
            let mut out = String::from(concat!(
                "// This Source Code Form is subject to the terms of the Mozilla Public\n",
                "// License, v. 2.0. If a copy of the MPL was not distributed with this\n",
                "// file, You can obtain one at https://mozilla.org/MPL/2.0/.\n\n",
                "// Generated from crates/protocol/src/contract.rs by `cargo test`; do not edit.\n\n",
                "import Foundation\n",
            ));
            $(
                out += "\n";
                out += &swift_struct(stringify!($name), &[ $( (stringify!($field), <$ty as SwiftType>::swift()) ),* ]);
            )*
            $(
                out += "\n";
                out += &swift_enum(stringify!($ename), &[ $( (stringify!($variant), vec![ $( $( (stringify!($vfield), <$vty as SwiftType>::swift()) ),* )? ]) ),* ]);
            )*
            out
        }
    };
}

contract! {
    structs {
    /// `id` is the name of its folder, `symbol` an SF Symbol.
    struct BotItem {
        id: String,
        name: String,
        symbol: String,
    }

    /// A bot that the user can point at in a message.
    struct PointedBot {
        bot: BotItem,
        /// It comes with the project's repository.
        of_project: bool,
    }

    /// Where a message has `@` and the name of a bot that the user chose.
    struct BotMention {
        /// UTF-16 units before it.
        at: u32,
        bot: PointedBot,
    }

    /// A bot to begin a session with.
    struct BotEntry {
        /// The project whose folder it is in; `None` for one of the user's own.
        project: Option<String>,
        bot: BotItem,
        description: String,
        /// Why it cannot be used.
        problem: Option<String>,
    }

    /// A bot that the user looks at.
    struct BotSheet {
        id: String,
        purpose: BotSheetPurpose,
        project: Option<String>,
        /// Tells what it says from any other content.
        mark: String,
        bot: BotItem,
        /// What its `SOUL.md` says after the name.
        body: String,
        /// Its folder, from the project's on.
        path: String,
        /// The files the user agrees to, by path in the folder, and which of them `text` is.
        files: Vec<String>,
        shown: u32,
        text: String,
    }

    /// What a bot remembers, for the user to edit.
    struct MemorySheet {
        id: String,
        bot: BotItem,
        /// Where it is, abbreviated with a tilde.
        path: String,
        /// The first has a line for each thing, the others what takes more.
        pages: Vec<MemoryPage>,
        /// Why it was not saved.
        problem: Option<String>,
    }

    struct MemoryPage {
        file: String,
        text: String,
    }

    /// What came of saving the bot in the editor `draft`.
    struct BotSaved {
        /// Tells it from an earlier one that came to the same.
        id: String,
        draft: String,
        problem: Option<String>,
    }

    struct SessionItem {
        id: String,
        /// Empty until the first message.
        title: String,
        status: SessionStatus,
        /// `None` if the row says nothing of the state.
        meaning: Option<StateMeaning>,
        can_archive: bool,
        can_snooze: bool,
        /// What the agent asks to do, while it waits.
        waiting_for: Option<String>,
        /// What the agent asks the user, while it waits.
        question: Option<String>,
        branch: Option<String>,
        /// Seconds since 1970.
        updated_at: f64,
        /// Seconds since 1970.
        snoozed_until: Option<f64>,
        /// `None` for the usual one, which goes without saying.
        agent: Option<String>,
        bot: Option<BotItem>,
        operation: Option<OperationMark>,
        /// How many workers work.
        workers: u32,
        archived: bool,
        /// Neither is it being deleted, nor does it start over just now.
        can_delete: bool,
        /// Commands run there, which archiving it stops.
        archive_stops: bool,
        can_rename: bool,
        /// It has a folder to copy the path of.
        has_folder: bool,
        /// The Finder of this screen's Mac can show it.
        can_reveal: bool,
    }

    /// What goes on in a session besides its agent.
    struct OperationMark {
        state: OperationMarkState,
        /// The names of the operations.
        names: String,
    }

    struct ProjectItem {
        id: String,
        name: String,
        monogram: String,
        /// Abbreviated with a tilde.
        path: String,
        expanded: bool,
        sessions: Vec<SessionItem>,
        /// Those where nothing happened for long, which are not in `sessions`.
        inactive: Vec<SessionItem>,
        inactive_expanded: bool,
        archived: Vec<SessionItem>,
        archive_expanded: bool,
        /// Its worktrees are looked at before the user is asked whether to remove it, which takes long.
        checks_worktrees: bool,
        /// All of its sessions can be deleted.
        can_remove: bool,
    }

    struct SidebarSnapshot {
        bots: Vec<BotEntry>,
        /// The project new sessions go to.
        project: Option<String>,
        bot_sheet: Option<BotSheet>,
        bot_saved: Option<BotSaved>,
        /// What is shown beside the rail.
        place: SidebarPlace,
        /// Something keeps a schedule from running.
        schedule_trouble: bool,
        /// While they are shown.
        schedules: Option<ScheduleList>,
        schedule_sheet: Option<ScheduleSheet>,
        projects: Vec<ProjectItem>,
        /// The sessions the user has something to do about, by ID; they are in `projects` too.
        attention: Vec<String>,
        selected: Option<String>,
    }

    /// An agent, or another program that Redshift relies on.
    struct ProgramItem {
        id: String,
        name: String,
        state: ProgramState,
        /// It cannot be used before the user did something.
        needs_setup: bool,
        version: Option<String>,
        /// The oldest version that can be used, if this one is older.
        needed: Option<String>,
        /// It is being looked at.
        is_checked: bool,
        /// What the user runs in a terminal before it can be used.
        steps: Vec<SetupStep>,
        /// The page with that.
        page: String,
    }

    struct SetupStep {
        kind: SetupKind,
        command: String,
    }

    struct SettingsSnapshot {
        agents: Vec<ProgramItem>,
        /// The command through which GitHub is asked.
        github: ProgramItem,
        /// What new sessions begin with.
        default_agent: String,
        default_mode: AgentMode,
        default_models: Vec<DefaultModel>,
        /// New watches push by themselves.
        auto_push: bool,
        /// Sessions go on by themselves after a usage limit.
        auto_resume: bool,
        /// Worktrees of archived sessions are deleted after a while.
        clears_worktrees: bool,
        /// The Mac does not go to sleep by itself while agents or commands work.
        keeps_awake: bool,
        /// In shells, Option is the Meta key.
        option_is_meta: bool,
        /// The agent whose steps are shown at once.
        guides: Option<String>,
        /// Of new sessions.
        delegation: DelegationChoice,
        /// Those that can have workers.
        worker_models: Vec<WorkerModel>,
        /// Whether other machines can connect; `None` where that is not offered.
        sharing: Option<Sharing>,
        notifications: NotificationSettings,
    }

    /// Which notifications the user gets.
    struct NotificationSettings {
        answers: bool,
        done: bool,
        failures: bool,
        /// They make a sound.
        sound: bool,
        /// There is one that can.
        can_sound: bool,
    }

    struct Sharing {
        on: bool,
        state: SharingState,
    }

    /// The model of an agent's new sessions, and how much it thinks. `None` leaves it to the agent.
    struct DefaultModel {
        agent: String,
        name: String,
        model: Option<String>,
        effort: Option<String>,
        /// The chosen model is not there any more, so new sessions begin without it.
        is_gone: bool,
        /// Empty until they are known.
        models: Vec<ModelItem>,
        /// How much the chosen model can think; empty if that is not known.
        efforts: Vec<EffortItem>,
    }

    /// The model of an agent's workers.
    struct WorkerModel {
        agent: String,
        name: String,
        /// `None` is that of their session.
        model: Option<String>,
        /// Empty until they are known.
        models: Vec<ModelItem>,
    }

    struct ModelItem {
        id: String,
        name: String,
    }

    struct EffortItem {
        id: String,
        name: String,
    }

    /// How far the session's work has come on its way to GitHub.
    struct PublishItem {
        uncommitted: u32,
        unpushed: u32,
        /// Those that make sense now, the next one first.
        steps: Vec<StepItem>,
        pushing: bool,
        pull: Option<PullItem>,
        /// Why nothing new is known of the pull request.
        trouble: Option<GithubTrouble>,
    }

    struct StepItem {
        step: Step,
        /// It can be taken now, not only once the agent is done.
        can_take: bool,
    }

    /// What keeps GitHub from being asked.
    struct GithubTrouble {
        kind: TroubleKind,
        /// What the user runs in a terminal about it.
        steps: Vec<SetupStep>,
        /// The page with that.
        page: String,
        /// What was said about it.
        said: Option<String>,
    }

    struct PullItem {
        number: u32,
        title: String,
        state: PullState,
        checks: ChecksState,
        conflicts: bool,
        meaning: StateMeaning,
    }

    /// How the watch over the session's pull request goes.
    struct WatchItem {
        pull: u32,
        on: bool,
        auto_push: bool,
        mark: WatchMark,
        /// What it does or waits for.
        state: String,
        /// Seconds since 1970.
        checked_at: Option<f64>,
        /// Why the last look had no answer.
        trouble: Option<GithubTrouble>,
        /// Why the app could not push by itself, in Git's words.
        push_problem: Option<String>,
        /// What the agent could not solve.
        given_up: Vec<String>,
        /// It is paused, and the user can have it go on.
        can_resume: bool,
        /// The user can have what was given up worked on again.
        can_retry: bool,
        /// Comments that the agent does not work on, because their authors cannot write to the
        /// repository.
        others: Vec<RemarkItem>,
        /// GitHub has more than was read.
        cut: bool,
    }

    struct RemarkItem {
        id: String,
        author: String,
        place: Option<String>,
        text: String,
    }

    struct SessionHeader {
        id: String,
        title: String,
        project: String,
        project_id: String,
        monogram: String,
        path: String,
        branch: Option<String>,
        place: SessionPlace,
        /// The session has not begun, so the user can still choose the place.
        can_choose_place: bool,
        /// The branch of a remote whose latest commit a new worktree begins at, such as
        /// `origin/main`. `None` if it begins at the current commit.
        latest_main: Option<String>,
        /// The name of the branch that the user chose for a new worktree to begin at instead.
        starts_at: Option<String>,
        agent: String,
        agent_id: String,
        /// Nothing was said yet, so the user can still choose the agent.
        can_choose_agent: bool,
        /// Why nothing can be said to the agent; `None` if it can.
        cannot_go_on: Option<String>,
        bot: Option<BotItem>,
        mode: AgentMode,
        /// Those to choose from.
        modes: Vec<AgentMode>,
        /// Accepting edits is only for the session's folder.
        edits_stay: bool,
        /// `None` if the agent cannot have workers.
        delegation: Option<DelegationChoice>,
        /// Nothing works, so the user can change that.
        can_choose_delegation: bool,
        /// `None` is the agent's default.
        model: Option<String>,
        models: Vec<ModelItem>,
        /// How much the agent thinks; `None` is its default.
        effort: Option<String>,
        /// Empty if that cannot be chosen, or is not known yet.
        efforts: Vec<EffortItem>,
        /// `None` when there is nothing to publish from.
        publish: Option<PublishItem>,
        watch: Option<WatchItem>,
        /// The open pull request that can be watched.
        can_watch: Option<u32>,
        /// The same, if the user was not asked about it yet.
        offers_watch: Option<u32>,
        archived: bool,
        /// Commands run there, which archiving it stops.
        archive_stops: bool,
        /// That its worktree was deleted, or why it was not.
        worktree_note: Option<String>,
        /// Seconds since 1970.
        snoozed_until: Option<f64>,
        /// The merged pull request that is a reason to archive the session.
        merged: Option<u32>,
        /// The first has a button of its own.
        operations: Vec<OperationItem>,
        /// Why none of them can run now.
        cannot_run: Option<String>,
        /// Names of the operations that are stopped before its files are taken back.
        stops: Vec<String>,
        /// `None` if that is not known.
        usage: Option<UsageItem>,
        limit: Option<LimitItem>,
        /// The agent has no record of the conversation, so only a new one can go on.
        is_lost: bool,
    }

    /// How much of the agent's allowance is used.
    struct UsageItem {
        /// The highest of those in `windows`; 1 is all of it.
        used: f64,
        windows: Vec<UsageWindow>,
        /// The names of the models that share it, if not all do.
        models: Option<String>,
        /// When the agent said so, in seconds since 1970.
        at: f64,
    }

    struct UsageWindow {
        span: UsageSpan,
        /// `None` if it was reset since.
        used: Option<f64>,
        /// Seconds since 1970.
        resets_at: Option<f64>,
    }

    /// The agent reached its usage limit.
    struct LimitItem {
        state: LimitState,
        /// When it goes on by itself, else when the limit is reset; in seconds since 1970.
        at: f64,
        /// It was reset.
        is_over: bool,
        /// How often it was told to go on and could not.
        refused: u32,
        /// The watch goes on by itself.
        for_watch: bool,
        /// How the user can have it go on, if it does not by itself.
        offer: Option<LimitOffer>,
        /// The agent can try to go on before the reset.
        can_try: bool,
        /// The user can say that it is not to go on by itself.
        can_cancel: bool,
    }

    struct OperationItem {
        id: String,
        name: String,
        command: String,
        /// The run that goes on.
        run: Option<String>,
        /// Its last run did, whether it goes on or not.
        has_failed: bool,
    }

    /// The commands of a project, for the user to edit.
    struct CommandSheet {
        id: String,
        project: String,
        setup: String,
        cleanup: String,
        operations: Vec<OperationDraft>,
        /// Why they were not saved.
        problem: Option<String>,
    }

    /// Bots that work by themselves.
    struct ScheduleList {
        /// The name of the bot, if only its schedules are listed.
        only_bot: Option<String>,
        items: Vec<ScheduleItem>,
        /// Those saved before could not be read.
        is_lost: bool,
    }

    /// A schedule to edit; a new one without `item`.
    struct ScheduleSheet {
        id: String,
        item: Option<ScheduleItem>,
        /// The project and the bot a new one is for at first. The bot is one of the user's own
        /// unless `is_of_project`.
        project: Option<String>,
        bot: Option<String>,
        is_of_project: bool,
        projects: Vec<ScheduleProject>,
        agents: Vec<ScheduleAgent>,
        default_agent: String,
        /// Why the last draft was not saved.
        refused: Option<ScheduleRefused>,
    }

    struct ScheduleItem {
        id: String,
        bot: BotItem,
        /// The bot comes with the project's repository.
        is_of_project: bool,
        project: String,
        /// `None` if the project is gone.
        project_name: Option<String>,
        instruction: String,
        trigger: ScheduleTrigger,
        agent: String,
        agent_name: String,
        model: Option<String>,
        effort: Option<String>,
        mode: AgentMode,
        on: bool,
        /// Seconds since 1970.
        next: Option<f64>,
        /// Its time has come, and it has not begun yet.
        is_owed: bool,
        /// Why it cannot run.
        problem: Option<String>,
        /// Its time has come, but its agent is at the usage limit until then, in seconds since 1970.
        limit_resets_at: Option<f64>,
        /// The user can agree to the bot's files.
        can_review: bool,
        /// The sessions it began that are still there.
        sessions: u32,
        /// They have too many worktrees.
        can_tidy: bool,
        /// These are looked at before the user is asked whether to delete the sessions, which takes long.
        checks_worktrees: bool,
        /// Its last run goes on.
        is_busy: bool,
        /// Newest first.
        runs: Vec<ScheduleRun>,
    }

    struct ScheduleRun {
        /// Seconds since 1970.
        at: f64,
        by_hand: bool,
        /// `None` if there is none any more.
        session: Option<String>,
        result: RunResult,
        meaning: StateMeaning,
        /// How often in a row it was skipped for the same reason.
        times: u32,
    }

    struct ScheduleProject {
        id: String,
        name: String,
        /// Why no bot can work there by itself.
        problem: Option<String>,
        bots: Vec<ScheduleBot>,
        /// The agents that would not work in the automatic mode there.
        refuses_auto: Vec<String>,
    }

    struct ScheduleBot {
        is_of_project: bool,
        bot: BotItem,
    }

    struct ScheduleAgent {
        id: String,
        name: String,
        /// What it needs before it can be used.
        problem: Option<String>,
        models: Vec<ModelItem>,
        efforts: Vec<ScheduleEfforts>,
        modes: Vec<AgentMode>,
        /// What a new schedule begins with.
        model: Option<String>,
        effort: Option<String>,
        mode: AgentMode,
    }

    /// How much an agent can think with a model; `None` is its default one.
    struct ScheduleEfforts {
        model: Option<String>,
        efforts: Vec<EffortItem>,
    }

    /// What the user wrote about a schedule; a new one without `schedule`.
    struct ScheduleDraft {
        id: String,
        schedule: Option<String>,
        bot: String,
        is_of_project: bool,
        project: String,
        instruction: String,
        trigger: ScheduleTrigger,
        agent: String,
        model: Option<String>,
        effort: Option<String>,
        mode: AgentMode,
    }

    struct ScheduleRefused {
        draft: String,
        problem: String,
    }

    struct OperationDraft {
        id: String,
        name: String,
        command: String,
        kind: OperationKind,
    }

    /// A comment that the user is writing; `id` is the one it changes.
    struct WrittenComment {
        id: Option<String>,
        path: String,
        side: LineSide,
        first: u32,
        last: u32,
        text: String,
    }

    struct RunItem {
        id: String,
        name: String,
        command: String,
        state: RunState,
        meaning: StateMeaning,
        /// How it ended, or why it did not start.
        result: Option<String>,
        /// Seconds since 1970.
        since: f64,
        /// Seconds it took.
        took: Option<f64>,
        /// Leads to servers on this Mac.
        addresses: Vec<String>,
        /// The end of its output can go into the message.
        can_quote: bool,
        can_run_again: bool,
        can_close: bool,
    }

    /// A shell that the user types into.
    struct ShellItem {
        id: String,
        /// Of the program in front, or else of the shell.
        name: String,
        stage: ShellStage,
        meaning: StateMeaning,
    }

    /// The tabs of the selected session, and the output if the one shown is a run. The screen keeps
    /// its lines of the same run up to number `from`; `lines` follow them.
    struct TerminalSnapshot {
        /// The sidebar is beside it.
        sidebar: bool,
        session: Option<String>,
        tabs: Vec<TabItem>,
        shown: Option<String>,
        /// Why no shell can be opened now.
        shell_obstacle: Option<String>,
        /// The number of the first line there is; those before are gone.
        first: u64,
        from: u64,
        lines: Vec<String>,
        /// The session has a project, whose commands can be edited.
        project: Option<String>,
        /// It has operations.
        has_operations: bool,
        /// In shells, Option is the Meta key.
        option_is_meta: bool,
    }

    struct WorkEntry {
        id: String,
        kind: WorkKind,
        name: String,
        detail: String,
        status: WorkStatus,
        /// Only in an open row, and only if something was kept.
        result: Option<WorkResult>,
        /// All of `result` is shown because the user asked for it.
        full: bool,
    }

    struct ApprovalItem {
        id: String,
        tool: String,
        kind: WorkKind,
        reason: Option<String>,
        /// All of what is approved.
        text: String,
        /// What "for this session" allows; empty when that is not offered.
        session_scope: Vec<String>,
        /// `None` if the session's own agent asks.
        asker: Option<Asker>,
    }

    /// A bot or a worker on an errand that waits for the user.
    struct Asker {
        errand: String,
        name: String,
        is_worker: bool,
    }

    struct InquiryItem {
        id: String,
        questions: Vec<QuestionItem>,
        asker: Option<Asker>,
    }

    struct QuestionItem {
        text: String,
        header: String,
        choices: Vec<ChoiceItem>,
        /// Several choices can be taken.
        multiple: bool,
    }

    struct ChoiceItem {
        label: String,
        detail: String,
    }

    /// A message that waits until the agent is done.
    struct QueuedItem {
        id: String,
        text: String,
        mentions: Vec<BotMention>,
        /// Names of its attachments.
        files: Vec<String>,
    }

    struct AttachmentItem {
        name: String,
        path: String,
        is_image: bool,
    }

    /// Branches that a new worktree can begin at.
    struct BranchList {
        /// What the names have in them.
        query: String,
        items: Vec<BranchItem>,
        is_loading: bool,
        /// There are more than these.
        is_cut: bool,
    }

    struct BranchItem {
        start: BranchStart,
        /// Such as `main` or `origin/main`.
        name: String,
        is_chosen: bool,
    }

    /// What the user may mean by what is typed.
    struct CompletionList {
        of: Completing,
        items: Vec<CompletionItem>,
    }

    struct CompletionItem {
        /// What takes the place of what is typed.
        insert: String,
        title: String,
        detail: String,
        is_folder: bool,
        /// If it is one.
        bot: Option<PointedBot>,
    }

    struct QuestionAnswer {
        /// Indices of the choices taken.
        choices: Vec<u32>,
        /// The user's own words; empty if there are none.
        own: String,
    }

    /// What the user has filled in for a question.
    struct WrittenAnswer {
        /// Indices of the choices taken.
        choices: Vec<u32>,
        own: String,
        /// `own` is part of the answer. It stays in its field when another choice is taken.
        uses_own: bool,
    }

    /// A text that the user looks for in a conversation.
    struct FindItem {
        text: String,
        total: u32,
        /// Where the user is among them. `None` if there are none.
        at: Option<FindPlace>,
    }

    struct FindPlace {
        /// Counts all, from 1.
        number: u32,
        row: u32,
        /// Counts those in the row, from 0: they are not across paragraphs, cells of a table or blocks of
        /// code.
        nth: u32,
    }

    /// The chat of the selected session. The first `keep` rows are those the screen already has for
    /// this session; `rows` follow them.
    struct ChatSnapshot {
        has_projects: bool,
        agents: Vec<ProgramItem>,
        session: Option<SessionHeader>,
        /// The first rows that are as before.
        keep: u32,
        /// What the row after those has more; the others follow in `rows`.
        grows: Option<Growth>,
        rows: Vec<ChatRow>,
        /// The last rows that are as before.
        keep_end: u32,
        /// How many rows come before all of these. They are sent once the screen asks.
        earlier: u32,
        /// While the user looks for something. Its row may not be here yet, but it follows then.
        find: Option<FindItem>,
        approvals: Vec<ApprovalItem>,
        inquiries: Vec<InquiryItem>,
        /// Seconds since 1970, while the agent works.
        working_since: Option<f64>,
        /// Other sessions that need the user.
        others_waiting: u32,
        /// Comments on the changes that go with the next message.
        comments: u32,
        /// Files that go with the next message.
        attachments: Vec<AttachmentItem>,
        completion: Option<CompletionList>,
        /// While the user chooses the branch that the worktree begins at.
        branches: Option<BranchList>,
        queue: Vec<QueuedItem>,
        queue_state: QueueState,
        progress: SessionProgress,
        panels: Panels,
        memory: Option<MemorySheet>,
        commands: Option<CommandSheet>,
        /// Its text takes the place of the message the user was writing.
        redo: Option<RedoItem>,
        /// Files were left in between when the session started over.
        unfinished: Option<Unfinished>,
        /// The agent and its workers went back and forth many times, and go on only when the user
        /// says so.
        asks_to_go_on: bool,
        /// The app quits once the work is done.
        departure: Option<DepartureItem>,
        /// A message reaches the agent also while an approval waits; else once its turn is over.
        hears_while_asking: bool,
        /// That changes cannot be saved, also of other sessions.
        unsaved: Option<String>,
    }

    struct DepartureItem {
        purpose: Departure,
        stage: DepartureStage,
        /// Sessions where an agent waits for the user.
        waiting: u32,
        /// One of them is another than the selected one.
        can_go_to: bool,
        /// The user decides about it here.
        can_change: bool,
    }

    /// An approval, and the errand it is asked on.
    struct ApprovalKey {
        errand: Option<String>,
        approval: String,
    }

    /// What the app lets the user do about approvals of the selected session, so that nothing is
    /// answered by a press that was meant for something else.
    struct GuardState {
        session: Option<String>,
        /// Their buttons can be pressed.
        answerable: Vec<ApprovalKey>,
        /// What a message denies or closes, by when the user began to write it.
        denies: Vec<String>,
        /// What the user can know of by now: a queued message denies it, and one that the user has
        /// deny what came while they wrote.
        settled: Vec<String>,
        /// The approval that waits the longest of those out of view.
        out_of_view: Option<ApprovalKey>,
        note: Option<SendNote>,
    }

    /// Starting over from a message, or undoing that, before it is done.
    struct RedoItem {
        id: String,
        undoes: bool,
        /// The files are taken back too.
        files: bool,
        can_files: bool,
        state: RedoState,
        /// What that does to the files, at most the first of them.
        changed: Vec<RedoFile>,
        /// How many there are.
        count: u32,
        /// How many of them go.
        removed: u32,
        /// Those left alone because Git ignored them then.
        kept: u32,
        /// What becomes of the commits since.
        commits: Option<String>,
        /// Why the files cannot be taken back, or nothing came of it.
        problem: Option<String>,
    }

    /// Something that the agent has a bot or a worker do.
    struct ErrandItem {
        id: String,
        /// The bot's, or what the worker is there for.
        name: String,
        /// `None` for a worker that is no bot.
        bot: Option<BotItem>,
        is_worker: bool,
        state: ErrandState,
        /// Seconds since 1970.
        began: f64,
        /// How long it took.
        seconds: u32,
        /// How many things the bot keeps in its memory since.
        remembered: u32,
        /// The agent was not told yet what came of it.
        is_owed: bool,
    }

    /// More of a message of the agent.
    struct Growth {
        text: String,
        streaming: bool,
    }

    /// The errands of the selected session, the last one of each worker, and one of them closer. `keep` and `rows` are as in
    /// [`ChatSnapshot`], for the errand that is shown.
    struct ErrandsSnapshot {
        session: Option<String>,
        errands: Vec<ErrandItem>,
        shown: Option<String>,
        /// What its state means. If it waits for the user, the answer is given in the chat.
        meaning: Option<StateMeaning>,
        /// In the agent's words.
        request: String,
        /// `None` until it is known.
        given: Option<GivenItem>,
        /// The first rows that are as before.
        keep: u32,
        /// What the row after those has more; the others follow in `rows`.
        grows: Option<Growth>,
        rows: Vec<ChatRow>,
        /// The last rows that are as before.
        keep_end: u32,
    }

    /// The changes that a bot or a worker was given.
    struct GivenItem {
        /// Which they are.
        note: String,
        /// How many files changed.
        count: u32,
        is_open: bool,
        /// Only if it is open.
        files: Vec<GivenFile>,
    }

    struct GivenFile {
        path: String,
        added: u32,
        removed: u32,
        hunks: Vec<HunkItem>,
        /// Lines are left out.
        cut: bool,
    }

    struct Unfinished {
        /// What to know about it.
        text: String,
        /// It is known how all was before.
        can_undo: bool,
    }

    struct RedoFile {
        path: String,
        change: FileChange,
    }

    /// The parts of the window around the chat that are open.
    struct Panels {
        sidebar: bool,
        beside: Option<SidePanel>,
        terminal: bool,
    }

    struct TokenCounts {
        /// `total` in a few characters.
        short: String,
        /// All but `cache_read`.
        total: u64,
        input: u64,
        cache_written: u64,
        cache_read: u64,
        output: u64,
    }

    struct ChangeCounts {
        files: u32,
        added: u32,
        removed: u32,
    }

    struct LineItem {
        kind: LineChange,
        old: Option<u32>,
        new: Option<u32>,
        text: String,
    }

    struct HunkItem {
        context: String,
        lines: Vec<LineItem>,
    }

    struct FileItem {
        path: String,
        old_path: Option<String>,
        change: FileChange,
        added: u32,
        removed: u32,
        binary: bool,
        /// Not all lines are in `hunks`.
        cut: bool,
        hunks: Vec<HunkItem>,
    }

    struct CommentItem {
        id: String,
        path: String,
        side: LineSide,
        first: u32,
        last: u32,
        text: String,
    }

    /// What changed where the selected session works.
    struct ChangesSnapshot {
        session: Option<String>,
        scope: ChangesScope,
        /// The branch that `ChangesScope::Branch` compares with, if known.
        base: Option<String>,
        /// The last turn that changed something.
        last_turn: Option<u32>,
        state: ChangesState,
        files: Vec<FileItem>,
        comments: Vec<CommentItem>,
    }
    }
    enums {
    enum SharingState {
        /// There is nothing to tell.
        Ready,
        Preparing,
        /// The user has to allow it in the settings of macOS.
        NeedsApproval,
        /// It could not be turned on.
        Failed,
        /// It could not be turned off.
        Kept,
        /// It is on, but does not start by itself at login.
        Missing,
    }

    enum BotSheetPurpose {
        /// The user has to agree to the files before they are used.
        Agree,
        /// As before, because they have changed since the user agreed.
        AgreeAgain,
        /// The bot is to work by itself, so no session begins with it now.
        AgreeForSchedule,
        /// The user pointed at the bot in a message, which is sent then.
        AgreeToAsk { again: bool },
        Edit,
    }

    enum SidebarPlace { Sessions, Schedules }

    enum SessionStatus { NeedsApproval, Working, Stopping, Halfway, Failed, CutOff, Stuck, AwaitsPush, Rewound, Done, Returned, PullEnded, Snoozed, Booked, AsksToResume, Idle }

    /// What a state is for the user, whatever it is the state of.
    enum StateMeaning {
        Failed,
        Done,
        /// The user has to answer or to do something.
        Waits,
        Working,
        /// It is only told.
        Other,
    }

    enum OperationMarkState { Runs, Failed, Removing }

    enum OperationKind { Stays, Ends }

    enum RunState {
        Runs,
        /// The shell has ended, and what it started goes on.
        Lingers,
        Stops,
        /// It could not be stopped.
        Stuck,
        Done,
        Failed,
        Stopped,
    }

    enum ShellStage {
        Goes,
        Stops,
        /// It could not be stopped.
        Stuck,
        /// It is over, or did not start.
        Ended { reason: String },
    }

    enum UsageSpan { FiveHours, Week }

    enum LimitState {
        Reached,
        Booked,
        /// It was booked when the app quit.
        Asks,
        GaveUp,
    }

    enum LimitOffer { AfterReset, Now, Again }

    /// What the messages in the queue wait for.
    enum QueueState {
        /// The end of what the agent does.
        Goes,
        /// The user has to say that they go on.
        OnHold,
        /// The same, but they go on after the usage limit is reset.
        AtLimit,
        AfterReset,
        /// The user has to go on in a new conversation.
        Lost,
    }

    /// Times of day are in minutes since midnight, days of the week count from Monday.
    enum ScheduleTrigger {
        Hourly { minute: u32 },
        Daily { at: u32 },
        Weekdays { at: u32 },
        Weekly { day: u32, at: u32 },
        /// Of a later version.
        Unknown {},
    }

    /// What a new worktree begins at.
    enum BranchStart {
        /// The main branch as it is at the remote when it begins.
        LatestMain {},
        /// What is checked out in the project's folder.
        Current {},
        Local { branch: String },
        /// As it is at the remote when it begins.
        Remote { remote: String, branch: String },
    }

    enum RunResult {
        Running,
        Waits,
        /// It goes on by itself when the usage limit is reset.
        Booked,
        Done,
        Failed,
        Stopped,
        Interrupted,
        /// At the usage limit.
        Limited,
        /// The run before still went on.
        Skipped,
        /// The run before waited for the user.
        SkippedWaiting,
        /// The user went on in the last session.
        SkippedInUse,
    }

    enum WatchMark { Quiet, Working, AwaitsPush, Paused, Stuck, Ended }

    enum SnoozeUntil { Hour, Tomorrow, NextWeek, Choose }

    enum PullState { Draft, Open, Merged, Closed }

    /// `Held` is for checks that were cancelled or wait for a person.
    enum ChecksState { None, Pending, Passed, Held, Failed }

    /// What the user can do about a branch.
    #[derive(Copy, Eq)]
    enum Step { Commit, Push, CreatePull, FixChecks, ResolveConflicts }

    enum TroubleKind { Missing, SignedOut, NoAnswer }

    /// What is known about a program.
    enum ProgramState { Unknown, Usable, Missing, TooOld, SignedOut, Unclear }

    enum SetupKind { Install, Update, SignIn }

    enum AgentMode { Ask, AcceptEdits, Auto, Full }

    enum NotificationSetting { Answers, Done, Failures, Sound }

    /// Whether a session's agent leaves work to workers.
    enum DelegationChoice { Off, Auto, Always }

    enum WorkKind { Command, Edit, Read, Search, Memory, Other }

    enum WorkStatus { Running, Done, Failed }

    enum ChatRow {
        User { id: u32, text: String, mentions: Vec<BotMention>, attachments: Vec<AttachmentItem>, can_redo: bool },
        /// The user started over here.
        Redone { id: u32, can_undo: bool },
        /// What the app itself asked of the agent.
        App { id: u32, text: String, reason: AppReason },
        Assistant { id: u32, text: String, streaming: bool },
        Work { id: u32, summary: String, is_open: bool, entries: Vec<WorkEntry> },
        Errand { id: u32, errand: ErrandItem },
        Interrupted { id: u32, by: Interruption, can_continue: bool },
        /// `agent` is the one to set up before it can go on.
        Failed { id: u32, text: String, agent: Option<String>, failure: Failure },
        /// A new conversation goes on from here, and was told `text` of the one before.
        Renewed { id: u32, text: String, turns: u32 },
        /// `file` is the page of the bot's memory that has more, if there is more.
        Remembered { id: u32, note: String, file: Option<String> },
        NotRemembered { id: u32, note: String, reason: String },
        /// `tokens` only if all that the request took is known.
        TurnEnd { id: u32, seconds: u32, tokens: Option<TokenCounts>, changes: Option<ChangeCounts>, has_answer: bool },
        /// Something was here that this version cannot read.
        Unreadable { id: u32 },
    }

    /// What ended a turn before the agent was done.
    enum Interruption {
        /// The user stopped it.
        User,
        Quit,
        Crash,
    }

    /// What a turn failed for.
    enum Failure {
        Error,
        Limit,
        /// The agent did not begin, as its folder or something else it needs was not ready.
        Unprepared,
        /// The agent has no record of the conversation.
        Lost,
    }

    /// What can be open at the right of the chat, one at a time.
    enum SidePanel { Changes, Errand }

    enum ErrandState {
        Running,
        Done,
        Stopped,
        Failed,
        Limited,
        TimedOut,
        /// The app ended.
        CutOff,
    }

    /// Why the app asks something of the agent.
    enum AppReason {
        Watch,
        Limit,
        /// The user has the agent go on after the app ended.
        CutOff,
        Schedule,
        /// Workers reported to the agent.
        Workers,
        /// The agent has a worker do more.
        Errand,
    }

    /// `hidden` lines are shown on request; `omitted` ones were not kept.
    enum WorkResult {
        Text { start: String, hidden: u32, omitted: u32, end: String },
        Patch { hunks: Vec<HunkItem>, hidden: u32, omitted: u32 },
        Read { first: u32, last: u32, total: u32 },
    }

    /// A tab of the terminal.
    enum TabItem { Run { run: RunItem }, Shell { shell: ShellItem } }

    /// What is being typed: a file after `@`, or a command after `/`.
    enum Completing { File { text: String }, Command { text: String } }

    enum SessionPlace { Folder, NewWorktree, Worktree }

    /// What the app does once the work is done.
    enum Departure { Quit, Update }

    enum DepartureStage {
        /// Something goes on.
        Works,
        /// So it does, and an agent waits for the user.
        Waits,
        /// Only programs run in the terminal, and the user did not agree to end them all.
        Programs,
        /// Only some changes cannot be saved.
        Unsaved,
        /// Only a dialog or a sheet is open.
        Edits,
        /// Nothing goes on, and the app is about to quit.
        Ending,
    }

    /// What a session that works is at.
    enum SessionProgress {
        Agent,
        Preparing,
        Rewinding,
        Removing,
        /// The user stopped the agent, and its turn has not ended.
        Stopping,
        /// As that, but it does not answer, so the user can end it by force.
        StopIsLate,
        /// Only workers work; the agent hears of them when they are done.
        Workers,
        /// Only subagents of the agent work; it goes on when they are done.
        Subagents,
    }

    enum RedoState {
        /// What it does to the files is being found out.
        Looking,
        /// As that, but the agent works and is stopped first.
        StopsFirst,
        Ready,
        Blocked,
        Runs,
    }

    enum FileChange { Added, Modified, Deleted, Renamed }

    enum LineChange { Same, Added, Removed }

    enum LineSide { Old, New }

    enum ChangesScope {
        /// Since the last commit.
        Uncommitted,
        /// Since the branch left its base, committed or not.
        Branch,
        /// In the turn that ended at row `id`.
        Turn { id: u32 },
    }

    enum ChangesState {
        NoSession,
        Loading,
        Ready,
        NoRepository,
        NoBase,
        /// The session's worktree was deleted.
        Cleared,
        Failed { text: String },
    }

    /// Something that the user is writing and has not sent, as it is now.
    enum Writing {
        Message { text: String, mentions: Vec<BotMention> },
        /// The message to start over with, for the [`RedoItem`] with the ID `redo`.
        Again { redo: String, text: String, mentions: Vec<BotMention> },
        /// `None` once it was ended.
        Comment { comment: Option<WrittenComment> },
        /// One for each question, or none yet.
        Answers { errand: Option<String>, inquiry: String, answers: Vec<WrittenAnswer> },
    }

    #[derive(Copy, Eq, Hash)]
    enum ComposePlace { Message, Comment }

    /// What sending does to what waits for the user, said over the message field.
    enum SendNote {
        /// It denies `count` approvals. Others came too late for that and go on waiting.
        Denies { count: u32, others: u32 },
        /// The message is the answer to the questions.
        Answers,
        /// They came while the user was writing, and go on waiting.
        LeavesApprovals { count: u32 },
        LeavesQuestions,
        /// Nothing is written, and approvals are out of view.
        OutOfView { count: u32 },
    }

    enum Decision { Allow, AllowForSession, Deny }

    /// What a screen asks Rust to do. It names what it acts on, which may be gone by then.
    enum Action {
        AddProject,
        RemoveProject { project: String },
        RevealProject { project: String },
        SetExpanded { project: String, on: bool },
        SelectSession { session: String },
        /// In the current project without `project`.
        NewSession { project: Option<String>, bot: Option<String>, in_folder: bool },
        DeleteSession { session: String },
        AskToRename { session: String },
        RevealSession { session: String },
        /// Copies the path of the folder it works in.
        CopyFolder { session: String },
        SetArchived { session: String, on: bool },
        SetArchiveExpanded { project: String, on: bool },
        SetInactiveExpanded { project: String, on: bool },
        /// Keeps the session in the list although its pull request is merged.
        KeepSession { session: String, pull: u32 },
        Snooze { session: String, until: SnoozeUntil },
        EndSnooze { session: String },
        /// Starts a session with the project's bot, or shows it first if the user has not agreed
        /// to it.
        UseProjectBot { project: String, bot: String },
        /// Shows another file of the bot.
        ShowBotFile { sheet: String, file: u32 },
        /// Agrees to what the sheet has and starts a session with that.
        AgreeToBot { sheet: String },
        CloseBotSheet { sheet: String },
        /// A bot is one of the user's own without `project`.
        EditBot { project: Option<String>, bot: String },
        /// Makes a bot without `bot`. With it, `mark` is that of the content that was changed.
        SaveBot { draft: String, project: Option<String>, bot: Option<String>, mark: Option<String>, name: String, body: String, symbol: String },
        DeleteBot { project: Option<String>, bot: String },
        RevealBot { project: Option<String>, bot: String },
        ShowMemory { project: Option<String>, bot: String },
        /// Of the session's bot, or of the one on the errand.
        ShowSessionMemory { session: String, errand: Option<String> },
        /// A page without text is removed.
        SaveMemory { sheet: String, pages: Vec<MemoryPage> },
        CloseMemory { sheet: String },
        /// While an approval or questions wait, the text is said instead of answering them.
        /// `denies` has the approvals that it denies and the questions that it closes; others go on
        /// waiting.
        Send { session: String, text: String, mentions: Vec<BotMention>, denies: Vec<String> },
        /// Sends the text when the agent is done with what it does and what was queued before.
        Queue { session: String, text: String, mentions: Vec<BotMention> },
        /// Sends a queued message now.
        SendQueued { session: String, id: String, denies: Vec<String> },
        /// Puts a queued message back into the field.
        EditQueued { session: String, id: String },
        RemoveQueued { session: String, id: String },
        ResumeQueue { session: String },
        Stop { session: String },
        /// Ends an agent that does not answer that.
        ForceStop { session: String },
        /// Prepares to start over from the message of a row.
        BeginRedo { session: String, row: u32 },
        SetRedoFiles { session: String, on: bool },
        /// Also when an undo is prepared.
        CancelRedo { session: String },
        /// Goes back and says the text, if the [`RedoItem`] with the ID `redo` is still there.
        Redo { session: String, redo: String, text: String, mentions: Vec<BotMention> },
        /// Prepares to undo that.
        BeginUndo { session: String },
        Undo { session: String },
        /// Goes on in a new conversation, as the agent has no record of the one before.
        RenewConversation { session: String },
        /// Goes on with what the end of the app cut off.
        ContinueCutOff { session: String },
        /// Leaves the files that were left in between as they are.
        KeepUnfinished { session: String },
        /// Shows or hides the tool calls of a row. With `errand`, this and the next ones are about
        /// what the bot on it does.
        OpenWork { session: String, errand: Option<String>, row: u32, on: bool },
        /// Asks for rows before the first one that the screen has, `row`: as many as show for a while, or
        /// as many as go at once if the user wants the very first.
        ShowEarlier { session: String, row: u32, to_start: bool },
        /// Looks for a text in what the user and the agent said, upwards from the row `near`, the last one
        /// that shows. The same text stays where it is; without any, the search ends.
        Find { session: String, text: String, near: u32 },
        /// Goes to the next place with the text, or the one before.
        FindBeside { session: String, forward: bool },
        /// Shows all or only the ends of what came of a tool call.
        ShowResult { session: String, errand: Option<String>, tool: String, full: bool },
        /// Copies what the agent said at the end of the turn that ended at `row`.
        CopyAnswer { session: String, errand: Option<String>, row: u32 },
        Decide { session: String, errand: Option<String>, approval: String, decision: Decision },
        /// The answers to an approval came into view or went out of it. Only for the app.
        SeeApproval { session: String, errand: Option<String>, approval: String, in_view: bool },
        /// An input method began to compose a text in a field, or ended that. Only for the app.
        Compose { session: String, place: ComposePlace, on: bool },
        /// Asks for `completion`; without `of`, ends it.
        Complete { session: String, of: Option<Completing> },
        /// Lets the user choose files.
        ChooseFiles { session: String },
        Attach { session: String, paths: Vec<String> },
        /// An image from the pasteboard, in Base64.
        AttachImage { session: String, data: String },
        RemoveAttachment { session: String, path: String },
        /// Without `answers`, closes the questions.
        AnswerQuestions { session: String, errand: Option<String>, inquiry: String, answers: Option<Vec<QuestionAnswer>> },
        /// Of a session where nothing was said yet.
        SetAgent { session: String, agent: String },
        SetModel { session: String, model: Option<String> },
        SetEffort { session: String, effort: Option<String> },
        SetMode { session: String, mode: AgentMode },
        /// Before the session begins.
        SetPlace { session: String, in_folder: bool },
        /// Asks for `branches` with `query` in their names; without it, ends that.
        ListBranches { session: String, query: Option<String> },
        /// One of `branches`, for a worktree of its own. That ends the list.
        SetStart { session: String, start: BranchStart },
        /// Shows all schedules, or those of a bot, which is one of the user's own without `project`.
        ShowSchedules { project: Option<String>, bot: Option<String> },
        /// Opens the sheet of a schedule, or of a new one.
        EditSchedule { schedule: Option<String> },
        CloseSchedule { sheet: String },
        SaveSchedule { draft: ScheduleDraft },
        SetScheduleOn { schedule: String, on: bool },
        /// Now, whether it is on or not.
        RunSchedule { schedule: String },
        DeleteSchedule { schedule: String },
        /// Deletes its sessions that were seen and have no changes left.
        TidySchedule { schedule: String },
        /// Shows the files of its bot, to agree to them.
        ReviewScheduledBot { schedule: String },
        /// Shows the commands of a project to edit.
        EditCommands { project: String },
        SaveCommands { sheet: String, setup: String, cleanup: String, operations: Vec<OperationDraft> },
        CloseCommands { sheet: String },
        /// Shows its output if it runs already.
        RunOperation { session: String, operation: String },
        /// Stops it first if it runs.
        RunAgain { session: String, run: String },
        StopRun { session: String, run: String },
        /// Opens a shell and shows it.
        NewShell { session: String },
        ShowTab { session: String, tab: String },
        /// What it shows goes. The user is asked first if a command runs there.
        CloseTab { session: String, tab: String },
        /// In the browser.
        OpenAddress { session: String, run: String, address: String },
        /// Puts the end of its output into the message.
        QuoteRun { session: String, run: String },
        ToggleTerminal,
        /// Shows what a bot does or did.
        ShowErrand { session: String, errand: String },
        /// Shows or hides the changes that the bot was given.
        ShowGiven { session: String, errand: String, on: bool },
        CloseErrand,
        SetDelegation { session: String, delegation: DelegationChoice },
        /// Stops the worker on this errand and nothing else.
        StopWorker { session: String, errand: String },
        /// Lets the agent hear of its workers again after it did many times.
        ContinueRequest { session: String },
        /// Asks the agent to commit, and so on.
        TakeStep { session: String, step: Step },
        /// Looks again whether GitHub can be asked.
        CheckGithub,
        /// In the browser.
        OpenPull { session: String },
        /// Begins or ends watching the session's pull request.
        SetWatch { session: String, on: bool },
        ResumeWatch { session: String },
        /// Works again on what was given up.
        RetryWatch { session: String },
        SetAutoPush { session: String, on: bool },
        /// Does not watch the pull request, and is not asked about it again.
        DeclineWatch { session: String },
        /// In the browser.
        OpenRemark { session: String, remark: String },
        /// The user changed what they are writing. The app keeps it, and passes it on now and then.
        Write { session: String, writing: Writing },
        ToggleChanges,
        ShowChanges { scope: ChangesScope },
        /// A new comment without `id`.
        SaveComment { session: String, id: Option<String>, path: String, side: LineSide, first: u32, last: u32, text: String },
        DeleteComment { session: String, id: String },
        DeleteComments { session: String },
        NextWaiting,
        /// The next session that an agent waits for the user in.
        NextAsking,
        /// Does not quit once the work is done. The app does it.
        CancelDeparture,
        /// Quits before the work is done. The app does it.
        DepartNow,
        /// The next session that the sidebar shows, or the one before.
        SelectBeside { forward: bool },
        ToggleSidebar,
        ShowPlace { place: SidebarPlace },
        /// With what to do about `agent`.
        OpenSettings { agent: Option<String> },
        CheckAgent { agent: String },
        SetDefaultAgent { agent: String },
        /// Asks first about full access.
        SetDefaultMode { mode: AgentMode },
        SetDefaultModel { agent: String, model: Option<String> },
        SetDefaultEffort { agent: String, effort: Option<String> },
        SetDefaultDelegation { delegation: DelegationChoice },
        /// Without a model workers have that of their session.
        SetWorkerModel { agent: String, model: Option<String> },
        SetAutoPushByDefault { on: bool },
        SetAutoResume { on: bool },
        SetClearsWorktrees { on: bool },
        SetKeepsAwake { on: bool },
        SetNotifications { setting: NotificationSetting, on: bool },
        /// Opens the settings of macOS where the user allows notifications. The app does it.
        OpenNotificationSettings,
        SetOptionIsMeta { on: bool },
        /// Lets other machines connect, for which the host goes on without a window.
        SetSharing { on: bool },
        /// Opens the settings of macOS where the user allows it.
        OpenLoginItems,
        /// Ends a host that does not answer, if the user agrees, and starts another. The app does it.
        RestartHost,
        /// Lets the session go on once its usage limit is reset, or now if it was.
        ResumeAfterLimit { session: String },
        /// Does not wait for the reset. What is booked stays if the limit is not over.
        TryAtLimit { session: String },
        CancelResume { session: String },
        /// The user looks at how much is used.
        ReadUsage,
    }
    }
}

impl ChatRow {
    /// Higher than those of the rows before.
    pub fn id(&self) -> u32 {
        match self {
            Self::User { id, .. }
            | Self::Redone { id, .. }
            | Self::App { id, .. }
            | Self::Assistant { id, .. }
            | Self::Work { id, .. }
            | Self::Errand { id, .. }
            | Self::Interrupted { id, .. }
            | Self::Failed { id, .. }
            | Self::Renewed { id, .. }
            | Self::Remembered { id, .. }
            | Self::NotRemembered { id, .. }
            | Self::TurnEnd { id, .. }
            | Self::Unreadable { id, .. } => *id,
        }
    }
}

/// Which field something is written in, besides the session.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Field {
    Message,
    Again {
        redo: String,
    },
    Comment,
    Answers {
        errand: Option<String>,
        inquiry: String,
    },
}

impl Action {
    /// The session and the field of which it sends what the user wrote.
    #[must_use]
    pub fn sends(&self) -> Option<(String, Field)> {
        let (session, field) = match self {
            Self::Send { session, .. } | Self::Queue { session, .. } => (session, Field::Message),
            Self::Redo { session, redo, .. } => (session, Field::Again { redo: redo.clone() }),
            Self::SaveComment { session, .. } => (session, Field::Comment),
            _ => return None,
        };
        Some((session.clone(), field))
    }
}

impl Writing {
    #[must_use]
    pub fn field(&self) -> Field {
        match self {
            Self::Message { .. } => Field::Message,
            Self::Again { redo, .. } => Field::Again { redo: redo.clone() },
            Self::Comment { .. } => Field::Comment,
            Self::Answers {
                errand, inquiry, ..
            } => Field::Answers {
                errand: errand.clone(),
                inquiry: inquiry.clone(),
            },
        }
    }

    /// The same field with nothing in it.
    #[must_use]
    pub fn emptied(&self) -> Self {
        match self {
            Self::Message { .. } => Self::Message {
                text: String::new(),
                mentions: Vec::new(),
            },
            Self::Again { redo, .. } => Self::Again {
                redo: redo.clone(),
                text: String::new(),
                mentions: Vec::new(),
            },
            Self::Comment { .. } => Self::Comment { comment: None },
            Self::Answers {
                errand, inquiry, ..
            } => Self::Answers {
                errand: errand.clone(),
                inquiry: inquiry.clone(),
                answers: Vec::new(),
            },
        }
    }
}

impl From<AgentMode> for redshift_core::workspace::Mode {
    fn from(mode: AgentMode) -> Self {
        match mode {
            AgentMode::Ask => Self::Ask,
            AgentMode::AcceptEdits => Self::AcceptEdits,
            AgentMode::Auto => Self::Auto,
            AgentMode::Full => Self::Full,
        }
    }
}

impl From<DelegationChoice> for redshift_core::delegation::Delegation {
    fn from(choice: DelegationChoice) -> Self {
        match choice {
            DelegationChoice::Off => Self::Off,
            DelegationChoice::Auto => Self::Auto,
            DelegationChoice::Always => Self::Always,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camel_matches_serde() {
        assert_eq!(camel("updated_at"), "updatedAt");
        assert_eq!(camel("AddProject"), "addProject");
        assert_eq!(camel("on"), "on");
    }

    #[test]
    fn actions_are_tagged_like_the_swift_coder() {
        let action = Action::NewSession {
            project: None,
            bot: Some("b".into()),
            in_folder: false,
        };
        let json = serde_json::to_string(&action).unwrap();
        assert_eq!(
            json,
            r#"{"type":"newSession","project":null,"bot":"b","inFolder":false}"#
        );
        let parsed: Action =
            serde_json::from_str(r#"{"type":"newSession","bot":"b","inFolder":false}"#).unwrap();
        assert_eq!(parsed, action, "Swift leaves out what is nil");
    }

    /// Writes the Swift declarations; the next build compiles them.
    #[test]
    fn export_swift_contract() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../shell-macos/swift/UI/Generated/Contract.swift");
        let source = swift_source();
        if std::fs::read_to_string(&path).ok().as_deref() != Some(source.as_str()) {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, source).unwrap();
        }
    }
}
