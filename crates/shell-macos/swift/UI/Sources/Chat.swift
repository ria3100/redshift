// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// The widest the conversation grows; it is centered in wider space.
private let columnWidth: CGFloat = 760
/// The share of the column a message of the user takes at most.
private let userInset: CGFloat = 80
/// How far from the end still counts as at the end.
private let endSlack: CGFloat = 24
/// A new question takes no press for this long, so a press meant for something else does not
/// answer it.
private let approvalDelay: Duration = .milliseconds(600)
private let sendSide: CGFloat = 28

@Observable
final class ChatModel {
    private(set) var snapshot: ChatSnapshot
    /// All rows; the snapshot has only those that changed.
    private(set) var rows: [ChatRow]
    /// Unsent text by task.
    private var drafts: [String: String] = [:]
    /// Opened work rows, as task and row.
    var opened: Set<String> = []

    init(_ snapshot: ChatSnapshot) {
        self.snapshot = snapshot
        rows = snapshot.rows
    }

    func apply(_ new: ChatSnapshot) {
        rows = Array(rows.prefix(Int(new.keep))) + new.rows
        snapshot = new
    }

    var draft: String {
        get { snapshot.task.flatMap { drafts[$0.id] } ?? "" }
        set { if let task = snapshot.task { drafts[task.id] = newValue } }
    }
}

extension ChatRow {
    var id: UInt32 {
        switch self {
        case let .user(id, _), let .assistant(id, _, _), let .work(id, _, _), let .interrupted(id),
             let .failed(id, _), let .turnEnd(id, _): id
        }
    }
}

struct ChatScreen: View {
    @Bindable var model: ChatModel
    let rust: RustBridge

