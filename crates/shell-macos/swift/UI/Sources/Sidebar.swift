// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// Where icons and names start in every row.
let rowLeading: CGFloat = 10
private let simpleRowHeight: CGFloat = 28
private let originSize: CGFloat = 9

@Observable
final class SidebarModel {
    var snapshot: SidebarSnapshot
    var editor: BotDraft?

    init(_ snapshot: SidebarSnapshot) { self.snapshot = snapshot }

    func host(_ machine: String?) -> SidebarHost? { snapshot.hosts.first { $0.machine == machine } }

    func project(_ id: String?, on machine: String?) -> ProjectCopy? {
        snapshot.projects.lazy.flatMap(\.copies).first { $0.machine == machine && $0.id == id }
    }

    /// Where something can be made now.
    var openHosts: [SidebarHost] { snapshot.hosts.filter { !$0.isAway } }

    /// Those with a project.
    var projectHosts: [SidebarHost] {
        openHosts.filter { host in snapshot.projects.contains { $0.copies.contains { $0.machine == host.machine } } }
    }

    /// The bot that waits for the user to agree.
    var agreement: BotSheet? { snapshot.sheets.bot.flatMap { $0.purpose == .edit ? nil : $0 } }
}

struct SidebarScreen: View {
    @Bindable var model: SidebarModel
    let rust: RustBridge

    var body: some View {
        VStack(spacing: 0) {
            topBar
            ZStack(alignment: .top) {
                sessions
                if let list = model.snapshot.schedules {
                    ScheduleRows(list: list, machines: model.snapshot.machines, hosts: model.projectHosts, rust: rust)
                }
            }
            .frame(maxHeight: .infinity, alignment: .top)
            SidebarUndoNote { rust.send($0) }
            SidebarBar(snapshot: model.snapshot) { rust.send($0) }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .ignoresSafeArea()
        .sheet(item: $model.editor) { draft in
            BotEditor(draft: draft, model: model, send: rust.on(draft.machine).send)
                .isOn(model.snapshot.machines.named(draft.machine), isAway: model.host(draft.machine)?.isAway ?? true)
                .withinWindow()
        }
        .sheet(item: sheets.schedule == nil ? agreement : .constant(nil)) { sheet in
            BotAgreement(sheet: sheet, project: model.project(sheet.project, on: sheets.machine)?.name ?? "", send: send).isOn(machine, isAway: sheets.isAway)
        }
        .sheet(item: sheet(\.schedule) { .closeSchedule(sheet: $0.id) }) { sheet in
            ScheduleEditor(sheet: sheet, latest: { sheets.schedule ?? sheet }, agreement: agreement, send: send).isOn(machine, isAway: sheets.isAway)
        }
        .sheet(item: sheet(\.history) { .closeSchedule(sheet: $0.id) }) { shown in
            ScheduleHistoryView(latest: { sheets.history ?? shown }, send: send).isOn(machine, isAway: sheets.isAway)
        }
        .sheet(item: sheet(\.memory) { .closeMemory(sheet: $0.id) }) { sheet in
            MemoryEditor(sheet: sheet, send: send).isOn(machine, isAway: sheets.isAway).withinWindow()
        }
        .sheet(item: sheet(\.commands) { .closeCommands(sheet: $0.id) }) { sheet in
            CommandEditor(sheet: sheet, send: send).isOn(machine, isAway: sheets.isAway)
        }
        .onChange(of: sheets.bot?.id) {
            guard let sheet = sheets.bot, sheet.purpose == .edit else { return }
            model.editor = BotDraft(sheet, of: sheets.machine)
            send(.closeBotSheet(sheet: sheet.id))
        }
        .tellsSheetsItsHeight()
    }

    private var sheets: HostSheets { model.snapshot.sheets }
    private var machine: SidebarMachine? { model.snapshot.machines.named(sheets.machine) }

    /// To the host that the sheets are of.
    private func send(_ action: Action) { rust.on(sheets.machine).send(action) }

    /// Stays while something else is shown, to keep where it was scrolled to.
    private var sessions: some View {
        let isShown = model.snapshot.place == .sessions
        return VStack(spacing: Spacing.standard) {
            SidebarTabs(tab: model.snapshot.tab, othersWait: model.snapshot.othersWait) { rust.send($0) }
                .padding(.horizontal, Spacing.standard)
            ScrollView { SidebarList(model: model, rust: rust).sidebarContent() }
                .id(model.snapshot.tab)
        }
        .focusSection()
        .opacity(isShown ? 1 : 0)
        .disabled(!isShown)
        .accessibilityHidden(!isShown)
    }

    private var agreement: Binding<BotSheet?> {
        let sheet = model.agreement
        return Binding { sheet } set: { new in
            if new == nil, let sheet { send(.closeBotSheet(sheet: sheet.id)) }
        }
    }

    private func sheet<Sheet>(_ which: KeyPath<HostSheets, Sheet?>, close: @escaping (Sheet) -> Action) -> Binding<Sheet?> {
        let sheet = sheets[keyPath: which]
        return Binding { sheet } set: { new in
            if new == nil, let sheet { send(close(sheet)) }
        }
    }

    private var topBar: some View {
        HStack(spacing: Spacing.small) {
            IconButton(L10n.sidebarToggle, symbol: "sidebar.left", size: .toolbar, tooltip: Shortcut.sidebar.after(L10n.sidebarToggle)) {
                rust.send(.toggleSidebar)
            }
            .materialInk()
            Spacer()
        }
        .padding(.leading, windowButtonsWidth)
        .padding(.trailing, Spacing.standard)
        .topBar()
    }
}

/// All rows and headings of a tab in one list, so that a row that moves between them keeps the
/// keyboard, and only those in view are made.
private struct SidebarList: View {
    let model: SidebarModel
    let rust: RustBridge

