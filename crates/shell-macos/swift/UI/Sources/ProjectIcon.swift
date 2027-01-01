// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import SwiftUI

/// The icons of projects that the host sent, for all views.
@Observable
private final class ProjectIcons {
    static let shared = ProjectIcons()

    /// By machine and ID: what two hosts call the same can be another picture.
    private(set) var images: [String?: [String: NSImage]] = [:]

    func show(_ icons: [IconImage], of machine: String?) {
        let before = self.images[machine] ?? [:]
        var images: [String: NSImage] = [:]
        for icon in icons {
            images[icon.id] = before[icon.id] ?? Data(base64Encoded: icon.png).flatMap(NSImage.init(data:))
        }
        self.images[machine] = images
    }
}

/// What stands for a project: its icon, or its two letters without one.
struct ProjectIcon: View {
    /// `nil` for this Mac.
    var machine: String?
    let id: String?
    let monogram: String

    var body: some View {
        if let id, let image = ProjectIcons.shared.images[machine]?[id] {
            Image(nsImage: image)
                .resizable()
                .interpolation(.high)
                .scaledToFit()
                .frame(width: monogramSide, height: monogramSide)
                .clipShape(.rounded(monogramRadius))
                .accessibilityHidden(true)
        } else {
            Monogram(text: monogram)
        }
    }
}

/// Takes a JSON `IconsSnapshot` in place of the icons that the machine had before; returns false if it cannot be read.
@_cdecl("redshift_ui_show_icons")
public func redshiftUIShowIcons(_ machine: UnsafePointer<CChar>?, _ json: UnsafePointer<UInt8>?, _ len: Int) -> Bool {
    guard let snapshot = decode(IconsSnapshot.self, json, len) else { return false }
    ProjectIcons.shared.show(snapshot.icons, of: machine.map(String.init(cString:)))
    return true
}
