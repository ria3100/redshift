// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import SwiftUI

/// The states every part shows, each visible without color.
enum Interaction: CaseIterable, Sendable {
    case normal, hovered, pressed, focused, disabled

    var name: String {
        switch self {
        case .normal: "Normal"
        case .hovered: "Hover"
        case .pressed: "Pressed"
        case .focused: "Focus"
        case .disabled: "Disabled"
        }
    }
}

extension EnvironmentValues {
    /// Shows a part in a fixed state, for the gallery (pointer and focus states cannot be produced
    /// there otherwise).
    @Entry var forcedInteraction: Interaction?
    /// Whether rows fill under the pointer. Off where a second fill would hide which row Return
    /// acts on.
    @Entry public var rowHover = true
    /// The button or menu around has the keyboard focus. SwiftUI tells that only outside of it.
    @Entry var hasFocus = false
    /// Called when a part was scrolled to because it got the focus; tells whether the end shows still.
    @Entry public var onReveal: (_ atEnd: Bool) -> Void = { _ in }
    /// The part is in a list that is one stop for Tab.
    @Entry var listStop: ListStop?
}

/// How the keyboard is at a part of a list that is one stop for Tab: the list has the focus, and its
/// keys go from part to part.
public struct ListStop {
    public let isCurrent: Bool
    let reveals: Bool
    let revealed: () -> Void

    /// - Parameters:
    ///   - reveals: It is to be scrolled into view; `revealed` is called once that is done.
    public init(isCurrent: Bool, reveals: Bool, revealed: @escaping () -> Void) {
        self.isCurrent = isCurrent
        self.reveals = reveals
        self.revealed = revealed
    }
}

/// Tells the look of a button or menu whether it has the focus, in place of the system's ring.
struct FocusReader: ViewModifier {
    @FocusState private var focused: Bool
    @Environment(\.listStop) private var stop

    func body(content: Content) -> some View {
        content
            .focused($focused)
            .focusEffectDisabled()
            .environment(\.hasFocus, stop?.isCurrent ?? focused)
    }
}

/// Draws the focus ring of a button or menu from outside.
struct OwnFocusRing: ViewModifier {
    let radius: CGFloat
    let place: FocusRingPlace
    @FocusState private var focused: Bool
    @Environment(\.listStop) private var stop

    func body(content: Content) -> some View {
        content
            .focused($focused)
            .focusEffectDisabled()
            .focusRing(stop?.isCurrent ?? focused, in: RoundedRectangle.rounded(radius), place)
    }
}

/// Where a focus ring is drawn.
public enum FocusRingPlace: Sendable {
    /// Around the part.
    case around
    /// Apart from it: for text or a symbol without a shape of its own.
    case apart
    /// On its inside: for parts that reach the edge of what cuts them off.
    case inside

    var inset: CGFloat {
        switch self {
        case .around: -Sizing.focusRing / 2
        case .apart: -Spacing.small
        case .inside: Sizing.focusRing / 2
        }
    }
}

/// What a part looks like right now: the real pointer, press and focus, or the forced state.
struct InteractionState {
    var hovered: Bool
    var pressed: Bool
    var focused: Bool
    var enabled: Bool

    init(hovered: Bool, pressed: Bool, focused: Bool, enabled: Bool, forced: Interaction?) {
        self.hovered = (hovered || forced == .hovered) && enabled
        self.pressed = (pressed || forced == .pressed) && enabled
        self.focused = focused || forced == .focused
        self.enabled = enabled && forced != .disabled
        if !self.enabled {
            self.hovered = false
            self.pressed = false
        }
    }
}

/// The keyboard focus ring of a part. A key that moves the focus to it scrolls it into view.
struct FocusRing<S: Shape>: ViewModifier {
    let shape: S
    let visible: Bool
    let place: FocusRingPlace
    let below: CGFloat
    @Environment(\.appearsActive) private var isActive

    func body(content: Content) -> some View {
        content.overlay {
            if visible {
                shape
                    .stroke(ColorRole.focusRing, lineWidth: Sizing.focusRing)
                    .padding(place.inset)
                    // A sheet or another app takes the keys meanwhile.
                    .opacity(isActive ? 1 : 0)
                    .background { RevealedByKey(below: below) }
                    .allowsHitTesting(false)
            }
        }
    }
}

extension NSApplication {
    /// The user's last input was a key. The focus shows only after the key is up.
    public var isUsedByKey: Bool {
        switch currentEvent?.type {
        case .keyDown, .keyUp, .flagsChanged: true
        default: false
        }
    }
}

/// Scrolls to where it is when it appears because of a key.
private struct RevealedByKey: NSViewRepresentable {
    let below: CGFloat
    @Environment(\.onReveal) private var onReveal
    @Environment(\.listStop) private var stop

    func makeNSView(context: Context) -> NSView {
        let view = RevealView()
        view.below = below
        view.onReveal = onReveal
        view.stop = stop
        return view
    }

    func updateNSView(_: NSView, context: Context) {}
}

private final class RevealView: NSView {
    var below: CGFloat = 0
    var onReveal: (Bool) -> Void = { _ in }
    var stop: ListStop?

    override var isFlipped: Bool { true }
    override func hitTest(_: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil, stop?.reveals ?? NSApp.isUsedByKey else { return }
        // It has its place only after the layout.
        DispatchQueue.main.async { [weak self] in self?.reveal() }
    }

    private func reveal() {
        stop?.revealed()
        var area = bounds.insetBy(dx: 0, dy: -Spacing.standard)
        area.origin.y -= below
        area.size.height += below
        guard scrollToVisible(area), let scroll = enclosingScrollView, let content = scroll.documentView else { return }
        onReveal(scroll.documentVisibleRect.maxY >= content.bounds.maxY - Spacing.standard)
    }
}

/// Scrolls a system control into view when a key moves the focus to it. Those with a ring of their own do so already.
private struct RevealedFocus: ViewModifier {
    @FocusState private var focused: Bool

    func body(content: Content) -> some View {
        content.focused($focused).background { if focused { RevealedByKey(below: 0) } }
    }
}

extension View {
    public func revealsFocus() -> some View { modifier(RevealedFocus()) }

    /// - Parameter below: The height of what covers the top of the scroll view, a pinned header.
    public func focusRing(_ visible: Bool, in shape: some Shape, _ place: FocusRingPlace = .around, below: CGFloat = 0) -> some View {
        modifier(FocusRing(shape: shape, visible: visible, place: place, below: below))
    }

    /// Makes a part one of those that the arrow keys go through in a list that is one stop for Tab.
    public func listStop(_ stop: ListStop) -> some View {
        focusable(false).environment(\.listStop, stop)
    }

    /// The disabled look: the whole part at 40% opacity.
    func disabledLook(_ enabled: Bool) -> some View {
        opacity(enabled ? 1 : Sizing.disabledOpacity)
    }
}
