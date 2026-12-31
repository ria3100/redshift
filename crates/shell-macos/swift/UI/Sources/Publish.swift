// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let troubleWidth: CGFloat = 340

/// The pull request, the next step on the way to it, and the other steps in a menu.
struct PublishControls: View {
    let publish: PublishItem
    let session: String
    let send: (Action) -> Void

    var body: some View {
        HStack(spacing: Spacing.small) {
            if let trouble = publish.trouble { TroubleButton(trouble: trouble) { send(.checkGithub) } }
            if let pull = publish.pull { chip(pull) }
            if publish.pushing {
                ProgressView().controlSize(.small).accessibilityLabel(L10n.publishPushing).help(L10n.publishPushing)
            } else if let next = publish.steps.first {
                Button { take(next) } label: {
                    Text(next.step == .push ? L10n.publishPushCount(count: Int(publish.unpushed)) : title(next.step)).materialInk()
                }
                    .monospacedDigit()
                    .buttonStyle(.normal)
                    .disabled(!next.canTake)
                    .help(help(next.step))
            }
            if publish.steps.count > 1 {
                Menu {
                    ForEach(publish.steps, id: \.step) { item in
                        Button(title(item.step)) { take(item) }.disabled(!item.canTake)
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

    private func title(_ step: Step) -> String {
        switch step {
        case .commit: L10n.publishCommit
        case .push: L10n.publishPush
        case .resolveConflicts: L10n.publishConflicts
        case .fixChecks: L10n.publishFix
        case .createPull: L10n.publishCreate
        }
    }

    private func help(_ step: Step) -> String {
        switch step {
        case .commit: L10n.publishCommitHelp(count: Int(publish.uncommitted))
        case .push: L10n.publishPushHelp(count: Int(publish.unpushed))
        case .resolveConflicts: L10n.publishConflictsHelp
        case .fixChecks: L10n.publishFixHelp
        case .createPull: L10n.publishCreateHelp
        }
    }

    private func take(_ item: StepItem) { send(.takeStep(session: session, step: item.step)) }

    private func chip(_ pull: PullItem) -> some View {
        let state = state(pull)
        return Button { send(.openPull(session: session)) } label: {
            HStack(spacing: Spacing.small) {
                Image(systemName: state.symbol)
                    .symbolOnGlass(state.color)
                    .accessibilityHidden(true)
                Text(verbatim: "#\(pull.number)").monospacedDigit().materialInk()
            }
        }
        .buttonStyle(.normal)
        .help([pull.title, state.label].compactMap(\.self).joined(separator: "\n"))
        .accessibilityLabel([L10n.publishOpen, "#\(pull.number)", state.label].compactMap(\.self).joined(separator: ", "))
    }

    private func state(_ pull: PullItem) -> (symbol: String, color: Color?, label: String?) {
        switch pull.state {
        case .merged: return ("arrow.triangle.merge", nil, L10n.publishMerged)
        case .closed: return ("xmark", nil, L10n.publishClosed)
        case .open, .draft: break
        }
        if pull.conflicts { return ("exclamationmark.triangle.fill", ColorRole.danger, L10n.publishHasConflicts) }
        return switch pull.checks {
        case .failed: ("xmark.circle.fill", ColorRole.danger, L10n.publishChecksFailed)
        case .pending: ("clock", nil, L10n.publishChecksPending)
        case .held: ("pause.circle.fill", ColorRole.warning, L10n.publishChecksHeld)
        case .passed: ("checkmark.circle.fill", ColorRole.success, L10n.publishChecksPassed)
        case .none: ("arrow.triangle.pull", nil, pull.state == .draft ? L10n.publishDraft : nil)
        }
    }
}

extension GithubTrouble {
    var title: String {
        switch kind {
        case .missing: L10n.githubMissing
        case .signedOut: L10n.githubSignedOut
        case .noAnswer: L10n.githubNoAnswer
        }
    }
}

/// Stands where the pull request would, and tells what to do so that it shows.
private struct TroubleButton: View {
    let trouble: GithubTrouble
    let check: () -> Void
    @State private var isShown = false

    var body: some View {
        Button { isShown.toggle() } label: {
            HStack(spacing: Spacing.small) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .symbolOnGlass(ColorRole.warning)
                    .accessibilityHidden(true)
                Text(L10n.githubTrouble).materialInk()
            }
        }
        .buttonStyle(.normal)
        .help(trouble.title)
        .accessibilityLabel(trouble.title)
        .popover(isPresented: $isShown, arrowEdge: .bottom) { guide }
    }

    private var guide: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            VStack(alignment: .leading, spacing: Spacing.small) {
                Text(trouble.title).textRole(.body, weight: .semibold)
                if trouble.kind != .noAnswer { caption(L10n.githubNeeded) }
                if let said = trouble.said { caption(said).textSelection(.enabled) }
            }
            if !trouble.steps.isEmpty {
                SetupGuide(steps: trouble.steps, name: L10n.githubName, page: trouble.page)
            }
            Button(L10n.agentCheckAgain, action: check).buttonStyle(.normal)
        }
        .padding(Spacing.large)
        .frame(width: troubleWidth, alignment: .leading)
    }

    private func caption(_ text: String) -> some View {
        Text(verbatim: text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
    }
}
