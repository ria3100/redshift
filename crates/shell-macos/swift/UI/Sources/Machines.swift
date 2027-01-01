// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// Wide enough for a fingerprint in one line.
private let sheetWidth: CGFloat = 520

/// The other machines. `nil` where they are not offered.
@Observable
final class Machines {
    static let shared = Machines()

    fileprivate(set) var snapshot: MachinesSnapshot?
}

/// The machines that this Mac connects to.
struct MachinesSection: View {
    let snapshot: MachinesSnapshot
    let send: (Action) -> Void
    @State private var adds = false
    @State private var renamed: MachineItem?
    @State private var removed: MachineItem?
    @State private var name = ""

    var body: some View {
        FormSection(L10n.machinesTitle) {
            if let problem = snapshot.problem {
                Problem(problem).rowInsets()
            }
            ForEach(snapshot.machines, id: \.id) { machine in
                MachineRow(machine: machine, send: send) {
                    name = machine.name
                    renamed = machine
                } remove: {
                    removed = machine
                }
            }
            if snapshot.machines.isEmpty, snapshot.canAdd {
                Text(L10n.machinesEmpty)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
                    .rowInsets()
            }
            if snapshot.canAdd {
                FormLinkRow(L10n.machinesAdd) { adds = true }
            }
            if !snapshot.machines.isEmpty {
                SettingsRow(L10n.machinesJoin, description: L10n.machinesJoinDetail) {
                    Toggle(L10n.machinesJoin, isOn: Binding { snapshot.joinsCopies } set: { send(.joinCopies(on: $0)) }).formSwitch()
                }
            }
        }
        .sheet(isPresented: $adds) { AddSheet(send: send) }
        .sheet(isPresented: Binding { snapshot.check != nil } set: { if !$0 { send(.stopCheckingMachine) } }) {
            CheckSheet(send: send)
        }
        .holdsText(renamed.map { $0.name != name } ?? false)
        .alert(L10n.machinesRename, isPresented: isShown($renamed), presenting: renamed) { machine in
            TextField(L10n.machinesName, text: $name)
            Button(L10n.machinesRenameDone) { send(.renameMachine(machine: machine.id, name: name)) }
            Button(L10n.dialogCancel, role: .cancel) {}
        }
        .alert(removed.map { L10n.machinesRemoveTitle(name: $0.name) } ?? "", isPresented: isShown($removed), presenting: removed) { machine in
            Button(L10n.machinesRemoveDone, role: .destructive) { send(.removeMachine(machine: machine.id)) }
            Button(L10n.dialogCancel, role: .cancel) {}
        } message: {
            Text(L10n.machinesRemoveMessage(name: $0.name))
        }
    }

    private func isShown(_ machine: Binding<MachineItem?>) -> Binding<Bool> {
        Binding { machine.wrappedValue != nil } set: { if !$0 { machine.wrappedValue = nil } }
    }
}

extension View {
    fileprivate func rowInsets() -> some View {
        padding(.vertical, Spacing.medium)
            .padding(.horizontal, Spacing.formInset)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension MachineStatus {
    fileprivate var symbol: String? {
        switch self {
        case .connecting, .reconnecting: nil
        case .connected: "checkmark.circle.fill"
        case .late: "ellipsis.circle"
        case .resting: "pause.circle.fill"
        case .failed: "exclamationmark.triangle.fill"
        case .doubted: "exclamationmark.shield.fill"
        }
    }

    fileprivate var color: Color {
        switch self {
        case .connecting, .reconnecting, .late, .resting: ColorRole.secondaryText
        case .connected: ColorRole.success
        case .failed: ColorRole.warning
        case .doubted: ColorRole.danger
        }
    }
}

private struct MachineRow: View {
    let machine: MachineItem
    let send: (Action) -> Void
    let rename: () -> Void
    let remove: () -> Void

    var body: some View {
        HStack(spacing: Spacing.medium) {
            Group {
                if let symbol = machine.status.symbol {
                    Image(systemName: symbol).foregroundStyle(machine.status.color)
                } else {
                    ProgressView().controlSize(.small)
                }
            }
            .frame(width: Sizing.icon)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Spacing.tight) {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) { names }
                    VStack(alignment: .leading, spacing: Spacing.tight) { names }
                }
                .lineLimit(1)
                .truncationMode(.middle)
                Text(machine.state)
                    .textRole(.caption)
                    .foregroundStyle(machine.detail == nil ? ColorRole.secondaryText : ColorRole.text)
                    .fixedSize(horizontal: false, vertical: true)
                if let detail = machine.detail {
                    Text(detail)
                        .textRole(.caption)
                        .foregroundStyle(ColorRole.secondaryText)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 0)
            step
            Menu {
                Button(L10n.machinesRenameOpen, action: rename)
                Button(L10n.machinesConnect) { send(.connectMachine(machine: machine.id)) }
                    .disabled(!machine.canConnect)
                Divider()
                Button(L10n.machinesRemove, role: .destructive, action: remove)
            } label: {
                Image(systemName: "ellipsis")
                    .foregroundStyle(ColorRole.secondaryText)
                    .frame(width: Sizing.iconButton, height: Sizing.iconButton)
                    .contentShape(.rect)
            }
            .menuIndicator(.hidden)
            .menuStyle(.bare())
            .fixedSize()
            .help(L10n.machinesMore(name: machine.name))
            .accessibilityLabel(L10n.machinesMore(name: machine.name))
        }
        .rowInsets()
    }

