// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// What the host offers for what the user types now, in whichever field that is.
@Observable
final class Offered {
    static let shared = Offered()

    private(set) var list: CompletionList?

    func show(_ list: CompletionList?) {
        if list != self.list { self.list = list }
    }
}

/// What is offered for what is typed in one field, and the keys that choose from it. The view with the
/// field has `.completes(_:in:rust:)`, and a `CompletionsView` beside the field shows the list.
@Observable
final class Completions {
    fileprivate let place: ComposePlace
    @ObservationIgnored private let editor: MessageEditor
    /// What is typed at the insertion point.
    var typed: Completing?
    /// What the user closed the list for.
    private var closed: Completing?
    fileprivate private(set) var highlighted = 0

    init(_ place: ComposePlace, of editor: MessageEditor) {
        self.place = place
        self.editor = editor
    }

    /// What fits what is typed. It may lag behind by a letter; what is shown is what a key takes.
    var items: [CompletionItem] {
        guard let typed, typed != closed, let list = Offered.shared.list, list.place == place else { return [] }
        switch (typed, list.of) {
        case (.file, .file), (.command, .command): return list.items
        default: return []
        }
    }

    /// Returns whether it handled the key, `nil` if it is not for the list as there is none.
    func press(_ key: CompletionKey) -> Bool? {
        let items = items
        guard !items.isEmpty else { return nil }
        let current = min(highlighted, items.count - 1)
        switch key {
        case .up: highlight((current + items.count - 1) % items.count, of: items)
        case .down: highlight((current + 1) % items.count, of: items)
        case .close, .cancel: closed = typed
        case .accept: take(items[current])
        case .submit:
            // It is written out already.
            if items[current].kind.bot == nil, editor.typedText == items[current].insert.trimmingCharacters(in: .whitespaces) { return false }
            take(items[current])
        }
        return true
    }

    fileprivate func take(_ item: CompletionItem) {
        editor.complete(with: item.insert, bot: item.kind.bot)
    }

    private func highlight(_ index: Int, of items: [CompletionItem]) {
        highlighted = index
        AccessibilityNotification.Announcement(items[index].title).post()
    }

    fileprivate func begin() {
        highlighted = 0
        if typed != closed { closed = nil }
    }
}

extension View {
    /// Has the host offer something for what is typed in the field of `completions`, in `session`.
    func completes(_ completions: Completions, in session: String?, rust: RustBridge) -> some View {
        let tell = {
            guard let session else { return }
            rust.send(.complete(session: session, place: completions.place, of: completions.typed))
        }
        return onChange(of: completions.typed) {
            completions.begin()
            tell()
        }
        .onChange(of: session) { completions.typed = nil }
        .onDisappear {
            guard completions.typed != nil else { return }
            completions.typed = nil
            tell()
        }
    }
}

struct CompletionsView: View {
    let completions: Completions
    var maxRows = 8

    var body: some View {
        FloatingList(completions.items.map(Completion.init), highlighted: completions.highlighted, maxRows: maxRows) { completion, isHighlighted in
            let item = completion.item
            ListRow(
                item.title, symbol: completion.symbol, detail: item.detail,
                label: item.detail.isEmpty ? item.title : item.title + ", " + item.detail,
                isSelected: isHighlighted, tooltip: item.detail.isEmpty ? item.title : item.detail
            ) { completions.take(item) }
        }
    }
}

extension View {
    /// The field that `completionsBeside` shows a list for, as far as that is not cut off.
    func completionsField() -> some View {
        anchorPreference(key: CompletionsField.self, value: .bounds) { $0 }
    }

    /// Shows the list over what scrolls, over or under the field in it, where there is more room.
    func completionsBeside(_ completions: Completions) -> some View {
        overlayPreferenceValue(CompletionsField.self) { field in
            if let field, !completions.items.isEmpty {
                GeometryReader { CompletionsBeside(completions: completions, field: $0[field], room: $0.size.height) }
            }
        }
    }
}

private struct CompletionsField: PreferenceKey {
    static let defaultValue: SwiftUI.Anchor<CGRect>? = nil

    static func reduce(value: inout SwiftUI.Anchor<CGRect>?, nextValue: () -> SwiftUI.Anchor<CGRect>?) {
        value = value ?? nextValue()
    }
}

private struct CompletionsBeside: View {
    let completions: Completions
    let field: CGRect
    /// The height of what shows.
    let room: CGFloat

    var body: some View {
        let above = field.minY, below = room - field.maxY
        let isAbove = above >= below
        // Its own inset, and the gaps to the field and to the edge.
        let rows = Int((max(above, below) - Spacing.standard * 4) / Sizing.row)
        if field.maxY > 0, field.minY < room {
            CompletionsView(completions: completions, maxRows: min(max(rows, 1), 8))
                .frame(width: field.width)
                .frame(height: 0, alignment: isAbove ? .bottom : .top)
                .offset(x: field.minX, y: isAbove ? field.minY - Spacing.standard : field.maxY + Spacing.standard)
        }
    }
}

private struct Completion: Identifiable {
    let item: CompletionItem

    var id: String { item.kind.bot.map { "\($0.ofProject)/\($0.bot.id)" } ?? item.insert }

    var symbol: String {
        switch item.kind {
        case .command: "command"
        case .file: "doc"
        case .folder: "folder"
        case let .bot(bot): bot.bot.symbol.name
        }
    }
}

extension CompletionKind {
    fileprivate var bot: PointedBot? {
        if case let .bot(bot) = self { bot } else { nil }
    }
}

/// The chat that comes into the window is of another host.
@_cdecl("redshift_ui_forget_completions")
public func redshiftUIForgetCompletions() { Offered.shared.show(nil) }
