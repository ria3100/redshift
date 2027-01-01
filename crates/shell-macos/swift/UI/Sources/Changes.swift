// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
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
    var mentions: [BotMention] = []
    /// Tells one begun again on the same line apart. 0 if it was not begun here since the app runs.
    var attempt = 0

    /// What its editor stands under.
    struct Place: Equatable {
        let comment: String?
        let path: String
        let side: LineSide
        let last: UInt32
    }

    var place: Place { Place(comment: comment, path: path, side: side, last: last) }

    /// What the text in its editor is of.
    var focus: String { "\(path)/\(anchor)/\(comment ?? "")/\(attempt)" }

    func covers(_ line: LineItem) -> Bool {
        guard line.side == side, let number = line.number else { return false }
        return (first...last).contains(number)
    }
}

extension CommentDraft {
    /// The one that the host has. It goes on from where `old` began, if that is the same.
    init(_ written: WrittenComment, after old: CommentDraft?) {
        let isSame = old.map { $0.comment == written.id && $0.path == written.path && $0.side == written.side } ?? false
        let old = isSame ? old : nil
        let began = old.flatMap { (written.first...max(written.first, written.last)).contains($0.anchor) ? $0.anchor : nil }
        self.init(
            comment: written.id, path: written.path, side: written.side, anchor: began ?? written.first,
            first: written.first, last: written.last, text: written.text, mentions: written.mentions, attempt: old?.attempt ?? 0
        )
    }

    /// One without a text is only where it is open.
    var written: WrittenComment? {
        text.isEmpty ? nil : WrittenComment(id: comment, path: path, side: side, first: first, last: last, text: text, mentions: mentions)
    }
}

extension LineItem {
    var side: LineSide { kind == .removed ? .old : .new }
    var number: UInt32? { kind == .removed ? old : new }

    fileprivate func spot(in path: String) -> DiffSpot? {
        number.map { .line(path: path, side: side, number: $0) }
    }
}

/// What the arrow keys go through: the files and their lines.
enum DiffSpot: Hashable {
    case file(String)
    case line(path: String, side: LineSide, number: UInt32)

    var path: String {
        switch self {
        case let .file(path), let .line(path, _, _): path
        }
    }
}