    private enum Entry: Identifiable {
        case group(InboxList)
        case project(ProjectItem)
        case inactive(ProjectItem)
        case archived(ProjectItem)
        /// `of` is given where the rows of several projects are together.
        case session(ListedSession, of: ProjectItem?, isMarked: Bool)
        case addProject
        case noProjects
        case bots
        case bot(ListedBot)

        var id: String {
            switch self {
            case let .group(group): "group \(group.group)"
            case let .project(project): "project \(project.main.key)"
            case let .inactive(project): "inactive \(project.main.key)"
            case let .archived(project): "archived \(project.main.key)"
            case let .session(session, _, _): "session \(HostKey(machine: session.machine, id: session.item.id))"
            case .addProject: "add project"
            case .noProjects: "no projects"
            case .bots: "bots"
            case let .bot(bot): "bot \(HostKey(machine: bot.machine, id: bot.entry.id))"
            }
        }

        /// Set apart from what is above it.
        var beginsGroup: Bool {
            switch self {
            case let .group(group): !group.group.isAside
            case .project, .addProject, .bots: true
            case .inactive, .archived, .session, .noProjects, .bot: false
            }
        }
    }

    private var snapshot: SidebarSnapshot { model.snapshot }

    private func machine(_ id: String?) -> SidebarMachine? { snapshot.machines.named(id) }

    var body: some View {
        let entries = entries
        let first = entries.first?.id
        LazyVStack(alignment: .leading, spacing: Spacing.tight) {
            ForEach(entries) { entry in
                view(entry).padding(.top, entry.beginsGroup && entry.id != first ? Spacing.medium : 0)
            }
        }
        .animation(.slide, value: entries.count)
        .onChange(of: snapshot.picked?.count) { _, count in
            let words = count.map { L10n.sidebarPicked(count: Int($0)) } ?? L10n.sidebarPickedNone
            AccessibilityNotification.Announcement(words).post()
        }
    }

    private var entries: [Entry] {
        var entries: [Entry] = []
        if snapshot.projects.isEmpty {
            entries += [.noProjects, .addProject]
        } else if snapshot.tab == .inbox {
            let projects = Dictionary(snapshot.projects.flatMap { project in project.copies.map { ($0.key, project) } }) { first, _ in first }
            for group in snapshot.inbox where group.list.count > 0 || group.group == .sessions {
                entries.append(.group(group))
                entries += group.list.rows.map {
                    .session($0, of: projects[HostKey(machine: $0.machine, id: $0.item.project)], isMarked: true)
                }
            }
        } else {
            for project in snapshot.projects {
                entries.append(.project(project))
                guard project.expanded else { continue }
                entries += project.sessions.rows.map { .session($0, of: nil, isMarked: project.marksRows) }
                if project.inactive.count > 0 {
                    entries.append(.inactive(project))
                    entries += project.inactive.rows.map { .session($0, of: nil, isMarked: project.marksRows) }
                }
                if project.archived.count > 0 {
                    entries.append(.archived(project))
                    entries += project.archived.rows.map { .session($0, of: nil, isMarked: project.marksRows) }
                }
            }
            entries.append(.addProject)
        }
        entries.append(.bots)
        if snapshot.botsExpanded { entries += snapshot.bots.map(Entry.bot) }
        return entries
    }

