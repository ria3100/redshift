// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import SwiftUI

/// Colors by role. Each is a system semantic color, so it follows the theme, the accent color the
/// user chose and Increase Contrast. Everything that is not a role here is monochrome: the text
/// color and the fills.
public enum ColorRole {
    /// Body, titles, primary symbols, the selected row's text.
    public static let text = Color(nsColor: .labelColor)
    /// Descriptions, details, subdued symbols.
    public static let secondaryText = Color(nsColor: .secondaryLabelColor)
    /// `secondaryText` on the window's glass (the sidebar), drawn with `.materialInk()`.
    public static let secondaryTextOnGlass = SecondaryTextOnGlass()
    /// Marks that can go unread (a field's clear button). Instructions use `secondaryText`,
    /// placeholders `placeholder(increasedContrast:)`.
    public static let tertiaryText = Color(nsColor: .tertiaryLabelColor)
    /// The color under glass, and windows without it.
    public static let window = Color(nsColor: .windowBackgroundColor)
    /// Content surfaces: forms, documents.
    public static let page = Color(nsColor: .textBackgroundColor)
    /// The knob of a switch: white in both themes, as the system's.
    public static let knob = Color(nsColor: .white)
    /// Only a switch that is on, a choice that was taken, and where a drop would land.
    public static let accent = Color(nsColor: .controlAccentColor)
    /// The keyboard focus ring.
    public static let focusRing = Color(nsColor: .keyboardFocusIndicatorColor)
    /// Deleting, errors.
    public static let danger = Color(nsColor: .systemRed)
    /// Something that needs a look or a decision.
    public static let warning = Color(nsColor: .systemOrange)
    /// Done.
    public static let success = Color(nsColor: .systemGreen)

    /// A field's placeholder: the text color, light enough to tell from typed text yet readable,
    /// since it can say what the field does (which search engine searches). At least 4.5:1 on a
    /// field in both themes; darker with Increase Contrast, whose fields are lighter.
    public static func placeholder(increasedContrast: Bool) -> NSColor {
        let alpha = placeholderAlpha(increasedContrast: increasedContrast)
        return NSColor(name: nil) { appearance in
            var color = NSColor.labelColor
            appearance.performAsCurrentDrawingAppearance {
                color = NSColor.labelColor.usingColorSpace(.sRGB) ?? .labelColor
            }
            return color.withAlphaComponent(alpha)
        }
    }

    public nonisolated static func placeholderAlpha(increasedContrast: Bool) -> Double {
        increasedContrast ? 0.66 : 0.6
    }
}

/// What the state of something means, in pale colors. The system's are too strong for many small
/// marks beside each other. What means nothing of these is monochrome.
public enum StatusColor: CaseIterable, Sendable {
    case failed, done, waiting, working

    /// The fill of a small dot.
    public var mark: Ink { Ink(color: self, use: .mark) }

    /// The word beside it: strong enough to be read when small, and more so on a selected row.
    public func text(isSelected: Bool = false) -> Ink { Ink(color: self, use: isSelected ? .strongText : .text) }

    fileprivate nonisolated enum Use { case mark, text, strongText }

    public struct Ink: ShapeStyle {
        fileprivate let color: StatusColor
        fileprivate let use: Use

        public nonisolated func resolve(in environment: EnvironmentValues) -> Color.Resolved {
            let isStrong = use == .text && environment.colorSchemeContrast == .increased
            let hex = color.hex(isStrong ? .strongText : use, dark: environment.colorScheme == .dark)
            let part = { (shift: Int) in Double(hex >> shift & 0xFF) / 255 }
            return Color(.sRGB, red: part(16), green: part(8), blue: part(0)).resolve(in: environment)
        }
    }