    var body: some View {
        VStack(spacing: 0) {
            topBar
            VStack(spacing: 0) {
                if let task = model.snapshot.task {
                    Conversation(model: model, task: task, rust: rust)
                        .id(task.id)
                    Composer(model: model, task: task, rust: rust)
                } else {
                    empty
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ColorRole.page)
            .clipShape(RoundedRectangle.rounded(Radius.panel))
            .padding(.leading, model.snapshot.sidebarShown ? 0 : Spacing.standard)
            .padding([.trailing, .bottom], Spacing.standard)
        }
        .ignoresSafeArea()
    }

    private var topBar: some View {
        HStack(spacing: Spacing.standard) {
            if !model.snapshot.sidebarShown {
                IconButton(L10n.sidebarToggle, symbol: "sidebar.left", size: .toolbar, tooltip: L10n.sidebarToggle + " (⌃⌘S)") {
                    rust.send(.toggleSidebar)
                }
            }
            if let task = model.snapshot.task {
                Monogram(text: task.monogram)
                Text(task.title.isEmpty ? L10n.sidebarUntitled : task.title)
                    .textRole(.body, weight: .semibold)
                    .lineLimit(1)
                    .help(task.title)
                Text(task.path)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            Spacer(minLength: 0)
        }
        .padding(.leading, model.snapshot.sidebarShown ? Spacing.standard : windowButtonsWidth)
        .padding(.trailing, Spacing.large)
        .topBar()
    }

    private var empty: some View {
        Group {
            if model.snapshot.hasProjects {
                EmptyState(L10n.chatNoTaskTitle, symbol: "bubble.left.and.text.bubble.right", message: L10n.chatNoTaskMessage) {
                    Button(L10n.menuNewTask) { rust.send(.newTask(project: nil, bot: nil)) }.buttonStyle(.primary)
                }
            } else {
                EmptyState(L10n.chatNoProjectsTitle, symbol: "folder", message: L10n.chatNoProjectsMessage) {
                    Button(L10n.menuAddProject) { rust.send(.addProject) }.buttonStyle(.primary)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The rows, kept at the end while they grow until the user scrolls away from it.
private struct Conversation: View {
    let model: ChatModel
    let task: TaskHeader
    let rust: RustBridge
    @State private var position = ScrollPosition(edge: .bottom)
    @State private var follows = true
    @State private var userScrolls = false

    var body: some View {
        let snapshot = model.snapshot
        if model.rows.isEmpty, snapshot.workingSince == nil {
            EmptyState(
                task.bot.map { L10n.chatEmptyBotTitle(bot: $0.name, project: task.project) } ?? L10n.chatEmptyTitle(project: task.project),
                symbol: task.bot?.symbol ?? "sparkle"
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.large) {
                    ForEach(model.rows, id: \.id) { row in
                        RowView(row: row, model: model, task: task)
                    }
                    ForEach(snapshot.approvals, id: \.id) { approval in
                        ApprovalCard(approval: approval, agent: task.bot?.name ?? task.agent) {
                            rust.send(.decide(task: task.id, approval: approval.id, decision: $0))
                        }
                    }
                    if let since = snapshot.workingSince, snapshot.approvals.isEmpty {
                        WorkingRow(since: since)
                    }
                }
                .padding(.horizontal, Spacing.section)
                .padding(.vertical, Spacing.large)
                .frame(maxWidth: columnWidth)
                .frame(maxWidth: .infinity)
            }
            .scrollPosition($position)
            .defaultScrollAnchor(.bottom, for: .initialOffset)
            .onScrollPhaseChange { _, phase in
                userScrolls = phase == .interacting || phase == .decelerating || phase == .tracking
            }
            .onScrollGeometryChange(for: Bool.self) { geometry in
                geometry.contentOffset.y + geometry.containerSize.height >= geometry.contentSize.height - endSlack
            } action: { _, atEnd in
                // Growing content moves the end away too; only the user's own scrolling lets go.
                if atEnd { follows = true } else if userScrolls { follows = false }
            }
            .onScrollGeometryChange(for: CGFloat.self, of: { $0.contentSize.height + $0.containerSize.height }) { _, _ in
                if follows { position.scrollTo(edge: .bottom) }
            }
            .onChange(of: lastUserRow) { follows = true; position.scrollTo(edge: .bottom) }
            .overlay(alignment: .bottomTrailing) {
                if !follows {
                    IconButton(L10n.chatJump, symbol: "arrow.down", size: .toolbar) {
                        follows = true
                        position.scrollTo(edge: .bottom)
                    }
                    .floatingGlass(.control, in: Circle())
                    .padding(Spacing.large)
                }
            }
        }
    }

    private var lastUserRow: UInt32? {
        model.rows.last { if case .user = $0 { true } else { false } }?.id
    }
}

private struct RowView: View {
    let row: ChatRow
    let model: ChatModel
    let task: TaskHeader

    var body: some View {
        switch row {
        case let .user(_, text):
            Text(text)
                .textRole(.listRow)
                .lineSpacing(Spacing.small)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, Spacing.medium)
                .padding(.vertical, Spacing.standard)
                .background(Fill.hover, in: RoundedRectangle.rounded(Radius.floating))
                .padding(.leading, userInset)
                .frame(maxWidth: .infinity, alignment: .trailing)
        case let .assistant(_, text, _):
            Markdown(source: text).equatable()
        case let .work(id, summary, entries):
            WorkRow(summary: summary, entries: entries, isOpen: isOpen(id))
        case .interrupted:
            note(L10n.chatInterrupted, symbol: "stop.circle")
        case let .failed(_, text):
            VStack(alignment: .leading, spacing: Spacing.standard) {
                Label(L10n.chatFailed, systemImage: "exclamationmark.triangle.fill")
                    .textRole(.body, weight: .semibold)
                    .foregroundStyle(ColorRole.danger)
                if !text.isEmpty {
                    Text(text)
                        .codeText()
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(Spacing.medium)
            .frame(maxWidth: .infinity, alignment: .leading)
            .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
        case let .turnEnd(_, seconds):
            note(L10n.chatWorked(time: spokenDuration(Int(seconds))), symbol: "clock")
        }
    }

    private func note(_ text: String, symbol: String) -> some View {
        Label(text, systemImage: symbol)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
    }

    private func isOpen(_ id: UInt32) -> Binding<Bool> {
        let key = "\(task.id)/\(id)"
        return Binding(
            get: { model.opened.contains(key) },
            set: { if $0 { model.opened.insert(key) } else { model.opened.remove(key) } }
        )
    }
}

/// Tool calls in a row: a summary that opens to the calls. The one that runs shows either way.
private struct WorkRow: View {
    let summary: String
    let entries: [WorkEntry]
    @Binding var isOpen: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            Button { isOpen.toggle() } label: {
                HStack(spacing: Spacing.standard) {
                    Image(systemName: "checklist")
                        .accessibilityHidden(true)
                    Text(summary)
                    Image(systemName: "chevron.right")
                        .font(TextRole.caption.font(.semibold))
                        .rotationEffect(.degrees(isOpen ? 90 : 0))
                        .accessibilityHidden(true)
                }
                .textRole(.body)
                .foregroundStyle(ColorRole.secondaryText)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            ForEach(entries.filter { isOpen || $0.status == .running }, id: \.id) { entry in
                WorkEntryRow(entry: entry, isFull: isOpen)
            }
        }
        .animation(.fade, value: isOpen)
    }
}

private struct WorkEntryRow: View {
    let entry: WorkEntry
    let isFull: Bool

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
            mark
                .frame(width: Sizing.icon)
            Image(systemName: entry.kind.symbol)
                .foregroundStyle(ColorRole.secondaryText)
                .frame(width: Sizing.icon)
                .accessibilityHidden(true)
            Text(entry.name)
                .foregroundStyle(ColorRole.secondaryText)
                .fixedSize()
            Text(entry.detail)
                .codeText()
                .lineLimit(isFull ? nil : 1)
                .truncationMode(.middle)
                .textSelection(.enabled)
        }
        .textRole(.caption)
        .padding(.leading, Spacing.small)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var mark: some View {
        switch entry.status {
        case .running:
            ProgressView().controlSize(.mini).accessibilityLabel(L10n.chatEntryRunning)
        case .done:
            Image(systemName: "checkmark").foregroundStyle(ColorRole.secondaryText).accessibilityLabel(L10n.chatEntryDone)
        case .failed:
            Image(systemName: "xmark").foregroundStyle(ColorRole.danger).accessibilityLabel(L10n.chatEntryFailed)
        }
    }
}

extension WorkKind {
    var symbol: String {
        switch self {
        case .command: "terminal"
        case .edit: "pencil"
        case .read: "doc.text"
        case .search: "magnifyingglass"
        case .other: "wrench.and.screwdriver"
        }
    }
}

private struct WorkingRow: View {
    let since: Double

    var body: some View {
        TimelineView(.periodic(from: Date(timeIntervalSince1970: since), by: 1)) { context in
            HStack(spacing: Spacing.standard) {
                ProgressView().controlSize(.mini).accessibilityHidden(true)
                Text(L10n.chatWorking(time: spokenDuration(max(Int(context.date.timeIntervalSince1970 - since), 0))))
                    .textRole(.caption)
                    .monospacedDigit()
                    .foregroundStyle(ColorRole.secondaryText)
            }
        }
    }
}

/// What the agent asks to do, all of it, with the answers. No key allows it.
private struct ApprovalCard: View {
    let approval: ApprovalItem
    let agent: String
    let decide: (Decision) -> Void
    @State private var ready = false

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: "exclamationmark.shield")
                    .foregroundStyle(ColorRole.warning)
                    .accessibilityHidden(true)
                Text(title)
                    .textRole(.listRow, weight: .semibold)
            }
            if let reason = approval.reason {
                Text(reason)
                    .textRole(.body)
                    .foregroundStyle(ColorRole.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
            // Wrapped and never cut: what is allowed is what is read.
            Text(approval.text)
                .codeText(.body)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Spacing.medium)
                .background(ColorRole.page, in: RoundedRectangle.rounded(Radius.row))
                .overlay { RoundedRectangle.rounded(Radius.row).stroke(Fill.border, lineWidth: 1) }
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.approvalDeny) { decide(.deny) }
                    .buttonStyle(.normal)
                Button(L10n.approvalAllow) { decide(.allow) }
                    .buttonStyle(.primary)
                if !approval.sessionScope.isEmpty {
                    Menu {
                        Button(L10n.approvalSession(scope: approval.sessionScope.joined(separator: ", "))) { decide(.allowForSession) }
                    } label: {
                        Image(systemName: "ellipsis")
                    }
                    .menuIndicator(.hidden)
                    .buttonStyle(.normal)
                    .fixedSize()
                    .help(L10n.approvalMore)
                    .accessibilityLabel(L10n.approvalMore)
                }
            }
            .controlSize(.large)
            .disabled(!ready)
        }
        .padding(Spacing.large)
        .surface(.card, in: RoundedRectangle.rounded(Radius.floating))
        .accessibilityElement(children: .contain)
        .task {
            try? await _Concurrency.Task.sleep(for: approvalDelay)
            ready = true
        }
    }

