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
                Label(title, systemImage: "text.quote").textRole(.caption, weight: .medium).lineLimit(1)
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
            ForEach(notes, id: \.self) { note in
                Text(note)
                    .textRole(.caption)
                    .foregroundStyle(.readableSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(Spacing.standard)
        .background(Fill.hover, in: RoundedRectangle.rounded(Radius.row))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(title)
    }

    private var notes: [String] {
        var notes = [L10n.quoteNote]
        if !quote.confirmed { notes.append(L10n.quoteUnconfirmed) }
        if quote.isShort { notes.append(L10n.quoteCut) }
        if quote.leftOut { notes.append(L10n.quoteLeftOut) }
        return notes
    }

    private var title: String {
        [quote.place, quote.author.isEmpty ? nil : quote.author].compactMap(\.self).joined(separator: " · ")
    }
}