    @ViewBuilder
    private func view(_ entry: Entry) -> some View {
        switch entry {
        case let .group(group): heading(group)
        case let .project(project): heading(project)
        case let .inactive(project):
            fold(L10n.sidebarInactive, L10n.sidebarInactiveAll, project.inactive, project.main.machine) { .setInactiveExpanded(project: project.main.id, on: $0) }
        case let .archived(project):
            fold(L10n.sidebarArchived, L10n.attentionArchived, project.archived, project.main.machine) { .setArchiveExpanded(project: project.main.id, on: $0) }
        case let .session(session, project, isMarked):
            let (item, rust) = (session.item, rust.on(session.machine))
            let isSelected = session.machine == snapshot.selectedMachine && item.id == snapshot.selected
            SessionRow(
                session: item, project: project, machine: isMarked ? machine(session.machine) : nil,
                isSelected: snapshot.picked == nil ? isSelected : session.isPicked, isPicked: session.isPicked
            ) { how in
                switch how {
                case .open: rust.send(.selectSession(session: item.id))
                case .pick: rust.send(.pickSession(session: item.id, extends: false))
                case .extend: rust.send(.pickSession(session: item.id, extends: true))
                case .pull: rust.send(.showPull(session: item.id))
                }
            }
            .contextMenu {
                if session.isPicked, let picked = snapshot.picked {
                    PickedMenu(picked: picked, rust: self.rust)
                } else {
                    SessionMenu(session: item, rust: rust)
                }
            }
        case .addProject:
            SimpleRow(L10n.sidebarAddProjectRow, symbol: "plus") { rust.send(.addProject) }
                .help(Shortcut.addProject.after(L10n.sidebarAddProject))
                .accessibilityLabel(L10n.sidebarAddProject)
        case .noProjects: SidebarNote(L10n.sidebarNoProjects)
        case .bots: botsHeading
        case let .bot(bot): BotRow(
                entry: bot.entry, machine: machine(bot.machine), isEnabled: snapshot.projects.contains { $0.copies.contains { $0.machine == bot.machine } }, rust: rust.on(bot.machine)
            )
        }
    }

    private func heading(_ group: InboxList) -> some View {
        let (kind, list) = (group.group, group.list)
        return FoldHeading(
            title: kind.title, label: kind.label, count: Int(list.count), isOpen: list.expanded,
            showsCount: kind.isAside, hasChevronFirst: kind.isAside, hasControls: kind == .sessions
        ) {
            rust.send(.setGroupExpanded(group: kind, on: !list.expanded))
        } controls: { _ in
            if kind == .sessions { newSession }
        }
    }

    /// Asks for the project if there are several.
    @ViewBuilder
    private var newSession: some View {
        if let project = snapshot.projects.first, snapshot.projects.count == 1, project.others.isEmpty {
            IconButton(L10n.sidebarNewSession, symbol: "plus", tooltip: Shortcut.newSession.after(L10n.sidebarNewSession)) {
                begin(project.main)
            }
            .materialInk()
        } else {
            PlusMenu(L10n.sidebarNewSession) {
                Section(L10n.sidebarNewSessionWhere) {
                    ForEach(snapshot.projects, id: \.main.key) { project in
                        if project.others.isEmpty {
                            Button { begin(project.main) } label: { name(project) }
                        } else {
                            Menu { beginOnMachine(project) } label: { name(project) }
                        }
                    }
                }
                Divider()
                Button(L10n.sidebarAddProject) { rust.send(.addProject) }
            }
        }
    }

    private func begin(_ project: ProjectCopy) {
        rust.on(project.machine).send(.newSession(project: project.id, bot: nil, inFolder: false))
    }

    private func beginOnMachine(_ project: ProjectItem) -> some View {
        ForEach(project.copies, id: \.key) { copy in
            Button { begin(copy) } label: { MachineLabel(machine: machine(copy.machine)) }
        }
    }

    @ViewBuilder
    private func name(_ project: ProjectItem) -> some View {
        Text(verbatim: project.main.name)
        if let detail = detail(project) { Text(verbatim: detail) }
    }

