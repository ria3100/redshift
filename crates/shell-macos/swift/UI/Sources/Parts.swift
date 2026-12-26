// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Parts that both screens use.

import DesignSystem
import SwiftUI

/// The bar at the top of both columns. Its content is centered on the window's own buttons, whose
/// centers are `windowButtonsCenter` from the top.
private let topBarHeight: CGFloat = 40
private let windowButtonsCenter: CGFloat = 16
/// Room for the window's close, minimize and zoom buttons.
let windowButtonsWidth: CGFloat = 80

private let monogramSide: CGFloat = 18
private let monogramRadius: CGFloat = 4

extension BotTint {
    /// A bot is told from the others at a glance by its color, besides its symbol and name.
    var color: Color {
        switch self {
        case .green: Color(nsColor: .systemGreen)
        case .orange: Color(nsColor: .systemOrange)
        case .yellow: Color(nsColor: .systemYellow)
        case .blue: Color(nsColor: .systemBlue)
        case .purple: Color(nsColor: .systemPurple)
        }
    }

    var name: String {
        switch self {
        case .green: L10n.botsColorGreen
        case .orange: L10n.botsColorOrange
        case .yellow: L10n.botsColorYellow
        case .blue: L10n.botsColorBlue
        case .purple: L10n.botsColorPurple
        }
    }

    static let all: [BotTint] = [.green, .orange, .yellow, .blue, .purple]
}

extension View {
    /// Makes a row the top bar of a column.
    func topBar() -> some View {
        frame(height: windowButtonsCenter * 2)
            .frame(height: topBarHeight, alignment: .top)
    }
}

/// Two letters that stand for a project.
struct Monogram: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.system(size: 9, weight: .bold))
            .foregroundStyle(ColorRole.secondaryText)
            .frame(width: monogramSide, height: monogramSide)
            .background(Fill.selected, in: RoundedRectangle.rounded(monogramRadius))
            .accessibilityHidden(true)
    }
}

/// Who works in a task: its bot, or the agent itself.
struct AgentChip: View {
    let agent: String
    let bot: BotItem?

    var body: some View {
        HStack(spacing: Spacing.small) {
            Image(systemName: bot?.symbol ?? "sparkle")
                .foregroundStyle(bot?.tint.color ?? ColorRole.secondaryText)
                .accessibilityHidden(true)
            Text(bot?.name ?? agent)
                .foregroundStyle(ColorRole.secondaryText)
                .lineLimit(1)
        }
        .textRole(.caption)
    }
}

/// "12s", "3m 5s".
func spokenDuration(_ seconds: Int) -> String {
    seconds < 60
        ? L10n.timeSecondsLong(seconds: seconds)
        : L10n.timeMinutesLong(minutes: seconds / 60, seconds: seconds % 60)
}

/// The largest unit of the time since then.
func age(since then: Double, now: Date) -> String {
    let minutes = Int(now.timeIntervalSince1970 - then) / 60
    switch minutes {
    case ..<1: return L10n.timeNow
    case ..<60: return L10n.timeMinutes(count: minutes)
    case ..<1440: return L10n.timeHours(count: minutes / 60)
    default: return L10n.timeDays(count: minutes / 1440)
    }
}
