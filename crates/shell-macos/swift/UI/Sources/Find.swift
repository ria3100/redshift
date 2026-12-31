// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Looking for a text. The host finds it and says where the user is; this has the field, and marks
// what shows in the conversation.

import AppKit
import DesignSystem
import RedshiftUIBridge
import SwiftUI

private let barWidth: CGFloat = 320
/// How much of the conversation the bar covers.
let findBarRoom = Spacing.large + Sizing.floatingBar
/// Until what is typed counts as a whole.
private let typingTime = Duration.seconds(0.15)
/// Shows beside what is found at the edge of what scrolls sideways: about one character.
private let sideRoom = TextRole.body.size
/// There are seldom more in one text.
private let usualRoom = 32

/// Where a text is in a row, for its views.
nonisolated struct FindMark: Hashable {
    /// How strong the color is of those where the user is not.
    static let otherFill = 0.35
    let text: String
    let row: UInt32
    /// The one that the user is at, if it is in this row.
    let nth: Int?
    /// Counts how often the user went somewhere, so that going to the same place is news.
    var turn = 0
    /// How many are in the row before the part that this is for.
    var before = 0

    func after(_ before: Int) -> FindMark { FindMark(text: text, row: row, nth: nth, turn: turn, before: before) }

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
            marked[range].backgroundColor = isCurrent ? .orange : .yellow.opacity(FindMark.otherFill)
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

    /// The same for a table, whose rows are as high as each other. `marks` are those of its cells. What
    /// is within something that scrolls sideways cannot be scrolled to from outside.
    @ViewBuilder
    func findAnchor(_ marks: [FindMark?], inRows rows: [[String]]) -> some View {
        let cells = rows.enumerated().flatMap { row, texts in texts.map { (row, $0) } }
        let here = zip(marks, cells).first { mark, cell in
            guard let mark, let nth = mark.here, nth >= 0 else { return false }
            return nth < findRanges(of: mark.text, in: cell.1).count
        }
        if let (mark, cell) = here, let mark {
            overlay { FindAnchor(mark: mark.after(0), part: (CGFloat(cell.0) + 0.5) / CGFloat(rows.count)) }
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

/// Scrolls sideways, and by itself to where the user is in what it has, marked by `findSide`.
struct FindScroll<Content: View>: View {
    let mark: FindMark?
    @ViewBuilder let content: Content

    var body: some View {
        ScrollViewReader { reader in
            ScrollView(.horizontal, showsIndicators: false) { content }
                .onAppear { go(reader) }
                .onChange(of: mark) { go(reader) }
        }
    }

    private func go(_ reader: ScrollViewProxy) {
        guard mark?.nth != nil else { return }
        // It has to be laid out first.
        DispatchQueue.main.async { reader.scrollTo(FindSide.here) }
    }
}

private enum FindSide { case here }

extension View {
    /// Lets `FindScroll` go to where the user is in `text`, which this draws without wrapping it.
    func findSide(_ mark: FindMark?, in text: AttributedString) -> some View {
        overlay(alignment: .topLeading) {
            if let side = side(mark, in: text) {
                HStack(spacing: 0) {
                    Text(side.before)
                    Text(side.found).padding(.horizontal, sideRoom).id(FindSide.here)
                }
                .fixedSize()
                .padding(.leading, -sideRoom)
                .hidden()
                .allowsHitTesting(false)
                .accessibilityHidden(true)
            }
        }
    }

    /// What is found, and what comes before it in its line.
    private func side(_ mark: FindMark?, in text: AttributedString) -> (before: AttributedString, found: AttributedString)? {
        guard let mark, let nth = mark.here else { return nil }
        let ranges = findRanges(of: mark.text, in: String(text.characters))
        guard ranges.indices.contains(nth), let range = Range(ranges[nth], in: text) else { return nil }
        let characters = text.characters
        let line = characters[..<range.lowerBound].lastIndex(where: \.isNewline).map { characters.index(after: $0) } ?? text.startIndex
        return (AttributedString(text[line ..< range.lowerBound]), AttributedString(text[range]))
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

/// What a `FindBar` looks for a text in.
protocol Findable: AnyObject {
    /// Has the host look for `text`, from where the user is, or for nothing if it is empty.
    func look(for text: String)
    /// Goes to the next place, or to the one before.
    func go(forward: Bool)
    /// Marks nothing any more.
    func clear()
    /// The user closed the bar.
    func takeKeyboard()
}

/// How often a text is there, and which of them the user is at, counted from 1.
struct FindCount: Equatable {
    let text: String
    let at: Int?
    let total: Int
}

/// What a `FindBar` shows, and what the user does there.
@Observable
final class Finder {
    /// Says what is searched.
    let label: String
    private(set) var isOpen = false
    var text = "" { didSet { if text != oldValue { typed() } } }
    /// Maybe of what was typed before.
    private(set) var count: FindCount?
    @ObservationIgnored weak var searched: Findable?
    /// Whether the field has the keyboard, whenever that changes.
    @ObservationIgnored var onFocus: (Bool) -> Void = { _ in }
    @ObservationIgnored weak var field: NSTextField? { didSet { focus() } }
    @ObservationIgnored private var typing: Task<Void, Never>?

    init(label: String) { self.label = label }

    /// Takes the keys to the field. What is in it is selected, so that typing replaces it.
    func open() {
        guard !isOpen else { return focus() }
        isOpen = true
        look()
    }

    func go(forward: Bool) {
        guard isOpen, !text.isEmpty else { return focus() }
        guard typing == nil else { return look() }
        searched?.go(forward: forward)
    }

    func close() {
        guard isOpen else { return }
        end()
        searched?.look(for: "")
        searched?.takeKeyboard()
    }

    /// What was searched is not there any more.
    func end() {
        typing?.cancel()
        typing = nil
        isOpen = false
        clear()
    }

    /// Has the host look for what is typed.
    func look() {
        typing?.cancel()
        typing = nil
        if isOpen { searched?.look(for: text) }
    }

    func show(_ new: FindCount) { if count != new { count = new } }

    /// The user came to a place: `text` is there.
    func announce(_ text: String?) {
        guard let count else { return }
        AccessibilityNotification.Announcement([count.spoken, text].compactMap(\.self).joined(separator: ", ")).post()
    }

    private func clear() {
        count = nil
        searched?.clear()
    }

    private func typed() {
        typing?.cancel()
        typing = nil
        guard isOpen else { return }
        if text.isEmpty {
            clear()
            return look()
        }
        typing = Task { [weak self] in
            try? await Task.sleep(for: typingTime)
            if !Task.isCancelled { self?.look() }
        }
    }

    private func focus() {
        guard let field else { return }
        DispatchQueue.main.async {
            // The field only says that it has the keyboard if it is given that. Then its text is selected too.
            if field.currentEditor() == nil { field.window?.makeFirstResponder(field) } else { field.selectText(nil) }
        }
    }
}

extension FindCount {
    fileprivate var shown: String { at.map { L10n.findCount(at: $0, total: total) } ?? L10n.findNone }
    fileprivate var spoken: String { at.map { L10n.findCountSpoken(at: $0, total: total) } ?? L10n.findNone }
}

/// The search in the conversation that shows.
final class ChatSearch: Findable {
    let finder = Finder(label: L10n.findField)
    /// What the host found, maybe for what was typed before.
    private var item: FindItem?
    private var session = ""
    private weak var list: RowList?
    private let send: (Action) -> Void

    init(send: @escaping (Action) -> Void) {
        self.send = send
        finder.searched = self
    }

    func open(in list: RowList, of session: String) {
        self.list = list
        self.session = session
        finder.open()
    }

    func look(for text: String) {
        guard let list else { return }
        send(.find(session: session, text: text, near: list.lastSeen))
    }

    func go(forward: Bool) {
        send(.findBeside(session: session, forward: forward))
        // The only one is gone to again, as the user may have scrolled away.
        if item?.total == 1 { list?.seekAgain() }
    }

    func clear() {
        item = nil
        list?.find(nil, at: nil)
    }

    func takeKeyboard() { MessageEditor.focusChat() }

    func apply(_ new: FindItem?) {
        guard finder.isOpen, let new, new.text == finder.text, new != item else { return }
        // One that an answer brought does not take the user away from where they are.
        let comesByItself = new.text == item?.text && item?.at == nil
        let isMoved = !comesByItself && (new.text != item?.text || new.at?.row != item?.at?.row || new.at?.nth != item?.at?.nth)
        item = new
        list?.find(new.text, at: new.at, goes: isMoved)
        finder.show(FindCount(text: new.text, at: new.at.map { Int($0.number) }, total: Int(new.total)))
        if isMoved { finder.announce(new.at.flatMap { list?.found($0) }) }
    }
}

struct FindBar: View {
    let finder: Finder
    @State private var isFocused = false

    var body: some View {
        @Bindable var finder = finder
        HStack(spacing: Spacing.small) {
            TextInput(
                text: $finder.text, label: finder.label, placeholder: finder.label,
                onAccept: finder.look,
                onCommand: press,
                onFocusChange: {
                    isFocused = $0
                    finder.onFocus($0)
                },
                onMake: { finder.field = $0 }
            )
            if let count = finder.count, count.text == finder.text {
                Text(count.shown)
                    .textRole(.caption)
                    .monospacedDigit()
                    .foregroundStyle(ColorRole.secondaryText)
                    .fixedSize()
                    .accessibilityLabel(count.spoken)
            }
            HStack(spacing: 0) {
                IconButton(L10n.menuFindPrevious, symbol: "chevron.up", tooltip: Shortcut.findPrevious.after(L10n.menuFindPrevious)) { finder.go(forward: false) }
                    .disabled(!hasAny)
                IconButton(L10n.menuFindNext, symbol: "chevron.down", tooltip: Shortcut.findNext.after(L10n.menuFindNext)) { finder.go(forward: true) }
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

    private var hasAny: Bool { finder.count?.at != nil }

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