    private nonisolated func hex(_ use: Use, dark: Bool) -> Int {
        let (mark, text, strongText) = switch (self, dark) {
        case (.failed, false): (0xF07F7F, 0xB91C1C, 0x991B1B)
        case (.done, false): (0x5CBF94, 0x047857, 0x065F46)
        case (.waiting, false): (0x6FA3F5, 0x1D4ED8, 0x1E40AF)
        case (.working, false): (0xE5B548, 0x92400E, 0x7C3E0C)
        case (.failed, true): (0xF5A3A3, 0xFECDCD, 0xFEE2E2)
        case (.done, true): (0x8FD9B0, 0xB4EFCB, 0xD1FAE0)
        case (.waiting, true): (0x93C5FD, 0xBFDBFE, 0xDBEAFE)
        case (.working, true): (0xF2D675, 0xFBE59A, 0xFEF3C7)
        }
        return switch use {
        case .mark: mark
        case .text: text
        case .strongText: strongText
        }
    }
}

/// In light darker than the system color, and darker still with Increase Contrast. A `Color` made of
/// an `NSColor` would not know of the contrast.
public struct SecondaryTextOnGlass: ShapeStyle {
    public nonisolated func resolve(in environment: EnvironmentValues) -> Color.Resolved {
        if environment.colorScheme == .dark { return Color(nsColor: .secondaryLabelColor).resolve(in: environment) }
        return Color.black.opacity(environment.colorSchemeContrast == .increased ? 0.62 : 0.55).resolve(in: environment)
    }
}

/// The fills: the text color at an alpha that depends on the theme, stronger with Increase Contrast.
/// Usable wherever a shape style is, e.g. `.background(Fill.hover, in: shape)`.
public enum Fill: ShapeStyle, CaseIterable, Sendable {
    /// The surface of a card.
    case card
    /// Under the pointer, and the faint fill of fields.
    case hover
    /// Selected, current or pressed; with `selectedEdge(in:)` around it.
    case selected
    /// Borders and separators.
    case border
    /// The track of a switch that is on. Strong enough to tell from off at a glance, but not so
    /// strong in dark that the light knob disappears into it.
    case on

    public nonisolated func alpha(dark: Bool, increasedContrast: Bool) -> Double {
        if self == .on {
            return increasedContrast ? (dark ? 0.65 : 1) : (dark ? 0.5 : 0.8)
        }
        // The strongest that keeps secondary text on it at 4.5:1 on the frame of a window.
        if self == .selected, dark, increasedContrast { return 0.22 }
        let base: Double = switch self {
        case .card: dark ? 0.045 : 0.025
        case .hover: dark ? 0.09 : 0.05
        case .selected: dark ? 0.18 : 0.10
        case .border: 0.14
        case .on: 0
        }
        return min(increasedContrast ? base * 2 : base, 1)
    }

    public nonisolated func resolve(in environment: EnvironmentValues) -> Color.Resolved {
        var color = Color.primary.resolve(in: environment)
        color.opacity = Float(alpha(
            dark: environment.colorScheme == .dark,
            increasedContrast: environment.colorSchemeContrast == .increased
        ))
        return color
    }

    /// Replaces the system's Increase Contrast for AppKit drawing (checks only).
    @MainActor public static var increasedContrastOverride: Bool?

    /// The fill for AppKit drawing, fixed to the given appearance (call at draw time).
    @MainActor public func nsColor(for appearance: NSAppearance) -> NSColor {
        let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let contrast = Self.increasedContrastOverride ?? NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast
        return NSColor.labelColor.withAlphaComponent(alpha(dark: dark, increasedContrast: contrast))
    }
}

extension StatusColor {
    /// Display names for the gallery.
    var name: String {
        switch self {
        case .failed: "Failed"
        case .done: "Done"
        case .waiting: "Waiting"
        case .working: "Working"
        }
    }
}

extension Fill {
    /// Display names for the gallery.
    var name: String {
        switch self {
        case .card: "Card"
        case .hover: "Hover"
        case .selected: "Selected"
        case .border: "Border"
        case .on: "On"
        }
    }
}
