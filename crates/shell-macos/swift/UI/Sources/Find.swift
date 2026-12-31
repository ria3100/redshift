// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Looking for a text in the conversation. The host finds it and says where the user is; this has the
// field, and marks what shows.

import AppKit
import DesignSystem
import RedshiftUIBridge
import SwiftUI

private let barWidth: CGFloat = 320
/// How much of the conversation the bar covers.
let findBarRoom = Spacing.large + Sizing.floatingBar
/// Until what is typed counts as a whole.
private let typingTime = Duration.seconds(0.15)
private let otherFill = 0.35
/// There are seldom more in one text.
private let usualRoom = 32

/// Where a text is in a row, for its views.
nonisolated struct FindMark: Hashable {
    let text: String
    let row: UInt32
    /// The one that the user is at, if it is in this row.
    let nth: Int?
    /// How many are in the row before the part that this is for.
    var before = 0

    func after(_ before: Int) -> FindMark { FindMark(text: text, row: row, nth: nth, before: before) }

    /// The one that the user is at, counted in the part.
    var here: Int? { nth.map { $0 - before } }
}

/// Where the text is, by the rule that the host counts by.
func findRanges(of text: String, in whole: String) -> [NSRange] {
    let text = Array(text.utf8), whole = Array(whole.utf8)
    var room = usualRoom
    while true {
        var count = 0
        let places = [(UInt32, UInt32)](unsafeUninitializedCapacity: room) { places, filled in
            count = redshift_ui_places(text, text.count, whole, whole.count, places.baseAddress, room)
            filled = min(count, room)
        }
        if count <= room { return places.map { NSRange(location: Int($0.0), length: Int($0.1)) } }
        room = count
    }
}

extension AttributedString {
    func marking(_ mark: FindMark?) -> AttributedString {
        guard let mark else { return self }
        var marked = self
        for (index, range) in findRanges(of: mark.text, in: String(characters)).enumerated() {
            guard let range = Range(range, in: marked) else { continue }
            let isCurrent = index == mark.here
            marked[range].backgroundColor = isCurrent ? .orange : .yellow.opacity(otherFill)
            if isCurrent { marked[range].foregroundColor = .black }
        }
        return marked
    }
}

extension EnvironmentValues {
    /// What the user goes to was drawn, and can be scrolled to by its mark.
    @Entry var onFound: (FindMark) -> Void = { _ in }
}

extension View {
    /// Can be scrolled to where the user is in `text`, which this draws.
    @ViewBuilder
    func findAnchor(_ mark: FindMark?, in text: String, byLine: Bool = false) -> some View {
        if let mark, let nth = mark.here {
            let ranges = findRanges(of: mark.text, in: text)
            if ranges.indices.contains(nth) {
                overlay { FindAnchor(mark: mark.after(0), part: part(of: ranges[nth].location, in: text as NSString, byLine: byLine)) }
            } else {
                self
            }
        } else {
            self
        }
    }

    private func part(of place: Int, in text: NSString, byLine: Bool) -> CGFloat {
        guard byLine else { return CGFloat(place) / CGFloat(max(text.length, 1)) }
        let lines = { (text: String) in CGFloat(text.utf8.count { $0 == 10 }) }
        return (lines(text.substring(to: place)) + 0.5) / (lines(text as String) + 1)
    }

    /// Frames the row that the user is at. The host may read a text otherwise than what is drawn, and
    /// then this is all that shows where it is.
    func findFrame(_ mark: FindMark?, count: Int) -> some View {
        overlay {
            if let mark, let nth = mark.nth {
                RoundedRectangle.rounded(Radius.floating).stroke(.orange, lineWidth: 1.5).padding(-Spacing.small)
                    .allowsHitTesting(false)
                if nth >= count { FindAnchor(mark: mark, part: 0) }
            }
        }
    }
}

/// Is `part` of the way down what it lies over.
private struct FindAnchor: View {
    let mark: FindMark
    let part: CGFloat
    @Environment(\.onFound) private var onFound

