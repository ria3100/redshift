// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import SwiftUI

private let commentButtonSide: CGFloat = 18
private let headerHeight: CGFloat = 36

/// A comment being written. Its text stays when its field is closed.
struct CommentDraft: Equatable {
    let place: CommentPlace
    var first: UInt32
    var last: UInt32
    /// The lines as they showed when it was begun, if that is known.
    var code: String?
    var text = ""
    var mentions: [BotMention] = []
    /// Tells one begun again on the same line apart. 0 if it was not begun here since the app runs.
    var attempt = 0

    /// What the text in its editor is of.
    var focus: String { "\(place.path)/\(place.side)/\(place.line)/\(place.id ?? "")/\(attempt)" }

    var isBlank: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    func covers(_ line: LineItem) -> Bool {
        guard line.side == place.side, let number = line.number else { return false }
        return (first...last).contains(number)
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
    /// One that was begun and whose field is closed.
    case left(CommentDraft)
    case editor
}

/// What was said about a file that is not among the changes any more.
private struct StrayRow: Identifiable {
    let id: String
    let name: String
    let row: DiffRow
}

extension CommentPlace {
    fileprivate var spot: DiffSpot { .line(path: path, side: side, number: line) }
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
    /// By session.
    private var drafts: [String: [CommentPlace: CommentDraft]] = [:]
    /// The comment whose field is open, by session.
    private var opened: [String: CommentPlace] = [:]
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

    /// Shows a comment as the host has it. Returns whether that is possible now.
    func show(_ writing: Writing, in session: String, goesOn: Bool) -> Bool {
        guard case let .comment(place, comment) = writing else { return false }
        let isShown = snapshot.session == session
        if isShown, MessageEditor.isComposing { return false }
        let old = drafts[session]?[place]
        if let comment {
            let new = CommentDraft(
                place: place, first: comment.first, last: comment.last, code: comment.code,
                text: comment.text, mentions: comment.mentions, attempt: old?.attempt ?? 0
            )
            change {
                drafts[session, default: [:]][place] = new
                if goesOn, opened[session] == nil { opened[session] = place }
            }
            if isShown, opened[session] == place {
                editor.show(Draft(text: new.text, mentions: new.mentions), of: new.focus, goesOn: goesOn)
            }
        } else if let old, written(old) != nil {
            // An open one with nothing to keep is only here, and stays.
            change { forget(place, in: session) }
        }
        return true
    }

    /// The comment whose field is open.
    private(set) var draft: CommentDraft? {
        get { snapshot.session.flatMap { session in opened[session].flatMap { drafts[session]?[$0] } } }
        set {
            guard let session = snapshot.session, let newValue, newValue != draft else { return }
            change { drafts[session, default: [:]][newValue.place] = newValue }
            rust.send(.write(session: session, writing: .comment(place: newValue.place, comment: written(newValue))))
        }
    }

    fileprivate func write(_ text: String) { draft?.text = text }

    fileprivate func mark(_ mentions: [BotMention]) { draft?.mentions = mentions }

    /// What the host keeps of it: nothing without a text, or with that of the saved comment.
    private func written(_ draft: CommentDraft) -> WrittenComment? {
        let place = draft.place
        if draft.text.isEmpty { return nil }
        if let saved = saved(place), saved.text == draft.text, saved.mentions == draft.mentions { return nil }
        return WrittenComment(first: draft.first, last: draft.last, code: draft.code, text: draft.text, mentions: draft.mentions)
    }

    /// The comment that one written at `place` changes, if it is still there.
    fileprivate func saved(_ place: CommentPlace) -> CommentItem? {
        place.id.flatMap { id in snapshot.comments.first { $0.id == id } }
    }

    /// Those whose fields are closed.
    private var left: [CommentDraft] {
        guard let session = snapshot.session else { return [] }
        let closed = (drafts[session] ?? [:]).values.filter { $0.place != opened[session] && !$0.text.isEmpty }
        return closed.sorted { ($0.place.path, $0.last, $0.place.line, $0.place.id ?? "") < ($1.place.path, $1.last, $1.place.line, $1.place.id ?? "") }
    }

    /// What was begun of a change to a saved comment.
    fileprivate func left(of comment: CommentItem) -> CommentDraft? { left.first { $0.place.id == comment.id } }

    /// Puts the rows in order again if fields open, close or move.
    private func change(_ change: () -> Void) {
        let before = stands
        change()
        if stands != before { arrange() }
    }

    private struct Stand: Equatable {
        let place: CommentPlace
        let last: UInt32
        let isOpen: Bool
    }

    private var stands: [Stand] {
        left.map { Stand(place: $0.place, last: $0.last, isOpen: false) }
            + (draft.map { [Stand(place: $0.place, last: $0.last, isOpen: true)] } ?? [])
    }

