// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user does and sees, as it goes between a screen and the host. Each type is declared once
//! here; a test writes the same types for Swift (`tests/swift.rs`).

redshift_shape::contract! {
    structs {
    /// `id` is the name of its folder.
    struct BotItem {
        id: String,
        name: String,
        symbol: BotSymbol,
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
        /// Whose it is, if another has the same name.
        origin: Option<String>,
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
        agent: Option<BotAgent>,
    }

    /// What the user chose for a bot to work with.
    struct BotAgent {
        agent: String,
        /// `None` is what the agent's new sessions begin with.
        model: Option<String>,
    }

    /// An agent that can be chosen for a bot.
    struct BotAgentItem {
        id: String,
        name: String,
        /// Why it cannot be chosen.
        problem: Option<String>,
        models: Vec<ModelItem>,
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
        project: String,
        /// Empty until the first message.
        title: String,
        status: SessionStatus,
        /// `None` if the row says nothing of the state.
        meaning: Option<StateMeaning>,
        /// The user has something to do about it.
        needs_user: bool,
        can_mark_unread: bool,
        can_archive: bool,
        can_snooze: bool,
        /// What the agent asks to do, while it waits.
        waiting_for: Option<String>,
        /// What the agent asks the user, while it waits.
        question: Option<String>,
        branch: Option<String>,
        place: SessionPlace,
        /// That of the branch, as it was the last time that GitHub was asked.
        pull: Option<PullMark>,
        /// When it was archived, or else when something happened there last, in seconds since 1970.
        changed_at: f64,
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

    /// Projects are one here if they are the same folder of the same repository on several machines.
    struct ProjectItem {
        /// Stands for all of it, as in [`Action::SetExpanded`]. It is the one of this Mac if there is one.
        main: ProjectCopy,
        /// In the order of the machines.
        others: Vec<ProjectCopy>,
        /// Its rows say which are on another machine. Otherwise the heading does.
        marks_rows: bool,
        monogram: String,
        /// Without one the monogram stands for the project.
        icon: Option<ListedIcon>,
        expanded: bool,
        /// These three lists have rows only in the tab of the projects, and only while they show.
        sessions: SessionList,
        /// Those where nothing happened for long, which are not in `sessions`.
        inactive: SessionList,
        archived: SessionList,
    }

    /// A project as it is on one machine.
    struct ProjectCopy {
        /// That of [`SidebarMachine`]. `None` for one of this Mac, here and in all that is listed.
        machine: Option<String>,
        id: String,
        name: String,
        /// Abbreviated with a tilde.
        path: String,
        /// Its worktrees are looked at before the user is asked whether to remove it, which takes long.
        checks_worktrees: bool,
        /// All of its sessions can be deleted.
        can_remove: bool,
        /// Its folder is not there, so the user can choose it again.
        is_missing: bool,
    }

    /// The `id` is that of an [`IconImage`] of the machine.
    struct ListedIcon {
        machine: Option<String>,
        id: String,
    }

    struct SessionList {
        /// The user opened it. It does not show in a closed project.
        expanded: bool,
        /// Of all in it, also while it does not show.
        count: u32,
        rows: Vec<ListedSession>,
    }

    struct ListedSession {
        machine: Option<String>,
        item: SessionItem,
        /// The user picked it, to do something to several at once.
        is_picked: bool,
    }

    /// The sessions that the user picked and that show, and to how many of them each can be done.
    #[derive(Copy, Eq)]
    struct PickedSessions {
        count: u32,
        can_mark_unread: u32,
        can_archive: u32,
        can_unarchive: u32,
        can_snooze: u32,
        can_end_snooze: u32,
        can_delete: u32,
        /// Commands run in some of them, which archiving stops.
        archive_stops: bool,
    }

    struct ListedBot {
        machine: Option<String>,
        entry: BotEntry,
    }

    struct ListedSchedule {
        machine: Option<String>,
        item: ScheduleItem,
    }

    /// The [`ScheduleList`] of this Mac, with what others have.
    struct ListedSchedules {
        only_bot: Option<String>,
        items: Vec<ListedSchedule>,
        is_lost: bool,
    }

    /// Another machine, as the sidebar names it.
    struct SidebarMachine {
        id: String,
        name: String,
        /// Also where it is, if another has the same name.
        label: String,
    }

    /// What is made on a machine begins with this.
    struct SidebarHost {
        machine: Option<String>,
        /// There is no connection with it.
        is_away: bool,
        /// The project new sessions go to.
        project: Option<String>,
        /// Where a project keeps its own bots, in its folder.
        bots_folder: String,
        bot_saved: Option<BotSaved>,
        /// For the editor of a bot.
        bot_agents: Vec<BotAgentItem>,
    }

    /// What is open over the window for the user to read or change. All of it is of one host.
    struct HostSheets {
        machine: Option<String>,
        /// There is no connection with it, so nothing can be saved.
        is_away: bool,
        bot: Option<BotSheet>,
        schedule: Option<ScheduleSheet>,
        history: Option<ScheduleHistory>,
        memory: Option<MemorySheet>,
        commands: Option<CommandSheet>,
    }

    struct InboxList {
        group: SidebarGroup,
        list: SessionList,
    }

    /// The icons of projects. They are apart from the list, which changes often.
    struct IconsSnapshot {
        icons: Vec<IconImage>,
    }

    struct IconImage {
        /// Another picture has another one.
        id: String,
        /// A small PNG in Base64.
        png: String,
    }

    struct SidebarSnapshot {
        /// Those that something here can be of.
        machines: Vec<SidebarMachine>,
        tab: SidebarTab,
        /// A session outside of what is selected calls the user.
        others_wait: bool,
        /// From top to bottom, also the empty ones. None in the other tab.
        inbox: Vec<InboxList>,
        bots_expanded: bool,
        bots: Vec<ListedBot>,
        /// Where a bot or a schedule can be made, this Mac first.
        hosts: Vec<SidebarHost>,
        sheets: HostSheets,
        /// The schedules take the place of all else there.
        place: SidebarPlace,
        /// Something keeps a schedule from running.
        schedule_trouble: bool,
        /// While they are shown.
        schedules: Option<ListedSchedules>,
        /// The one where the user said something last comes first.
        projects: Vec<ProjectItem>,
        /// The machine that `selected` is on, if it is not this one.
        selected_machine: Option<String>,
        selected: Option<String>,
        picked: Option<PickedSessions>,
    }

    /// What the user can undo with one click or key, or what came of that.
    struct PutAwayNotice {
        /// Another one for each time that something was put away.
        id: String,
        kind: PutAwayKind,
        /// The sessions that come back with it, or that came back.
        count: u32,
        /// Commands or terminals were ended, which do not come back. It has to be read before.
        stopped: bool,
        /// So many more were to be put away with them, which was not possible just then.
        kept: u32,
        /// It was undone, but this many had changed and were left alone. Nothing can be undone then.
        left: Option<u32>,
    }

    /// An agent, or another program that Redshift relies on.
    struct ProgramItem {
        id: String,
        name: String,
        state: ProgramState,
        /// It cannot be used before the user did something.
        needs_setup: bool,
        /// Why it cannot be chosen for this session, whether it can be used or not.
        refusal: Option<String>,
        version: Option<String>,
        /// The oldest version that can be used, if this one is older.
        needed: Option<String>,
        /// It is being looked at.
        is_checked: bool,
        /// What the user runs in a terminal before it can be used.
        steps: Vec<SetupStep>,
        /// They show without being asked for.
        shows_steps: bool,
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
        /// Of the key by which other machines know this one, for the user to compare. `None` if it has
        /// none yet.
        fingerprint: Option<String>,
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
        /// What the main button does.
        next: Option<StepItem>,
        /// Each step on its own; empty if there is nothing to do.
        steps: Vec<StepItem>,
        pushing: bool,
        pull: Option<PullItem>,
        /// Why nothing new is known of the pull request.
        trouble: Option<GithubTrouble>,
    }

    struct StepItem {
        step: Step,
        /// Why it cannot be taken now.
        obstacle: Option<StepObstacle>,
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

    /// What is in the pull request of the selected session.
    struct PullSnapshot {
        session: Option<String>,
        /// Known before what is in it.
        number: Option<u32>,
        /// It is not known yet whether there is one, or what is in it.
        loading: bool,
        /// GitHub is not asked for a while, as its limit is near, and nothing was read before.
        rests: bool,
        page: Option<PullPage>,
        /// Why the last look brought nothing. `page` is from before.
        trouble: Option<GithubTrouble>,
    }

    /// Nearly all texts are by others.
    struct PullPage {
        /// Sets it apart from those of other repositories.
        key: String,
        number: u32,
        title: String,
        state: PullState,
        /// Names are empty if the account is gone.
        author: String,
        /// With its owner if it is in a fork.
        head: String,
        base: String,
        standing: MergeStanding,
        meaning: StateMeaning,
        /// What GitHub is known to wait for.
        hurdles: Vec<MergeHurdle>,
        notes: Vec<MergeNote>,
        /// What the agent can do about conflicts, or about a branch that is behind.
        resolve: Option<StepItem>,
        /// If the user can merge it now.
        merging: Option<PullMerging>,
        /// It is a draft, and the user can say that it is ready.
        can_end_draft: bool,
        /// What the user has GitHub do about it, or what came of it.
        work: Option<PullWork>,
        /// The same for what the user says there or resolves.
        posting: Option<PullPosting>,
        /// The same for a check that the user has run again.
        rerunning: Option<PullRerunning>,
        /// Nothing can be written now: GitHub is at something else for the user, or was not asked yet
        /// what there is after that.
        is_busy: bool,
        /// Why the user cannot comment on the whole.
        cannot_comment: Option<PostObstacle>,
        opinions: Vec<PullOpinion>,
        more_opinions: bool,
        /// The commits since the user looked last.
        news: Option<PullNews>,
        /// Open ones from the same branch.
        others: Vec<OtherPull>,
        /// Not while this one is watched.
        can_choose: bool,
        description: PullWords,
        /// The worst first.
        checks: Vec<PullCheck>,
        more_checks: bool,
        /// Failed ones among those that were not read.
        unread_failures: u32,
        /// The latest first, as are `talks`.
        commits: Vec<PullCommit>,
        more_commits: bool,
        talks: Vec<PullTalk>,
        more_talks: bool,
    }

    /// The methods that can be chosen, and the one to begin with.
    struct PullMerging {
        methods: Vec<MergeMethod>,
        preferred: MergeMethod,
    }

    /// What each reviewer said last.
    struct PullOpinion {
        reviewer: String,
        approved: bool,
    }

    /// Markdown.
    struct PullWords {
        text: String,
        cut: bool,
        /// Parts that GitHub does not show were left out.
        had_hidden: bool,
    }

    struct PullCheck {
        name: String,
        state: ChecksState,
        meaning: StateMeaning,
        required: bool,
        /// Its address, if it has a page.
        page: Option<String>,
        has_log: bool,
        /// If it failed in GitHub Actions, which can run it again.
        rerun: Option<CheckRerun>,
        /// If the user opened it.
        log: Option<PullLog>,
    }

    struct CheckRerun {
        /// So many failed in the same run of a workflow, and run again together.
        checks: u32,
        /// Why it cannot be done now.
        obstacle: Option<RerunObstacle>,
    }

    struct PullRerunning {
        /// The address of the check, which may not be there any more.
        page: String,
        state: RerunState,
    }

    struct OtherPull {
        number: u32,
        title: String,
        base: String,
        /// As in `owner/name`.
        repository: String,
    }

    struct PullCommit {
        id: String,
        title: String,
        author: String,
        /// Seconds since 1970, as in the others.
        written: Option<f64>,
    }

    /// A thread of a review, or a comment on the whole.
    struct PullTalk {
        id: String,
        /// The file and the line.
        place: Option<String>,
        /// Nothing is left to do about it, or somebody hid it.
        folded: Option<FoldReason>,
        comments: Vec<PullComment>,
        more: bool,
        /// It can go with the next message.
        can_quote: bool,
        /// If it is a thread of a review.
        thread: Option<PullThread>,
    }

    /// What the user can do in a thread, or else why not.
    struct PullThread {
        cannot_reply: Option<PostObstacle>,
        resolved: bool,
        /// About resolving it, or opening it again if it is `resolved`.
        cannot_settle: Option<PostObstacle>,
    }

    /// What the user says on GitHub or resolves there, or what came of it.
    struct PullPosting {
        /// The thread may not be there any more.
        to: PostTo,
        state: PostState,
    }

    /// A thread or a comment that goes with the next message, or went with one.
    struct QuoteItem {
        /// That of the `PullTalk`.
        id: String,
        /// The file and the line.
        place: Option<String>,
        /// Who began it. Empty if the account is gone.
        author: String,
        /// How many remarks it has.
        remarks: u32,
        /// All that the agent reads of it, to be shown as it is and not as Markdown.
        text: String,
        /// All who wrote it can write to the repository, as far as GitHub told.
        confirmed: bool,
        /// Parts that GitHub does not show were left out.
        left_out: bool,
        /// GitHub has more than the agent gets.
        is_short: bool,
    }

    struct PullComment {
        id: String,
        author: String,
        written: Option<f64>,
        edited: bool,
        words: PullWords,
        has_page: bool,
    }

    struct PullMark {
        number: u32,
        title: String,
        state: PullState,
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
        /// As that of the [`ProjectItem`].
        icon: Option<String>,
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
        /// What accepting edits means with this agent.
        accepts: AcceptedWork,
        /// `None` if the agent cannot have workers.
        delegation: Option<DelegationChoice>,
        /// Nothing works, so the user can change that.
        can_choose_delegation: bool,
        /// `None` is the agent's default.
        model: Option<String>,
        /// What the chosen one is called; for the default one also which it is, once that is known.
        model_name: String,
        models: Vec<ModelItem>,
        /// How much the agent thinks; `None` is its default.
        effort: Option<String>,
        /// Empty if that cannot be chosen, or is not known yet.
        efforts: Vec<EffortItem>,
        /// `None` when there is nothing to publish from.
        publish: Option<PublishItem>,
        /// One that ended is left out once another pull request can be watched.
        watch: Option<WatchItem>,
        /// The pull request of `watch`, or else the open one that can be watched.
        watched_pull: Option<u32>,
        /// The open one that can be watched, if the user was not asked about it yet.
        offers_watch: Option<u32>,
        archived: bool,
        /// Commands run there, which archiving it stops.
        archive_stops: bool,
        /// That its worktree was deleted, or why it was not.
        worktree_note: Option<WorktreeNote>,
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
        /// `None` as long as there is room, and if that is not known.
        context: Option<ContextItem>,
        limit: Option<LimitItem>,
        /// The agent has no record of the conversation, so only a new one can go on.
        is_lost: bool,
    }

    /// How full the agent's memory of the conversation is.
    struct ContextItem {
        /// 1 is all of it.
        part: f64,
        /// In tokens, as the next two.
        used: u64,
        limit: u64,
        /// The agent summarizes the conversation by itself from here on, if it tells that.
        compacts_at: Option<u64>,
        meaning: StateMeaning,
    }

    /// The model did not answer.
    struct RetryItem {
        /// Seconds since 1970.
        at: f64,
        /// In the agent's words.
        reason: String,
    }

    /// How much of the agent's allowance is used.
    struct UsageItem {
        /// The highest of those in `windows`; 1 is all of it.
        used: f64,
        /// It is nearly used up.
        is_high: bool,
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
        /// It is nearly used up.
        is_high: bool,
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
        /// The time at which it goes on by itself has come.
        is_due: bool,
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
        /// The user can stop that run.
        can_stop: bool,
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

    /// What agents and bots do by themselves.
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
        /// What each way to repeat begins with; a new schedule has the first.
        first_times: Vec<ScheduleTrigger>,
        /// The project and the bot a new one is for at first.
        project: Option<String>,
        bot: Option<BotChoice>,
        projects: Vec<ScheduleProject>,
        agents: Vec<ScheduleAgent>,
        default_agent: String,
        /// Minutes that runs are at least and at most apart.
        least_apart: u32,
        most_apart: u32,
        /// Why the last draft was not saved.
        refused: Option<ScheduleRefused>,
    }

    struct ScheduleItem {
        id: String,
        /// The first line of the instruction.
        name: String,
        bot: Option<ScheduleBot>,
        project: String,
        /// `None` if the project is gone.
        project_name: Option<String>,
        instruction: String,
        place: SchedulePlace,
        trigger: ScheduleTrigger,
        agent: String,
        agent_name: String,
        model: Option<String>,
        effort: Option<String>,
        mode: AgentMode,
        on: bool,
        /// Not while it is off and its only time has passed.
        can_switch: bool,
        /// Its only time has passed.
        is_past: bool,
        /// Saving would not replace a trigger that this version does not know.
        can_edit: bool,
        can_run: bool,
        /// Seconds since 1970.
        next: Option<f64>,
        /// Its time has come, and it has not begun yet.
        is_owed: bool,
        /// It is to begin once this one is done in the project's folder.
        waits_for: Option<FolderHolder>,
        /// Why it cannot run.
        problem: Option<String>,
        /// Its time has come, but its agent is at the usage limit until then, in seconds since 1970.
        limit_resets_at: Option<f64>,
        /// The user can agree to the bot's files.
        can_review: bool,
        /// The sessions it began that are still there.
        sessions: u32,
        /// There are some, and they are not being looked at.
        can_delete_sessions: bool,
        /// They have too many worktrees.
        can_tidy: bool,
        /// These are looked at before the user is asked whether to delete the sessions, which takes long.
        checks_worktrees: bool,
        /// Its last run goes on.
        is_busy: bool,
        /// Its last run.
        last: Option<ScheduleRun>,
    }

    /// A session in whose folder nothing else may begin.
    struct FolderHolder {
        session: String,
        title: String,
        why: HolderState,
    }

    /// What came of a schedule.
    struct ScheduleHistory {
        id: String,
        item: ScheduleItem,
        /// Newest first.
        runs: Vec<ScheduleRun>,
    }

    struct ScheduleRun {
        /// Seconds since 1970.
        at: f64,
        /// The time that it was for, if it began long after that; in seconds since 1970.
        due: Option<f64>,
        by_hand: bool,
        /// `None` if there is none any more.
        session: Option<String>,
        result: RunResult,
        meaning: StateMeaning,
        /// The times that passed because of it.
        skipped: Vec<SkippedTimes>,
    }

    struct SkippedTimes {
        why: SkipReason,
        times: u32,
    }

    struct ScheduleProject {
        id: String,
        name: String,
        /// Why nothing can run there by itself.
        problem: Option<String>,
        /// It has no commit, so there are no worktrees.
        needs_folder: bool,
        bots: Vec<ScheduleBot>,
        /// What cannot be chosen for its worktrees, since the files of bots are there.
        refused_modes: Vec<RefusedMode>,
        /// The same for its folder.
        refused_modes_in_folder: Vec<RefusedMode>,
    }

    struct RefusedMode {
        agent: String,
        mode: AgentMode,
        /// Also if the schedule has no bot.
        without_bot: bool,
    }

    struct ScheduleBot {
        /// It comes with the project's repository.
        is_of_project: bool,
        /// The user agreed to its files before, or need not.
        is_agreed: bool,
        bot: BotItem,
        /// Whose it is, if another has the same name.
        origin: Option<String>,
        /// What a new schedule with it begins with, if the user chose an agent for it.
        with: Option<ScheduleMeans>,
    }

    struct ScheduleMeans {
        agent: String,
        model: Option<String>,
        effort: Option<String>,
    }

    struct BotChoice {
        folder: String,
        /// Not one of the user's own.
        is_of_project: bool,
    }

    struct ScheduleAgent {
        id: String,
        name: String,
        /// What it needs before it can be used.
        problem: Option<String>,
        /// Why it cannot be chosen together with a bot.
        bot_problem: Option<String>,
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
        bot: Option<BotChoice>,
        project: String,
        instruction: String,
        place: SchedulePlace,
        trigger: ScheduleTrigger,
        agent: String,
        model: Option<String>,
        effort: Option<String>,
        mode: AgentMode,
    }

    struct ScheduleRefused {
        draft: String,
        /// Where the user can change that, unless it is about all of it.
        part: Option<SchedulePart>,
        problem: String,
    }

    struct OperationDraft {
        id: String,
        name: String,
        command: String,
        kind: OperationKind,
    }

    /// Where a comment is begun. One text is kept for each.
    #[derive(Eq, Hash)]
    struct CommentPlace {
        /// The comment that it changes. `line` is then the last that the comment is about.
        id: Option<String>,
        path: String,
        side: LineSide,
        line: u32,
    }

    /// What the user is writing of a comment. Its `CommentPlace` goes with it.
    struct WrittenComment {
        first: u32,
        last: u32,
        /// The lines as they showed when it was begun, if that is known.
        code: Option<String>,
        text: String,
        mentions: Vec<BotMention>,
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
        /// The user can stop it, or keep it from beginning again once it has ended.
        can_stop: bool,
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

    struct ComingItem {
        id: String,
        name: String,
    }

    struct MissingItem {
        id: String,
        /// What did not come, and why.
        text: String,
    }

    /// [`Action::EditQueued`] puts it back into the message field.
    struct HeldItem {
        id: String,
        text: String,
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

    /// Pull requests or issues that a new session can begin with.
    struct StartPick {
        id: String,
        kind: PickKind,
        /// A number, an address or words.
        query: String,
        /// Those of an earlier query while it loads.
        items: Vec<PickItem>,
        is_loading: bool,
        /// There are more than these.
        is_cut: bool,
        /// Why there is none.
        miss: Option<PickMiss>,
        trouble: Option<GithubTrouble>,
    }

    struct PickItem {
        kind: PickKind,
        number: u32,
        title: String,
        author: String,
        /// Its name on GitHub. Empty for an issue.
        branch: String,
        state: PullState,
        is_fork: bool,
        /// The user may push to its branch.
        can_push: bool,
        /// Another session has it, which is shown instead if this one cannot begin with it.
        has_session: bool,
        /// The folder that its branch is checked out in, if no session of this project has that.
        open_in: Option<String>,
        can_begin: bool,
    }

    /// What the user may mean by what is typed.
    struct CompletionList {
        /// Where `of` is typed.
        place: ComposePlace,
        of: Completing,
        items: Vec<CompletionItem>,
    }

    struct CompletionItem {
        /// What takes the place of what is typed.
        insert: String,
        title: String,
        detail: String,
        kind: CompletionKind,
    }

    struct QuestionAnswer {
        /// Indices of the choices taken.
        choices: Vec<u32>,
        /// The user's own words; empty if there are none.
        own: String,
    }

    /// What the user has filled in for a question.
    #[derive(Default)]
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
        /// Comments on the changes that go with the next message.
        comments: u32,
        /// What others wrote on GitHub that goes with the next message.
        quotes: Vec<QuoteItem>,
        /// Files that go with the next message.
        attachments: Vec<AttachmentItem>,
        /// What is still on its way from this screen to go with them.
        coming: Vec<ComingItem>,
        /// What was to go with them and did not come.
        missing: Vec<MissingItem>,
        /// Messages that were sent and wait for what goes with them.
        held: Vec<HeldItem>,
        /// The screen is on the machine that has the files.
        can_show_files: bool,
        completion: Option<CompletionList>,
        /// While the user chooses the branch that the worktree begins at.
        branches: Option<BranchList>,
        /// While the user chooses the pull request that the worktree begins with.
        pick: Option<StartPick>,
        queue: Vec<QueuedItem>,
        queue_state: QueueState,
        progress: SessionProgress,
        /// While the agent waits to ask its model again.
        retry: Option<RetryItem>,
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
        /// A message can be sent now, if only to wait for later. What is prepared in `redo` counts
        /// as one.
        takes_message: bool,
        /// A message of the queue can be said at once.
        can_send_queued: bool,
        /// What the user can do about the work that goes on.
        stop: Option<StopItem>,
        /// The app quits once the work is done.
        departure: Option<DepartureItem>,
        /// A message reaches the agent also while an approval waits; else once its turn is over.
        hears_while_asking: bool,
        /// What is in the message field is what the user said before, and [`Action::Recall`] goes on
        /// from it.
        is_recalled: bool,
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

    /// An agent's questions, and the errand they are asked on.
    struct InquiryKey {
        errand: Option<String>,
        inquiry: String,
    }

    struct QuestionSpot {
        of: InquiryKey,
        /// Its index among those of the inquiry.
        question: u32,
    }

    /// How far the user is with the answers.
    struct InquiryState {
        of: InquiryKey,
        /// One for each question.
        answers: Vec<WrittenAnswer>,
        /// Every question has one.
        is_complete: bool,
    }

    /// What the app lets the user do about approvals of the selected session, so that nothing is
    /// answered by a press that was meant for something else.
    #[derive(Default)]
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
        inquiries: Vec<InquiryState>,
        /// The question whose choices the keys with a number take.
        at_question: Option<QuestionSpot>,
        /// Return in the empty message field answers all questions.
        return_answers: bool,
    }

    /// The other machines, for the settings. The app makes it.
    struct MachinesSnapshot {
        machines: Vec<MachineItem>,
        /// Without the list from the disk nothing can be added.
        can_add: bool,
        /// What is wrong with the list.
        problem: Option<String>,
        /// The same repository on several machines is one project in the sidebar.
        joins_copies: bool,
        adding: Option<AddedMachine>,
        check: Option<MachineCheck>,
    }

    struct MachineItem {
        id: String,
        name: String,
        /// As the user wrote it.
        address: String,
        status: MachineStatus,
        /// The status in words.
        state: String,
        /// Why it is so, or what the user can do.
        detail: Option<String>,
        /// What the user would do now.
        step: Option<MachineStep>,
        /// There is none, and to try now makes a difference.
        can_connect: bool,
    }

    /// A machine that is being added.
    struct AddedMachine {
        address: String,
        /// For the user to compare before it goes on.
        fingerprint: Option<String>,
        /// Why it was not added.
        problem: Option<String>,
    }

    /// What is known of the key of a machine in the list that is not the one from before.
    struct MachineCheck {
        id: String,
        title: String,
        message: String,
        /// The fingerprint of the key that is known.
        before: Option<String>,
        /// That of the key that the machine has now, to take its place if the user agrees.
        now: Option<String>,
        /// What the user can do in a terminal.
        command: Option<String>,
        /// Something is going on.
        is_busy: bool,
        /// To connect is what comes next.
        can_connect: bool,
    }

    /// What the user can give along with a report of a problem. The app makes it.
    struct ReportSnapshot {
        /// All of it, as it is copied.
        text: String,
        /// The log is in it.
        has_log: bool,
        /// How far back the log goes.
        hours: u32,
    }

    /// Starting over from a message, or undoing that, before it is done.
    struct RedoItem {
        id: String,
        undoes: bool,
        /// The files are taken back too.
        files: bool,
        can_files: bool,
        state: RedoState,
        /// It can be done now, if only to stop the agent and see what changes.
        can_do: bool,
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
        /// The user can stop it and nothing else.
        can_stop: bool,
        /// The agent and the model it is done with, if they are others than the session's.
        with: Option<String>,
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
        /// As in [`ChatSnapshot`].
        can_show_files: bool,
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
        /// What the file is known by.
        path: String,
        /// The path as it is shown.
        name: String,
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
        /// What the file is known by.
        path: String,
        /// The path as it is shown.
        name: String,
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
        /// What the file is known by.
        path: String,
        /// The path as it is shown.
        name: String,
        /// Where a renamed file was, as it is shown.
        old_name: Option<String>,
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
        /// The path as it is shown.
        name: String,
        side: LineSide,
        first: u32,
        last: u32,
        /// The lines as they showed when it was begun.
        code: String,
        text: String,
        mentions: Vec<BotMention>,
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
        /// Where there are changes, if there are none in `scope`.
        elsewhere: Option<ChangesScope>,
        comments: Vec<CommentItem>,
        /// Comments being written whose lines are not in the folder any more as they showed.
        outdated: Vec<CommentPlace>,
    }
    }
    enums {
    enum MachineStatus {
        /// For the first time.
        Connecting,
        Reconnecting,
        Connected,
        /// The host has not answered for a while.
        Late,
        /// The user stopped the host there.
        Resting,
        /// Nothing happens until the user does something.
        Failed,
        /// Its key is not the one that is known.
        Doubted,
    }

    enum MachineStep {
        Connect,
        /// Has the host start there.
        Start,
        /// Looks at the key.
        Check,
    }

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

    enum BotSymbol {
        Sparkles,
        Glasses,
        Beacon,
        Hammer,
        Ladybug,
        Checklist,
        Document,
        Shield,
        Wand,
        Magnifier,
        Box,
        Brush,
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

    /// How the sessions are arranged.
    enum SidebarTab { Inbox, Projects }

    enum SidebarGroup { NeedsYou, Done, Working, Sessions, Inactive, Archived, Bots }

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

    enum UsageSpan { FiveHours, Week, Month }

    enum LimitState {
        Reached,
        Booked,
        /// It was booked when the app quit.
        Asks,
        GaveUp,
    }

    enum StopItem {
        Stop,
        /// It was stopped, and has time to end.
        Stopping,
        /// It did not end in that time.
        Force,
    }

    enum CompletionKind {
        Command,
        File,
        Folder,
        Bot { bot: PointedBot },
    }

    enum WorktreeNote {
        /// `at` is in seconds since 1970.
        Cleared { at: f64 },
        Told { text: String },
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

    enum ScheduleTrigger {
        /// So many minutes apart.
        Every { minutes: u32 },
        /// Days count from Monday, which is 0. The time is in minutes since midnight.
        Days { days: Vec<u32>, at: u32 },
        /// In seconds since 1970.
        Once { at: i64 },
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

    #[derive(Copy, Eq)]
    enum PutAwayKind { Archived, Snoozed }

    #[derive(Copy, Eq)]
    enum PickKind { Pulls, Issues }

    enum PickMiss {
        Nothing {},
        NoSuch { number: u32 },
        /// The address is of another repository.
        Elsewhere {},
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
    }

    /// Why a time passed without a run.
    enum SkipReason {
        /// The run before still went on.
        Running,
        /// The run before waited for the user.
        Waiting,
        /// The user went on in its session.
        InUse,
    }

    /// Why nothing else may begin in the folder of a session. `LeftRunning` if only commands go on
    /// that its agent left in the background.
    enum HolderState { Working, Waiting, LeftRunning }

    /// Where the sessions of a schedule work.
    enum SchedulePlace { Worktree, Folder }

    /// What the user decides about a schedule.
    enum SchedulePart { Instruction, Project, Place, Time, Agent, Mode }

    enum WatchMark { Quiet, Working, AwaitsPush, Paused, Stuck, Ended }

    enum SnoozeUntil { Hour, Tomorrow, NextWeek, Choose }

    /// What can be done to several sessions at once.
    enum OnSessions {
        MarkUnread {},
        Archive {},
        Unarchive {},
        Snooze { until: SnoozeUntil },
        EndSnooze {},
        /// Asks once for all.
        Delete {},
    }

    enum PullState { Draft, Open, Merged, Closed }

    /// What GitHub says about merging.
    enum MergeStanding { Merged, Closed, Draft, Ready, Blocked, Behind, Conflicts, Checking, Unclear }

    #[derive(Copy, Eq)]
    enum MergeMethod { Merge, Squash, Rebase }

    /// Where the user says something about a pull request.
    #[derive(Eq, Hash)]
    enum PostTo {
        /// A comment on the whole.
        Pull,
        /// A `PullTalk` with a thread.
        Talk { id: String },
    }

    #[derive(Copy, Eq)]
    enum RerunObstacle {
        /// Its workflow has not ended.
        Running,
        /// GitHub does it only for a while after the first run.
        TooOld,
        NoPermission,
    }

    enum RerunState {
        Starting,
        /// GitHub does it, and may not show it yet.
        Started,
        Refused { why: RerunObstacle },
        /// Nothing was done, as the check has not failed any more.
        Changed,
        /// It is not known whether GitHub does it.
        Unclear,
        Failed { trouble: GithubTrouble },
    }

    #[derive(Copy, Eq)]
    enum PostObstacle {
        /// The pull request was merged or closed.
        Ended,
        /// The thread was not found.
        Gone,
        /// Only people who can write to the repository can comment.
        Locked,
        NoPermission,
    }

    enum PostState {
        Posting,
        Resolving,
        /// Takes back that the thread is resolved.
        Reopening,
        /// Nothing was written.
        Refused { why: PostObstacle },
        /// It is in a review that the user began on GitHub, and nobody else sees it before they
        /// send that.
        InReview,
        /// It is not known whether GitHub has it. The text is still the user's to send.
        Unclear,
        NotPosted { trouble: GithubTrouble },
        NotSettled { trouble: GithubTrouble },
    }

    enum PullWork {
        /// The user is asked after that.
        Looking,
        Merging,
        EndingDraft,
        /// Nothing was done, as the pull request changed.
        Changed,
        /// It is not known whether GitHub did it.
        Unclear,
        /// GitHub did it, and is asked what there is now.
        Merged,
        DraftEnded,
        NotMerged { trouble: GithubTrouble },
        StillDraft { trouble: GithubTrouble },
    }

    enum MergeHurdle {
        Failed { names: String },
        /// Checks that were cancelled or wait for a person.
        Held { names: String },
        Running { names: String },
        /// Nothing has begun them.
        Missing { names: String },
        ChangesRequested { names: String },
        LacksApproval,
        Unresolved { count: u32 },
    }

    enum MergeNote {
        NoPermission,
        /// The base branch takes changes from a queue only.
        Queue,
        /// GitHub merges it as soon as its rules allow.
        MergesItself,
    }

    enum FoldReason { Resolved, Outdated, Hidden }

    enum PullNews {
        Commits { count: u32 },
        /// The commits are others, or too many came to tell.
        Unclear,
    }

    enum PullLog {
        Reading,
        /// The lines up to the last error.
        Read { text: String, cut: bool },
        Failed { trouble: GithubTrouble },
    }

    /// `Held` is for checks that were cancelled or wait for a person.
    enum ChecksState { None, Pending, Passed, Held, Failed }

    /// What the user can do about a branch.
    #[derive(Copy, Eq)]
    enum Step {
        Commit,
        CommitAndPush,
        CommitAndCreatePull,
        Push,
        PushAndCreatePull,
        /// Pushes what is not pushed yet, but commits nothing.
        CreatePull,
        FixChecks,
        ResolveConflicts,
        /// Brings what is new in the base branch into this one.
        UpdateBranch,
    }

    /// Why a step cannot be taken now.
    #[derive(Copy, Eq)]
    enum StepObstacle {
        NoChanges,
        /// There is no remote.
        Nowhere,
        /// The branch is of a pull request that the user may not push to.
        NoAccess,
        NothingToPush,
        NoCommits,
        /// A pull request is not made from this branch.
        MainBranch,
        HasPull,
        /// GitHub did not tell whether there is a pull request.
        Unknown,
        Pushing,
        Working,
        /// It waits in the queue already.
        Queued,
        /// The agent would not hear it.
        Closed,
    }

    enum TroubleKind { Missing, SignedOut, NoAnswer }

    /// What is known about a program.
    enum ProgramState { Unknown, Usable, Missing, TooOld, SignedOut, Unclear }

    enum SetupKind { Install, Update, SignIn }

    enum AgentMode { Ask, AcceptEdits, Auto, Full }

    /// Edits, only those in the session's folder, or also commands in a sandbox.
    enum AcceptedWork { Edits, EditsInFolder, Sandboxed }

    enum NotificationSetting { Answers, Done, Failures, Sound }

    /// Whether a session's agent leaves work to workers.
    enum DelegationChoice { Off, Auto, Always }

    enum WorkKind else Unknown {
        Command,
        Edit,
        Read,
        Search,
        Memory,
        /// A tool that the app has no word of its own for.
        Other,
        /// Never sent.
        Unknown,
    }

    enum WorkStatus { Running, Done, Failed }

    enum ChatRow else Unreadable {
        /// `quotes` went with `text` and are not in it.
        User { id: u32, text: String, mentions: Vec<BotMention>, attachments: Vec<AttachmentItem>, quotes: Vec<QuoteItem>, can_redo: bool },
        /// The user started over here.
        Redone { id: u32, can_undo: bool },
        /// The agent put a summary in the place of what was before.
        Compacted { id: u32 },
        /// What the app itself asked of the agent.
        App { id: u32, text: String, reason: AppReason },
        Assistant { id: u32, text: String, streaming: bool },
        /// `has_failed`: the last call did. One before it is no matter, as the agent went on after it.
        Work { id: u32, summary: String, has_failed: bool, is_open: bool, entries: Vec<WorkEntry> },
        Errand { id: u32, errand: ErrandItem },
        Interrupted { id: u32, by: Interruption, can_continue: bool },
        /// With `resets_at`, in seconds since 1970, the usage limit is the reason, and there is no
        /// `text`.
        Failed { id: u32, text: String, resets_at: Option<f64>, remedy: Option<Remedy>, failure: Failure },
        /// A new conversation goes on from here, and was told `text` of the one before.
        Renewed { id: u32, text: String, turns: u32 },
        /// `file` is the page of the bot's memory that has more, if there is more.
        Remembered { id: u32, note: String, file: Option<String> },
        NotRemembered { id: u32, note: String, reason: String },
        /// What waited in the queue was not said to the agent.
        NotAsked { id: u32, text: String },
        /// The agent goes on without the workers that it should have.
        NoWorkers { id: u32, text: String },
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

    /// What the user can do about a turn that failed.
    enum Remedy {
        /// The agent has to be installed, updated or signed in to first.
        SetUp { agent: String },
        /// The folder of the project is gone.
        ChooseFolder { project: String },
    }

    /// What can be open at the right of the chat, one at a time.
    enum SidePanel { Changes, Errand, Pull }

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
        /// Git writes files in the folder for starting over, and the agent begins after that. With
        /// its process if Redshift began it before it was ended.
        Written { process: Option<u32> },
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

    #[derive(Copy, Eq, Hash)]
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
        Comment { place: CommentPlace, comment: Option<WrittenComment> },
        /// One for each question, or none yet.
        Answers { errand: Option<String>, inquiry: String, answers: Vec<WrittenAnswer> },
        /// What is to be said on GitHub. `pull` is the `key` of a `PullPage`.
        Reply { pull: String, to: PostTo, text: String },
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
    enum Action else Unknown {
        AddProject,
        RemoveProject { project: String },
        /// Its folder was moved.
        ChooseProjectFolder { project: String },
        RevealProject { project: String },
        SetExpanded { project: String, on: bool },
        SelectSession { session: String },
        /// In the current project without `project`. One that is on a screen and that nothing was
        /// said in is taken as it is, but for a `bot` or `in_folder`.
        NewSession { project: Option<String>, bot: Option<String>, in_folder: bool },
        DeleteSession { session: String },
        AskToRename { session: String },
        RevealSession { session: String },
        /// Copies the path of the folder it works in.
        CopyFolder { session: String },
        /// It stays unread until the user selects it again.
        MarkUnread { session: String },
        SetArchived { session: String, on: bool },
        SetArchiveExpanded { project: String, on: bool },
        SetInactiveExpanded { project: String, on: bool },
        /// Of the inbox, and of the bots in both tabs.
        SetGroupExpanded { group: SidebarGroup, on: bool },
        /// Keeps the session in the list although its pull request is merged.
        KeepSession { session: String, pull: u32 },
        Snooze { session: String, until: SnoozeUntil },
        EndSnooze { session: String },
        /// Has the sessions of the `PutAwayNotice` as they were before.
        UndoPutAway { id: String },
        /// To those that it can be done to, by the same rules as to one.
        DoToSessions { sessions: Vec<String>, what: OnSessions },
        /// Picks the session in the sidebar, or not any more. With `extends` all from the last one that
        /// was picked. The app does this, and the next three.
        PickSession { session: String, extends: bool },
        /// Extends what is picked to the session below, or above.
        PickBeside { forward: bool },
        LeavePicked,
        DoToPicked { what: OnSessions },
        /// Goes to the session, with its pull request beside it. The app does this.
        ShowPull { session: String },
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
        SaveBot { draft: String, project: Option<String>, bot: Option<String>, mark: Option<String>, name: String, body: String, symbol: BotSymbol, agent: Option<BotAgent> },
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
        /// Puts what the user said before into the message field, if nothing else is there: the
        /// message before the one that is there, or the one after it.
        Recall { session: String, earlier: bool },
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
        /// The user took a choice, or took it back where there can be several. Only for the app, as the
        /// next five.
        TakeChoice { session: String, at: QuestionSpot, choice: u32 },
        /// The same by a key with a number, which counts from 1, for the question that it is about.
        PickChoice { session: String, number: u32 },
        WriteOwnAnswer { session: String, at: QuestionSpot, own: String },
        /// The keyboard came to a question, or left it.
        FocusQuestion { session: String, at: QuestionSpot, on: bool },
        /// The user goes to the question after the one that the keys are about, or before it.
        TurnToQuestion { session: String, forward: bool },
        /// Answers an inquiry. Without one, Return in the message field does, which is for all.
        SubmitAnswers { session: String, of: Option<InquiryKey> },
        /// An input method began to compose a text in a field, or ended that. Only for the app.
        Compose { session: String, place: ComposePlace, on: bool },
        /// Asks for `completion`; without `of`, ends it.
        Complete { session: String, place: ComposePlace, of: Option<Completing> },
        /// Lets the user choose files.
        ChooseFiles { session: String },
        Attach { session: String, paths: Vec<String> },
        /// An image from the pasteboard, in Base64. Only for the app, which sends it with the next one.
        AttachImage { session: String, data: String },
        /// An image comes from this screen to go with the message. Its bytes follow by themselves, and it
        /// keeps the ID when it has to be sent again.
        Bring { session: String, id: String },
        /// The user does not want that any more, or saw that it did not come.
        StopBringing { session: String, id: String },
        RemoveAttachment { session: String, path: String },
        /// Shows what is in a file that goes or went with a message.
        ShowAttachment { session: String, path: String },
        /// The same of a file in the session's folder. `place` is as the agent wrote it.
        ShowFile { session: String, place: String },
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
        /// Asks for the pull requests or issues that `query` finds; without it, ends that.
        PickStart { session: String, kind: PickKind, query: Option<String> },
        /// One of `pick`: a pull request for a worktree of its own, or an issue, which goes with the
        /// first message. That ends the list.
        StartWith { session: String, number: u32 },
        /// Lists them in a new session of the project that is shown.
        BeginFromGithub {},
        /// Shows all schedules, or those of a bot, which is one of the user's own without `project`.
        ShowSchedules { project: Option<String>, bot: Option<String> },
        /// Opens the sheet of a schedule, or of a new one.
        EditSchedule { schedule: Option<String> },
        /// Closes that sheet, or the one with the runs.
        CloseSchedule { sheet: String },
        /// Opens the sheet with the runs of a schedule.
        ShowScheduleHistory { schedule: String },
        SaveSchedule { draft: ScheduleDraft },
        SetScheduleOn { schedule: String, on: bool },
        /// Now, whether it is on or not.
        RunSchedule { schedule: String },
        DeleteSchedule { schedule: String },
        /// Deletes its sessions that were seen and have no changes left.
        TidySchedule { schedule: String },
        /// Shows the files of its bot, to agree to them.
        ReviewScheduledBot { schedule: String },
        /// The same for a bot of a project that is chosen in the sheet of a schedule.
        ReviewChosenBot { project: String, bot: String },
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
        /// Puts what the user selected in a shell into the message of its session.
        QuoteShell { shell: String, text: String },
        ToggleTerminal,
        /// Shows what a bot does or did.
        ShowErrand { session: String, errand: String },
        /// Shows or hides the changes that the bot was given.
        ShowGiven { session: String, errand: String, on: bool },
        CloseErrand,
        SetDelegation { session: String, delegation: DelegationChoice },
        /// Stops the bot or the worker on this errand and nothing else.
        StopErrand { session: String, errand: String },
        /// Lets the agent hear of its workers again after it did many times.
        ContinueRequest { session: String },
        /// Asks the agent to commit, and so on.
        TakeStep { session: String, step: Step },
        /// Looks again whether GitHub can be asked.
        CheckGithub,
        /// In the browser.
        OpenPull { session: String },
        /// The page of a check, in the browser.
        OpenCheck { session: String, page: String },
        /// In the browser.
        OpenPullComment { session: String, comment: String },
        /// Shows the log of the check with that page in place of another one, or hides it.
        ToggleCheckLog { session: String, page: String },
        /// Has GitHub run the failed check with that page again, and all that failed with it.
        RerunCheck { session: String, number: u32, page: String },
        /// Shows another pull request of the same branch from now on.
        ChoosePull { session: String, repository: String, number: u32 },
        /// Asks the user first, every time.
        MergePull { session: String, number: u32, method: MergeMethod },
        /// Says on GitHub that it is no draft any more.
        EndDraft { session: String, number: u32 },
        /// Says something on GitHub. The user is shown the text and asked first, every time.
        PostToPull { session: String, number: u32, to: PostTo, text: String },
        /// Resolves a thread, or opens it again.
        SettleTalk { session: String, number: u32, talk: String, resolved: bool },
        /// Puts a `PullTalk` into the next message. Nothing is sent by that.
        QuoteTalk { session: String, talk: String },
        RemoveQuote { session: String, quote: String },
        TogglePull,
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
        /// A new comment if `place` has no `id`.
        SaveComment { session: String, place: CommentPlace, first: u32, last: u32, code: Option<String>, text: String, mentions: Vec<BotMention> },
        DeleteComment { session: String, id: String },
        DeleteComments { session: String },
        /// The app finds it.
        NextWaiting,
        /// The next session that an agent waits for the user in.
        NextAsking,
        /// Does not quit once the work is done. The app does it.
        CancelDeparture,
        /// Quits before the work is done. The app does it.
        DepartNow,
        /// The next session that the sidebar shows, or the one before. The app finds it.
        SelectBeside { forward: bool },
        ToggleSidebar,
        ShowPlace { place: SidebarPlace },
        /// Takes the place of the schedules too. The app does it, and the host only the latter.
        ArrangeSidebar { tab: SidebarTab },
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
        /// The app does this and all about other machines. It takes the place of one that is being added.
        AddMachine { address: String },
        /// The user compared the key that was shown, which is this one.
        AgreeToMachine { fingerprint: String },
        StopAddingMachine,
        RenameMachine { machine: String, name: String },
        /// Work on it goes on.
        RemoveMachine { machine: String },
        ConnectMachine { machine: String },
        StartMachine { machine: String },
        /// Looks at its key, which is not the one that is known.
        CheckMachine { machine: String },
        /// The user compared this key, which takes the place of the one that is known.
        ReplaceMachineKey { fingerprint: String },
        StopCheckingMachine,
        /// Whether the same repository on several machines is one project.
        JoinCopies { on: bool },
        /// Ends a host that does not answer, if the user agrees, and starts another. The app does it.
        RestartHost,
        /// Whether the log is in the report. The app does this and the next two.
        IncludeLog { on: bool },
        /// `opens` is whether the page for a new issue opens then.
        CopyReport { opens: bool },
        CloseReport,
        /// Lets the session go on once its usage limit is reset, or now if it was.
        ResumeAfterLimit { session: String },
        /// Does not wait for the reset. What is booked stays if the limit is not over.
        TryAtLimit { session: String },
        CancelResume { session: String },
        /// The user looks at how much is used.
        ReadUsage,
        /// Never sent.
        #[serde(other)]
        Unknown,
    }
    }
}

impl ChatRow {
    /// Higher than those of the rows before.
    pub fn id(&self) -> u32 {
        match self {
            Self::User { id, .. }
            | Self::Redone { id, .. }
            | Self::Compacted { id }
            | Self::App { id, .. }
            | Self::Assistant { id, .. }
            | Self::Work { id, .. }
            | Self::Errand { id, .. }
            | Self::Interrupted { id, .. }
            | Self::Failed { id, .. }
            | Self::Renewed { id, .. }
            | Self::Remembered { id, .. }
            | Self::NotRemembered { id, .. }
            | Self::NotAsked { id, .. }
            | Self::NoWorkers { id, .. }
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
    Comment {
        place: CommentPlace,
    },
    Answers {
        errand: Option<String>,
        inquiry: String,
    },
    Reply {
        pull: String,
        to: PostTo,
    },
}

impl Action {
    /// The session and the field of which it sends what the user wrote.
    #[must_use]
    pub fn sends(&self) -> Option<(String, Field)> {
        let (session, field) = match self {
            Self::Send { session, .. } | Self::Queue { session, .. } => (session, Field::Message),
            Self::Redo { session, redo, .. } => (session, Field::Again { redo: redo.clone() }),
            Self::SaveComment { session, place, .. } => {
                let place = place.clone();
                (session, Field::Comment { place })
            }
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
            Self::Comment { place, .. } => Field::Comment {
                place: place.clone(),
            },
            Self::Answers {
                errand, inquiry, ..
            } => Field::Answers {
                errand: errand.clone(),
                inquiry: inquiry.clone(),
            },
            Self::Reply { pull, to, .. } => Field::Reply {
                pull: pull.clone(),
                to: to.clone(),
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
            Self::Comment { place, .. } => Self::Comment {
                place: place.clone(),
                comment: None,
            },
            Self::Answers {
                errand, inquiry, ..
            } => Self::Answers {
                errand: errand.clone(),
                inquiry: inquiry.clone(),
                answers: Vec::new(),
            },
            Self::Reply { pull, to, .. } => Self::Reply {
                pull: pull.clone(),
                to: to.clone(),
                text: String::new(),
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

impl From<BotSymbol> for redshift_core::workspace::Symbol {
    fn from(symbol: BotSymbol) -> Self {
        match symbol {
            BotSymbol::Sparkles => Self::Sparkles,
            BotSymbol::Glasses => Self::Glasses,
            BotSymbol::Beacon => Self::Beacon,
            BotSymbol::Hammer => Self::Hammer,
            BotSymbol::Ladybug => Self::Ladybug,
            BotSymbol::Checklist => Self::Checklist,
            BotSymbol::Document => Self::Document,
            BotSymbol::Shield => Self::Shield,
            BotSymbol::Wand => Self::Wand,
            BotSymbol::Magnifier => Self::Magnifier,
            BotSymbol::Box => Self::Box,
            BotSymbol::Brush => Self::Brush,
        }
    }
}

impl From<redshift_core::sidebar::Tab> for SidebarTab {
    fn from(tab: redshift_core::sidebar::Tab) -> Self {
        use redshift_core::sidebar::Tab;
        match tab {
            Tab::Inbox => Self::Inbox,
            Tab::Projects => Self::Projects,
        }
    }
}

impl From<SidebarTab> for redshift_core::sidebar::Tab {
    fn from(tab: SidebarTab) -> Self {
        match tab {
            SidebarTab::Inbox => Self::Inbox,
            SidebarTab::Projects => Self::Projects,
        }
    }
}

impl From<redshift_core::sidebar::Heading> for SidebarGroup {
    fn from(heading: redshift_core::sidebar::Heading) -> Self {
        use redshift_core::sidebar::Heading;
        match heading {
            Heading::NeedsYou => Self::NeedsYou,
            Heading::Done => Self::Done,
            Heading::Working => Self::Working,
            Heading::Sessions => Self::Sessions,
            Heading::Inactive => Self::Inactive,
            Heading::Archived => Self::Archived,
            Heading::Bots => Self::Bots,
        }
    }
}

impl From<SidebarGroup> for redshift_core::sidebar::Heading {
    fn from(group: SidebarGroup) -> Self {
        match group {
            SidebarGroup::NeedsYou => Self::NeedsYou,
            SidebarGroup::Done => Self::Done,
            SidebarGroup::Working => Self::Working,
            SidebarGroup::Sessions => Self::Sessions,
            SidebarGroup::Inactive => Self::Inactive,
            SidebarGroup::Archived => Self::Archived,
            SidebarGroup::Bots => Self::Bots,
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
}
