// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let botCellMin: CGFloat = 68
private let botSymbolSize: CGFloat = 20
private let originSize: CGFloat = 9
/// Where icons and names start in every row.
let rowLeading: CGFloat = 10
private let headerHeight: CGFloat = 28
private let newSessionRowHeight: CGFloat = 24
private let chevronSize: CGFloat = 9
private let plusSize: CGFloat = 11
private let statusSize: CGFloat = 16
private let dotSize: CGFloat = 7
private let blinkDuration: Double = 0.8
private let blinkMinOpacity: Double = 0.25

@Observable
final class SidebarModel {
    var snapshot: SidebarSnapshot
    var editor: BotDraft?

    init(_ snapshot: SidebarSnapshot) { self.snapshot = snapshot }

    /// The project new sessions go to.
    var project: ProjectItem? { snapshot.projects.first { $0.id == snapshot.project } }

    /// The bot that waits for the user to agree.
    var agreement: BotSheet? { snapshot.botSheet.flatMap { $0.purpose == .edit ? nil : $0 } }

    /// Sessions of all projects with their project's monogram.
    var attention: [(session: SessionItem, monogram: String)] {
        snapshot.attention.compactMap { id in
            for project in snapshot.projects {
                if let session = project.sessions.first(where: { $0.id == id }) { return (session, project.monogram) }
            }
            return nil
        }
    }
}

struct SidebarScreen: View {
    @Bindable var model: SidebarModel
    let rust: RustBridge

