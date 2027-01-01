// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let editorWidth: CGFloat = 420
private let agreeTextHeight: CGFloat = 260
private let fileListHeight: CGFloat = 112

extension BotSheet: Identifiable {}

/// A bot being made or changed.
struct BotDraft: Identifiable {
    let id = UUID()
    /// The one that is changed, with the mark of its content.
    var bot: (folder: String, mark: String)?
    /// The machine that keeps it; `nil` is this Mac.
    let machine: String?
    /// Whose bot it is; `nil` for one that every project has.
    var project: String?
    var name = ""
    var instructions = ""
    var symbol = BotSymbol.sparkles
    /// What it works with; `nil` leaves that to where it is asked.
    var agent: BotAgent?

    init(of machine: String?) { self.machine = machine }

    init(_ sheet: BotSheet, of machine: String?) {
        self.machine = machine
        bot = (sheet.bot.id, sheet.mark)
        project = sheet.project
        name = sheet.bot.name
        instructions = sheet.body
        symbol = sheet.bot.symbol
        agent = sheet.agent
    }

    func hasSameContent(as other: Self) -> Bool {
        (project, name, instructions, symbol, agent) == (other.project, other.name, other.instructions, other.symbol, other.agent)
    }
}

struct BotEditor: View {
    @State private var draft: BotDraft
    /// As it was opened.
    @State private var atFirst: BotDraft
    let model: SidebarModel
    let send: (Action) -> Void
    /// The user is asked whether what they entered is to go.
    @State private var asksToDiscard = false
    @State private var isSaving = false
    @State private var problem: String?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.isAway) private var isAway
    @Environment(\.sheetMachine) private var machine

    init(draft: BotDraft, model: SidebarModel, send: @escaping (Action) -> Void) {
        _draft = State(initialValue: draft)
        _atFirst = _draft
        self.model = model
        self.send = send
    }

    private var isChanged: Bool { !draft.hasSameContent(as: atFirst) }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            Text(draft.bot == nil ? L10n.botsEditorNew : L10n.botsEditorEdit)
                .textRole(.heading, weight: .semibold)
            part(L10n.botsEditorName) {
                InputField(L10n.botsEditorName, text: $draft.name)
            }
            if draft.bot == nil, let project = model.project(host?.project, on: draft.machine) { scope(project) }
            part(L10n.botsEditorInstructions) {
                TextArea(L10n.botsEditorInstructions, text: $draft.instructions, placeholder: L10n.botsEditorInstructionsPlaceholder, height: .page)
            }
            part(L10n.botsEditorSymbol) {
                HStack(spacing: Spacing.small) {
                    ForEach(BotSymbol.all, id: \.self) { symbol in
                        IconButton(symbol.title, symbol: symbol.name, isOn: draft.symbol == symbol, size: .toolbar) { draft.symbol = symbol }
                    }
                }
            }
            means
            if let problem {
                Label(problem, systemImage: "exclamationmark.triangle")
                    .textRole(.body)
                    .foregroundStyle(ColorRole.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.dialogCancel, action: cancel)
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
                Button(L10n.botsEditorSave, action: save)
                    .buttonStyle(.primary)
                    .keyboardShortcut(.defaultAction)
                    .disabled(isSaving || isAway || draft.name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            .controlSize(.large)
        }
        .padding(Spacing.section)
        .frame(width: editorWidth)
        .holdsText(isChanged)
        .asksToDiscard(isPresented: $asksToDiscard) { dismiss() }
        .onChange(of: isAway) { isSaving = false }
        .onChange(of: host?.botSaved) { _, saved in
            guard let saved, saved.draft == draft.id.uuidString else { return }
            isSaving = false
            problem = saved.problem
            if saved.problem == nil { dismiss() }
        }
    }

    private var host: SidebarHost? { model.host(draft.machine) }

    private func scope(_ project: ProjectCopy) -> some View {
        part(L10n.botsScope) {
            Picker(L10n.botsScope, selection: $draft.project) {
                Text(L10n.botsScopeAll).tag(String?.none)
                Text(L10n.botsScopeProject).tag(String?.some(project.id))
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            if draft.project != nil {
                Text(L10n.botsScopeNote(folder: host?.botsFolder ?? "", project: project.name))
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var means: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            FormSection(nil) {
                SettingsRow(L10n.agentTitle, description: agent?.problem) {
                    Picker(L10n.agentTitle, selection: agentID) {
                        Text(L10n.botsEditorAgentNone).tag(String?.none)
                        if let chosen = draft.agent, agent == nil { Text(verbatim: chosen.agent).tag(String?.some(chosen.agent)) }
                        ForEach(host?.botAgents ?? [], id: \.id) { agent in
                            // As a button, the second text stands below the first.
                            Button {} label: {
                                Text(verbatim: agent.name)
                                if let problem = agent.problem { Text(verbatim: problem) }
                            }
                            .tag(String?.some(agent.id))
                            .selectionDisabled(agent.problem != nil)
                        }
                    }
                    .fixedSize()
                }
                if let chosen = draft.agent {
                    SettingsRow(L10n.modelTitle) {
                        Picker(L10n.modelTitle, selection: modelID) {
                            Text(L10n.modelDefault).tag(String?.none)
                            if let model = chosen.model, !models.contains(where: { $0.id == model }) {
                                Text(verbatim: model).tag(String?.some(model))
                            }
                            ForEach(models, id: \.id) { Text(verbatim: $0.name).tag(String?.some($0.id)) }
                        }
                        .fixedSize()
                    }
                }
            }
            if draft.project != nil {
                Text(machine.map { L10n.botsEditorAgentNoteElsewhere(machine: $0) } ?? L10n.botsEditorAgentNote)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
            }
        }
    }

    private var agent: BotAgentItem? { host?.botAgents.first { $0.id == draft.agent?.agent } }
    private var models: [ModelItem] { agent?.models ?? [] }

    /// Another agent has other models.
    private var agentID: Binding<String?> {
        Binding { draft.agent?.agent } set: { id in
            guard id != draft.agent?.agent else { return }
            draft.agent = id.map { BotAgent(agent: $0, model: nil) }
        }
    }

    private var modelID: Binding<String?> {
        Binding { draft.agent?.model } set: { model in
            draft.agent = draft.agent.map { BotAgent(agent: $0.agent, model: model) }
        }
    }

    private func part(_ title: String, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            Text(title)
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
            content()
        }
    }

    private func cancel() {
        if isChanged { asksToDiscard = true } else { dismiss() }
    }

    /// The editor stays until the file is written.
    private func save() {
        isSaving = true
        problem = nil
        send(.saveBot(
            draft: draft.id.uuidString, project: draft.project, bot: draft.bot?.folder, mark: draft.bot?.mark,
            name: draft.name, body: draft.instructions, symbol: draft.symbol, agent: draft.agent
        ))
    }
}

