// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// How full the agent's memory of the conversation is, once that matters.
struct ContextLabel: View {
    let context: ContextItem
    let agent: String

    var body: some View {
        Text(name)
            .monospacedDigit()
            .foregroundStyle(context.meaning.color.map { AnyShapeStyle($0.text()) } ?? AnyShapeStyle(ColorRole.secondaryText))
            .fixedSize()
            .help(detail)
            .accessibilityLabel(name)
            .accessibilityValue(detail)
    }

    private var name: String { L10n.contextFull(percent: percent(context.part)) }

    private var detail: String {
        let (used, limit) = (context.used.formatted(), context.limit.formatted())
        guard let at = context.compactsAt else { return L10n.contextTooltip(used: used, limit: limit) }
        return L10n.contextTooltipCompacts(used: used, limit: limit, agent: agent, at: at.formatted())
    }
}
