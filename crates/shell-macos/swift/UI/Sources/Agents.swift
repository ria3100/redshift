// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import SwiftUI

private let spinnerSide: CGFloat = 12
private let guideWidth: CGFloat = 460

extension AgentItem {
    /// It cannot be used before the user did something.
    var needsSetup: Bool {
        switch state {
        case .missing, .tooOld, .signedOut: true
        case .unknown, .usable, .unclear: false
        }
    }

    var stateText: String {
        switch state {
        case .unknown: L10n.agentStateUnknown
        case .usable: L10n.agentStateUsable
        case .missing: L10n.agentStateMissing
        case .tooOld: L10n.agentStateTooOld(needed: needed ?? "")
        case .signedOut: L10n.agentStateSignedOut
        case .unclear: L10n.agentStateUnclear
        }
    }

    fileprivate var symbol: String {
        switch state {
        case .unknown: "ellipsis.circle"
        case .usable: "checkmark.circle.fill"
        case .missing, .tooOld, .signedOut: "exclamationmark.triangle.fill"
        case .unclear: "questionmark.circle"
        }
    }

    fileprivate var color: Color {
        switch state {
        case .unknown, .unclear: ColorRole.secondaryText
        case .usable: ColorRole.success
        case .missing, .tooOld, .signedOut: ColorRole.warning
        }
    }
}

/// An agent with its state, and the commands that make it usable.
struct AgentRow: View {
    let agent: AgentItem
    /// The commands show without being asked for.
    let opens: Bool
    let send: (Action) -> Void
    /// What the user chose, in place of `opens`.
    @State private var isOpen: Bool?

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: agent.symbol)
                    .foregroundStyle(agent.color)
                    .frame(width: Sizing.icon)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: Spacing.tight) {
                    HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
                        Text(agent.name).textRole(.body).foregroundStyle(ColorRole.text)
                        if let version = agent.version {
                            Text(verbatim: version).textRole(.caption).foregroundStyle(ColorRole.secondaryText).lineLimit(1)
                        }
                    }
                    Text(agent.stateText).textRole(.caption).foregroundStyle(ColorRole.secondaryText)
                }
                .accessibilityElement(children: .combine)
                Spacer(minLength: 0)
                if agent.isChecked {
                    ProgressView().controlSize(.small).frame(width: spinnerSide, height: spinnerSide)
                        .accessibilityLabel(L10n.agentStateUnknown)
                        .frame(width: Sizing.iconButton, height: Sizing.iconButton)
                } else {
                    IconButton(L10n.agentCheckAgainNamed(agent: agent.name), symbol: "arrow.clockwise", tooltip: L10n.agentCheckAgain) {
                        send(.checkAgent(agent: agent.id))
                    }
                }
            }
            if agent.state == .unclear {
                VStack(alignment: .leading, spacing: Spacing.small) {
                    Text(L10n.agentSetupUnclear).textRole(.caption).foregroundStyle(ColorRole.secondaryText)
                    page
                }
                .padding(.leading, textInset)
            } else if !agent.steps.isEmpty {
                DisclosureGroup(isExpanded: Binding(get: { isOpen ?? opens }, set: { isOpen = $0 })) {
                    steps.padding(.top, Spacing.standard)
                } label: {
                    Text(L10n.agentSetupShow).textRole(.caption).foregroundStyle(ColorRole.secondaryText)
                        .accessibilityLabel(L10n.agentSetupShowNamed(agent: agent.name))
                }
                .padding(.leading, textInset)
            }
        }
        .padding(.vertical, Spacing.medium)
        .padding(.horizontal, Spacing.formInset)
        .frame(maxWidth: .infinity, alignment: .leading)
        .onChange(of: opens) { isOpen = nil }
    }

    private var textInset: CGFloat { Sizing.icon + Spacing.standard }

    private var steps: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            ForEach(agent.steps, id: \.self) { step in
                VStack(alignment: .leading, spacing: Spacing.small) {
                    Text(step.kind.title).textRole(.caption, weight: .semibold).foregroundStyle(ColorRole.text)
                    CommandLine(command: step.command)
                }
            }
            Text(L10n.agentSetupHint).textRole(.caption).foregroundStyle(ColorRole.secondaryText)
            page
        }
    }

    @ViewBuilder
    private var page: some View {
        if let url = URL(string: agent.page) {
            Link(L10n.agentSetupPage(agent: agent.name), destination: url)
                .textRole(.caption)
                .help(agent.page)
        }
    }
}

extension SetupKind {
    fileprivate var title: String {
        switch self {
        case .install: L10n.agentSetupInstall
        case .update: L10n.agentSetupUpdate
        case .signIn: L10n.agentSetupSignIn
        }
    }
}

/// A command to run elsewhere, all of it in view, with a button to copy it.
private struct CommandLine: View {
    let command: String

    var body: some View {
        HStack(spacing: Spacing.standard) {
            Text(verbatim: command)
                .codeText()
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            IconButton(L10n.agentSetupCopy(command: command), symbol: "doc.on.doc", tooltip: L10n.chatCopy) {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(command, forType: .string)
            }
        }
        .padding(.vertical, Spacing.small)
        .padding(.horizontal, Spacing.standard)
        .surface(.field, in: RoundedRectangle.rounded(Radius.row))
    }
}

/// The agents on the page without projects. It never keeps the user from going on.
struct AgentGuide: View {
    let agents: [AgentItem]
    let send: (Action) -> Void

    var body: some View {
        // With one that can be used there is nothing to do.
        let allNeedSetup = agents.allSatisfy(\.needsSetup)
        FormSection(L10n.settingsAgents) {
            ForEach(agents, id: \.id) { AgentRow(agent: $0, opens: allNeedSetup, send: send) }
        }
        .frame(maxWidth: guideWidth)
    }
}