/// Shows all files that a bot of the project gives the agent, before it does so for the first time.
struct BotAgreement: View {
    let sheet: BotSheet
    let project: String
    let send: (Action) -> Void
    @Environment(\.isAway) private var isAway
    @State private var textHeight: CGFloat = 0
    @State private var listHeight: CGFloat = 0

    var body: some View {
        let isToAsk = if case .agreeToAsk = sheet.purpose { true } else { false }
        let isAgain = sheet.purpose == .agreeAgain || sheet.purpose == .agreeToAsk(again: true)
        let isForSchedule = sheet.purpose == .agreeForSchedule
        let message = isForSchedule ? L10n.schedulesAgreeMessage(project: project)
            : isToAsk ? (isAgain ? L10n.errandAgreeAgainMessage(project: project) : L10n.errandAgreeMessage(project: project))
            : isAgain ? L10n.botsAgreeAgainMessage : L10n.botsAgreeMessage(project: project)
        VStack(alignment: .leading, spacing: Spacing.large) {
            HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
                Image(systemName: sheet.bot.symbol.name)
                    .foregroundStyle(ColorRole.secondaryText)
                    .accessibilityHidden(true)
                Text(isAgain ? L10n.botsAgreeAgainTitle(name: sheet.bot.name) : L10n.botsAgreeTitle(name: sheet.bot.name))
                    .fixedSize(horizontal: false, vertical: true)
            }
            .textRole(.heading, weight: .semibold)
            Text(message)
                .textRole(.body)
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: Spacing.small) {
                Text(verbatim: sheet.path)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(sheet.path)
                if sheet.files.count > 1 { files }
                content
            }
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.dialogCancel) { send(.closeBotSheet(sheet: sheet.id)) }
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
                // No key: agreeing by a stray Return would skip the reading.
                Button(isForSchedule ? L10n.schedulesAgreeButton : isToAsk ? L10n.errandAgreeButton : L10n.botsAgreeButton) { send(.agreeToBot(sheet: sheet.id)) }
                    .buttonStyle(.primary)
                    .disabled(isAway)
            }
            .controlSize(.large)
        }
        .padding(Spacing.section)
        .frame(width: editorWidth)
    }

    private var files: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(sheet.files.enumerated()), id: \.offset) { index, path in
                    FileRow(path: path, isShown: index == Int(sheet.shown)) {
                        send(.showBotFile(sheet: sheet.id, file: UInt32(index)))
                    }
                }
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { listHeight = $0 }
        }
        .focusSection()
        .frame(height: min(listHeight, fileListHeight))
        .accessibilityLabel(L10n.botsAgreeFiles)
    }

    private var content: some View {
        let isEmpty = sheet.text.isEmpty
        return ScrollView {
            Text(verbatim: isEmpty ? L10n.botsAgreeEmpty : sheet.text)
                .textRole(.body)
                .foregroundStyle(isEmpty ? ColorRole.secondaryText : ColorRole.text)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Spacing.medium)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { textHeight = $0 }
        }
        .id(sheet.shown)
        // The list of files stays in place while they are looked through.
        .frame(height: sheet.files.count > 1 ? agreeTextHeight : min(textHeight, agreeTextHeight))
        .overlay { RoundedRectangle.rounded(Radius.row).strokeBorder(Fill.border) }
    }
}

private struct FileRow: View {
    let path: String
    let isShown: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(verbatim: path)
                .codeText()
                .lineLimit(1)
                .truncationMode(.middle)
                .padding(.horizontal, Spacing.standard)
                .frame(maxWidth: .infinity, minHeight: Sizing.control, alignment: .leading)
                .background { if isShown { RoundedRectangle.rounded(Radius.row).fill(Fill.selected) } }
                .selectedEdge(in: RoundedRectangle.rounded(Radius.row), isShown: isShown)
                .contentShape(Rectangle())
        }
        .buttonStyle(.bare(radius: Radius.row, ring: .inside))
        .help(path)
        .accessibilityAddTraits(isShown ? .isSelected : [])
    }
}
