// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit

/// The 16 colors that programs in a terminal choose by name: black, red, green, yellow, blue,
/// magenta, cyan, white, and the same bright. Programs write text in any of them, so all but the first
/// in dark have at least 4.5:1 on the window color.
public enum TerminalColors {
    private static let light: [UInt32] = [
        0x1D1D1F, 0xB3262B, 0x1E7035, 0x7A5600, 0x1F5FBF, 0x8E3DA6, 0x0B6B7A, 0x66666B,
        0x6E6E73, 0xC4353A, 0x2A7A3F, 0x8A6200, 0x3370CC, 0x9F50B5, 0x1A7686, 0x3A3A3C,
    ]
    private static let dark: [UInt32] = [
        0x48484A, 0xF2777A, 0x8CC98F, 0xE3C078, 0x7FB0F0, 0xD39BE0, 0x74C5CE, 0xC8C8CC,
        0x98989D, 0xFF9A9C, 0xA8E0AA, 0xF5D796, 0xA3C8FA, 0xE6B8F0, 0x98DEE5, 0xFFFFFF,
    ]
    /// How far they go to the text color with Increase Contrast.
    private static let contrastShare = 0.3

    public static func named(isDark: Bool, increasedContrast: Bool) -> [NSColor] {
        let text: CGFloat = isDark ? 1 : 0
        let share = increasedContrast ? contrastShare : 0
        return (isDark ? dark : light).map { value in
            let part = { (shift: UInt32) in
                CGFloat(value >> shift & 0xFF) / 255 * (1 - share) + text * share
            }
            return NSColor(srgbRed: part(16), green: part(8), blue: part(0), alpha: 1)
        }
    }
}
