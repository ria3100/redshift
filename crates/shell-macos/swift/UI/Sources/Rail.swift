// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// `RAIL_WIDTH` in Rust.
private let railWidth: CGFloat = 52
private let markSize: CGFloat = 7
private let markInset: CGFloat = 5

private struct RailItem: Identifiable {
    let title: String
    let symbol: String
    var isOn = false
    /// What there is to look at, with the title; shown as a dot.
    var notice: String?
    var shortcut: String?
    let action: Action

    var id: String { title }
}

/// The column of symbols at the sidebar's left, which choose what the sidebar shows.
struct Rail: View {
    let snapshot: SidebarSnapshot
    let send: (Action) -> Void

    var body: some View {
        VStack(spacing: Spacing.standard) {
            ForEach(places) { button($0) }
            Spacer(minLength: Spacing.standard)
            ForEach(others) { button($0) }
        }
        .padding(.top, Spacing.small)
        .padding(.bottom, Spacing.medium)
        .frame(width: railWidth)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.sidebarRail)
    }

    private var places: [RailItem] {
        let place = snapshot.place
        return [
            RailItem(
                title: L10n.sidebarSessions, symbol: "bubble.left", isOn: place == .sessions,
                notice: place != .sessions && !snapshot.attention.isEmpty ? L10n.sidebarSessionsWait : nil,
                action: .showPlace(place: .sessions)
            ),
            RailItem(
                title: L10n.schedulesTitle, symbol: "clock", isOn: place == .schedules,
                notice: snapshot.scheduleTrouble ? L10n.schedulesOpenTrouble : nil,
                action: .showPlace(place: .schedules)
            ),
        ]
    }

    private var others: [RailItem] {
        [RailItem(title: L10n.settingsTitle, symbol: "gearshape", shortcut: "⌘,", action: .openSettings(agent: nil))]
    }

    private func button(_ item: RailItem) -> some View {
        let label = item.notice ?? item.title
        return IconButton(
            label, symbol: item.symbol, isOn: item.isOn, size: .rail,
            tooltip: item.shortcut.map { "\(label) (\($0))" }
        ) {
            send(item.action)
        }
        .overlay(alignment: .topTrailing) {
            if item.notice != nil {
                Circle()
                    .fill(ColorRole.accent)
                    .frame(width: markSize, height: markSize)
                    .padding(markInset)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
    }
}