    private var title: String {
        switch approval.kind {
        case .command: L10n.approvalCommand(agent: agent)
        case .edit: L10n.approvalEdit(agent: agent)
        case .read: L10n.approvalRead(agent: agent)
        case .search: L10n.approvalSearch(agent: agent)
        case .other: L10n.approvalOther(agent: agent, tool: approval.tool)
        }
    }
}

private struct Composer: View {
    @Bindable var model: ChatModel
    let task: TaskHeader
    let rust: RustBridge

    var body: some View {
        let snapshot = model.snapshot
        VStack(spacing: Spacing.standard) {
            if snapshot.othersWaiting > 0 {
                Button { rust.send(.nextWaiting) } label: {
                    HStack(spacing: Spacing.standard) {
                        Text(L10n.chatNext)
                        Image(systemName: "arrow.right").accessibilityHidden(true)
                        Text(verbatim: "⌘J").foregroundStyle(ColorRole.secondaryText)
                    }
                }
                .buttonStyle(.normal)
                .help(L10n.chatNextTooltip(count: Int(snapshot.othersWaiting)))
            }
            VStack(spacing: Spacing.medium) {
                HStack(alignment: .bottom, spacing: Spacing.standard) {
                    input
                    sendButton
                }
                bar
            }
            .padding(Spacing.medium)
            .surface(.field, in: RoundedRectangle.rounded(Radius.floating))
        }
        .padding(.horizontal, Spacing.section)
        .padding(.bottom, Spacing.large)
        .frame(maxWidth: columnWidth)
    }

