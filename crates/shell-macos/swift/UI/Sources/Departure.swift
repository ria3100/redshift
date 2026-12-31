// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// Says that the app quits once the work is done, and what it waits for. Every session has it, and so
/// has a window without one.
struct DepartureNote: View {
    let departure: DepartureItem
    let send: (Action) -> Void

    var body: some View {
        NoteLine(symbol: symbol, text: text) {
            if departure.canChange {
                if departure.stage == .waits, departure.canGoTo {
                    Button(L10n.departureNext) { send(.nextAsking) }
                }
                Button(isUpdate ? L10n.departureUpdateLater : L10n.departureStay) { send(.cancelDeparture) }
                Button(isUpdate ? L10n.departureUpdateNow : L10n.departureQuitNow) { send(.departNow) }
            }
        }
        .onChange(of: text, initial: true) { AccessibilityNotification.Announcement(text).post() }
    }

    private var isUpdate: Bool { departure.purpose == .update }

    private var symbol: String {
        switch departure.stage {
        case .works, .ending: isUpdate ? "arrow.down.circle" : "power"
        case .waits: "hand.raised"
        case .programs: "terminal"
        case .unsaved: "externaldrive.badge.exclamationmark"
        case .edits: "macwindow"
        }
    }

    private var text: String {
        switch departure.stage {
        case .works: isUpdate ? L10n.departureUpdate : L10n.departureQuit
        case .waits: L10n.departureWaiting(count: Int(departure.waiting))
        case .programs: L10n.departurePrograms
        case .unsaved: L10n.departureUnsaved
        case .edits: L10n.departureEdits
        case .ending: isUpdate ? L10n.departureEndingUpdate : L10n.departureEndingQuit
        }
    }
}
