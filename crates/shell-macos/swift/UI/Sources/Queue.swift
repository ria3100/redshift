// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// Rows shown before the list scrolls.
private let maxRows = 4

/// The messages that wait until the agent is done, in the order they will be sent.
struct QueueList: View {
    let items: [QueuedItem]
    let state: QueueState
    let canSend: Bool
    /// Sending one now denies approvals.
    let denies: Bool
    let sendNow: (QueuedItem) -> Void
    let edit: (QueuedItem) -> Void
    let remove: (QueuedItem) -> Void
    let resume: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: resumeTitle == nil ? "clock" : "pause.circle")
                    .frame(width: Sizing.icon)
                    .accessibilityHidden(true)
                Text(waitsFor)
                Spacer(minLength: 0)
                if let resumeTitle {
                    Button(resumeTitle, action: resume).buttonStyle(.normal)
                }
            }
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(items, id: \.id) { row($0) }
                }
            }
            .focusSection()
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: CGFloat(min(items.count, maxRows)) * Sizing.row)
        }
        .accessibilityElement(children: .contain)
    }

    private var waitsFor: String {
        switch state {
        case .goes: L10n.queueWaiting
        case .onHold, .atLimit: L10n.queueOnHold
        case .afterReset: L10n.queueAfterReset
        case .lost: L10n.queueLost
        }
    }

    private var resumeTitle: String? {
        switch state {
        case .onHold: L10n.queueResume
        case .atLimit: L10n.limitBook
        case .goes, .afterReset, .lost: nil
        }
    }

    private func row(_ item: QueuedItem) -> some View {
        HStack(spacing: Spacing.small) {
            Text(title(item))
                .textRole(.body)
                .lineLimit(1)
                .truncationMode(.tail)
                .help(([item.text] + item.files).filter { !$0.isEmpty }.joined(separator: "\n"))
            if !item.files.isEmpty {
                Image(systemName: "paperclip")
                    .foregroundStyle(ColorRole.secondaryText)
                    .accessibilityLabel(item.files.joined(separator: ", "))
            }
            Spacer(minLength: Spacing.standard)
            if state != .lost {
                let label = denies ? L10n.chatSendDeny : L10n.queueSendNow
                IconButton(label, symbol: "arrow.up", tooltip: !denies && item.id == items.first?.id ? Shortcut.sendNextQueued.after(label) : nil) { sendNow(item) }.disabled(!canSend)
            }
            IconButton(L10n.queueEdit, symbol: "pencil", tooltip: item.id == items.last?.id ? Shortcut.editLastQueued.after(L10n.queueEdit) : nil) { edit(item) }
            IconButton(L10n.queueRemove, symbol: "xmark") { remove(item) }
        }
        .frame(height: Sizing.row)
    }

    private func title(_ item: QueuedItem) -> String {
        let line = item.text.split(whereSeparator: \.isNewline).first.map(String.init)
        return line ?? item.files.joined(separator: ", ")
    }
}

/// Messages that were sent and wait for their attachments.
struct HeldList: View {
    let items: [HeldItem]
    let takeBack: (HeldItem) -> Void

    var body: some View {
        VStack(spacing: 0) {
            ForEach(items, id: \.id) { row($0) }
        }
        .accessibilityElement(children: .contain)
    }

    private func row(_ item: HeldItem) -> some View {
        HStack(spacing: Spacing.standard) {
            ProgressView().controlSize(.mini).frame(width: Sizing.icon).accessibilityHidden(true)
            Text(L10n.attachWaiting)
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
                .fixedSize()
            Text(item.text.split(whereSeparator: \.isNewline).first.map(String.init) ?? "")
                .textRole(.body)
                .lineLimit(1)
                .truncationMode(.tail)
                .help(item.text)
            Spacer(minLength: 0)
            IconButton(L10n.attachTakeBack, symbol: "xmark") { takeBack(item) }
        }
        .frame(height: Sizing.row)
    }
}
