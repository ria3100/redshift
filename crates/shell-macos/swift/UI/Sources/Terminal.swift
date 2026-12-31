// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let barHeight: CGFloat = 36
private let nameWidth: CGFloat = 180
/// The least of the command that shows before the buttons go below it.
private let commandWidth: CGFloat = 120
/// What the Delete key of a Mac sends, which is not `KeyEquivalent.delete`.
private let deleteKey = KeyEquivalent("\u{7F}")

@Observable
final class TerminalModel {
    private(set) var snapshot: TerminalSnapshot
    let log = OutputLog()

    init(_ snapshot: TerminalSnapshot) {
        self.snapshot = snapshot
        log.apply(snapshot)
    }

    func apply(_ new: TerminalSnapshot) {
        snapshot = new
        log.apply(new)
    }

    var shown: RunItem? { snapshot.runs.first { $0.id == snapshot.shown } }
}

/// Below the chat and what is beside it: a tab for each command that ran in the session.
struct TerminalScreen: View {
    let model: TerminalModel
    let rust: RustBridge

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Spacing.small) {
                if let session = model.snapshot.session, !model.snapshot.runs.isEmpty {
                    TabStrip(runs: model.snapshot.runs, shown: model.snapshot.shown, session: session) { rust.send($0) }
                        .id(session)
                } else {
                    Text(L10n.terminalName)
                        .textRole(.body, weight: .semibold)
                        .padding(.leading, Spacing.small)
                    Spacer(minLength: 0)
                }
                IconButton(L10n.terminalHide, symbol: "xmark", size: .toolbar, tooltip: L10n.terminalHide + " (⇧⌘D)") {
                    rust.send(.toggleTerminal)
                }
            }
            .padding(.horizontal, Spacing.small)
            .frame(height: barHeight)
            Divider()
            content.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .needsHost()
        .panel()
        .padding(.leading, model.snapshot.sidebar ? 0 : Spacing.standard)
        .padding([.trailing, .bottom], Spacing.standard)
        .ignoresSafeArea()
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.terminalName)
    }

    @ViewBuilder
    private var content: some View {
        if let run = model.shown, let session = model.snapshot.session {
            VStack(spacing: 0) {
                RunHeader(run: run, session: session) { rust.send($0) }
                Divider()
                LogView(log: model.log)
                    .overlay(alignment: .bottomTrailing) {
                        if !model.log.follows {
                            IconButton(L10n.operationOutputJump, symbol: "arrow.down", size: .toolbar) { model.log.jump() }
                                .floatingGlass(.control, in: Circle())
                                .padding(Spacing.large)
                        }
                    }
            }
        } else {
            // Higher than the lowest panel.
            GeometryReader { area in
                ScrollView {
                    empty.frame(maxWidth: .infinity, minHeight: area.size.height)
                }
                .scrollBounceBehavior(.basedOnSize)
            }
        }
    }

    @ViewBuilder
    private var empty: some View {
        if let project = model.snapshot.project {
            EmptyState(L10n.operationNoneTitle, symbol: "terminal", message: L10n.operationNoneMessage) {
                if !model.snapshot.hasOperations {
                    Button(L10n.operationEdit) { rust.send(.editCommands(project: project)) }.buttonStyle(.normal)
                }
            }
        } else {
            EmptyState(L10n.chatNoSessionTitle, symbol: "terminal")
        }
    }
}

/// The tabs are one stop for Tab: ← → choose one, Delete closes it. Those that do not fit are
/// scrolled to, and are all in a menu.
private struct TabStrip: View {
    let runs: [RunItem]
    let shown: String?
    let session: String
    let send: (Action) -> Void
    @FocusState private var focused: Bool
    @State private var width: CGFloat = 0
    @State private var contentWidth: CGFloat = 0

