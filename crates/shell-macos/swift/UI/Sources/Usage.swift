// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let ringSize: CGFloat = 10
private let ringWidth: CGFloat = 2
private let barHeight: CGFloat = 4
/// From this part on, the allowance is nearly used up.
private let highUse = 0.9

/// How much of the agent's allowance is used: the highest value, and all of them when pressed. It
/// needs nothing from the place it is in.
struct UsageButton: View {
    let usage: UsageItem
    let agent: String
    /// The user looks closer.
    let read: () -> Void
    @State private var isShown = false

    var body: some View {
        Button {
            isShown.toggle()
            if isShown { read() }
        } label: {
            HStack(spacing: Spacing.small) {
                UsageRing(used: usage.used)
                Text(verbatim: percent(usage.used)).monospacedDigit()
            }
            .fixedSize()
            .contentShape(Rectangle())
        }
        .buttonStyle(.bare())
        .help(label)
        .accessibilityLabel(label)
        .popover(isPresented: $isShown, arrowEdge: .top) { UsagePanel(usage: usage, agent: agent) }
    }

    private var label: String {
        let windows = usage.windows.compactMap { window in
            window.used.map { L10n.usageWindow(span: window.span.name, percent: percent($0)) }
        }
        return L10n.usageButton(windows: windows.formatted(.list(type: .and, width: .narrow)))
    }
}

private struct UsageRing: View {
    let used: Double

    var body: some View {
        Circle()
            .stroke(Fill.selected, lineWidth: ringWidth)
            .overlay {
                Circle()
                    .trim(from: 0, to: min(used, 1))
                    .stroke(color(of: used), style: StrokeStyle(lineWidth: ringWidth, lineCap: .round))
                    .rotationEffect(.degrees(-90))
            }
            .frame(width: ringSize, height: ringSize)
            .accessibilityHidden(true)
    }
}

private struct UsagePanel: View {
    let usage: UsageItem
    let agent: String

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            Text(L10n.usageTitle(agent: agent)).textRole(.listRow, weight: .semibold)
            ForEach(usage.windows, id: \.span) { UsageRow(window: $0) }
            VStack(alignment: .leading, spacing: Spacing.small) {
                if let models = usage.models {
                    Text(L10n.usageModels(models: models)).fixedSize(horizontal: false, vertical: true)
                }
                Text(L10n.usageAt(time: shortTime(usage.at, in: .middleOfSentence)))
            }
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
        }
        .frame(width: Sizing.helpText, alignment: .leading)
        .padding(Spacing.large)
    }
}

private struct UsageRow: View {
    let window: UsageWindow

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            HStack {
                Text(window.span.name)
                Spacer()
                if let used = window.used { Text(verbatim: percent(used)).monospacedDigit() }
            }
            .textRole(.body)
            Capsule()
                .fill(Fill.selected)
                .overlay {
                    GeometryReader { area in
                        Capsule()
                            .fill(color(of: window.used ?? 0))
                            .frame(width: area.size.width * min(window.used ?? 0, 1))
                    }
                }
                .frame(height: barHeight)
                .accessibilityHidden(true)
            Text(detail)
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }

    private var detail: String {
        if let resetsAt = window.resetsAt { return L10n.usageResets(time: shortTime(resetsAt, in: .middleOfSentence)) }
        return window.used == nil ? L10n.usageWasReset : L10n.usageUnused
    }
}

extension UsageSpan {
    fileprivate var name: String {
        switch self {
        case .fiveHours: L10n.usageFiveHours
        case .week: L10n.usageWeek
        }
    }
}

/// Rounded down, so that only a used-up allowance reads 100%.
private func percent(_ part: Double) -> String {
    part.formatted(.percent.precision(.fractionLength(0)).rounded(rule: .down))
}

private func color(of used: Double) -> Color {
    used >= highUse ? ColorRole.warning : ColorRole.secondaryText
}
