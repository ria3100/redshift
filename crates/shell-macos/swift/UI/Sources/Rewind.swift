// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// Files shown before the list scrolls.
private let maxFiles = 6

/// What starting over from a message, or undoing that, takes back. The user sees it before
/// anything happens.
struct RedoPanel: View {
    let redo: RedoItem
    let session: String
    /// Operations that end before files are taken back.
    let stops: [String]
    let send: (Action) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Spacing.standard) {
                    heading
                    if redo.canFiles { scope }
                    buttons
                }
                VStack(alignment: .leading, spacing: Spacing.standard) {
                    HStack(spacing: Spacing.standard) {
                        heading
                        buttons
                    }
                    if redo.canFiles { scope }
                }
            }
            .disabled(redo.state == .runs)
            if let problem = redo.problem {
                Caution(text: problem)
            }
            if redo.files { files }
            if redo.files, !stops.isEmpty, redo.state != .blocked {
                Label(L10n.rewindStopsOperations(names: stops.joined(separator: ", ")), systemImage: "terminal")
                    .textRole(.body)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if redo.state != .blocked { caption(limits) }
        }
        .accessibilityElement(children: .contain)
    }

    private var heading: some View {
        HStack(spacing: Spacing.standard) {
            Image(systemName: "arrow.uturn.backward")
                .frame(width: Sizing.icon)
                .accessibilityHidden(true)
            Text(redo.undoes ? L10n.rewindUndoTitle : L10n.rewindTitle)
                .textRole(.body, weight: .semibold)
                .lineLimit(1)
            Spacer(minLength: 0)
        }
    }

    private var buttons: some View {
        HStack(spacing: Spacing.standard) {
            Button(L10n.rewindCancel) { send(.cancelRedo(session: session)) }
                .buttonStyle(.normal)
            if redo.undoes {
                Button(L10n.rewindUndo) { send(.undo(session: session)) }
                    .buttonStyle(.primary)
                    .disabled(!redo.isReady)
            }
        }
        .fixedSize()
    }

    private var limits: String {
        if redo.files { return redo.undoes ? L10n.rewindUndoLimits : L10n.rewindLimits }
        return redo.canFiles ? L10n.rewindLimitsTalk : L10n.rewindFolderOnly
    }

    private var scope: some View {
        Picker(L10n.rewindScope, selection: Binding(get: { redo.files }, set: { send(.setRedoFiles(session: session, on: $0)) })) {
            Text(L10n.rewindWithFiles).tag(true)
            Text(L10n.rewindTalkOnly).tag(false)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .fixedSize()
    }

    @ViewBuilder
    private var files: some View {
        switch redo.state {
        case .looking: progress(L10n.rewindLooking)
        case .runs: progress(L10n.rewindRuns)
        case .stopsFirst: caption(redo.undoes ? L10n.rewindUndoStopsFirst : L10n.rewindStopsFirst)
        case .blocked: EmptyView()
        case .ready:
            VStack(alignment: .leading, spacing: Spacing.small) {
                Text(filesText).textRole(.body)
                if !redo.changed.isEmpty {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 0) {
                            ForEach(redo.changed, id: \.path) { RedoFileRow(file: $0) }
                            if Int(redo.count) > redo.changed.count {
                                caption(L10n.rewindFilesMore(count: Int(redo.count) - redo.changed.count))
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                    .frame(height: CGFloat(min(redo.changed.count, maxFiles)) * Sizing.row)
                }
                if redo.kept > 0 {
                    Text(L10n.rewindKept(count: Int(redo.kept))).textRole(.body).fixedSize(horizontal: false, vertical: true)
                }
                if let commits = redo.commits {
                    Text(commits).textRole(.body).fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private var filesText: String {
        redo.removed > 0
            ? L10n.rewindFilesRemoved(count: Int(redo.count), removed: Int(redo.removed))
            : L10n.rewindFiles(count: Int(redo.count))
    }

    private func progress(_ text: String) -> some View {
        HStack(spacing: Spacing.standard) {
            ProgressView().controlSize(.mini).accessibilityHidden(true)
            caption(text)
        }
    }

    private func caption(_ text: String) -> some View {
        Text(text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
    }
}

private struct RedoFileRow: View {
    let file: RedoFile

    var body: some View {
        HStack(spacing: Spacing.standard) {
            Image(systemName: symbol)
                .foregroundStyle(color)
                .frame(width: Sizing.icon)
                .accessibilityHidden(true)
            Text(verbatim: file.path)
                .codeText()
                .lineLimit(1)
                .truncationMode(.middle)
                .help(file.path)
            Spacer(minLength: Spacing.standard)
            Text(label)
                .foregroundStyle(ColorRole.secondaryText)
                .fixedSize()
        }
        .textRole(.caption)
        .frame(height: Sizing.row)
        .accessibilityElement(children: .combine)
    }

    private var symbol: String {
        switch file.change {
        case .added: "plus"
        case .deleted: "minus"
        case .modified, .renamed: "pencil"
        }
    }

    private var color: Color {
        switch file.change {
        case .added: ColorRole.success
        case .deleted: ColorRole.danger
        case .modified, .renamed: ColorRole.secondaryText
        }
    }

    private var label: String {
        switch file.change {
        case .added: L10n.rewindFileBack
        case .deleted: L10n.rewindFileGone
        case .modified, .renamed: L10n.rewindFileChanged
        }
    }
}

private struct Caution: View {
    let text: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(ColorRole.warning)
                .frame(width: Sizing.icon)
                .accessibilityHidden(true)
            Text(text)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .textRole(.body)
    }
}

extension RedoItem {
    /// It can be done, if only to stop the agent and see what changes.
    var isReady: Bool { state == .ready || state == .stopsFirst }
}

/// Says that files were left in between, until the user decides.
struct UnfinishedNote: View {
    let unfinished: Unfinished
    let session: String
    let send: (Action) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            Caution(text: unfinished.text)
            HStack(spacing: Spacing.standard) {
                if unfinished.canUndo {
                    Button(L10n.rewindUnfinishedUndo) { send(.beginUndo(session: session)) }.buttonStyle(.primary)
                }
                Button(L10n.rewindUnfinishedKeep) { send(.keepUnfinished(session: session)) }.buttonStyle(.normal)
            }
        }
        .padding(Spacing.medium)
        .frame(maxWidth: .infinity, alignment: .leading)
        .surface(.card, in: RoundedRectangle.rounded(Radius.floating))
    }
}
