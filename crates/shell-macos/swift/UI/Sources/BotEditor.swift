// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let editorWidth: CGFloat = 420
private let symbols = [
    "sparkles", "eyeglasses", "light.beacon.max", "hammer", "ladybug", "checklist",
    "doc.text", "shield", "wand.and.stars", "magnifyingglass", "shippingbox", "paintbrush",
]

/// A bot being made or changed; `bot` is the one it replaces.
struct BotDraft: Identifiable {
    let id = UUID()
    var bot: String?
    var name = ""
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
}

struct BotEditor: View {
    @State var draft: BotDraft
    let send: (Action) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            Text(draft.bot == nil ? L10n.botsEditorNew : L10n.botsEditorEdit)
                .textRole(.heading, weight: .semibold)
            part(L10n.botsEditorName) {
                InputField(L10n.botsEditorName, text: $draft.name)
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
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.dialogCancel) { dismiss() }
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
                Button(L10n.botsEditorSave, action: save)
                    .buttonStyle(.primary)
                    .keyboardShortcut(.defaultAction)
                    .disabled(draft.name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            .controlSize(.large)
        }
        .padding(Spacing.section)
        .frame(width: editorWidth)
    }

    private func part(_ title: String, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            Text(title)
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
            content()
        }
    }

    private func save() {
        send(.saveBot(id: draft.bot, name: draft.name, instructions: draft.instructions, symbol: draft.symbol, tint: draft.tint))
        dismiss()
    }
}