    var body: some View {
        VStack(spacing: 0) {
            topBar
            HStack(alignment: .top, spacing: 0) {
                Rail(snapshot: model.snapshot) { rust.send($0) }
                ZStack(alignment: .top) {
                    sessions
                    if let list = model.snapshot.schedules {
                        ScheduleRows(list: list, hasProjects: !model.snapshot.projects.isEmpty) { rust.send($0) }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .ignoresSafeArea()
        .sheet(item: $model.editor) { draft in
            BotEditor(draft: draft, model: model) { rust.send($0) }
        }
        .sheet(item: agreement) { sheet in
            BotAgreement(sheet: sheet, project: model.snapshot.projects.first { $0.id == sheet.project }?.name ?? "") { rust.send($0) }
        }
        .sheet(item: schedule) { sheet in
            ScheduleEditor(sheet: sheet, latest: { model.snapshot.scheduleSheet ?? sheet }) { rust.send($0) }
        }
        .onChange(of: model.snapshot.botSheet?.id) {
            guard let sheet = model.snapshot.botSheet, sheet.purpose == .edit else { return }
            model.editor = BotDraft(sheet)
            rust.send(.closeBotSheet(sheet: sheet.id))
        }
    }

    /// Stays while something else is shown, to keep where it was scrolled to.
    private var sessions: some View {
        let isShown = model.snapshot.place == .sessions
        return ScrollView {
            VStack(alignment: .leading, spacing: Spacing.section) {
                bots
                attention
                projects
            }
            .sidebarContent()
        }
        .focusSection()
        .opacity(isShown ? 1 : 0)
        .disabled(!isShown)
        .accessibilityHidden(!isShown)
    }

    private var agreement: Binding<BotSheet?> {
        let sheet = model.agreement
        return Binding { sheet } set: { new in
            if new == nil, let sheet { rust.send(.closeBotSheet(sheet: sheet.id)) }
        }
    }

    private var schedule: Binding<ScheduleSheet?> {
        let sheet = model.snapshot.scheduleSheet
        return Binding { sheet } set: { new in
            if new == nil, let sheet { rust.send(.closeSchedule(sheet: sheet.id)) }
        }
    }

    private var topBar: some View {
        HStack(spacing: Spacing.small) {
            IconButton(L10n.sidebarToggle, symbol: "sidebar.left", size: .toolbar, tooltip: L10n.sidebarToggle + " (⌃⌘S)") {
                rust.send(.toggleSidebar)
            }
            .materialInk()
            Spacer()
            IconButton(L10n.sidebarAddProject, symbol: "folder.badge.plus", size: .toolbar, tooltip: L10n.sidebarAddProject + " (⌘O)") {
                rust.send(.addProject)
            }
            .materialInk()
            IconButton(L10n.sidebarNewSession, symbol: "square.and.pencil", size: .toolbar, tooltip: L10n.sidebarNewSession + " (⌘N)") {
                rust.send(.newSession(project: nil, bot: nil, inFolder: false))
            }
            .disabled(model.snapshot.projects.isEmpty)
            .materialInk()
        }
        .padding(.leading, windowButtonsWidth)
        .padding(.trailing, Spacing.standard)
        .topBar()
    }

    private var bots: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            HStack {
                SidebarHeading(L10n.botsTitle)
                Spacer()
                IconButton(L10n.botsAdd, symbol: "plus") { model.editor = BotDraft() }.materialInk()
            }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: botCellMin), spacing: Spacing.small)], spacing: Spacing.small) {
                ForEach(model.snapshot.bots, id: \.id) { cell($0) }
            }
        }
    }

    private func cell(_ entry: BotEntry) -> some View {
        let (project, bot) = (entry.project, entry.bot.id)
        return BotCell(entry: entry) {
            if let project {
                rust.send(.useProjectBot(project: project, bot: bot))
            } else {
                rust.send(.newSession(project: nil, bot: bot, inFolder: false))
            }
        }
        .disabled(model.snapshot.projects.isEmpty)
        .contextMenu {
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

    @ViewBuilder
    private var attention: some View {
        let found = model.attention
        if !found.isEmpty {
            VStack(alignment: .leading, spacing: Spacing.small) {
                SidebarHeading(L10n.attentionTitle)
                ForEach(found, id: \.session.id) { item in
                    SessionRow(session: item.session, monogram: item.monogram, isSelected: item.session.id == model.snapshot.selected) {
                        rust.send(.selectSession(session: item.session.id))
                    }
                    .contextMenu { SessionMenu(session: item.session, rust: rust) }
                }
            }
        }
    }

    @ViewBuilder
    private var projects: some View {
        if model.snapshot.projects.isEmpty {
            SidebarNote(L10n.sidebarNoProjects)
        }
        ForEach(model.snapshot.projects, id: \.id) { project in
            ProjectGroup(project: project, selected: model.snapshot.selected, rust: rust)
        }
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
    /// The insets of what scrolls beside the rail.
    func sidebarContent() -> some View {
        padding(.leading, Spacing.small)
            .padding(.trailing, Spacing.standard)
            .padding(.bottom, Spacing.large)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct BotCell: View {
    let entry: BotEntry
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        let shape = RoundedRectangle.rounded(Radius.panel)
        let bot = entry.bot
        let isUsable = entry.problem == nil
        Button(action: action) {
            VStack(spacing: Spacing.small) {
                Image(systemName: isUsable ? bot.symbol : "exclamationmark.triangle")
                    .font(.system(size: botSymbolSize, weight: .medium))
                    .symbolOnGlass(isUsable ? bot.tint.color : nil)
                    .frame(height: Sizing.control)
                Text(bot.name)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.text)
                    .materialInk()
                    .lineLimit(1)
            }
            .padding(.horizontal, Spacing.small)
            .padding(.vertical, Spacing.standard)
            .frame(maxWidth: .infinity)
            .background(hovered && isUsable ? Fill.selected : Fill.hover, in: shape)
            .selectedEdge(in: shape, isShown: hovered && isUsable)
            .overlay(alignment: .topTrailing) {
                if entry.project != nil {
                    Image(systemName: "folder")
                        .font(.system(size: originSize))
                        .foregroundStyle(ColorRole.secondaryTextOnGlass)
                        .materialInk()
                        .padding(Spacing.small)
                }
            }
            .contentShape(shape)
        }
        .buttonStyle(.bare(radius: Radius.panel, ring: .around))
        .disabled(!isUsable)
        .onHover { hovered = $0 }
        .animation(.hover, value: hovered)
        .help(tooltip)
        .accessibilityLabel(label)
    }

    private var label: String {
        let name = entry.bot.name
        if let problem = entry.problem { return L10n.botsUnusable(name: name, reason: problem) }
        return entry.project == nil ? L10n.botsStart(name: name) : L10n.botsStartProject(name: name)
    }

    private var tooltip: String {
        entry.description.isEmpty ? label : label + "\n" + entry.description
    }
}

extension BotEntry: Identifiable {
    public var id: String { (project ?? "") + "/" + bot.id }
}

private enum Entry: Identifiable {
    case session(SessionItem)
    /// Opens the list of the sessions after it.
    case inactive

    var id: String {
        switch self {
        case let .session(session): session.id
        case .inactive: "inactive"
        }
    }
}

/// A project's plain header, its sessions and a quiet row for a new one.
private struct ProjectGroup: View {
    let project: ProjectItem
    let selected: String?
    let rust: RustBridge
    @State private var hovered = false

    /// Without the archived ones.
    private var count: Int { project.sessions.count + project.inactive.count }

    var body: some View {
        VStack(spacing: Spacing.small) {
            header
            if project.expanded {
                ForEach(entries) { entry in
                    switch entry {
                    case let .session(session): row(session)
                    case .inactive: inactive
                    }
                }
                NewSessionRow(project: project.name, action: newSession)
                if !project.archived.isEmpty { archive }
            }
        }
        .animation(.slide, value: project.expanded)
        .animation(.slide, value: project.archiveExpanded)
        .animation(.slide, value: project.inactiveExpanded)
    }

    /// In one list, so that a row that moves between its parts keeps the focus.
    private var entries: [Entry] {
        let active = project.sessions.map(Entry.session)
        if project.inactive.isEmpty { return active }
        return active + [.inactive] + (project.inactiveExpanded ? project.inactive.map(Entry.session) : [])
    }

    private func row(_ session: SessionItem) -> some View {
        SessionRow(session: session, monogram: project.monogram, isSelected: session.id == selected) {
            rust.send(.selectSession(session: session.id))
        }
        .contextMenu { SessionMenu(session: session, rust: rust) }
    }

    private var inactive: some View {
        FoldHeader(title: L10n.sidebarInactive, count: project.inactive.count, isOpen: project.inactiveExpanded) {
            rust.send(.setInactiveExpanded(project: project.id, on: !project.inactiveExpanded))
        }
    }

    @ViewBuilder
    private var archive: some View {
        FoldHeader(title: L10n.attentionArchived, count: project.archived.count, isOpen: project.archiveExpanded) {
            rust.send(.setArchiveExpanded(project: project.id, on: !project.archiveExpanded))
        }
        if project.archiveExpanded {
            ForEach(project.archived, id: \.id) { row($0) }
        }
    }

    private var header: some View {
        Button {
            rust.send(.setExpanded(project: project.id, on: !project.expanded))
        } label: {
            HStack(spacing: Spacing.small) {
                Text(project.name)
                    .textRole(.body)
                    .lineLimit(1)
                Image(systemName: "chevron.right")
                    .font(.system(size: chevronSize, weight: .semibold))
                    .rotationEffect(.degrees(project.expanded ? 90 : 0))
                    .accessibilityHidden(true)
                if project.checksWorktrees { ChecksWorktrees().accessibilityHidden(true) }
                Spacer(minLength: Spacing.standard)
                if !project.expanded {
                    Text(count, format: .number)
                        .textRole(.caption)
                }
            }
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .materialInk()
            .padding(.horizontal, rowLeading)
            .frame(height: headerHeight)
            .rowFill(hovered: hovered)
            .contentShape(Rectangle())
        }
        .buttonStyle(.bare(radius: Radius.row, ring: .inside))
        .onHover { hovered = $0 }
        .help(project.path)
        .accessibilityValue(project.checksWorktrees ? Text(L10n.removalChecks) : Text(count, format: .number))
        .contextMenu {
            Button(L10n.sidebarNewSession, action: newSession)
            Button(L10n.menuNewSessionInFolder) { rust.send(.newSession(project: project.id, bot: nil, inFolder: true)) }
            Divider()
            Button(L10n.operationEdit) { rust.send(.editCommands(project: project.id)) }
            Button(L10n.sidebarReveal) { rust.send(.revealProject(project: project.id)) }
            Divider()
            Button(L10n.sidebarRemoveProject, role: .destructive) { rust.send(.removeProject(project: project.id)) }
                .disabled(project.checksWorktrees || !project.canRemove)
        }
    }

    private func newSession() {
        rust.send(.newSession(project: project.id, bot: nil, inFolder: false))
    }
}

private extension View {
    /// The hover fill of a row that can be clicked.
    func rowFill(hovered: Bool) -> some View {
        background {
            if hovered { RoundedRectangle.rounded(Radius.row).fill(Fill.hover) }
        }
    }
}

private struct NewSessionRow: View {
    let project: String
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: "plus")
                    .font(.system(size: plusSize))
                    .frame(width: Sizing.icon)
                Text(L10n.sidebarNewSession)
                    .textRole(.body)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .foregroundStyle(hovered ? AnyShapeStyle(ColorRole.text) : AnyShapeStyle(ColorRole.secondaryTextOnGlass))
            .materialInk()
            .padding(.horizontal, rowLeading)
            .frame(height: newSessionRowHeight)
            .rowFill(hovered: hovered)
            .contentShape(Rectangle())
        }
        .buttonStyle(.bare(radius: Radius.row, ring: .inside))
        .onHover { hovered = $0 }
        .help(L10n.sidebarNewSessionIn(project: project))
        .accessibilityLabel(L10n.sidebarNewSessionIn(project: project))
    }
}