    var body: some View {
        HStack(spacing: Spacing.small) {
            ZStack {
                Color.clear
                    .focusable(interactions: .activate)
                    .focused($focused)
                    .focusEffectDisabled()
                    .onKeyPress(phases: [.down, .repeat], action: press)
                    .accessibilityElement()
                    .accessibilityLabel(L10n.terminalName)
                    .accessibilityValue(current.map { $0.name + ", " + $0.state.title } ?? "")
                    .accessibilityHint(L10n.terminalTabsHelp)
                ScrollViewReader { reader in
                    ScrollView(.horizontal) {
                        HStack(spacing: Spacing.tight) {
                            ForEach(runs, id: \.id) { run in
                                RunTab(run: run, isShown: run.id == shown, isFocused: focused && run.id == shown) {
                                    choose(run)
                                } close: {
                                    close(run)
                                }
                                .id(run.id)
                            }
                        }
                        .frame(maxHeight: .infinity)
                        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { contentWidth = $0 }
                    }
                    .scrollIndicators(.never)
                    .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
                    .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { new in
                        width = new
                        reveal(reader)
                    }
                    .onChange(of: shown, initial: true) { reveal(reader) }
                    .onChange(of: contentWidth) { reveal(reader) }
                }
            }
            if contentWidth > width { all }
        }
    }

    private var current: RunItem? { runs.first { $0.id == shown } }

    private var all: some View {
        Menu {
            ForEach(runs, id: \.id) { run in
                Toggle(isOn: Binding(get: { run.id == shown }, set: { _ in choose(run) })) {
                    Text(verbatim: run.name)
                    Text(run.state.title)
                }
            }
        } label: {
            Image(systemName: "chevron.down")
                .textRole(.caption)
                .frame(width: Sizing.toolbarButton, height: Sizing.toolbarButton)
                .contentShape(Rectangle())
        }
        .menuStyle(.bare(ring: .inside))
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(L10n.terminalTabsAll)
        .help(L10n.terminalTabsAll)
    }

    private func reveal(_ reader: ScrollViewProxy) {
        if let shown { reader.scrollTo(shown) }
    }

    private func choose(_ run: RunItem) { send(.showRun(session: session, run: run.id)) }

    private func close(_ run: RunItem) {
        if run.canClose { send(.closeRun(session: session, run: run.id)) }
    }

    private func press(_ press: KeyPress) -> KeyPress.Result {
        guard press.modifiers.isDisjoint(with: [.command, .control, .option, .shift]),
              let at = runs.firstIndex(where: { $0.id == shown }) else { return .ignored }
        switch press.key {
        case .leftArrow: if at > 0 { choose(runs[at - 1]) }
        case .rightArrow: if at + 1 < runs.count { choose(runs[at + 1]) }
        case .home: choose(runs[0])
        case .end: choose(runs[runs.count - 1])
        case deleteKey, .deleteForward:
            // Held down, it would close one after the other.
            if press.phase == .down { close(runs[at]) }
        default: return .ignored
        }
        return .handled
    }
}

private struct RunTab: View {
    let run: RunItem
    let isShown: Bool
    let isFocused: Bool
    let choose: () -> Void
    let close: () -> Void
    @State private var hovered = false

    private var shape: RoundedRectangle { .rounded(Radius.button) }