private let editorID = "comment-editor"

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
    private var spots: [DiffSpot] = []
    /// Where the keyboard is among the changes.
    private(set) var spot: DiffSpot?
    /// The rows in sight. While rows move, there can be two of a spot for a moment.
    @ObservationIgnored private var inSight: [DiffSpot: UUID] = [:]
    /// How often a comment was begun.
    private var attempts = 0
    /// Goes up when the keyboard goes back to the changes.
    private(set) var returns = 0
    private var folded: Set<String> = []
    private var drafts: [String: CommentDraft] = [:]
    private let rust: RustBridge
    fileprivate let editor = MessageEditor()
    fileprivate let completions: Completions

    init(_ snapshot: ChangesSnapshot, rust: RustBridge) {
        self.rust = rust
        self.snapshot = snapshot
        completions = Completions(.comment, of: editor)
        arrange()
    }

    func apply(_ new: ChangesSnapshot) {
        if new.session != snapshot.session {
            // What is being composed belongs to the comment that shows until now.
            editor.accept()
            folded = []
            spot = nil
        }
        snapshot = new
        arrange()
    }

    /// Shows the comment that the host has in the place of the one being written. Returns whether that
    /// is possible now.
    func show(_ writing: Writing, in session: String, goesOn: Bool) -> Bool {
        guard case let .comment(comment) = writing else { return false }
        let isShown = snapshot.session == session
        if isShown, MessageEditor.isComposing { return false }
        let old = drafts[session]
        // One that has no text yet is only here.
        if comment == nil, old?.text.isEmpty == true { return true }
        let new = comment.map { CommentDraft($0, after: old) }
        drafts[session] = new
        if isShown {
            if let new { editor.show(Draft(text: new.text, mentions: new.mentions), of: new.focus, goesOn: goesOn) }
            if old?.place != new?.place { arrange() }
        }
        return true
    }

    /// The comment being written for the session.
    var draft: CommentDraft? {
        get { snapshot.session.flatMap { drafts[$0] } }
        set {
            guard let session = snapshot.session, newValue != draft else { return }
            let moves = draft?.place != newValue?.place
            drafts[session] = newValue
            rust.send(.write(session: session, writing: .comment(comment: newValue?.written)))
            if moves { arrange() }
        }
    }

    func isFolded(_ path: String) -> Bool { folded.contains(path) }

    fileprivate func isInSight(_ spot: DiffSpot) -> Bool { inSight[spot] != nil }

    fileprivate func set(_ spot: DiffSpot, inSight isInSight: Bool, row: UUID) {
        if isInSight {
            inSight[spot] = row
        } else if inSight[spot] == row {
            inSight[spot] = nil
        }
    }

    /// Folds or unfolds the file the keyboard is at. From a line, folding goes to its file first.
    func setFolded(_ on: Bool) {
        guard let spot else { return }
        if case let .file(path) = spot {
            if isFolded(path) != on { fold(path) }
        } else if on {
            self.spot = .file(spot.path)
        }
    }

    /// Does what the spot of the keyboard is for.
    func act() {
        switch spot {
        case let .file(path): fold(path)
        case let .some(line): comment(on: line)
        case nil: break
        }
    }

    /// What VoiceOver says for a spot.
    func spoken(_ spot: DiffSpot) -> String {
        guard case let .line(path, _, number) = spot else {
            return snapshot.files.first { $0.path == spot.path }?.name ?? ""
        }
        let line = rows[path]?.lazy.compactMap { if case let .line(line) = $0 { line } else { nil } }.first { $0.spot(in: path) == spot }
        return [L10n.changesLine(line: Int(number)), line?.text].compactMap(\.self).joined(separator: ", ")
    }

    func fold(_ path: String) {
        if folded.remove(path) == nil { folded.insert(path) }
        arrange()
    }

    /// Comments on files that are not among the changes any more.
    var strayComments: [CommentItem] {
        let paths = Set(snapshot.files.map(\.path))
        return snapshot.comments.filter { !paths.contains($0.path) }
    }

    /// Goes to the spot `distance` away, or to the first.
    func move(by distance: Int) {
        guard !spots.isEmpty else { return }
        let next = spot.flatMap(spots.firstIndex).map { $0 + distance } ?? 0
        spot = spots[min(max(next, 0), spots.count - 1)]
    }

    /// Goes to the file before or after, from a line to its own file first.
    func moveToFile(forward: Bool) {
        guard let current = spot.flatMap(spots.firstIndex) else { return move(by: 0) }
        let isFile = { (index: Int) in if case .file = self.spots[index] { true } else { false } }
        let next = forward ? spots.indices.dropFirst(current + 1).first(where: isFile) : spots.indices.prefix(current).last(where: isFile)
        if let next { spot = spots[next] }
    }

    /// Starts a comment on a line, or extends the one being written to it.
    func comment(on line: DiffSpot, extends: Bool = false) {
        guard case let .line(path, side, number) = line else { return }
        editor.accept()
        if extends, var draft, draft.comment == nil, draft.path == path, draft.side == side {
            draft.first = min(draft.anchor, number)
            draft.last = max(draft.anchor, number)
            self.draft = draft
        } else {
            attempts += 1
            // What was typed moves along instead of being lost.
            let written = draft.flatMap { $0.comment == nil ? $0 : nil }
            draft = CommentDraft(
                path: path, side: side, anchor: number, first: number, last: number,
                text: written?.text ?? "", mentions: written?.mentions ?? [], attempt: attempts
            )
        }
    }

    /// Writes on in a comment that was saved.
    fileprivate func edit(_ comment: CommentItem) {
        editor.accept()
        attempts += 1
        draft = CommentDraft(
            comment: comment.id, path: comment.path, side: comment.side,
            anchor: comment.first, first: comment.first, last: comment.last, text: comment.text, mentions: comment.mentions, attempt: attempts
        )
    }

    /// Ends the comment being written. A key that does so goes back to its line.
    func endDraft() {
        guard let ended = draft else { return }
        draft = nil
        goBack(to: .line(path: ended.path, side: ended.side, number: ended.anchor))
    }

    /// Takes the keyboard to `line` when a key did what the user is done with.
    func goBack(to line: DiffSpot) {
        guard NSApp.isUsedByKey else { return }
        spot = line
        settle(from: [])
        returns += 1
    }

    private func arrange() {
        let before = spots
        rows = [:]
        for file in snapshot.files where !folded.contains(file.path) {
            rows[file.path] = arrange(file)
        }
        spots = snapshot.files.flatMap { file in
            [.file(file.path)] + (rows[file.path] ?? []).compactMap { row in
                guard case let .line(line) = row else { return nil }
                return line.spot(in: file.path)
            }
        }
        settle(from: before)
    }

    /// Takes a spot that is gone to the nearest there is: a line, the file, then what is in its place.
    private func settle(from before: [DiffSpot]) {
        guard let gone = spot, !spots.contains(gone) else { return }
        if case let .line(path, side, number) = gone {
            let away = { (spot: DiffSpot) -> UInt32? in
                guard case .line(path, side, let other) = spot else { return nil }
                return max(other, number) - min(other, number)
            }
            if let nearest = spots.filter({ away($0) != nil }).min(by: { away($0)! < away($1)! }) {
                spot = nearest
                return
            }
            if spots.contains(.file(path)) {
                spot = .file(path)
                return
            }
        }
        let place = before.firstIndex(of: gone) ?? 0
        spot = spots.isEmpty ? nil : spots[min(place, spots.count - 1)]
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
            topBar.needsHost(rust.connection)
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .needsHost(rust.connection)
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
            IconButton(L10n.changesClose, symbol: "xmark", size: .toolbar, tooltip: Shortcut.changes.after(L10n.changesClose)) {
                rust.send(.toggleChanges)
            }
            .materialInk()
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
        .menuStyle(.bare())
        .menuIndicator(.hidden)
        .materialInk()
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
        case .cleared:
            EmptyState(L10n.clearingChangesTitle, symbol: "archivebox", message: L10n.clearingChangesMessage)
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
        ChangesList(model: model) { current in
            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: .sectionHeaders) {
                ForEach(model.strayComments, id: \.id) { comment in
                    VStack(alignment: .leading, spacing: Spacing.small) {
                        Text(comment.name).codeText().foregroundStyle(ColorRole.secondaryText)
                        CommentCard(comment: comment, model: model, rust: rust)
                    }
                    .padding(Spacing.standard)
                }
                ForEach(model.snapshot.files, id: \.path) { file in
                    Section {
                        FileRows(file: file, rows: model.rows[file.path] ?? [], current: current, model: model, rust: rust)
                    } header: {
                        FileHeader(file: file, isFolded: model.isFolded(file.path), isCurrent: current == .file(file.path)) { model.fold(file.path) }
                            .modifier(InSight(spot: .file(file.path), below: 0, model: model))
                            .id(DiffSpot.file(file.path))
                    }
                }
            }
            .readingSizes(onlyCode: true)
        }
        .completionsBeside(model.completions)
    }
}