    private var input: some View {
        MessageInput(text: $model.draft, label: placeholder, focus: task.id, onSubmit: send)
            .overlay(alignment: .topLeading) {
                if model.draft.isEmpty {
                    Text(placeholder)
                        .textRole(.listRow)
                        .foregroundStyle(ColorRole.secondaryText)
                        .lineLimit(1)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
            .padding(.vertical, Spacing.small)
    }

    private var placeholder: String {
        if !model.snapshot.approvals.isEmpty { return L10n.chatPlaceholderApproval }
        return model.snapshot.workingSince == nil ? L10n.chatPlaceholder : L10n.chatPlaceholderWorking
    }

    private var isBlank: Bool {
        model.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Stops a working agent, unless there is text to send it.
    private var sendButton: some View {
        let stops = model.snapshot.workingSince != nil && isBlank
        let label = stops ? L10n.chatStop : L10n.chatSend
        return Button {
            if stops { rust.send(.stop(task: task.id)) } else { send() }
        } label: {
            Image(systemName: stops ? "stop.fill" : "arrow.up")
                .font(TextRole.body.font(.semibold))
                .foregroundStyle(ColorRole.page)
                .frame(width: sendSide, height: sendSide)
                .background(ColorRole.text, in: RoundedRectangle.rounded(Radius.row))
        }
        .buttonStyle(.plain)
        .disabled(!stops && isBlank)
        .opacity(!stops && isBlank ? Sizing.disabledOpacity : 1)
        .help(stops ? label + " (⌘.)" : label)
        .accessibilityLabel(label)
    }

    private var bar: some View {
        HStack(spacing: Spacing.large) {
            if let branch = task.branch {
                Label(branch, systemImage: "arrow.triangle.branch")
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(branch)
            }
            modeMenu
            Spacer(minLength: 0)
            AgentChip(agent: task.agent, bot: task.bot)
            modelMenu
        }
        .textRole(.caption)
        .foregroundStyle(ColorRole.secondaryText)
    }

    private var modeMenu: some View {
        Menu {
            ForEach([AgentMode.ask, .acceptEdits, .auto, .full], id: \.self) { mode in
                Toggle(isOn: Binding(get: { task.mode == mode }, set: { _ in rust.send(.setMode(task: task.id, mode: mode)) })) {
                    Text(mode.title)
                    Text(mode.detail)
                }
            }
        } label: {
            Label(task.mode.title, systemImage: task.mode == .full ? "exclamationmark.shield" : "checkmark.shield")
                .foregroundStyle(task.mode == .full ? ColorRole.warning : ColorRole.secondaryText)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .fixedSize()
        .help(L10n.modeTitle)
    }

    private var modelMenu: some View {
        Menu {
            Picker(L10n.modelTitle, selection: Binding(get: { task.model }, set: { rust.send(.setModel(task: task.id, model: $0)) })) {
                Text(L10n.modelDefault).tag(String?.none)
                ForEach(task.models, id: \.id) { Text($0.name).tag(String?.some($0.id)) }
            }
            .pickerStyle(.inline)
        } label: {
            Text(task.models.first { $0.id == task.model }?.name ?? L10n.modelDefault)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .fixedSize()
        .help(L10n.modelTitle)
    }

    private func send() {
        guard !isBlank else { return }
        rust.send(.send(task: task.id, text: model.draft))
        model.draft = ""
    }
}

extension AgentMode {
    fileprivate var title: String {
        switch self {
        case .ask: L10n.modeAsk
        case .acceptEdits: L10n.modeEdits
        case .auto: L10n.modeAuto
        case .full: L10n.modeFull
        }
    }

    fileprivate var detail: String {
        switch self {
        case .ask: L10n.modeAskDetail
        case .acceptEdits: L10n.modeEditsDetail
        case .auto: L10n.modeAutoDetail
        case .full: L10n.modeFullDetail
        }
    }
}

/// Makes the chat for view `view` from a JSON `ChatSnapshot`; returns a +1 retained NSView, or
/// null if the snapshot cannot be read.
@_cdecl("redshift_ui_chat_view")
public func redshiftUIChatView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(ChatSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(viewID: view, model: ChatModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        if let snapshot = decode(ChatSnapshot.self, json, len) { model.apply(snapshot) }
    }, content: { ChatScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
