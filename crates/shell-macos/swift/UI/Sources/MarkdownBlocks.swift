// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What an agent writes, as blocks. Foundation parses the Markdown; this puts the pieces it marks
// into blocks.

import Foundation

nonisolated struct MarkdownBlock: Equatable {
    enum Kind: Equatable {
        case paragraph
        case heading(Int)
        case code
        case item(marker: String, depth: Int, first: Bool)
        case quote
        case rule
        /// Rows of cells, the first of them the header.
        case table([[AttributedString]])
    }

    var kind: Kind
    var text = AttributedString()

    /// What a code block says.
    var code: String? { kind == .code ? String(text.characters).trimmingCharacters(in: .newlines) : nil }

    /// Each that is drawn on its own.
    var texts: [String] {
        if let code { return [code] }
        if case let .table(rows) = kind { return rows.flatMap { $0.map { String($0.characters) } } }
        return [String(text.characters)]
    }
}

/// A link that cannot be opened becomes text, which reads the same. `file` gives the link to the file that
/// the address of another leads to (`true`), or that code in a sentence means. `visible` gives a text with its
/// hidden characters as codes, or `nil` if it has none; blocks of code keep theirs.
func markdownBlocks(_ source: String, canOpen: (URL) -> Bool = { _ in false }, file: (String, Bool) -> URL? = { _, _ in nil }, visible: (String) -> String? = { _ in nil }) -> [MarkdownBlock] {
    let options = AttributedString.MarkdownParsingOptions(
        interpretedSyntax: .full, failurePolicy: .returnPartiallyParsedIfPossible
    )
    guard let parsed = try? AttributedString(markdown: source, options: options) else {
        return [MarkdownBlock(kind: .paragraph, text: AttributedString(visible(source) ?? source))]
    }
    // Markdown can also write a character as its number or name (`&#x202E;`).
    let mayHide = source.utf8.contains(UInt8(ascii: "&")) || visible(source) != nil
    var blocks: [MarkdownBlock] = []
    var lastBlock: Int?
    var lastItem: Int?
    for run in parsed.runs {
        var piece = AttributedString(parsed[run.range])
        piece.presentationIntent = nil
        if let link = piece.link {
            if !canOpen(link) { piece.link = file(link.absoluteString, true) }
        } else if piece.inlinePresentationIntent?.contains(.code) == true {
            piece.link = file(String(piece.characters), false)
        }
        let isInCodeBlock = if case .codeBlock? = run.presentationIntent?.components.first?.kind { true } else { false }
        if mayHide, !isInCodeBlock, let shown = visible(String(piece.characters)) {
            piece = AttributedString(shown, attributes: piece.runs.first?.attributes ?? AttributeContainer())
        }
        guard let parts = run.presentationIntent?.components, let leaf = parts.first else {
            blocks.append(MarkdownBlock(kind: .paragraph, text: piece))
            lastBlock = nil
            continue
        }
        if let table = parts.first(where: { if case .table = $0.kind { true } else { false } }) {
            let isNew = table.identity != lastBlock
            if isNew { blocks.append(MarkdownBlock(kind: .table([]))) }
            lastBlock = table.identity
            guard case .table(var rows)? = blocks.last?.kind else { continue }
            var row = 0
            var column = 0
            for part in parts {
                switch part.kind {
                case let .tableRow(rowIndex): row = rowIndex
                case .tableHeaderRow: row = 0
                case let .tableCell(columnIndex): column = columnIndex
                default: break
                }
            }
            while rows.count <= row { rows.append([]) }
            while rows[row].count <= column { rows[row].append(AttributedString()) }
            rows[row][column].append(piece)
            blocks[blocks.count - 1].kind = .table(rows)
            continue
        }
        if leaf.identity == lastBlock, !blocks.isEmpty {
            blocks[blocks.count - 1].text.append(piece)
            continue
        }
        lastBlock = leaf.identity
        let kind: MarkdownBlock.Kind
        if case .codeBlock = leaf.kind {
            kind = .code
        } else if case let .header(level) = leaf.kind {
            kind = .heading(level)
        } else if case .thematicBreak = leaf.kind {
            kind = .rule
        } else if let index = parts.firstIndex(where: { if case .listItem = $0.kind { true } else { false } }),
                  case let .listItem(ordinal) = parts[index].kind {
            let depth = parts.filter { if case .listItem = $0.kind { true } else { false } }.count
            var ordered = false
            if index + 1 < parts.count, case .orderedList = parts[index + 1].kind { ordered = true }
            kind = .item(marker: ordered ? "\(ordinal)." : "•", depth: depth, first: parts[index].identity != lastItem)
            lastItem = parts[index].identity
        } else if parts.contains(where: { if case .blockQuote = $0.kind { true } else { false } }) {
            kind = .quote
        } else {
            kind = .paragraph
        }
        blocks.append(MarkdownBlock(kind: kind, text: kind == .rule ? AttributedString() : piece))
    }
    return blocks
}
