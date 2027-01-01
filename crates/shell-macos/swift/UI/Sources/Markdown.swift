// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Draws what an agent writes.

import AppKit
import DesignSystem
import SwiftUI

private let listIndent: CGFloat = 20
private let quoteBar: CGFloat = 2
/// How many blocks are compared and laid out as one.
private let partSize = 16

/// Drawn again only when its text changes, or the keyboard comes to or leaves it.
struct Markdown: View, Equatable {
    let source: String
    /// The row it is, if the conversation's keys go through its code blocks. Otherwise Tab does.
    var row: RowModel?
    /// The text that the user looks for.
    var find: FindMark?
    @Environment(\.linksFiles) private var linksFiles

    nonisolated static func == (a: Markdown, b: Markdown) -> Bool { a.source == b.source && a.row === b.row && a.find == b.find }

    var body: some View {
        let file = { (text: String, isLink: Bool) in linksFiles ? FileLink.found(in: text, isLink: isLink) : nil }
        let blocks = row?.blocks(of: source, file: file) ?? markdownBlocks(source, canOpen: canOpen, file: file, visible: visible)
        let (pieces, count) = pieces(of: blocks)
        VStack(alignment: .leading, spacing: Spacing.medium) {
            ForEach(Array(stride(from: 0, to: pieces.count, by: partSize)), id: \.self) { start in
                MarkdownPart(pieces: Array(pieces[start ..< min(start + partSize, pieces.count)]), row: row).equatable()
            }
        }
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
        .findFrame(find, count: count)
    }

    /// Also tells how many places there are that the user looks for.
    private func pieces(of blocks: [MarkdownBlock]) -> ([MarkdownPiece], Int) {
        var codes = 0
        var count = 0
        let pieces = blocks.map { block in
            let marks = find.map { find in
                block.texts.map { text in
                    let mark = find.after(count)
                    count += findRanges(of: find.text, in: text).count
                    return Optional(mark)
                }
            }
            defer { if block.kind == .code { codes += 1 } }
            return MarkdownPiece(block: block, marks: marks ?? [], code: codes)
        }
        return (pieces, count)
    }
}

private nonisolated struct MarkdownPiece: Equatable {
    let block: MarkdownBlock
    /// Those of its texts.
    let marks: [FindMark?]
    /// How many blocks of code come before it.
    let code: Int
}

/// Blocks that follow each other. Those that are as before are not drawn again.
private struct MarkdownPart: View, Equatable {
    let pieces: [MarkdownPiece]
    let row: RowModel?

    nonisolated static func == (a: MarkdownPart, b: MarkdownPart) -> Bool { a.row === b.row && a.pieces == b.pieces }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            ForEach(pieces.indices, id: \.self) { MarkdownBlockView(piece: pieces[$0], row: row).equatable() }
        }
    }
}

private struct MarkdownBlockView: View, Equatable {
    let piece: MarkdownPiece
    let row: RowModel?
    @Environment(\.textSizes) private var sizes

    nonisolated static func == (a: MarkdownBlockView, b: MarkdownBlockView) -> Bool { a.row === b.row && a.piece == b.piece }

    private var block: MarkdownBlock { piece.block }
    private var marks: [FindMark?] { piece.marks }
    private var part: RowPart { .copy(piece.code) }

    var body: some View {
        switch block.kind {
        case .paragraph:
            prose(block.text)
        case let .heading(level):
            LinkedText(text: inline(block.text).marking(mark))
                .textRole(level <= 2 ? .heading : .listRow, weight: .semibold)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
                .findAnchor(mark, in: String(block.text.characters))
        case .code:
            CodeBlock(text: block.code ?? "", find: mark, part: part, stop: row?.stop(part), rowCopied: row?.copied)
        case let .item(marker, depth, first):
            let indent = sizes.width(listIndent, .listRow)
            HStack(alignment: .firstTextBaseline, spacing: 0) {
                Text(first ? marker : "")
                    .foregroundStyle(ColorRole.secondaryText)
                    .monospacedDigit()
                    .frame(minWidth: indent, alignment: .leading)
                prose(block.text)
            }
            .textRole(.listRow)
            .padding(.leading, CGFloat(depth - 1) * indent)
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

    private var mark: FindMark? { marks.first ?? nil }

    private func prose(_ text: AttributedString) -> some View {
        LinkedText(text: inline(text).marking(mark))
            .textRole(.listRow)
            .lineSpacing(Spacing.small)
            .fixedSize(horizontal: false, vertical: true)
            .findAnchor(mark, in: String(text.characters))
    }

    private func table(_ rows: [[AttributedString]]) -> some View {
        let columns = rows.map(\.count).max() ?? 0
        let firsts = rows.indices.map { rows[..<$0].reduce(0) { $0 + $1.count } }
        return FindScroll(mark: mark) {
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: Spacing.section, verticalSpacing: Spacing.standard) {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    GridRow {
                        ForEach(0 ..< columns, id: \.self) { column in
                            let text = column < row.count ? row[column] : AttributedString()
                            let mark = column < row.count && !marks.isEmpty ? marks[firsts[index] + column] : nil
                            LinkedText(text: inline(text).marking(mark))
                                .findSide(mark, in: inline(text))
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
        .findAnchor(marks, inRows: rows.map { $0.map { String($0.characters) } })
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
    var find: FindMark?
    let part: RowPart
    /// The keyboard is at it by the keys of the conversation. Without it, Tab goes there.
    let stop: ListStop?
    /// Of the row that it is in, whose keys copy it too.
    let rowCopied: CopyMark?
    @State private var ownCopied = CopyMark()
    @State private var hovered = false
    @FocusState private var focused: Bool

    var body: some View {
        FindScroll(mark: find) {
            Text(AttributedString(text).marking(find))
                .findSide(find, in: AttributedString(text))
                .codeText(.body)
                .textSelection(.enabled)
                .fixedSize()
                .padding(Spacing.medium)
                .accessibilityAction(named: L10n.chatCopy, press)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
        .findAnchor(find, in: text, byLine: true)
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
