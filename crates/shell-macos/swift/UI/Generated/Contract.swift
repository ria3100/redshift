// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Generated from crates/protocol/src/contract.rs by `cargo test`; do not edit.

import Foundation

nonisolated public struct BotItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var symbol: BotSymbol

    public init(id: String, name: String, symbol: BotSymbol) {
        self.id = id
        self.name = name
        self.symbol = symbol
    }
}

nonisolated public struct PointedBot: Codable, Hashable, Sendable {
    public var bot: BotItem
    public var ofProject: Bool

    public init(bot: BotItem, ofProject: Bool) {
        self.bot = bot
        self.ofProject = ofProject
    }
}

nonisolated public struct BotMention: Codable, Hashable, Sendable {
    public var at: UInt32
    public var bot: PointedBot

    public init(at: UInt32, bot: PointedBot) {
        self.at = at
        self.bot = bot
    }
}

nonisolated public struct BotEntry: Codable, Hashable, Sendable {
    public var project: String?
    public var bot: BotItem
    public var origin: String?
    public var description: String
    public var problem: String?

    public init(project: String?, bot: BotItem, origin: String?, description: String, problem: String?) {
        self.project = project
        self.bot = bot
        self.origin = origin
        self.description = description
        self.problem = problem
    }
}

nonisolated public struct BotSheet: Codable, Hashable, Sendable {
    public var id: String
    public var purpose: BotSheetPurpose
    public var project: String?
    public var mark: String
    public var bot: BotItem
    public var body: String
    public var path: String
    public var files: [String]
    public var shown: UInt32
    public var text: String
    public var agent: BotAgent?

    public init(id: String, purpose: BotSheetPurpose, project: String?, mark: String, bot: BotItem, body: String, path: String, files: [String], shown: UInt32, text: String, agent: BotAgent?) {
        self.id = id
        self.purpose = purpose
        self.project = project
        self.mark = mark
        self.bot = bot
        self.body = body
        self.path = path
        self.files = files
        self.shown = shown
        self.text = text
        self.agent = agent
    }
}

nonisolated public struct BotAgent: Codable, Hashable, Sendable {
    public var agent: String
    public var model: String?

    public init(agent: String, model: String?) {
        self.agent = agent
        self.model = model
    }
}

nonisolated public struct BotAgentItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var problem: String?
    public var models: [ModelItem]

    public init(id: String, name: String, problem: String?, models: [ModelItem]) {
        self.id = id
        self.name = name
        self.problem = problem
        self.models = models
    }
}

nonisolated public struct MemorySheet: Codable, Hashable, Sendable {
    public var id: String
    public var bot: BotItem
    public var path: String
    public var pages: [MemoryPage]
    public var problem: String?

    public init(id: String, bot: BotItem, path: String, pages: [MemoryPage], problem: String?) {
        self.id = id
        self.bot = bot
        self.path = path
        self.pages = pages
        self.problem = problem
    }
}

nonisolated public struct MemoryPage: Codable, Hashable, Sendable {
    public var file: String
    public var text: String

    public init(file: String, text: String) {
        self.file = file
        self.text = text
    }
}

nonisolated public struct BotSaved: Codable, Hashable, Sendable {
    public var id: String
    public var draft: String
    public var problem: String?

    public init(id: String, draft: String, problem: String?) {
        self.id = id
        self.draft = draft
        self.problem = problem
    }
}

nonisolated public struct SessionItem: Codable, Hashable, Sendable {
    public var id: String
    public var project: String
    public var title: String
    public var status: SessionStatus
    public var meaning: StateMeaning?
    public var needsUser: Bool
    public var canMarkUnread: Bool
    public var canArchive: Bool
    public var canSnooze: Bool
    public var waitingFor: String?
    public var question: String?
    public var branch: String?
    public var place: SessionPlace
    public var pull: PullMark?
    public var changedAt: Double
    public var snoozedUntil: Double?
    public var agent: String?
    public var bot: BotItem?
    public var operation: OperationMark?
    public var workers: UInt32
    public var archived: Bool
    public var canDelete: Bool
    public var archiveStops: Bool
    public var canRename: Bool
    public var hasFolder: Bool
    public var canReveal: Bool

    public init(id: String, project: String, title: String, status: SessionStatus, meaning: StateMeaning?, needsUser: Bool, canMarkUnread: Bool, canArchive: Bool, canSnooze: Bool, waitingFor: String?, question: String?, branch: String?, place: SessionPlace, pull: PullMark?, changedAt: Double, snoozedUntil: Double?, agent: String?, bot: BotItem?, operation: OperationMark?, workers: UInt32, archived: Bool, canDelete: Bool, archiveStops: Bool, canRename: Bool, hasFolder: Bool, canReveal: Bool) {
        self.id = id
        self.project = project
        self.title = title
        self.status = status
        self.meaning = meaning
        self.needsUser = needsUser
        self.canMarkUnread = canMarkUnread
        self.canArchive = canArchive
        self.canSnooze = canSnooze
        self.waitingFor = waitingFor
        self.question = question
        self.branch = branch
        self.place = place
        self.pull = pull
        self.changedAt = changedAt
        self.snoozedUntil = snoozedUntil
        self.agent = agent
        self.bot = bot
        self.operation = operation
        self.workers = workers
        self.archived = archived
        self.canDelete = canDelete
        self.archiveStops = archiveStops
        self.canRename = canRename
        self.hasFolder = hasFolder
        self.canReveal = canReveal
    }
}

nonisolated public struct OperationMark: Codable, Hashable, Sendable {
    public var state: OperationMarkState
    public var names: String

    public init(state: OperationMarkState, names: String) {
        self.state = state
        self.names = names
    }
}

nonisolated public struct ProjectItem: Codable, Hashable, Sendable {
    public var main: ProjectCopy
    public var others: [ProjectCopy]
    public var marksRows: Bool
    public var monogram: String
    public var icon: ListedIcon?
    public var expanded: Bool
    public var sessions: SessionList
    public var inactive: SessionList
    public var archived: SessionList

    public init(main: ProjectCopy, others: [ProjectCopy], marksRows: Bool, monogram: String, icon: ListedIcon?, expanded: Bool, sessions: SessionList, inactive: SessionList, archived: SessionList) {
        self.main = main
        self.others = others
        self.marksRows = marksRows
        self.monogram = monogram
        self.icon = icon
        self.expanded = expanded
        self.sessions = sessions
        self.inactive = inactive
        self.archived = archived
    }
}

nonisolated public struct ProjectCopy: Codable, Hashable, Sendable {
    public var machine: String?
    public var id: String
    public var name: String
    public var path: String
    public var checksWorktrees: Bool
    public var canRemove: Bool
    public var isMissing: Bool

    public init(machine: String?, id: String, name: String, path: String, checksWorktrees: Bool, canRemove: Bool, isMissing: Bool) {
        self.machine = machine
        self.id = id
        self.name = name
        self.path = path
        self.checksWorktrees = checksWorktrees
        self.canRemove = canRemove
        self.isMissing = isMissing
    }
}

nonisolated public struct ListedIcon: Codable, Hashable, Sendable {
    public var machine: String?
    public var id: String

    public init(machine: String?, id: String) {
        self.machine = machine
        self.id = id
    }
}

nonisolated public struct SessionList: Codable, Hashable, Sendable {
    public var expanded: Bool
    public var count: UInt32
    public var rows: [ListedSession]

    public init(expanded: Bool, count: UInt32, rows: [ListedSession]) {
        self.expanded = expanded
        self.count = count
        self.rows = rows
    }
}

nonisolated public struct ListedSession: Codable, Hashable, Sendable {
    public var machine: String?
    public var item: SessionItem
    public var isPicked: Bool

    public init(machine: String?, item: SessionItem, isPicked: Bool) {
        self.machine = machine
        self.item = item
        self.isPicked = isPicked
    }
}

nonisolated public struct PickedSessions: Codable, Hashable, Sendable {
    public var count: UInt32
    public var canMarkUnread: UInt32
    public var canArchive: UInt32
    public var canUnarchive: UInt32
    public var canSnooze: UInt32
    public var canEndSnooze: UInt32
    public var canDelete: UInt32
    public var archiveStops: Bool

    public init(count: UInt32, canMarkUnread: UInt32, canArchive: UInt32, canUnarchive: UInt32, canSnooze: UInt32, canEndSnooze: UInt32, canDelete: UInt32, archiveStops: Bool) {
        self.count = count
        self.canMarkUnread = canMarkUnread
        self.canArchive = canArchive
        self.canUnarchive = canUnarchive
        self.canSnooze = canSnooze
        self.canEndSnooze = canEndSnooze
        self.canDelete = canDelete
        self.archiveStops = archiveStops
    }
}

nonisolated public struct ListedBot: Codable, Hashable, Sendable {
    public var machine: String?
    public var entry: BotEntry

    public init(machine: String?, entry: BotEntry) {
        self.machine = machine
        self.entry = entry
    }
}

nonisolated public struct ListedSchedule: Codable, Hashable, Sendable {
    public var machine: String?
    public var item: ScheduleItem

    public init(machine: String?, item: ScheduleItem) {
        self.machine = machine
        self.item = item
    }
}

nonisolated public struct ListedSchedules: Codable, Hashable, Sendable {
    public var onlyBot: String?
    public var items: [ListedSchedule]
    public var isLost: Bool

    public init(onlyBot: String?, items: [ListedSchedule], isLost: Bool) {
        self.onlyBot = onlyBot
        self.items = items
        self.isLost = isLost
    }
}

nonisolated public struct SidebarMachine: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var label: String

    public init(id: String, name: String, label: String) {
        self.id = id
        self.name = name
        self.label = label
    }
}

nonisolated public struct SidebarHost: Codable, Hashable, Sendable {
    public var machine: String?
    public var isAway: Bool
    public var project: String?
    public var botsFolder: String
    public var botSaved: BotSaved?
    public var botAgents: [BotAgentItem]

    public init(machine: String?, isAway: Bool, project: String?, botsFolder: String, botSaved: BotSaved?, botAgents: [BotAgentItem]) {
        self.machine = machine
        self.isAway = isAway
        self.project = project
        self.botsFolder = botsFolder
        self.botSaved = botSaved
        self.botAgents = botAgents
    }
}

nonisolated public struct HostSheets: Codable, Hashable, Sendable {
    public var machine: String?
    public var isAway: Bool
    public var bot: BotSheet?
    public var schedule: ScheduleSheet?
    public var history: ScheduleHistory?
    public var memory: MemorySheet?
    public var commands: CommandSheet?

    public init(machine: String?, isAway: Bool, bot: BotSheet?, schedule: ScheduleSheet?, history: ScheduleHistory?, memory: MemorySheet?, commands: CommandSheet?) {
        self.machine = machine
        self.isAway = isAway
        self.bot = bot
        self.schedule = schedule
        self.history = history
        self.memory = memory
        self.commands = commands
    }
}

nonisolated public struct InboxList: Codable, Hashable, Sendable {
    public var group: SidebarGroup
    public var list: SessionList

    public init(group: SidebarGroup, list: SessionList) {
        self.group = group
        self.list = list
    }
}

nonisolated public struct IconsSnapshot: Codable, Hashable, Sendable {
    public var icons: [IconImage]

    public init(icons: [IconImage]) {
        self.icons = icons
    }
}

nonisolated public struct IconImage: Codable, Hashable, Sendable {
    public var id: String
    public var png: String

    public init(id: String, png: String) {
        self.id = id
        self.png = png
    }
}

nonisolated public struct SidebarSnapshot: Codable, Hashable, Sendable {
    public var machines: [SidebarMachine]
    public var tab: SidebarTab
    public var othersWait: Bool
    public var inbox: [InboxList]
    public var botsExpanded: Bool
    public var bots: [ListedBot]
    public var hosts: [SidebarHost]
    public var sheets: HostSheets
    public var place: SidebarPlace
    public var scheduleTrouble: Bool
    public var schedules: ListedSchedules?
    public var projects: [ProjectItem]
    public var selectedMachine: String?
    public var selected: String?
    public var picked: PickedSessions?

    public init(machines: [SidebarMachine], tab: SidebarTab, othersWait: Bool, inbox: [InboxList], botsExpanded: Bool, bots: [ListedBot], hosts: [SidebarHost], sheets: HostSheets, place: SidebarPlace, scheduleTrouble: Bool, schedules: ListedSchedules?, projects: [ProjectItem], selectedMachine: String?, selected: String?, picked: PickedSessions?) {
        self.machines = machines
        self.tab = tab
        self.othersWait = othersWait
        self.inbox = inbox
        self.botsExpanded = botsExpanded
        self.bots = bots
        self.hosts = hosts
        self.sheets = sheets
        self.place = place
        self.scheduleTrouble = scheduleTrouble
        self.schedules = schedules
        self.projects = projects
        self.selectedMachine = selectedMachine
        self.selected = selected
        self.picked = picked
    }
}

nonisolated public struct PutAwayNotice: Codable, Hashable, Sendable {
    public var id: String
    public var kind: PutAwayKind
    public var count: UInt32
    public var stopped: Bool
    public var kept: UInt32
    public var left: UInt32?

    public init(id: String, kind: PutAwayKind, count: UInt32, stopped: Bool, kept: UInt32, left: UInt32?) {
        self.id = id
        self.kind = kind
        self.count = count
        self.stopped = stopped
        self.kept = kept
        self.left = left
    }
}

nonisolated public struct ProgramItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var state: ProgramState
    public var needsSetup: Bool
    public var refusal: String?
    public var version: String?
    public var needed: String?
    public var isChecked: Bool
    public var steps: [SetupStep]
    public var showsSteps: Bool
    public var page: String

    public init(id: String, name: String, state: ProgramState, needsSetup: Bool, refusal: String?, version: String?, needed: String?, isChecked: Bool, steps: [SetupStep], showsSteps: Bool, page: String) {
        self.id = id
        self.name = name
        self.state = state
        self.needsSetup = needsSetup
        self.refusal = refusal
        self.version = version
        self.needed = needed
        self.isChecked = isChecked
        self.steps = steps
        self.showsSteps = showsSteps
        self.page = page
    }
}

nonisolated public struct SetupStep: Codable, Hashable, Sendable {
    public var kind: SetupKind
    public var command: String

    public init(kind: SetupKind, command: String) {
        self.kind = kind
        self.command = command
    }
}

nonisolated public struct SettingsSnapshot: Codable, Hashable, Sendable {
    public var agents: [ProgramItem]
    public var github: ProgramItem
    public var defaultAgent: String
    public var defaultMode: AgentMode
    public var defaultModels: [DefaultModel]
    public var autoPush: Bool
    public var autoResume: Bool
    public var clearsWorktrees: Bool
    public var keepsAwake: Bool
    public var optionIsMeta: Bool
    public var delegation: DelegationChoice
    public var workerModels: [WorkerModel]
    public var sharing: Sharing?
    public var notifications: NotificationSettings

    public init(agents: [ProgramItem], github: ProgramItem, defaultAgent: String, defaultMode: AgentMode, defaultModels: [DefaultModel], autoPush: Bool, autoResume: Bool, clearsWorktrees: Bool, keepsAwake: Bool, optionIsMeta: Bool, delegation: DelegationChoice, workerModels: [WorkerModel], sharing: Sharing?, notifications: NotificationSettings) {
        self.agents = agents
        self.github = github
        self.defaultAgent = defaultAgent
        self.defaultMode = defaultMode
        self.defaultModels = defaultModels
        self.autoPush = autoPush
        self.autoResume = autoResume
        self.clearsWorktrees = clearsWorktrees
        self.keepsAwake = keepsAwake
        self.optionIsMeta = optionIsMeta
        self.delegation = delegation
        self.workerModels = workerModels
        self.sharing = sharing
        self.notifications = notifications
    }
}

nonisolated public struct NotificationSettings: Codable, Hashable, Sendable {
    public var answers: Bool
    public var done: Bool
    public var failures: Bool
    public var sound: Bool
    public var canSound: Bool

    public init(answers: Bool, done: Bool, failures: Bool, sound: Bool, canSound: Bool) {
        self.answers = answers
        self.done = done
        self.failures = failures
        self.sound = sound
        self.canSound = canSound
    }
}

nonisolated public struct Sharing: Codable, Hashable, Sendable {
    public var on: Bool
    public var state: SharingState
    public var fingerprint: String?

    public init(on: Bool, state: SharingState, fingerprint: String?) {
        self.on = on
        self.state = state
        self.fingerprint = fingerprint
    }
}

nonisolated public struct DefaultModel: Codable, Hashable, Sendable {
    public var agent: String
    public var name: String
    public var model: String?
    public var effort: String?
    public var isGone: Bool
    public var models: [ModelItem]
    public var efforts: [EffortItem]

    public init(agent: String, name: String, model: String?, effort: String?, isGone: Bool, models: [ModelItem], efforts: [EffortItem]) {
        self.agent = agent
        self.name = name
        self.model = model
        self.effort = effort
        self.isGone = isGone
        self.models = models
        self.efforts = efforts
    }
}

nonisolated public struct WorkerModel: Codable, Hashable, Sendable {
    public var agent: String
    public var name: String
    public var model: String?
    public var models: [ModelItem]

    public init(agent: String, name: String, model: String?, models: [ModelItem]) {
        self.agent = agent
        self.name = name
        self.model = model
        self.models = models
    }
}

nonisolated public struct ModelItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }
}

nonisolated public struct EffortItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }
}

nonisolated public struct PublishItem: Codable, Hashable, Sendable {
    public var uncommitted: UInt32
    public var unpushed: UInt32
    public var next: StepItem?
    public var steps: [StepItem]
    public var pushing: Bool
    public var pull: PullItem?
    public var trouble: GithubTrouble?

    public init(uncommitted: UInt32, unpushed: UInt32, next: StepItem?, steps: [StepItem], pushing: Bool, pull: PullItem?, trouble: GithubTrouble?) {
        self.uncommitted = uncommitted
        self.unpushed = unpushed
        self.next = next
        self.steps = steps
        self.pushing = pushing
        self.pull = pull
        self.trouble = trouble
    }
}

nonisolated public struct StepItem: Codable, Hashable, Sendable {
    public var step: Step
    public var obstacle: StepObstacle?

    public init(step: Step, obstacle: StepObstacle?) {
        self.step = step
        self.obstacle = obstacle
    }
}

nonisolated public struct GithubTrouble: Codable, Hashable, Sendable {
    public var kind: TroubleKind
    public var steps: [SetupStep]
    public var page: String
    public var said: String?

    public init(kind: TroubleKind, steps: [SetupStep], page: String, said: String?) {
        self.kind = kind
        self.steps = steps
        self.page = page
        self.said = said
    }
}

nonisolated public struct PullSnapshot: Codable, Hashable, Sendable {
    public var session: String?
    public var number: UInt32?
    public var loading: Bool
    public var rests: Bool
    public var page: PullPage?
    public var trouble: GithubTrouble?

    public init(session: String?, number: UInt32?, loading: Bool, rests: Bool, page: PullPage?, trouble: GithubTrouble?) {
        self.session = session
        self.number = number
        self.loading = loading
        self.rests = rests
        self.page = page
        self.trouble = trouble
    }
}

nonisolated public struct PullPage: Codable, Hashable, Sendable {
    public var key: String
    public var number: UInt32
    public var title: String
    public var state: PullState
    public var author: String
    public var head: String
    public var base: String
    public var standing: MergeStanding
    public var meaning: StateMeaning
    public var hurdles: [MergeHurdle]
    public var notes: [MergeNote]
    public var resolve: StepItem?
    public var merging: PullMerging?
    public var canEndDraft: Bool
    public var work: PullWork?
    public var posting: PullPosting?
    public var rerunning: PullRerunning?
    public var isBusy: Bool
    public var cannotComment: PostObstacle?
    public var opinions: [PullOpinion]
    public var moreOpinions: Bool
    public var news: PullNews?
    public var others: [OtherPull]
    public var canChoose: Bool
    public var description: PullWords
    public var checks: [PullCheck]
    public var moreChecks: Bool
    public var unreadFailures: UInt32
    public var commits: [PullCommit]
    public var moreCommits: Bool
    public var talks: [PullTalk]
    public var moreTalks: Bool

    public init(key: String, number: UInt32, title: String, state: PullState, author: String, head: String, base: String, standing: MergeStanding, meaning: StateMeaning, hurdles: [MergeHurdle], notes: [MergeNote], resolve: StepItem?, merging: PullMerging?, canEndDraft: Bool, work: PullWork?, posting: PullPosting?, rerunning: PullRerunning?, isBusy: Bool, cannotComment: PostObstacle?, opinions: [PullOpinion], moreOpinions: Bool, news: PullNews?, others: [OtherPull], canChoose: Bool, description: PullWords, checks: [PullCheck], moreChecks: Bool, unreadFailures: UInt32, commits: [PullCommit], moreCommits: Bool, talks: [PullTalk], moreTalks: Bool) {
        self.key = key
        self.number = number
        self.title = title
        self.state = state
        self.author = author
        self.head = head
        self.base = base
        self.standing = standing
        self.meaning = meaning
        self.hurdles = hurdles
        self.notes = notes
        self.resolve = resolve
        self.merging = merging
        self.canEndDraft = canEndDraft
        self.work = work
        self.posting = posting
        self.rerunning = rerunning
        self.isBusy = isBusy
        self.cannotComment = cannotComment
        self.opinions = opinions
        self.moreOpinions = moreOpinions
        self.news = news
        self.others = others
        self.canChoose = canChoose
        self.description = description
        self.checks = checks
        self.moreChecks = moreChecks
        self.unreadFailures = unreadFailures
        self.commits = commits
        self.moreCommits = moreCommits
        self.talks = talks
        self.moreTalks = moreTalks
    }
}

nonisolated public struct PullMerging: Codable, Hashable, Sendable {
    public var methods: [MergeMethod]
    public var preferred: MergeMethod

    public init(methods: [MergeMethod], preferred: MergeMethod) {
        self.methods = methods
        self.preferred = preferred
    }
}

nonisolated public struct PullOpinion: Codable, Hashable, Sendable {
    public var reviewer: String
    public var approved: Bool

    public init(reviewer: String, approved: Bool) {
        self.reviewer = reviewer
        self.approved = approved
    }
}

nonisolated public struct PullWords: Codable, Hashable, Sendable {
    public var text: String
    public var cut: Bool
    public var hadHidden: Bool

    public init(text: String, cut: Bool, hadHidden: Bool) {
        self.text = text
        self.cut = cut
        self.hadHidden = hadHidden
    }
}

nonisolated public struct PullCheck: Codable, Hashable, Sendable {
    public var name: String
    public var state: ChecksState
    public var meaning: StateMeaning
    public var required: Bool
    public var page: String?
    public var hasLog: Bool
    public var rerun: CheckRerun?
    public var log: PullLog?

    public init(name: String, state: ChecksState, meaning: StateMeaning, required: Bool, page: String?, hasLog: Bool, rerun: CheckRerun?, log: PullLog?) {
        self.name = name
        self.state = state
        self.meaning = meaning
        self.required = required
        self.page = page
        self.hasLog = hasLog
        self.rerun = rerun
        self.log = log
    }
}

nonisolated public struct CheckRerun: Codable, Hashable, Sendable {
    public var checks: UInt32
    public var obstacle: RerunObstacle?

    public init(checks: UInt32, obstacle: RerunObstacle?) {
        self.checks = checks
        self.obstacle = obstacle
    }
}

nonisolated public struct PullRerunning: Codable, Hashable, Sendable {
    public var page: String
    public var state: RerunState

    public init(page: String, state: RerunState) {
        self.page = page
        self.state = state
    }
}

nonisolated public struct OtherPull: Codable, Hashable, Sendable {
    public var number: UInt32
    public var title: String
    public var base: String
    public var repository: String

    public init(number: UInt32, title: String, base: String, repository: String) {
        self.number = number
        self.title = title
        self.base = base
        self.repository = repository
    }
}

nonisolated public struct PullCommit: Codable, Hashable, Sendable {
    public var id: String
    public var title: String
    public var author: String
    public var written: Double?

    public init(id: String, title: String, author: String, written: Double?) {
        self.id = id
        self.title = title
        self.author = author
        self.written = written
    }
}

nonisolated public struct PullTalk: Codable, Hashable, Sendable {
    public var id: String
    public var place: String?
    public var folded: FoldReason?
    public var comments: [PullComment]
    public var more: Bool
    public var canQuote: Bool
    public var thread: PullThread?

    public init(id: String, place: String?, folded: FoldReason?, comments: [PullComment], more: Bool, canQuote: Bool, thread: PullThread?) {
        self.id = id
        self.place = place
        self.folded = folded
        self.comments = comments
        self.more = more
        self.canQuote = canQuote
        self.thread = thread
    }
}

