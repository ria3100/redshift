// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

@Observable
final class SettingsModel {
    fileprivate(set) var snapshot: SettingsSnapshot

    init(_ snapshot: SettingsSnapshot) { self.snapshot = snapshot }
}

struct SettingsScreen: View {
    let model: SettingsModel
    let rust: RustBridge

    var body: some View {
        let snapshot = model.snapshot
        ScrollView {
            VStack(alignment: .leading, spacing: Spacing.section) {
                FormSection(L10n.settingsAgents) {
                    ForEach(snapshot.agents, id: \.id) { agent in
                        AgentRow(agent: agent) { rust.send($0) }
                    }
                }
                FormSection(L10n.settingsNewSessions) {
                    DefaultAgentRow(agents: snapshot.agents, chosen: snapshot.defaultAgent) { rust.send($0) }
                    DefaultModeRow(mode: snapshot.defaultMode) { rust.send($0) }
                    ForEach(snapshot.defaultModels, id: \.agent) { item in
                        DefaultModelRows(item: item) { rust.send($0) }
                    }
                }
                FormSection(L10n.delegationTitle) {
                    SettingsRow(L10n.settingsDelegation, description: L10n.settingsDelegationDetail) {
                        Picker(L10n.settingsDelegation, selection: delegation) {
                            ForEach(DelegationChoice.all, id: \.self) { Text($0.title).tag($0) }
                        }
                        .fixedSize()
                    }
                    ForEach(snapshot.workerModels, id: \.agent) { worker in
                        let title = L10n.settingsWorkerModel(agent: worker.name)
                        SettingsRow(title, description: L10n.settingsWorkerModelDetail) {
                            Picker(title, selection: model(of: worker)) {
                                Text(L10n.settingsWorkerModelSame).tag(String?.none)
                                ForEach(worker.models, id: \.id) { Text($0.name).tag(String?.some($0.id)) }
                                if let chosen = worker.model, !worker.models.contains(where: { $0.id == chosen }) {
                                    Text(verbatim: chosen).tag(String?.some(chosen))
                                }
                            }
                            .fixedSize()
                        }
                    }
                }
                FormSection(L10n.settingsLimit) {
                    SettingsRow(L10n.settingsAutoResume, description: L10n.settingsAutoResumeDetail) {
                        Toggle(L10n.settingsAutoResume, isOn: autoResume).formSwitch()
                    }
                }
                FormSection(L10n.settingsWatch) {
                    ProgramRow(program: snapshot.github, unclear: L10n.githubUnclear) { rust.send(.checkGithub) }
                    SettingsRow(L10n.settingsAutoPush, description: L10n.settingsAutoPushDetail) {
                        Toggle(L10n.settingsAutoPush, isOn: autoPush).formSwitch()
                    }
                }
                FormSection(L10n.settingsNotifications) {
                    NotificationRows(settings: snapshot.notifications) { rust.send($0) }
                }
                FormSection(L10n.settingsSleep) {
                    SettingsRow(L10n.settingsKeepsAwake, description: L10n.settingsKeepsAwakeDetail) {
                        Toggle(L10n.settingsKeepsAwake, isOn: keepsAwake).formSwitch()
                    }
                }
                FormSection(L10n.settingsTerminal) {
                    SettingsRow(L10n.settingsOptionIsMeta, description: L10n.settingsOptionIsMetaDetail) {
                        Toggle(L10n.settingsOptionIsMeta, isOn: optionIsMeta).formSwitch()
                    }
                }
                FormSection(L10n.settingsTextSizes) {
                    TextSizeRow(size: .conversation, title: L10n.settingsTextConversation, description: L10n.settingsTextConversationDetail)
                    TextSizeRow(size: .code, title: L10n.settingsTextCode, description: L10n.settingsTextCodeDetail)
                }
                FormSection(L10n.settingsWorktrees) {
                    SettingsRow(L10n.settingsClearsWorktrees, description: L10n.settingsClearsWorktreesDetail) {
                        Toggle(L10n.settingsClearsWorktrees, isOn: clearsWorktrees).formSwitch()
                    }
                }
                if let machines = Machines.shared.snapshot {
                    MachinesSection(snapshot: machines) { rust.send($0) }
                }
                if let sharing = snapshot.sharing {
                    FormSection(L10n.settingsMachines) {
                        SharingRow(sharing: sharing) { rust.send($0) }
                        if sharing.on, let fingerprint = sharing.fingerprint {
                            VStack(alignment: .leading, spacing: Spacing.standard) {
                                VStack(alignment: .leading, spacing: Spacing.tight) {
                                    Text(L10n.settingsFingerprint).textRole(.body).foregroundStyle(ColorRole.text)
                                    Text(L10n.settingsFingerprintDetail)
                                        .textRole(.caption)
                                        .foregroundStyle(ColorRole.secondaryText)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                                Fingerprint(label: L10n.settingsFingerprint, text: fingerprint, showsLabel: false)
                            }
                            .padding(.vertical, Spacing.medium)
                            .padding(.horizontal, Spacing.formInset)
                        }
                    }
                }
            }
            .padding(Spacing.section)
            .frame(maxWidth: Sizing.formWidth)
            .frame(maxWidth: .infinity)
        }
        .background(ColorRole.page)
    }

    private var delegation: Binding<DelegationChoice> {
        Binding { model.snapshot.delegation } set: { rust.send(.setDefaultDelegation(delegation: $0)) }
    }

    private func model(of worker: WorkerModel) -> Binding<String?> {
        Binding { worker.model } set: { rust.send(.setWorkerModel(agent: worker.agent, model: $0)) }
    }

    private var autoResume: Binding<Bool> {
        Binding { model.snapshot.autoResume } set: { rust.send(.setAutoResume(on: $0)) }
    }

    private var keepsAwake: Binding<Bool> {
        Binding { model.snapshot.keepsAwake } set: { rust.send(.setKeepsAwake(on: $0)) }
    }

    private var optionIsMeta: Binding<Bool> {
        Binding { model.snapshot.optionIsMeta } set: { rust.send(.setOptionIsMeta(on: $0)) }
    }

    private var clearsWorktrees: Binding<Bool> {
        Binding { model.snapshot.clearsWorktrees } set: { rust.send(.setClearsWorktrees(on: $0)) }
    }

    private var autoPush: Binding<Bool> {
        Binding { model.snapshot.autoPush } set: { rust.send(.setAutoPushByDefault(on: $0)) }
    }
}

/// How large something is to read. This Mac keeps it, whichever Mac the sessions are on.
private struct TextSizeRow: View {
    let size: ReadingSize
    let title: String
    let description: String
    @AppStorage private var kept: Int

