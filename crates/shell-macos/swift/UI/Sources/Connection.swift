// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// A host that is started again is mostly there before anybody has to be told.
private let patience: Duration = .milliseconds(500)

/// How long the host has not answered. The values are those in Rust.
enum Silence: UInt8 {
    case none, late
    /// The user was asked, and can end it later on.
    case endless
}

/// Whether the host is there, which does everything that the user asks for.
@Observable
final class Connection {
    static let shared = Connection()

    private(set) var isOpen = true
    /// It has been gone for a while.
    private(set) var isMissing = false
    fileprivate(set) var silence = Silence.none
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

@_cdecl("redshift_ui_set_silence")
public func redshiftUISetSilence(_ silence: UInt8) {
    guard let silence = Silence(rawValue: silence), silence != Connection.shared.silence else { return }
    Connection.shared.silence = silence
}
