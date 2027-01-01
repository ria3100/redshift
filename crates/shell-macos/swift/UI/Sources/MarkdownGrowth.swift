// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The blocks of a text that grows. They are those of the whole text, but what cannot change any more
// is not parsed again.

import Foundation

struct MarkdownGrowth {
    private var last = ""
    /// The bytes at the start that are finished, and their blocks.
    private var done = 0
    private var blocks: [MarkdownBlock] = []
    /// A part at the end can change what an earlier one means.
    private var needsWhole = false

    /// `text` is what it was the last time and more, or another one.
    mutating func read(_ text: String, canOpen: (URL) -> Bool = { _ in false }, file: (String, Bool) -> URL? = { _, _ in nil }, visible: (String) -> String? = { _ in nil }) -> [MarkdownBlock] {
        if !begins(text, with: last) { self = MarkdownGrowth() }
        last = text
        let rest = Array(text.utf8.dropFirst(done))
        if !needsWhole, let cut = lastCut(in: rest) {
            if cut > 0 {
                blocks += markdownBlocks(String(decoding: rest[..<cut], as: UTF8.self), canOpen: canOpen, file: file, visible: visible)
                done += cut
            }
            return blocks + markdownBlocks(String(decoding: rest[cut...], as: UTF8.self), canOpen: canOpen, file: file, visible: visible)
        }
        (needsWhole, blocks) = (true, [])
        return markdownBlocks(text, canOpen: canOpen, file: file, visible: visible)
    }
}

private func begins(_ text: String, with start: String) -> Bool {
    let same = text.utf8.withContiguousStorageIfAvailable { text in
        start.utf8.withContiguousStorageIfAvailable { start in
            start.isEmpty || (text.count >= start.count && memcmp(text.baseAddress!, start.baseAddress!, start.count) == 0)
        }
    }
    return (same ?? nil) ?? text.utf8.starts(with: start.utf8)
}

/// Where the last block begins that has nothing to do with what is before it: at a line without an
/// indent, after an empty one, that is neither in code or HTML nor in a list, or at an item that reads
/// the same as the first of a list. `nil` if there may be a definition of a link, which holds for the
/// whole text.
private func lastCut(in text: [UInt8]) -> Int? {
    var cut = 0
    var start = 0
    var isAfterEmpty = true
    /// Code that is in no list, and how it began.
    var fence: (mark: UInt8, count: Int)?
    var list = OpenList.none
    /// Until the next empty line this may be HTML, in which nothing else begins.
    var isInTag = false
    while start < text.count {
        let end = text[start...].firstIndex(of: UInt8(ascii: "\n")) ?? text.count
        let line = Line(text[start ..< end])
        defer { start = end + 1 }
        if let open = fence {
            if line.hasOtherEnd { return text[start...].mayDefine ? nil : cut }
            if line.closes(open) { fence = nil }
            isAfterEmpty = false
            continue
        }
        if line.mayDefine { return nil }
        if line.isEmpty {
            isAfterEmpty = true
            isInTag = false
            // An item that says nothing ends here.
            if case let .item(_, number, _, isEmpty: true) = list { list = number == nil ? .none : .unknown }
            continue
        }
        // From here on it is not known what belongs together.
        if line.isHard || (isInTag && (line.fence != nil || line.item != nil)) { return text[start...].mayDefine ? nil : cut }
        // The last line may still become something else, and one block of HTML joins the one before it.
        if isAfterEmpty, line.indent == 0, line.item == nil, !line.isTag, end < text.count, !line.beginsWithMark { cut = start }
        if line.isTag { isInTag = true }
        if let mark = line.fence {
            switch list {
            case .none: fence = mark
            case let .item(content, _, _, _) where line.indent >= content: break
            case .item: fence = mark
            case .unknown where line.indent == 0: fence = mark
            case .unknown: return text[start...].mayDefine ? nil : cut
            }
            if fence != nil { list = .none }
        } else {
            list = list.after(line, isAfterEmpty: isAfterEmpty)
            if line.indent == 0, end < text.count, let item = line.item, !item.isEmpty, list.counts(item.number) { cut = start }
        }
        isAfterEmpty = false
    }
    return cut
}

/// The outermost list, as far as it matters for whether code is in it.
private enum OpenList {
    case none
    /// What is indented by `content` is in its last item.
    case item(content: Int, number: Int?, mark: UInt8, isEmpty: Bool)
    case unknown

    /// Its last item has the number that it says, as only that of the first one counts.
    func counts(_ number: Int?) -> Bool { if case .item(_, number, _, _) = self { true } else { false } }