/// Opens a list of sessions of a project that are out of the way.
private struct FoldHeader: View {
    let title: String
    let count: Int
    let isOpen: Bool
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: "chevron.right")
                    .font(.system(size: chevronSize, weight: .semibold))
                    .rotationEffect(.degrees(isOpen ? 90 : 0))
                    .frame(width: Sizing.icon)
                    .accessibilityHidden(true)
                Text(title)
                    .textRole(.body)
                    .lineLimit(1)
                Spacer(minLength: Spacing.standard)
                Text(count, format: .number)
                    .textRole(.caption)
            }
            .foregroundStyle(hovered ? AnyShapeStyle(ColorRole.text) : AnyShapeStyle(ColorRole.secondaryTextOnGlass))
            .materialInk()
            .padding(.horizontal, rowLeading)
            .frame(height: newSessionRowHeight)
            .rowFill(hovered: hovered)
            .contentShape(Rectangle())
        }
        .buttonStyle(.bare(radius: Radius.row, ring: .inside))
        .onHover { hovered = $0 }
        .accessibilityLabel(title)
        .accessibilityValue(isOpen ? L10n.sidebarListOpen(count: count) : L10n.sidebarListClosed(count: count))
    }
}

/// What can be done about a session; all of it is in the Session menu too.
private struct SessionMenu: View {
    let session: SessionItem
    let rust: RustBridge