nonisolated public struct PullThread: Codable, Hashable, Sendable {
    public var cannotReply: PostObstacle?
    public var resolved: Bool
    public var cannotSettle: PostObstacle?

    public init(cannotReply: PostObstacle?, resolved: Bool, cannotSettle: PostObstacle?) {
        self.cannotReply = cannotReply
        self.resolved = resolved
        self.cannotSettle = cannotSettle
    }
}

nonisolated public struct PullPosting: Codable, Hashable, Sendable {
    public var to: PostTo
    public var state: PostState

    public init(to: PostTo, state: PostState) {
        self.to = to
        self.state = state
    }
}

nonisolated public struct QuoteItem: Codable, Hashable, Sendable {
    public var id: String
    public var place: String?
    public var author: String
    public var remarks: UInt32
    public var text: String
    public var confirmed: Bool
    public var leftOut: Bool
    public var isShort: Bool

    public init(id: String, place: String?, author: String, remarks: UInt32, text: String, confirmed: Bool, leftOut: Bool, isShort: Bool) {
        self.id = id
        self.place = place
        self.author = author
        self.remarks = remarks
        self.text = text
        self.confirmed = confirmed
        self.leftOut = leftOut
        self.isShort = isShort
    }
}

nonisolated public struct PullComment: Codable, Hashable, Sendable {
    public var id: String
    public var author: String
    public var written: Double?
    public var edited: Bool
    public var words: PullWords
    public var hasPage: Bool

    public init(id: String, author: String, written: Double?, edited: Bool, words: PullWords, hasPage: Bool) {
        self.id = id
        self.author = author
        self.written = written
        self.edited = edited
        self.words = words
        self.hasPage = hasPage
    }
}

nonisolated public struct PullMark: Codable, Hashable, Sendable {
    public var number: UInt32
    public var title: String
    public var state: PullState

    public init(number: UInt32, title: String, state: PullState) {
        self.number = number
        self.title = title
        self.state = state
    }
}

nonisolated public struct PullItem: Codable, Hashable, Sendable {
    public var number: UInt32
    public var title: String
    public var state: PullState
    public var checks: ChecksState
    public var conflicts: Bool
    public var meaning: StateMeaning

    public init(number: UInt32, title: String, state: PullState, checks: ChecksState, conflicts: Bool, meaning: StateMeaning) {
        self.number = number
        self.title = title
        self.state = state
        self.checks = checks
        self.conflicts = conflicts
        self.meaning = meaning
    }
}

nonisolated public struct WatchItem: Codable, Hashable, Sendable {
    public var pull: UInt32
    public var on: Bool
    public var autoPush: Bool
    public var mark: WatchMark
    public var state: String
    public var checkedAt: Double?
    public var trouble: GithubTrouble?
    public var pushProblem: String?
    public var givenUp: [String]
    public var canResume: Bool
    public var canRetry: Bool
    public var others: [RemarkItem]
    public var cut: Bool

    public init(pull: UInt32, on: Bool, autoPush: Bool, mark: WatchMark, state: String, checkedAt: Double?, trouble: GithubTrouble?, pushProblem: String?, givenUp: [String], canResume: Bool, canRetry: Bool, others: [RemarkItem], cut: Bool) {
        self.pull = pull
        self.on = on
        self.autoPush = autoPush
        self.mark = mark
        self.state = state
        self.checkedAt = checkedAt
        self.trouble = trouble
        self.pushProblem = pushProblem
        self.givenUp = givenUp
        self.canResume = canResume
        self.canRetry = canRetry
        self.others = others
        self.cut = cut
    }
}

nonisolated public struct RemarkItem: Codable, Hashable, Sendable {
    public var id: String
    public var author: String
    public var place: String?
    public var text: String

    public init(id: String, author: String, place: String?, text: String) {
        self.id = id
        self.author = author
        self.place = place
        self.text = text
    }
}

nonisolated public struct SessionHeader: Codable, Hashable, Sendable {
    public var id: String
    public var title: String
    public var project: String
    public var projectId: String
    public var monogram: String
    public var icon: String?
    public var path: String
    public var branch: String?
    public var place: SessionPlace
    public var canChoosePlace: Bool
    public var latestMain: String?
    public var startsAt: String?
    public var agent: String
    public var agentId: String
    public var canChooseAgent: Bool
    public var cannotGoOn: String?
    public var bot: BotItem?
    public var mode: AgentMode
    public var modes: [AgentMode]
    public var accepts: AcceptedWork
    public var delegation: DelegationChoice?
    public var canChooseDelegation: Bool
    public var model: String?
    public var modelName: String
    public var models: [ModelItem]
    public var effort: String?
    public var efforts: [EffortItem]
    public var publish: PublishItem?
    public var watch: WatchItem?
    public var watchedPull: UInt32?
    public var offersWatch: UInt32?
    public var archived: Bool
    public var archiveStops: Bool
    public var worktreeNote: WorktreeNote?
    public var snoozedUntil: Double?
    public var merged: UInt32?
    public var operations: [OperationItem]
    public var cannotRun: String?
    public var stops: [String]
    public var usage: UsageItem?
    public var context: ContextItem?
    public var limit: LimitItem?
    public var isLost: Bool

    public init(id: String, title: String, project: String, projectId: String, monogram: String, icon: String?, path: String, branch: String?, place: SessionPlace, canChoosePlace: Bool, latestMain: String?, startsAt: String?, agent: String, agentId: String, canChooseAgent: Bool, cannotGoOn: String?, bot: BotItem?, mode: AgentMode, modes: [AgentMode], accepts: AcceptedWork, delegation: DelegationChoice?, canChooseDelegation: Bool, model: String?, modelName: String, models: [ModelItem], effort: String?, efforts: [EffortItem], publish: PublishItem?, watch: WatchItem?, watchedPull: UInt32?, offersWatch: UInt32?, archived: Bool, archiveStops: Bool, worktreeNote: WorktreeNote?, snoozedUntil: Double?, merged: UInt32?, operations: [OperationItem], cannotRun: String?, stops: [String], usage: UsageItem?, context: ContextItem?, limit: LimitItem?, isLost: Bool) {
        self.id = id
        self.title = title
        self.project = project
        self.projectId = projectId
        self.monogram = monogram
        self.icon = icon
        self.path = path
        self.branch = branch
        self.place = place
        self.canChoosePlace = canChoosePlace
        self.latestMain = latestMain
        self.startsAt = startsAt
        self.agent = agent
        self.agentId = agentId
        self.canChooseAgent = canChooseAgent
        self.cannotGoOn = cannotGoOn
        self.bot = bot
        self.mode = mode
        self.modes = modes
        self.accepts = accepts
        self.delegation = delegation
        self.canChooseDelegation = canChooseDelegation
        self.model = model
        self.modelName = modelName
        self.models = models
        self.effort = effort
        self.efforts = efforts
        self.publish = publish
        self.watch = watch
        self.watchedPull = watchedPull
        self.offersWatch = offersWatch
        self.archived = archived
        self.archiveStops = archiveStops
        self.worktreeNote = worktreeNote
        self.snoozedUntil = snoozedUntil
        self.merged = merged
        self.operations = operations
        self.cannotRun = cannotRun
        self.stops = stops
        self.usage = usage
        self.context = context
        self.limit = limit
        self.isLost = isLost
    }
}

nonisolated public struct ContextItem: Codable, Hashable, Sendable {
    public var part: Double
    public var used: UInt64
    public var limit: UInt64
    public var compactsAt: UInt64?
    public var meaning: StateMeaning

    public init(part: Double, used: UInt64, limit: UInt64, compactsAt: UInt64?, meaning: StateMeaning) {
        self.part = part
        self.used = used
        self.limit = limit
        self.compactsAt = compactsAt
        self.meaning = meaning
    }
}

nonisolated public struct RetryItem: Codable, Hashable, Sendable {
    public var at: Double
    public var reason: String

    public init(at: Double, reason: String) {
        self.at = at
        self.reason = reason
    }
}

nonisolated public struct UsageItem: Codable, Hashable, Sendable {
    public var used: Double
    public var isHigh: Bool
    public var windows: [UsageWindow]
    public var models: String?
    public var at: Double

    public init(used: Double, isHigh: Bool, windows: [UsageWindow], models: String?, at: Double) {
        self.used = used
        self.isHigh = isHigh
        self.windows = windows
        self.models = models
        self.at = at
    }
}

nonisolated public struct UsageWindow: Codable, Hashable, Sendable {
    public var span: UsageSpan
    public var used: Double?
    public var isHigh: Bool
    public var resetsAt: Double?

    public init(span: UsageSpan, used: Double?, isHigh: Bool, resetsAt: Double?) {
        self.span = span
        self.used = used
        self.isHigh = isHigh
        self.resetsAt = resetsAt
    }
}

nonisolated public struct LimitItem: Codable, Hashable, Sendable {
    public var state: LimitState
    public var at: Double
    public var isOver: Bool
    public var isDue: Bool
    public var refused: UInt32
    public var forWatch: Bool
    public var offer: LimitOffer?
    public var canTry: Bool
    public var canCancel: Bool

    public init(state: LimitState, at: Double, isOver: Bool, isDue: Bool, refused: UInt32, forWatch: Bool, offer: LimitOffer?, canTry: Bool, canCancel: Bool) {
        self.state = state
        self.at = at
        self.isOver = isOver
        self.isDue = isDue
        self.refused = refused
        self.forWatch = forWatch
        self.offer = offer
        self.canTry = canTry
        self.canCancel = canCancel
    }
}

nonisolated public struct OperationItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var command: String
    public var run: String?
    public var canStop: Bool
    public var hasFailed: Bool

    public init(id: String, name: String, command: String, run: String?, canStop: Bool, hasFailed: Bool) {
        self.id = id
        self.name = name
        self.command = command
        self.run = run
        self.canStop = canStop
        self.hasFailed = hasFailed
    }
}

nonisolated public struct CommandSheet: Codable, Hashable, Sendable {
    public var id: String
    public var project: String
    public var setup: String
    public var cleanup: String
    public var operations: [OperationDraft]
    public var problem: String?

    public init(id: String, project: String, setup: String, cleanup: String, operations: [OperationDraft], problem: String?) {
        self.id = id
        self.project = project
        self.setup = setup
        self.cleanup = cleanup
        self.operations = operations
        self.problem = problem
    }
}

nonisolated public struct ScheduleList: Codable, Hashable, Sendable {
    public var onlyBot: String?
    public var items: [ScheduleItem]
    public var isLost: Bool

    public init(onlyBot: String?, items: [ScheduleItem], isLost: Bool) {
        self.onlyBot = onlyBot
        self.items = items
        self.isLost = isLost
    }
}

nonisolated public struct ScheduleSheet: Codable, Hashable, Sendable {
    public var id: String
    public var item: ScheduleItem?
    public var firstTimes: [ScheduleTrigger]
    public var project: String?
    public var bot: BotChoice?
    public var projects: [ScheduleProject]
    public var agents: [ScheduleAgent]
    public var defaultAgent: String
    public var leastApart: UInt32
    public var mostApart: UInt32
    public var refused: ScheduleRefused?

    public init(id: String, item: ScheduleItem?, firstTimes: [ScheduleTrigger], project: String?, bot: BotChoice?, projects: [ScheduleProject], agents: [ScheduleAgent], defaultAgent: String, leastApart: UInt32, mostApart: UInt32, refused: ScheduleRefused?) {
        self.id = id
        self.item = item
        self.firstTimes = firstTimes
        self.project = project
        self.bot = bot
        self.projects = projects
        self.agents = agents
        self.defaultAgent = defaultAgent
        self.leastApart = leastApart
        self.mostApart = mostApart
        self.refused = refused
    }
}

nonisolated public struct ScheduleItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var bot: ScheduleBot?
    public var project: String
    public var projectName: String?
    public var instruction: String
    public var place: SchedulePlace
    public var trigger: ScheduleTrigger
    public var agent: String
    public var agentName: String
    public var model: String?
    public var effort: String?
    public var mode: AgentMode
    public var on: Bool
    public var canSwitch: Bool
    public var isPast: Bool
    public var canEdit: Bool
    public var canRun: Bool
    public var next: Double?
    public var isOwed: Bool
    public var waitsFor: FolderHolder?
    public var problem: String?
    public var limitResetsAt: Double?
    public var canReview: Bool
    public var sessions: UInt32
    public var canDeleteSessions: Bool
    public var canTidy: Bool
    public var checksWorktrees: Bool
    public var isBusy: Bool
    public var last: ScheduleRun?

    public init(id: String, name: String, bot: ScheduleBot?, project: String, projectName: String?, instruction: String, place: SchedulePlace, trigger: ScheduleTrigger, agent: String, agentName: String, model: String?, effort: String?, mode: AgentMode, on: Bool, canSwitch: Bool, isPast: Bool, canEdit: Bool, canRun: Bool, next: Double?, isOwed: Bool, waitsFor: FolderHolder?, problem: String?, limitResetsAt: Double?, canReview: Bool, sessions: UInt32, canDeleteSessions: Bool, canTidy: Bool, checksWorktrees: Bool, isBusy: Bool, last: ScheduleRun?) {
        self.id = id
        self.name = name
        self.bot = bot
        self.project = project
        self.projectName = projectName
        self.instruction = instruction
        self.place = place
        self.trigger = trigger
        self.agent = agent
        self.agentName = agentName
        self.model = model
        self.effort = effort
        self.mode = mode
        self.on = on
        self.canSwitch = canSwitch
        self.isPast = isPast
        self.canEdit = canEdit
        self.canRun = canRun
        self.next = next
        self.isOwed = isOwed
        self.waitsFor = waitsFor
        self.problem = problem
        self.limitResetsAt = limitResetsAt
        self.canReview = canReview
        self.sessions = sessions
        self.canDeleteSessions = canDeleteSessions
        self.canTidy = canTidy
        self.checksWorktrees = checksWorktrees
        self.isBusy = isBusy
        self.last = last
    }
}

nonisolated public struct FolderHolder: Codable, Hashable, Sendable {
    public var session: String
    public var title: String
    public var why: HolderState

    public init(session: String, title: String, why: HolderState) {
        self.session = session
        self.title = title
        self.why = why
    }
}

nonisolated public struct ScheduleHistory: Codable, Hashable, Sendable {
    public var id: String
    public var item: ScheduleItem
    public var runs: [ScheduleRun]

    public init(id: String, item: ScheduleItem, runs: [ScheduleRun]) {
        self.id = id
        self.item = item
        self.runs = runs
    }
}

nonisolated public struct ScheduleRun: Codable, Hashable, Sendable {
    public var at: Double
    public var due: Double?
    public var byHand: Bool
    public var session: String?
    public var result: RunResult
    public var meaning: StateMeaning
    public var skipped: [SkippedTimes]

    public init(at: Double, due: Double?, byHand: Bool, session: String?, result: RunResult, meaning: StateMeaning, skipped: [SkippedTimes]) {
        self.at = at
        self.due = due
        self.byHand = byHand
        self.session = session
        self.result = result
        self.meaning = meaning
        self.skipped = skipped
    }
}

nonisolated public struct SkippedTimes: Codable, Hashable, Sendable {
    public var why: SkipReason
    public var times: UInt32

    public init(why: SkipReason, times: UInt32) {
        self.why = why
        self.times = times
    }
}

nonisolated public struct ScheduleProject: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var problem: String?
    public var needsFolder: Bool
    public var bots: [ScheduleBot]
    public var refusedModes: [RefusedMode]
    public var refusedModesInFolder: [RefusedMode]

    public init(id: String, name: String, problem: String?, needsFolder: Bool, bots: [ScheduleBot], refusedModes: [RefusedMode], refusedModesInFolder: [RefusedMode]) {
        self.id = id
        self.name = name
        self.problem = problem
        self.needsFolder = needsFolder
        self.bots = bots
        self.refusedModes = refusedModes
        self.refusedModesInFolder = refusedModesInFolder
    }
}

nonisolated public struct RefusedMode: Codable, Hashable, Sendable {
    public var agent: String
    public var mode: AgentMode
    public var withoutBot: Bool

    public init(agent: String, mode: AgentMode, withoutBot: Bool) {
        self.agent = agent
        self.mode = mode
        self.withoutBot = withoutBot
    }
}

nonisolated public struct ScheduleBot: Codable, Hashable, Sendable {
    public var isOfProject: Bool
    public var isAgreed: Bool
    public var bot: BotItem
    public var origin: String?
    public var with: ScheduleMeans?

    public init(isOfProject: Bool, isAgreed: Bool, bot: BotItem, origin: String?, with: ScheduleMeans?) {
        self.isOfProject = isOfProject
        self.isAgreed = isAgreed
        self.bot = bot
        self.origin = origin
        self.with = with
    }
}

nonisolated public struct ScheduleMeans: Codable, Hashable, Sendable {
    public var agent: String
    public var model: String?
    public var effort: String?

    public init(agent: String, model: String?, effort: String?) {
        self.agent = agent
        self.model = model
        self.effort = effort
    }
}

nonisolated public struct BotChoice: Codable, Hashable, Sendable {
    public var folder: String
    public var isOfProject: Bool

    public init(folder: String, isOfProject: Bool) {
        self.folder = folder
        self.isOfProject = isOfProject
    }
}

nonisolated public struct ScheduleAgent: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var problem: String?
    public var botProblem: String?
    public var models: [ModelItem]
    public var efforts: [ScheduleEfforts]
    public var modes: [AgentMode]
    public var model: String?
    public var effort: String?
    public var mode: AgentMode

    public init(id: String, name: String, problem: String?, botProblem: String?, models: [ModelItem], efforts: [ScheduleEfforts], modes: [AgentMode], model: String?, effort: String?, mode: AgentMode) {
        self.id = id
        self.name = name
        self.problem = problem
        self.botProblem = botProblem
        self.models = models
        self.efforts = efforts
        self.modes = modes
        self.model = model
        self.effort = effort
        self.mode = mode
    }
}

nonisolated public struct ScheduleEfforts: Codable, Hashable, Sendable {
    public var model: String?
    public var efforts: [EffortItem]

    public init(model: String?, efforts: [EffortItem]) {
        self.model = model
        self.efforts = efforts
    }
}

nonisolated public struct ScheduleDraft: Codable, Hashable, Sendable {
    public var id: String
    public var schedule: String?
    public var bot: BotChoice?
    public var project: String
    public var instruction: String
    public var place: SchedulePlace
    public var trigger: ScheduleTrigger
    public var agent: String
    public var model: String?
    public var effort: String?
    public var mode: AgentMode

    public init(id: String, schedule: String?, bot: BotChoice?, project: String, instruction: String, place: SchedulePlace, trigger: ScheduleTrigger, agent: String, model: String?, effort: String?, mode: AgentMode) {
        self.id = id
        self.schedule = schedule
        self.bot = bot
        self.project = project
        self.instruction = instruction
        self.place = place
        self.trigger = trigger
        self.agent = agent
        self.model = model
        self.effort = effort
        self.mode = mode
    }
}

nonisolated public struct ScheduleRefused: Codable, Hashable, Sendable {
    public var draft: String
    public var part: SchedulePart?
    public var problem: String

    public init(draft: String, part: SchedulePart?, problem: String) {
        self.draft = draft
        self.part = part
        self.problem = problem
    }
}

nonisolated public struct OperationDraft: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var command: String
    public var kind: OperationKind

    public init(id: String, name: String, command: String, kind: OperationKind) {
        self.id = id
        self.name = name
        self.command = command
        self.kind = kind
    }
}

nonisolated public struct CommentPlace: Codable, Hashable, Sendable {
    public var id: String?
    public var path: String
    public var side: LineSide
    public var line: UInt32

    public init(id: String?, path: String, side: LineSide, line: UInt32) {
        self.id = id
        self.path = path
        self.side = side
        self.line = line
    }
}

nonisolated public struct WrittenComment: Codable, Hashable, Sendable {
    public var first: UInt32
    public var last: UInt32
    public var code: String?
    public var text: String
    public var mentions: [BotMention]

    public init(first: UInt32, last: UInt32, code: String?, text: String, mentions: [BotMention]) {
        self.first = first
        self.last = last
        self.code = code
        self.text = text
        self.mentions = mentions
    }
}

nonisolated public struct RunItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var command: String
    public var state: RunState
    public var meaning: StateMeaning
    public var result: String?
    public var since: Double
    public var took: Double?
    public var addresses: [String]
    public var canQuote: Bool
    public var canStop: Bool
    public var canRunAgain: Bool
    public var canClose: Bool

    public init(id: String, name: String, command: String, state: RunState, meaning: StateMeaning, result: String?, since: Double, took: Double?, addresses: [String], canQuote: Bool, canStop: Bool, canRunAgain: Bool, canClose: Bool) {
        self.id = id
        self.name = name
        self.command = command
        self.state = state
        self.meaning = meaning
        self.result = result
        self.since = since
        self.took = took
        self.addresses = addresses
        self.canQuote = canQuote
        self.canStop = canStop
        self.canRunAgain = canRunAgain
        self.canClose = canClose
    }
}

nonisolated public struct ShellItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var stage: ShellStage
    public var meaning: StateMeaning

    public init(id: String, name: String, stage: ShellStage, meaning: StateMeaning) {
        self.id = id
        self.name = name
        self.stage = stage
        self.meaning = meaning
    }
}

nonisolated public struct TerminalSnapshot: Codable, Hashable, Sendable {
    public var sidebar: Bool
    public var session: String?
    public var tabs: [TabItem]
    public var shown: String?
    public var shellObstacle: String?
    public var first: UInt64
    public var from: UInt64
    public var lines: [String]
    public var project: String?
    public var hasOperations: Bool
    public var optionIsMeta: Bool

    public init(sidebar: Bool, session: String?, tabs: [TabItem], shown: String?, shellObstacle: String?, first: UInt64, from: UInt64, lines: [String], project: String?, hasOperations: Bool, optionIsMeta: Bool) {
        self.sidebar = sidebar
        self.session = session
        self.tabs = tabs
        self.shown = shown
        self.shellObstacle = shellObstacle
        self.first = first
        self.from = from
        self.lines = lines
        self.project = project
        self.hasOperations = hasOperations
        self.optionIsMeta = optionIsMeta
    }
}

nonisolated public struct WorkEntry: Codable, Hashable, Sendable {
    public var id: String
    public var kind: WorkKind
    public var name: String
    public var detail: String
    public var status: WorkStatus
    public var result: WorkResult?
    public var full: Bool

    public init(id: String, kind: WorkKind, name: String, detail: String, status: WorkStatus, result: WorkResult?, full: Bool) {
        self.id = id
        self.kind = kind
        self.name = name
        self.detail = detail
        self.status = status
        self.result = result
        self.full = full
    }
}

nonisolated public struct ApprovalItem: Codable, Hashable, Sendable {
    public var id: String
    public var tool: String
    public var kind: WorkKind
    public var reason: String?
    public var text: String
    public var sessionScope: [String]
    public var asker: Asker?

    public init(id: String, tool: String, kind: WorkKind, reason: String?, text: String, sessionScope: [String], asker: Asker?) {
        self.id = id
        self.tool = tool
        self.kind = kind
        self.reason = reason
        self.text = text
        self.sessionScope = sessionScope
        self.asker = asker
    }
}

nonisolated public struct Asker: Codable, Hashable, Sendable {
    public var errand: String
    public var name: String
    public var isWorker: Bool

    public init(errand: String, name: String, isWorker: Bool) {
        self.errand = errand
        self.name = name
        self.isWorker = isWorker
    }
}

nonisolated public struct InquiryItem: Codable, Hashable, Sendable {
    public var id: String
    public var questions: [QuestionItem]
    public var asker: Asker?

    public init(id: String, questions: [QuestionItem], asker: Asker?) {
        self.id = id
        self.questions = questions
        self.asker = asker
    }
}

nonisolated public struct QuestionItem: Codable, Hashable, Sendable {
    public var text: String
    public var header: String
    public var choices: [ChoiceItem]
    public var multiple: Bool

    public init(text: String, header: String, choices: [ChoiceItem], multiple: Bool) {
        self.text = text
        self.header = header
        self.choices = choices
        self.multiple = multiple
    }
}

nonisolated public struct ChoiceItem: Codable, Hashable, Sendable {
    public var label: String
    public var detail: String

    public init(label: String, detail: String) {
        self.label = label
        self.detail = detail
    }
}

nonisolated public struct QueuedItem: Codable, Hashable, Sendable {
    public var id: String
    public var text: String
    public var mentions: [BotMention]
    public var files: [String]

    public init(id: String, text: String, mentions: [BotMention], files: [String]) {
        self.id = id
        self.text = text
        self.mentions = mentions
        self.files = files
    }
}

