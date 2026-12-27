// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// Says that the agent reached its usage limit, and when the session goes on.
struct LimitNote: View {
    let limit: LimitItem
    let session: String
    let send: (Action) -> Void

    var body: some View {
        NoteLine(symbol: "gauge.with.dots.needle.100percent", text: text) {
            if !limit.forWatch {
                switch limit.state {
                case .reached: resume(limit.isOver ? L10n.limitResume : L10n.limitBook)
                case .booked: cancel
                case .asks:
                    cancel
                    resume(L10n.limitResume)
                case .gaveUp: resume(L10n.limitTry)
                }
            }
        }
    }

    private func resume(_ title: String) -> some View {
        Button(title) { send(.resumeAfterLimit(session: session)) }
    }

    private var cancel: some View {
        Button(L10n.limitCancel) { send(.cancelResume(session: session)) }
    }

    private var text: String {
        let time = shortTime(limit.at, in: .middleOfSentence)
        if limit.forWatch { return L10n.limitWatch(time: time) }
        switch limit.state {
        case .reached: return limit.isOver ? L10n.limitReachedOver : L10n.limitReached(time: time)
        case .booked:
            if limit.at <= Date.now.timeIntervalSince1970 { return L10n.limitBookedNow }
            return limit.refused > 0 ? L10n.limitBookedAgain(count: Int(limit.refused), time: time) : L10n.limitBooked(time: time)
        case .asks: return limit.isOver ? L10n.limitAsksOver : L10n.limitAsks(time: time)
        case .gaveUp: return L10n.limitGaveUp(count: Int(limit.refused))
        }
    }
}
