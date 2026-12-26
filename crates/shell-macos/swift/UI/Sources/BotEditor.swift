// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let editorWidth: CGFloat = 420
private let agreeTextHeight: CGFloat = 260
private let projectFolder = ".agents/bots"
private let symbols = [
    "sparkles", "eyeglasses", "light.beacon.max", "hammer", "ladybug", "checklist",
    "doc.text", "shield", "wand.and.stars", "magnifyingglass", "shippingbox", "paintbrush",
]

extension BotSheet: Identifiable {}

/// A bot being made or changed; `bot` or `file` is the one it replaces.
struct BotDraft: Identifiable {
    let id = UUID()
    var bot: String?
    /// Of a bot of the project, with the mark of its content.
    var file: (name: String, mark: String)?
    /// Whose bot it is; `nil` for a bot of every project.
    var project: String?
    var name = ""
    var description = ""
    var instructions = ""
    var symbol = symbols[0]
    var tint = BotTint.blue

    init() {}

    init(_ item: BotItem) {
        bot = item.id
        name = item.name
        instructions = item.instructions
        symbol = item.symbol
        tint = item.tint
    }

    init(_ sheet: BotSheet) {
        self.init(sheet.bot)
        bot = nil
        file = (sheet.file, sheet.mark)
        project = sheet.project
        description = sheet.description
    }

    var isNew: Bool { bot == nil && file == nil }
}

struct BotEditor: View {
    @State var draft: BotDraft
    let model: SidebarModel
    let send: (Action) -> Void
    @State private var isSaving = false
    @State private var problem: String?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            Text(draft.isNew ? L10n.botsEditorNew : L10n.botsEditorEdit)
                .textRole(.heading, weight: .semibold)
            part(L10n.botsEditorName) {
                InputField(L10n.botsEditorName, text: $draft.name)
            }
            if draft.isNew, let project = model.project { scope(project) }
            if draft.project != nil {
                part(L10n.botsDescription) {
                    InputField(L10n.botsDescription, text: $draft.description)
                }
            }
            part(L10n.botsEditorInstructions) {
                TextArea(L10n.botsEditorInstructions, text: $draft.instructions, placeholder: L10n.botsEditorInstructionsPlaceholder)
            }
            part(L10n.botsEditorSymbol) {
                HStack(spacing: Spacing.small) {
                    ForEach(symbols, id: \.self) { symbol in
                        IconButton(symbol, symbol: symbol, isOn: draft.symbol == symbol, size: .toolbar) { draft.symbol = symbol }
                    }
                }
            }
            Picker(L10n.botsEditorColor, selection: $draft.tint) {
                ForEach(BotTint.all, id: \.self) { Text($0.name).tag($0) }
            }
            .pickerStyle(.segmented)
            if let problem {
                Label(problem, systemImage: "exclamationmark.triangle")
                    .textRole(.body)
                    .foregroundStyle(ColorRole.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.dialogCancel) { dismiss() }
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
                Button(L10n.botsEditorSave, action: save)
                    .buttonStyle(.primary)
                    .keyboardShortcut(.defaultAction)
                    .disabled(isSaving || draft.name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            .controlSize(.large)
        }
        .padding(Spacing.section)
        .frame(width: editorWidth)
        .onChange(of: model.snapshot.botSaved) { _, saved in
            guard let saved, saved.draft == draft.id.uuidString else { return }
            isSaving = false
            problem = saved.problem
            if saved.problem == nil { dismiss() }
        }
    }

    private func scope(_ project: ProjectItem) -> some View {
        part(L10n.botsScope) {
            Picker(L10n.botsScope, selection: $draft.project) {
                Text(L10n.botsScopeAll).tag(String?.none)
                Text(L10n.botsScopeProject).tag(String?.some(project.id))
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            if draft.project != nil {
                Text(L10n.botsScopeNote(folder: projectFolder, project: project.name))
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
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

    /// The editor of a project's bot stays until the file is written.
    private func save() {
        if let project = draft.project {
            isSaving = true
            problem = nil
            send(.saveProjectBot(
                draft: draft.id.uuidString, project: project, file: draft.file?.name, mark: draft.file?.mark,
                name: draft.name, description: draft.description, instructions: draft.instructions,
                symbol: draft.symbol, tint: draft.tint
            ))
            return
        }
        send(.saveBot(id: draft.bot, name: draft.name, instructions: draft.instructions, symbol: draft.symbol, tint: draft.tint))
        dismiss()
    }
}

/// Shows all that a bot of the project tells the agent, before it does so for the first time.
struct BotAgreement: View {
    let sheet: BotSheet
    let project: String
    let send: (Action) -> Void
    @State private var textHeight: CGFloat = 0

    var body: some View {
        let isAgain = sheet.purpose == .agreeAgain
        VStack(alignment: .leading, spacing: Spacing.large) {
            HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
                Image(systemName: sheet.bot.symbol)
                    .foregroundStyle(sheet.bot.tint.color)
                    .accessibilityHidden(true)
                Text(isAgain ? L10n.botsAgreeAgainTitle(name: sheet.bot.name) : L10n.botsAgreeTitle(name: sheet.bot.name))
                    .fixedSize(horizontal: false, vertical: true)
            }
            .textRole(.heading, weight: .semibold)
            Text(isAgain ? L10n.botsAgreeAgainMessage : L10n.botsAgreeMessage(project: project))
                .textRole(.body)
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: Spacing.small) {
                Text(verbatim: sheet.path)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(sheet.path)
                instructions
            }
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.dialogCancel) { send(.closeBotSheet(sheet: sheet.id)) }
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
                // No key: agreeing by a stray Return would skip the reading.
                Button(L10n.botsAgreeButton) { send(.agreeToBot(sheet: sheet.id)) }
                    .buttonStyle(.primary)
            }
            .controlSize(.large)
        }
        .padding(Spacing.section)
        .frame(width: editorWidth)
    }

    private var instructions: some View {
        let isEmpty = sheet.bot.instructions.isEmpty
        return ScrollView {
            Text(verbatim: isEmpty ? L10n.botsAgreeEmpty : sheet.bot.instructions)
                .textRole(.body)
                .foregroundStyle(isEmpty ? ColorRole.secondaryText : ColorRole.text)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Spacing.medium)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { textHeight = $0 }
        }
        .frame(height: min(textHeight, agreeTextHeight))
        .overlay { RoundedRectangle.rounded(Radius.row).strokeBorder(Fill.border) }
    }
}