nonisolated public struct AttachmentItem: Codable, Hashable, Sendable {
    public var name: String
    public var path: String
    public var isImage: Bool

    public init(name: String, path: String, isImage: Bool) {
        self.name = name
        self.path = path
        self.isImage = isImage
    }
}

nonisolated public struct ComingItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }
}

nonisolated public struct MissingItem: Codable, Hashable, Sendable {
    public var id: String
    public var text: String

    public init(id: String, text: String) {
        self.id = id
        self.text = text
    }
}

nonisolated public struct HeldItem: Codable, Hashable, Sendable {
    public var id: String
    public var text: String

    public init(id: String, text: String) {
        self.id = id
        self.text = text
    }
}

nonisolated public struct BranchList: Codable, Hashable, Sendable {
    public var query: String
    public var items: [BranchItem]
    public var isLoading: Bool
    public var isCut: Bool

    public init(query: String, items: [BranchItem], isLoading: Bool, isCut: Bool) {
        self.query = query
        self.items = items
        self.isLoading = isLoading
        self.isCut = isCut
    }
}

nonisolated public struct BranchItem: Codable, Hashable, Sendable {
    public var start: BranchStart
    public var name: String
    public var isChosen: Bool

    public init(start: BranchStart, name: String, isChosen: Bool) {
        self.start = start
        self.name = name
        self.isChosen = isChosen
    }
}

nonisolated public struct StartPick: Codable, Hashable, Sendable {
    public var id: String
    public var kind: PickKind
    public var query: String
    public var items: [PickItem]
    public var isLoading: Bool
    public var isCut: Bool
    public var miss: PickMiss?
    public var trouble: GithubTrouble?

    public init(id: String, kind: PickKind, query: String, items: [PickItem], isLoading: Bool, isCut: Bool, miss: PickMiss?, trouble: GithubTrouble?) {
        self.id = id
        self.kind = kind
        self.query = query
        self.items = items
        self.isLoading = isLoading
        self.isCut = isCut
        self.miss = miss
        self.trouble = trouble
    }
}

nonisolated public struct PickItem: Codable, Hashable, Sendable {
    public var kind: PickKind
    public var number: UInt32
    public var title: String
    public var author: String
    public var branch: String
    public var state: PullState
    public var isFork: Bool
    public var canPush: Bool
    public var hasSession: Bool
    public var openIn: String?
    public var canBegin: Bool

    public init(kind: PickKind, number: UInt32, title: String, author: String, branch: String, state: PullState, isFork: Bool, canPush: Bool, hasSession: Bool, openIn: String?, canBegin: Bool) {
        self.kind = kind
        self.number = number
        self.title = title
        self.author = author
        self.branch = branch
        self.state = state
        self.isFork = isFork
        self.canPush = canPush
        self.hasSession = hasSession
        self.openIn = openIn
        self.canBegin = canBegin
    }
}

nonisolated public struct CompletionList: Codable, Hashable, Sendable {
    public var place: ComposePlace
    public var of: Completing
    public var items: [CompletionItem]

    public init(place: ComposePlace, of: Completing, items: [CompletionItem]) {
        self.place = place
        self.of = of
        self.items = items
    }
}

nonisolated public struct CompletionItem: Codable, Hashable, Sendable {
    public var insert: String
    public var title: String
    public var detail: String
    public var kind: CompletionKind

    public init(insert: String, title: String, detail: String, kind: CompletionKind) {
        self.insert = insert
        self.title = title
        self.detail = detail
        self.kind = kind
    }
}

nonisolated public struct QuestionAnswer: Codable, Hashable, Sendable {
    public var choices: [UInt32]
    public var own: String

    public init(choices: [UInt32], own: String) {
        self.choices = choices
        self.own = own
    }
}

nonisolated public struct WrittenAnswer: Codable, Hashable, Sendable {
    public var choices: [UInt32]
    public var own: String
    public var usesOwn: Bool

    public init(choices: [UInt32], own: String, usesOwn: Bool) {
        self.choices = choices
        self.own = own
        self.usesOwn = usesOwn
    }
}

nonisolated public struct FindItem: Codable, Hashable, Sendable {
    public var text: String
    public var total: UInt32
    public var at: FindPlace?

    public init(text: String, total: UInt32, at: FindPlace?) {
        self.text = text
        self.total = total
        self.at = at
    }
}

nonisolated public struct FindPlace: Codable, Hashable, Sendable {
    public var number: UInt32
    public var row: UInt32
    public var nth: UInt32

    public init(number: UInt32, row: UInt32, nth: UInt32) {
        self.number = number
        self.row = row
        self.nth = nth
    }
}

nonisolated public struct ChatSnapshot: Codable, Hashable, Sendable {
    public var hasProjects: Bool
    public var agents: [ProgramItem]
    public var session: SessionHeader?
    public var keep: UInt32
    public var grows: Growth?
    public var rows: [ChatRow]
    public var keepEnd: UInt32
    public var earlier: UInt32
    public var find: FindItem?
    public var approvals: [ApprovalItem]
    public var inquiries: [InquiryItem]
    public var workingSince: Double?
    public var comments: UInt32
    public var quotes: [QuoteItem]
    public var attachments: [AttachmentItem]
    public var coming: [ComingItem]
    public var missing: [MissingItem]
    public var held: [HeldItem]
    public var canShowFiles: Bool
    public var completion: CompletionList?
    public var branches: BranchList?
    public var pick: StartPick?
    public var queue: [QueuedItem]
    public var queueState: QueueState
    public var progress: SessionProgress
    public var retry: RetryItem?
    public var panels: Panels
    public var memory: MemorySheet?
    public var commands: CommandSheet?
    public var redo: RedoItem?
    public var unfinished: Unfinished?
    public var asksToGoOn: Bool
    public var takesMessage: Bool
    public var canSendQueued: Bool
    public var stop: StopItem?
    public var departure: DepartureItem?
    public var hearsWhileAsking: Bool
    public var isRecalled: Bool
    public var unsaved: String?

    public init(hasProjects: Bool, agents: [ProgramItem], session: SessionHeader?, keep: UInt32, grows: Growth?, rows: [ChatRow], keepEnd: UInt32, earlier: UInt32, find: FindItem?, approvals: [ApprovalItem], inquiries: [InquiryItem], workingSince: Double?, comments: UInt32, quotes: [QuoteItem], attachments: [AttachmentItem], coming: [ComingItem], missing: [MissingItem], held: [HeldItem], canShowFiles: Bool, completion: CompletionList?, branches: BranchList?, pick: StartPick?, queue: [QueuedItem], queueState: QueueState, progress: SessionProgress, retry: RetryItem?, panels: Panels, memory: MemorySheet?, commands: CommandSheet?, redo: RedoItem?, unfinished: Unfinished?, asksToGoOn: Bool, takesMessage: Bool, canSendQueued: Bool, stop: StopItem?, departure: DepartureItem?, hearsWhileAsking: Bool, isRecalled: Bool, unsaved: String?) {
        self.hasProjects = hasProjects
        self.agents = agents
        self.session = session
        self.keep = keep
        self.grows = grows
        self.rows = rows
        self.keepEnd = keepEnd
        self.earlier = earlier
        self.find = find
        self.approvals = approvals
        self.inquiries = inquiries
        self.workingSince = workingSince
        self.comments = comments
        self.quotes = quotes
        self.attachments = attachments
        self.coming = coming
        self.missing = missing
        self.held = held
        self.canShowFiles = canShowFiles
        self.completion = completion
        self.branches = branches
        self.pick = pick
        self.queue = queue
        self.queueState = queueState
        self.progress = progress
        self.retry = retry
        self.panels = panels
        self.memory = memory
        self.commands = commands
        self.redo = redo
        self.unfinished = unfinished
        self.asksToGoOn = asksToGoOn
        self.takesMessage = takesMessage
        self.canSendQueued = canSendQueued
        self.stop = stop
        self.departure = departure
        self.hearsWhileAsking = hearsWhileAsking
        self.isRecalled = isRecalled
        self.unsaved = unsaved
    }
}

nonisolated public struct DepartureItem: Codable, Hashable, Sendable {
    public var purpose: Departure
    public var stage: DepartureStage
    public var waiting: UInt32
    public var canGoTo: Bool
    public var canChange: Bool

    public init(purpose: Departure, stage: DepartureStage, waiting: UInt32, canGoTo: Bool, canChange: Bool) {
        self.purpose = purpose
        self.stage = stage
        self.waiting = waiting
        self.canGoTo = canGoTo
        self.canChange = canChange
    }
}

nonisolated public struct ApprovalKey: Codable, Hashable, Sendable {
    public var errand: String?
    public var approval: String

    public init(errand: String?, approval: String) {
        self.errand = errand
        self.approval = approval
    }
}

nonisolated public struct InquiryKey: Codable, Hashable, Sendable {
    public var errand: String?
    public var inquiry: String

    public init(errand: String?, inquiry: String) {
        self.errand = errand
        self.inquiry = inquiry
    }
}

nonisolated public struct QuestionSpot: Codable, Hashable, Sendable {
    public var of: InquiryKey
    public var question: UInt32

    public init(of: InquiryKey, question: UInt32) {
        self.of = of
        self.question = question
    }
}

nonisolated public struct InquiryState: Codable, Hashable, Sendable {
    public var of: InquiryKey
    public var answers: [WrittenAnswer]
    public var isComplete: Bool

    public init(of: InquiryKey, answers: [WrittenAnswer], isComplete: Bool) {
        self.of = of
        self.answers = answers
        self.isComplete = isComplete
    }
}

nonisolated public struct GuardState: Codable, Hashable, Sendable {
    public var session: String?
    public var answerable: [ApprovalKey]
    public var denies: [String]
    public var settled: [String]
    public var outOfView: ApprovalKey?
    public var note: SendNote?
    public var inquiries: [InquiryState]
    public var atQuestion: QuestionSpot?
    public var returnAnswers: Bool

    public init(session: String?, answerable: [ApprovalKey], denies: [String], settled: [String], outOfView: ApprovalKey?, note: SendNote?, inquiries: [InquiryState], atQuestion: QuestionSpot?, returnAnswers: Bool) {
        self.session = session
        self.answerable = answerable
        self.denies = denies
        self.settled = settled
        self.outOfView = outOfView
        self.note = note
        self.inquiries = inquiries
        self.atQuestion = atQuestion
        self.returnAnswers = returnAnswers
    }
}

nonisolated public struct MachinesSnapshot: Codable, Hashable, Sendable {
    public var machines: [MachineItem]
    public var canAdd: Bool
    public var problem: String?
    public var joinsCopies: Bool
    public var adding: AddedMachine?
    public var check: MachineCheck?

    public init(machines: [MachineItem], canAdd: Bool, problem: String?, joinsCopies: Bool, adding: AddedMachine?, check: MachineCheck?) {
        self.machines = machines
        self.canAdd = canAdd
        self.problem = problem
        self.joinsCopies = joinsCopies
        self.adding = adding
        self.check = check
    }
}

nonisolated public struct MachineItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var address: String
    public var status: MachineStatus
    public var state: String
    public var detail: String?
    public var step: MachineStep?
    public var canConnect: Bool

    public init(id: String, name: String, address: String, status: MachineStatus, state: String, detail: String?, step: MachineStep?, canConnect: Bool) {
        self.id = id
        self.name = name
        self.address = address
        self.status = status
        self.state = state
        self.detail = detail
        self.step = step
        self.canConnect = canConnect
    }
}

nonisolated public struct AddedMachine: Codable, Hashable, Sendable {
    public var address: String
    public var fingerprint: String?
    public var problem: String?

    public init(address: String, fingerprint: String?, problem: String?) {
        self.address = address
        self.fingerprint = fingerprint
        self.problem = problem
    }
}

nonisolated public struct MachineCheck: Codable, Hashable, Sendable {
    public var id: String
    public var title: String
    public var message: String
    public var before: String?
    public var now: String?
    public var command: String?
    public var isBusy: Bool
    public var canConnect: Bool

    public init(id: String, title: String, message: String, before: String?, now: String?, command: String?, isBusy: Bool, canConnect: Bool) {
        self.id = id
        self.title = title
        self.message = message
        self.before = before
        self.now = now
        self.command = command
        self.isBusy = isBusy
        self.canConnect = canConnect
    }
}

nonisolated public struct ReportSnapshot: Codable, Hashable, Sendable {
    public var text: String
    public var hasLog: Bool
    public var hours: UInt32

    public init(text: String, hasLog: Bool, hours: UInt32) {
        self.text = text
        self.hasLog = hasLog
        self.hours = hours
    }
}

nonisolated public struct RedoItem: Codable, Hashable, Sendable {
    public var id: String
    public var undoes: Bool
    public var files: Bool
    public var canFiles: Bool
    public var state: RedoState
    public var canDo: Bool
    public var changed: [RedoFile]
    public var count: UInt32
    public var removed: UInt32
    public var kept: UInt32
    public var commits: String?
    public var problem: String?

    public init(id: String, undoes: Bool, files: Bool, canFiles: Bool, state: RedoState, canDo: Bool, changed: [RedoFile], count: UInt32, removed: UInt32, kept: UInt32, commits: String?, problem: String?) {
        self.id = id
        self.undoes = undoes
        self.files = files
        self.canFiles = canFiles
        self.state = state
        self.canDo = canDo
        self.changed = changed
        self.count = count
        self.removed = removed
        self.kept = kept
        self.commits = commits
        self.problem = problem
    }
}

nonisolated public struct ErrandItem: Codable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var bot: BotItem?
    public var isWorker: Bool
    public var state: ErrandState
    public var began: Double
    public var seconds: UInt32
    public var remembered: UInt32
    public var isOwed: Bool
    public var canStop: Bool
    public var with: String?

    public init(id: String, name: String, bot: BotItem?, isWorker: Bool, state: ErrandState, began: Double, seconds: UInt32, remembered: UInt32, isOwed: Bool, canStop: Bool, with: String?) {
        self.id = id
        self.name = name
        self.bot = bot
        self.isWorker = isWorker
        self.state = state
        self.began = began
        self.seconds = seconds
        self.remembered = remembered
        self.isOwed = isOwed
        self.canStop = canStop
        self.with = with
    }
}

nonisolated public struct Growth: Codable, Hashable, Sendable {
    public var text: String
    public var streaming: Bool

    public init(text: String, streaming: Bool) {
        self.text = text
        self.streaming = streaming
    }
}

nonisolated public struct ErrandsSnapshot: Codable, Hashable, Sendable {
    public var session: String?
    public var errands: [ErrandItem]
    public var shown: String?
    public var meaning: StateMeaning?
    public var request: String
    public var canShowFiles: Bool
    public var given: GivenItem?
    public var keep: UInt32
    public var grows: Growth?
    public var rows: [ChatRow]
    public var keepEnd: UInt32

    public init(session: String?, errands: [ErrandItem], shown: String?, meaning: StateMeaning?, request: String, canShowFiles: Bool, given: GivenItem?, keep: UInt32, grows: Growth?, rows: [ChatRow], keepEnd: UInt32) {
        self.session = session
        self.errands = errands
        self.shown = shown
        self.meaning = meaning
        self.request = request
        self.canShowFiles = canShowFiles
        self.given = given
        self.keep = keep
        self.grows = grows
        self.rows = rows
        self.keepEnd = keepEnd
    }
}

nonisolated public struct GivenItem: Codable, Hashable, Sendable {
    public var note: String
    public var count: UInt32
    public var isOpen: Bool
    public var files: [GivenFile]

    public init(note: String, count: UInt32, isOpen: Bool, files: [GivenFile]) {
        self.note = note
        self.count = count
        self.isOpen = isOpen
        self.files = files
    }
}

nonisolated public struct GivenFile: Codable, Hashable, Sendable {
    public var path: String
    public var name: String
    public var added: UInt32
    public var removed: UInt32
    public var hunks: [HunkItem]
    public var cut: Bool

    public init(path: String, name: String, added: UInt32, removed: UInt32, hunks: [HunkItem], cut: Bool) {
        self.path = path
        self.name = name
        self.added = added
        self.removed = removed
        self.hunks = hunks
        self.cut = cut
    }
}

nonisolated public struct Unfinished: Codable, Hashable, Sendable {
    public var text: String
    public var canUndo: Bool

    public init(text: String, canUndo: Bool) {
        self.text = text
        self.canUndo = canUndo
    }
}

nonisolated public struct RedoFile: Codable, Hashable, Sendable {
    public var path: String
    public var name: String
    public var change: FileChange

    public init(path: String, name: String, change: FileChange) {
        self.path = path
        self.name = name
        self.change = change
    }
}

nonisolated public struct Panels: Codable, Hashable, Sendable {
    public var sidebar: Bool
    public var beside: SidePanel?
    public var terminal: Bool

    public init(sidebar: Bool, beside: SidePanel?, terminal: Bool) {
        self.sidebar = sidebar
        self.beside = beside
        self.terminal = terminal
    }
}

nonisolated public struct TokenCounts: Codable, Hashable, Sendable {
    public var short: String
    public var total: UInt64
    public var input: UInt64
    public var cacheWritten: UInt64
    public var cacheRead: UInt64
    public var output: UInt64

    public init(short: String, total: UInt64, input: UInt64, cacheWritten: UInt64, cacheRead: UInt64, output: UInt64) {
        self.short = short
        self.total = total
        self.input = input
        self.cacheWritten = cacheWritten
        self.cacheRead = cacheRead
        self.output = output
    }
}

nonisolated public struct ChangeCounts: Codable, Hashable, Sendable {
    public var files: UInt32
    public var added: UInt32
    public var removed: UInt32

    public init(files: UInt32, added: UInt32, removed: UInt32) {
        self.files = files
        self.added = added
        self.removed = removed
    }
}

nonisolated public struct LineItem: Codable, Hashable, Sendable {
    public var kind: LineChange
    public var old: UInt32?
    public var new: UInt32?
    public var text: String

    public init(kind: LineChange, old: UInt32?, new: UInt32?, text: String) {
        self.kind = kind
        self.old = old
        self.new = new
        self.text = text
    }
}

nonisolated public struct HunkItem: Codable, Hashable, Sendable {
    public var context: String
    public var lines: [LineItem]

    public init(context: String, lines: [LineItem]) {
        self.context = context
        self.lines = lines
    }
}

nonisolated public struct FileItem: Codable, Hashable, Sendable {
    public var path: String
    public var name: String
    public var oldName: String?
    public var change: FileChange
    public var added: UInt32
    public var removed: UInt32
    public var binary: Bool
    public var cut: Bool
    public var hunks: [HunkItem]

    public init(path: String, name: String, oldName: String?, change: FileChange, added: UInt32, removed: UInt32, binary: Bool, cut: Bool, hunks: [HunkItem]) {
        self.path = path
        self.name = name
        self.oldName = oldName
        self.change = change
        self.added = added
        self.removed = removed
        self.binary = binary
        self.cut = cut
        self.hunks = hunks
    }
}

nonisolated public struct CommentItem: Codable, Hashable, Sendable {
    public var id: String
    public var path: String
    public var name: String
    public var side: LineSide
    public var first: UInt32
    public var last: UInt32
    public var code: String
    public var text: String
    public var mentions: [BotMention]

    public init(id: String, path: String, name: String, side: LineSide, first: UInt32, last: UInt32, code: String, text: String, mentions: [BotMention]) {
        self.id = id
        self.path = path
        self.name = name
        self.side = side
        self.first = first
        self.last = last
        self.code = code
        self.text = text
        self.mentions = mentions
    }
}

nonisolated public struct ChangesSnapshot: Codable, Hashable, Sendable {
    public var session: String?
    public var scope: ChangesScope
    public var base: String?
    public var lastTurn: UInt32?
    public var state: ChangesState
    public var files: [FileItem]
    public var elsewhere: ChangesScope?
    public var comments: [CommentItem]
    public var outdated: [CommentPlace]

    public init(session: String?, scope: ChangesScope, base: String?, lastTurn: UInt32?, state: ChangesState, files: [FileItem], elsewhere: ChangesScope?, comments: [CommentItem], outdated: [CommentPlace]) {
        self.session = session
        self.scope = scope
        self.base = base
        self.lastTurn = lastTurn
        self.state = state
        self.files = files
        self.elsewhere = elsewhere
        self.comments = comments
        self.outdated = outdated
    }
}

nonisolated public enum MachineStatus: Codable, Hashable, Sendable {
    case connecting
    case reconnecting
    case connected
    case late
    case resting
    case failed
    case doubted

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "connecting":
            self = .connecting
        case "reconnecting":
            self = .reconnecting
        case "connected":
            self = .connected
        case "late":
            self = .late
        case "resting":
            self = .resting
        case "failed":
            self = .failed
        case "doubted":
            self = .doubted
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .connecting:
            try container.encode("connecting", forKey: .type)
        case .reconnecting:
            try container.encode("reconnecting", forKey: .type)
        case .connected:
            try container.encode("connected", forKey: .type)
        case .late:
            try container.encode("late", forKey: .type)
        case .resting:
            try container.encode("resting", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        case .doubted:
            try container.encode("doubted", forKey: .type)
        }
    }
}

nonisolated public enum MachineStep: Codable, Hashable, Sendable {
    case connect
    case start
    case check

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "connect":
            self = .connect
        case "start":
            self = .start
        case "check":
            self = .check
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .connect:
            try container.encode("connect", forKey: .type)
        case .start:
            try container.encode("start", forKey: .type)
        case .check:
            try container.encode("check", forKey: .type)
        }
    }
}

nonisolated public enum SharingState: Codable, Hashable, Sendable {
    case ready
    case preparing
    case needsApproval
    case failed
    case kept
    case missing

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "ready":
            self = .ready
        case "preparing":
            self = .preparing
        case "needsApproval":
            self = .needsApproval
        case "failed":
            self = .failed
        case "kept":
            self = .kept
        case "missing":
            self = .missing
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .ready:
            try container.encode("ready", forKey: .type)
        case .preparing:
            try container.encode("preparing", forKey: .type)
        case .needsApproval:
            try container.encode("needsApproval", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        case .kept:
            try container.encode("kept", forKey: .type)
        case .missing:
            try container.encode("missing", forKey: .type)
        }
    }
}

nonisolated public enum BotSymbol: Codable, Hashable, Sendable {
    case sparkles
    case glasses
    case beacon
    case hammer
    case ladybug
    case checklist
    case document
    case shield
    case wand
    case magnifier
    case box
    case brush

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "sparkles":
            self = .sparkles
        case "glasses":
            self = .glasses
        case "beacon":
            self = .beacon
        case "hammer":
            self = .hammer
        case "ladybug":
            self = .ladybug
        case "checklist":
            self = .checklist
        case "document":
            self = .document
        case "shield":
            self = .shield
        case "wand":
            self = .wand
        case "magnifier":
            self = .magnifier
        case "box":
            self = .box
        case "brush":
            self = .brush
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .sparkles:
            try container.encode("sparkles", forKey: .type)
        case .glasses:
            try container.encode("glasses", forKey: .type)
        case .beacon:
            try container.encode("beacon", forKey: .type)
        case .hammer:
            try container.encode("hammer", forKey: .type)
        case .ladybug:
            try container.encode("ladybug", forKey: .type)
        case .checklist:
            try container.encode("checklist", forKey: .type)
        case .document:
            try container.encode("document", forKey: .type)
        case .shield:
            try container.encode("shield", forKey: .type)
        case .wand:
            try container.encode("wand", forKey: .type)
        case .magnifier:
            try container.encode("magnifier", forKey: .type)
        case .box:
            try container.encode("box", forKey: .type)
        case .brush:
            try container.encode("brush", forKey: .type)
        }
    }
}

nonisolated public enum BotSheetPurpose: Codable, Hashable, Sendable {
    case agree
    case agreeAgain
    case agreeForSchedule
    case agreeToAsk(again: Bool)
    case edit

    private enum CodingKeys: String, CodingKey {
        case type, again
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "agree":
            self = .agree
        case "agreeAgain":
            self = .agreeAgain
        case "agreeForSchedule":
            self = .agreeForSchedule
        case "agreeToAsk":
            self = .agreeToAsk(again: try container.decode(Bool.self, forKey: .again))
        case "edit":
            self = .edit
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .agree:
            try container.encode("agree", forKey: .type)
        case .agreeAgain:
            try container.encode("agreeAgain", forKey: .type)
        case .agreeForSchedule:
            try container.encode("agreeForSchedule", forKey: .type)
        case let .agreeToAsk(again):
            try container.encode("agreeToAsk", forKey: .type)
            try container.encode(again, forKey: .again)
        case .edit:
            try container.encode("edit", forKey: .type)
        }
    }
}

