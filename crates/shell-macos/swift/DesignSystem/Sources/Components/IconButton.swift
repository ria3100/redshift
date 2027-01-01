// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import SwiftUI

/// A button that is only a symbol. It has a description for VoiceOver and a tooltip. A button that
/// toggles something shows "on" with the selected fill and the filled symbol, not with color.
public struct IconButton: View {
    public enum Size: CaseIterable, Sendable {
        /// 22 points, in content.
        case standard
        /// 28 points, in a toolbar.
        case toolbar
        /// 32 points with a larger, lighter symbol, in a bar with few of them.
        case large

        var side: CGFloat {
            switch self {
            case .standard: Sizing.iconButton
            case .toolbar: Sizing.toolbarButton
            case .large: Sizing.largeIconButton
            }
        }
    }

    let symbol: String
    let label: String
    let isOn: Bool
    let size: Size
    let tooltip: String?
    let action: () -> Void

    /// - Parameter tooltip: When it says more than the label (a shortcut); the label otherwise.
    public init(_ label: String, symbol: String, isOn: Bool = false, size: Size = .standard, tooltip: String? = nil, action: @escaping () -> Void) {
        self.label = label
        self.tooltip = tooltip
        self.symbol = symbol
        self.isOn = isOn
        self.size = size
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(size == .large ? .system(size: Sizing.icon) : TextRole.body.font(.medium))
        }
        .buttonStyle(IconButtonStyle(isOn: isOn, side: size.side))
        .help(tooltip ?? label)
        .accessibilityLabel(label)
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}
