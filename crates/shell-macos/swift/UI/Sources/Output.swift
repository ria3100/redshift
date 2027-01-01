// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import SwiftUI

private let inset: CGFloat = 8
/// How far from the end still counts as at the end.
private let endSlack: CGFloat = 24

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
    @ObservationIgnored private var font = TextSizes().codeNSFont()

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

    func apply(_ snapshot: TerminalSnapshot) {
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
        [.font: font, .foregroundColor: NSColor.labelColor]
    }

    /// The line at the top stays there.
    fileprivate func set(_ new: NSFont) {
        guard new != font, let storage = text.textStorage else { return }
        font = new
        guard storage.length > 0 else { return }
        isChanging = true
        defer { isChanging = false }
        let first = text.characterIndexForInsertion(at: CGPoint(x: inset, y: scroll.contentView.bounds.minY + inset))
        storage.addAttribute(.font, value: new, range: NSRange(location: 0, length: storage.length))
        if follows {
            scrollToEnd()
        } else if let layout = text.layoutManager, let container = text.textContainer {
            let glyphs = layout.glyphRange(forCharacterRange: NSRange(location: min(first, storage.length - 1), length: 1), actualCharacterRange: nil)
            let clip = scroll.contentView
            let line = layout.boundingRect(forGlyphRange: glyphs, in: container)
            clip.scroll(to: clip.constrainBoundsRect(CGRect(origin: CGPoint(x: 0, y: line.minY), size: clip.bounds.size)).origin)
            scroll.reflectScrolledClipView(clip)
        }
        top = scroll.contentView.bounds.minY
    }

    /// Keys go to the lines, which nobody can type into.
    func takeKeyboard() { text.window?.makeFirstResponder(text) }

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
        // Another size of the panel moves the end; only going up lets go of it.
        if isAtEnd { follows = true } else if bounds.minY < top { follows = false }
    }

    @objc private func resized() {
        guard follows, !isChanging else { return }
        isChanging = true
        scrollToEnd()
        isChanging = false
    }
}

struct LogView: NSViewRepresentable {
    let log: OutputLog

    func makeNSView(context: Context) -> NSScrollView { log.scroll }
    func updateNSView(_ view: NSScrollView, context: Context) { log.set(context.environment.textSizes.codeNSFont()) }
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

    var symbol: String {
        switch self {
        case .runs, .lingers: "play.circle"
        case .stops, .stopped: "stop.circle"
        case .stuck: "exclamationmark.triangle.fill"
        case .done: "checkmark.circle.fill"
        case .failed: "exclamationmark.circle.fill"
        }
    }
}