    private func forget(_ place: CommentPlace, in session: String) {
        drafts[session]?[place] = nil
        if opened[session] == place { opened[session] = nil }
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

    fileprivate var strays: [StrayRow] {
        let paths = Set(snapshot.files.map(\.path))
        let editor = draft.flatMap { paths.contains($0.place.path) ? nil : $0.place }
        let comments = snapshot.comments.filter { !paths.contains($0.path) && $0.id != editor?.id }
        let begun = left.filter { !paths.contains($0.place.path) && saved($0.place) == nil }
        return comments.map { StrayRow(id: $0.id, name: $0.name, row: .comment($0)) }
            + begun.map { StrayRow(id: $0.focus, name: name($0.place), row: .left($0)) }
            + (editor.map { [StrayRow(id: editorID, name: name($0), row: .editor)] } ?? [])
    }

    /// The path as it is shown, in one line.
    private func name(_ place: CommentPlace) -> String {
        if let saved = saved(place) { return saved.name }
        let shown = visible(place.path) ?? place.path
        return shown.replacing("\n", with: "⟨U+000A⟩").replacing("\t", with: "⟨U+0009⟩")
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

    /// Starts a comment on a line or goes on with the one begun there, or extends the open one to it.
    func comment(on line: DiffSpot, extends: Bool = false) {
        guard case let .line(path, side, number) = line, let session = snapshot.session else { return }
        editor.accept()
        if extends, var draft, draft.place.id == nil, draft.place.path == path, draft.place.side == side {
            draft.first = min(draft.place.line, number)
            draft.last = max(draft.place.line, number)
            draft.code = code(path, side, draft.first...draft.last)
            self.draft = draft
            return
        }
        let here = (drafts[session] ?? [:]).values.filter {
            $0.place.id == nil && $0.place.path == path && $0.place.side == side && !$0.isBlank
        }
        // One about several lines stands under the last of them.
        let begun = here.first { $0.place.line == number } ?? here.first { $0.last == number }
        let place = CommentPlace(id: nil, path: path, side: side, line: number)
        open(begun ?? CommentDraft(place: place, first: number, last: number, code: code(path, side, number...number)))
    }

    /// The lines as they show now.
    private func code(_ path: String, _ side: LineSide, _ numbers: ClosedRange<UInt32>) -> String {
        let lines = snapshot.files.filter { $0.path == path }.flatMap(\.hunks).flatMap(\.lines)
        let those = lines.filter { (side == .old ? $0.old : $0.new).map(numbers.contains) ?? false }
        return those.map(\.text).joined(separator: "\n")
    }

    /// The lines of the open comment are others now than when it was begun.
    fileprivate var isOutdated: Bool { draft.map { snapshot.outdated.contains($0.place) } ?? false }

    /// Writes on in a comment that was saved.
    fileprivate func edit(_ comment: CommentItem) {
        editor.accept()
        let place = CommentPlace(id: comment.id, path: comment.path, side: comment.side, line: comment.last)
        open(left(of: comment) ?? CommentDraft(
            place: place, first: comment.first, last: comment.last, code: comment.code,
            text: comment.text, mentions: comment.mentions
        ))
    }

    /// Opens the field of `draft` in the place of the one that is open, whose text stays.
    fileprivate func open(_ draft: CommentDraft) {
        guard let session = snapshot.session else { return }
        editor.accept()
        attempts += 1
        var draft = draft
        draft.attempt = attempts
        change {
            leave()
            drafts[session, default: [:]][draft.place] = draft
            opened[session] = draft.place
        }
    }

    /// Closes the field. Its text stays. A key that does so goes back to its line.
    func close() {
        editor.accept()
        guard let closed = draft else { return }
        change(leave)
        goBack(to: closed.place.spot)
    }

    private func leave() {
        guard let draft, let session = snapshot.session else { return }
        opened[session] = nil
        if draft.isBlank { delete(draft.place) } else if written(draft) == nil { forget(draft.place, in: session) }
    }

    /// The text is not to be kept any more.
    fileprivate func delete(_ place: CommentPlace) {
        guard let session = snapshot.session else { return }
        change { forget(place, in: session) }
        rust.send(.write(session: session, writing: .comment(place: place, comment: nil)))
    }

    fileprivate func save() {
        guard let draft, !draft.isBlank, rust.connection.isOpen, let session = snapshot.session else { return }
        let place = draft.place
        rust.send(.saveComment(
            session: session, place: place,
            first: draft.first, last: draft.last, code: draft.code, text: draft.text, mentions: draft.mentions
        ))
        change { forget(place, in: session) }
        goBack(to: place.spot)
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
        var begun = left.filter { $0.place.path == file.path && saved($0.place) == nil }
        let draft = draft.flatMap { $0.place.path == file.path ? $0 : nil }
        var body: [DiffRow] = []
        var hasEditor = false
        for (index, hunk) in file.hunks.enumerated() {
            if index > 0 || !hunk.context.isEmpty { body.append(.gap(hunk.context)) }
            for line in hunk.lines {
                body.append(.line(line))
                while let at = waiting.firstIndex(where: { $0.side == line.side && $0.last == line.number }) {
                    let comment = waiting.remove(at: at)
                    if draft?.place.id != comment.id { body.append(.comment(comment)) }
                }
                while let at = begun.firstIndex(where: { $0.place.side == line.side && $0.last == line.number }) {
                    body.append(.left(begun.remove(at: at)))
                }
                if let draft, !hasEditor, draft.place.side == line.side, draft.last == line.number {
                    body.append(.editor)
                    hasEditor = true
                }
            }
        }
        // Their lines are not shown any more.
        var start = waiting.filter { $0.id != draft?.place.id }.map(DiffRow.comment) + begun.map(DiffRow.left)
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
            if model.snapshot.files.isEmpty, model.strays.isEmpty {
                EmptyState(L10n.changesNone, symbol: "checkmark") {
                    if let scope = model.snapshot.elsewhere {
                        Button(L10n.changesShowBranch) { rust.send(.showChanges(scope: scope)) }.buttonStyle(.normal)
                    }
                }
            } else {
                files
            }
        }
    }

    private var files: some View {
        ChangesList(model: model) { current in
            LazyVStack(alignment: .leading, spacing: 0, pinnedViews: .sectionHeaders) {
                ForEach(model.strays) { stray in
                    VStack(alignment: .leading, spacing: Spacing.small) {
                        Text(stray.name).codeText().foregroundStyle(ColorRole.secondaryText)
                        CommentRow(row: stray.row, model: model, rust: rust)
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
                case .comment, .left, .editor:
                    CommentRow(row: rows[index], model: model, rust: rust)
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
        guard let draft = model.draft, draft.place.path == file.path else { return false }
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

/// What is said about lines, whether their file is there or not.
private struct CommentRow: View {
    let row: DiffRow
    let model: ChangesModel
    let rust: RustBridge

    var body: some View {
        switch row {
        case let .comment(comment):
            CommentCard(comment: comment, model: model, rust: rust)
        case let .left(draft):
            LeftComment(draft: draft, title: L10n.changesCommentLeft, model: model)
                .padding(Spacing.medium)
                .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
        case .editor:
            CommentEditor(model: model, rust: rust).id(editorID)
        case .gap, .line:
            EmptyView()
        }
    }
}

/// A text that was not saved, by its first line.
private struct LeftComment: View {
    let draft: CommentDraft
    let title: String
    let model: ChangesModel

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            HStack(spacing: Spacing.small) {
                Text(title)
                if model.saved(draft.place) == nil { Text(lines(draft.first, draft.last)) }
            }
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            Text(verbatim: draft.text.trimmingCharacters(in: .whitespacesAndNewlines)).textRole(.body).lineLimit(1)
            HStack(spacing: Spacing.standard) {
                Button(L10n.pullWriteOn) { model.open(draft) }.buttonStyle(.normal)
                Button(L10n.pullLeftDelete) {
                    model.delete(draft.place)
                    model.goBack(to: draft.place.spot)
                }
                .buttonStyle(.normal)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(title)
    }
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
            if let draft = model.left(of: comment) {
                Divider()
                LeftComment(draft: draft, title: L10n.changesCommentEditLeft, model: model)
            }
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
                if model.isOutdated {
                    Label(L10n.changesCommentOutdated, systemImage: "exclamationmark.triangle")
                        .textRole(.caption)
                        .foregroundStyle(ColorRole.secondaryText)
                        .fixedSize(horizontal: false, vertical: true)
                }
                MessageInput(
                    text: Binding(get: { model.draft?.text ?? "" }, set: { model.write($0) }),
                    mentions: Binding(get: { model.draft?.mentions ?? [] }, set: { model.mark($0) }),
                    label: L10n.changesCommentPlaceholder,
                    focus: draft.focus,
                    takesFocus: draft.attempt > 0,
                    editor: model.editor,
                    onSubmit: model.save,
                    onTyping: { model.completions.typed = $0 },
                    onKey: { model.completions.press($0) ?? false },
                    onCancel: model.close,
                    onComposing: { on in
                        guard let session = model.snapshot.session else { return }
                        rust.send(.compose(session: session, place: .comment, on: on))
                    }
                )
                HStack(spacing: Spacing.standard) {
                    Spacer(minLength: 0)
                    Button(L10n.dialogCancel) { model.close() }
                        .buttonStyle(.normal)
                    Button(model.saved(draft.place) == nil ? L10n.changesCommentAdd : L10n.botsEditorSave, action: model.save)
                        .buttonStyle(.primary)
                        .disabled(draft.isBlank || !rust.connection.isOpen)
                }
                .onCancelKey(perform: model.close)
            }
            .padding(Spacing.medium)
            .surface(.field, in: RoundedRectangle.rounded(Radius.panel))
            .completionsField()
            .completes(model.completions, in: model.snapshot.session, rust: rust)
        }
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