    var body: some View {
        HStack(spacing: Spacing.small) {
            Button(action: choose) {
                HStack(spacing: Spacing.small) {
                    mark.frame(width: Sizing.icon)
                    AtMost(width: nameWidth) { Text(verbatim: run.name).textRole(.body).lineLimit(1) }
                }
                .foregroundStyle(isShown || hovered ? ColorRole.text : ColorRole.secondaryText)
                .padding(.leading, Spacing.small)
                .frame(height: Sizing.toolbarButton)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .focusable(false)
            .help(run.name + "\n" + run.state.title)
            .accessibilityLabel(run.name)
            .accessibilityValue(run.state.title)
            .accessibilityAddTraits(isShown ? .isSelected : [])
            .accessibilityAction(named: Text(L10n.terminalTabClose(name: run.name)), close)
            IconButton(L10n.terminalTabClose(name: run.name), symbol: "xmark", action: close)
                .focusable(false)
                .disabled(!run.canClose)
        }
        .background {
            if isShown {
                shape.fill(Fill.selected).selectedEdge(in: shape)
            } else if hovered {
                shape.fill(Fill.hover)
            }
        }
        .focusRing(isFocused, in: shape, .inside)
        .onHover { hovered = $0 }
    }

    @ViewBuilder
    private var mark: some View {
        if run.state.isActive, run.state != .stuck {
            ProgressView().controlSize(.mini).accessibilityHidden(true)
        } else {
            Image(systemName: run.state.symbol).foregroundStyle(run.state.color).accessibilityHidden(true)
        }
    }
}

/// How a run goes, and what can be done with it.
private struct RunHeader: View {
    let run: RunItem
    let session: String
    let send: (Action) -> Void

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Spacing.medium) {
                state.fixedSize()
                command.frame(minWidth: commandWidth)
                buttons.fixedSize()
            }
            VStack(alignment: .leading, spacing: Spacing.small) {
                HStack(spacing: Spacing.medium) {
                    state.fixedSize()
                    Spacer(minLength: 0)
                    buttons.fixedSize()
                }
                command
            }
            VStack(alignment: .leading, spacing: Spacing.small) {
                state
                command
                buttons
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, Spacing.medium)
        .padding(.vertical, Spacing.small)
    }

    private var state: some View {
        HStack(spacing: Spacing.small) {
            Image(systemName: run.state.symbol)
                .foregroundStyle(run.state.color)
                .frame(width: Sizing.icon)
                .accessibilityHidden(true)
            if let took = run.took {
                status(took)
            } else {
                TimelineView(.periodic(from: Date(timeIntervalSince1970: run.since), by: 1)) { context in
                    status(max(context.date.timeIntervalSince1970 - run.since, 0))
                }
            }
        }
        .textRole(.body)
    }

    private var command: some View {
        Text(verbatim: run.command)
            .codeText()
            .foregroundStyle(ColorRole.secondaryText)
            .lineLimit(1)
            .truncationMode(.tail)
            .textSelection(.enabled)
            .help(run.command)
            .frame(idealWidth: commandWidth, maxWidth: .infinity, alignment: .leading)
    }

    private var buttons: some View {
        HStack(spacing: Spacing.small) {
            ForEach(run.addresses, id: \.self) { address in
                Button { send(.openAddress(session: session, run: run.id, address: address)) } label: {
                    Label { Text(L10n.operationOpen(address: address)).lineLimit(1).truncationMode(.middle) } icon: { Image(systemName: "safari") }
                }
                .buttonStyle(.normal)
                .help(L10n.operationOpenHelp + "\n" + address)
            }
            if run.canQuote {
                Button(L10n.operationQuoteButton, systemImage: "text.quote") { send(.quoteRun(session: session, run: run.id)) }
                    .buttonStyle(.normal)
                    .help(L10n.operationQuoteHelp)
            }
            if run.canRunAgain {
                IconButton(L10n.operationAgain, symbol: "arrow.clockwise", size: .toolbar) {
                    send(.runAgain(session: session, run: run.id))
                }
            }
            if run.state.isActive {
                IconButton(L10n.operationStop, symbol: "stop.fill", size: .toolbar) {
                    send(.stopRun(session: session, run: run.id))
                }
                .disabled(run.state == .stops)
            }
        }
    }

    private func status(_ seconds: Double) -> some View {
        Text([run.state.title, run.result, spokenDuration(Int(seconds))].compactMap(\.self).joined(separator: " · "))
            .monospacedDigit()
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// Makes the terminal for view `view` from a JSON `TerminalSnapshot`; returns a +1 retained NSView,
/// or null if the snapshot cannot be read.
@_cdecl("redshift_ui_terminal_view")
public func redshiftUITerminalView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(TerminalSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(viewID: view, model: TerminalModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(TerminalSnapshot.self, json, len) else { return false }
        model.apply(snapshot)
        return true
    }, content: { TerminalScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
