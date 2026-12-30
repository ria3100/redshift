// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What bots and workers do for a session's agent: a line of the chat for each errand, and the panel
// with what the agent asked, what was done, and the answer.

import DesignSystem
import SwiftUI

/// Of a worker that is no bot.
let workerSymbol = "person.crop.circle"

extension ErrandItem {
    fileprivate var symbol: String { bot?.symbol ?? workerSymbol }

    fileprivate var tint: Color { bot?.tint.color ?? ColorRole.secondaryText }

    /// A bot is stopped with the agent that waits for it.
    var canStop: Bool { isWorker && state == .running }

    /// The time since it began, or how long it took.
    fileprivate func time(at now: Date) -> String {
        spokenDuration(state == .running ? max(Int(now.timeIntervalSince1970 - began), 0) : Int(seconds))
    }

    func line(at now: Date) -> String {
        if isWorker { return L10n.delegationRow(worker: name, state: status(at: now, needsUser: false)) }
        return switch state {
        case .running: L10n.errandRunning(bot: name, time: time(at: now))
        case .done: L10n.errandDone(bot: name, time: time(at: now))
        case .stopped: L10n.errandStopped(bot: name)
        case .failed: L10n.errandFailed(bot: name)
        case .limited: L10n.errandLimited(bot: name)
        case .timedOut: L10n.errandTimedOutShort(bot: name)
        case .cutOff: L10n.errandCutOff(bot: name)
        }
    }

    fileprivate func status(at now: Date, needsUser: Bool) -> String {
        switch state {
        case .running: needsUser ? L10n.errandStateWaits : L10n.errandStateRunning(time: time(at: now))
        case .done: L10n.errandStateDone(time: time(at: now))
        case .stopped: L10n.errandStateStopped
        case .failed: L10n.errandStateFailed
        case .limited: L10n.errandStateLimited
        case .timedOut: L10n.errandStateTimedOut
        case .cutOff: L10n.errandStateCutOff
        }
    }
}

/// Text that counts the time while the errand goes on.
private struct ErrandText: View {
    let errand: ErrandItem
    let text: (Date) -> String

    var body: some View {
        if errand.state == .running {
            TimelineView(.periodic(from: Date(timeIntervalSince1970: errand.began), by: 1)) { Text(text($0.date)).monospacedDigit() }
        } else {
            Text(text(.now)).monospacedDigit()
        }
    }
}

/// An errand in the chat. It opens the panel with it.
struct ErrandRow: View {
    let errand: ErrandItem
    let model: RowModel
    let press: (RowPart) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            HStack(spacing: Spacing.standard) {
                Button { press(.main) } label: {
                    HStack(spacing: Spacing.standard) {
                        Image(systemName: errand.symbol)
                            .foregroundStyle(errand.tint)
                            .frame(width: Sizing.icon)
                            .accessibilityHidden(true)
                        ErrandText(errand: errand) { errand.line(at: $0) }.lineLimit(1)
                        if errand.remembered > 0 {
                            Text(L10n.errandRemembered(count: Int(errand.remembered)))
                                .textRole(.caption)
                                .fixedSize()
                        }
                        Image(systemName: "chevron.right")
                            .font(TextRole.caption.font(.semibold))
                            .accessibilityHidden(true)
                    }
                    .textRole(.body)
                    .foregroundStyle(ColorRole.secondaryText)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.bare())
                .listStop(model.stop(.main))
                .help(L10n.errandShow(bot: errand.name))
                if errand.canStop {
                    IconButton(L10n.delegationStopWorker(worker: errand.name), symbol: "stop.circle") { press(.stop) }
                        .listStop(model.stop(.stop))
                }
            }
            if errand.isOwed, errand.state != .running {
                Label(errand.isWorker ? L10n.delegationOwed : L10n.errandOwed, systemImage: "tray")
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                    .help(L10n.errandOwedTooltip)
            }
        }
    }
}

@Observable
final class ErrandsModel {
    private(set) var snapshot: ErrandsSnapshot
    /// The rows of the errand that shows.
    private(set) var list: RowList

    init(_ snapshot: ErrandsSnapshot) {
        self.snapshot = snapshot
        list = RowList(snapshot.rows)
    }

    func apply(_ new: ErrandsSnapshot) {
        if new.shown == snapshot.shown, new.session == snapshot.session {
            list.apply(new.rows, keep: Int(new.keep), grows: new.grows, keepEnd: Int(new.keepEnd))
        } else {
            list = RowList(new.rows)
        }
        snapshot = new
    }

    var shown: ErrandItem? { snapshot.errands.first { $0.id == snapshot.shown } }
}

/// One errand, only to read: questions are answered in the chat.
struct ErrandsScreen: View {
    let model: ErrandsModel
    let rust: RustBridge