    var body: some View {
        Button(L10n.menuRenameSession) { rust.send(.askToRename(session: session.id)) }
            .disabled(!session.canRename)
        if session.archived {
            Button(L10n.attentionUnarchive) { rust.send(.setArchived(session: session.id, on: false)) }
        } else {
            Button(session.archiveStops ? L10n.attentionArchiveStops : L10n.attentionArchive) { rust.send(.setArchived(session: session.id, on: true)) }
                .disabled(!session.canArchive)
            Menu(L10n.attentionSnooze) {
                snooze(L10n.attentionSnoozeHour, .hour)
                snooze(L10n.attentionSnoozeTomorrow, .tomorrow)
                snooze(L10n.attentionSnoozeWeek, .nextWeek)
                snooze(L10n.attentionSnoozeChoose, .choose)
            }
            .disabled(!session.canSnooze)
            if session.snoozedUntil != nil {
                Button(L10n.attentionSnoozeEnd) { rust.send(.endSnooze(session: session.id)) }
            }
        }
        Divider()
        Button(L10n.sidebarCopyFolder) { rust.send(.copyFolder(session: session.id)) }
            .disabled(!session.hasFolder)
        Button(L10n.sidebarReveal) { rust.send(.revealSession(session: session.id)) }
            .disabled(!session.canReveal)
        Divider()
        Button(L10n.sidebarDeleteSession, role: .destructive) { rust.send(.deleteSession(session: session.id)) }
            .disabled(!session.canDelete)
    }

    private func snooze(_ title: String, _ until: SnoozeUntil) -> some View {
        Button(title) { rust.send(.snooze(session: session.id, until: until)) }
    }
}

private struct SessionRow: View {
    let session: SessionItem
    let monogram: String
    let isSelected: Bool
    let action: () -> Void