/// Scrolls the changes and is one stop for Tab, however long they are: ↑ ↓ go through lines and
/// files, ⌥↑ ⌥↓ through files, ← → fold and unfold, Return and Space comment on a line or fold a file.
/// `content` gets the spot the keyboard is at.
private struct ChangesList<Content: View>: View {
    let model: ChangesModel
    @ViewBuilder let content: (DiffSpot?) -> Content
    @FocusState private var focused: Bool
    @State private var position = ScrollPosition()
    @State private var page = Page()

    /// What of the changes shows. Not observed: a scroll by mouse draws nothing again.
    private final class Page {
        var top: CGFloat = 0
        var height: CGFloat = 0
    }

    var body: some View {
        ScrollViewReader { reader in
            ScrollView { content(focused ? model.spot : nil) }
                .focusSection()
                .scrollPosition($position)
                .onScrollGeometryChange(for: CGRect.self, of: { CGRect(origin: $0.contentOffset, size: $0.containerSize) }) { _, area in
                    page.top = area.minY
                    page.height = area.height
                }
                // Beside the rows, so that each of them stays an element of its own.
                .background {
                    Color.clear
                        .focusable(interactions: .activate)
                        .focused($focused)
                        .focusEffectDisabled()
                        .onKeyPress(phases: [.down, .repeat], action: press)
                        .accessibilityElement()
                        .accessibilityLabel(L10n.changesList)
                        .accessibilityValue(model.spot.map(model.spoken) ?? "")
                        .accessibilityHint(L10n.changesListHint)
                }
                .onChange(of: focused) { if focused, model.spot == nil { model.move(by: 0) } }
                .onChange(of: model.returns) { focused = true }
                .onChange(of: model.draft?.attempt) { _, begun in
                    guard focused, begun != nil else { return }
                    // Out of sight there is no field yet that could take the focus.
                    DispatchQueue.main.async { reader.scrollTo(editorID) }
                }
                .onChange(of: model.spot) { _, spot in
                    guard focused, let spot else { return }
                    // A row out of sight has nothing yet that could scroll to itself. In the middle no
                    // header covers it, also when the rows before it are not as high as was assumed.
                    reader.scrollTo(spot, anchor: model.isInSight(spot) ? nil : .center)
                    AccessibilityNotification.Announcement(model.spoken(spot)).post()
                }
        }
    }

