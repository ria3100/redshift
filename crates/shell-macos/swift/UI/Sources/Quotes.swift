// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// A longer text scrolls.
private let mostHeight: CGFloat = 160

/// What others wrote on GitHub and goes with the message. It is shown as the agent gets it, so that
/// nobody sends what they did not see.
struct QuoteList: View {
    let quotes: [QuoteItem]
    let remove: (QuoteItem) -> Void

    var body: some View {
        ForEach(quotes, id: \.id) { quote in QuoteCard(quote: quote) { remove(quote) } }
    }
}

private struct QuoteCard: View {
    let quote: QuoteItem
    let remove: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            HStack(spacing: Spacing.small) {
                Label(quote.title, systemImage: "text.quote").textRole(.caption, weight: .medium).lineLimit(1)
                Spacer(minLength: 0)
                IconButton(L10n.quoteRemove, symbol: "xmark", action: remove)
            }
            ScrollView {
                Text(verbatim: quote.text)
                    .textRole(.caption)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxHeight: mostHeight)
            .fixedSize(horizontal: false, vertical: true)
            .fadingScrollEdges()
            QuoteNotes(notes: [L10n.quoteNote] + quote.notes)
        }
        .padding(Spacing.standard)
        .background(Fill.hover, in: RoundedRectangle.rounded(Radius.row))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(quote.title)
    }
}

private struct QuoteNotes: View {
    let notes: [String]

    var body: some View {
        ForEach(notes, id: \.self) { note in
            Text(note)
                .textRole(.caption)
                .foregroundStyle(.readableSecondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// The quotes that went with a message, apart from what the user wrote. Each opens to what the agent got.
struct SentQuotes: View {
    let quotes: [QuoteItem]
    let model: RowModel
    let toggle: (Int) -> Void

    var body: some View {
        let marks = marks
        ForEach(quotes.indices, id: \.self) { index in
            SentQuote(quote: quotes[index], isOpen: model.openQuotes.contains(index), find: marks[index], stop: model.stop(.quote(index))) { toggle(index) }
        }
    }

    private var marks: [FindMark?] {
        guard let find = model.find else { return quotes.map { _ in nil } }
        var before = 0
        let marks = model.texts.map { text in
            defer { before += findRanges(of: find.text, in: text).count }
            return find.after(before)
        }
        return Array(marks.dropFirst())
    }
}

private struct SentQuote: View {
    let quote: QuoteItem
    let isOpen: Bool
    let find: FindMark?
    let stop: ListStop
    let toggle: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            Button(action: toggle) {
                HStack(spacing: Spacing.small) {
                    Label(quote.title, systemImage: "text.quote").textRole(.caption, weight: .medium).lineLimit(1)
                    Spacer(minLength: Spacing.small)
                    Image(systemName: "chevron.right")
                        .textRole(.caption, weight: .semibold)
                        .rotationEffect(.degrees(isOpen ? 90 : 0))
                        .accessibilityHidden(true)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.bare())
            .listStop(stop)
            .accessibilityValue(quote.state(isOpen: isOpen))
            if isOpen {
                Text(AttributedString(quote.text).marking(find))
                    .textRole(.caption)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .findAnchor(find, in: quote.text)
            }
            // Also while it is closed, so that nobody has to open it to know.
            QuoteNotes(notes: quote.notes)
        }
        .padding(Spacing.standard)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Fill.hover, in: RoundedRectangle.rounded(Radius.row))
        .animation(.fade, value: isOpen)
    }
}

extension QuoteItem {
    /// Where it is and who wrote it, else how it begins.
    var title: String {
        let parts = [place, author.isEmpty ? nil : author].compactMap(\.self)
        return parts.isEmpty ? String(text.prefix { !$0.isNewline }) : parts.joined(separator: " · ")
    }

    /// What there is to know of it.
    fileprivate var notes: [String] {
        (confirmed ? [] : [L10n.quoteUnconfirmed]) + (isShort ? [L10n.quoteCut] : []) + (leftOut ? [L10n.quoteLeftOut] : [])
    }

    fileprivate func state(isOpen: Bool) -> String { isOpen ? L10n.quoteOpen : L10n.quoteClosed }

    /// What VoiceOver says as the keyboard comes by.
    func spoken(isOpen: Bool) -> String {
        ([title] + notes + [state(isOpen: isOpen)] + (isOpen ? [text] : [])).joined(separator: ", ")
    }
}