nonisolated public enum SidebarPlace: Codable, Hashable, Sendable {
    case sessions
    case schedules

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "sessions":
            self = .sessions
        case "schedules":
            self = .schedules
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .sessions:
            try container.encode("sessions", forKey: .type)
        case .schedules:
            try container.encode("schedules", forKey: .type)
        }
    }
}

nonisolated public enum SidebarTab: Codable, Hashable, Sendable {
    case inbox
    case projects

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "inbox":
            self = .inbox
        case "projects":
            self = .projects
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .inbox:
            try container.encode("inbox", forKey: .type)
        case .projects:
            try container.encode("projects", forKey: .type)
        }
    }
}

nonisolated public enum SidebarGroup: Codable, Hashable, Sendable {
    case needsYou
    case done
    case working
    case sessions
    case inactive
    case archived
    case bots

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "needsYou":
            self = .needsYou
        case "done":
            self = .done
        case "working":
            self = .working
        case "sessions":
            self = .sessions
        case "inactive":
            self = .inactive
        case "archived":
            self = .archived
        case "bots":
            self = .bots
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .needsYou:
            try container.encode("needsYou", forKey: .type)
        case .done:
            try container.encode("done", forKey: .type)
        case .working:
            try container.encode("working", forKey: .type)
        case .sessions:
            try container.encode("sessions", forKey: .type)
        case .inactive:
            try container.encode("inactive", forKey: .type)
        case .archived:
            try container.encode("archived", forKey: .type)
        case .bots:
            try container.encode("bots", forKey: .type)
        }
    }
}

nonisolated public enum SessionStatus: Codable, Hashable, Sendable {
    case needsApproval
    case working
    case stopping
    case halfway
    case failed
    case cutOff
    case stuck
    case awaitsPush
    case rewound
    case done
    case returned
    case pullEnded
    case snoozed
    case booked
    case asksToResume
    case idle

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "needsApproval":
            self = .needsApproval
        case "working":
            self = .working
        case "stopping":
            self = .stopping
        case "halfway":
            self = .halfway
        case "failed":
            self = .failed
        case "cutOff":
            self = .cutOff
        case "stuck":
            self = .stuck
        case "awaitsPush":
            self = .awaitsPush
        case "rewound":
            self = .rewound
        case "done":
            self = .done
        case "returned":
            self = .returned
        case "pullEnded":
            self = .pullEnded
        case "snoozed":
            self = .snoozed
        case "booked":
            self = .booked
        case "asksToResume":
            self = .asksToResume
        case "idle":
            self = .idle
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .needsApproval:
            try container.encode("needsApproval", forKey: .type)
        case .working:
            try container.encode("working", forKey: .type)
        case .stopping:
            try container.encode("stopping", forKey: .type)
        case .halfway:
            try container.encode("halfway", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        case .cutOff:
            try container.encode("cutOff", forKey: .type)
        case .stuck:
            try container.encode("stuck", forKey: .type)
        case .awaitsPush:
            try container.encode("awaitsPush", forKey: .type)
        case .rewound:
            try container.encode("rewound", forKey: .type)
        case .done:
            try container.encode("done", forKey: .type)
        case .returned:
            try container.encode("returned", forKey: .type)
        case .pullEnded:
            try container.encode("pullEnded", forKey: .type)
        case .snoozed:
            try container.encode("snoozed", forKey: .type)
        case .booked:
            try container.encode("booked", forKey: .type)
        case .asksToResume:
            try container.encode("asksToResume", forKey: .type)
        case .idle:
            try container.encode("idle", forKey: .type)
        }
    }
}

nonisolated public enum StateMeaning: Codable, Hashable, Sendable {
    case failed
    case done
    case waits
    case working
    case other

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "failed":
            self = .failed
        case "done":
            self = .done
        case "waits":
            self = .waits
        case "working":
            self = .working
        case "other":
            self = .other
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .failed:
            try container.encode("failed", forKey: .type)
        case .done:
            try container.encode("done", forKey: .type)
        case .waits:
            try container.encode("waits", forKey: .type)
        case .working:
            try container.encode("working", forKey: .type)
        case .other:
            try container.encode("other", forKey: .type)
        }
    }
}

nonisolated public enum OperationMarkState: Codable, Hashable, Sendable {
    case runs
    case failed
    case removing

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "runs":
            self = .runs
        case "failed":
            self = .failed
        case "removing":
            self = .removing
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .runs:
            try container.encode("runs", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        case .removing:
            try container.encode("removing", forKey: .type)
        }
    }
}

nonisolated public enum OperationKind: Codable, Hashable, Sendable {
    case stays
    case ends

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "stays":
            self = .stays
        case "ends":
            self = .ends
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .stays:
            try container.encode("stays", forKey: .type)
        case .ends:
            try container.encode("ends", forKey: .type)
        }
    }
}

nonisolated public enum RunState: Codable, Hashable, Sendable {
    case runs
    case lingers
    case stops
    case stuck
    case done
    case failed
    case stopped

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "runs":
            self = .runs
        case "lingers":
            self = .lingers
        case "stops":
            self = .stops
        case "stuck":
            self = .stuck
        case "done":
            self = .done
        case "failed":
            self = .failed
        case "stopped":
            self = .stopped
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .runs:
            try container.encode("runs", forKey: .type)
        case .lingers:
            try container.encode("lingers", forKey: .type)
        case .stops:
            try container.encode("stops", forKey: .type)
        case .stuck:
            try container.encode("stuck", forKey: .type)
        case .done:
            try container.encode("done", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        case .stopped:
            try container.encode("stopped", forKey: .type)
        }
    }
}

nonisolated public enum ShellStage: Codable, Hashable, Sendable {
    case goes
    case stops
    case stuck
    case ended(reason: String)

    private enum CodingKeys: String, CodingKey {
        case type, reason
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "goes":
            self = .goes
        case "stops":
            self = .stops
        case "stuck":
            self = .stuck
        case "ended":
            self = .ended(reason: try container.decode(String.self, forKey: .reason))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .goes:
            try container.encode("goes", forKey: .type)
        case .stops:
            try container.encode("stops", forKey: .type)
        case .stuck:
            try container.encode("stuck", forKey: .type)
        case let .ended(reason):
            try container.encode("ended", forKey: .type)
            try container.encode(reason, forKey: .reason)
        }
    }
}

nonisolated public enum UsageSpan: Codable, Hashable, Sendable {
    case fiveHours
    case week
    case month

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "fiveHours":
            self = .fiveHours
        case "week":
            self = .week
        case "month":
            self = .month
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .fiveHours:
            try container.encode("fiveHours", forKey: .type)
        case .week:
            try container.encode("week", forKey: .type)
        case .month:
            try container.encode("month", forKey: .type)
        }
    }
}

nonisolated public enum LimitState: Codable, Hashable, Sendable {
    case reached
    case booked
    case asks
    case gaveUp

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "reached":
            self = .reached
        case "booked":
            self = .booked
        case "asks":
            self = .asks
        case "gaveUp":
            self = .gaveUp
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .reached:
            try container.encode("reached", forKey: .type)
        case .booked:
            try container.encode("booked", forKey: .type)
        case .asks:
            try container.encode("asks", forKey: .type)
        case .gaveUp:
            try container.encode("gaveUp", forKey: .type)
        }
    }
}

nonisolated public enum StopItem: Codable, Hashable, Sendable {
    case stop
    case stopping
    case force

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "stop":
            self = .stop
        case "stopping":
            self = .stopping
        case "force":
            self = .force
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .stop:
            try container.encode("stop", forKey: .type)
        case .stopping:
            try container.encode("stopping", forKey: .type)
        case .force:
            try container.encode("force", forKey: .type)
        }
    }
}

nonisolated public enum CompletionKind: Codable, Hashable, Sendable {
    case command
    case file
    case folder
    case bot(bot: PointedBot)

    private enum CodingKeys: String, CodingKey {
        case type, bot
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "command":
            self = .command
        case "file":
            self = .file
        case "folder":
            self = .folder
        case "bot":
            self = .bot(bot: try container.decode(PointedBot.self, forKey: .bot))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .command:
            try container.encode("command", forKey: .type)
        case .file:
            try container.encode("file", forKey: .type)
        case .folder:
            try container.encode("folder", forKey: .type)
        case let .bot(bot):
            try container.encode("bot", forKey: .type)
            try container.encode(bot, forKey: .bot)
        }
    }
}

nonisolated public enum WorktreeNote: Codable, Hashable, Sendable {
    case cleared(at: Double)
    case told(text: String)

    private enum CodingKeys: String, CodingKey {
        case type, at, text
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "cleared":
            self = .cleared(at: try container.decode(Double.self, forKey: .at))
        case "told":
            self = .told(text: try container.decode(String.self, forKey: .text))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .cleared(at):
            try container.encode("cleared", forKey: .type)
            try container.encode(at, forKey: .at)
        case let .told(text):
            try container.encode("told", forKey: .type)
            try container.encode(text, forKey: .text)
        }
    }
}

nonisolated public enum LimitOffer: Codable, Hashable, Sendable {
    case afterReset
    case now
    case again

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "afterReset":
            self = .afterReset
        case "now":
            self = .now
        case "again":
            self = .again
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .afterReset:
            try container.encode("afterReset", forKey: .type)
        case .now:
            try container.encode("now", forKey: .type)
        case .again:
            try container.encode("again", forKey: .type)
        }
    }
}

nonisolated public enum QueueState: Codable, Hashable, Sendable {
    case goes
    case onHold
    case atLimit
    case afterReset
    case lost

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "goes":
            self = .goes
        case "onHold":
            self = .onHold
        case "atLimit":
            self = .atLimit
        case "afterReset":
            self = .afterReset
        case "lost":
            self = .lost
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .goes:
            try container.encode("goes", forKey: .type)
        case .onHold:
            try container.encode("onHold", forKey: .type)
        case .atLimit:
            try container.encode("atLimit", forKey: .type)
        case .afterReset:
            try container.encode("afterReset", forKey: .type)
        case .lost:
            try container.encode("lost", forKey: .type)
        }
    }
}

nonisolated public enum ScheduleTrigger: Codable, Hashable, Sendable {
    case every(minutes: UInt32)
    case days(days: [UInt32], at: UInt32)
    case once(at: Int64)
    case unknown

    private enum CodingKeys: String, CodingKey {
        case type, at, days, minutes
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "every":
            self = .every(minutes: try container.decode(UInt32.self, forKey: .minutes))
        case "days":
            self = .days(days: try container.decode([UInt32].self, forKey: .days), at: try container.decode(UInt32.self, forKey: .at))
        case "once":
            self = .once(at: try container.decode(Int64.self, forKey: .at))
        case "unknown":
            self = .unknown
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .every(minutes):
            try container.encode("every", forKey: .type)
            try container.encode(minutes, forKey: .minutes)
        case let .days(days, at):
            try container.encode("days", forKey: .type)
            try container.encode(days, forKey: .days)
            try container.encode(at, forKey: .at)
        case let .once(at):
            try container.encode("once", forKey: .type)
            try container.encode(at, forKey: .at)
        case .unknown:
            try container.encode("unknown", forKey: .type)
        }
    }
}

nonisolated public enum BranchStart: Codable, Hashable, Sendable {
    case latestMain
    case current
    case local(branch: String)
    case remote(remote: String, branch: String)

    private enum CodingKeys: String, CodingKey {
        case type, branch, remote
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "latestMain":
            self = .latestMain
        case "current":
            self = .current
        case "local":
            self = .local(branch: try container.decode(String.self, forKey: .branch))
        case "remote":
            self = .remote(remote: try container.decode(String.self, forKey: .remote), branch: try container.decode(String.self, forKey: .branch))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .latestMain:
            try container.encode("latestMain", forKey: .type)
        case .current:
            try container.encode("current", forKey: .type)
        case let .local(branch):
            try container.encode("local", forKey: .type)
            try container.encode(branch, forKey: .branch)
        case let .remote(remote, branch):
            try container.encode("remote", forKey: .type)
            try container.encode(remote, forKey: .remote)
            try container.encode(branch, forKey: .branch)
        }
    }
}

nonisolated public enum PutAwayKind: Codable, Hashable, Sendable {
    case archived
    case snoozed

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "archived":
            self = .archived
        case "snoozed":
            self = .snoozed
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .archived:
            try container.encode("archived", forKey: .type)
        case .snoozed:
            try container.encode("snoozed", forKey: .type)
        }
    }
}

nonisolated public enum PickKind: Codable, Hashable, Sendable {
    case pulls
    case issues

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "pulls":
            self = .pulls
        case "issues":
            self = .issues
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .pulls:
            try container.encode("pulls", forKey: .type)
        case .issues:
            try container.encode("issues", forKey: .type)
        }
    }
}

nonisolated public enum PickMiss: Codable, Hashable, Sendable {
    case nothing
    case noSuch(number: UInt32)
    case elsewhere

    private enum CodingKeys: String, CodingKey {
        case type, number
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "nothing":
            self = .nothing
        case "noSuch":
            self = .noSuch(number: try container.decode(UInt32.self, forKey: .number))
        case "elsewhere":
            self = .elsewhere
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .nothing:
            try container.encode("nothing", forKey: .type)
        case let .noSuch(number):
            try container.encode("noSuch", forKey: .type)
            try container.encode(number, forKey: .number)
        case .elsewhere:
            try container.encode("elsewhere", forKey: .type)
        }
    }
}

nonisolated public enum RunResult: Codable, Hashable, Sendable {
    case running
    case waits
    case booked
    case done
    case failed
    case stopped
    case interrupted
    case limited

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "running":
            self = .running
        case "waits":
            self = .waits
        case "booked":
            self = .booked
        case "done":
            self = .done
        case "failed":
            self = .failed
        case "stopped":
            self = .stopped
        case "interrupted":
            self = .interrupted
        case "limited":
            self = .limited
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .running:
            try container.encode("running", forKey: .type)
        case .waits:
            try container.encode("waits", forKey: .type)
        case .booked:
            try container.encode("booked", forKey: .type)
        case .done:
            try container.encode("done", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        case .stopped:
            try container.encode("stopped", forKey: .type)
        case .interrupted:
            try container.encode("interrupted", forKey: .type)
        case .limited:
            try container.encode("limited", forKey: .type)
        }
    }
}

nonisolated public enum SkipReason: Codable, Hashable, Sendable {
    case running
    case waiting
    case inUse

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "running":
            self = .running
        case "waiting":
            self = .waiting
        case "inUse":
            self = .inUse
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .running:
            try container.encode("running", forKey: .type)
        case .waiting:
            try container.encode("waiting", forKey: .type)
        case .inUse:
            try container.encode("inUse", forKey: .type)
        }
    }
}

nonisolated public enum HolderState: Codable, Hashable, Sendable {
    case working
    case waiting
    case leftRunning

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "working":
            self = .working
        case "waiting":
            self = .waiting
        case "leftRunning":
            self = .leftRunning
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .working:
            try container.encode("working", forKey: .type)
        case .waiting:
            try container.encode("waiting", forKey: .type)
        case .leftRunning:
            try container.encode("leftRunning", forKey: .type)
        }
    }
}

nonisolated public enum SchedulePlace: Codable, Hashable, Sendable {
    case worktree
    case folder

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "worktree":
            self = .worktree
        case "folder":
            self = .folder
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .worktree:
            try container.encode("worktree", forKey: .type)
        case .folder:
            try container.encode("folder", forKey: .type)
        }
    }
}

nonisolated public enum SchedulePart: Codable, Hashable, Sendable {
    case instruction
    case project
    case place
    case time
    case agent
    case mode

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "instruction":
            self = .instruction
        case "project":
            self = .project
        case "place":
            self = .place
        case "time":
            self = .time
        case "agent":
            self = .agent
        case "mode":
            self = .mode
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .instruction:
            try container.encode("instruction", forKey: .type)
        case .project:
            try container.encode("project", forKey: .type)
        case .place:
            try container.encode("place", forKey: .type)
        case .time:
            try container.encode("time", forKey: .type)
        case .agent:
            try container.encode("agent", forKey: .type)
        case .mode:
            try container.encode("mode", forKey: .type)
        }
    }
}

nonisolated public enum WatchMark: Codable, Hashable, Sendable {
    case quiet
    case working
    case awaitsPush
    case paused
    case stuck
    case ended

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "quiet":
            self = .quiet
        case "working":
            self = .working
        case "awaitsPush":
            self = .awaitsPush
        case "paused":
            self = .paused
        case "stuck":
            self = .stuck
        case "ended":
            self = .ended
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .quiet:
            try container.encode("quiet", forKey: .type)
        case .working:
            try container.encode("working", forKey: .type)
        case .awaitsPush:
            try container.encode("awaitsPush", forKey: .type)
        case .paused:
            try container.encode("paused", forKey: .type)
        case .stuck:
            try container.encode("stuck", forKey: .type)
        case .ended:
            try container.encode("ended", forKey: .type)
        }
    }
}

nonisolated public enum SnoozeUntil: Codable, Hashable, Sendable {
    case hour
    case tomorrow
    case nextWeek
    case choose

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "hour":
            self = .hour
        case "tomorrow":
            self = .tomorrow
        case "nextWeek":
            self = .nextWeek
        case "choose":
            self = .choose
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .hour:
            try container.encode("hour", forKey: .type)
        case .tomorrow:
            try container.encode("tomorrow", forKey: .type)
        case .nextWeek:
            try container.encode("nextWeek", forKey: .type)
        case .choose:
            try container.encode("choose", forKey: .type)
        }
    }
}

nonisolated public enum OnSessions: Codable, Hashable, Sendable {
    case markUnread
    case archive
    case unarchive
    case snooze(until: SnoozeUntil)
    case endSnooze
    case delete

    private enum CodingKeys: String, CodingKey {
        case type, until
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "markUnread":
            self = .markUnread
        case "archive":
            self = .archive
        case "unarchive":
            self = .unarchive
        case "snooze":
            self = .snooze(until: try container.decode(SnoozeUntil.self, forKey: .until))
        case "endSnooze":
            self = .endSnooze
        case "delete":
            self = .delete
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .markUnread:
            try container.encode("markUnread", forKey: .type)
        case .archive:
            try container.encode("archive", forKey: .type)
        case .unarchive:
            try container.encode("unarchive", forKey: .type)
        case let .snooze(until):
            try container.encode("snooze", forKey: .type)
            try container.encode(until, forKey: .until)
        case .endSnooze:
            try container.encode("endSnooze", forKey: .type)
        case .delete:
            try container.encode("delete", forKey: .type)
        }
    }
}

nonisolated public enum PullState: Codable, Hashable, Sendable {
    case draft
    case open
    case merged
    case closed

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "draft":
            self = .draft
        case "open":
            self = .open
        case "merged":
            self = .merged
        case "closed":
            self = .closed
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .draft:
            try container.encode("draft", forKey: .type)
        case .open:
            try container.encode("open", forKey: .type)
        case .merged:
            try container.encode("merged", forKey: .type)
        case .closed:
            try container.encode("closed", forKey: .type)
        }
    }
}

nonisolated public enum MergeStanding: Codable, Hashable, Sendable {
    case merged
    case closed
    case draft
    case ready
    case blocked
    case behind
    case conflicts
    case checking
    case unclear

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "merged":
            self = .merged
        case "closed":
            self = .closed
        case "draft":
            self = .draft
        case "ready":
            self = .ready
        case "blocked":
            self = .blocked
        case "behind":
            self = .behind
        case "conflicts":
            self = .conflicts
        case "checking":
            self = .checking
        case "unclear":
            self = .unclear
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .merged:
            try container.encode("merged", forKey: .type)
        case .closed:
            try container.encode("closed", forKey: .type)
        case .draft:
            try container.encode("draft", forKey: .type)
        case .ready:
            try container.encode("ready", forKey: .type)
        case .blocked:
            try container.encode("blocked", forKey: .type)
        case .behind:
            try container.encode("behind", forKey: .type)
        case .conflicts:
            try container.encode("conflicts", forKey: .type)
        case .checking:
            try container.encode("checking", forKey: .type)
        case .unclear:
            try container.encode("unclear", forKey: .type)
        }
    }
}

nonisolated public enum MergeMethod: Codable, Hashable, Sendable {
    case merge
    case squash
    case rebase

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "merge":
            self = .merge
        case "squash":
            self = .squash
        case "rebase":
            self = .rebase
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .merge:
            try container.encode("merge", forKey: .type)
        case .squash:
            try container.encode("squash", forKey: .type)
        case .rebase:
            try container.encode("rebase", forKey: .type)
        }
    }
}

nonisolated public enum PostTo: Codable, Hashable, Sendable {
    case pull
    case talk(id: String)

    private enum CodingKeys: String, CodingKey {
        case type, id
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "pull":
            self = .pull
        case "talk":
            self = .talk(id: try container.decode(String.self, forKey: .id))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .pull:
            try container.encode("pull", forKey: .type)
        case let .talk(id):
            try container.encode("talk", forKey: .type)
            try container.encode(id, forKey: .id)
        }
    }
}

nonisolated public enum RerunObstacle: Codable, Hashable, Sendable {
    case running
    case tooOld
    case noPermission

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "running":
            self = .running
        case "tooOld":
            self = .tooOld
        case "noPermission":
            self = .noPermission
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .running:
            try container.encode("running", forKey: .type)
        case .tooOld:
            try container.encode("tooOld", forKey: .type)
        case .noPermission:
            try container.encode("noPermission", forKey: .type)
        }
    }
}

nonisolated public enum RerunState: Codable, Hashable, Sendable {
    case starting
    case started
    case refused(why: RerunObstacle)
    case changed
    case unclear
    case failed(trouble: GithubTrouble)

    private enum CodingKeys: String, CodingKey {
        case type, trouble, why
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "starting":
            self = .starting
        case "started":
            self = .started
        case "refused":
            self = .refused(why: try container.decode(RerunObstacle.self, forKey: .why))
        case "changed":
            self = .changed
        case "unclear":
            self = .unclear
        case "failed":
            self = .failed(trouble: try container.decode(GithubTrouble.self, forKey: .trouble))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .starting:
            try container.encode("starting", forKey: .type)
        case .started:
            try container.encode("started", forKey: .type)
        case let .refused(why):
            try container.encode("refused", forKey: .type)
            try container.encode(why, forKey: .why)
        case .changed:
            try container.encode("changed", forKey: .type)
        case .unclear:
            try container.encode("unclear", forKey: .type)
        case let .failed(trouble):
            try container.encode("failed", forKey: .type)
            try container.encode(trouble, forKey: .trouble)
        }
    }
}

nonisolated public enum PostObstacle: Codable, Hashable, Sendable {
    case ended
    case gone
    case locked
    case noPermission

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "ended":
            self = .ended
        case "gone":
            self = .gone
        case "locked":
            self = .locked
        case "noPermission":
            self = .noPermission
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .ended:
            try container.encode("ended", forKey: .type)
        case .gone:
            try container.encode("gone", forKey: .type)
        case .locked:
            try container.encode("locked", forKey: .type)
        case .noPermission:
            try container.encode("noPermission", forKey: .type)
        }
    }
}

nonisolated public enum PostState: Codable, Hashable, Sendable {
    case posting
    case resolving
    case reopening
    case refused(why: PostObstacle)
    case inReview
    case unclear
    case notPosted(trouble: GithubTrouble)
    case notSettled(trouble: GithubTrouble)

    private enum CodingKeys: String, CodingKey {
        case type, trouble, why
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "posting":
            self = .posting
        case "resolving":
            self = .resolving
        case "reopening":
            self = .reopening
        case "refused":
            self = .refused(why: try container.decode(PostObstacle.self, forKey: .why))
        case "inReview":
            self = .inReview
        case "unclear":
            self = .unclear
        case "notPosted":
            self = .notPosted(trouble: try container.decode(GithubTrouble.self, forKey: .trouble))
        case "notSettled":
            self = .notSettled(trouble: try container.decode(GithubTrouble.self, forKey: .trouble))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .posting:
            try container.encode("posting", forKey: .type)
        case .resolving:
            try container.encode("resolving", forKey: .type)
        case .reopening:
            try container.encode("reopening", forKey: .type)
        case let .refused(why):
            try container.encode("refused", forKey: .type)
            try container.encode(why, forKey: .why)
        case .inReview:
            try container.encode("inReview", forKey: .type)
        case .unclear:
            try container.encode("unclear", forKey: .type)
        case let .notPosted(trouble):
            try container.encode("notPosted", forKey: .type)
            try container.encode(trouble, forKey: .trouble)
        case let .notSettled(trouble):
            try container.encode("notSettled", forKey: .type)
            try container.encode(trouble, forKey: .trouble)
        }
    }
}