    private func press(_ press: KeyPress) -> KeyPress.Result {
        let modifiers = press.modifiers.intersection([.command, .control, .option, .shift])
        if modifiers == .option {
            switch press.key {
            case .upArrow: model.moveToFile(forward: false)
            case .downArrow: model.moveToFile(forward: true)
            default: return .ignored
            }
            return .handled
        }
        guard modifiers.isEmpty else { return .ignored }
        switch press.key {
        case .upArrow: model.move(by: -1)
        case .downArrow: model.move(by: 1)
        case .leftArrow: model.setFolded(true)
        case .rightArrow: model.setFolded(false)
        case .return, .space: model.act()
        case .home: position.scrollTo(edge: .top)
        case .end: position.scrollTo(edge: .bottom)
        case .pageUp: position.scrollTo(y: max(page.top - page.height + headerHeight, 0))
        case .pageDown: position.scrollTo(y: page.top + page.height - headerHeight)
        default: return .ignored
        }
        return .handled
    }
}

/// Tells the model whether some of a row shows, below what covers the top.
private struct InSight: ViewModifier {
    let spot: DiffSpot?
    let below: CGFloat
    let model: ChangesModel
    @State private var row = Row()

    /// Not observed: a scroll draws nothing again.
    private final class Row {
        let id = UUID()
        /// Kept while the row is away, as only a change is told.
        var shows = false
    }

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: Bool.self) { row in
                guard let seen = row.bounds(of: .scrollView) else { return false }
                return seen.minY + below < row.size.height && seen.maxY > 0
            } action: { shows in
                row.shows = shows
                tell(shows)
            }
            .onAppear { tell(row.shows) }
            .onDisappear { tell(false) }
    }

    private func tell(_ shows: Bool) {
        if let spot { model.set(spot, inSight: shows, row: row.id) }
    }
}

private struct FileHeader: View {
    let file: FileItem
    let isFolded: Bool
    let isCurrent: Bool
    let fold: () -> Void