    /// What tells it from others in a menu.
    private func detail(_ project: ProjectItem) -> String? {
        let main = project.main
        let hasTwin = snapshot.projects.contains { $0.main.name == main.name && $0.main.machine == main.machine && $0.main.id != main.id }
        let machine = project.marksRows ? nil : machine(main.machine)
        let parts = [machine?.label, hasTwin ? main.path : nil].compactMap(\.self)
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func heading(_ project: ProjectItem) -> some View {
        let (main, machine) = (project.main, project.marksRows ? nil : machine(project.main.machine))
        let label = machine.map { named(main.name, whose: $0.label) } ?? main.name
        let count = Int(project.sessions.count + project.inactive.count)
        return FoldHeading(title: main.name, label: label, help: places(project), count: count, isOpen: project.expanded, isName: true, machine: machine) {
            rust.on(main.machine).send(.setExpanded(project: main.id, on: !project.expanded))
        } mark: {
            ProjectIcon(machine: project.icon?.machine, id: project.icon?.id, monogram: project.monogram)
        } controls: { isNear in
            if project.copies.contains(where: \.checksWorktrees) { ChecksWorktrees() }
            MoreMenu(label: L10n.sidebarProjectMenu(project: main.name), isShown: isNear) { menu(project) }
            let begins = L10n.sidebarNewSessionIn(project: main.name)
            if project.others.isEmpty {
                IconButton(begins, symbol: "plus") { begin(main) }.materialInk()
            } else {
                PlusMenu(begins) { Section(L10n.sidebarNewSession) { beginOnMachine(project) } }
            }
        }
        .contextMenu { menu(project) }
    }

    /// Where its copies are.
    private func places(_ project: ProjectItem) -> String {
        if project.others.isEmpty { return project.main.path }
        let places = project.copies.map { copy in
            L10n.sidebarCopyAt(machine: machine(copy.machine)?.label ?? L10n.sidebarThisMac, name: copy.name, path: copy.path)
        }
        return places.joined(separator: "\n")
    }

    @ViewBuilder
    private func menu(_ project: ProjectItem) -> some View {
        if project.others.isEmpty {
            ProjectMenu(project: project.main, rust: rust.on(project.main.machine))
        } else {
            ForEach(project.copies, id: \.key) { copy in
                Menu { ProjectMenu(project: copy, rust: rust.on(copy.machine)) } label: { MachineLabel(machine: machine(copy.machine)) }
            }
        }
    }

    private func fold(_ title: String, _ label: String, _ list: SessionList, _ machine: String?, _ action: @escaping (Bool) -> Action) -> some View {
        FoldHeading(title: title, label: label, count: Int(list.count), isOpen: list.expanded, showsCount: true, hasControls: false) {
            rust.on(machine).send(action(!list.expanded))
        } controls: { _ in EmptyView() }
    }

    private var botsHeading: some View {
        FoldHeading(title: L10n.sidebarBots, label: L10n.botsTitle, count: snapshot.bots.count, isOpen: snapshot.botsExpanded) {
            rust.send(.setGroupExpanded(group: .bots, on: !snapshot.botsExpanded))
        } controls: { _ in
            AddOnHost(L10n.botsAdd, hosts: model.openHosts, machines: snapshot.machines) { model.editor = BotDraft(of: $0) }
        }
    }
}

extension SidebarGroup {
    /// Its sessions are put away.
    fileprivate var isAside: Bool { self == .inactive || self == .archived }

    fileprivate var title: String {
        switch self {
        case .needsYou: L10n.sidebarNeedsYou
        case .done: L10n.sidebarDone
        case .working: L10n.sidebarWorking
        case .sessions: L10n.sidebarSessions
        case .inactive: L10n.sidebarInactive
        case .archived: L10n.sidebarArchived
        case .bots: L10n.sidebarBots
        }
    }

    /// For VoiceOver, in the user's language.
    fileprivate var label: String {
        switch self {
        case .needsYou: L10n.attentionTitle
        case .done: L10n.stateDone
        case .working: L10n.stateWorking
        case .sessions: L10n.sidebarSessionsAll
        case .inactive: L10n.sidebarInactiveAll
        case .archived: L10n.attentionArchived
        case .bots: L10n.botsTitle
        }
    }
}

/// What can be done about a project.
private struct ProjectMenu: View {
    let project: ProjectCopy
    let rust: RustBridge

