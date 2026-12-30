// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import SwiftUI

private let inset: CGFloat = 8
/// How far from the end still counts as at the end.
private let endSlack: CGFloat = 24

@Observable
final class OutputModel {
    private(set) var snapshot: OutputSnapshot
    let log = OutputLog()

    init(_ snapshot: OutputSnapshot) {
        self.snapshot = snapshot
        log.apply(snapshot)
    }

    func apply(_ new: OutputSnapshot) {
        snapshot = new
        log.apply(new)
    }

    var shown: RunItem? { snapshot.runs.first { $0.id == snapshot.shown } }
}

/// The lines of one run in a text view, which stays at their end until the user scrolls up. Only
/// what changed is touched, so that much output does not hold up the screen.
@Observable
final class OutputLog {
    @ObservationIgnored fileprivate let scroll = NSTextView.scrollableTextView()
    @ObservationIgnored private var run: String?
    /// The number of the first line.
    @ObservationIgnored private var start: UInt64 = 0
    /// Of each line, in UTF-16 units and without its end.
    @ObservationIgnored private var lengths: [Int] = []
    @ObservationIgnored private var top: CGFloat = 0
    @ObservationIgnored private var isChanging = false
    private(set) var follows = true

    init() {
        text.isEditable = false
        text.isRichText = false
        text.drawsBackground = false
        text.textContainerInset = NSSize(width: inset, height: inset)
        text.layoutManager?.allowsNonContiguousLayout = true
        text.setAccessibilityLabel(L10n.operationOutput)
        scroll.drawsBackground = false
        scroll.contentView.postsBoundsChangedNotifications = true
        text.postsFrameChangedNotifications = true
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        center.addObserver(self, selector: #selector(resized), name: NSView.frameDidChangeNotification, object: text)
    }

    private var text: NSTextView {
        guard let view = scroll.documentView as? NSTextView else { fatalError("the scroll view was made with a text view") }
        return view
    }

    func apply(_ snapshot: OutputSnapshot) {
        guard let storage = text.textStorage else { return }
        isChanging = true
        defer { isChanging = false }
        let isSame = snapshot.shown == run && snapshot.from >= start && snapshot.from <= start + UInt64(lengths.count)
        storage.beginEditing()
        if !isSame {
            if snapshot.shown != run { follows = true }
            run = snapshot.shown
            storage.setAttributedString(NSAttributedString())
            lengths = []
            start = snapshot.from
        }
        let kept = Int(snapshot.from - start)
        let end = length(of: lengths.prefix(kept))
        // The last line has no end yet.
        let isOpen = end > storage.length
        if end < storage.length || !snapshot.lines.isEmpty {
            let at = min(end, storage.length)
            storage.replaceCharacters(
                in: NSRange(location: at, length: storage.length - at),
                with: NSAttributedString(string: (isOpen ? "\n" : "") + snapshot.lines.joined(separator: "\n"), attributes: attributes)
            )
        }
        lengths = lengths.prefix(kept) + snapshot.lines.map(\.utf16.count)
        storage.endEditing()
        cut(to: snapshot.first, in: storage)
        if follows { scrollToEnd() }
        top = scroll.contentView.bounds.minY
    }

    /// Lets go of lines at the start; what the user reads stays where it is.
    private func cut(to first: UInt64, in storage: NSTextStorage) {
        guard first > start else { return }
        let gone = min(Int(first - start), lengths.count)
        let range = NSRange(location: 0, length: min(length(of: lengths.prefix(gone)), storage.length))
        var height: CGFloat = 0
        if !follows, let layout = text.layoutManager, let container = text.textContainer, range.length > 0 {
            height = layout.boundingRect(forGlyphRange: layout.glyphRange(forCharacterRange: range, actualCharacterRange: nil), in: container).height
        }
        storage.deleteCharacters(in: range)
        lengths.removeFirst(gone)
        start = first
        if height > 0 {
            let clip = scroll.contentView
            clip.scroll(to: NSPoint(x: 0, y: max(clip.bounds.minY - height, 0)))
            scroll.reflectScrolledClipView(clip)
        }
    }

    /// Each line with its end.
    private func length(of lines: ArraySlice<Int>) -> Int { lines.reduce(0) { $0 + $1 + 1 } }

    private var attributes: [NSAttributedString.Key: Any] {
        [.font: NSFont.monospacedSystemFont(ofSize: TextRole.caption.size, weight: .regular), .foregroundColor: NSColor.labelColor]
    }

    func jump() {
        follows = true
        isChanging = true
        scrollToEnd()
        isChanging = false
    }

    private func scrollToEnd() {
        text.scrollRangeToVisible(NSRange(location: text.string.utf16.count, length: 0))
    }

    @objc private func scrolled() {
        let bounds = scroll.contentView.bounds
        defer { top = bounds.minY }
        guard !isChanging, bounds.minY != top else { return }
        let isAtEnd = bounds.maxY >= text.frame.maxY - endSlack
        // A wider or narrower panel moves the end; only going up lets go of it.
        if isAtEnd { follows = true } else if bounds.minY < top { follows = false }
    }

    @objc private func resized() {
        guard follows, !isChanging else { return }
        isChanging = true
        scrollToEnd()
        isChanging = false
    }
}

private struct LogView: NSViewRepresentable {
    let log: OutputLog

