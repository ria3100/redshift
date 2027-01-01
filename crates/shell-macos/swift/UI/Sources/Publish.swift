// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let troubleWidth: CGFloat = 340

/// The pull request, one button that goes as far as it can, and a menu with each step.
struct PublishControls: View {
    let publish: PublishItem
    let showsPull: Bool
    let session: String
    /// Without it, the button is only a symbol.
    let hasRoom: Bool
    let send: (Action) -> Void

    var body: some View {
        HStack(spacing: Spacing.small) {
            if let trouble = publish.trouble { TroubleButton(trouble: trouble) { send(.checkGithub) } }
            if let pull = publish.pull { chip(pull) }
            if publish.pushing {
                ProgressView().controlSize(.small).accessibilityLabel(L10n.publishPushing).help(L10n.publishPushing)
            } else if let next = publish.next {
                main(next)
            }
            if !publish.steps.isEmpty {
                Menu {
                    ForEach(publish.steps, id: \.step) { item in
                        Button { take(item) } label: {
                            Text(item.step.title)
                            if let obstacle = item.obstacle { Text(obstacle.reason) }
                        }
                        .disabled(item.obstacle != nil)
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

    private func main(_ next: StepItem) -> some View {
        let label = next.step == .push ? L10n.publishPushCount(count: Int(publish.unpushed)) : next.step.title
        let about = next.obstacle.map(\.reason) ?? help(next.step)
        return Button { take(next) } label: {
            if hasRoom {
                Text(label).materialInk()
            } else {
                Image(systemName: symbol(next.step)).materialInk()
            }
        }
        .monospacedDigit()
        .buttonStyle(.normal)
        .disabled(next.obstacle != nil)
        .help(hasRoom ? about : label + "\n" + about)
        .accessibilityLabel(label)
    }

    private func symbol(_ step: Step) -> String {
        switch step {
        case .commit: "checkmark.circle"
        case .commitAndPush, .push: "icloud.and.arrow.up"
        case .commitAndCreatePull, .pushAndCreatePull, .createPull: "arrow.triangle.pull"
        case .resolveConflicts, .updateBranch: "arrow.triangle.merge"
        case .fixChecks: "wrench.adjustable"
        }
    }

    private func help(_ step: Step) -> String {
        switch step {
        case .commit: L10n.publishCommitHelp(count: Int(publish.uncommitted))
        case .commitAndPush: L10n.publishCommitPushHelp
        case .commitAndCreatePull: L10n.publishCreateHelp
        case .push: L10n.publishPushHelp(count: Int(publish.unpushed))
        case .resolveConflicts: L10n.publishConflictsHelp
        case .updateBranch: L10n.publishUpdateHelp
        case .fixChecks: L10n.publishFixHelp
        case .pushAndCreatePull, .createPull: L10n.publishPushCreateHelp
        }
    }

    private func take(_ item: StepItem) { send(.takeStep(session: session, step: item.step)) }

    private func chip(_ pull: PullItem) -> some View {
        let state = state(pull)
        return Button { send(.togglePull) } label: {
            HStack(spacing: Spacing.small) {
                Image(systemName: state.symbol)
                    .symbolOnGlass(pull.meaning.color?.mark)
                    .accessibilityHidden(true)
                Text(verbatim: "#\(pull.number)").monospacedDigit().materialInk()
            }
        }
        .buttonStyle(.normal)
        .accessibilityAddTraits(showsPull ? .isSelected : [])
        .help([pull.title, state.label].compactMap(\.self).joined(separator: "\n"))
        .accessibilityLabel([L10n.pullToggle, "#\(pull.number)", state.label].compactMap(\.self).joined(separator: ", "))
    }

    private func state(_ pull: PullItem) -> (symbol: String, label: String?) {
        switch pull.state {
        case .merged: return ("arrow.triangle.merge", L10n.publishMerged)
        case .closed: return ("xmark", L10n.publishClosed)
        case .open, .draft: break
        }
        if pull.conflicts { return ("exclamationmark.triangle.fill", L10n.publishHasConflicts) }
        if let look = pull.checks.look { return look }
        return ("arrow.triangle.pull", pull.state == .draft ? L10n.publishDraft : nil)
    }
}

extension ChecksState {
    /// `nil` without checks.
    var look: (symbol: String, label: String)? {
        switch self {
        case .failed: ("xmark.circle.fill", L10n.publishChecksFailed)
        case .pending: ("clock", L10n.publishChecksPending)
        case .held: ("pause.circle.fill", L10n.publishChecksHeld)
        case .passed: ("checkmark.circle.fill", L10n.publishChecksPassed)
        case .none: nil
        }
    }
}

extension StepObstacle {
    var reason: String {
        switch self {
        case .noChanges: L10n.publishNoChanges
        case .nowhere: L10n.publishNowhere
        case .noAccess: L10n.publishNoAccess
        case .nothingToPush: L10n.publishNothingToPush
        case .noCommits: L10n.publishNoCommits
        case .mainBranch: L10n.publishMainBranch
        case .hasPull: L10n.publishHasPull
        case .unknown: L10n.publishUnknown
        case .pushing: L10n.publishPushing
        case .working: L10n.publishWorking
        case .queued: L10n.publishQueued
        case .closed: L10n.publishUnheard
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
            TroubleGuide(trouble: trouble)
            Button(L10n.agentCheckAgain, action: check).buttonStyle(.normal)
        }
        .padding(Spacing.large)
        .frame(width: troubleWidth, alignment: .leading)
    }
}

/// What keeps GitHub from answering, and what to do about it.
struct TroubleGuide: View {
    let trouble: GithubTrouble

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            VStack(alignment: .leading, spacing: Spacing.small) {
                Text(trouble.title).textRole(.body, weight: .semibold)
                if trouble.kind != .noAnswer { caption(L10n.githubNeeded) }
                if let said = trouble.said { caption(said).textSelection(.enabled) }
            }
            if !trouble.steps.isEmpty {
                SetupGuide(steps: trouble.steps, name: L10n.githubName, page: trouble.page)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func caption(_ text: String) -> some View {
        Text(verbatim: text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
    }
}

extension Step {
    var title: String {
        switch self {
        case .commit: L10n.publishCommit
        case .commitAndPush: L10n.publishCommitPush
        case .commitAndCreatePull: L10n.publishCommitCreate
        case .push: L10n.publishPush
        case .pushAndCreatePull: L10n.publishPushCreate
        case .resolveConflicts: L10n.publishConflicts
        case .updateBranch: L10n.publishUpdate
        case .fixChecks: L10n.publishFix
        case .createPull: L10n.publishCreate
        }
    }
}
