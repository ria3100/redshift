// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let commentButtonSide: CGFloat = 18
private let headerHeight: CGFloat = 36

/// A comment being written; `comment` is the one it changes.
struct CommentDraft: Equatable {
    var comment: String?
    let path: String
    let side: LineSide
    /// Where it began; another line extends it from here.
    let anchor: UInt32
    var first: UInt32
    var last: UInt32
    var text = ""

    func covers(_ line: LineItem) -> Bool {
        guard line.side == side, let number = line.number else { return false }
        return (first...last).contains(number)
    }
}

extension LineItem {
    var side: LineSide { kind == .removed ? .old : .new }
    var number: UInt32? { kind == .removed ? old : new }
}

private enum DiffRow {
    case gap(String)
    case line(LineItem)
    case comment(CommentItem)
    case editor
}

@Observable
final class ChangesModel {
    private(set) var snapshot: ChangesSnapshot
    /// Rows by file, without those of folded files.
    fileprivate private(set) var rows: [String: [DiffRow]] = [:]
    private var folded: Set<String> = []
    private var drafts: [String: CommentDraft] = [:]

    init(_ snapshot: ChangesSnapshot) {
        self.snapshot = snapshot
        arrange()
    }

    func apply(_ new: ChangesSnapshot) {
        if new.session != snapshot.session { folded = [] }
        snapshot = new
        arrange()
    }

    /// The comment being written for the session.
    var draft: CommentDraft? {
        get { snapshot.session.flatMap { drafts[$0] } }
        set {
            guard let session = snapshot.session else { return }
            let moves = drafts[session]?.path != newValue?.path || drafts[session]?.last != newValue?.last
                || drafts[session]?.side != newValue?.side || drafts[session]?.comment != newValue?.comment
            drafts[session] = newValue
            if moves { arrange() }
        }
    }

    func isFolded(_ path: String) -> Bool { folded.contains(path) }

    func fold(_ path: String) {
        if folded.remove(path) == nil { folded.insert(path) }
        arrange()
    }

    /// Comments on files that are not among the changes any more.
    var strayComments: [CommentItem] {
        let paths = Set(snapshot.files.map(\.path))
        return snapshot.comments.filter { !paths.contains($0.path) }
    }

    private func arrange() {
        rows = [:]
        for file in snapshot.files where !folded.contains(file.path) {
            rows[file.path] = arrange(file)
        }
    }

    private func arrange(_ file: FileItem) -> [DiffRow] {
        var waiting = snapshot.comments.filter { $0.path == file.path }
        let draft = draft.flatMap { $0.path == file.path ? $0 : nil }
        var body: [DiffRow] = []
        var hasEditor = false
        for (index, hunk) in file.hunks.enumerated() {
            if index > 0 || !hunk.context.isEmpty { body.append(.gap(hunk.context)) }
            for line in hunk.lines {
                body.append(.line(line))
                while let at = waiting.firstIndex(where: { $0.side == line.side && $0.last == line.number }) {
                    let comment = waiting.remove(at: at)
                    if draft?.comment != comment.id { body.append(.comment(comment)) }
                }
                if let draft, !hasEditor, draft.side == line.side, draft.last == line.number {
                    body.append(.editor)
                    hasEditor = true
                }
            }
        }
        // Their lines are not shown any more.
        var start = waiting.filter { $0.id != draft?.comment }.map(DiffRow.comment)
        if draft != nil, !hasEditor { start.append(.editor) }
        return start + body
    }
}

struct ChangesScreen: View {
    @Bindable var model: ChangesModel
    let rust: RustBridge

    var body: some View {
        VStack(spacing: 0) {
            topBar
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .panel()
                .padding([.trailing, .bottom], Spacing.standard)
        }
        .ignoresSafeArea()
    }

    private var topBar: some View {
        let files = model.snapshot.files
        return HStack(spacing: Spacing.standard) {
            scopeMenu
            if !files.isEmpty {
                LineCounts(added: files.reduce(0) { $0 + $1.added }, removed: files.reduce(0) { $0 + $1.removed }, onGlass: true)
                    .textRole(.caption)
            }
            Spacer(minLength: 0)
            IconButton(L10n.changesClose, symbol: "xmark", size: .toolbar, tooltip: L10n.changesClose + " (⌘D)") {
                rust.send(.toggleChanges)
            }
        }
        .padding(.horizontal, Spacing.standard)
        .topBar()
    }

