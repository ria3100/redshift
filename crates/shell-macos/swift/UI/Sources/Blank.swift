// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import SwiftUI

/// In the place of a chat that is to come: its title, and the panel that it will be in.
private struct Blank: View {
    let title: String
    let hasSidebar: Bool

    var body: some View {
        VStack(spacing: 0) {
            Text(title.isEmpty ? L10n.sidebarUntitled : title)
                .textRole(.body, weight: .semibold)
                .lineLimit(1)
                .padding(.leading, hasSidebar ? Spacing.standard : windowButtonsWidth)
                .padding(.trailing, Spacing.large)
                .frame(maxWidth: .infinity, alignment: .leading)
                .topBar()
            Color.clear
                .panel()
                .padding(.leading, hasSidebar ? 0 : Spacing.standard)
                .padding([.trailing, .bottom], Spacing.standard)
        }
        .ignoresSafeArea()
    }
}

/// Returns a +1 retained NSView.
@_cdecl("redshift_ui_blank_view")
public func redshiftUIBlankView(_ title: UnsafePointer<UInt8>?, _ len: Int, _ hasSidebar: Bool) -> UnsafeMutableRawPointer? {
    let title = String(decoding: UnsafeBufferPointer(start: title, count: len), as: UTF8.self)
    let view = NSHostingView(rootView: Blank(title: title, hasSidebar: hasSidebar).accessibilityPreview(debugAccessibility))
    view.sizingOptions = []
    return Unmanaged.passRetained(view as NSView).toOpaque()
}