    var body: some View {
        let title = session.title.isEmpty ? L10n.sidebarUntitled : session.title
        Button(action: action) {
            VStack(alignment: .leading, spacing: Spacing.small) {
                HStack(spacing: Spacing.standard) {
                    Monogram(text: monogram)
                    Text(title)
                        .textRole(.listRow, weight: stands ? .semibold : .regular)
                        .foregroundStyle(session.title.isEmpty ? AnyShapeStyle(ColorRole.secondaryTextOnGlass) : AnyShapeStyle(ColorRole.text))
                        .materialInk()
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if let operation = session.operation { OperationStateMark(mark: operation) }
                    if session.workers > 0 { WorkersMark(count: Int(session.workers)) }
                    StatusMark(status: session.status)
                }
                HStack(spacing: Spacing.small) {
                    Group {
                        place
                        TimelineView(.everyMinute) { context in
                            if let until = session.snoozedUntil {
                                Text(shortTime(until))
                            } else {
                                Text(age(since: session.updatedAt, now: context.date))
                            }
                        }
                        .fixedSize()
                    }
                    .foregroundStyle(ColorRole.secondaryTextOnGlass)
                    .materialInk()
                    if let worker = session.bot?.name ?? session.agent {
                        Spacer(minLength: Spacing.standard)
                        AgentChip(agent: worker, bot: session.bot, onGlass: true)
                            // The names of agents are short; those of bots give way as the branch does.
                            .layoutPriority(session.bot == nil ? 1 : 0)
                    } else {
                        Spacer(minLength: 0)
                    }
                }
                .textRole(.caption)
            }
            .padding(.horizontal, rowLeading)
            .padding(.vertical, Spacing.standard - Spacing.tight)
        }
        .buttonStyle(.row(selected: isSelected))
        .help(tooltip(title))
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
    }

    /// All that may be cut short in the row.
    private func tooltip(_ title: String) -> String {
        let place = session.waitingFor ?? session.question ?? (session.snoozedUntil == nil ? session.branch : nil)
        return [title, place, session.bot?.name ?? session.agent].compactMap(\.self).joined(separator: "\n")
    }

    /// The user has something to look at here.
    private var stands: Bool {
        if session.operation?.state == .failed { return true }
        return switch session.status {
        case .needsApproval, .halfway, .failed, .cutOff, .stuck, .awaitsPush, .rewound, .done, .returned, .pullEnded, .asksToResume: true
        case .working, .stopping, .snoozed, .booked, .idle: false
        }
    }

    /// What the agent asks to do while it waits, else the branch.
    @ViewBuilder
    private var place: some View {
        if let waiting = session.waitingFor {
            Text(waiting)
                .codeText()
                .lineLimit(1)
                .truncationMode(.tail)
            Text(verbatim: "·")
        } else if let question = session.question {
            Text(question)
                .lineLimit(1)
                .truncationMode(.tail)
            Text(verbatim: "·")
        } else if session.snoozedUntil != nil {
            Image(systemName: "moon.zzz")
                .accessibilityLabel(L10n.attentionSnooze)
        } else if let branch = session.branch {
            Image(systemName: "arrow.triangle.branch")
                .accessibilityHidden(true)
            Text(branch)
                .lineLimit(1)
                .truncationMode(.middle)
            Text(verbatim: "·")
        }
    }
}

/// How many workers work for the agent.
private struct WorkersMark: View {
    let count: Int

    var body: some View {
        let label = L10n.delegationWorking(count: count)
        HStack(spacing: Spacing.tight) {
            Image(systemName: workerSymbol)
            Text(count, format: .number).monospacedDigit()
        }
        .textRole(.caption)
        .foregroundStyle(ColorRole.secondaryTextOnGlass)
        .materialInk()
        .fixedSize()
        .help(label)
        .accessibilityElement()
        .accessibilityLabel(label)
    }
}

/// What goes on besides the agent, whose own mark stays beside it.
private struct OperationStateMark: View {
    let mark: OperationMark

    var body: some View {
        Group {
            switch mark.state {
            case .runs:
                Image(systemName: "terminal")
                    .foregroundStyle(ColorRole.secondaryTextOnGlass)
                    .materialInk()
            case .failed:
                Image(systemName: "terminal.fill").foregroundStyle(ColorRole.danger)
            case .removing:
                ProgressView().controlSize(.mini)
            }
        }
        .textRole(.caption)
        .help(label)
        .accessibilityLabel(label)
    }

    private var label: String {
        switch mark.state {
        case .runs: L10n.operationMarkRuns(names: mark.names)
        case .failed: L10n.operationMarkFailed(names: mark.names)
        case .removing: L10n.operationMarkRemoving
        }
    }
}

private struct StatusMark: View {
    let status: SessionStatus