    private var scopeMenu: some View {
        Menu {
            item(.uncommitted, L10n.changesUncommitted)
            item(.branch, branchTitle)
            if let turn = model.snapshot.lastTurn { item(.turn(id: turn), L10n.changesLastTurn) }
        } label: {
            HStack(spacing: Spacing.small) {
                Text(title).textRole(.body, weight: .semibold).lineLimit(1)
                Image(systemName: "chevron.down").textRole(.caption).accessibilityHidden(true)
            }
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .help(L10n.changesScope)
    }

    private func item(_ scope: ChangesScope, _ title: String) -> some View {
        Toggle(title, isOn: Binding(get: { model.snapshot.scope == scope }, set: { _ in rust.send(.showChanges(scope: scope)) }))
    }

    private var branchTitle: String {
        model.snapshot.base.map { L10n.changesSince(branch: $0) } ?? L10n.changesBranch
    }

    private var title: String {
        switch model.snapshot.scope {
        case .uncommitted: L10n.changesUncommitted
        case .branch: branchTitle
        case let .turn(id): id == model.snapshot.lastTurn ? L10n.changesLastTurn : L10n.changesTurn
        }
    }

    @ViewBuilder
    private var content: some View {
        switch model.snapshot.state {
        case .loading:
            ProgressView().controlSize(.small)
        case .noSession:
            EmptyState(L10n.chatNoSessionTitle, symbol: "plus.forwardslash.minus")
        case .noRepository:
            EmptyState(L10n.changesNoRepositoryTitle, symbol: "plus.forwardslash.minus", message: L10n.changesNoRepositoryMessage)
        case .noBase:
            EmptyState(L10n.changesNoBaseTitle, symbol: "arrow.triangle.branch", message: L10n.changesNoBaseMessage)
        case let .failed(text):
            EmptyState(L10n.changesFailed, symbol: "exclamationmark.triangle", message: text)
        case .ready:
            if model.snapshot.files.isEmpty, model.strayComments.isEmpty {
                EmptyState(L10n.changesNone, symbol: "checkmark")
            } else {
                files
            }
        }
    }

    private var files: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: .sectionHeaders) {
                ForEach(model.strayComments, id: \.id) { comment in
                    VStack(alignment: .leading, spacing: Spacing.small) {
                        Text(comment.path).codeText().foregroundStyle(ColorRole.secondaryText)
                        CommentCard(comment: comment, model: model, rust: rust)
                    }
                    .padding(Spacing.standard)
                }
                ForEach(model.snapshot.files, id: \.path) { file in
                    Section {
                        FileRows(file: file, rows: model.rows[file.path] ?? [], model: model, rust: rust)
                    } header: {
                        FileHeader(file: file, isFolded: model.isFolded(file.path)) { model.fold(file.path) }
                    }
                }
            }
        }
    }
}

private struct FileHeader: View {
    let file: FileItem
    let isFolded: Bool
    let fold: () -> Void

    var body: some View {
        Button(action: fold) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: "chevron.right")
                    .font(TextRole.caption.font(.semibold))
                    .foregroundStyle(ColorRole.secondaryText)
                    .rotationEffect(.degrees(isFolded ? 0 : 90))
                    .accessibilityHidden(true)
                Text(file.path)
                    .textRole(.body, weight: .medium)
                    .strikethrough(file.change == .deleted)
                    .lineLimit(1)
                    .truncationMode(.head)
                if let label { Badge(label) }
                Spacer(minLength: 0)
                LineCounts(added: file.added, removed: file.removed)
                    .textRole(.caption)
            }
            .padding(.horizontal, Spacing.medium)
            .frame(height: headerHeight)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .overlay(alignment: .bottom) { Rectangle().fill(Fill.border).frame(height: 1) }
        .help(file.oldPath.map { "\($0) → \(file.path)" } ?? file.path)
    }

    private var label: String? {
        switch file.change {
        case .added: L10n.changesAdded
        case .deleted: L10n.changesDeleted
        case .renamed: L10n.changesRenamed
        case .modified: nil
        }
    }
}

private struct FileRows: View {
    let file: FileItem
    let rows: [DiffRow]
    let model: ChangesModel
    let rust: RustBridge

    var body: some View {
        Group {
            ForEach(rows.indices, id: \.self) { index in
                switch rows[index] {
                case let .gap(context):
                    Text(context.isEmpty ? "⋯" : context)
                        .codeText()
                        .foregroundStyle(ColorRole.secondaryText)
                        .lineLimit(1)
                        .padding(.horizontal, Spacing.medium)
                        .padding(.vertical, Spacing.small)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Fill.hover)
                case let .line(line):
                    LineRow(line: line, isCovered: covers(line)) { extends in comment(on: line, extends: extends) }
                case let .comment(comment):
                    CommentCard(comment: comment, model: model, rust: rust)
                        .padding(Spacing.standard)
                case .editor:
                    CommentEditor(model: model, rust: rust)
                        .padding(Spacing.standard)
                }
            }
            if !model.isFolded(file.path) {
                if file.binary { note(L10n.changesBinary) }
                if file.cut { note(L10n.changesCut) }
            }
        }
        .cutOff(under: headerHeight)
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .padding(Spacing.medium)
    }

    private func covers(_ line: LineItem) -> Bool {
        guard let draft = model.draft, draft.path == file.path else { return false }
        return draft.covers(line)
    }

    private func comment(on line: LineItem, extends: Bool) {
        guard let number = line.number else { return }
        if extends, var draft = model.draft, draft.comment == nil, draft.path == file.path, draft.side == line.side {
            draft.first = min(draft.anchor, number)
            draft.last = max(draft.anchor, number)
            model.draft = draft
        } else {
            // What was typed moves along instead of being lost.
            let text = model.draft.flatMap { $0.comment == nil ? $0.text : nil } ?? ""
            model.draft = CommentDraft(path: file.path, side: line.side, anchor: number, first: number, last: number, text: text)
        }
    }
}

