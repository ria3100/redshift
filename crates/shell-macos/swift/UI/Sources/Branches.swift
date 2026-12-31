// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let panelWidth: CGFloat = 360
/// Rows shown before the list scrolls.
private let maxRows = 9

/// The branches that a new worktree can begin at, with a field that searches them. The keyboard stays
/// in the field.
struct BranchPanel: View {
    let list: BranchList
    let session: String
    let send: (Action) -> Void
    @State private var query: String
    @State private var highlighted: Int?

    init(list: BranchList, session: String, send: @escaping (Action) -> Void) {
        self.list = list
        self.session = session
        self.send = send
        _query = State(initialValue: list.query)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            SearchField(
                L10n.placeBranchSearch, text: $query, clearLabel: L10n.placeBranchSearchClear, placeholder: L10n.placeBranchSearch,
                onSubmit: { if let highlighted, list.items.indices.contains(highlighted) { choose(list.items[highlighted]) } },
                onCommand: press,
                onMake: { field in DispatchQueue.main.async { field.window?.makeFirstResponder(field) } }
            )
            rows
            if let note { caption(note) }
        }
        .padding(Spacing.medium)
        .frame(width: panelWidth)
        .onChange(of: query) { send(.listBranches(session: session, query: query)) }
        .onChange(of: list.query) { highlighted = list.query.isEmpty || list.items.isEmpty ? nil : 0 }
        .onChange(of: list.isLoading) { if !list.query.isEmpty, !list.items.isEmpty { highlighted = 0 } }
    }

    private var rows: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(Array(list.items.enumerated()), id: \.element.start) { index, item in
                        row(item, isHighlighted: index == highlighted)
                    }
                }
            }
            .frame(height: CGFloat(min(list.items.count, maxRows)) * Sizing.row)
            .fadingScrollEdges()
            .onChange(of: highlighted) { if let highlighted, list.items.indices.contains(highlighted) { proxy.scrollTo(list.items[highlighted].start) } }
        }
    }

    private var note: String? {
        if list.isLoading { return L10n.placeBranchLoading }
        if list.items.isEmpty { return L10n.placeBranchNone }
        return list.isCut ? L10n.placeBranchCut(count: list.items.count) : nil
    }

    private func caption(_ text: String) -> some View {
        Text(text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .padding(.horizontal, Spacing.standard)
    }

    private func row(_ item: BranchItem, isHighlighted: Bool) -> some View {
        ListRow(
            item.title, symbol: item.isChosen ? "checkmark" : "arrow.triangle.branch", detail: item.kind ?? "",
            label: item.spoken, isSelected: isHighlighted, tooltip: item.name
        ) { choose(item) }
    }

    private func choose(_ item: BranchItem) {
        send(.setStart(session: session, start: item.start))
    }

    private func press(_ command: Selector) -> Bool {
        switch command {
        case #selector(NSResponder.moveUp(_:)): move(by: -1)
        case #selector(NSResponder.moveDown(_:)): move(by: 1)
        case #selector(NSResponder.cancelOperation(_:)) where query.isEmpty: send(.listBranches(session: session, query: nil))
        default: return false
        }
        return true
    }

    private func move(by step: Int) {
        let count = list.items.count
        guard count > 0 else { return }
        let next = highlighted.map { ($0 + step + count) % count } ?? (step > 0 ? 0 : count - 1)
        highlighted = next
        AccessibilityNotification.Announcement(list.items[next].spoken).post()
    }
}

extension BranchItem {
    fileprivate var title: String {
        if case .latestMain = start { return L10n.placeBranchLatest(branch: name) }
        return name
    }

    /// What tells it from a branch on this Mac.
    fileprivate var kind: String? {
        switch start {
        case .current: L10n.placeBranchCurrent
        case .remote: L10n.placeBranchRemote
        case .latestMain, .local: nil
        }
    }

    fileprivate var spoken: String {
        [title, kind, isChosen ? L10n.placeBranchChosen : nil].compactMap(\.self).formatted(.list(type: .and, width: .narrow))
    }
}