    var body: some View {
        Group {
            switch status {
            case .needsApproval:
                Circle()
                    .fill(ColorRole.accent)
                    .frame(width: dotSize, height: dotSize)
                    .help(L10n.sidebarStatusWaiting)
                    .accessibilityLabel(L10n.sidebarStatusWaiting)
            case .working:
                BlinkingDot()
                    .help(L10n.sidebarStatusWorking)
                    .accessibilityLabel(L10n.sidebarStatusWorking)
            case .stopping:
                BlinkingDot()
                    .help(L10n.chatStopping)
                    .accessibilityLabel(L10n.chatStopping)
            case .halfway:
                symbol("exclamationmark.triangle.fill", ColorRole.warning, L10n.rewindStatusUnfinished)
            case .failed:
                symbol("exclamationmark.circle.fill", ColorRole.danger, L10n.sidebarStatusFailed)
            case .cutOff:
                symbol("power.circle.fill", ColorRole.accent, L10n.sidebarStatusCutOff)
            case .done:
                symbol("checkmark.circle.fill", ColorRole.success, L10n.sidebarStatusDone)
            case .stuck:
                symbol("eye.trianglebadge.exclamationmark", ColorRole.danger, L10n.watchStatusStuck)
            case .awaitsPush:
                symbol("arrow.up.circle.fill", ColorRole.accent, L10n.watchStatusPush)
            case .rewound:
                symbol("eye.slash.fill", ColorRole.accent, L10n.watchStatusRewound)
            case .pullEnded:
                symbol("arrow.triangle.merge", nil, L10n.watchStatusEnded)
            case .returned:
                symbol("clock.fill", ColorRole.accent, L10n.attentionReturned)
            case .booked:
                symbol("clock.arrow.circlepath", nil, L10n.limitStatusBooked)
            case .asksToResume:
                symbol("questionmark.circle.fill", ColorRole.accent, L10n.limitStatusAsks)
            case .snoozed, .idle:
                EmptyView()
            }
        }
        .frame(width: status == .idle || status == .snoozed ? 0 : statusSize, height: statusSize)
    }

    private func symbol(_ name: String, _ color: Color?, _ label: String) -> some View {
        Image(systemName: name)
            .font(TextRole.body.font())
            .symbolOnGlass(color)
            .help(label)
            .accessibilityLabel(label)
    }
}

private struct BlinkingDot: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        BlinkingLayer(blinks: !reduceMotion)
            .frame(width: dotSize, height: dotSize)
            .accessibilityElement()
    }
}

/// Blinks in Core Animation: one that SwiftUI repeats takes the app's time for every frame.
private struct BlinkingLayer: NSViewRepresentable {
    let blinks: Bool

    func makeNSView(context: Context) -> BlinkingDotView { BlinkingDotView() }

    func updateNSView(_ view: BlinkingDotView, context: Context) { view.blinks = blinks }
}

private final class BlinkingDotView: NSView {
    private static let blink = "blink"
    private let dot = CALayer()

    var blinks = false {
        didSet { if blinks != oldValue { animate() } }
    }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(dot)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("made in code only") }

    override var wantsUpdateLayer: Bool { true }

    /// Called again when the appearance changes, which the color follows.
    override func updateLayer() {
        withoutActions { dot.backgroundColor = NSColor.systemYellow.cgColor }
    }

    override func layout() {
        super.layout()
        withoutActions {
            dot.frame = bounds
            dot.cornerRadius = bounds.height / 2
        }
    }

    /// A layer outside a window loses its animations.
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        animate()
    }

    /// The row takes the clicks.
    override func hitTest(_: NSPoint) -> NSView? { nil }

    private func animate() {
        dot.removeAnimation(forKey: Self.blink)
        guard blinks, window != nil else { return }
        let animation = CABasicAnimation(keyPath: #keyPath(CALayer.opacity))
        animation.fromValue = 1
        animation.toValue = blinkMinOpacity
        animation.duration = blinkDuration
        animation.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        animation.autoreverses = true
        animation.repeatCount = .infinity
        animation.isRemovedOnCompletion = false
        dot.add(animation, forKey: Self.blink)
    }

    private func withoutActions(_ change: () -> Void) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        change()
        CATransaction.commit()
    }
}

/// Makes the sidebar for view `view` from a JSON `SidebarSnapshot`; returns a +1 retained NSView,
/// or null if the snapshot cannot be read.
@_cdecl("redshift_ui_sidebar_view")
public func redshiftUISidebarView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(SidebarSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(viewID: view, model: SidebarModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(SidebarSnapshot.self, json, len) else { return false }
        model.snapshot = snapshot
        return true
    }, content: { SidebarScreen(model: $0, rust: rust).needsHost().accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