    @ViewBuilder
    private var names: some View {
        Text(verbatim: machine.name).textRole(.body).foregroundStyle(ColorRole.text).help(machine.name)
        if machine.address != machine.name {
            Text(verbatim: machine.address).textRole(.caption).foregroundStyle(ColorRole.secondaryText).help(machine.address)
        }
    }

    @ViewBuilder
    private var step: some View {
        switch machine.step {
        case .connect:
            Button(L10n.machinesConnect) { send(.connectMachine(machine: machine.id)) }
                .buttonStyle(.normal)
                .disabled(!machine.canConnect)
                .accessibilityLabel(L10n.machinesConnectNamed(name: machine.name))
        case .start:
            Button(L10n.machinesStart) { send(.startMachine(machine: machine.id)) }
                .buttonStyle(.normal)
                .accessibilityLabel(L10n.machinesStartNamed(name: machine.name))
        case .check:
            Button(L10n.machinesCheck) { send(.checkMachine(machine: machine.id)) }
                .buttonStyle(.normal)
                .accessibilityLabel(L10n.machinesCheckNamed(name: machine.name))
        case nil: EmptyView()
        }
    }
}

/// A fingerprint, to compare and to copy.
struct Fingerprint: View {
    let label: String
    let text: String
    var showsLabel = true
    @State private var copied = CopyMark()

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            if showsLabel {
                Text(label).textRole(.caption).foregroundStyle(ColorRole.secondaryText).accessibilityHidden(true)
            }
            HStack(spacing: Spacing.standard) {
                Text(verbatim: text)
                    .codeText(.body)
                    .foregroundStyle(ColorRole.text)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityLabel(label)
                    .accessibilityValue(text)
                CopyButton(L10n.machinesCopy(what: label), isDone: copied.part != nil, tooltip: L10n.chatCopy) {
                    copy(text)
                    copied.show()
                }
            }
            .padding(.vertical, Spacing.standard)
            .padding(.leading, Spacing.medium)
            .padding(.trailing, Spacing.standard)
            .surface(.field, in: RoundedRectangle.rounded(Radius.row))
        }
    }
}

private struct SheetFrame<Content: View, Buttons: View>: View {
    let title: String
    @ViewBuilder let content: Content
    @ViewBuilder let buttons: Buttons

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            Text(title)
                .textRole(.heading, weight: .semibold)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            content
            HStack(spacing: Spacing.standard) {
                Spacer()
                buttons
            }
            .controlSize(.large)
        }
        .padding(Spacing.section)
        .frame(width: sheetWidth, alignment: .leading)
    }
}

private func words(_ text: String) -> some View {
    Text(text).textRole(.body).foregroundStyle(ColorRole.text).fixedSize(horizontal: false, vertical: true)
}

private func hint(_ text: String) -> some View {
    Text(text).textRole(.caption).foregroundStyle(ColorRole.secondaryText).fixedSize(horizontal: false, vertical: true)
}

private struct AddSheet: View {
    let send: (Action) -> Void
    @State private var address = ""
    @Environment(\.dismiss) private var dismiss

    private var added: AddedMachine? { Machines.shared.snapshot?.adding }