    init(size: ReadingSize, title: String, description: String) {
        self.size = size
        self.title = title
        self.description = description
        _kept = AppStorage(wrappedValue: size.standard, size.rawValue)
    }

    var body: some View {
        SettingsRow(title, description: description) {
            Picker(title, selection: Binding { size.choice(for: kept) } set: { kept = $0 }) {
                ForEach(size.choices, id: \.self) { points in
                    Text(points == size.standard ? L10n.settingsTextDefault(points: String(points)) : String(points)).tag(points)
                }
            }
            .fixedSize()
        }
    }
}

/// The agent of new sessions. One that needs something first cannot be chosen.
private struct DefaultAgentRow: View {
    let agents: [ProgramItem]
    let chosen: String
    let send: (Action) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsRow(L10n.settingsDefaultAgent, description: L10n.settingsDefaultAgentDetail) {
                AnswerablePicker(L10n.settingsDefaultAgent, value: chosen, choose: { send(.setDefaultAgent(agent: $0)) }) {
                    ForEach(agents, id: \.id) { agent in
                        // Only a button has its second text under the first in the menu.
                        Button {} label: {
                            Text(agent.name)
                            if agent.state != .usable { Text(agent.stateText) }
                        }
                        .tag(agent.id)
                        .selectionDisabled(agent.problem != nil)
                    }
                }
                .fixedSize()
            }
            if let agent = agents.first(where: { $0.id == chosen }), let problem = agent.problem {
                RowWarning(L10n.agentStateNamed(agent: agent.name, state: problem), symbol: "exclamationmark.triangle")
            }
        }
    }
}

/// What the choice in the row above means or lacks.
private struct RowWarning: View {
    let text: String
    let symbol: String

    init(_ text: String, symbol: String) {
        self.text = text
        self.symbol = symbol
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
            Image(systemName: symbol)
                .foregroundStyle(ColorRole.warning)
                .accessibilityHidden(true)
            Text(text)
                .foregroundStyle(ColorRole.text)
                .fixedSize(horizontal: false, vertical: true)
        }
        .textRole(.caption)
        .padding(.horizontal, Spacing.formInset)
        .padding(.bottom, Spacing.medium)
    }
}

