// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let botCellMin: CGFloat = 68
private let botSymbolSize: CGFloat = 20
private let originSize: CGFloat = 9
/// Where icons and names start in every row.
private let rowLeading: CGFloat = 10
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
    var search = ""
    var editor: BotDraft?
    var setup: SetupDraft?

    init(_ snapshot: SidebarSnapshot) { self.snapshot = snapshot }

    /// The project new sessions go to.
    var project: ProjectItem? { snapshot.projects.first { $0.id == snapshot.project } }

    /// The bot that waits for the user to agree.
    var agreement: BotSheet? { snapshot.botSheet.flatMap { $0.purpose == .edit ? nil : $0 } }

    /// While searching, only projects with matching sessions, all of them open.
    var projects: [ProjectItem] {
        let words = search.trimmingCharacters(in: .whitespaces)
        guard !words.isEmpty else { return snapshot.projects }
        return snapshot.projects.compactMap { project in
            var found = project
            found.expanded = true
            if !project.name.localizedStandardContains(words) {
                found.sessions = project.sessions.filter { $0.title.localizedStandardContains(words) }
            }
            return found.sessions.isEmpty ? nil : found
        }
    }
}

struct SidebarScreen: View {
    @Bindable var model: SidebarModel
    let rust: RustBridge

    var body: some View {
        VStack(spacing: 0) {
            topBar
            SearchField(L10n.sidebarSearch, text: $model.search, clearLabel: L10n.sidebarSearchClear, placeholder: L10n.sidebarSearch)
                .padding(.horizontal, Spacing.standard)
                .padding(.bottom, Spacing.standard)
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.section) {
                    bots
                    projects
                }
                .padding(.horizontal, Spacing.standard)
                .padding(.bottom, Spacing.large)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .ignoresSafeArea()
        .sheet(item: $model.editor) { draft in
            BotEditor(draft: draft, model: model) { rust.send($0) }
        }
        .sheet(item: agreement) { sheet in
            BotAgreement(sheet: sheet, project: model.project?.name ?? "") { rust.send($0) }
        }
        .onChange(of: model.snapshot.botSheet?.id) {
            guard let sheet = model.snapshot.botSheet, sheet.purpose == .edit else { return }
            model.editor = BotDraft(sheet)
            rust.send(.closeBotSheet(sheet: sheet.id))
        }
        .sheet(item: $model.setup) { draft in
            SetupEditor(draft: draft) { rust.send($0) }
        }
    }

    private var agreement: Binding<BotSheet?> {
        let sheet = model.agreement
        return Binding { sheet } set: { new in
            if new == nil, let sheet { rust.send(.closeBotSheet(sheet: sheet.id)) }
        }
    }

    private var topBar: some View {
        HStack(spacing: Spacing.small) {
            IconButton(L10n.sidebarToggle, symbol: "sidebar.left", size: .toolbar, tooltip: L10n.sidebarToggle + " (⌃⌘S)") {
                rust.send(.toggleSidebar)
            }
            Spacer()
            IconButton(L10n.sidebarAddProject, symbol: "folder.badge.plus", size: .toolbar, tooltip: L10n.sidebarAddProject + " (⌘O)") {
                rust.send(.addProject)
            }
            IconButton(L10n.sidebarNewSession, symbol: "square.and.pencil", size: .toolbar, tooltip: L10n.sidebarNewSession + " (⌘N)") {
                rust.send(.newSession(project: nil, bot: nil, inFolder: false))
            }
            .disabled(model.snapshot.projects.isEmpty)
        }
        .padding(.leading, windowButtonsWidth)
        .padding(.trailing, Spacing.standard)
        .topBar()
    }