    var body: some View {
        Group {
            if let added, let fingerprint = added.fingerprint {
                SheetFrame(title: L10n.machinesFirstTitle(address: added.address)) {
                    words(L10n.machinesFirstMessage)
                    Fingerprint(label: L10n.machinesFingerprint, text: fingerprint, showsLabel: false)
                } buttons: {
                    cancel
                    // Not for Return, which the user may press again after the address.
                    Button(L10n.machinesAgree) { send(.agreeToMachine(fingerprint: fingerprint)) }.buttonStyle(.normal)
                }
            } else {
                SheetFrame(title: L10n.machinesAddTitle) {
                    VStack(alignment: .leading, spacing: Spacing.standard) {
                        Text(L10n.machinesAddress).textRole(.body).accessibilityHidden(true)
                        InputField(L10n.machinesAddress, text: $address, error: problem, onSubmit: connect)
                        hint(L10n.machinesAddressDetail)
                    }
                    hint(L10n.machinesNeeds)
                } buttons: {
                    if isBusy {
                        ProgressView().controlSize(.small).accessibilityLabel(L10n.machinesConnecting)
                    }
                    cancel
                    Button(L10n.machinesAddConnect, action: connect)
                        .buttonStyle(.primary)
                        .keyboardShortcut(.defaultAction)
                        .disabled(isBusy || isEmpty)
                }
            }
        }
        .holdsText(!isEmpty)
        .onChange(of: added) { old, new in
            // It is in the list.
            if old != nil, new == nil { return dismiss() }
            guard let new else { return }
            if let problem = new.problem {
                AccessibilityNotification.Announcement(problem).post()
            } else if new.fingerprint != nil {
                AccessibilityNotification.Announcement(L10n.machinesFirstTitle(address: new.address)).post()
            }
        }
    }

    private var isBusy: Bool { added.map { $0.problem == nil } ?? false }
    private var typed: String { address.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var isEmpty: Bool { typed.isEmpty }
    /// As long as the address is the one that it is about.
    private var problem: String? { added?.address == typed ? added?.problem : nil }

    private var cancel: some View {
        Button(L10n.dialogCancel) {
            if added != nil { send(.stopAddingMachine) }
            dismiss()
        }
        .buttonStyle(.normal)
        .keyboardShortcut(.cancelAction)
    }

    private func connect() {
        if !isBusy, !isEmpty { send(.addMachine(address: typed)) }
    }
}

private struct CheckSheet: View {
    let send: (Action) -> Void
    /// Stays while the sheet goes away.
    @State private var last: MachineCheck?

    var body: some View {
        let shown = Machines.shared.snapshot?.check
        Group {
            if let check = shown ?? last { content(check) }
        }
        .onChange(of: shown, initial: true) { old, new in
            guard let new else { return }
            last = new
            if old?.isBusy == true, !new.isBusy {
                AccessibilityNotification.Announcement(new.message).post()
            }
        }
    }

    private func content(_ check: MachineCheck) -> some View {
        SheetFrame(title: check.title) {
            words(check.message)
            if let now = check.now {
                if let before = check.before {
                    Fingerprint(label: L10n.machinesBefore, text: before)
                } else {
                    VStack(alignment: .leading, spacing: Spacing.small) {
                        hint(L10n.machinesBefore)
                        words(L10n.machinesBeforeNone)
                    }
                    .accessibilityElement(children: .combine)
                }
                Fingerprint(label: L10n.machinesNow, text: now)
                words(L10n.machinesCompare)
            }
            if let command = check.command { CommandLine(command: command) }
            if check.isBusy { ProgressView().controlSize(.small).accessibilityLabel(L10n.machinesConnecting) }
        } buttons: {
            if let now = check.now {
                Button(L10n.machinesReplace) { send(.replaceMachineKey(fingerprint: now)) }.buttonStyle(.destructive)
                close(L10n.dialogCancel, isDefault: true)
            } else {
                close(check.isBusy ? L10n.dialogCancel : L10n.machinesClose, isDefault: !check.canConnect)
                if check.canConnect {
                    Button(L10n.machinesConnect) { send(.connectMachine(machine: check.id)) }
                        .buttonStyle(.primary)
                        .keyboardShortcut(.defaultAction)
                }
            }
        }
    }

    /// Esc does the same.
    @ViewBuilder
    private func close(_ title: String, isDefault: Bool) -> some View {
        let close = { send(.stopCheckingMachine) }
        if isDefault {
            Button(title, action: close)
                .buttonStyle(.primary)
                .keyboardShortcut(.defaultAction)
                .background {
                    Button(title, action: close).keyboardShortcut(.cancelAction).opacity(0).accessibilityHidden(true)
                }
        } else {
            Button(title, action: close).buttonStyle(.normal).keyboardShortcut(.cancelAction)
        }
    }
}

@_cdecl("redshift_ui_show_machines")
public func redshiftUIShowMachines(_ json: UnsafePointer<UInt8>?, _ len: Int) {
    guard let snapshot = decode(MachinesSnapshot.self, json, len) else { return }
    Machines.shared.snapshot = snapshot
}