    var body: some View {
        Button(L10n.sidebarNewSession) { rust.send(.newSession(project: project.id, bot: nil, inFolder: false)) }
        Button(L10n.menuNewSessionInFolder) { rust.send(.newSession(project: project.id, bot: nil, inFolder: true)) }
        Divider()
        Button(L10n.operationEdit) { rust.send(.editCommands(project: project.id)) }
        if project.machine != nil {
            Button(L10n.sidebarCopyFolder) { copy(project.path) }
        } else if project.isMissing {
            Button(L10n.dialogMovedChoose) { rust.send(.chooseProjectFolder(project: project.id)) }
        } else {
            Button(L10n.sidebarReveal) { rust.send(.revealProject(project: project.id)) }
        }
        Divider()
        Button(L10n.sidebarRemoveProject, role: .destructive) { rust.send(.removeProject(project: project.id)) }
            .disabled(project.checksWorktrees || !project.canRemove)
    }
}

/// A plus for something that a machine keeps. It asks for the machine if there are several.
struct AddOnHost: View {
    let label: String
    let hosts: [SidebarHost]
    let machines: [SidebarMachine]
    let add: (_ machine: String?) -> Void

    init(_ label: String, hosts: [SidebarHost], machines: [SidebarMachine], add: @escaping (_ machine: String?) -> Void) {
        self.label = label
        self.hosts = hosts
        self.machines = machines
        self.add = add
    }

    var body: some View {
        if hosts.count > 1 {
            PlusMenu(label) {
                Section(label) {
                    ForEach(hosts, id: \.machine) { host in
                        Button { add(host.machine) } label: { MachineLabel(machine: machines.named(host.machine)) }
                    }
                }
            }
        } else {
            IconButton(label, symbol: "plus") { add(hosts.first?.machine) }.disabled(hosts.isEmpty).materialInk()
        }
    }
}

/// A machine in a menu. `nil` is this Mac.
private struct MachineLabel: View {
    let machine: SidebarMachine?

    var body: some View {
        if let machine {
            Label(machine.label, systemImage: machineSymbol)
        } else {
            Text(L10n.sidebarThisMac)
        }
    }
}

/// A plus that asks for more first.
private struct PlusMenu<Items: View>: View {
    let label: String
    @ViewBuilder let items: Items

    init(_ label: String, @ViewBuilder items: () -> Items) {
        self.label = label
        self.items = items()
    }

    var body: some View {
        Menu { items } label: {
            Image(systemName: "plus")
                .textRole(.body, weight: .medium)
                .foregroundStyle(ColorRole.secondaryTextOnGlass)
                .materialInk()
                .frame(width: Sizing.iconButton, height: Sizing.iconButton)
                .contentShape(Rectangle())
        }
        .menuStyle(.bare(ring: .around))
        .menuIndicator(.hidden)
        .fixedSize()
        .help(label)
        .accessibilityLabel(label)
    }
}

/// What can be done about a bot.
private struct BotMenu: View {
    let entry: BotEntry
    let rust: RustBridge

    var body: some View {
        let (project, bot) = (entry.project, entry.bot.id)
        if entry.problem == nil {
            Button(L10n.botsEdit) { rust.send(.editBot(project: project, bot: bot)) }
            Button(L10n.botsMemory) { rust.send(.showMemory(project: project, bot: bot)) }
            Button(L10n.schedulesOfBot) { rust.send(.showSchedules(project: project, bot: bot)) }
        }
        Button(L10n.sidebarReveal) { rust.send(.revealBot(project: project, bot: bot)) }
        if entry.problem == nil {
            Divider()
            Button(L10n.botsDelete, role: .destructive) { rust.send(.deleteBot(project: project, bot: bot)) }
        }
    }
}

/// Begins a session with the bot.
private struct BotRow: View {
    let entry: BotEntry
    let machine: SidebarMachine?
    let isEnabled: Bool
    let rust: RustBridge
    @State private var hovered = false
    @FocusState private var focused: Bool