    private var bots: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            HStack {
                heading(L10n.botsTitle)
                Spacer()
                IconButton(L10n.botsAdd, symbol: "plus") { model.editor = BotDraft() }
            }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: botCellMin), spacing: Spacing.small)], spacing: Spacing.small) {
                ForEach(model.snapshot.projectBots, id: \.file) { projectCell($0) }
                ForEach(model.snapshot.bots, id: \.id) { bot in
                    BotCell(bot: bot) { rust.send(.newSession(project: nil, bot: bot.id, inFolder: false)) }
                        .disabled(model.snapshot.projects.isEmpty)
                        .contextMenu {
                            Button(L10n.botsEdit) { model.editor = BotDraft(bot) }
                            Divider()
                            Button(L10n.botsDelete, role: .destructive) { rust.send(.deleteBot(bot: bot.id)) }
                        }
                }
            }
        }
    }

    private func projectCell(_ item: ProjectBotItem) -> some View {
        let project = model.snapshot.project ?? ""
        return BotCell(bot: item.bot, origin: item) {
            rust.send(.useProjectBot(project: project, file: item.file))
        }
        .contextMenu {
            if item.problem == nil {
                Button(L10n.botsEdit) { rust.send(.editProjectBot(project: project, file: item.file)) }
            }
            Button(L10n.botsReveal) { rust.send(.revealProjectBot(project: project, file: item.file)) }
            if item.problem == nil {
                Divider()
                Button(L10n.botsDelete, role: .destructive) { rust.send(.deleteProjectBot(project: project, file: item.file)) }
            }
        }
    }

    @ViewBuilder
    private var projects: some View {
        if model.snapshot.projects.isEmpty {
            note(L10n.sidebarNoProjects)
        } else if model.projects.isEmpty {
            note(L10n.sidebarNoMatches)
        }
        ForEach(model.projects, id: \.id) { project in
            ProjectGroup(project: project, selected: model.snapshot.selected, rust: rust) {
                model.setup = SetupDraft(project)
            }
        }
    }

    private func heading(_ text: String) -> some View {
        Text(text)
            .textRole(.body)
            .foregroundStyle(ColorRole.secondaryText)
            .materialInk()
            .padding(.leading, rowLeading)
            .accessibilityAddTraits(.isHeader)
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .textRole(.body)
            .foregroundStyle(ColorRole.secondaryText)
            .padding(.horizontal, rowLeading)
    }
}

private struct BotCell: View {
    let bot: BotItem
    /// Where a bot of the project comes from.
    var origin: ProjectBotItem?
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        let shape = RoundedRectangle.rounded(Radius.panel)
        let isUsable = origin?.problem == nil
        Button(action: action) {
            VStack(spacing: Spacing.small) {
                Image(systemName: isUsable ? bot.symbol : "exclamationmark.triangle")
                    .font(.system(size: botSymbolSize, weight: .medium))
                    .foregroundStyle(isUsable ? bot.tint.color : ColorRole.secondaryText)
                    .frame(height: Sizing.control)
                Text(bot.name)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.text)
                    .lineLimit(1)
            }
            .padding(.horizontal, Spacing.small)
            .padding(.vertical, Spacing.standard)
            .frame(maxWidth: .infinity)
            .background(hovered && isUsable ? Fill.selected : Fill.hover, in: shape)
            .overlay(alignment: .topTrailing) {
                if origin != nil {
                    Image(systemName: "folder")
                        .font(.system(size: originSize))
                        .foregroundStyle(ColorRole.secondaryText)
                        .padding(Spacing.small)
                }
            }
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(!isUsable)
        .onHover { hovered = $0 }
        .animation(.hover, value: hovered)
        .help(tooltip)
        .accessibilityLabel(label)
    }

    private var label: String {
        guard let origin else { return L10n.botsStart(name: bot.name) }
        return origin.problem.map { L10n.botsUnusable(file: bot.name, reason: $0) } ?? L10n.botsStartProject(name: bot.name)
    }

    private var tooltip: String {
        guard let origin, origin.problem == nil, !origin.description.isEmpty else { return label }
        return label + "\n" + origin.description
    }
}

/// A project's plain header, its sessions and a quiet row for a new one.
private struct ProjectGroup: View {
    let project: ProjectItem
    let selected: String?
    let rust: RustBridge
    let editSetup: () -> Void
    @State private var hovered = false

