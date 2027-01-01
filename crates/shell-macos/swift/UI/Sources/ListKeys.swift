// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// What a key does in a list that is one stop for Tab.
enum ListKey {
    case previous, next, previousGroup, nextGroup, close, open, press, leave
    /// They scroll without moving the keyboard's spot.
    case toStart, toEnd, pageUp, pageDown
}

/// Makes a scroll view one stop for Tab, however long its content is: the arrow keys go through what
/// can be pressed in it, which has no focus of its own (`listStop`).
struct ListKeys: ViewModifier {
    let label: String
    let hint: String
    /// What the keyboard is at, for VoiceOver.
    let value: String
    let focused: FocusState<Bool>.Binding
    @Binding var position: ScrollPosition
    /// The height of what covers the top, a pinned header.
    var covered: CGFloat = 0
    /// Returns whether it did what the key is for. Those that scroll do so by themselves otherwise.
    let act: (ListKey) -> Bool
    @State private var page = Page()

    /// What shows. Not observed: a scroll by mouse draws nothing again.
    private final class Page {
        var top: CGFloat = 0
        var height: CGFloat = 0
    }

    func body(content: Content) -> some View {
        // Beside the content, so that each row stays an element of its own, and before what else takes
        // the focus in it.
        ZStack {
            Color.clear
                .focusable(interactions: .activate)
                .focused(focused)
                .focusEffectDisabled()
                .onKeyPress(phases: [.down, .repeat], action: press)
                .accessibilityElement()
                .accessibilityLabel(label)
                .accessibilityValue(value)
                .accessibilityHint(hint)
            content
                .scrollPosition($position)
                .onScrollGeometryChange(for: CGRect.self, of: \.shown) { _, area in
                    page.top = area.minY
                    page.height = area.height
                }
        }
        .focusSection()
    }

    private func press(_ press: KeyPress) -> KeyPress.Result {
        guard let key = key(press) else { return .ignored }
        if act(key) { return .handled }
        switch key {
        case .toStart: position.scrollTo(edge: .top)
        case .toEnd: position.scrollTo(edge: .bottom)
        case .pageUp: position.scrollTo(y: max(page.top - page.height + covered, 0))
        case .pageDown: position.scrollTo(y: page.top + page.height - covered)
        default: return .ignored
        }
        return .handled
    }

    private func key(_ press: KeyPress) -> ListKey? {
        let modifiers = press.modifiers.intersection([.command, .control, .option, .shift])
        if modifiers == .option {
            return switch press.key {
            case .upArrow: .previousGroup
            case .downArrow: .nextGroup
            default: nil
            }
        }
        guard modifiers.isEmpty else { return nil }
        return switch press.key {
        case .upArrow: .previous
        case .downArrow: .next
        case .leftArrow: .close
        case .rightArrow: .open
        case .return, .space: .press
        case .escape: .leave
        case .home: .toStart
        case .end: .toEnd
        case .pageUp: .pageUp
        case .pageDown: .pageDown
        default: nil
        }
    }
}

extension ScrollGeometry {
    /// The part of the content that shows, without what its margins cover. `ScrollPosition` counts
    /// from there too, `contentOffset` from above the margin.
    var shown: CGRect {
        CGRect(origin: CGPoint(x: contentOffset.x + contentInsets.leading, y: contentOffset.y + contentInsets.top), size: containerSize)
    }
}