    var body: some View {
        GeometryReader { area in
            VStack(spacing: 0) {
                Color.clear.frame(height: max(area.size.height * part, 0))
                Color.clear.frame(height: 1)
                    .id(mark)
                    .onAppear { onFound(mark) }
                    .onChange(of: mark) { onFound(mark) }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// The search in the conversation that shows.
@Observable
final class Finder {
    private(set) var isOpen = false
    var text = "" { didSet { if text != oldValue { typed() } } }
    /// What the host found, maybe for what was typed before.
    private(set) var item: FindItem?
    @ObservationIgnored weak var field: NSTextField? { didSet { focus() } }
    @ObservationIgnored private var typing: Task<Void, Never>?
    @ObservationIgnored private var session = ""
    @ObservationIgnored private weak var list: RowList?
    @ObservationIgnored private let send: (Action) -> Void

    init(send: @escaping (Action) -> Void) { self.send = send }

    /// Takes the keys to the field. What is in it is selected, so that typing replaces it.
    func open(in list: RowList, of session: String) {
        self.list = list
        self.session = session
        guard !isOpen else { return focus() }
        isOpen = true
        look()
    }

    func go(forward: Bool) {
        guard isOpen, !text.isEmpty else { return focus() }
        guard typing == nil else { return look() }
        send(.findBeside(session: session, forward: forward))
        // The only one is gone to again, as the user may have scrolled away.
        if item?.total == 1 { list?.seekAgain() }
    }

    func close() {
        guard isOpen else { return }
        end()
        send(.find(session: session, text: "", near: 0))
        MessageEditor.focusChat()
    }

    /// The user went to another conversation, where the host looks for nothing.
    func end() {
        typing?.cancel()
        typing = nil
        isOpen = false
        item = nil
        list?.find(nil, at: nil)
    }

    /// Has the host look for what is typed.
    func look() {
        typing?.cancel()
        typing = nil
        guard isOpen, let list else { return }
        send(.find(session: session, text: text, near: list.lastSeen))
    }

    func apply(_ new: FindItem?) {
        guard isOpen, let new, new.text == text, new != item else { return }
        // One that an answer brought does not take the user away from where they are.
        let comesByItself = new.text == item?.text && item?.at == nil
        let isMoved = !comesByItself && (new.text != item?.text || new.at?.row != item?.at?.row || new.at?.nth != item?.at?.nth)
        item = new
        list?.find(new.text, at: new.at, goes: isMoved)
        guard isMoved else { return }
        let place = new.at.map { L10n.findCountSpoken(at: Int($0.number), total: Int(new.total)) } ?? L10n.findNone
        let said = new.at.flatMap { list?.found($0) }
        AccessibilityNotification.Announcement([place, said].compactMap(\.self).joined(separator: ", ")).post()
    }

    private func typed() {
        typing?.cancel()
        typing = nil
        guard isOpen else { return }
        if text.isEmpty {
            item = nil
            list?.find(nil, at: nil)
            return look()
        }
        typing = Task { [weak self] in
            try? await Task.sleep(for: typingTime)
            if !Task.isCancelled { self?.look() }
        }
    }

    private func focus() {
        guard let field else { return }
        DispatchQueue.main.async { field.selectText(nil) }
    }
}

struct FindBar: View {
    let finder: Finder
    @State private var isFocused = false

    var body: some View {
        @Bindable var finder = finder
        HStack(spacing: Spacing.small) {
            TextInput(
                text: $finder.text, label: L10n.findField, placeholder: L10n.findField, onlyAccepted: true,
                onCommand: press,
                onFocusChange: { isFocused = $0 },
                onMake: { finder.field = $0 }
            )
            if let item = finder.item, item.text == finder.text {
                Text(item.at.map { L10n.findCount(at: Int($0.number), total: Int(item.total)) } ?? L10n.findNone)
                    .textRole(.caption)
                    .monospacedDigit()
                    .foregroundStyle(ColorRole.secondaryText)
                    .fixedSize()
                    .accessibilityLabel(item.at.map { L10n.findCountSpoken(at: Int($0.number), total: Int(item.total)) } ?? L10n.findNone)
            }
            HStack(spacing: 0) {
                IconButton(L10n.menuFindPrevious, symbol: "chevron.up", tooltip: L10n.menuFindPrevious + " (⇧⌘G)") { finder.go(forward: false) }
                    .disabled(!hasAny)
                IconButton(L10n.menuFindNext, symbol: "chevron.down", tooltip: L10n.menuFindNext + " (⌘G)") { finder.go(forward: true) }
                    .disabled(!hasAny)
                IconButton(L10n.findClose, symbol: "xmark") { finder.close() }
            }
        }
        .padding(.leading, Spacing.medium)
        .padding(.trailing, Spacing.small)
        .frame(height: Sizing.floatingBar)
        .floatingGlass(.reading, in: Capsule())
        .focusRing(isFocused, in: Capsule())
        .frame(maxWidth: barWidth)
        .padding(Spacing.large)
        .accessibilityElement(children: .contain)
    }

    private var hasAny: Bool { finder.item?.at != nil }

    private func press(_ command: Selector) -> Bool {
        switch command {
        case #selector(NSResponder.insertNewline(_:)):
            finder.go(forward: NSApp.currentEvent?.modifierFlags.contains(.shift) != true)
        case #selector(NSResponder.cancelOperation(_:)): finder.close()
        default: return false
        }
        return true
    }
}

/// Looks for a text in the chat `host` is: 0 opens the field or selects what is in it, 1 goes to the
/// next place, 2 to the one before.
@_cdecl("redshift_ui_find")
public func redshiftUIFind(_ host: UnsafeMutableRawPointer?, _ step: UInt8) {
    model(ChatModel.self, of: host)?.find(step)
}