nonisolated public enum PullWork: Codable, Hashable, Sendable {
    case looking
    case merging
    case endingDraft
    case changed
    case unclear
    case merged
    case draftEnded
    case notMerged(trouble: GithubTrouble)
    case stillDraft(trouble: GithubTrouble)

    private enum CodingKeys: String, CodingKey {
        case type, trouble
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "looking":
            self = .looking
        case "merging":
            self = .merging
        case "endingDraft":
            self = .endingDraft
        case "changed":
            self = .changed
        case "unclear":
            self = .unclear
        case "merged":
            self = .merged
        case "draftEnded":
            self = .draftEnded
        case "notMerged":
            self = .notMerged(trouble: try container.decode(GithubTrouble.self, forKey: .trouble))
        case "stillDraft":
            self = .stillDraft(trouble: try container.decode(GithubTrouble.self, forKey: .trouble))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .looking:
            try container.encode("looking", forKey: .type)
        case .merging:
            try container.encode("merging", forKey: .type)
        case .endingDraft:
            try container.encode("endingDraft", forKey: .type)
        case .changed:
            try container.encode("changed", forKey: .type)
        case .unclear:
            try container.encode("unclear", forKey: .type)
        case .merged:
            try container.encode("merged", forKey: .type)
        case .draftEnded:
            try container.encode("draftEnded", forKey: .type)
        case let .notMerged(trouble):
            try container.encode("notMerged", forKey: .type)
            try container.encode(trouble, forKey: .trouble)
        case let .stillDraft(trouble):
            try container.encode("stillDraft", forKey: .type)
            try container.encode(trouble, forKey: .trouble)
        }
    }
}

nonisolated public enum MergeHurdle: Codable, Hashable, Sendable {
    case failed(names: String)
    case held(names: String)
    case running(names: String)
    case missing(names: String)
    case changesRequested(names: String)
    case lacksApproval
    case unresolved(count: UInt32)

    private enum CodingKeys: String, CodingKey {
        case type, count, names
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "failed":
            self = .failed(names: try container.decode(String.self, forKey: .names))
        case "held":
            self = .held(names: try container.decode(String.self, forKey: .names))
        case "running":
            self = .running(names: try container.decode(String.self, forKey: .names))
        case "missing":
            self = .missing(names: try container.decode(String.self, forKey: .names))
        case "changesRequested":
            self = .changesRequested(names: try container.decode(String.self, forKey: .names))
        case "lacksApproval":
            self = .lacksApproval
        case "unresolved":
            self = .unresolved(count: try container.decode(UInt32.self, forKey: .count))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .failed(names):
            try container.encode("failed", forKey: .type)
            try container.encode(names, forKey: .names)
        case let .held(names):
            try container.encode("held", forKey: .type)
            try container.encode(names, forKey: .names)
        case let .running(names):
            try container.encode("running", forKey: .type)
            try container.encode(names, forKey: .names)
        case let .missing(names):
            try container.encode("missing", forKey: .type)
            try container.encode(names, forKey: .names)
        case let .changesRequested(names):
            try container.encode("changesRequested", forKey: .type)
            try container.encode(names, forKey: .names)
        case .lacksApproval:
            try container.encode("lacksApproval", forKey: .type)
        case let .unresolved(count):
            try container.encode("unresolved", forKey: .type)
            try container.encode(count, forKey: .count)
        }
    }
}

nonisolated public enum MergeNote: Codable, Hashable, Sendable {
    case noPermission
    case queue
    case mergesItself

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "noPermission":
            self = .noPermission
        case "queue":
            self = .queue
        case "mergesItself":
            self = .mergesItself
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .noPermission:
            try container.encode("noPermission", forKey: .type)
        case .queue:
            try container.encode("queue", forKey: .type)
        case .mergesItself:
            try container.encode("mergesItself", forKey: .type)
        }
    }
}

nonisolated public enum FoldReason: Codable, Hashable, Sendable {
    case resolved
    case outdated
    case hidden

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "resolved":
            self = .resolved
        case "outdated":
            self = .outdated
        case "hidden":
            self = .hidden
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .resolved:
            try container.encode("resolved", forKey: .type)
        case .outdated:
            try container.encode("outdated", forKey: .type)
        case .hidden:
            try container.encode("hidden", forKey: .type)
        }
    }
}

nonisolated public enum PullNews: Codable, Hashable, Sendable {
    case commits(count: UInt32)
    case unclear

    private enum CodingKeys: String, CodingKey {
        case type, count
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "commits":
            self = .commits(count: try container.decode(UInt32.self, forKey: .count))
        case "unclear":
            self = .unclear
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .commits(count):
            try container.encode("commits", forKey: .type)
            try container.encode(count, forKey: .count)
        case .unclear:
            try container.encode("unclear", forKey: .type)
        }
    }
}

nonisolated public enum PullLog: Codable, Hashable, Sendable {
    case reading
    case read(text: String, cut: Bool)
    case failed(trouble: GithubTrouble)

    private enum CodingKeys: String, CodingKey {
        case type, cut, text, trouble
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "reading":
            self = .reading
        case "read":
            self = .read(text: try container.decode(String.self, forKey: .text), cut: try container.decode(Bool.self, forKey: .cut))
        case "failed":
            self = .failed(trouble: try container.decode(GithubTrouble.self, forKey: .trouble))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .reading:
            try container.encode("reading", forKey: .type)
        case let .read(text, cut):
            try container.encode("read", forKey: .type)
            try container.encode(text, forKey: .text)
            try container.encode(cut, forKey: .cut)
        case let .failed(trouble):
            try container.encode("failed", forKey: .type)
            try container.encode(trouble, forKey: .trouble)
        }
    }
}

nonisolated public enum ChecksState: Codable, Hashable, Sendable {
    case none
    case pending
    case passed
    case held
    case failed

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "none":
            self = .none
        case "pending":
            self = .pending
        case "passed":
            self = .passed
        case "held":
            self = .held
        case "failed":
            self = .failed
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .none:
            try container.encode("none", forKey: .type)
        case .pending:
            try container.encode("pending", forKey: .type)
        case .passed:
            try container.encode("passed", forKey: .type)
        case .held:
            try container.encode("held", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        }
    }
}

nonisolated public enum Step: Codable, Hashable, Sendable {
    case commit
    case commitAndPush
    case commitAndCreatePull
    case push
    case pushAndCreatePull
    case createPull
    case fixChecks
    case resolveConflicts
    case updateBranch

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "commit":
            self = .commit
        case "commitAndPush":
            self = .commitAndPush
        case "commitAndCreatePull":
            self = .commitAndCreatePull
        case "push":
            self = .push
        case "pushAndCreatePull":
            self = .pushAndCreatePull
        case "createPull":
            self = .createPull
        case "fixChecks":
            self = .fixChecks
        case "resolveConflicts":
            self = .resolveConflicts
        case "updateBranch":
            self = .updateBranch
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .commit:
            try container.encode("commit", forKey: .type)
        case .commitAndPush:
            try container.encode("commitAndPush", forKey: .type)
        case .commitAndCreatePull:
            try container.encode("commitAndCreatePull", forKey: .type)
        case .push:
            try container.encode("push", forKey: .type)
        case .pushAndCreatePull:
            try container.encode("pushAndCreatePull", forKey: .type)
        case .createPull:
            try container.encode("createPull", forKey: .type)
        case .fixChecks:
            try container.encode("fixChecks", forKey: .type)
        case .resolveConflicts:
            try container.encode("resolveConflicts", forKey: .type)
        case .updateBranch:
            try container.encode("updateBranch", forKey: .type)
        }
    }
}

nonisolated public enum StepObstacle: Codable, Hashable, Sendable {
    case noChanges
    case nowhere
    case noAccess
    case nothingToPush
    case noCommits
    case mainBranch
    case hasPull
    case unknown
    case pushing
    case working
    case queued
    case closed

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "noChanges":
            self = .noChanges
        case "nowhere":
            self = .nowhere
        case "noAccess":
            self = .noAccess
        case "nothingToPush":
            self = .nothingToPush
        case "noCommits":
            self = .noCommits
        case "mainBranch":
            self = .mainBranch
        case "hasPull":
            self = .hasPull
        case "unknown":
            self = .unknown
        case "pushing":
            self = .pushing
        case "working":
            self = .working
        case "queued":
            self = .queued
        case "closed":
            self = .closed
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .noChanges:
            try container.encode("noChanges", forKey: .type)
        case .nowhere:
            try container.encode("nowhere", forKey: .type)
        case .noAccess:
            try container.encode("noAccess", forKey: .type)
        case .nothingToPush:
            try container.encode("nothingToPush", forKey: .type)
        case .noCommits:
            try container.encode("noCommits", forKey: .type)
        case .mainBranch:
            try container.encode("mainBranch", forKey: .type)
        case .hasPull:
            try container.encode("hasPull", forKey: .type)
        case .unknown:
            try container.encode("unknown", forKey: .type)
        case .pushing:
            try container.encode("pushing", forKey: .type)
        case .working:
            try container.encode("working", forKey: .type)
        case .queued:
            try container.encode("queued", forKey: .type)
        case .closed:
            try container.encode("closed", forKey: .type)
        }
    }
}

nonisolated public enum TroubleKind: Codable, Hashable, Sendable {
    case missing
    case signedOut
    case noAnswer

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "missing":
            self = .missing
        case "signedOut":
            self = .signedOut
        case "noAnswer":
            self = .noAnswer
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .missing:
            try container.encode("missing", forKey: .type)
        case .signedOut:
            try container.encode("signedOut", forKey: .type)
        case .noAnswer:
            try container.encode("noAnswer", forKey: .type)
        }
    }
}

nonisolated public enum ProgramState: Codable, Hashable, Sendable {
    case unknown
    case usable
    case missing
    case tooOld
    case signedOut
    case unclear

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "unknown":
            self = .unknown
        case "usable":
            self = .usable
        case "missing":
            self = .missing
        case "tooOld":
            self = .tooOld
        case "signedOut":
            self = .signedOut
        case "unclear":
            self = .unclear
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .unknown:
            try container.encode("unknown", forKey: .type)
        case .usable:
            try container.encode("usable", forKey: .type)
        case .missing:
            try container.encode("missing", forKey: .type)
        case .tooOld:
            try container.encode("tooOld", forKey: .type)
        case .signedOut:
            try container.encode("signedOut", forKey: .type)
        case .unclear:
            try container.encode("unclear", forKey: .type)
        }
    }
}

nonisolated public enum SetupKind: Codable, Hashable, Sendable {
    case install
    case update
    case signIn

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "install":
            self = .install
        case "update":
            self = .update
        case "signIn":
            self = .signIn
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .install:
            try container.encode("install", forKey: .type)
        case .update:
            try container.encode("update", forKey: .type)
        case .signIn:
            try container.encode("signIn", forKey: .type)
        }
    }
}

nonisolated public enum AgentMode: Codable, Hashable, Sendable {
    case ask
    case acceptEdits
    case auto
    case full

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "ask":
            self = .ask
        case "acceptEdits":
            self = .acceptEdits
        case "auto":
            self = .auto
        case "full":
            self = .full
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .ask:
            try container.encode("ask", forKey: .type)
        case .acceptEdits:
            try container.encode("acceptEdits", forKey: .type)
        case .auto:
            try container.encode("auto", forKey: .type)
        case .full:
            try container.encode("full", forKey: .type)
        }
    }
}

nonisolated public enum AcceptedWork: Codable, Hashable, Sendable {
    case edits
    case editsInFolder
    case sandboxed

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "edits":
            self = .edits
        case "editsInFolder":
            self = .editsInFolder
        case "sandboxed":
            self = .sandboxed
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .edits:
            try container.encode("edits", forKey: .type)
        case .editsInFolder:
            try container.encode("editsInFolder", forKey: .type)
        case .sandboxed:
            try container.encode("sandboxed", forKey: .type)
        }
    }
}

nonisolated public enum NotificationSetting: Codable, Hashable, Sendable {
    case answers
    case done
    case failures
    case sound

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "answers":
            self = .answers
        case "done":
            self = .done
        case "failures":
            self = .failures
        case "sound":
            self = .sound
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .answers:
            try container.encode("answers", forKey: .type)
        case .done:
            try container.encode("done", forKey: .type)
        case .failures:
            try container.encode("failures", forKey: .type)
        case .sound:
            try container.encode("sound", forKey: .type)
        }
    }
}

nonisolated public enum DelegationChoice: Codable, Hashable, Sendable {
    case off
    case auto
    case always

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "off":
            self = .off
        case "auto":
            self = .auto
        case "always":
            self = .always
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .off:
            try container.encode("off", forKey: .type)
        case .auto:
            try container.encode("auto", forKey: .type)
        case .always:
            try container.encode("always", forKey: .type)
        }
    }
}

nonisolated public enum WorkKind: Codable, Hashable, Sendable {
    case command
    case edit
    case read
    case search
    case memory
    case other
    case unknown

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "command":
            self = .command
        case "edit":
            self = .edit
        case "read":
            self = .read
        case "search":
            self = .search
        case "memory":
            self = .memory
        case "other":
            self = .other
        default:
            self = .unknown
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .command:
            try container.encode("command", forKey: .type)
        case .edit:
            try container.encode("edit", forKey: .type)
        case .read:
            try container.encode("read", forKey: .type)
        case .search:
            try container.encode("search", forKey: .type)
        case .memory:
            try container.encode("memory", forKey: .type)
        case .other:
            try container.encode("other", forKey: .type)
        case .unknown:
            try container.encode("unknown", forKey: .type)
        }
    }
}

nonisolated public enum WorkStatus: Codable, Hashable, Sendable {
    case running
    case done
    case failed

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "running":
            self = .running
        case "done":
            self = .done
        case "failed":
            self = .failed
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .running:
            try container.encode("running", forKey: .type)
        case .done:
            try container.encode("done", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        }
    }
}

nonisolated public enum ChatRow: Codable, Hashable, Sendable {
    case user(id: UInt32, text: String, mentions: [BotMention], attachments: [AttachmentItem], quotes: [QuoteItem], canRedo: Bool)
    case redone(id: UInt32, canUndo: Bool)
    case compacted(id: UInt32)
    case app(id: UInt32, text: String, reason: AppReason)
    case assistant(id: UInt32, text: String, streaming: Bool)
    case work(id: UInt32, summary: String, hasFailed: Bool, isOpen: Bool, entries: [WorkEntry])
    case errand(id: UInt32, errand: ErrandItem)
    case interrupted(id: UInt32, by: Interruption, canContinue: Bool)
    case failed(id: UInt32, text: String, resetsAt: Double?, remedy: Remedy?, failure: Failure)
    case renewed(id: UInt32, text: String, turns: UInt32)
    case remembered(id: UInt32, note: String, file: String?)
    case notRemembered(id: UInt32, note: String, reason: String)
    case notAsked(id: UInt32, text: String)
    case noWorkers(id: UInt32, text: String)
    case turnEnd(id: UInt32, seconds: UInt32, tokens: TokenCounts?, changes: ChangeCounts?, hasAnswer: Bool)
    case unreadable(id: UInt32)

    private enum CodingKeys: String, CodingKey {
        case type, attachments, by, canContinue, canRedo, canUndo, changes, entries, errand, failure, file, hasAnswer, hasFailed, id, isOpen, mentions, note, quotes, reason, remedy, resetsAt, seconds, streaming, summary, text, tokens, turns
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "user":
            self = .user(id: try container.decode(UInt32.self, forKey: .id), text: try container.decode(String.self, forKey: .text), mentions: try container.decode([BotMention].self, forKey: .mentions), attachments: try container.decode([AttachmentItem].self, forKey: .attachments), quotes: try container.decode([QuoteItem].self, forKey: .quotes), canRedo: try container.decode(Bool.self, forKey: .canRedo))
        case "redone":
            self = .redone(id: try container.decode(UInt32.self, forKey: .id), canUndo: try container.decode(Bool.self, forKey: .canUndo))
        case "compacted":
            self = .compacted(id: try container.decode(UInt32.self, forKey: .id))
        case "app":
            self = .app(id: try container.decode(UInt32.self, forKey: .id), text: try container.decode(String.self, forKey: .text), reason: try container.decode(AppReason.self, forKey: .reason))
        case "assistant":
            self = .assistant(id: try container.decode(UInt32.self, forKey: .id), text: try container.decode(String.self, forKey: .text), streaming: try container.decode(Bool.self, forKey: .streaming))
        case "work":
            self = .work(id: try container.decode(UInt32.self, forKey: .id), summary: try container.decode(String.self, forKey: .summary), hasFailed: try container.decode(Bool.self, forKey: .hasFailed), isOpen: try container.decode(Bool.self, forKey: .isOpen), entries: try container.decode([WorkEntry].self, forKey: .entries))
        case "errand":
            self = .errand(id: try container.decode(UInt32.self, forKey: .id), errand: try container.decode(ErrandItem.self, forKey: .errand))
        case "interrupted":
            self = .interrupted(id: try container.decode(UInt32.self, forKey: .id), by: try container.decode(Interruption.self, forKey: .by), canContinue: try container.decode(Bool.self, forKey: .canContinue))
        case "failed":
            self = .failed(id: try container.decode(UInt32.self, forKey: .id), text: try container.decode(String.self, forKey: .text), resetsAt: try container.decodeIfPresent(Double.self, forKey: .resetsAt), remedy: try container.decodeIfPresent(Remedy.self, forKey: .remedy), failure: try container.decode(Failure.self, forKey: .failure))
        case "renewed":
            self = .renewed(id: try container.decode(UInt32.self, forKey: .id), text: try container.decode(String.self, forKey: .text), turns: try container.decode(UInt32.self, forKey: .turns))
        case "remembered":
            self = .remembered(id: try container.decode(UInt32.self, forKey: .id), note: try container.decode(String.self, forKey: .note), file: try container.decodeIfPresent(String.self, forKey: .file))
        case "notRemembered":
            self = .notRemembered(id: try container.decode(UInt32.self, forKey: .id), note: try container.decode(String.self, forKey: .note), reason: try container.decode(String.self, forKey: .reason))
        case "notAsked":
            self = .notAsked(id: try container.decode(UInt32.self, forKey: .id), text: try container.decode(String.self, forKey: .text))
        case "noWorkers":
            self = .noWorkers(id: try container.decode(UInt32.self, forKey: .id), text: try container.decode(String.self, forKey: .text))
        case "turnEnd":
            self = .turnEnd(id: try container.decode(UInt32.self, forKey: .id), seconds: try container.decode(UInt32.self, forKey: .seconds), tokens: try container.decodeIfPresent(TokenCounts.self, forKey: .tokens), changes: try container.decodeIfPresent(ChangeCounts.self, forKey: .changes), hasAnswer: try container.decode(Bool.self, forKey: .hasAnswer))
        default:
            self = .unreadable(id: try container.decode(UInt32.self, forKey: .id))
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .user(id, text, mentions, attachments, quotes, canRedo):
            try container.encode("user", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
            try container.encode(mentions, forKey: .mentions)
            try container.encode(attachments, forKey: .attachments)
            try container.encode(quotes, forKey: .quotes)
            try container.encode(canRedo, forKey: .canRedo)
        case let .redone(id, canUndo):
            try container.encode("redone", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(canUndo, forKey: .canUndo)
        case let .compacted(id):
            try container.encode("compacted", forKey: .type)
            try container.encode(id, forKey: .id)
        case let .app(id, text, reason):
            try container.encode("app", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
            try container.encode(reason, forKey: .reason)
        case let .assistant(id, text, streaming):
            try container.encode("assistant", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
            try container.encode(streaming, forKey: .streaming)
        case let .work(id, summary, hasFailed, isOpen, entries):
            try container.encode("work", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(summary, forKey: .summary)
            try container.encode(hasFailed, forKey: .hasFailed)
            try container.encode(isOpen, forKey: .isOpen)
            try container.encode(entries, forKey: .entries)
        case let .errand(id, errand):
            try container.encode("errand", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(errand, forKey: .errand)
        case let .interrupted(id, by, canContinue):
            try container.encode("interrupted", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(by, forKey: .by)
            try container.encode(canContinue, forKey: .canContinue)
        case let .failed(id, text, resetsAt, remedy, failure):
            try container.encode("failed", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
            try container.encodeIfPresent(resetsAt, forKey: .resetsAt)
            try container.encodeIfPresent(remedy, forKey: .remedy)
            try container.encode(failure, forKey: .failure)
        case let .renewed(id, text, turns):
            try container.encode("renewed", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
            try container.encode(turns, forKey: .turns)
        case let .remembered(id, note, file):
            try container.encode("remembered", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(note, forKey: .note)
            try container.encodeIfPresent(file, forKey: .file)
        case let .notRemembered(id, note, reason):
            try container.encode("notRemembered", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(note, forKey: .note)
            try container.encode(reason, forKey: .reason)
        case let .notAsked(id, text):
            try container.encode("notAsked", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
        case let .noWorkers(id, text):
            try container.encode("noWorkers", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
        case let .turnEnd(id, seconds, tokens, changes, hasAnswer):
            try container.encode("turnEnd", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(seconds, forKey: .seconds)
            try container.encodeIfPresent(tokens, forKey: .tokens)
            try container.encodeIfPresent(changes, forKey: .changes)
            try container.encode(hasAnswer, forKey: .hasAnswer)
        case let .unreadable(id):
            try container.encode("unreadable", forKey: .type)
            try container.encode(id, forKey: .id)
        }
    }
}

nonisolated public enum Interruption: Codable, Hashable, Sendable {
    case user
    case quit
    case crash

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "user":
            self = .user
        case "quit":
            self = .quit
        case "crash":
            self = .crash
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .user:
            try container.encode("user", forKey: .type)
        case .quit:
            try container.encode("quit", forKey: .type)
        case .crash:
            try container.encode("crash", forKey: .type)
        }
    }
}

nonisolated public enum Failure: Codable, Hashable, Sendable {
    case error
    case limit
    case unprepared
    case lost

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "error":
            self = .error
        case "limit":
            self = .limit
        case "unprepared":
            self = .unprepared
        case "lost":
            self = .lost
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .error:
            try container.encode("error", forKey: .type)
        case .limit:
            try container.encode("limit", forKey: .type)
        case .unprepared:
            try container.encode("unprepared", forKey: .type)
        case .lost:
            try container.encode("lost", forKey: .type)
        }
    }
}

nonisolated public enum Remedy: Codable, Hashable, Sendable {
    case setUp(agent: String)
    case chooseFolder(project: String)

    private enum CodingKeys: String, CodingKey {
        case type, agent, project
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "setUp":
            self = .setUp(agent: try container.decode(String.self, forKey: .agent))
        case "chooseFolder":
            self = .chooseFolder(project: try container.decode(String.self, forKey: .project))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .setUp(agent):
            try container.encode("setUp", forKey: .type)
            try container.encode(agent, forKey: .agent)
        case let .chooseFolder(project):
            try container.encode("chooseFolder", forKey: .type)
            try container.encode(project, forKey: .project)
        }
    }
}

nonisolated public enum SidePanel: Codable, Hashable, Sendable {
    case changes
    case errand
    case pull

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "changes":
            self = .changes
        case "errand":
            self = .errand
        case "pull":
            self = .pull
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .changes:
            try container.encode("changes", forKey: .type)
        case .errand:
            try container.encode("errand", forKey: .type)
        case .pull:
            try container.encode("pull", forKey: .type)
        }
    }
}

nonisolated public enum ErrandState: Codable, Hashable, Sendable {
    case running
    case done
    case stopped
    case failed
    case limited
    case timedOut
    case cutOff

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "running":
            self = .running
        case "done":
            self = .done
        case "stopped":
            self = .stopped
        case "failed":
            self = .failed
        case "limited":
            self = .limited
        case "timedOut":
            self = .timedOut
        case "cutOff":
            self = .cutOff
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .running:
            try container.encode("running", forKey: .type)
        case .done:
            try container.encode("done", forKey: .type)
        case .stopped:
            try container.encode("stopped", forKey: .type)
        case .failed:
            try container.encode("failed", forKey: .type)
        case .limited:
            try container.encode("limited", forKey: .type)
        case .timedOut:
            try container.encode("timedOut", forKey: .type)
        case .cutOff:
            try container.encode("cutOff", forKey: .type)
        }
    }
}

nonisolated public enum AppReason: Codable, Hashable, Sendable {
    case watch
    case limit
    case cutOff
    case schedule
    case workers
    case errand

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "watch":
            self = .watch
        case "limit":
            self = .limit
        case "cutOff":
            self = .cutOff
        case "schedule":
            self = .schedule
        case "workers":
            self = .workers
        case "errand":
            self = .errand
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .watch:
            try container.encode("watch", forKey: .type)
        case .limit:
            try container.encode("limit", forKey: .type)
        case .cutOff:
            try container.encode("cutOff", forKey: .type)
        case .schedule:
            try container.encode("schedule", forKey: .type)
        case .workers:
            try container.encode("workers", forKey: .type)
        case .errand:
            try container.encode("errand", forKey: .type)
        }
    }
}

nonisolated public enum WorkResult: Codable, Hashable, Sendable {
    case text(start: String, hidden: UInt32, omitted: UInt32, end: String)
    case patch(hunks: [HunkItem], hidden: UInt32, omitted: UInt32)
    case read(first: UInt32, last: UInt32, total: UInt32)

    private enum CodingKeys: String, CodingKey {
        case type, end, first, hidden, hunks, last, omitted, start, total
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "text":
            self = .text(start: try container.decode(String.self, forKey: .start), hidden: try container.decode(UInt32.self, forKey: .hidden), omitted: try container.decode(UInt32.self, forKey: .omitted), end: try container.decode(String.self, forKey: .end))
        case "patch":
            self = .patch(hunks: try container.decode([HunkItem].self, forKey: .hunks), hidden: try container.decode(UInt32.self, forKey: .hidden), omitted: try container.decode(UInt32.self, forKey: .omitted))
        case "read":
            self = .read(first: try container.decode(UInt32.self, forKey: .first), last: try container.decode(UInt32.self, forKey: .last), total: try container.decode(UInt32.self, forKey: .total))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .text(start, hidden, omitted, end):
            try container.encode("text", forKey: .type)
            try container.encode(start, forKey: .start)
            try container.encode(hidden, forKey: .hidden)
            try container.encode(omitted, forKey: .omitted)
            try container.encode(end, forKey: .end)
        case let .patch(hunks, hidden, omitted):
            try container.encode("patch", forKey: .type)
            try container.encode(hunks, forKey: .hunks)
            try container.encode(hidden, forKey: .hidden)
            try container.encode(omitted, forKey: .omitted)
        case let .read(first, last, total):
            try container.encode("read", forKey: .type)
            try container.encode(first, forKey: .first)
            try container.encode(last, forKey: .last)
            try container.encode(total, forKey: .total)
        }
    }
}

nonisolated public enum TabItem: Codable, Hashable, Sendable {
    case run(run: RunItem)
    case shell(shell: ShellItem)

    private enum CodingKeys: String, CodingKey {
        case type, run, shell
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "run":
            self = .run(run: try container.decode(RunItem.self, forKey: .run))
        case "shell":
            self = .shell(shell: try container.decode(ShellItem.self, forKey: .shell))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .run(run):
            try container.encode("run", forKey: .type)
            try container.encode(run, forKey: .run)
        case let .shell(shell):
            try container.encode("shell", forKey: .type)
            try container.encode(shell, forKey: .shell)
        }
    }
}