    var body: some View {
        Button(action: fold) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: "chevron.right")
                    .font(TextRole.caption.font(.semibold))
                    .foregroundStyle(ColorRole.secondaryText)
                    .rotationEffect(.degrees(isFolded ? 0 : 90))
                    .accessibilityHidden(true)
                Text(file.name)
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
        .focusable(false)
        .focusRing(isCurrent, in: Rectangle(), .inside)
        .overlay(alignment: .bottom) { Rectangle().fill(Fill.border).frame(height: 1) }
        .help(file.oldName.map { "\($0) → \(file.name)" } ?? file.name)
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
    let current: DiffSpot?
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
                    let spot = line.spot(in: file.path)
                    LineRow(line: line, isCovered: covers(line), isCurrent: spot != nil && spot == current) { extends in
                        if let spot { model.comment(on: spot, extends: extends) }
                    }
                    .modifier(InSight(spot: spot, below: headerHeight, model: model))
                    .id(spot)
                case let .comment(comment):
                    CommentCard(comment: comment, model: model, rust: rust)
                        .padding(Spacing.standard)
                case .editor:
                    CommentEditor(model: model, rust: rust)
                        .padding(Spacing.standard)
                        .id(editorID)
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
}

private struct LineRow: View {
    let line: LineItem
    let isCovered: Bool
    let isCurrent: Bool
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
                .focusable(false)
                .padding(.leading, Spacing.small)
                .help(L10n.changesCommentHelp)
            }
        }
        .focusRing(isCurrent, in: Rectangle(), .inside, below: headerHeight)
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
                IconButton(L10n.changesCommentEdit, symbol: "pencil") { model.edit(comment) }
                IconButton(L10n.changesCommentDelete, symbol: "trash") {
                    if let session = model.snapshot.session { rust.send(.deleteComment(session: session, id: comment.id)) }
                    model.goBack(to: .line(path: comment.path, side: comment.side, number: comment.last))
                }
            }
            Text(marked(comment.text, comment.mentions))
                .textRole(.body)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .help(origins(comment.mentions))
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
                    mentions: Binding(get: { model.draft?.mentions ?? [] }, set: { model.draft?.mentions = $0 }),
                    label: L10n.changesCommentPlaceholder,
                    focus: draft.focus,
                    takesFocus: draft.attempt > 0,
                    editor: model.editor,
                    onSubmit: save,
                    onTyping: { model.completions.typed = $0 },
                    onKey: { model.completions.press($0) ?? false },
                    onComposing: { on in
                        guard let session = model.snapshot.session else { return }
                        rust.send(.compose(session: session, place: .comment, on: on))
                    }
                )
                HStack(spacing: Spacing.standard) {
                    Spacer(minLength: 0)
                    Button(L10n.dialogCancel) { model.endDraft() }
                        .buttonStyle(.normal)
                        // Esc closes the list first.
                        .keyboardShortcut(model.completions.items.isEmpty ? .cancelAction : nil)
                    Button(draft.comment == nil ? L10n.changesCommentAdd : L10n.botsEditorSave, action: save)
                        .buttonStyle(.primary)
                        .disabled(isBlank || !rust.connection.isOpen)
                }
            }
            .padding(Spacing.medium)
            .surface(.field, in: RoundedRectangle.rounded(Radius.panel))
            .completionsField()
            .completes(model.completions, in: model.snapshot.session, rust: rust)
        }
    }

    private var isBlank: Bool {
        (model.draft?.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func save() {
        guard !isBlank, rust.connection.isOpen, let draft = model.draft, let session = model.snapshot.session else { return }
        rust.send(.saveComment(
            session: session, id: draft.comment, path: draft.path, side: draft.side,
            first: draft.first, last: draft.last, text: draft.text, mentions: draft.mentions
        ))
        model.endDraft()
    }
}

/// Makes the changes panel for view `view` from a JSON `ChangesSnapshot`; returns a +1 retained
/// NSView, or null if the snapshot cannot be read.
@_cdecl("redshift_ui_changes_view")
public func redshiftUIChangesView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(ChangesSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(rust: rust, model: ChangesModel(snapshot, rust: rust), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(ChangesSnapshot.self, json, len) else { return false }
        model.apply(snapshot)
        return true
    }, content: { ChangesScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}
