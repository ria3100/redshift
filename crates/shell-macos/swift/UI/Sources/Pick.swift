// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let sheetWidth: CGFloat = 520
private let listHeight: CGFloat = 300

extension StartPick: Identifiable {}

/// The pull requests that a new worktree can begin with, with a field that finds them. The keyboard
/// stays in the field.
struct StartPicker: View {
    let pick: StartPick
    let session: String
    let send: (Action) -> Void
    @State private var query: String
    @State private var chosen: UInt32?

    init(pick: StartPick, session: String, send: @escaping (Action) -> Void) {
        self.pick = pick
        self.session = session
        self.send = send
        _query = State(initialValue: pick.query)
        _chosen = State(initialValue: pick.items.first?.number)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            Text(L10n.startTitle).textRole(.heading, weight: .semibold).accessibilityAddTraits(.isHeader)
            Picker(L10n.startKind, selection: kind) {
                Text(L10n.startPulls).tag(PickKind.pulls)
                Text(L10n.startIssues).tag(PickKind.issues)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            SearchField(
                L10n.startSearch, text: $query, clearLabel: L10n.startSearchClear, placeholder: L10n.startSearch,
                onSubmit: take,
                onCommand: press,
                onMake: { field in DispatchQueue.main.async { field.window?.makeFirstResponder(field) } }
            )
            list
            note(item?.note ?? (pick.kind == .issues ? L10n.startIssueNote : L10n.startNote))
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.dialogCancel, action: close)
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
                Button(begin, action: take)
                    .buttonStyle(.primary)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!canTake)
            }
            .controlSize(.large)
        }
        .padding(Spacing.section)
        .frame(width: sheetWidth)
        .onChange(of: query) { send(.pickStart(session: session, kind: pick.kind, query: query)) }
        .onChange(of: pick.items.map(\.number)) { _, numbers in
            if chosen.map(numbers.contains) != true { chosen = numbers.first }
        }
    }

    private var item: PickItem? { pick.items.first { $0.number == chosen } }

    private var kind: Binding<PickKind> {
        Binding { pick.kind } set: { send(.pickStart(session: session, kind: $0, query: query)) }
    }

    private var begin: String {
        guard let item else { return pick.kind == .issues ? L10n.startBeginIssue : L10n.startBegin }
        if item.hasSession, !item.canBegin { return L10n.startShow }
        return item.kind == .issues ? L10n.startBeginIssue : L10n.startBegin
    }

    /// Not one that the typed text may not find.
    private var canTake: Bool {
        guard let item, !pick.isLoading, query == pick.query else { return false }
        return item.hasSession || item.canBegin
    }

    private var list: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(pick.items, id: \.number) { item in
                        PickRow(item: item, isChosen: item.number == chosen) { chosen = item.number }
                    }
                    if let status { note(status).frame(maxWidth: .infinity).padding(Spacing.medium) }
                    if let trouble = pick.trouble { TroubleGuide(trouble: trouble) }
                }
            }
            .frame(height: listHeight)
            .fadingScrollEdges()
            .onChange(of: chosen) { if let chosen { proxy.scrollTo(chosen) } }
        }
    }

    private var status: String? {
        if pick.isLoading { return pick.items.isEmpty ? (pick.kind == .issues ? L10n.startLoadingIssues : L10n.startLoading) : nil }
        return switch pick.miss {
        case .nothing: pick.kind == .issues ? L10n.startNoneIssues : L10n.startNone
        case let .noSuch(number): L10n.startNoSuch(number: String(number))
        case .elsewhere: L10n.startElsewhere
        case nil: pick.isCut ? L10n.startCut(count: pick.items.count) : nil
        }
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func take() {
        if canTake, let chosen { send(.startWith(session: session, number: chosen)) }
    }

    private func close() { send(.pickStart(session: session, kind: pick.kind, query: nil)) }

    private func press(_ command: Selector) -> Bool {
        switch command {
        case #selector(NSResponder.moveUp(_:)): move(by: -1)
        case #selector(NSResponder.moveDown(_:)): move(by: 1)
        case #selector(NSResponder.cancelOperation(_:)) where query.isEmpty: close()
        default: return false
        }
        return true
    }

    private func move(by step: Int) {
        let count = pick.items.count
        guard count > 0 else { return }
        let now = pick.items.firstIndex { $0.number == chosen }
        let next = pick.items[now.map { ($0 + step + count) % count } ?? 0]
        chosen = next.number
        AccessibilityNotification.Announcement(next.spoken).post()
    }
}

private struct PickRow: View {
    let item: PickItem
    let isChosen: Bool
    let choose: () -> Void

    var body: some View {
        Button(action: choose) {
            HStack(spacing: Spacing.standard) {
                VStack(alignment: .leading, spacing: Spacing.tight) {
                    Text(verbatim: item.title).textRole(.body).lineLimit(1)
                    Text(verbatim: item.detail)
                        .textRole(.caption)
                        .foregroundStyle(.readableSecondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                Spacer(minLength: 0)
                ForEach(item.marks, id: \.self) { Badge($0).fixedSize() }
            }
            .padding(.horizontal, Spacing.standard)
            .padding(.vertical, Spacing.small)
            .help(item.title)
        }
        .buttonStyle(.row(selected: isChosen))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(item.spoken)
        .accessibilityAddTraits(isChosen ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction(.default, choose)
    }
}

extension PickItem {
    fileprivate var detail: String { (["#\(number)", author] + (branch.isEmpty ? [] : [branch])).joined(separator: " · ") }

    fileprivate var marks: [String] {
        let stands: String? = switch state {
        case .draft: L10n.publishDraft
        case .merged: L10n.publishMerged
        case .closed: L10n.publishClosed
        case .open: nil
        }
        return [isFork ? L10n.startFork : nil, stands, hasSession ? L10n.startExists : nil].compactMap(\.self)
    }

    /// What the user should know before beginning with it.
    fileprivate var note: String? {
        if let openIn { return L10n.startOpen(folder: openIn) }
        if kind == .issues { return L10n.startIssueNote }
        return canBegin && !canPush ? L10n.startNoPush : nil
    }

    fileprivate var spoken: String {
        ([title, "#\(number)", author, branch].filter { !$0.isEmpty } + marks).formatted(.list(type: .and, width: .narrow))
    }
}