private struct LineRow: View {
    let line: LineItem
    let isCovered: Bool
    /// Starts a comment, or extends the one being written to this line.
    let comment: (Bool) -> Void
    @State private var hovered = false

    var body: some View {
        DiffLine(line: line, isCovered: isCovered)
        .overlay(alignment: .leading) {
            if hovered {
                Button { comment(NSEvent.modifierFlags.contains(.shift)) } label: {
                    Image(systemName: "plus")
                        .font(TextRole.caption.font(.bold))
                        .foregroundStyle(ColorRole.page)
                        .frame(width: commentButtonSide, height: commentButtonSide)
                        .background(ColorRole.text, in: RoundedRectangle.rounded(Radius.button))
                }
                .buttonStyle(.plain)
                .padding(.leading, Spacing.small)
                .help(L10n.changesCommentHelp)
            }
        }
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .accessibilityElement(children: .combine)
        .accessibilityAction(named: L10n.changesComment) { comment(false) }
    }
}

private func lines(_ first: UInt32, _ last: UInt32) -> String {
    first == last ? L10n.changesLine(line: Int(first)) : L10n.changesLineRange(first: Int(first), last: Int(last))
}

private struct CommentCard: View {
    let comment: CommentItem
    let model: ChangesModel
    let rust: RustBridge

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            HStack(spacing: Spacing.small) {
                Text(lines(comment.first, comment.last))
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                Spacer(minLength: 0)
                IconButton(L10n.changesCommentEdit, symbol: "pencil") {
                    model.draft = CommentDraft(
                        comment: comment.id, path: comment.path, side: comment.side,
                        anchor: comment.first, first: comment.first, last: comment.last, text: comment.text
                    )
                }
                IconButton(L10n.changesCommentDelete, symbol: "trash") {
                    if let session = model.snapshot.session { rust.send(.deleteComment(session: session, id: comment.id)) }
                }
            }
            Text(comment.text)
                .textRole(.body)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(Spacing.medium)
        .frame(maxWidth: .infinity, alignment: .leading)
        .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
    }
}

private struct CommentEditor: View {
    let model: ChangesModel
    let rust: RustBridge

    var body: some View {
        if let draft = model.draft {
            VStack(alignment: .leading, spacing: Spacing.standard) {
                Text(lines(draft.first, draft.last))
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                MessageInput(
                    text: Binding(get: { model.draft?.text ?? "" }, set: { model.draft?.text = $0 }),
                    label: L10n.changesCommentPlaceholder,
                    focus: "\(draft.path)/\(draft.anchor)/\(draft.comment ?? "")",
                    onSubmit: save
                )
                HStack(spacing: Spacing.standard) {
                    Spacer(minLength: 0)
                    Button(L10n.dialogCancel) { model.draft = nil }
                        .buttonStyle(.normal)
                        .keyboardShortcut(.cancelAction)
                    Button(draft.comment == nil ? L10n.changesCommentAdd : L10n.botsEditorSave, action: save)
                        .buttonStyle(.primary)
                        .disabled(isBlank)
                }
            }
            .padding(Spacing.medium)
            .surface(.field, in: RoundedRectangle.rounded(Radius.panel))
        }
    }

    private var isBlank: Bool {
        (model.draft?.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func save() {
        guard !isBlank, let draft = model.draft, let session = model.snapshot.session else { return }
        rust.send(.saveComment(
            session: session, id: draft.comment, path: draft.path, side: draft.side,
            first: draft.first, last: draft.last, text: draft.text
        ))
        model.draft = nil
    }
}

/// Makes the changes panel for view `view` from a JSON `ChangesSnapshot`; returns a +1 retained
/// NSView, or null if the snapshot cannot be read.
@_cdecl("redshift_ui_changes_view")
public func redshiftUIChangesView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(ChangesSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(viewID: view, model: ChangesModel(snapshot), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        if let snapshot = decode(ChangesSnapshot.self, json, len) { model.apply(snapshot) }
    }, content: { ChangesScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