    func after(_ line: Line, isAfterEmpty: Bool) -> OpenList {
        if case let .item(content, number, mark, _) = self, line.indent >= content {
            return .item(content: content, number: number, mark: mark, isEmpty: false)
        }
        guard let item = line.item else {
            if line.isRule { return .unknown }
            // With an indent it may still be in an item.
            if case .unknown = self, line.indent > 0 { return .unknown }
            if isAfterEmpty { return .none }
            // A line of a paragraph can go on without an indent.
            if case .none = self { return .none }
            return .unknown
        }
        // In a paragraph these are only text.
        let needsList = item.isEmpty || (item.number ?? 1) != 1
        if needsList, !isAfterEmpty {
            guard case let .item(_, number, _, _) = self, (number != nil) == (item.number != nil), !item.isEmpty else { return .unknown }
        }
        // It may go on with the numbers of a list before it.
        if case .unknown = self, item.number != nil { return .unknown }
        var number = item.number
        if case let .item(_, last?, mark, _) = self, mark == item.mark { number = last + 1 }
        return .item(content: item.content, number: number, mark: item.mark, isEmpty: item.isEmpty)
    }
}

private struct Line {
    let bytes: ArraySlice<UInt8>
    let indent: Int
    let hasTab: Bool

    init(_ all: ArraySlice<UInt8>) {
        let space = all.prefix { $0 == UInt8(ascii: " ") || $0 == UInt8(ascii: "\t") }
        bytes = all.dropFirst(space.count)
        indent = space.count
        hasTab = space.contains(UInt8(ascii: "\t"))
    }

    var isEmpty: Bool { bytes.isEmpty }
    var mayDefine: Bool { bytes.mayDefine }

    /// A tab is as wide as it has to be, some HTML goes on after an empty line, and some lines end otherwise.
    var isHard: Bool {
        (hasTab && indent < 4) || (isTag && goesOn) || hasOtherEnd
    }

    var hasOtherEnd: Bool { bytes.contains(UInt8(ascii: "\r")) }

    var isTag: Bool { indent < 4 && bytes.first == UInt8(ascii: "<") }

    private var goesOn: Bool {
        let name = bytes.dropFirst().prefix(8).map { $0 | 0x20 }
        return bytes.count < 2 || [UInt8(ascii: "!"), UInt8(ascii: "?")].contains(bytes[bytes.startIndex + 1])
            || ["pre", "script", "style", "textarea"].contains { name.starts(with: $0.utf8) }
    }

    /// Which is left out only at the very start.
    var beginsWithMark: Bool { bytes.starts(with: [0xEF, 0xBB, 0xBF]) }

    private func count(of mark: UInt8) -> Int { bytes.prefix { $0 == mark }.count }

    var fence: (mark: UInt8, count: Int)? {
        guard indent < 4, let mark = bytes.first, mark == UInt8(ascii: "`") || mark == UInt8(ascii: "~") else { return nil }
        let count = count(of: mark)
        if count < 3 || (mark == UInt8(ascii: "`") && bytes.dropFirst(count).contains(mark)) { return nil }
        return (mark, count)
    }

    func closes(_ open: (mark: UInt8, count: Int)) -> Bool {
        let count = count(of: open.mark)
        return indent < 4 && count >= open.count && bytes.dropFirst(count).allSatisfy { $0 == UInt8(ascii: " ") || $0 == UInt8(ascii: "\t") }
    }

    var isRule: Bool {
        guard let mark = bytes.first, mark == UInt8(ascii: "-") || mark == UInt8(ascii: "*") || mark == UInt8(ascii: "_") else { return false }
        return bytes.count { $0 == mark } >= 3 && bytes.allSatisfy { $0 == mark || $0 == UInt8(ascii: " ") || $0 == UInt8(ascii: "\t") }
    }

    /// `content` is where what it says begins.
    var item: (content: Int, number: Int?, mark: UInt8, isEmpty: Bool)? {
        guard let first = bytes.first, !isRule else { return nil }
        let digits = bytes.prefix { $0 >= UInt8(ascii: "0") && $0 <= UInt8(ascii: "9") }
        var width = 1
        var itemMark = first
        if digits.isEmpty {
            guard [UInt8(ascii: "-"), UInt8(ascii: "*"), UInt8(ascii: "+")].contains(first) else { return nil }
        } else {
            guard let mark = bytes.dropFirst(digits.count).first, mark == UInt8(ascii: ".") || mark == UInt8(ascii: ")") else { return nil }
            width += digits.count
            itemMark = mark
        }
        let rest = bytes.dropFirst(width)
        let space = rest.prefix { $0 == UInt8(ascii: " ") }.count
        guard rest.isEmpty || space > 0 || rest.first == UInt8(ascii: "\t") else { return nil }
        let isEmpty = space == rest.count
        let number = digits.isEmpty ? nil : Int(String(decoding: digits, as: UTF8.self)) ?? 0
        return (indent + width + (isEmpty || space > 4 ? 1 : max(space, 1)), number, itemMark, isEmpty)
    }
}

extension ArraySlice<UInt8> {
    /// Also in a quote or an item.
    fileprivate var mayDefine: Bool {
        var before: UInt8 = 0
        for byte in self {
            if byte == UInt8(ascii: ":"), before == UInt8(ascii: "]") { return true }
            before = byte
        }
        return false
    }
}
