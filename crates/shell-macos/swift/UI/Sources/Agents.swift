// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import SwiftUI

private let spinnerSide: CGFloat = 12
private let guideWidth: CGFloat = 460

extension ProgramItem {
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

/// A program with its state, and the commands that make it usable.
struct ProgramRow: View {
    let program: ProgramItem
    /// The commands show without being asked for.
    let opens: Bool
    /// What is said if it is not known whether it can be used.
    let unclear: String
    let check: () -> Void
    /// What the user chose, in place of `opens`.
    @State private var isOpen: Bool?

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: program.symbol)
                    .foregroundStyle(program.color)
                    .frame(width: Sizing.icon)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: Spacing.tight) {
                    HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
                        Text(program.name).textRole(.body).foregroundStyle(ColorRole.text)
                        if let version = program.version {
                            Text(verbatim: version).textRole(.caption).foregroundStyle(ColorRole.secondaryText).lineLimit(1)
                        }
                    }
                    Text(program.stateText).textRole(.caption).foregroundStyle(ColorRole.secondaryText)
                }
                .accessibilityElement(children: .combine)
                Spacer(minLength: 0)
                if program.isChecked {
                    ProgressView().controlSize(.small).frame(width: spinnerSide, height: spinnerSide)
                        .accessibilityLabel(L10n.agentStateUnknown)
                        .frame(width: Sizing.iconButton, height: Sizing.iconButton)
                } else {
                    IconButton(L10n.agentCheckAgainNamed(agent: program.name), symbol: "arrow.clockwise", tooltip: L10n.agentCheckAgain) {
                        check()
                    }
                }
            }
            if program.state == .unclear {
                VStack(alignment: .leading, spacing: Spacing.small) {
                    Text(unclear).textRole(.caption).foregroundStyle(ColorRole.secondaryText)
                    SetupGuide(steps: [], name: program.name, page: program.page)
                }
                .padding(.leading, textInset)
            } else if !program.steps.isEmpty {
                DisclosureGroup(isExpanded: Binding(get: { isOpen ?? opens }, set: { isOpen = $0 })) {
                    SetupGuide(steps: program.steps, name: program.name, page: program.page)
                        .padding(.top, Spacing.standard)
                } label: {
                    Text(L10n.agentSetupShow).textRole(.caption).foregroundStyle(ColorRole.secondaryText)
                        .accessibilityLabel(L10n.agentSetupShowNamed(agent: program.name))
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
}

/// Commands to run in a terminal, and the page with them.
struct SetupGuide: View {
    let steps: [SetupStep]
    let name: String
    let page: String

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            ForEach(steps, id: \.self) { step in
                VStack(alignment: .leading, spacing: Spacing.small) {
                    Text(step.kind.title).textRole(.caption, weight: .semibold).foregroundStyle(ColorRole.text)
                    CommandLine(command: step.command)
                }
            }
            if !steps.isEmpty {
                Text(L10n.agentSetupHint).textRole(.caption).foregroundStyle(ColorRole.secondaryText)
            }
            if let url = URL(string: page) {
                Link(L10n.agentSetupPage(agent: name), destination: url)
                    .textRole(.caption)
                    .help(page)
            }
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

/// An agent as a program that is or is not ready.
struct AgentRow: View {
    let agent: ProgramItem
    /// The commands show without being asked for.
    let opens: Bool
    let send: (Action) -> Void

    var body: some View {
        ProgramRow(program: agent, opens: opens, unclear: L10n.agentSetupUnclear) { send(.checkAgent(agent: agent.id)) }
    }
}

/// The agents on the page without projects. It never keeps the user from going on.
struct AgentGuide: View {
    let agents: [ProgramItem]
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