    var body: some View {
        let isUsable = entry.problem == nil
        SimpleRow(entry.bot.name, symbol: isUsable ? entry.bot.symbol.name : "exclamationmark.triangle", isName: true, action: start) {
            if let origin = entry.origin {
                Text(verbatim: origin)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryTextOnGlass)
                    .materialInk()
                    .lineLimit(1)
            } else if entry.project != nil {
                Image(systemName: "folder")
                    .font(.system(size: originSize))
                    .foregroundStyle(ColorRole.secondaryTextOnGlass)
                    .materialInk()
                    .accessibilityHidden(true)
            }
        }
        .disabled(!isUsable || !isEnabled)
        .help(entry.description.isEmpty ? label : label + "\n" + entry.description)
        .accessibilityLabel(label)
        .overlay(alignment: .trailing) {
            ZStack(alignment: .trailing) {
                if let machine, !hovered, !focused { MachineMark(machine: machine).padding(.trailing, Spacing.small).allowsHitTesting(false) }
                MoreMenu(label: L10n.sidebarBotMenu(name: name), isShown: hovered || focused) { BotMenu(entry: entry, rust: rust) }
            }
            .padding(.trailing, Spacing.small)
        }
        .focused($focused)
        .onHover { hovered = $0 }
        .contextMenu { BotMenu(entry: entry, rust: rust) }
    }

    private func start() {
        if let project = entry.project {
            rust.send(.useProjectBot(project: project, bot: entry.bot.id))
        } else {
            rust.send(.newSession(project: nil, bot: entry.bot.id, inFolder: false))
        }
    }

    private var name: String { named(entry.bot.name, whose: machine?.label ?? entry.origin) }

    private var label: String {
        if let problem = entry.problem { return L10n.botsUnusable(name: name, reason: problem) }
        return entry.project == nil ? L10n.botsStart(name: name) : L10n.botsStartProject(name: name)
    }
}

/// Tells what one machine has from what another calls the same.
struct HostKey: Hashable, CustomStringConvertible {
    let machine: String?
    let id: String

    var description: String { (machine ?? "") + "\n" + id }
}

extension ProjectCopy {
    fileprivate var key: HostKey { HostKey(machine: machine, id: id) }
}

extension ProjectItem {
    fileprivate var copies: [ProjectCopy] { [main] + others }
}

extension [SidebarMachine] {
    func named(_ id: String?) -> SidebarMachine? { id.flatMap { id in first { $0.id == id } } }
}

/// A row with a symbol and one line.
private struct SimpleRow<Mark: View>: View {
    let text: String
    let symbol: String
    let isName: Bool
    let action: () -> Void
    let mark: Mark

    init(_ text: String, symbol: String, isName: Bool = false, action: @escaping () -> Void, @ViewBuilder mark: () -> Mark = { EmptyView() }) {
        self.text = text
        self.symbol = symbol
        self.isName = isName
        self.action = action
        self.mark = mark()
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: symbol)
                    .foregroundStyle(ColorRole.secondaryTextOnGlass)
                    .materialInk()
                    .frame(width: monogramSide)
                    .accessibilityHidden(true)
                Text(verbatim: text)
                    .foregroundStyle(isName ? AnyShapeStyle(ColorRole.text) : AnyShapeStyle(ColorRole.secondaryTextOnGlass))
                    .materialInk()
                    .lineLimit(1)
                mark
                Spacer(minLength: isName ? Sizing.iconButton : 0)
            }
            .textRole(.body)
            .padding(.horizontal, rowLeading)
            .frame(height: simpleRowHeight)
        }
        .buttonStyle(.row())
    }
}

struct SidebarHeading: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .textRole(.body)
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .materialInk()
            .padding(.leading, rowLeading)
            .accessibilityAddTraits(.isHeader)
    }
}

struct SidebarNote: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .textRole(.body)
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .materialInk()
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, rowLeading)
    }
}

extension View {
    /// The insets of what scrolls in the sidebar.
    func sidebarContent() -> some View {
        padding(.horizontal, Spacing.standard)
            .padding(.bottom, Spacing.large)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension BotEntry: Identifiable {
    public var id: String { (project ?? "") + "/" + bot.id }
}

/// Makes the sidebar for view `view` from a JSON `SidebarSnapshot`; returns a +1 retained NSView,
/// or null if the snapshot cannot be read.
@_cdecl("redshift_ui_sidebar_view")
public func redshiftUISidebarView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(SidebarSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(rust: rust, model: SidebarModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(SidebarSnapshot.self, json, len) else { return false }
        model.snapshot = snapshot
        return true
    }, content: { SidebarScreen(model: $0, rust: rust).needsHost(rust.connection).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