nonisolated public enum Completing: Codable, Hashable, Sendable {
    case file(text: String)
    case command(text: String)

    private enum CodingKeys: String, CodingKey {
        case type, text
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "file":
            self = .file(text: try container.decode(String.self, forKey: .text))
        case "command":
            self = .command(text: try container.decode(String.self, forKey: .text))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .file(text):
            try container.encode("file", forKey: .type)
            try container.encode(text, forKey: .text)
        case let .command(text):
            try container.encode("command", forKey: .type)
            try container.encode(text, forKey: .text)
        }
    }
}

nonisolated public enum SessionPlace: Codable, Hashable, Sendable {
    case folder
    case newWorktree
    case worktree

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "folder":
            self = .folder
        case "newWorktree":
            self = .newWorktree
        case "worktree":
            self = .worktree
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .folder:
            try container.encode("folder", forKey: .type)
        case .newWorktree:
            try container.encode("newWorktree", forKey: .type)
        case .worktree:
            try container.encode("worktree", forKey: .type)
        }
    }
}

nonisolated public enum Departure: Codable, Hashable, Sendable {
    case quit
    case update

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "quit":
            self = .quit
        case "update":
            self = .update
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .quit:
            try container.encode("quit", forKey: .type)
        case .update:
            try container.encode("update", forKey: .type)
        }
    }
}

nonisolated public enum DepartureStage: Codable, Hashable, Sendable {
    case works
    case waits
    case programs
    case unsaved
    case edits
    case ending

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "works":
            self = .works
        case "waits":
            self = .waits
        case "programs":
            self = .programs
        case "unsaved":
            self = .unsaved
        case "edits":
            self = .edits
        case "ending":
            self = .ending
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .works:
            try container.encode("works", forKey: .type)
        case .waits:
            try container.encode("waits", forKey: .type)
        case .programs:
            try container.encode("programs", forKey: .type)
        case .unsaved:
            try container.encode("unsaved", forKey: .type)
        case .edits:
            try container.encode("edits", forKey: .type)
        case .ending:
            try container.encode("ending", forKey: .type)
        }
    }
}

nonisolated public enum SessionProgress: Codable, Hashable, Sendable {
    case agent
    case preparing
    case written(process: UInt32?)
    case rewinding
    case removing
    case stopping
    case stopIsLate
    case workers
    case subagents

    private enum CodingKeys: String, CodingKey {
        case type, process
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "agent":
            self = .agent
        case "preparing":
            self = .preparing
        case "written":
            self = .written(process: try container.decodeIfPresent(UInt32.self, forKey: .process))
        case "rewinding":
            self = .rewinding
        case "removing":
            self = .removing
        case "stopping":
            self = .stopping
        case "stopIsLate":
            self = .stopIsLate
        case "workers":
            self = .workers
        case "subagents":
            self = .subagents
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .agent:
            try container.encode("agent", forKey: .type)
        case .preparing:
            try container.encode("preparing", forKey: .type)
        case let .written(process):
            try container.encode("written", forKey: .type)
            try container.encodeIfPresent(process, forKey: .process)
        case .rewinding:
            try container.encode("rewinding", forKey: .type)
        case .removing:
            try container.encode("removing", forKey: .type)
        case .stopping:
            try container.encode("stopping", forKey: .type)
        case .stopIsLate:
            try container.encode("stopIsLate", forKey: .type)
        case .workers:
            try container.encode("workers", forKey: .type)
        case .subagents:
            try container.encode("subagents", forKey: .type)
        }
    }
}

nonisolated public enum RedoState: Codable, Hashable, Sendable {
    case looking
    case stopsFirst
    case ready
    case blocked
    case runs

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "looking":
            self = .looking
        case "stopsFirst":
            self = .stopsFirst
        case "ready":
            self = .ready
        case "blocked":
            self = .blocked
        case "runs":
            self = .runs
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .looking:
            try container.encode("looking", forKey: .type)
        case .stopsFirst:
            try container.encode("stopsFirst", forKey: .type)
        case .ready:
            try container.encode("ready", forKey: .type)
        case .blocked:
            try container.encode("blocked", forKey: .type)
        case .runs:
            try container.encode("runs", forKey: .type)
        }
    }
}

nonisolated public enum FileChange: Codable, Hashable, Sendable {
    case added
    case modified
    case deleted
    case renamed

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "added":
            self = .added
        case "modified":
            self = .modified
        case "deleted":
            self = .deleted
        case "renamed":
            self = .renamed
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .added:
            try container.encode("added", forKey: .type)
        case .modified:
            try container.encode("modified", forKey: .type)
        case .deleted:
            try container.encode("deleted", forKey: .type)
        case .renamed:
            try container.encode("renamed", forKey: .type)
        }
    }
}

nonisolated public enum LineChange: Codable, Hashable, Sendable {
    case same
    case added
    case removed

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "same":
            self = .same
        case "added":
            self = .added
        case "removed":
            self = .removed
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .same:
            try container.encode("same", forKey: .type)
        case .added:
            try container.encode("added", forKey: .type)
        case .removed:
            try container.encode("removed", forKey: .type)
        }
    }
}

nonisolated public enum LineSide: Codable, Hashable, Sendable {
    case old
    case new

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "old":
            self = .old
        case "new":
            self = .new
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .old:
            try container.encode("old", forKey: .type)
        case .new:
            try container.encode("new", forKey: .type)
        }
    }
}

nonisolated public enum ChangesScope: Codable, Hashable, Sendable {
    case uncommitted
    case branch
    case turn(id: UInt32)

    private enum CodingKeys: String, CodingKey {
        case type, id
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "uncommitted":
            self = .uncommitted
        case "branch":
            self = .branch
        case "turn":
            self = .turn(id: try container.decode(UInt32.self, forKey: .id))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .uncommitted:
            try container.encode("uncommitted", forKey: .type)
        case .branch:
            try container.encode("branch", forKey: .type)
        case let .turn(id):
            try container.encode("turn", forKey: .type)
            try container.encode(id, forKey: .id)
        }
    }
}

nonisolated public enum ChangesState: Codable, Hashable, Sendable {
    case noSession
    case loading
    case ready
    case noRepository
    case noBase
    case cleared
    case failed(text: String)

    private enum CodingKeys: String, CodingKey {
        case type, text
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "noSession":
            self = .noSession
        case "loading":
            self = .loading
        case "ready":
            self = .ready
        case "noRepository":
            self = .noRepository
        case "noBase":
            self = .noBase
        case "cleared":
            self = .cleared
        case "failed":
            self = .failed(text: try container.decode(String.self, forKey: .text))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .noSession:
            try container.encode("noSession", forKey: .type)
        case .loading:
            try container.encode("loading", forKey: .type)
        case .ready:
            try container.encode("ready", forKey: .type)
        case .noRepository:
            try container.encode("noRepository", forKey: .type)
        case .noBase:
            try container.encode("noBase", forKey: .type)
        case .cleared:
            try container.encode("cleared", forKey: .type)
        case let .failed(text):
            try container.encode("failed", forKey: .type)
            try container.encode(text, forKey: .text)
        }
    }
}

nonisolated public enum Writing: Codable, Hashable, Sendable {
    case message(text: String, mentions: [BotMention])
    case again(redo: String, text: String, mentions: [BotMention])
    case comment(place: CommentPlace, comment: WrittenComment?)
    case answers(errand: String?, inquiry: String, answers: [WrittenAnswer])
    case reply(pull: String, to: PostTo, text: String)

    private enum CodingKeys: String, CodingKey {
        case type, answers, comment, errand, inquiry, mentions, place, pull, redo, text, to
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "message":
            self = .message(text: try container.decode(String.self, forKey: .text), mentions: try container.decode([BotMention].self, forKey: .mentions))
        case "again":
            self = .again(redo: try container.decode(String.self, forKey: .redo), text: try container.decode(String.self, forKey: .text), mentions: try container.decode([BotMention].self, forKey: .mentions))
        case "comment":
            self = .comment(place: try container.decode(CommentPlace.self, forKey: .place), comment: try container.decodeIfPresent(WrittenComment.self, forKey: .comment))
        case "answers":
            self = .answers(errand: try container.decodeIfPresent(String.self, forKey: .errand), inquiry: try container.decode(String.self, forKey: .inquiry), answers: try container.decode([WrittenAnswer].self, forKey: .answers))
        case "reply":
            self = .reply(pull: try container.decode(String.self, forKey: .pull), to: try container.decode(PostTo.self, forKey: .to), text: try container.decode(String.self, forKey: .text))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .message(text, mentions):
            try container.encode("message", forKey: .type)
            try container.encode(text, forKey: .text)
            try container.encode(mentions, forKey: .mentions)
        case let .again(redo, text, mentions):
            try container.encode("again", forKey: .type)
            try container.encode(redo, forKey: .redo)
            try container.encode(text, forKey: .text)
            try container.encode(mentions, forKey: .mentions)
        case let .comment(place, comment):
            try container.encode("comment", forKey: .type)
            try container.encode(place, forKey: .place)
            try container.encodeIfPresent(comment, forKey: .comment)
        case let .answers(errand, inquiry, answers):
            try container.encode("answers", forKey: .type)
            try container.encodeIfPresent(errand, forKey: .errand)
            try container.encode(inquiry, forKey: .inquiry)
            try container.encode(answers, forKey: .answers)
        case let .reply(pull, to, text):
            try container.encode("reply", forKey: .type)
            try container.encode(pull, forKey: .pull)
            try container.encode(to, forKey: .to)
            try container.encode(text, forKey: .text)
        }
    }
}

nonisolated public enum ComposePlace: Codable, Hashable, Sendable {
    case message
    case comment

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "message":
            self = .message
        case "comment":
            self = .comment
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .message:
            try container.encode("message", forKey: .type)
        case .comment:
            try container.encode("comment", forKey: .type)
        }
    }
}

nonisolated public enum SendNote: Codable, Hashable, Sendable {
    case denies(count: UInt32, others: UInt32)
    case answers
    case leavesApprovals(count: UInt32)
    case leavesQuestions
    case outOfView(count: UInt32)

    private enum CodingKeys: String, CodingKey {
        case type, count, others
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "denies":
            self = .denies(count: try container.decode(UInt32.self, forKey: .count), others: try container.decode(UInt32.self, forKey: .others))
        case "answers":
            self = .answers
        case "leavesApprovals":
            self = .leavesApprovals(count: try container.decode(UInt32.self, forKey: .count))
        case "leavesQuestions":
            self = .leavesQuestions
        case "outOfView":
            self = .outOfView(count: try container.decode(UInt32.self, forKey: .count))
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case let .denies(count, others):
            try container.encode("denies", forKey: .type)
            try container.encode(count, forKey: .count)
            try container.encode(others, forKey: .others)
        case .answers:
            try container.encode("answers", forKey: .type)
        case let .leavesApprovals(count):
            try container.encode("leavesApprovals", forKey: .type)
            try container.encode(count, forKey: .count)
        case .leavesQuestions:
            try container.encode("leavesQuestions", forKey: .type)
        case let .outOfView(count):
            try container.encode("outOfView", forKey: .type)
            try container.encode(count, forKey: .count)
        }
    }
}

nonisolated public enum Decision: Codable, Hashable, Sendable {
    case allow
    case allowForSession
    case deny

    private enum CodingKeys: String, CodingKey {
        case type
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "allow":
            self = .allow
        case "allowForSession":
            self = .allowForSession
        case "deny":
            self = .deny
        case let other:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "unknown \(other)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .allow:
            try container.encode("allow", forKey: .type)
        case .allowForSession:
            try container.encode("allowForSession", forKey: .type)
        case .deny:
            try container.encode("deny", forKey: .type)
        }
    }
}

