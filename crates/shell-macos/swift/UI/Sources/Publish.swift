// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// The pull request, the next step on the way to it, and the other steps in a menu.
struct PublishControls: View {
    let publish: PublishItem
    let session: String
    /// The agent works, so nothing can be asked of it now.
    let works: Bool
    let send: (Action) -> Void

    private enum Step: Hashable {
        case commit, push, conflicts, fix, create
    }

    var body: some View {
        HStack(spacing: Spacing.small) {
            if let pull = publish.pull { chip(pull) }
            if publish.pushing {
                ProgressView().controlSize(.small).accessibilityLabel(L10n.publishPushing).help(L10n.publishPushing)
            } else if let next = steps.first {
                Button { perform(next) } label: {
                    Text(next == .push ? L10n.publishPushCount(count: Int(publish.unpushed)) : title(next)).materialInk()
                }
                    .monospacedDigit()
                    .buttonStyle(.normal)
                    .disabled(!isAvailable(next))
                    .help(help(next))
            }
            if steps.count > 1 {
                Menu {
                    ForEach(steps, id: \.self) { step in
                        Button(title(step)) { perform(step) }.disabled(!isAvailable(step))
                    }
                } label: {
                    Image(systemName: "chevron.down").textRole(.caption).padding(Spacing.small)
                }
                .menuStyle(.bare(ring: .around))
                .menuIndicator(.hidden)
                .fixedSize()
                .materialInk()
                .accessibilityLabel(L10n.publishMore)
                .help(L10n.publishMore)
            }
        }
        .fixedSize()
    }

    /// The steps that make sense now, the next one first.
    private var steps: [Step] {
        let pull = publish.pull.flatMap { $0.state == .open || $0.state == .draft ? $0 : nil }
        var steps: [Step] = []
        if publish.uncommitted > 0 { steps.append(.commit) }
        // Without a pull request, creating one pushes too.
        if publish.canPush, pull != nil || !publish.canCreatePull { steps.append(.push) }
        if let pull {
            if pull.conflicts { steps.append(.conflicts) }
            if pull.checks == .failed { steps.append(.fix) }
        }
        if publish.canCreatePull { steps.append(.create) }
        if publish.canPush, !steps.contains(.push) { steps.append(.push) }
        return steps
    }

    private func isAvailable(_ step: Step) -> Bool {
        step == .push ? !publish.pushing : !works
    }

    private func title(_ step: Step) -> String {
        switch step {
        case .commit: L10n.publishCommit
        case .push: L10n.publishPush
        case .conflicts: L10n.publishConflicts
        case .fix: L10n.publishFix
        case .create: L10n.publishCreate
        }
    }

    private func help(_ step: Step) -> String {
        switch step {
        case .commit: L10n.publishCommitHelp(count: Int(publish.uncommitted))
        case .push: L10n.publishPushHelp(count: Int(publish.unpushed))
        case .conflicts: L10n.publishConflictsHelp
        case .fix: L10n.publishFixHelp
        case .create: L10n.publishCreateHelp
        }
    }

    private func perform(_ step: Step) {
        switch step {
        case .commit: send(.commit(session: session))
        case .push: send(.push(session: session))
        case .conflicts: send(.resolveConflicts(session: session))
        case .fix: send(.fixChecks(session: session))
        case .create: send(.createPull(session: session))
        }
    }

    private func chip(_ pull: PullItem) -> some View {
        let state = state(pull)
        return Button { send(.openPull(session: session)) } label: {
            HStack(spacing: Spacing.small) {
                Image(systemName: state.symbol)
                    .foregroundStyle(state.color)
                    .materialInk(if: state.color == ColorRole.secondaryTextOnGlass)
                    .accessibilityHidden(true)
                Text(verbatim: "#\(pull.number)").monospacedDigit().materialInk()
            }
        }
        .buttonStyle(.normal)
        .help([pull.title, state.label].compactMap(\.self).joined(separator: "\n"))
        .accessibilityLabel([L10n.publishOpen, "#\(pull.number)", state.label].compactMap(\.self).joined(separator: ", "))
    }

    private func state(_ pull: PullItem) -> (symbol: String, color: Color, label: String?) {
        switch pull.state {
        case .merged: return ("arrow.triangle.merge", ColorRole.secondaryTextOnGlass, L10n.publishMerged)
        case .closed: return ("xmark", ColorRole.secondaryTextOnGlass, L10n.publishClosed)
        case .open, .draft: break
        }
        if pull.conflicts { return ("exclamationmark.triangle.fill", ColorRole.danger, L10n.publishHasConflicts) }
        return switch pull.checks {
        case .failed: ("xmark.circle.fill", ColorRole.danger, L10n.publishChecksFailed)
        case .pending: ("clock", ColorRole.secondaryTextOnGlass, L10n.publishChecksPending)
        case .passed: ("checkmark.circle.fill", ColorRole.success, L10n.publishChecksPassed)
        case .none: ("arrow.triangle.pull", ColorRole.secondaryTextOnGlass, pull.state == .draft ? L10n.publishDraft : nil)
        }
    }
}