    var body: some View {
        VStack(spacing: 0) {
            topBar.needsHost()
            VStack(spacing: 0) {
                if let errand = model.shown, let session = model.snapshot.session {
                    status(of: errand)
                    Divider()
                    talk(on: errand, in: session)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .needsHost()
            .panel()
            .padding([.trailing, .bottom], Spacing.standard)
        }
        .ignoresSafeArea()
    }

    private var topBar: some View {
        HStack(spacing: Spacing.standard) {
            if let errand = model.shown {
                if model.snapshot.errands.count > 1 { menu(errand) } else { title(errand) }
            }
            Spacer(minLength: 0)
            if let errand = model.shown, errand.canStop, let session = model.snapshot.session {
                IconButton(L10n.delegationStopWorker(worker: errand.name), symbol: "stop.circle", size: .toolbar) {
                    rust.send(.stopWorker(session: session, errand: errand.id))
                }
                .materialInk()
            }
            IconButton(L10n.errandClose, symbol: "xmark", size: .toolbar) { rust.send(.closeErrand) }.materialInk()
        }
        .padding(.horizontal, Spacing.standard)
        .topBar()
    }

    private func title(_ errand: ErrandItem) -> some View {
        HStack(spacing: Spacing.standard) {
            Image(systemName: errand.symbol)
                .symbolOnGlass(errand.bot?.tint.color)
                .accessibilityHidden(true)
            Text(verbatim: errand.name).textRole(.body, weight: .semibold).materialInk().lineLimit(1).help(errand.name)
        }
    }

    private func menu(_ shown: ErrandItem) -> some View {
        Menu {
            ForEach(model.snapshot.errands.reversed(), id: \.id) { errand in
                Toggle(isOn: Binding(get: { errand.id == shown.id }, set: { _ in show(errand) })) {
                    Label(L10n.errandChoice(bot: errand.name, time: shortTime(errand.began)), systemImage: errand.symbol)
                    Text(errand.status(at: .now, needsUser: false))
                }
            }
        } label: {
            HStack(spacing: Spacing.small) {
                title(shown)
                Image(systemName: "chevron.down").textRole(.caption).materialInk().accessibilityHidden(true)
            }
        }
        .menuStyle(.bare())
        .menuIndicator(.hidden)
        .help(L10n.errandChoose)
    }

    private func show(_ errand: ErrandItem) {
        if let session = model.snapshot.session { rust.send(.showErrand(session: session, errand: errand.id)) }
    }

    private func status(of errand: ErrandItem) -> some View {
        let needsUser = model.snapshot.needsUser
        return HStack(spacing: Spacing.standard) {
            Group {
                switch errand.state {
                case .running where !needsUser: ProgressView().controlSize(.mini)
                case .running: Image(systemName: "exclamationmark.shield").foregroundStyle(ColorRole.warning)
                case .done: Image(systemName: "checkmark.circle.fill").foregroundStyle(ColorRole.success)
                case .stopped, .cutOff: Image(systemName: "stop.circle").foregroundStyle(ColorRole.secondaryText)
                case .failed: Image(systemName: "exclamationmark.circle.fill").foregroundStyle(ColorRole.danger)
                case .limited, .timedOut: Image(systemName: "clock.badge.exclamationmark").foregroundStyle(ColorRole.warning)
                }
            }
            .frame(width: Sizing.icon)
            .accessibilityHidden(true)
            ErrandText(errand: errand) { errand.status(at: $0, needsUser: needsUser) }
            Spacer(minLength: 0)
        }
        .textRole(.body)
        .padding(Spacing.medium)
    }

    private func talk(on errand: ErrandItem, in session: String) -> some View {
        GrowingScroll(restart: errand.id, list: model.list, session: session, errand: errand.id, rust: rust) { actions in
            VStack(alignment: .leading, spacing: Spacing.large) {
                VStack(alignment: .leading, spacing: Spacing.standard) {
                    Text(L10n.errandRequest)
                        .textRole(.caption)
                        .foregroundStyle(ColorRole.secondaryText)
                    Markdown(source: model.snapshot.request).equatable()
                }
                .padding(Spacing.medium)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Fill.hover, in: RoundedRectangle.rounded(Radius.floating))
                if let given = model.snapshot.given {
                    GivenChanges(given: given) {
                        actions.stay()
                        rust.send(.showGiven(session: session, errand: errand.id, on: !given.isOpen))
                    }
                }
                RowsView(list: model.list, actions: actions).equatable()
            }
            .padding(Spacing.large)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .id(errand.id)
    }
}

/// The changes that went with the request: how many, and on request which.
private struct GivenChanges: View {
    let given: GivenItem
    let toggle: () -> Void

    var body: some View {
        if given.count == 0 {
            Label(given.note, systemImage: "plus.forwardslash.minus")
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
        } else {
            VStack(alignment: .leading, spacing: Spacing.medium) {
                Button(action: toggle) {
                    HStack(spacing: Spacing.standard) {
                        Image(systemName: "plus.forwardslash.minus").accessibilityHidden(true)
                        Text(L10n.errandGivenFiles(count: Int(given.count)))
                        Image(systemName: "chevron.right")
                            .font(TextRole.caption.font(.semibold))
                            .rotationEffect(.degrees(given.isOpen ? 90 : 0))
                            .accessibilityHidden(true)
                    }
                    .textRole(.body)
                    .foregroundStyle(ColorRole.secondaryText)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.bare())
                .help(given.note)
                if given.isOpen {
                    note(given.note)
                    ForEach(given.files, id: \.path) { file($0) }
                }
            }
            .animation(.fade, value: given.isOpen)
        }
    }

    private func file(_ file: GivenFile) -> some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            HStack(spacing: Spacing.standard) {
                Text(verbatim: file.path).codeText().lineLimit(1).truncationMode(.middle).help(file.path)
                LineCounts(added: file.added, removed: file.removed).textRole(.caption)
            }
            if file.hunks.isEmpty {
                note(L10n.errandGivenNamed)
            } else {
                WorkResultView(result: .patch(hunks: file.hunks, hidden: 0, omitted: 0), isFull: false) {}
                if file.cut { note(L10n.errandGivenCut) }
            }
        }
    }

    private func note(_ text: String) -> some View {
        Text(text).textRole(.caption).foregroundStyle(ColorRole.secondaryText)
    }
}

/// Makes the panel with errands for view `view` from a JSON `ErrandsSnapshot`; returns a +1
/// retained NSView, or null if the snapshot cannot be read.
@_cdecl("redshift_ui_errands_view")
public func redshiftUIErrandsView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(ErrandsSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(viewID: view, model: ErrandsModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(ErrandsSnapshot.self, json, len) else { return false }
        model.apply(snapshot)
        return true
    }, content: { ErrandsScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
