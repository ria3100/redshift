// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// How many tokens a request took, and of which kinds when pressed.
struct TokensButton: View {
    let tokens: TokenCounts
    @Bindable var model: RowModel
    let press: () -> Void

    var body: some View {
        Button(action: press) {
            Text(L10n.tokensCount(count: tokens.short))
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
                .contentShape(Rectangle())
        }
        .buttonStyle(.bare(ring: .around))
        .listStop(model.stop(.tokens))
        .help(L10n.tokensTooltip)
        .accessibilityLabel(tokens.spoken)
        .popover(isPresented: $model.showsTokens, arrowEdge: .top) { TokensPanel(tokens: tokens) }
    }
}

extension TokenCounts {
    var spoken: String { L10n.tokensCount(count: total.formatted()) }
}

private struct TokensPanel: View {
    let tokens: TokenCounts

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            Text(L10n.tokensTitle).textRole(.listRow, weight: .semibold)
            VStack(spacing: Spacing.small) {
                row(L10n.tokensInput, tokens.input)
                row(L10n.tokensCacheWritten, tokens.cacheWritten)
                row(L10n.tokensOutput, tokens.output)
            }
            .textRole(.body)
            Divider()
            row(L10n.tokensTotal, tokens.total).textRole(.body, weight: .semibold)
            row(L10n.tokensCacheRead, tokens.cacheRead)
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
        }
        .frame(width: Sizing.helpText, alignment: .leading)
        .padding(Spacing.large)
    }

    private func row(_ name: String, _ count: UInt64) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(name).fixedSize(horizontal: false, vertical: true)
            Spacer()
            Text(verbatim: count.formatted()).monospacedDigit()
        }
        .accessibilityElement(children: .combine)
    }
}
