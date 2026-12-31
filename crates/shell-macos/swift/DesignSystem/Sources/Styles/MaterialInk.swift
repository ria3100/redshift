// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import SwiftUI

/// Blends text and symbols with the material behind them as AppKit's vibrant labels and images do,
/// so they are as dark (in the light theme) or as light (in the dark theme) as theirs. Not for
/// floating glass, whose secondary text has its own color.
private struct MaterialInk: ViewModifier {
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        content.blendMode(scheme == .dark ? .plusLighter : .plusDarker)
    }
}

private struct StatusInk: ViewModifier {
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        content.blendMode(scheme == .dark ? .normal : .plusDarker)
    }
}

public extension View {
    func materialInk() -> some View {
        modifier(MaterialInk())
    }

    /// For a word in a color of `StatusColor` on the glass. In light it darkens with what is behind
    /// the window. In dark it stays plain: blending would turn the pale color white.
    func statusInk() -> some View {
        modifier(StatusInk())
    }
}
