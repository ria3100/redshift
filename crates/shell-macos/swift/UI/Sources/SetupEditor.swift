// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let editorWidth: CGFloat = 480

/// A project's setup command being changed.
struct SetupDraft: Identifiable {
    let id: String
    let name: String
    var command: String

    init(_ project: ProjectItem) {
        id = project.id
        name = project.name
        command = project.setup
    }
}

struct SetupEditor: View {
    @State var draft: SetupDraft
    let send: (Action) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            Text(L10n.setupTitle(project: draft.name))
                .textRole(.heading, weight: .semibold)
            Text(L10n.setupMessage)
                .textRole(.body)
                .foregroundStyle(ColorRole.secondaryText)
                .fixedSize(horizontal: false, vertical: true)
            TextArea(L10n.setupCommand, text: $draft.command, placeholder: L10n.setupPlaceholder)
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.dialogCancel) { dismiss() }
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
                Button(L10n.botsEditorSave) {
                    send(.setSetup(project: draft.id, command: draft.command))
                    dismiss()
                }
                .buttonStyle(.primary)
                .keyboardShortcut(.defaultAction)
            }
            .controlSize(.large)
        }
        .padding(Spacing.section)
        .frame(width: editorWidth)
    }
}