/// What new sessions may do without asking.
private struct DefaultModeRow: View {
    let mode: AgentMode
    let send: (Action) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsRow(L10n.settingsDefaultMode, description: L10n.settingsDefaultModeDetail) {
                AnswerablePicker(L10n.settingsDefaultMode, value: mode, choose: { send(.setDefaultMode(mode: $0)) }) {
                    ForEach(AgentMode.all, id: \.self) { Text($0.title).tag($0) }
                }
                .fixedSize()
            }
            if mode == .full {
                RowWarning(L10n.settingsDefaultModeFull, symbol: "exclamationmark.shield")
            }
        }
    }
}

/// The model that new sessions of an agent begin with, and how much it thinks.
private struct DefaultModelRows: View {
    let item: DefaultModel
    let send: (Action) -> Void

    var body: some View {
        let title = L10n.settingsDefaultModel(agent: item.name)
        SettingsRow(title, description: item.isGone ? L10n.settingsDefaultModelGone : L10n.settingsDefaultModelDetail) {
            Picker(title, selection: Binding { item.model } set: { send(.setDefaultModel(agent: item.agent, model: $0)) }) {
                Text(L10n.modelDefault).tag(String?.none)
                ForEach(item.models, id: \.id) { Text(verbatim: $0.name).tag(String?.some($0.id)) }
                if let chosen = item.model, !item.models.contains(where: { $0.id == chosen }) {
                    Text(verbatim: chosen).tag(String?.some(chosen))
                }
            }
            .fixedSize()
        }
        if !item.efforts.isEmpty {
            let title = L10n.settingsDefaultEffort(agent: item.name)
            SettingsRow(title, description: L10n.settingsDefaultEffortDetail) {
                Picker(title, selection: Binding { item.effort } set: { send(.setDefaultEffort(agent: item.agent, effort: $0)) }) {
                    Text(L10n.modelDefault).tag(String?.none)
                    ForEach(item.efforts, id: \.id) { Text(verbatim: $0.name).tag(String?.some($0.id)) }
                }
                .fixedSize()
            }
        }
    }
}

/// Whether other machines can connect, and what is in the way of that.
private struct SharingRow: View {
    let sharing: Sharing
    let send: (Action) -> Void
    @FocusState private var focus: Part?

    private enum Part { case toggle, open }

    private var opens: Bool { sharing.state == .needsApproval }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsRow(L10n.settingsSharing, description: L10n.settingsSharingDetail) {
                Toggle(L10n.settingsSharing, isOn: Binding { sharing.on } set: { send(.setSharing(on: $0)) })
                    .formSwitch()
                    .focused($focus, equals: .toggle)
            }
            if let note = sharing.state.note {
                HStack(spacing: Spacing.standard) {
                    if sharing.state == .preparing {
                        ProgressView().controlSize(.small).accessibilityHidden(true)
                    } else {
                        Image(systemName: "exclamationmark.circle.fill")
                            .foregroundStyle(sharing.state == .needsApproval ? ColorRole.warning : ColorRole.danger)
                            .accessibilityHidden(true)
                    }
                    Text(note).textRole(.caption).foregroundStyle(ColorRole.text)
                    if opens {
                        Spacer(minLength: 0)
                        Button(L10n.settingsSharingOpen) { send(.openLoginItems) }
                            .buttonStyle(.normal)
                            .focused($focus, equals: .open)
                    }
                }
                .padding(.horizontal, Spacing.formInset)
                .padding(.bottom, Spacing.medium)
            }
        }
        .onChange(of: focus) { old, new in
            // The button went with the focus.
            if old == .open, new == nil, !opens { focus = .toggle }
        }
        .onChange(of: sharing.state) { old, new in
            // The note is not where VoiceOver is.
            if let note = new.note ?? (old != .ready && sharing.on ? L10n.settingsSharingReady : nil) {
                AccessibilityNotification.Announcement(note).post()
            }
        }
    }
}

extension SharingState {
    fileprivate var note: String? {
        switch self {
        case .ready: nil
        case .preparing: L10n.settingsSharingPreparing
        case .needsApproval: L10n.settingsSharingApproval
        case .failed: L10n.settingsSharingFailed
        case .kept: L10n.settingsSharingKept
        case .missing: L10n.settingsSharingMissing
        }
    }
}

/// Makes the content of the settings window for view `view` from a JSON `SettingsSnapshot`; returns
/// a +1 retained NSView, or null if the snapshot cannot be read.
@_cdecl("redshift_ui_settings_view")
public func redshiftUISettingsView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(SettingsSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(rust: rust, model: SettingsModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(SettingsSnapshot.self, json, len) else { return false }
        model.snapshot = snapshot
        return true
    }, content: { SettingsScreen(model: $0, rust: rust).needsHost(rust.connection).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