    func makeNSView(context: Context) -> NSScrollView { log.scroll }
    func updateNSView(_ view: NSScrollView, context: Context) {}
}

struct OutputScreen: View {
    let model: OutputModel
    let rust: RustBridge

    var body: some View {
        VStack(spacing: 0) {
            topBar.needsHost()
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .needsHost()
                .panel()
                .padding([.trailing, .bottom], Spacing.standard)
        }
        .ignoresSafeArea()
    }

    private var topBar: some View {
        HStack(spacing: Spacing.standard) {
            if model.snapshot.runs.count > 1 {
                runMenu
            } else {
                title(model.shown?.name ?? L10n.operationOutput)
            }
            Spacer(minLength: 0)
            if let run = model.shown, let session = model.snapshot.session {
                if run.canRunAgain {
                    IconButton(L10n.operationAgain, symbol: "arrow.clockwise", size: .toolbar) {
                        rust.send(.runAgain(session: session, run: run.id))
                    }
                    .materialInk()
                }
                if run.state.isActive {
                    IconButton(L10n.operationStop, symbol: "stop.fill", size: .toolbar) {
                        rust.send(.stopRun(session: session, run: run.id))
                    }
                    .disabled(run.state == .stops)
                    .materialInk()
                }
            }
            IconButton(L10n.operationOutputClose, symbol: "xmark", size: .toolbar, tooltip: L10n.operationOutputClose + " (⇧⌘D)") {
                rust.send(.toggleOutput)
            }
            .materialInk()
        }
        .padding(.horizontal, Spacing.standard)
        .topBar()
    }

    private func title(_ text: String) -> some View {
        Text(verbatim: text).textRole(.body, weight: .semibold).materialInk().lineLimit(1).help(text)
    }

    private var runMenu: some View {
        Menu {
            ForEach(model.snapshot.runs, id: \.id) { run in
                Toggle(isOn: Binding(get: { run.id == model.snapshot.shown }, set: { _ in show(run) })) {
                    Text(verbatim: run.name)
                    Text(run.state.title)
                }
            }
        } label: {
            HStack(spacing: Spacing.small) {
                title(model.shown?.name ?? "")
                Image(systemName: "chevron.down").textRole(.caption).materialInk().accessibilityHidden(true)
            }
        }
        .menuStyle(.bare())
        .menuIndicator(.hidden)
        .help(L10n.operationOutputChoose)
    }

    private func show(_ run: RunItem) {
        if let session = model.snapshot.session { rust.send(.showRun(session: session, run: run.id)) }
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
        } else if let project = model.snapshot.project {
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

/// How a run goes, and what can be done with it.
private struct RunHeader: View {
    let run: RunItem
    let session: String
    let send: (Action) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            HStack(spacing: Spacing.standard) {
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
            Text(verbatim: run.command)
                .codeText()
                .foregroundStyle(ColorRole.secondaryText)
                .lineLimit(2)
                .truncationMode(.tail)
                .textSelection(.enabled)
                .help(run.command)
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
        }
        .padding(Spacing.medium)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func status(_ seconds: Double) -> some View {
        Text([run.state.title, run.result, spokenDuration(Int(seconds))].compactMap(\.self).joined(separator: " · "))
            .monospacedDigit()
            .fixedSize(horizontal: false, vertical: true)
    }
}

extension RunState {
    var isActive: Bool {
        switch self {
        case .runs, .lingers, .stops, .stuck: true
        case .done, .failed, .stopped: false
        }
    }

    var title: String {
        switch self {
        case .runs: L10n.operationStateRuns
        case .lingers: L10n.operationStateLingers
        case .stops: L10n.operationStateStops
        case .stuck: L10n.operationStateStuck
        case .done: L10n.operationStateDone
        case .failed: L10n.operationStateFailed
        case .stopped: L10n.operationStateStopped
        }
    }

    fileprivate var symbol: String {
        switch self {
        case .runs, .lingers: "play.circle"
        case .stops, .stopped: "stop.circle"
        case .stuck: "exclamationmark.triangle.fill"
        case .done: "checkmark.circle.fill"
        case .failed: "exclamationmark.circle.fill"
        }
    }

    fileprivate var color: Color {
        switch self {
        case .runs, .lingers, .stops, .stopped: ColorRole.secondaryText
        case .stuck: ColorRole.warning
        case .done: ColorRole.success
        case .failed: ColorRole.danger
        }
    }
}

/// Makes the output panel for view `view` from a JSON `OutputSnapshot`; returns a +1 retained
/// NSView, or null if the snapshot cannot be read.
@_cdecl("redshift_ui_output_view")
public func redshiftUIOutputView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(OutputSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(viewID: view, model: OutputModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(OutputSnapshot.self, json, len) else { return false }
        model.apply(snapshot)
        return true
    }, content: { OutputScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
