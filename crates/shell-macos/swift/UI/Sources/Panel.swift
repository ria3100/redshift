// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// What the panels of all screens lay on the window's glass. Apart from the snapshots, so that a
/// window that becomes active draws only this again.
@Observable
private final class PanelGround {
    static let shared = PanelGround()
    var opacity = 1.0
}

private struct PanelBackground: View {
    var body: some View {
        ColorRole.window.opacity(PanelGround.shared.opacity)
    }
}

extension View {
    /// Content on the window's glass: a dense layer of the window color, once for the whole panel.
    func panel() -> some View {
        background { PanelBackground() }
            .clipShape(RoundedRectangle.rounded(Radius.panel))
    }

    /// For rows that scroll under a header `height` high that stays at the top: cuts off what is
    /// under it. The header has no ground of its own, which would lie twice on the glass.
    func cutOff(under height: CGFloat) -> some View {
        mask {
            GeometryReader { row in
                let covered = height - row.frame(in: .scrollView).minY
                Rectangle().padding(.top, min(max(covered, 0), row.size.height))
            }
        }
    }
}

/// Sets how much of the window color the panels lay on the glass, from 0 to 1.
@_cdecl("redshift_ui_set_panel_opacity")
public func redshiftUISetPanelOpacity(_ opacity: Double) {
    if PanelGround.shared.opacity != opacity { PanelGround.shared.opacity = opacity }
}
