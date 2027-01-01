// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import SwiftUI

/// The other machines. `nil` where they are not offered.
@Observable
final class Machines {
    static let shared = Machines()

    fileprivate(set) var snapshot: MachinesSnapshot?
}

@_cdecl("redshift_ui_show_machines")
public func redshiftUIShowMachines(_ json: UnsafePointer<UInt8>?, _ len: Int) {
    guard let snapshot = decode(MachinesSnapshot.self, json, len) else { return }
    Machines.shared.snapshot = snapshot
}
