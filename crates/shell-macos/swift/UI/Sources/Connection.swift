// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// How long the host has not answered. The values are those in Rust.
enum Silence: UInt8 {
    case none, late
    /// The user was asked, and can end it later on.
    case endless
}

/// Whether the host of a view is there, which does everything that the user asks for.
@Observable
final class Connection {
    private(set) var isOpen = true
    /// It has been gone for a while.
    private(set) var isMissing = false
    private(set) var silence = Silence.none
    /// Why the last thing that the user did does not come about.
    fileprivate(set) var notDone: String?

    /// Sets only what is another, as each change has the screens drawn anew.
    fileprivate func show(isOpen: Bool, isMissing: Bool, silence: Silence) {
        if isOpen != self.isOpen { self.isOpen = isOpen }
        if isMissing != self.isMissing { self.isMissing = isMissing }
        if silence != self.silence { self.silence = silence }
    }
}

extension View {
    /// Without the host, this is only what was so the last time.
    func needsHost(_ connection: Connection) -> some View { modifier(NeedsHost(connection: connection)) }
}

private struct NeedsHost: ViewModifier {
    let connection: Connection

    func body(content: Content) -> some View {
        let isMissing = connection.isMissing
        content.disabled(isMissing).opacity(isMissing ? Sizing.disabledOpacity : 1)
    }
}

/// How many sessions wait for the user besides the selected one, on any host.
@Observable
final class Waiting {
    static let shared = Waiting()

    fileprivate(set) var count = 0
}

@_cdecl("redshift_ui_show_waiting_count")
public func redshiftUIShowWaitingCount(_ count: UInt32) {
    let count = Int(count)
    if count != Waiting.shared.count { Waiting.shared.count = count }
}

/// Says in the chat `host` is why the last thing that the user did does not come about.
@_cdecl("redshift_ui_show_not_done")
public func redshiftUIShowNotDone(_ host: UnsafeMutableRawPointer?, _ json: UnsafePointer<UInt8>?, _ len: Int) {
    let words = decode(String?.self, json, len) ?? nil
    connection(of: host)?.notDone = words
    if let words { AccessibilityNotification.Announcement(words).post() }
}

/// What is so of the connection with the host of the view `host` is.
@_cdecl("redshift_ui_show_connection")
public func redshiftUIShowConnection(_ host: UnsafeMutableRawPointer?, _ isOpen: Bool, _ isMissing: Bool, _ silence: UInt8) {
    guard let silence = Silence(rawValue: silence) else { return }
    connection(of: host)?.show(isOpen: isOpen, isMissing: isMissing, silence: silence)
}
