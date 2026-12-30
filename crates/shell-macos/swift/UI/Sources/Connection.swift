// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// A host that is started again is mostly there before anybody has to be told.
private let patience: Duration = .milliseconds(500)

/// Whether the host is there, which does everything that the user asks for.
@Observable
final class Connection {
    static let shared = Connection()

    private(set) var isOpen = true
    /// It has been gone for a while.
    private(set) var isMissing = false
    @ObservationIgnored private var wait: Task<Void, Never>?

    fileprivate func set(isOpen on: Bool) {
        wait?.cancel()
        isOpen = on
        guard !on else {
            isMissing = false
            return
        }
        wait = Task {
            try? await Task.sleep(for: patience)
            if !Task.isCancelled { isMissing = true }
        }
    }
}

extension View {
    /// Without the host, this is only what was so the last time.
    func needsHost() -> some View { modifier(NeedsHost()) }
}

private struct NeedsHost: ViewModifier {
    func body(content: Content) -> some View {
        let isMissing = Connection.shared.isMissing
        content.disabled(isMissing).opacity(isMissing ? Sizing.disabledOpacity : 1)
    }
}

@_cdecl("redshift_ui_set_connected")
public func redshiftUISetConnected(_ on: Bool) {
    Connection.shared.set(isOpen: on)
}
