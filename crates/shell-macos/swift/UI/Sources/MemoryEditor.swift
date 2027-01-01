// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let editorWidth: CGFloat = 520

extension MemorySheet: Identifiable {}

/// What a bot remembers, as text to edit: a page of notes, and one for each topic.
struct MemoryEditor: View {
    let sheet: MemorySheet
    let send: (Action) -> Void
    @State private var texts: [String: String] = [:]
    @State private var shown: String?
    /// The user is asked whether what they changed is to go.
    @State private var asksToDiscard = false
    @Environment(\.isAway) private var isAway
    @Environment(\.sheetMachine) private var machine

    private var isChanged: Bool {
        sheet.pages.contains { page in texts[page.file].map { $0 != page.text } ?? false }
    }

    private func close() { send(.closeMemory(sheet: sheet.id)) }

    var body: some View {
        let page = sheet.pages.first { $0.file == shown } ?? sheet.pages[0]
        let isTopic = page.file != sheet.pages[0].file
        let text = Binding { texts[page.file] ?? page.text } set: { texts[page.file] = $0 }
        VStack(alignment: .leading, spacing: Spacing.large) {
            Text(L10n.memoryTitle(name: sheet.bot.name))
                .textRole(.heading, weight: .semibold)
                .fixedSize(horizontal: false, vertical: true)
            Text(machine.map { L10n.memoryMessageElsewhere(machine: $0, path: sheet.path) } ?? L10n.memoryMessage(path: sheet.path))
                .textRole(.body)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if sheet.pages.count > 1 {
                HStack(spacing: Spacing.standard) {
                    Picker(L10n.memoryPage, selection: Binding { page.file } set: { shown = $0 }) {
                        ForEach(sheet.pages, id: \.file) { page in
                            Text(verbatim: page.file == sheet.pages[0].file ? L10n.memoryNotes : page.file).tag(page.file)
                        }
                    }
                    if isTopic, !text.wrappedValue.isEmpty {
                        Button(L10n.memoryRemove) { texts[page.file] = "" }.buttonStyle(.normal)
                    }
                }
            }
            if isTopic, text.wrappedValue.isEmpty {
                HStack(spacing: Spacing.standard) {
                    Text(L10n.memoryRemoved)
                        .textRole(.body)
                        .foregroundStyle(ColorRole.secondaryText)
                    Button(L10n.memoryRestore) { texts[page.file] = nil }.buttonStyle(.normal)
                }
            } else {
                TextArea(L10n.memoryNotes, text: text, placeholder: L10n.memoryPlaceholder, height: .page)
                    .id(page.file)
            }
            if let problem = sheet.problem {
                Label(problem, systemImage: "exclamationmark.triangle")
                    .textRole(.body)
                    .foregroundStyle(ColorRole.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.dialogCancel) { if isChanged { asksToDiscard = true } else { close() } }
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
                Button(L10n.botsEditorSave) {
                    send(.saveMemory(sheet: sheet.id, pages: texts.map { MemoryPage(file: $0.key, text: $0.value) }))
                }
                .buttonStyle(.primary)
                .keyboardShortcut(.defaultAction)
                .disabled(isAway)
            }
            .controlSize(.large)
        }
        .holdsText(isChanged)
        .asksToDiscard(isPresented: $asksToDiscard, discard: close)
        .padding(Spacing.section)
        .frame(width: editorWidth)
    }
}