    var body: some View {
        VStack(spacing: Spacing.small) {
            header
            if project.expanded {
                ForEach(project.sessions, id: \.id) { session in
                    SessionRow(session: session, monogram: project.monogram, isSelected: session.id == selected) {
                        rust.send(.selectSession(session: session.id))
                    }
                    .contextMenu {
                        Button(L10n.sidebarDeleteSession, role: .destructive) { rust.send(.deleteSession(session: session.id)) }
                    }
                }
                NewSessionRow(project: project.name, action: newSession)
            }
        }
        .animation(.slide, value: project.expanded)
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
                Spacer(minLength: Spacing.standard)
                if !project.expanded {
                    Text(project.sessions.count, format: .number)
                        .textRole(.caption)
                }
            }
            .foregroundStyle(ColorRole.secondaryText)
            .materialInk()
            .padding(.horizontal, rowLeading)
            .frame(height: headerHeight)
            .rowFill(hovered: hovered)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(project.path)
        .accessibilityValue(Text(project.sessions.count, format: .number))
        .contextMenu {
            Button(L10n.sidebarNewSession, action: newSession)
            Button(L10n.menuNewSessionInFolder) { rust.send(.newSession(project: project.id, bot: nil, inFolder: true)) }
            Divider()
            Button(L10n.setupEdit, action: editSetup)
            Button(L10n.sidebarReveal) { rust.send(.revealProject(project: project.id)) }
            Divider()
            Button(L10n.sidebarRemoveProject, role: .destructive) { rust.send(.removeProject(project: project.id)) }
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
            .foregroundStyle(hovered ? ColorRole.text : ColorRole.secondaryText)
            .materialInk()
            .padding(.horizontal, rowLeading)
            .frame(height: newSessionRowHeight)
            .rowFill(hovered: hovered)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(L10n.sidebarNewSessionIn(project: project))
        .accessibilityLabel(L10n.sidebarNewSessionIn(project: project))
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
                        .foregroundStyle(session.title.isEmpty ? ColorRole.secondaryText : ColorRole.text)
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    StatusMark(status: session.status)
                }
                HStack(spacing: Spacing.small) {
                    place
                    TimelineView(.everyMinute) { context in
                        Text(age(since: session.updatedAt, now: context.date))
                            .fixedSize()
                    }
                    Spacer(minLength: Spacing.standard)
                    AgentChip(agent: session.agent, bot: session.bot)
                        .fixedSize()
                }
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
            }
            .padding(.horizontal, rowLeading)
            .padding(.vertical, Spacing.standard - Spacing.tight)
        }
        .buttonStyle(.row(selected: isSelected))
        .help(title)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
    }

    /// The user has something to look at here.
    private var stands: Bool {
        switch session.status {
        case .needsApproval, .failed, .done: true
        case .working, .idle: false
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
            case .failed:
                symbol("exclamationmark.circle.fill", ColorRole.danger, L10n.sidebarStatusFailed)
            case .done:
                symbol("checkmark.circle.fill", ColorRole.success, L10n.sidebarStatusDone)
            case .idle:
                EmptyView()
            }
        }
        .frame(width: status == .idle ? 0 : statusSize, height: statusSize)
    }

    private func symbol(_ name: String, _ color: Color, _ label: String) -> some View {
        Image(systemName: name)
            .font(TextRole.body.font())
            .foregroundStyle(color)
            .help(label)
            .accessibilityLabel(label)
    }
}

private struct BlinkingDot: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var dim = false

    var body: some View {
        Circle()
            .fill(Color(nsColor: .systemYellow))
            .frame(width: dotSize, height: dotSize)
            .opacity(dim ? blinkMinOpacity : 1)
            .onChange(of: reduceMotion, initial: true) { _, still in
                // Stopping needs an animation of its own to replace the repeating one.
                withAnimation(still ? .linear(duration: 0) : .easeInOut(duration: blinkDuration).repeatForever(autoreverses: true)) {
                    dim = !still
                }
            }
    }
}

/// Makes the sidebar for view `view` from a JSON `SidebarSnapshot`; returns a +1 retained NSView,
/// or null if the snapshot cannot be read.
@_cdecl("redshift_ui_sidebar_view")
public func redshiftUISidebarView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(SidebarSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(viewID: view, model: SidebarModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        if let snapshot = decode(SidebarSnapshot.self, json, len) { model.snapshot = snapshot }
    }, content: { SidebarScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
