// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// Says that the agent has no record of the conversation, and offers a new one.
struct LostNote: View {
    let session: String
    let send: (Action) -> Void

    var body: some View {
        NoteLine(symbol: "questionmark.bubble", text: L10n.lostNote) {
            Button(L10n.lostRenew) { send(.renewConversation(session: session)) }
        }
    }
}

/// Where a new conversation goes on. It opens to what that was told of the one before.
struct RenewedRow: View {
    let turns: UInt32
    let text: String
    let isOpen: Bool
    let stop: ListStop
    let toggle: () -> Void

    var body: some View {
        RequestRow(title: L10n.lostRenewed(turns: Int(turns)), symbol: "bubble.left.and.bubble.right", help: L10n.watchRowShow, text: text, isOpen: isOpen, stop: stop, toggle: toggle)
    }
}

extension Failure {
    var title: String {
        switch self {
        case .error: L10n.chatFailed
        case .limit: L10n.limitRow
        case .unprepared: L10n.chatUnprepared
        case .lost: L10n.lostRow
        }
    }
}
