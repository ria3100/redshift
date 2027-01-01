// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import SwiftUI

/// Text sizes by role. Set text apart by color first (text, secondary, tertiary), then by weight,
/// and only then by size; at most three sizes on one screen. 11 and 13 are the system's small and
/// regular sizes.
nonisolated public enum TextRole: CaseIterable, Sendable {
    /// Notes and descriptions.
    case caption
    /// Body text and controls.
    case body
    /// Rows of a sidebar list.
    case listRow
    /// Headings and large search fields.
    case heading
    /// Page titles.
    case title
    /// Introductory text under a display title.
    case lead
    /// The title of a page that greets (the tour's first and last pages).
    case display

    public var size: CGFloat {
        switch self {
        case .caption: 11
        case .body: 13
        case .listRow: 14
        case .heading: 17
        case .title: 22
        case .lead: 14
        case .display: 30
        }
    }

    public func font(_ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight)
    }

    public func nsFont(_ weight: NSFont.Weight = .regular) -> NSFont {
        .systemFont(ofSize: size, weight: weight)
    }

    var name: String {
        switch self {
        case .caption: "Caption"
        case .body: "Body"
        case .listRow: "List row"
        case .heading: "Heading"
        case .title: "Title"
        case .lead: "Lead"
        case .display: "Display"
        }
    }
}

/// What the user reads at a size of their own. This Mac keeps it, like the widths of the panels.
nonisolated public enum ReadingSize: String, CaseIterable, Sendable {
    case conversation = "ConversationTextSize"
    /// Also changes and terminals.
    case code = "CodeTextSize"

    /// The role that has the size which the user chooses. All others stay as far from it as they are.
    fileprivate var role: TextRole {
        switch self {
        case .conversation: .listRow
        case .code: .body
        }
    }

    public var standard: Int { Int(role.size) }

    public var choices: ClosedRange<Int> {
        switch self {
        case .conversation: 12 ... 20
        case .code: 11 ... 18
        }
    }

    /// The choice that is nearest to what was kept.
    public func choice(for kept: Int) -> Int { min(max(kept, choices.lowerBound), choices.upperBound) }

    /// By how much a kept size differs from the standard one.
    fileprivate func difference(_ kept: Int) -> CGFloat { CGFloat(choice(for: kept) - standard) }
}

/// No text gets smaller by a choice.
nonisolated private let leastSize: CGFloat = 10

/// How large text is in a part of a screen.
nonisolated public struct TextSizes: Equatable, Sendable {
    fileprivate var conversation: CGFloat = 0
    fileprivate var code: CGFloat = 0

    /// As the roles have them.
    public init() {}

    /// From what is kept of the user's choices.
    public init(conversation: Int, code: Int) {
        self.conversation = ReadingSize.conversation.difference(conversation)
        self.code = ReadingSize.code.difference(code)
    }

    public func size(_ role: TextRole) -> CGFloat { max(role.size + conversation, leastSize) }

    public func codeSize(_ role: TextRole = .caption) -> CGFloat { max(role.size + code, leastSize) }

    /// The width for text that needs `width` at the size of the role.
    public func width(_ width: CGFloat, _ role: TextRole) -> CGFloat {
        (width * size(role) / role.size).rounded(.up)
    }

    /// The width for code that needs `width` at the size of the role.
    public func codeWidth(_ width: CGFloat, _ role: TextRole = .caption) -> CGFloat {
        (width * codeSize(role) / role.size).rounded(.up)
    }

    public func nsFont(_ role: TextRole) -> NSFont { .systemFont(ofSize: size(role)) }

    public func codeNSFont(_ role: TextRole = .caption) -> NSFont { .monospacedSystemFont(ofSize: codeSize(role), weight: .regular) }
}

extension EnvironmentValues {
    /// Those of the roles, except in what has `readingSizes`.
    @Entry public var textSizes = TextSizes()
}

extension View {
    /// Sets the font to a text role.
    public func textRole(_ role: TextRole, weight: Font.Weight = .regular) -> some View {
        modifier(RoleFont(role: role, weight: weight))
    }

    /// A text role in the monospaced design, for text to copy as it is (a command, a variable).
    public func codeText(_ role: TextRole = .caption) -> some View {
        modifier(CodeFont(role: role))
    }

    /// Has the text in it follow the sizes that the user chose: all of it, or only code. Text buttons
    /// and fields keep theirs.
    public func readingSizes(onlyCode: Bool = false) -> some View {
        modifier(ReadingSizes(onlyCode: onlyCode))
    }
}

private struct RoleFont: ViewModifier {
    let role: TextRole
    let weight: Font.Weight
    @Environment(\.textSizes) private var sizes

    func body(content: Content) -> some View {
        content.font(.system(size: sizes.size(role), weight: weight))
    }
}

private struct CodeFont: ViewModifier {
    let role: TextRole
    @Environment(\.textSizes) private var sizes

    func body(content: Content) -> some View {
        content.font(.system(size: sizes.codeSize(role), design: .monospaced))
    }
}

private struct ReadingSizes: ViewModifier {
    let onlyCode: Bool
    @AppStorage(ReadingSize.conversation.rawValue) private var conversation = ReadingSize.conversation.standard
    @AppStorage(ReadingSize.code.rawValue) private var code = ReadingSize.code.standard

    func body(content: Content) -> some View {
        content.environment(\.textSizes, TextSizes(conversation: onlyCode ? ReadingSize.conversation.standard : conversation, code: code))
    }
}