nonisolated public enum Action: Codable, Hashable, Sendable {
    case addProject
    case removeProject(project: String)
    case chooseProjectFolder(project: String)
    case revealProject(project: String)
    case setExpanded(project: String, on: Bool)
    case selectSession(session: String)
    case newSession(project: String?, bot: String?, inFolder: Bool)
    case deleteSession(session: String)
    case askToRename(session: String)
    case revealSession(session: String)
    case copyFolder(session: String)
    case markUnread(session: String)
    case setArchived(session: String, on: Bool)
    case setArchiveExpanded(project: String, on: Bool)
    case setInactiveExpanded(project: String, on: Bool)
    case setGroupExpanded(group: SidebarGroup, on: Bool)
    case keepSession(session: String, pull: UInt32)
    case snooze(session: String, until: SnoozeUntil)
    case endSnooze(session: String)
    case undoPutAway(id: String)
    case doToSessions(sessions: [String], what: OnSessions)
    case pickSession(session: String, extends: Bool)
    case pickBeside(forward: Bool)
    case leavePicked
    case doToPicked(what: OnSessions)
    case showPull(session: String)
    case useProjectBot(project: String, bot: String)
    case showBotFile(sheet: String, file: UInt32)
    case agreeToBot(sheet: String)
    case closeBotSheet(sheet: String)
    case editBot(project: String?, bot: String)
    case saveBot(draft: String, project: String?, bot: String?, mark: String?, name: String, body: String, symbol: BotSymbol, agent: BotAgent?)
    case deleteBot(project: String?, bot: String)
    case revealBot(project: String?, bot: String)
    case showMemory(project: String?, bot: String)
    case showSessionMemory(session: String, errand: String?)
    case saveMemory(sheet: String, pages: [MemoryPage])
    case closeMemory(sheet: String)
    case send(session: String, text: String, mentions: [BotMention], denies: [String])
    case queue(session: String, text: String, mentions: [BotMention])
    case sendQueued(session: String, id: String, denies: [String])
    case editQueued(session: String, id: String)
    case removeQueued(session: String, id: String)
    case recall(session: String, earlier: Bool)
    case resumeQueue(session: String)
    case stop(session: String)
    case forceStop(session: String)
    case beginRedo(session: String, row: UInt32)
    case setRedoFiles(session: String, on: Bool)
    case cancelRedo(session: String)
    case redo(session: String, redo: String, text: String, mentions: [BotMention])
    case beginUndo(session: String)
    case undo(session: String)
    case renewConversation(session: String)
    case continueCutOff(session: String)
    case keepUnfinished(session: String)
    case openWork(session: String, errand: String?, row: UInt32, on: Bool)
    case showEarlier(session: String, row: UInt32, toStart: Bool)
    case find(session: String, text: String, near: UInt32)
    case findBeside(session: String, forward: Bool)
    case showResult(session: String, errand: String?, tool: String, full: Bool)
    case copyAnswer(session: String, errand: String?, row: UInt32)
    case decide(session: String, errand: String?, approval: String, decision: Decision)
    case seeApproval(session: String, errand: String?, approval: String, inView: Bool)
    case takeChoice(session: String, at: QuestionSpot, choice: UInt32)
    case pickChoice(session: String, number: UInt32)
    case writeOwnAnswer(session: String, at: QuestionSpot, own: String)
    case focusQuestion(session: String, at: QuestionSpot, on: Bool)
    case turnToQuestion(session: String, forward: Bool)
    case submitAnswers(session: String, of: InquiryKey?)
    case compose(session: String, place: ComposePlace, on: Bool)
    case complete(session: String, place: ComposePlace, of: Completing?)
    case chooseFiles(session: String)
    case attach(session: String, paths: [String])
    case attachImage(session: String, data: String)
    case bring(session: String, id: String)
    case stopBringing(session: String, id: String)
    case removeAttachment(session: String, path: String)
    case showAttachment(session: String, path: String)
    case showFile(session: String, place: String)
    case answerQuestions(session: String, errand: String?, inquiry: String, answers: [QuestionAnswer]?)
    case setAgent(session: String, agent: String)
    case setModel(session: String, model: String?)
    case setEffort(session: String, effort: String?)
    case setMode(session: String, mode: AgentMode)
    case setPlace(session: String, inFolder: Bool)
    case listBranches(session: String, query: String?)
    case setStart(session: String, start: BranchStart)
    case pickStart(session: String, kind: PickKind, query: String?)
    case startWith(session: String, number: UInt32)
    case beginFromGithub
    case showSchedules(project: String?, bot: String?)
    case editSchedule(schedule: String?)
    case closeSchedule(sheet: String)
    case showScheduleHistory(schedule: String)
    case saveSchedule(draft: ScheduleDraft)
    case setScheduleOn(schedule: String, on: Bool)
    case runSchedule(schedule: String)
    case deleteSchedule(schedule: String)
    case tidySchedule(schedule: String)
    case reviewScheduledBot(schedule: String)
    case reviewChosenBot(project: String, bot: String)
    case editCommands(project: String)
    case saveCommands(sheet: String, setup: String, cleanup: String, operations: [OperationDraft])
    case closeCommands(sheet: String)
    case runOperation(session: String, operation: String)
    case runAgain(session: String, run: String)
    case stopRun(session: String, run: String)
    case newShell(session: String)
    case showTab(session: String, tab: String)
    case closeTab(session: String, tab: String)
    case openAddress(session: String, run: String, address: String)
    case quoteRun(session: String, run: String)
    case quoteShell(shell: String, text: String)
    case toggleTerminal
    case showErrand(session: String, errand: String)
    case showGiven(session: String, errand: String, on: Bool)
    case closeErrand
    case setDelegation(session: String, delegation: DelegationChoice)
    case stopErrand(session: String, errand: String)
    case continueRequest(session: String)
    case takeStep(session: String, step: Step)
    case checkGithub
    case openPull(session: String)
    case openCheck(session: String, page: String)
    case openPullComment(session: String, comment: String)
    case toggleCheckLog(session: String, page: String)
    case rerunCheck(session: String, number: UInt32, page: String)
    case choosePull(session: String, repository: String, number: UInt32)
    case mergePull(session: String, number: UInt32, method: MergeMethod)
    case endDraft(session: String, number: UInt32)
    case postToPull(session: String, number: UInt32, to: PostTo, text: String)
    case settleTalk(session: String, number: UInt32, talk: String, resolved: Bool)
    case quoteTalk(session: String, talk: String)
    case removeQuote(session: String, quote: String)
    case togglePull
    case setWatch(session: String, on: Bool)
    case resumeWatch(session: String)
    case retryWatch(session: String)
    case setAutoPush(session: String, on: Bool)
    case declineWatch(session: String)
    case openRemark(session: String, remark: String)
    case write(session: String, writing: Writing)
    case toggleChanges
    case showChanges(scope: ChangesScope)
    case saveComment(session: String, place: CommentPlace, first: UInt32, last: UInt32, code: String?, text: String, mentions: [BotMention])
    case deleteComment(session: String, id: String)
    case deleteComments(session: String)
    case nextWaiting
    case nextAsking
    case cancelDeparture
    case departNow
    case selectBeside(forward: Bool)
    case toggleSidebar
    case showPlace(place: SidebarPlace)
    case arrangeSidebar(tab: SidebarTab)
    case openSettings(agent: String?)
    case checkAgent(agent: String)
    case setDefaultAgent(agent: String)
    case setDefaultMode(mode: AgentMode)
    case setDefaultModel(agent: String, model: String?)
    case setDefaultEffort(agent: String, effort: String?)
    case setDefaultDelegation(delegation: DelegationChoice)
    case setWorkerModel(agent: String, model: String?)
    case setAutoPushByDefault(on: Bool)
    case setAutoResume(on: Bool)
    case setClearsWorktrees(on: Bool)
    case setKeepsAwake(on: Bool)
    case setNotifications(setting: NotificationSetting, on: Bool)
    case openNotificationSettings
    case setOptionIsMeta(on: Bool)
    case setSharing(on: Bool)
    case openLoginItems
    case addMachine(address: String)
    case agreeToMachine(fingerprint: String)
    case stopAddingMachine
    case renameMachine(machine: String, name: String)
    case removeMachine(machine: String)
    case connectMachine(machine: String)
    case startMachine(machine: String)
    case checkMachine(machine: String)
    case replaceMachineKey(fingerprint: String)
    case stopCheckingMachine
    case joinCopies(on: Bool)
    case restartHost
    case includeLog(on: Bool)
    case copyReport(opens: Bool)
    case closeReport
    case resumeAfterLimit(session: String)
    case tryAtLimit(session: String)
    case cancelResume(session: String)
    case readUsage
    case unknown

    private enum CodingKeys: String, CodingKey {
        case type, address, agent, answers, approval, at, body, bot, choice, cleanup, code, comment, data, decision, delegation, denies, draft, earlier, effort, errand, extends, file, fingerprint, first, forward, full, group, id, inFolder, inView, inquiry, kind, last, machine, mark, mentions, method, mode, model, name, near, number, of, on, opens, operation, operations, own, page, pages, path, paths, place, project, pull, query, quote, redo, remark, repository, resolved, row, run, schedule, scope, session, sessions, setting, setup, sheet, shell, start, step, symbol, tab, talk, text, to, toStart, tool, until, what, writing
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "addProject":
            self = .addProject
        case "removeProject":
            self = .removeProject(project: try container.decode(String.self, forKey: .project))
        case "chooseProjectFolder":
            self = .chooseProjectFolder(project: try container.decode(String.self, forKey: .project))
        case "revealProject":
            self = .revealProject(project: try container.decode(String.self, forKey: .project))
        case "setExpanded":
            self = .setExpanded(project: try container.decode(String.self, forKey: .project), on: try container.decode(Bool.self, forKey: .on))
        case "selectSession":
            self = .selectSession(session: try container.decode(String.self, forKey: .session))
        case "newSession":
            self = .newSession(project: try container.decodeIfPresent(String.self, forKey: .project), bot: try container.decodeIfPresent(String.self, forKey: .bot), inFolder: try container.decode(Bool.self, forKey: .inFolder))
        case "deleteSession":
            self = .deleteSession(session: try container.decode(String.self, forKey: .session))
        case "askToRename":
            self = .askToRename(session: try container.decode(String.self, forKey: .session))
        case "revealSession":
            self = .revealSession(session: try container.decode(String.self, forKey: .session))
        case "copyFolder":
            self = .copyFolder(session: try container.decode(String.self, forKey: .session))
        case "markUnread":
            self = .markUnread(session: try container.decode(String.self, forKey: .session))
        case "setArchived":
            self = .setArchived(session: try container.decode(String.self, forKey: .session), on: try container.decode(Bool.self, forKey: .on))
        case "setArchiveExpanded":
            self = .setArchiveExpanded(project: try container.decode(String.self, forKey: .project), on: try container.decode(Bool.self, forKey: .on))
        case "setInactiveExpanded":
            self = .setInactiveExpanded(project: try container.decode(String.self, forKey: .project), on: try container.decode(Bool.self, forKey: .on))
        case "setGroupExpanded":
            self = .setGroupExpanded(group: try container.decode(SidebarGroup.self, forKey: .group), on: try container.decode(Bool.self, forKey: .on))
        case "keepSession":
            self = .keepSession(session: try container.decode(String.self, forKey: .session), pull: try container.decode(UInt32.self, forKey: .pull))
        case "snooze":
            self = .snooze(session: try container.decode(String.self, forKey: .session), until: try container.decode(SnoozeUntil.self, forKey: .until))
        case "endSnooze":
            self = .endSnooze(session: try container.decode(String.self, forKey: .session))
        case "undoPutAway":
            self = .undoPutAway(id: try container.decode(String.self, forKey: .id))
        case "doToSessions":
            self = .doToSessions(sessions: try container.decode([String].self, forKey: .sessions), what: try container.decode(OnSessions.self, forKey: .what))
        case "pickSession":
            self = .pickSession(session: try container.decode(String.self, forKey: .session), extends: try container.decode(Bool.self, forKey: .extends))
        case "pickBeside":
            self = .pickBeside(forward: try container.decode(Bool.self, forKey: .forward))
        case "leavePicked":
            self = .leavePicked
        case "doToPicked":
            self = .doToPicked(what: try container.decode(OnSessions.self, forKey: .what))
        case "showPull":
            self = .showPull(session: try container.decode(String.self, forKey: .session))
        case "useProjectBot":
            self = .useProjectBot(project: try container.decode(String.self, forKey: .project), bot: try container.decode(String.self, forKey: .bot))
        case "showBotFile":
            self = .showBotFile(sheet: try container.decode(String.self, forKey: .sheet), file: try container.decode(UInt32.self, forKey: .file))
        case "agreeToBot":
            self = .agreeToBot(sheet: try container.decode(String.self, forKey: .sheet))
        case "closeBotSheet":
            self = .closeBotSheet(sheet: try container.decode(String.self, forKey: .sheet))
        case "editBot":
            self = .editBot(project: try container.decodeIfPresent(String.self, forKey: .project), bot: try container.decode(String.self, forKey: .bot))
        case "saveBot":
            self = .saveBot(draft: try container.decode(String.self, forKey: .draft), project: try container.decodeIfPresent(String.self, forKey: .project), bot: try container.decodeIfPresent(String.self, forKey: .bot), mark: try container.decodeIfPresent(String.self, forKey: .mark), name: try container.decode(String.self, forKey: .name), body: try container.decode(String.self, forKey: .body), symbol: try container.decode(BotSymbol.self, forKey: .symbol), agent: try container.decodeIfPresent(BotAgent.self, forKey: .agent))
        case "deleteBot":
            self = .deleteBot(project: try container.decodeIfPresent(String.self, forKey: .project), bot: try container.decode(String.self, forKey: .bot))
        case "revealBot":
            self = .revealBot(project: try container.decodeIfPresent(String.self, forKey: .project), bot: try container.decode(String.self, forKey: .bot))
        case "showMemory":
            self = .showMemory(project: try container.decodeIfPresent(String.self, forKey: .project), bot: try container.decode(String.self, forKey: .bot))
        case "showSessionMemory":
            self = .showSessionMemory(session: try container.decode(String.self, forKey: .session), errand: try container.decodeIfPresent(String.self, forKey: .errand))
        case "saveMemory":
            self = .saveMemory(sheet: try container.decode(String.self, forKey: .sheet), pages: try container.decode([MemoryPage].self, forKey: .pages))
        case "closeMemory":
            self = .closeMemory(sheet: try container.decode(String.self, forKey: .sheet))
        case "send":
            self = .send(session: try container.decode(String.self, forKey: .session), text: try container.decode(String.self, forKey: .text), mentions: try container.decode([BotMention].self, forKey: .mentions), denies: try container.decode([String].self, forKey: .denies))
        case "queue":
            self = .queue(session: try container.decode(String.self, forKey: .session), text: try container.decode(String.self, forKey: .text), mentions: try container.decode([BotMention].self, forKey: .mentions))
        case "sendQueued":
            self = .sendQueued(session: try container.decode(String.self, forKey: .session), id: try container.decode(String.self, forKey: .id), denies: try container.decode([String].self, forKey: .denies))
        case "editQueued":
            self = .editQueued(session: try container.decode(String.self, forKey: .session), id: try container.decode(String.self, forKey: .id))
        case "removeQueued":
            self = .removeQueued(session: try container.decode(String.self, forKey: .session), id: try container.decode(String.self, forKey: .id))
        case "recall":
            self = .recall(session: try container.decode(String.self, forKey: .session), earlier: try container.decode(Bool.self, forKey: .earlier))
        case "resumeQueue":
            self = .resumeQueue(session: try container.decode(String.self, forKey: .session))
        case "stop":
            self = .stop(session: try container.decode(String.self, forKey: .session))
        case "forceStop":
            self = .forceStop(session: try container.decode(String.self, forKey: .session))
        case "beginRedo":
            self = .beginRedo(session: try container.decode(String.self, forKey: .session), row: try container.decode(UInt32.self, forKey: .row))
        case "setRedoFiles":
            self = .setRedoFiles(session: try container.decode(String.self, forKey: .session), on: try container.decode(Bool.self, forKey: .on))
        case "cancelRedo":
            self = .cancelRedo(session: try container.decode(String.self, forKey: .session))
        case "redo":
            self = .redo(session: try container.decode(String.self, forKey: .session), redo: try container.decode(String.self, forKey: .redo), text: try container.decode(String.self, forKey: .text), mentions: try container.decode([BotMention].self, forKey: .mentions))
        case "beginUndo":
            self = .beginUndo(session: try container.decode(String.self, forKey: .session))
        case "undo":
            self = .undo(session: try container.decode(String.self, forKey: .session))
        case "renewConversation":
            self = .renewConversation(session: try container.decode(String.self, forKey: .session))
        case "continueCutOff":
            self = .continueCutOff(session: try container.decode(String.self, forKey: .session))
        case "keepUnfinished":
            self = .keepUnfinished(session: try container.decode(String.self, forKey: .session))
        case "openWork":
            self = .openWork(session: try container.decode(String.self, forKey: .session), errand: try container.decodeIfPresent(String.self, forKey: .errand), row: try container.decode(UInt32.self, forKey: .row), on: try container.decode(Bool.self, forKey: .on))
        case "showEarlier":
            self = .showEarlier(session: try container.decode(String.self, forKey: .session), row: try container.decode(UInt32.self, forKey: .row), toStart: try container.decode(Bool.self, forKey: .toStart))
        case "find":
            self = .find(session: try container.decode(String.self, forKey: .session), text: try container.decode(String.self, forKey: .text), near: try container.decode(UInt32.self, forKey: .near))
        case "findBeside":
            self = .findBeside(session: try container.decode(String.self, forKey: .session), forward: try container.decode(Bool.self, forKey: .forward))
        case "showResult":
            self = .showResult(session: try container.decode(String.self, forKey: .session), errand: try container.decodeIfPresent(String.self, forKey: .errand), tool: try container.decode(String.self, forKey: .tool), full: try container.decode(Bool.self, forKey: .full))
        case "copyAnswer":
            self = .copyAnswer(session: try container.decode(String.self, forKey: .session), errand: try container.decodeIfPresent(String.self, forKey: .errand), row: try container.decode(UInt32.self, forKey: .row))
        case "decide":
            self = .decide(session: try container.decode(String.self, forKey: .session), errand: try container.decodeIfPresent(String.self, forKey: .errand), approval: try container.decode(String.self, forKey: .approval), decision: try container.decode(Decision.self, forKey: .decision))
        case "seeApproval":
            self = .seeApproval(session: try container.decode(String.self, forKey: .session), errand: try container.decodeIfPresent(String.self, forKey: .errand), approval: try container.decode(String.self, forKey: .approval), inView: try container.decode(Bool.self, forKey: .inView))
        case "takeChoice":
            self = .takeChoice(session: try container.decode(String.self, forKey: .session), at: try container.decode(QuestionSpot.self, forKey: .at), choice: try container.decode(UInt32.self, forKey: .choice))
        case "pickChoice":
            self = .pickChoice(session: try container.decode(String.self, forKey: .session), number: try container.decode(UInt32.self, forKey: .number))
        case "writeOwnAnswer":
            self = .writeOwnAnswer(session: try container.decode(String.self, forKey: .session), at: try container.decode(QuestionSpot.self, forKey: .at), own: try container.decode(String.self, forKey: .own))
        case "focusQuestion":
            self = .focusQuestion(session: try container.decode(String.self, forKey: .session), at: try container.decode(QuestionSpot.self, forKey: .at), on: try container.decode(Bool.self, forKey: .on))
        case "turnToQuestion":
            self = .turnToQuestion(session: try container.decode(String.self, forKey: .session), forward: try container.decode(Bool.self, forKey: .forward))
        case "submitAnswers":
            self = .submitAnswers(session: try container.decode(String.self, forKey: .session), of: try container.decodeIfPresent(InquiryKey.self, forKey: .of))
        case "compose":
            self = .compose(session: try container.decode(String.self, forKey: .session), place: try container.decode(ComposePlace.self, forKey: .place), on: try container.decode(Bool.self, forKey: .on))
        case "complete":
            self = .complete(session: try container.decode(String.self, forKey: .session), place: try container.decode(ComposePlace.self, forKey: .place), of: try container.decodeIfPresent(Completing.self, forKey: .of))
        case "chooseFiles":
            self = .chooseFiles(session: try container.decode(String.self, forKey: .session))
        case "attach":
            self = .attach(session: try container.decode(String.self, forKey: .session), paths: try container.decode([String].self, forKey: .paths))
        case "attachImage":
            self = .attachImage(session: try container.decode(String.self, forKey: .session), data: try container.decode(String.self, forKey: .data))
        case "bring":
            self = .bring(session: try container.decode(String.self, forKey: .session), id: try container.decode(String.self, forKey: .id))
        case "stopBringing":
            self = .stopBringing(session: try container.decode(String.self, forKey: .session), id: try container.decode(String.self, forKey: .id))
        case "removeAttachment":
            self = .removeAttachment(session: try container.decode(String.self, forKey: .session), path: try container.decode(String.self, forKey: .path))
        case "showAttachment":
            self = .showAttachment(session: try container.decode(String.self, forKey: .session), path: try container.decode(String.self, forKey: .path))
        case "showFile":
            self = .showFile(session: try container.decode(String.self, forKey: .session), place: try container.decode(String.self, forKey: .place))
        case "answerQuestions":
            self = .answerQuestions(session: try container.decode(String.self, forKey: .session), errand: try container.decodeIfPresent(String.self, forKey: .errand), inquiry: try container.decode(String.self, forKey: .inquiry), answers: try container.decodeIfPresent([QuestionAnswer].self, forKey: .answers))
        case "setAgent":
            self = .setAgent(session: try container.decode(String.self, forKey: .session), agent: try container.decode(String.self, forKey: .agent))
        case "setModel":
            self = .setModel(session: try container.decode(String.self, forKey: .session), model: try container.decodeIfPresent(String.self, forKey: .model))
        case "setEffort":
            self = .setEffort(session: try container.decode(String.self, forKey: .session), effort: try container.decodeIfPresent(String.self, forKey: .effort))
        case "setMode":
            self = .setMode(session: try container.decode(String.self, forKey: .session), mode: try container.decode(AgentMode.self, forKey: .mode))
        case "setPlace":
            self = .setPlace(session: try container.decode(String.self, forKey: .session), inFolder: try container.decode(Bool.self, forKey: .inFolder))
        case "listBranches":
            self = .listBranches(session: try container.decode(String.self, forKey: .session), query: try container.decodeIfPresent(String.self, forKey: .query))
        case "setStart":
            self = .setStart(session: try container.decode(String.self, forKey: .session), start: try container.decode(BranchStart.self, forKey: .start))
        case "pickStart":
            self = .pickStart(session: try container.decode(String.self, forKey: .session), kind: try container.decode(PickKind.self, forKey: .kind), query: try container.decodeIfPresent(String.self, forKey: .query))
        case "startWith":
            self = .startWith(session: try container.decode(String.self, forKey: .session), number: try container.decode(UInt32.self, forKey: .number))
        case "beginFromGithub":
            self = .beginFromGithub
        case "showSchedules":
            self = .showSchedules(project: try container.decodeIfPresent(String.self, forKey: .project), bot: try container.decodeIfPresent(String.self, forKey: .bot))
        case "editSchedule":
            self = .editSchedule(schedule: try container.decodeIfPresent(String.self, forKey: .schedule))
        case "closeSchedule":
            self = .closeSchedule(sheet: try container.decode(String.self, forKey: .sheet))
        case "showScheduleHistory":
            self = .showScheduleHistory(schedule: try container.decode(String.self, forKey: .schedule))
        case "saveSchedule":
            self = .saveSchedule(draft: try container.decode(ScheduleDraft.self, forKey: .draft))
        case "setScheduleOn":
            self = .setScheduleOn(schedule: try container.decode(String.self, forKey: .schedule), on: try container.decode(Bool.self, forKey: .on))
        case "runSchedule":
            self = .runSchedule(schedule: try container.decode(String.self, forKey: .schedule))
        case "deleteSchedule":
            self = .deleteSchedule(schedule: try container.decode(String.self, forKey: .schedule))
        case "tidySchedule":
            self = .tidySchedule(schedule: try container.decode(String.self, forKey: .schedule))
        case "reviewScheduledBot":
            self = .reviewScheduledBot(schedule: try container.decode(String.self, forKey: .schedule))
        case "reviewChosenBot":
            self = .reviewChosenBot(project: try container.decode(String.self, forKey: .project), bot: try container.decode(String.self, forKey: .bot))
        case "editCommands":
            self = .editCommands(project: try container.decode(String.self, forKey: .project))
        case "saveCommands":
            self = .saveCommands(sheet: try container.decode(String.self, forKey: .sheet), setup: try container.decode(String.self, forKey: .setup), cleanup: try container.decode(String.self, forKey: .cleanup), operations: try container.decode([OperationDraft].self, forKey: .operations))
        case "closeCommands":
            self = .closeCommands(sheet: try container.decode(String.self, forKey: .sheet))
        case "runOperation":
            self = .runOperation(session: try container.decode(String.self, forKey: .session), operation: try container.decode(String.self, forKey: .operation))
        case "runAgain":
            self = .runAgain(session: try container.decode(String.self, forKey: .session), run: try container.decode(String.self, forKey: .run))
        case "stopRun":
            self = .stopRun(session: try container.decode(String.self, forKey: .session), run: try container.decode(String.self, forKey: .run))
        case "newShell":
            self = .newShell(session: try container.decode(String.self, forKey: .session))
        case "showTab":
            self = .showTab(session: try container.decode(String.self, forKey: .session), tab: try container.decode(String.self, forKey: .tab))
        case "closeTab":
            self = .closeTab(session: try container.decode(String.self, forKey: .session), tab: try container.decode(String.self, forKey: .tab))
        case "openAddress":
            self = .openAddress(session: try container.decode(String.self, forKey: .session), run: try container.decode(String.self, forKey: .run), address: try container.decode(String.self, forKey: .address))
        case "quoteRun":
            self = .quoteRun(session: try container.decode(String.self, forKey: .session), run: try container.decode(String.self, forKey: .run))
        case "quoteShell":
            self = .quoteShell(shell: try container.decode(String.self, forKey: .shell), text: try container.decode(String.self, forKey: .text))
        case "toggleTerminal":
            self = .toggleTerminal
        case "showErrand":
            self = .showErrand(session: try container.decode(String.self, forKey: .session), errand: try container.decode(String.self, forKey: .errand))
        case "showGiven":
            self = .showGiven(session: try container.decode(String.self, forKey: .session), errand: try container.decode(String.self, forKey: .errand), on: try container.decode(Bool.self, forKey: .on))
        case "closeErrand":
            self = .closeErrand
        case "setDelegation":
            self = .setDelegation(session: try container.decode(String.self, forKey: .session), delegation: try container.decode(DelegationChoice.self, forKey: .delegation))
        case "stopErrand":
            self = .stopErrand(session: try container.decode(String.self, forKey: .session), errand: try container.decode(String.self, forKey: .errand))
        case "continueRequest":
            self = .continueRequest(session: try container.decode(String.self, forKey: .session))
        case "takeStep":
            self = .takeStep(session: try container.decode(String.self, forKey: .session), step: try container.decode(Step.self, forKey: .step))
        case "checkGithub":
            self = .checkGithub
        case "openPull":
            self = .openPull(session: try container.decode(String.self, forKey: .session))
        case "openCheck":
            self = .openCheck(session: try container.decode(String.self, forKey: .session), page: try container.decode(String.self, forKey: .page))
        case "openPullComment":
            self = .openPullComment(session: try container.decode(String.self, forKey: .session), comment: try container.decode(String.self, forKey: .comment))
        case "toggleCheckLog":
            self = .toggleCheckLog(session: try container.decode(String.self, forKey: .session), page: try container.decode(String.self, forKey: .page))
        case "rerunCheck":
            self = .rerunCheck(session: try container.decode(String.self, forKey: .session), number: try container.decode(UInt32.self, forKey: .number), page: try container.decode(String.self, forKey: .page))
        case "choosePull":
            self = .choosePull(session: try container.decode(String.self, forKey: .session), repository: try container.decode(String.self, forKey: .repository), number: try container.decode(UInt32.self, forKey: .number))
        case "mergePull":
            self = .mergePull(session: try container.decode(String.self, forKey: .session), number: try container.decode(UInt32.self, forKey: .number), method: try container.decode(MergeMethod.self, forKey: .method))
        case "endDraft":
            self = .endDraft(session: try container.decode(String.self, forKey: .session), number: try container.decode(UInt32.self, forKey: .number))
        case "postToPull":
            self = .postToPull(session: try container.decode(String.self, forKey: .session), number: try container.decode(UInt32.self, forKey: .number), to: try container.decode(PostTo.self, forKey: .to), text: try container.decode(String.self, forKey: .text))
        case "settleTalk":
            self = .settleTalk(session: try container.decode(String.self, forKey: .session), number: try container.decode(UInt32.self, forKey: .number), talk: try container.decode(String.self, forKey: .talk), resolved: try container.decode(Bool.self, forKey: .resolved))
        case "quoteTalk":
            self = .quoteTalk(session: try container.decode(String.self, forKey: .session), talk: try container.decode(String.self, forKey: .talk))
        case "removeQuote":
            self = .removeQuote(session: try container.decode(String.self, forKey: .session), quote: try container.decode(String.self, forKey: .quote))
        case "togglePull":
            self = .togglePull
        case "setWatch":
            self = .setWatch(session: try container.decode(String.self, forKey: .session), on: try container.decode(Bool.self, forKey: .on))
        case "resumeWatch":
            self = .resumeWatch(session: try container.decode(String.self, forKey: .session))
        case "retryWatch":
            self = .retryWatch(session: try container.decode(String.self, forKey: .session))
        case "setAutoPush":
            self = .setAutoPush(session: try container.decode(String.self, forKey: .session), on: try container.decode(Bool.self, forKey: .on))
        case "declineWatch":
            self = .declineWatch(session: try container.decode(String.self, forKey: .session))
        case "openRemark":
            self = .openRemark(session: try container.decode(String.self, forKey: .session), remark: try container.decode(String.self, forKey: .remark))
        case "write":
            self = .write(session: try container.decode(String.self, forKey: .session), writing: try container.decode(Writing.self, forKey: .writing))
        case "toggleChanges":
            self = .toggleChanges
        case "showChanges":
            self = .showChanges(scope: try container.decode(ChangesScope.self, forKey: .scope))
        case "saveComment":
            self = .saveComment(session: try container.decode(String.self, forKey: .session), place: try container.decode(CommentPlace.self, forKey: .place), first: try container.decode(UInt32.self, forKey: .first), last: try container.decode(UInt32.self, forKey: .last), code: try container.decodeIfPresent(String.self, forKey: .code), text: try container.decode(String.self, forKey: .text), mentions: try container.decode([BotMention].self, forKey: .mentions))
        case "deleteComment":
            self = .deleteComment(session: try container.decode(String.self, forKey: .session), id: try container.decode(String.self, forKey: .id))
        case "deleteComments":
            self = .deleteComments(session: try container.decode(String.self, forKey: .session))
        case "nextWaiting":
            self = .nextWaiting
        case "nextAsking":
            self = .nextAsking
        case "cancelDeparture":
            self = .cancelDeparture
        case "departNow":
            self = .departNow
        case "selectBeside":
            self = .selectBeside(forward: try container.decode(Bool.self, forKey: .forward))
        case "toggleSidebar":
            self = .toggleSidebar
        case "showPlace":
            self = .showPlace(place: try container.decode(SidebarPlace.self, forKey: .place))
        case "arrangeSidebar":
            self = .arrangeSidebar(tab: try container.decode(SidebarTab.self, forKey: .tab))
        case "openSettings":
            self = .openSettings(agent: try container.decodeIfPresent(String.self, forKey: .agent))
        case "checkAgent":
            self = .checkAgent(agent: try container.decode(String.self, forKey: .agent))
        case "setDefaultAgent":
            self = .setDefaultAgent(agent: try container.decode(String.self, forKey: .agent))
        case "setDefaultMode":
            self = .setDefaultMode(mode: try container.decode(AgentMode.self, forKey: .mode))
        case "setDefaultModel":
            self = .setDefaultModel(agent: try container.decode(String.self, forKey: .agent), model: try container.decodeIfPresent(String.self, forKey: .model))
        case "setDefaultEffort":
            self = .setDefaultEffort(agent: try container.decode(String.self, forKey: .agent), effort: try container.decodeIfPresent(String.self, forKey: .effort))
        case "setDefaultDelegation":
            self = .setDefaultDelegation(delegation: try container.decode(DelegationChoice.self, forKey: .delegation))
        case "setWorkerModel":
            self = .setWorkerModel(agent: try container.decode(String.self, forKey: .agent), model: try container.decodeIfPresent(String.self, forKey: .model))
        case "setAutoPushByDefault":
            self = .setAutoPushByDefault(on: try container.decode(Bool.self, forKey: .on))
        case "setAutoResume":
            self = .setAutoResume(on: try container.decode(Bool.self, forKey: .on))
        case "setClearsWorktrees":
            self = .setClearsWorktrees(on: try container.decode(Bool.self, forKey: .on))
        case "setKeepsAwake":
            self = .setKeepsAwake(on: try container.decode(Bool.self, forKey: .on))
        case "setNotifications":
            self = .setNotifications(setting: try container.decode(NotificationSetting.self, forKey: .setting), on: try container.decode(Bool.self, forKey: .on))
        case "openNotificationSettings":
            self = .openNotificationSettings
        case "setOptionIsMeta":
            self = .setOptionIsMeta(on: try container.decode(Bool.self, forKey: .on))
        case "setSharing":
            self = .setSharing(on: try container.decode(Bool.self, forKey: .on))
        case "openLoginItems":
            self = .openLoginItems
        case "addMachine":
            self = .addMachine(address: try container.decode(String.self, forKey: .address))
        case "agreeToMachine":
            self = .agreeToMachine(fingerprint: try container.decode(String.self, forKey: .fingerprint))
        case "stopAddingMachine":
            self = .stopAddingMachine
        case "renameMachine":
            self = .renameMachine(machine: try container.decode(String.self, forKey: .machine), name: try container.decode(String.self, forKey: .name))
        case "removeMachine":
            self = .removeMachine(machine: try container.decode(String.self, forKey: .machine))
        case "connectMachine":
            self = .connectMachine(machine: try container.decode(String.self, forKey: .machine))
        case "startMachine":
            self = .startMachine(machine: try container.decode(String.self, forKey: .machine))
        case "checkMachine":
            self = .checkMachine(machine: try container.decode(String.self, forKey: .machine))
        case "replaceMachineKey":
            self = .replaceMachineKey(fingerprint: try container.decode(String.self, forKey: .fingerprint))
        case "stopCheckingMachine":
            self = .stopCheckingMachine
        case "joinCopies":
            self = .joinCopies(on: try container.decode(Bool.self, forKey: .on))
        case "restartHost":
            self = .restartHost
        case "includeLog":
            self = .includeLog(on: try container.decode(Bool.self, forKey: .on))
        case "copyReport":
            self = .copyReport(opens: try container.decode(Bool.self, forKey: .opens))
        case "closeReport":
            self = .closeReport
        case "resumeAfterLimit":
            self = .resumeAfterLimit(session: try container.decode(String.self, forKey: .session))
        case "tryAtLimit":
            self = .tryAtLimit(session: try container.decode(String.self, forKey: .session))
        case "cancelResume":
            self = .cancelResume(session: try container.decode(String.self, forKey: .session))
        case "readUsage":
            self = .readUsage
        default:
            self = .unknown
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .addProject:
            try container.encode("addProject", forKey: .type)
        case let .removeProject(project):
            try container.encode("removeProject", forKey: .type)
            try container.encode(project, forKey: .project)
        case let .chooseProjectFolder(project):
            try container.encode("chooseProjectFolder", forKey: .type)
            try container.encode(project, forKey: .project)
        case let .revealProject(project):
            try container.encode("revealProject", forKey: .type)
            try container.encode(project, forKey: .project)
        case let .setExpanded(project, on):
            try container.encode("setExpanded", forKey: .type)
            try container.encode(project, forKey: .project)
            try container.encode(on, forKey: .on)
        case let .selectSession(session):
            try container.encode("selectSession", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .newSession(project, bot, inFolder):
            try container.encode("newSession", forKey: .type)
            try container.encodeIfPresent(project, forKey: .project)
            try container.encodeIfPresent(bot, forKey: .bot)
            try container.encode(inFolder, forKey: .inFolder)
        case let .deleteSession(session):
            try container.encode("deleteSession", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .askToRename(session):
            try container.encode("askToRename", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .revealSession(session):
            try container.encode("revealSession", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .copyFolder(session):
            try container.encode("copyFolder", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .markUnread(session):
            try container.encode("markUnread", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .setArchived(session, on):
            try container.encode("setArchived", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(on, forKey: .on)
        case let .setArchiveExpanded(project, on):
            try container.encode("setArchiveExpanded", forKey: .type)
            try container.encode(project, forKey: .project)
            try container.encode(on, forKey: .on)
        case let .setInactiveExpanded(project, on):
            try container.encode("setInactiveExpanded", forKey: .type)
            try container.encode(project, forKey: .project)
            try container.encode(on, forKey: .on)
        case let .setGroupExpanded(group, on):
            try container.encode("setGroupExpanded", forKey: .type)
            try container.encode(group, forKey: .group)
            try container.encode(on, forKey: .on)
        case let .keepSession(session, pull):
            try container.encode("keepSession", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(pull, forKey: .pull)
        case let .snooze(session, until):
            try container.encode("snooze", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(until, forKey: .until)
        case let .endSnooze(session):
            try container.encode("endSnooze", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .undoPutAway(id):
            try container.encode("undoPutAway", forKey: .type)
            try container.encode(id, forKey: .id)
        case let .doToSessions(sessions, what):
            try container.encode("doToSessions", forKey: .type)
            try container.encode(sessions, forKey: .sessions)
            try container.encode(what, forKey: .what)
        case let .pickSession(session, extends):
            try container.encode("pickSession", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(extends, forKey: .extends)
        case let .pickBeside(forward):
            try container.encode("pickBeside", forKey: .type)
            try container.encode(forward, forKey: .forward)
        case .leavePicked:
            try container.encode("leavePicked", forKey: .type)
        case let .doToPicked(what):
            try container.encode("doToPicked", forKey: .type)
            try container.encode(what, forKey: .what)
        case let .showPull(session):
            try container.encode("showPull", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .useProjectBot(project, bot):
            try container.encode("useProjectBot", forKey: .type)
            try container.encode(project, forKey: .project)
            try container.encode(bot, forKey: .bot)
        case let .showBotFile(sheet, file):
            try container.encode("showBotFile", forKey: .type)
            try container.encode(sheet, forKey: .sheet)
            try container.encode(file, forKey: .file)
        case let .agreeToBot(sheet):
            try container.encode("agreeToBot", forKey: .type)
            try container.encode(sheet, forKey: .sheet)
        case let .closeBotSheet(sheet):
            try container.encode("closeBotSheet", forKey: .type)
            try container.encode(sheet, forKey: .sheet)
        case let .editBot(project, bot):
            try container.encode("editBot", forKey: .type)
            try container.encodeIfPresent(project, forKey: .project)
            try container.encode(bot, forKey: .bot)
        case let .saveBot(draft, project, bot, mark, name, body, symbol, agent):
            try container.encode("saveBot", forKey: .type)
            try container.encode(draft, forKey: .draft)
            try container.encodeIfPresent(project, forKey: .project)
            try container.encodeIfPresent(bot, forKey: .bot)
            try container.encodeIfPresent(mark, forKey: .mark)
            try container.encode(name, forKey: .name)
            try container.encode(body, forKey: .body)
            try container.encode(symbol, forKey: .symbol)
            try container.encodeIfPresent(agent, forKey: .agent)
        case let .deleteBot(project, bot):
            try container.encode("deleteBot", forKey: .type)
            try container.encodeIfPresent(project, forKey: .project)
            try container.encode(bot, forKey: .bot)
        case let .revealBot(project, bot):
            try container.encode("revealBot", forKey: .type)
            try container.encodeIfPresent(project, forKey: .project)
            try container.encode(bot, forKey: .bot)
        case let .showMemory(project, bot):
            try container.encode("showMemory", forKey: .type)
            try container.encodeIfPresent(project, forKey: .project)
            try container.encode(bot, forKey: .bot)
        case let .showSessionMemory(session, errand):
            try container.encode("showSessionMemory", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(errand, forKey: .errand)
        case let .saveMemory(sheet, pages):
            try container.encode("saveMemory", forKey: .type)
            try container.encode(sheet, forKey: .sheet)
            try container.encode(pages, forKey: .pages)
        case let .closeMemory(sheet):
            try container.encode("closeMemory", forKey: .type)
            try container.encode(sheet, forKey: .sheet)
        case let .send(session, text, mentions, denies):
            try container.encode("send", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(text, forKey: .text)
            try container.encode(mentions, forKey: .mentions)
            try container.encode(denies, forKey: .denies)
        case let .queue(session, text, mentions):
            try container.encode("queue", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(text, forKey: .text)
            try container.encode(mentions, forKey: .mentions)
        case let .sendQueued(session, id, denies):
            try container.encode("sendQueued", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(id, forKey: .id)
            try container.encode(denies, forKey: .denies)
        case let .editQueued(session, id):
            try container.encode("editQueued", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(id, forKey: .id)
        case let .removeQueued(session, id):
            try container.encode("removeQueued", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(id, forKey: .id)
        case let .recall(session, earlier):
            try container.encode("recall", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(earlier, forKey: .earlier)
        case let .resumeQueue(session):
            try container.encode("resumeQueue", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .stop(session):
            try container.encode("stop", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .forceStop(session):
            try container.encode("forceStop", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .beginRedo(session, row):
            try container.encode("beginRedo", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(row, forKey: .row)
        case let .setRedoFiles(session, on):
            try container.encode("setRedoFiles", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(on, forKey: .on)
        case let .cancelRedo(session):
            try container.encode("cancelRedo", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .redo(session, redo, text, mentions):
            try container.encode("redo", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(redo, forKey: .redo)
            try container.encode(text, forKey: .text)
            try container.encode(mentions, forKey: .mentions)
        case let .beginUndo(session):
            try container.encode("beginUndo", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .undo(session):
            try container.encode("undo", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .renewConversation(session):
            try container.encode("renewConversation", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .continueCutOff(session):
            try container.encode("continueCutOff", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .keepUnfinished(session):
            try container.encode("keepUnfinished", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .openWork(session, errand, row, on):
            try container.encode("openWork", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(errand, forKey: .errand)
            try container.encode(row, forKey: .row)
            try container.encode(on, forKey: .on)
        case let .showEarlier(session, row, toStart):
            try container.encode("showEarlier", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(row, forKey: .row)
            try container.encode(toStart, forKey: .toStart)
        case let .find(session, text, near):
            try container.encode("find", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(text, forKey: .text)
            try container.encode(near, forKey: .near)
        case let .findBeside(session, forward):
            try container.encode("findBeside", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(forward, forKey: .forward)
        case let .showResult(session, errand, tool, full):
            try container.encode("showResult", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(errand, forKey: .errand)
            try container.encode(tool, forKey: .tool)
            try container.encode(full, forKey: .full)
        case let .copyAnswer(session, errand, row):
            try container.encode("copyAnswer", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(errand, forKey: .errand)
            try container.encode(row, forKey: .row)
        case let .decide(session, errand, approval, decision):
            try container.encode("decide", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(errand, forKey: .errand)
            try container.encode(approval, forKey: .approval)
            try container.encode(decision, forKey: .decision)
        case let .seeApproval(session, errand, approval, inView):
            try container.encode("seeApproval", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(errand, forKey: .errand)
            try container.encode(approval, forKey: .approval)
            try container.encode(inView, forKey: .inView)
        case let .takeChoice(session, at, choice):
            try container.encode("takeChoice", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(at, forKey: .at)
            try container.encode(choice, forKey: .choice)
        case let .pickChoice(session, number):
            try container.encode("pickChoice", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(number, forKey: .number)
        case let .writeOwnAnswer(session, at, own):
            try container.encode("writeOwnAnswer", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(at, forKey: .at)
            try container.encode(own, forKey: .own)
        case let .focusQuestion(session, at, on):
            try container.encode("focusQuestion", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(at, forKey: .at)
            try container.encode(on, forKey: .on)
        case let .turnToQuestion(session, forward):
            try container.encode("turnToQuestion", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(forward, forKey: .forward)
        case let .submitAnswers(session, of):
            try container.encode("submitAnswers", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(of, forKey: .of)
        case let .compose(session, place, on):
            try container.encode("compose", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(place, forKey: .place)
            try container.encode(on, forKey: .on)
        case let .complete(session, place, of):
            try container.encode("complete", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(place, forKey: .place)
            try container.encodeIfPresent(of, forKey: .of)
        case let .chooseFiles(session):
            try container.encode("chooseFiles", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .attach(session, paths):
            try container.encode("attach", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(paths, forKey: .paths)
        case let .attachImage(session, data):
            try container.encode("attachImage", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(data, forKey: .data)
        case let .bring(session, id):
            try container.encode("bring", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(id, forKey: .id)
        case let .stopBringing(session, id):
            try container.encode("stopBringing", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(id, forKey: .id)
        case let .removeAttachment(session, path):
            try container.encode("removeAttachment", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(path, forKey: .path)
        case let .showAttachment(session, path):
            try container.encode("showAttachment", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(path, forKey: .path)
        case let .showFile(session, place):
            try container.encode("showFile", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(place, forKey: .place)
        case let .answerQuestions(session, errand, inquiry, answers):
            try container.encode("answerQuestions", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(errand, forKey: .errand)
            try container.encode(inquiry, forKey: .inquiry)
            try container.encodeIfPresent(answers, forKey: .answers)
        case let .setAgent(session, agent):
            try container.encode("setAgent", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(agent, forKey: .agent)
        case let .setModel(session, model):
            try container.encode("setModel", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(model, forKey: .model)
        case let .setEffort(session, effort):
            try container.encode("setEffort", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(effort, forKey: .effort)
        case let .setMode(session, mode):
            try container.encode("setMode", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(mode, forKey: .mode)
        case let .setPlace(session, inFolder):
            try container.encode("setPlace", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(inFolder, forKey: .inFolder)
        case let .listBranches(session, query):
            try container.encode("listBranches", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encodeIfPresent(query, forKey: .query)
        case let .setStart(session, start):
            try container.encode("setStart", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(start, forKey: .start)
        case let .pickStart(session, kind, query):
            try container.encode("pickStart", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(kind, forKey: .kind)
            try container.encodeIfPresent(query, forKey: .query)
        case let .startWith(session, number):
            try container.encode("startWith", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(number, forKey: .number)
        case .beginFromGithub:
            try container.encode("beginFromGithub", forKey: .type)
        case let .showSchedules(project, bot):
            try container.encode("showSchedules", forKey: .type)
            try container.encodeIfPresent(project, forKey: .project)
            try container.encodeIfPresent(bot, forKey: .bot)
        case let .editSchedule(schedule):
            try container.encode("editSchedule", forKey: .type)
            try container.encodeIfPresent(schedule, forKey: .schedule)
        case let .closeSchedule(sheet):
            try container.encode("closeSchedule", forKey: .type)
            try container.encode(sheet, forKey: .sheet)
        case let .showScheduleHistory(schedule):
            try container.encode("showScheduleHistory", forKey: .type)
            try container.encode(schedule, forKey: .schedule)
        case let .saveSchedule(draft):
            try container.encode("saveSchedule", forKey: .type)
            try container.encode(draft, forKey: .draft)
        case let .setScheduleOn(schedule, on):
            try container.encode("setScheduleOn", forKey: .type)
            try container.encode(schedule, forKey: .schedule)
            try container.encode(on, forKey: .on)
        case let .runSchedule(schedule):
            try container.encode("runSchedule", forKey: .type)
            try container.encode(schedule, forKey: .schedule)
        case let .deleteSchedule(schedule):
            try container.encode("deleteSchedule", forKey: .type)
            try container.encode(schedule, forKey: .schedule)
        case let .tidySchedule(schedule):
            try container.encode("tidySchedule", forKey: .type)
            try container.encode(schedule, forKey: .schedule)
        case let .reviewScheduledBot(schedule):
            try container.encode("reviewScheduledBot", forKey: .type)
            try container.encode(schedule, forKey: .schedule)
        case let .reviewChosenBot(project, bot):
            try container.encode("reviewChosenBot", forKey: .type)
            try container.encode(project, forKey: .project)
            try container.encode(bot, forKey: .bot)
        case let .editCommands(project):
            try container.encode("editCommands", forKey: .type)
            try container.encode(project, forKey: .project)
        case let .saveCommands(sheet, setup, cleanup, operations):
            try container.encode("saveCommands", forKey: .type)
            try container.encode(sheet, forKey: .sheet)
            try container.encode(setup, forKey: .setup)
            try container.encode(cleanup, forKey: .cleanup)
            try container.encode(operations, forKey: .operations)
        case let .closeCommands(sheet):
            try container.encode("closeCommands", forKey: .type)
            try container.encode(sheet, forKey: .sheet)
        case let .runOperation(session, operation):
            try container.encode("runOperation", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(operation, forKey: .operation)
        case let .runAgain(session, run):
            try container.encode("runAgain", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(run, forKey: .run)
        case let .stopRun(session, run):
            try container.encode("stopRun", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(run, forKey: .run)
        case let .newShell(session):
            try container.encode("newShell", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .showTab(session, tab):
            try container.encode("showTab", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(tab, forKey: .tab)
        case let .closeTab(session, tab):
            try container.encode("closeTab", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(tab, forKey: .tab)
        case let .openAddress(session, run, address):
            try container.encode("openAddress", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(run, forKey: .run)
            try container.encode(address, forKey: .address)
        case let .quoteRun(session, run):
            try container.encode("quoteRun", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(run, forKey: .run)
        case let .quoteShell(shell, text):
            try container.encode("quoteShell", forKey: .type)
            try container.encode(shell, forKey: .shell)
            try container.encode(text, forKey: .text)
        case .toggleTerminal:
            try container.encode("toggleTerminal", forKey: .type)
        case let .showErrand(session, errand):
            try container.encode("showErrand", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(errand, forKey: .errand)
        case let .showGiven(session, errand, on):
            try container.encode("showGiven", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(errand, forKey: .errand)
            try container.encode(on, forKey: .on)
        case .closeErrand:
            try container.encode("closeErrand", forKey: .type)
        case let .setDelegation(session, delegation):
            try container.encode("setDelegation", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(delegation, forKey: .delegation)
        case let .stopErrand(session, errand):
            try container.encode("stopErrand", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(errand, forKey: .errand)
        case let .continueRequest(session):
            try container.encode("continueRequest", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .takeStep(session, step):
            try container.encode("takeStep", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(step, forKey: .step)
        case .checkGithub:
            try container.encode("checkGithub", forKey: .type)
        case let .openPull(session):
            try container.encode("openPull", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .openCheck(session, page):
            try container.encode("openCheck", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(page, forKey: .page)
        case let .openPullComment(session, comment):
            try container.encode("openPullComment", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(comment, forKey: .comment)
        case let .toggleCheckLog(session, page):
            try container.encode("toggleCheckLog", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(page, forKey: .page)
        case let .rerunCheck(session, number, page):
            try container.encode("rerunCheck", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(number, forKey: .number)
            try container.encode(page, forKey: .page)
        case let .choosePull(session, repository, number):
            try container.encode("choosePull", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(repository, forKey: .repository)
            try container.encode(number, forKey: .number)
        case let .mergePull(session, number, method):
            try container.encode("mergePull", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(number, forKey: .number)
            try container.encode(method, forKey: .method)
        case let .endDraft(session, number):
            try container.encode("endDraft", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(number, forKey: .number)
        case let .postToPull(session, number, to, text):
            try container.encode("postToPull", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(number, forKey: .number)
            try container.encode(to, forKey: .to)
            try container.encode(text, forKey: .text)
        case let .settleTalk(session, number, talk, resolved):
            try container.encode("settleTalk", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(number, forKey: .number)
            try container.encode(talk, forKey: .talk)
            try container.encode(resolved, forKey: .resolved)
        case let .quoteTalk(session, talk):
            try container.encode("quoteTalk", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(talk, forKey: .talk)
        case let .removeQuote(session, quote):
            try container.encode("removeQuote", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(quote, forKey: .quote)
        case .togglePull:
            try container.encode("togglePull", forKey: .type)
        case let .setWatch(session, on):
            try container.encode("setWatch", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(on, forKey: .on)
        case let .resumeWatch(session):
            try container.encode("resumeWatch", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .retryWatch(session):
            try container.encode("retryWatch", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .setAutoPush(session, on):
            try container.encode("setAutoPush", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(on, forKey: .on)
        case let .declineWatch(session):
            try container.encode("declineWatch", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .openRemark(session, remark):
            try container.encode("openRemark", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(remark, forKey: .remark)
        case let .write(session, writing):
            try container.encode("write", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(writing, forKey: .writing)
        case .toggleChanges:
            try container.encode("toggleChanges", forKey: .type)
        case let .showChanges(scope):
            try container.encode("showChanges", forKey: .type)
            try container.encode(scope, forKey: .scope)
        case let .saveComment(session, place, first, last, code, text, mentions):
            try container.encode("saveComment", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(place, forKey: .place)
            try container.encode(first, forKey: .first)
            try container.encode(last, forKey: .last)
            try container.encodeIfPresent(code, forKey: .code)
            try container.encode(text, forKey: .text)
            try container.encode(mentions, forKey: .mentions)
        case let .deleteComment(session, id):
            try container.encode("deleteComment", forKey: .type)
            try container.encode(session, forKey: .session)
            try container.encode(id, forKey: .id)
        case let .deleteComments(session):
            try container.encode("deleteComments", forKey: .type)
            try container.encode(session, forKey: .session)
        case .nextWaiting:
            try container.encode("nextWaiting", forKey: .type)
        case .nextAsking:
            try container.encode("nextAsking", forKey: .type)
        case .cancelDeparture:
            try container.encode("cancelDeparture", forKey: .type)
        case .departNow:
            try container.encode("departNow", forKey: .type)
        case let .selectBeside(forward):
            try container.encode("selectBeside", forKey: .type)
            try container.encode(forward, forKey: .forward)
        case .toggleSidebar:
            try container.encode("toggleSidebar", forKey: .type)
        case let .showPlace(place):
            try container.encode("showPlace", forKey: .type)
            try container.encode(place, forKey: .place)
        case let .arrangeSidebar(tab):
            try container.encode("arrangeSidebar", forKey: .type)
            try container.encode(tab, forKey: .tab)
        case let .openSettings(agent):
            try container.encode("openSettings", forKey: .type)
            try container.encodeIfPresent(agent, forKey: .agent)
        case let .checkAgent(agent):
            try container.encode("checkAgent", forKey: .type)
            try container.encode(agent, forKey: .agent)
        case let .setDefaultAgent(agent):
            try container.encode("setDefaultAgent", forKey: .type)
            try container.encode(agent, forKey: .agent)
        case let .setDefaultMode(mode):
            try container.encode("setDefaultMode", forKey: .type)
            try container.encode(mode, forKey: .mode)
        case let .setDefaultModel(agent, model):
            try container.encode("setDefaultModel", forKey: .type)
            try container.encode(agent, forKey: .agent)
            try container.encodeIfPresent(model, forKey: .model)
        case let .setDefaultEffort(agent, effort):
            try container.encode("setDefaultEffort", forKey: .type)
            try container.encode(agent, forKey: .agent)
            try container.encodeIfPresent(effort, forKey: .effort)
        case let .setDefaultDelegation(delegation):
            try container.encode("setDefaultDelegation", forKey: .type)
            try container.encode(delegation, forKey: .delegation)
        case let .setWorkerModel(agent, model):
            try container.encode("setWorkerModel", forKey: .type)
            try container.encode(agent, forKey: .agent)
            try container.encodeIfPresent(model, forKey: .model)
        case let .setAutoPushByDefault(on):
            try container.encode("setAutoPushByDefault", forKey: .type)
            try container.encode(on, forKey: .on)
        case let .setAutoResume(on):
            try container.encode("setAutoResume", forKey: .type)
            try container.encode(on, forKey: .on)
        case let .setClearsWorktrees(on):
            try container.encode("setClearsWorktrees", forKey: .type)
            try container.encode(on, forKey: .on)
        case let .setKeepsAwake(on):
            try container.encode("setKeepsAwake", forKey: .type)
            try container.encode(on, forKey: .on)
        case let .setNotifications(setting, on):
            try container.encode("setNotifications", forKey: .type)
            try container.encode(setting, forKey: .setting)
            try container.encode(on, forKey: .on)
        case .openNotificationSettings:
            try container.encode("openNotificationSettings", forKey: .type)
        case let .setOptionIsMeta(on):
            try container.encode("setOptionIsMeta", forKey: .type)
            try container.encode(on, forKey: .on)
        case let .setSharing(on):
            try container.encode("setSharing", forKey: .type)
            try container.encode(on, forKey: .on)
        case .openLoginItems:
            try container.encode("openLoginItems", forKey: .type)
        case let .addMachine(address):
            try container.encode("addMachine", forKey: .type)
            try container.encode(address, forKey: .address)
        case let .agreeToMachine(fingerprint):
            try container.encode("agreeToMachine", forKey: .type)
            try container.encode(fingerprint, forKey: .fingerprint)
        case .stopAddingMachine:
            try container.encode("stopAddingMachine", forKey: .type)
        case let .renameMachine(machine, name):
            try container.encode("renameMachine", forKey: .type)
            try container.encode(machine, forKey: .machine)
            try container.encode(name, forKey: .name)
        case let .removeMachine(machine):
            try container.encode("removeMachine", forKey: .type)
            try container.encode(machine, forKey: .machine)
        case let .connectMachine(machine):
            try container.encode("connectMachine", forKey: .type)
            try container.encode(machine, forKey: .machine)
        case let .startMachine(machine):
            try container.encode("startMachine", forKey: .type)
            try container.encode(machine, forKey: .machine)
        case let .checkMachine(machine):
            try container.encode("checkMachine", forKey: .type)
            try container.encode(machine, forKey: .machine)
        case let .replaceMachineKey(fingerprint):
            try container.encode("replaceMachineKey", forKey: .type)
            try container.encode(fingerprint, forKey: .fingerprint)
        case .stopCheckingMachine:
            try container.encode("stopCheckingMachine", forKey: .type)
        case let .joinCopies(on):
            try container.encode("joinCopies", forKey: .type)
            try container.encode(on, forKey: .on)
        case .restartHost:
            try container.encode("restartHost", forKey: .type)
        case let .includeLog(on):
            try container.encode("includeLog", forKey: .type)
            try container.encode(on, forKey: .on)
        case let .copyReport(opens):
            try container.encode("copyReport", forKey: .type)
            try container.encode(opens, forKey: .opens)
        case .closeReport:
            try container.encode("closeReport", forKey: .type)
        case let .resumeAfterLimit(session):
            try container.encode("resumeAfterLimit", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .tryAtLimit(session):
            try container.encode("tryAtLimit", forKey: .type)
            try container.encode(session, forKey: .session)
        case let .cancelResume(session):
            try container.encode("cancelResume", forKey: .type)
            try container.encode(session, forKey: .session)
        case .readUsage:
            try container.encode("readUsage", forKey: .type)
        case .unknown:
            try container.encode("unknown", forKey: .type)
        }
    }
}
