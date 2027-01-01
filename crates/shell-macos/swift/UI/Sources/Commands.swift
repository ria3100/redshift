// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let nameWidth: CGFloat = 140
private let editorWidth: CGFloat = 580
/// The commands scroll beyond this height.
private let editorHeight: CGFloat = 400

/// As wide as its content, up to `width`.
struct AtMost: Layout {
    let width: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        let ideal = content.sizeThatFits(.unspecified).width
        return content.sizeThatFits(ProposedViewSize(width: min(ideal, width), height: proposal.height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

/// Runs the project's first operation, and the others from a menu.
struct RunControls: View {
    enum Size {
        case full
        /// Without the name.
        case compact
        /// Only the menu, with all of them and what else the bar has no room for.
        case tight
    }

    let session: SessionHeader
    let size: Size
    let send: (Action) -> Void

    var body: some View {
        if size == .tight {
            menu
        } else if let first = session.operations.first {
            HStack(spacing: Spacing.small) {
                button(first)
                menu
            }
            .fixedSize()
        } else {
            IconButton(L10n.operationEdit, symbol: "play", size: .toolbar, tooltip: L10n.operationAdd, action: edit)
                .materialInk()
        }
    }

    private func button(_ operation: OperationItem) -> some View {
        let runs = operation.run != nil
        let label = runs ? L10n.operationShowNamed(name: operation.name) : L10n.operationRunNamed(name: operation.name)
        return Button { run(operation) } label: {
            HStack(spacing: Spacing.small) {
                if runs {
                    ProgressView().controlSize(.mini)
                } else {
                    Image(systemName: operation.hasFailed ? "exclamationmark.circle.fill" : "play.fill")
                        .foregroundStyle(operation.hasFailed ? AnyShapeStyle(StatusColor.failed.mark) : AnyShapeStyle(ColorRole.text))
                        .materialInk(if: !operation.hasFailed)
                }
                if size == .full {
                    AtMost(width: nameWidth) { Text(verbatim: operation.name).materialInk().lineLimit(1) }
                }
            }
        }
        .buttonStyle(.normal)
        .disabled(!runs && session.cannotRun != nil)
        .help(runs ? label : session.cannotRun ?? Shortcut.runFirst.after(label) + "\n" + operation.command)
        .accessibilityLabel(label)
    }

    private var menu: some View {
        Menu {
            if let reason = session.cannotRun { Text(reason) }
            ForEach(session.operations, id: \.id) { operation in
                if let run = operation.run {
                    Button(L10n.operationStopNamed(name: operation.name), systemImage: "stop.fill") {
                        send(.stopRun(session: session.id, run: run))
                    }
                    .disabled(!operation.canStop)
                } else {
                    Button { run(operation) } label: {
                        Label { Text(verbatim: operation.name) } icon: { Image(systemName: "play.fill") }
                    }
                    .disabled(session.cannotRun != nil)
                }
            }
            Divider()
            Button(L10n.terminalToggle) { send(.toggleTerminal) }
            if size == .tight { Button(L10n.changesToggle) { send(.toggleChanges) } }
            Button(L10n.operationEdit, action: edit)
        } label: {
            if size == .tight {
                Image(systemName: session.operations.contains { $0.run != nil } ? "play.circle.fill" : "play")
                    .textRole(.listRow)
                    .frame(width: Sizing.toolbarButton, height: Sizing.toolbarButton)
            } else {
                Image(systemName: "chevron.down").textRole(.caption).padding(Spacing.small)
            }
        }
        .menuStyle(.bare(ring: .around))
        .menuIndicator(.hidden)
        .fixedSize()
        .materialInk()
        .accessibilityLabel(menuLabel)
        .help(menuLabel)
    }

    private var menuLabel: String { size == .tight ? L10n.operationRunMenu : L10n.operationMore }

    private func run(_ operation: OperationItem) {
        send(.runOperation(session: session.id, operation: operation.id))
    }

    private func edit() {
        send(.editCommands(project: session.projectId))
    }
}

extension CommandSheet: Identifiable {}

/// All commands of a project.
struct CommandEditor: View {
    let sheet: CommandSheet
    let send: (Action) -> Void
    @State private var setup: String
    @State private var cleanup: String
    @State private var operations: [OperationDraft]
    /// The user is asked whether what they changed is to go.
    @State private var asksToDiscard = false
    @Environment(\.isAway) private var isAway
    @Environment(\.sheetMachine) private var machine

    init(sheet: CommandSheet, send: @escaping (Action) -> Void) {
        self.sheet = sheet
        self.send = send
        _setup = State(initialValue: sheet.setup)
        _cleanup = State(initialValue: sheet.cleanup)
        _operations = State(initialValue: sheet.operations)
    }

    private var isChanged: Bool {
        setup != sheet.setup || cleanup != sheet.cleanup || operations != sheet.operations
    }

    private func close() { send(.closeCommands(sheet: sheet.id)) }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            VStack(alignment: .leading, spacing: Spacing.standard) {
                Text(L10n.operationEditTitle(project: sheet.project))
                    .textRole(.heading, weight: .semibold)
                    .lineLimit(2)
                note(machine.map { L10n.operationEditMessageElsewhere(machine: $0) } ?? L10n.operationEditMessage)
            }
            .padding(.horizontal, Spacing.section)
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.section) {
                    list
                    section(L10n.operationEditSetup, help: L10n.operationEditSetupHelp) {
                        TextArea(L10n.operationEditSetup, text: $setup, placeholder: L10n.operationEditSetupPlaceholder)
                    }
                    section(L10n.operationEditCleanup, help: L10n.operationEditCleanupHelp) {
                        TextArea(L10n.operationEditCleanup, text: $cleanup, placeholder: L10n.operationEditCleanupPlaceholder)
                    }
                }
                .padding(.horizontal, Spacing.section)
                .padding(.vertical, Spacing.small)
            }
            .focusSection()
            .frame(height: editorHeight)
            if let problem = sheet.problem { Problem(problem).padding(.horizontal, Spacing.section) }
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.dialogCancel) { if isChanged { asksToDiscard = true } else { close() } }
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
                Button(L10n.botsEditorSave) {
                    send(.saveCommands(sheet: sheet.id, setup: setup, cleanup: cleanup, operations: operations))
                }
                .buttonStyle(.primary)
                .keyboardShortcut(.defaultAction)
                .disabled(isAway)
            }
            .controlSize(.large)
            .padding(.horizontal, Spacing.section)
        }
        .padding(.vertical, Spacing.section)
        .frame(width: editorWidth)
        .holdsText(isChanged)
        .asksToDiscard(isPresented: $asksToDiscard, discard: close)
    }

    private var list: some View {
        section(L10n.operationEditList, help: L10n.operationEditListHelp) {
            ForEach($operations, id: \.id) { $operation in
                row($operation)
            }
            Button(L10n.operationEditAdd, systemImage: "plus") {
                operations.append(OperationDraft(id: UUID().uuidString, name: "", command: "", kind: .stays))
            }
            .buttonStyle(.normal)
        }
    }

    private func row(_ operation: Binding<OperationDraft>) -> some View {
        let id = operation.wrappedValue.id
        let index = operations.firstIndex { $0.id == id } ?? 0
        return VStack(spacing: Spacing.standard) {
            HStack(spacing: Spacing.standard) {
                InputField(L10n.operationEditName, text: operation.name, placeholder: L10n.operationEditName)
                Picker(L10n.operationEditKind, selection: operation.kind) {
                    Text(L10n.operationEditStays).tag(OperationKind.stays)
                    Text(L10n.operationEditEnds).tag(OperationKind.ends)
                }
                .labelsHidden()
                .fixedSize()
                .revealsFocus()
                HStack(spacing: Spacing.tight) {
                    IconButton(L10n.operationEditUp, symbol: "arrow.up") { operations.swapAt(index, index - 1) }
                        .disabled(index == 0)
                    IconButton(L10n.operationEditDown, symbol: "arrow.down") { operations.swapAt(index, index + 1) }
                        .disabled(index + 1 >= operations.count)
                    IconButton(L10n.operationEditRemove, symbol: "trash") { operations.removeAll { $0.id == id } }
                }
            }
            InputField(L10n.operationEditCommand, text: operation.command, placeholder: L10n.operationEditCommandPlaceholder)
        }
        .padding(Spacing.medium)
        .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(operation.wrappedValue.name)
    }

    private func section(_ title: String, help: String, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            VStack(alignment: .leading, spacing: Spacing.tight) {
                Text(title).textRole(.body, weight: .semibold).accessibilityAddTraits(.isHeader)
                note(help)
            }
            content()
        }
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
    }
}
