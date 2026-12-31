// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What an agent writes, drawn as blocks. Foundation parses the Markdown; this puts the pieces it
// marks into blocks and draws those.

import AppKit
import DesignSystem
import SwiftUI

private let listIndent: CGFloat = 20
private let quoteBar: CGFloat = 2

struct MarkdownBlock: Equatable {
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
}

func markdownBlocks(_ source: String) -> [MarkdownBlock] {
    let options = AttributedString.MarkdownParsingOptions(
        interpretedSyntax: .full, failurePolicy: .returnPartiallyParsedIfPossible
    )
    guard let parsed = try? AttributedString(markdown: source, options: options) else {
        return [MarkdownBlock(kind: .paragraph, text: AttributedString(source))]
    }
    var blocks: [MarkdownBlock] = []
    var lastBlock: Int?
    var lastItem: Int?
    for run in parsed.runs {
        var piece = AttributedString(parsed[run.range])
        piece.presentationIntent = nil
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

/// Drawn again only when its text changes, or the keyboard comes to or leaves it.
struct Markdown: View, Equatable {
    let source: String
    /// The row it is, if the conversation's keys go through its code blocks. Otherwise Tab does.
    var row: RowModel?

    nonisolated static func == (a: Markdown, b: Markdown) -> Bool { a.source == b.source && a.row === b.row }

    var body: some View {
        let blocks = markdownBlocks(source)
        VStack(alignment: .leading, spacing: Spacing.medium) {
            ForEach(blocks.indices, id: \.self) { index in
                MarkdownBlockView(block: blocks[index], row: row, part: .copy(blocks[..<index].count { $0.kind == .code }))
            }
        }
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct MarkdownBlockView: View {
    let block: MarkdownBlock
    let row: RowModel?
    let part: RowPart

    var body: some View {
        switch block.kind {
        case .paragraph:
            prose(block.text)
        case let .heading(level):
            Text(inline(block.text))
                .textRole(level <= 2 ? .heading : .listRow, weight: .semibold)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
        case .code:
            CodeBlock(text: block.code ?? "", part: part, stop: row?.stop(part), rowCopied: row?.copied)
        case let .item(marker, depth, first):
            HStack(alignment: .firstTextBaseline, spacing: 0) {
                Text(first ? marker : "")
                    .foregroundStyle(ColorRole.secondaryText)
                    .monospacedDigit()
                    .frame(minWidth: listIndent, alignment: .leading)
                prose(block.text)
            }
            .textRole(.listRow)
            .padding(.leading, CGFloat(depth - 1) * listIndent)
            .padding(.top, first ? -Spacing.small : 0)
        case .quote:
            prose(block.text)
                .foregroundStyle(ColorRole.secondaryText)
                .padding(.leading, Spacing.medium)
                .overlay(alignment: .leading) { Rectangle().fill(Fill.border).frame(width: quoteBar) }
        case .rule:
            Divider()
        case let .table(rows):
            table(rows)
        }
    }

    private func prose(_ text: AttributedString) -> some View {
        Text(inline(text))
            .textRole(.listRow)
            .lineSpacing(Spacing.small)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func table(_ rows: [[AttributedString]]) -> some View {
        let columns = rows.map(\.count).max() ?? 0
        return ScrollView(.horizontal, showsIndicators: false) {
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: Spacing.section, verticalSpacing: Spacing.standard) {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    GridRow {
                        ForEach(0 ..< columns, id: \.self) { column in
                            Text(column < row.count ? inline(row[column]) : AttributedString())
                                .textRole(.body, weight: index == 0 ? .semibold : .regular)
                                .foregroundStyle(index == 0 ? ColorRole.secondaryText : ColorRole.text)
                        }
                    }
                    if index < rows.count - 1 {
                        Divider().gridCellUnsizedAxes(.horizontal)
                    }
                }
            }
            .padding(.vertical, Spacing.small)
        }
    }

    /// Inline code gets a fill; the rest is drawn by `Text` from the marks of the parser.
    private func inline(_ text: AttributedString) -> AttributedString {
        var text = text
        for run in text.runs where run.inlinePresentationIntent?.contains(.code) == true {
            text[run.range].backgroundColor = Color.primary.opacity(0.09)
        }
        return text
    }
}

/// Code or a command, with a button to copy it under the pointer and where the keyboard is.
struct CodeBlock: View {
    let text: String
    let part: RowPart
    /// The keyboard is at it by the keys of the conversation. Without it, Tab goes there.
    let stop: ListStop?
    /// Of the row that it is in, whose keys copy it too.
    let rowCopied: CopyMark?
    @State private var ownCopied = CopyMark()
    @State private var hovered = false
    @FocusState private var focused: Bool

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            Text(text)
                .codeText(.body)
                .textSelection(.enabled)
                .fixedSize()
                .padding(Spacing.medium)
                .accessibilityAction(named: L10n.chatCopy, press)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
        .overlay(alignment: .topTrailing) {
            if let stop {
                if hovered || stop.isCurrent { button.listStop(stop) }
            } else {
                // There for Tab before it shows.
                button.focused($focused).opacity(hovered || focused ? 1 : 0)
            }
        }
        .onHover { hovered = $0 }
    }

    private var copied: CopyMark { rowCopied ?? ownCopied }

    private func press() {
        copy(text)
        copied.show(part)
    }

    private var button: some View {
        CopyButton(L10n.chatCopy, isDone: copied.part == part, action: press)
            .background(ColorRole.page, in: RoundedRectangle.rounded(Radius.button))
            .padding(Spacing.standard)
    }
}
