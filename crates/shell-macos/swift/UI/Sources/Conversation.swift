// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import SwiftUI
import Synchronization

/// Something in a row that can be pressed.
enum RowPart: Hashable {
    case main
    /// Shows all or less of what came of a tool call.
    case result(String)
    /// Copies a code block, counted from the top.
    case copy(Int)
    /// Stops a worker.
    case stop
    /// Shows what a request took.
    case tokens
    /// Copies what the agent said at the end.
    case answer
    /// Shows the file at this path, which went with the message.
    case file(String)
    /// Shows or hides a quote that went with the message, counted from the top.
    case quote(Int)
}

/// Where the keyboard is in a conversation.
struct RowSpot: Hashable {
    let row: UInt32
    let part: RowPart
}

/// One row, which draws only itself when it changes.
@Observable
final class RowModel {
    let id: UInt32
    fileprivate(set) var row: ChatRow
    /// What the app asked is shown. Kept here, since a row out of sight is taken down.
    var showsRequest = false
    /// The quotes of the message that are shown in full.
    fileprivate(set) var openQuotes: Set<Int> = []
    /// What the request took is shown in full.
    var showsTokens = false
    let copied = CopyMark()
    /// The text that the user looks for, if any.
    fileprivate(set) var find: FindMark?
    /// Where the keyboard is in it.
    fileprivate(set) var current: RowPart?
    /// A key brought the keyboard here, and it does not show yet.
    @ObservationIgnored fileprivate var reveals = false
    /// How high it was drawn.
    @ObservationIgnored fileprivate var height: CGFloat?
    /// Where it is among the rows, while it is placed.
    @ObservationIgnored fileprivate var top: CGFloat?
    @ObservationIgnored fileprivate private(set) lazy var guess = guessedHeight(of: row)
    /// The code blocks of `text`, found when the keyboard comes by.
    @ObservationIgnored private var found: (text: String, codes: [String])?
    /// Only while the agent writes `text`.
    @ObservationIgnored private var growth: MarkdownGrowth?

    init(_ row: ChatRow) {
        id = row.id
        self.row = row
    }

    fileprivate func take(_ row: ChatRow) {
        self.row = row
        if !isGrowing { growth = nil }
    }

    private var isGrowing: Bool { if case .assistant(_, _, streaming: true) = row { true } else { false } }

    /// The blocks of `text`, which is what the row says.
    func blocks(of text: String, file: (String, Bool) -> URL?) -> [MarkdownBlock] {
        guard isGrowing else { return markdownBlocks(text, canOpen: canOpen, file: file, visible: visible) }
        var growth = self.growth ?? MarkdownGrowth()
        // Otherwise it is copied.
        self.growth = nil
        defer { self.growth = growth }
        return growth.read(text, canOpen: canOpen, file: file, visible: visible)
    }

    /// For the part of the row that is `part`.
    func stop(_ part: RowPart) -> ListStop {
        ListStop(isCurrent: current == part, reveals: reveals) { [weak self] in self?.reveals = false }
    }

    fileprivate var isUser: Bool { if case .user = row { true } else { false } }

    var codes: [String] {
        guard case let .assistant(_, text, _) = row else { return [] }
        if let found, found.text == text { return found.codes }
        let codes = markdownBlocks(text).compactMap(\.code)
        found = (text, codes)
        return codes
    }

    /// The texts of the row that can be looked through, each drawn on its own.
    var texts: [String] {
        switch row {
        case let .user(_, text, _, _, quotes, _): [text] + quotes.map(\.text)
        case let .assistant(_, text, _): markdownBlocks(text, visible: visible).flatMap(\.texts)
        default: []
        }
    }

    /// Opens the quote that has the `nth` place where `text` is, if one has it.
    fileprivate func open(at nth: Int, of text: String) {
        guard isUser else { return }
        var left = nth
        let found = texts.firstIndex { left -= findRanges(of: text, in: $0).count; return left < 0 }
        if let found, found > 0 { openQuotes.insert(found - 1) }
    }

    /// What the keyboard goes through, from the top. A message of the user is one also when nothing can be done with it.
    var stops: [RowPart] {
        switch row {
        case let .user(_, _, _, files, quotes, _): files.map { .file($0.path) } + [.main] + quotes.indices.map(RowPart.quote)
        case .app, .remembered, .renewed: [.main]
        case let .errand(_, errand): errand.canStop ? [.main, .stop] : [.main]
        case .assistant: codes.indices.map(RowPart.copy)
        case let .work(_, _, _, isOpen, entries):
            [.main] + entries.filter { (isOpen || $0.status == .running) && $0.canShowMore != nil }.map { .result($0.id) }
        case let .redone(_, canUndo): canUndo ? [.main] : []
        case let .interrupted(_, _, canContinue): canContinue ? [.main] : []
        case let .failed(_, _, _, remedy, _): remedy == nil ? [] : [.main]
        case let .turnEnd(_, _, tokens, changes, hasAnswer):
            (tokens == nil ? [] : [.tokens]) + (hasAnswer ? [.answer] : []) + (changes == nil ? [] : [.main])
        case .unreadable, .notRemembered, .notAsked, .noWorkers, .compacted: []
        }
    }

    /// What VoiceOver says for a part.
    func spoken(_ part: RowPart) -> String {
        switch (row, part) {
        case let (.user(_, _, _, _, quotes, _), .quote(index)):
            quotes.indices.contains(index) ? quotes[index].spoken(isOpen: openQuotes.contains(index)) : ""
        case let (.user(_, _, _, files, _, _), .file(path)):
            files.first { $0.path == path }.map { L10n.attachShow(name: $0.name) } ?? ""
        case let (.user(_, text, _, _, quotes, canRedo), _):
            ((canRedo ? [L10n.rewindBegin] : []) + (text.isEmpty ? quotes.map(\.title) : [text])).joined(separator: ", ")
        case let (.app(_, _, reason), _): reason.title
        case let (.renewed(_, _, turns), _): L10n.lostRenewed(turns: Int(turns))
        case let (.errand(_, errand), .stop): L10n.errandStop(name: errand.name)
        case let (.errand(_, errand), _): errand.line(at: .now)
        case (.remembered, _): L10n.chatMemory
        case (.redone, _): L10n.rewindUndoBegin
        case (.interrupted, _): L10n.chatContinue
        case let (.failed(_, _, _, remedy, _), _): remedy?.title ?? ""
        case let (.turnEnd(_, _, tokens, _, _), .tokens): tokens?.spoken ?? ""
        case (.turnEnd, .answer): L10n.chatCopyAnswer
        case let (.turnEnd(_, _, _, changes, _), _): L10n.changesFiles(count: Int(changes?.files ?? 0))
        case let (.assistant, .copy(index)):
            [L10n.chatCopy, codes.indices.contains(index) ? codes[index] : ""].joined(separator: ", ")
        case let (.work(_, _, _, _, entries), .result(id)):
            entries.first { $0.id == id }.map { ($0.canShowMore ?? "") + ", " + $0.detail } ?? ""
        case let (.work(_, summary, hasFailed, _, _), _): hasFailed ? summary + ", " + L10n.chatEntryFailed : summary
        default: ""
        }
    }
}

extension Remedy {
    /// Of its button.
    var title: String {
        switch self {
        case .setUp: L10n.agentSettings
        case .chooseFolder: L10n.dialogMovedChoose
        }
    }
}

extension WorkEntry {
    /// What the button under its result says, if there is one.
    fileprivate var canShowMore: String? {
        switch result {
        case let .text(_, hidden, _, _), let .patch(_, hidden, _):
            hidden > 0 ? L10n.chatResultMore(count: Int(hidden)) : full ? L10n.chatResultLess : nil
        case .read, nil: nil
        }
    }
}

/// How many rows are placed to begin with, and how many more at a time.
private let firstRows = 30
private let moreRows = 10
/// How far rows are placed beyond what shows, in heights of the view: more are placed when it gets
/// less than `near`, and those beyond `kept` are taken away when it gets more than `far`.
private let near: CGFloat = 1.5
private let kept: CGFloat = 3
private let far: CGFloat = 6

private let guessedLine: CGFloat = 20
private let guessedLineLength = 90

/// About how high a row is that was not drawn yet.
private func guessedHeight(of row: ChatRow) -> CGFloat {
    let text = switch row {
    case let .user(_, text, _, _, _, _): text
    case let .assistant(_, text, _): text
    default: ""
    }
    let lines = text.utf8.split(separator: 10).reduce(0) { $0 + 1 + $1.count / guessedLineLength }
    return CGFloat(max(lines, 1)) * guessedLine
}

/// The rows of one conversation, and where the keyboard is in them. Its views are told only of rows
/// that come and go; a row tells of itself.
///
/// Only the rows around what shows are placed, so that a long conversation costs no more than a short
/// one. The others leave room, as high as they were drawn or are guessed to be. No `LazyVStack`: it
/// can lay itself out without end when rows come while it is scrolled.
@Observable
final class RowList {
    private(set) var rows: [RowModel]
    /// Changes when the user says something, or takes it back.
    private(set) var turns = 0
    private(set) var spot: RowSpot?
    /// How many rows come before these and are not here yet.
    private(set) var earlier: Int
    /// Where the user wants to go as soon as those rows are here.
    var wish: ListKey?
    /// The text that the user looks for, and where they are.
    @ObservationIgnored private var finding: (text: String, at: FindPlace?)?
    /// How often they went to one.
    @ObservationIgnored private var turn = 0
    /// Where the view is to go as soon as that is drawn.
    private(set) var sought: FindMark?
    /// Files can be looked at from here.
    @ObservationIgnored var showsFiles = false
    /// Goes to a row, so that it is drawn.
    @ObservationIgnored var seek: (FindMark) -> Void = { _ in }
    /// Asks for rows before this one, for the very first if the user wants to go there.
    @ObservationIgnored var ask: (_ row: UInt32, _ toStart: Bool) -> Void = { _, _ in }
    @ObservationIgnored private var asked: UInt32?
    @ObservationIgnored private var askedForStart = false
    @ObservationIgnored private var lastUser: UInt32?
    private var lower = 0
    /// `nil` through the last row, also as more come.
    private var upper: Int?
    fileprivate private(set) var anchor = Anchor(row: 0, top: 0, sizes: TextSizes())
    @ObservationIgnored fileprivate let laidOut = LaidOut()
    /// Looks again at which rows have to be placed.
    @ObservationIgnored var check: () -> Void = {}
    @ObservationIgnored private var checks = false
    /// How high the rows were drawn that had been guessed, and what the guesses were.
    @ObservationIgnored private var drawn: CGFloat = 0
    @ObservationIgnored private var guessed: CGFloat = 0
    /// Where the rows begin in what is scrolled.
    @ObservationIgnored fileprivate(set) var origin: CGFloat = 0
    /// The rows are about to move, all of them.
    @ObservationIgnored private(set) var isMoving = false
    /// They have, so that what shows has to be scrolled to stay where it is.
    @ObservationIgnored var moved: () -> Void = {}
    /// Scrolls to a card after the rows, or to the end.
    @ObservationIgnored var show: (_ card: String?) -> Void = { _ in }
    /// The keys go to the conversation.
    @ObservationIgnored var isFocused = false { didSet { if isFocused != oldValue { mark() } } }
    /// The rows that show.
    @ObservationIgnored private var seen: Set<UInt32> = []

    init(_ rows: [ChatRow], earlier: Int = 0) {
        self.earlier = earlier
        self.rows = rows.map(RowModel.init)
        lastUser = self.rows.last(where: \.isUser)?.id
        put(max(rows.count - firstRows, 0) ..< rows.count)
    }

    var placed: ArraySlice<RowModel> { rows[lower ..< (upper ?? rows.count)] }
    var hasEnd: Bool { upper == nil }

    func placeStart() { put(0 ..< min(firstRows, rows.count)) }

    /// Asks for what comes before, once. All of it comes if the user wants to go to the start.
    func needEarlier(toStart: Bool = false) {
        guard earlier > 0, !askedForStart, let first = rows.first?.id, toStart || asked != first else { return }
        asked = first
        askedForStart = toStart
        ask(first, toStart)
    }

    /// The last row that shows.
    var lastSeen: UInt32 { seen.max() ?? rows.last?.id ?? 0 }

    /// The row that the user goes to is not here yet.
    var lacksSought: Bool { sought.map { index(of: $0.row) == nil } ?? false }

    /// Marks `text` in all rows, and `goes` to `place`.
    func find(_ text: String?, at place: FindPlace?, goes: Bool = false) {
        finding = text.map { ($0, place) }
        if place == nil { sought = nil }
        if place != nil, goes { seekAgain() } else { markFound() }
    }

    func seekAgain() {
        guard let finding, let at = finding.at else { return }
        turn += 1
        markFound()
        // Rows that were asked for otherwise come along.
        askAgain()
        wish = nil
        let mark = FindMark(text: finding.text, row: at.row, nth: Int(at.nth), turn: turn)
        sought = mark
        if !lacksSought { goThere(mark) }
    }

    private func goThere(_ mark: FindMark) {
        if let row = index(of: mark.row), let nth = mark.nth { rows[row].open(at: nth, of: mark.text) }
        seek(mark)
    }

    /// The view is there, or the user scrolled elsewhere.
    func found() { if sought != nil { sought = nil } }

    /// The text in which `place` is.
    func found(_ place: FindPlace) -> String? {
        guard let finding, let row = index(of: place.row) else { return nil }
        var left = Int(place.nth)
        return rows[row].texts.first { text in
            left -= findRanges(of: finding.text, in: text).count
            return left < 0
        }
    }

    private func markFound() {
        for model in rows {
            let mark = finding.map { finding in
                let nth = finding.at.flatMap { $0.row == model.id ? Int($0.nth) : nil }
                return FindMark(text: finding.text, row: model.id, nth: nth, turn: nth == nil ? 0 : turn)
            }
            if model.find != mark { model.find = mark }
        }
    }

    /// What was asked may be lost.
    func askAgain() {
        asked = nil
        askedForStart = false
    }

    /// What shows is so near the first row that the user may soon want those before it.
    func isNearFirst(top: CGFloat, box: CGFloat) -> Bool {
        guard lower == 0, let first = placed.first?.top else { return false }
        return top - first < box * near
    }

    /// Returns whether it had to.
    func placeEnd() -> Bool {
        guard upper != nil else { return false }
        put(max(rows.count - firstRows, 0) ..< rows.count)
        return true
    }

    /// Places the rows around one that is not. Returns where it is then, if it had to.
    func place(_ spot: RowSpot) -> CGFloat? {
        guard let row = index(of: spot.row), !(lower ..< (upper ?? rows.count)).contains(row) else { return nil }
        let start = max(row - firstRows / 2, 0)
        put(start ..< min(start + firstRows, rows.count))
        anchor.row = spot.row
        anchor.top = room(0 ..< row)
        return anchor.top
    }

    /// Places these rows and no others, where they are guessed to be.
    private func put(_ range: Range<Int>) {
        setPlaced(range)
        let whole = upper.map { _ in room(0 ..< rows.count) }
        anchor = Anchor(row: placed.first?.id ?? 0, top: room(0 ..< lower), sizes: TextSizes(), whole: whole)
    }

    private func setPlaced(_ range: Range<Int>) {
        // Rows may have gone since.
        let before = lower ..< max(upper ?? rows.count, lower)
        for index in range where !before.contains(index) { rows[index].top = nil }
        lower = range.lowerBound
        upper = range.upperBound < rows.count ? range.upperBound : nil
    }

    /// How much of the conversation a row takes. The guesses are off about as much as they were before.
    private func room(_ model: RowModel) -> CGFloat {
        (model.height ?? (model.guess * (guessed > 0 ? drawn / guessed : 1)).rounded()) + Spacing.large
    }

    private func room(_ range: Range<Int>) -> CGFloat { rows[range].reduce(0) { $0 + room($1) } }

    /// Places more rows or takes some away, as what shows needs it. That moves nothing.
    /// `top` is where what shows begins, among the rows.
    func place(top: CGFloat, box: CGFloat) {
        guard box > 0, let first = placed.first?.top, let last = placed.last, let end = last.top.map({ $0 + room(last) }) else { return }
        let count = rows.count
        if top + box < first || top > end, lower > 0 || upper != nil {
            return jump(to: top, box: box)
        }
        var range = lower ..< (upper ?? count)
        if top - first < box * near, lower > 0 {
            range = max(lower - moreRows, 0) ..< range.upperBound
        } else if top - first > box * far {
            range = lower + gone(top - first - box * kept, from: placed) ..< range.upperBound
        }
        let below = end - top - box
        if below < box * near, upper != nil {
            range = range.lowerBound ..< min(range.upperBound + moreRows, count)
        } else if below > box * far {
            range = range.lowerBound ..< range.upperBound - gone(below - box * kept, from: placed.reversed())
        }
        guard range != lower ..< (upper ?? count) else { return }
        // The row that shows at the top is among them before and after.
        guard var fixed = anchor(at: top) else { return }
        let whole = anchor.whole ?? end
        setPlaced(range)
        fixed.whole = upper == nil ? nil : whole
        anchor = fixed
    }

    /// Makes the row that shows at the top the one that stays.
    func hold(top: CGFloat) {
        guard !isMoving, let fixed = anchor(at: top), fixed != anchor else { return }
        anchor = fixed
    }

    private func anchor(at top: CGFloat) -> Anchor<TextSizes>? {
        guard let row = placed.last(where: { $0.top.map { $0 <= top } ?? false }) ?? placed.first,
              row.top != nil else { return nil }
        return laidOut.places?.anchor(at: row.id, top: top, whole: anchor.whole)
    }

    /// Places the rows that should be about there, only as many as show, so that they do soon.
    private func jump(to top: CGFloat, box: CGFloat) {
        let whole = anchor.whole ?? placed.last.map { ($0.top ?? 0) + room($0) } ?? 0
        guard whole > 0 else { return }
        var left = min(max(top / whole, 0), 1) * room(0 ..< rows.count)
        let row = rows.firstIndex { left -= room($0); return left < 0 } ?? rows.count - 1
        let shown = gone(box, from: rows[row...]) + 1
        // The rows that were placed and are again go elsewhere.
        for model in placed { model.top = nil }
        setPlaced(row ..< min(row + shown, rows.count))
        anchor = Anchor(row: rows[row].id, top: max(top, 0), sizes: TextSizes(), whole: upper == nil ? nil : whole)
    }

    /// Makes the room around the placed rows fit when it does not. Returns how far that moves them, if it does.
    func fit(box: CGFloat) -> CGFloat? {
        guard !isMoving, let first = placed.first?.top, let last = placed.last, let end = last.top.map({ $0 + room(last) }) else { return nil }
        if let whole = anchor.whole, let upper {
            let fitting = end + room(upper ..< rows.count)
            if abs(fitting - whole) > box / 2 { anchor.whole = fitting }
        }
        let by = room(0 ..< lower) - first
        guard abs(by) > (lower == 0 ? 0.5 : box / 2) else { return nil }
        for model in placed { model.top? += by }
        anchor.top += by
        if let whole = anchor.whole { anchor.whole = whole + by }
        isMoving = true
        return by
    }

    /// How many rows from there fit in `height`.
    private func gone(_ height: CGFloat, from rows: some Collection<RowModel>) -> Int {
        var left = height
        return rows.prefix { left -= room($0); return left > 0 }.count
    }

    fileprivate func drew(_ model: RowModel, _ frame: CGRect) {
        model.top = frame.minY
        if model.height == nil {
            drawn += frame.height
            guessed += model.guess
        }
        model.height = frame.height
        if isMoving {
            isMoving = false
            moved()
        }
        checkSoon()
    }

    private func checkSoon() {
        guard !checks else { return }
        checks = true
        DispatchQueue.main.async { self.checks = false; self.check() }
    }

    /// Takes the rows between the first `keep` and the last `keepEnd`, which are as before. The first of them may only
    /// grow, and is not among the `new` ones then.
    func apply(_ new: [ChatRow], keep: Int, grows: Growth? = nil, keepEnd: Int = 0, earlier: Int = 0) {
        let keep = min(keep, rows.count)
        let end = max(rows.count - keepEnd, keep)
        let isEarlier = end == 0 && !rows.isEmpty
        if self.earlier != earlier { self.earlier = earlier }
        if earlier == 0 { askedForStart = false }
        var new = new
        if let grows, keep < end, case let .assistant(id, text, _) = rows[keep].row {
            new.insert(.assistant(id: id, text: text + grows.text, streaming: grows.streaming), at: 0)
        }
        var shared = 0
        for (model, row) in zip(rows[keep ..< end], new) {
            guard model.id == row.id else { break }
            if model.row != row { model.take(row) }
            shared += 1
        }
        let lacked = lacksSought
        if end != keep + shared || new.count != shared {
            // What is placed stays when something changes before it.
            let by = end <= lower && end < rows.count ? new.count - (end - keep) : 0
            rows = Array(rows.prefix(keep + shared)) + new.dropFirst(shared).map(RowModel.init) + rows[end...]
            lower += by
            upper = upper.map { $0 + by }
            let user = rows.last(where: \.isUser)?.id
            if user != lastUser {
                lastUser = user
                if !isEarlier { turns += 1 }
            }
            if let end = upper, end >= rows.count { upper = nil; anchor.whole = nil }
            if lower >= rows.count {
                put(max(rows.count - firstRows, 0) ..< rows.count)
            } else if index(of: anchor.row).map({ $0 < lower }) ?? true, let first = placed.first {
                anchor.row = first.id
                anchor.top = first.top.map { laidOut.places?.top(of: first.id) ?? $0 } ?? room(0 ..< lower)
            }
        }
        if finding != nil { markFound() }
        if lacked, !lacksSought, let sought { goThere(sought) }
        if let spot, index(of: spot.row).map({ $0 >= keep }) ?? true { settle() }
        if isEarlier || wish != nil { checkSoon() }
    }

    func show(_ row: UInt32, _ shows: Bool) { if shows { seen.insert(row) } else { seen.remove(row) } }

    func shows(_ spot: RowSpot) -> Bool { seen.contains(spot.row) }

    func spoken(_ spot: RowSpot) -> String { model(of: spot)?.spoken(spot.part) ?? "" }

    func model(of spot: RowSpot) -> RowModel? { index(of: spot.row).map { rows[$0] } }

    private func stops(of row: RowModel) -> [RowPart] {
        showsFiles ? row.stops : row.stops.filter { if case .file = $0 { false } else { true } }
    }

    /// Finds the last thing that shows, unless the keyboard was here before.
    func enter() {
        guard spot == nil else { return }
        let from = rows.lastIndex { seen.contains($0.id) } ?? rows.count - 1
        guard from >= 0 else { return }
        go(to: last(upTo: from) ?? first(from: from))
    }

    /// Goes to the next thing that can be pressed. Returns whether there is one.
    func move(forward: Bool) -> Bool {
        guard let spot, let row = index(of: spot.row) else { enter(); return spot != nil }
        let stops = stops(of: rows[row])
        if let at = stops.firstIndex(of: spot.part), stops.indices.contains(forward ? at + 1 : at - 1) {
            go(to: RowSpot(row: spot.row, part: stops[forward ? at + 1 : at - 1]))
            return true
        }
        guard let next = forward ? first(from: row + 1) : last(upTo: row - 1) else { return false }
        go(to: next)
        return true
    }

    /// Goes to the user's message before or after, from what follows a message to that one first.
    /// Returns whether there is one.
    func moveToUser(forward: Bool) -> Bool {
        guard let spot, let row = index(of: spot.row) else { enter(); return spot != nil }
        guard let next = forward ? rows[(row + 1)...].first(where: \.isUser) : rows[..<row].last(where: \.isUser) else { return false }
        go(to: RowSpot(row: next.id, part: .main))
        return true
    }

    func go(to spot: RowSpot?) {
        guard let spot else { return }
        model(of: spot)?.reveals = true
        self.spot = spot
        mark()
    }

    private func index(of row: UInt32) -> Int? {
        // They are in the order of their IDs.
        var low = 0
        var high = rows.count
        while low < high {
            let middle = (low + high) / 2
            if rows[middle].id < row { low = middle + 1 } else { high = middle }
        }
        return low < rows.count && rows[low].id == row ? low : nil
    }

    private func first(from index: Int) -> RowSpot? {
        guard index < rows.count else { return nil }
        for row in rows[index...] { if let part = stops(of: row).first { return RowSpot(row: row.id, part: part) } }
        return nil
    }

    private func last(upTo index: Int) -> RowSpot? {
        guard index >= 0 else { return nil }
        for row in rows[...index].reversed() { if let part = stops(of: row).last { return RowSpot(row: row.id, part: part) } }
        return nil
    }

    /// Takes a spot that is gone to what is left of its row, else to what came before it. Nothing scrolls for it.
    private func settle() {
        guard let gone = spot else { return }
        if let row = model(of: gone) {
            let stops = stops(of: row)
            if stops.contains(gone.part) { return mark() }
            if let part = stops.last { spot = RowSpot(row: row.id, part: part); return mark() }
        }
        let before = rows.lastIndex { $0.id < gone.row } ?? -1
        spot = last(upTo: before) ?? first(from: 0)
        mark()
    }

    /// Tells the row the keyboard is at, and only that one.
    private func mark() {
        let shown = isFocused ? spot : nil
        if let marked, marked.id != shown?.row { marked.current = nil }
        marked = shown.flatMap(model)
        if let marked, marked.current != shown?.part { marked.current = shown?.part }
    }

    @ObservationIgnored private weak var marked: RowModel?
}

/// What can be done with the rows of a conversation, or of a bot's on an errand, by mouse and by key.
struct RowActions {
    let session: String
    let errand: String?
    let rust: RustBridge
    /// Files can be looked at from here.
    let showsFiles: Bool
    /// What the user opens or closes stays in place, also at the end of the conversation.
    let stay: () -> Void

    func press(_ part: RowPart, of model: RowModel) {
        switch (model.row, part) {
        case let (.user, .file(path)): rust.send(.showAttachment(session: session, path: path))
        case let (.user, .quote(index)):
            stay()
            model.openQuotes.formSymmetricDifference([index])
        case let (.user(id, _, _, _, _, canRedo), _): if canRedo { rust.send(.beginRedo(session: session, row: id)) }
        case (.redone, _): rust.send(.beginUndo(session: session))
        case (.interrupted, _): rust.send(.continueCutOff(session: session))
        case (.app, _), (.renewed, _):
            stay()
            model.showsRequest.toggle()
        case let (.work(_, _, _, _, entries), .result(id)):
            guard let entry = entries.first(where: { $0.id == id }) else { return }
            stay()
            rust.send(.showResult(session: session, errand: errand, tool: id, full: !entry.full))
        case let (.work(id, _, _, isOpen, _), _):
            stay()
            rust.send(.openWork(session: session, errand: errand, row: id, on: !isOpen))
        case let (.assistant, .copy(index)):
            if model.codes.indices.contains(index) {
                copy(model.codes[index])
                model.copied.show(part)
            }
        case let (.errand(_, errand), .stop): rust.send(.stopErrand(session: session, errand: errand.id))
        case let (.errand(_, errand), _): rust.send(.showErrand(session: session, errand: errand.id))
        case let (.failed(_, _, _, remedy, _), _):
            switch remedy {
            case let .setUp(agent): rust.send(.openSettings(agent: agent))
            case let .chooseFolder(project): rust.send(.chooseProjectFolder(project: project))
            case nil: break
            }
        case (.remembered, _): rust.send(.showSessionMemory(session: session, errand: errand))
        case (.turnEnd, .tokens): model.showsTokens.toggle()
        case let (.turnEnd(id, _, _, _, _), .answer):
            rust.send(.copyAnswer(session: session, errand: errand, row: id))
            model.copied.show(part)
        case let (.turnEnd(id, _, _, _, _), _): rust.send(.showChanges(scope: .turn(id: id)))
        default: break
        }
    }

    /// Opens or closes the row the keyboard is at. From inside, closing goes to the row's own button first.
    func setOpen(_ on: Bool, in list: RowList) {
        guard let spot = list.spot, let model = list.model(of: spot) else { return }
        if case let .quote(index) = spot.part {
            if model.openQuotes.contains(index) != on { press(spot.part, of: model) }
            return
        }
        let isOpen: Bool
        switch model.row {
        case let .work(_, _, _, open, _): isOpen = open
        case .app, .renewed: isOpen = model.showsRequest
        default: return
        }
        if spot.part != .main {
            if !on { list.go(to: RowSpot(row: spot.row, part: .main)) }
        } else if isOpen != on {
            press(.main, of: model)
        }
    }
}

/// The placed rows of a conversation.
struct RowsView: View, Equatable {
    let list: RowList
    let actions: RowActions
    @Environment(\.textSizes) private var sizes

    /// The functions do the same as long as it is the same conversation.
    nonisolated static func == (a: RowsView, b: RowsView) -> Bool { a.list === b.list }

    var body: some View {
        RowsLayout(anchor: list.anchor, sizes: sizes, spacing: Spacing.large, laidOut: list.laidOut) {
            ForEach(list.placed, id: \.id) { model in
                RowView(model: model, actions: actions).equatable()
                    .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .named(rowsSpace)) }) { list.drew(model, $0) }
                    .onScrollVisibilityChange(threshold: 0.01) { list.show(model.id, $0) }
                    .onDisappear { list.show(model.id, false) }
                    .layoutValue(key: RowKey.self, value: model.id)
            }
        }
        .coordinateSpace(.named(rowsSpace))
        .onGeometryChange(for: CGFloat.self, of: { $0.frame(in: .named(conversationSpace)).minY }) { list.origin = $0 }
    }
}

/// What is scrolled, in which the rows are only a part.
let conversationSpace = "conversation"
private let rowsSpace = "rows"

private nonisolated struct RowKey: LayoutValueKey {
    static let defaultValue: UInt32 = 0
}

/// Where the rows were placed last.
private nonisolated final class LaidOut: Sendable {
    private let last = Mutex<RowPlaces<TextSizes>?>(nil)

    var places: RowPlaces<TextSizes>? {
        get { last.withLock { $0 } }
        set { last.withLock { $0 = newValue } }
    }
}

private nonisolated struct RowsLayout: Layout {
    let anchor: Anchor<TextSizes>
    let sizes: TextSizes
    let spacing: CGFloat
    let laidOut: LaidOut

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let width = proposal.replacingUnspecifiedDimensions().width
        let end = places(subviews, width: width).end
        return CGSize(width: width, height: anchor.whole.map { max($0, end) } ?? end)
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        let size = ProposedViewSize(width: bounds.width, height: nil)
        let places = places(subviews, width: bounds.width)
        for (view, row) in zip(subviews, places.rows) {
            view.place(at: CGPoint(x: bounds.minX, y: bounds.minY + row.top), proposal: size)
        }
        laidOut.places = places
    }

    private func places(_ rows: Subviews, width: CGFloat) -> RowPlaces<TextSizes> {
        let size = ProposedViewSize(width: width, height: nil)
        return RowPlaces(rows.map { ($0[RowKey.self], $0.sizeThatFits(size).height) }, from: anchor, width: width, sizes: sizes, spacing: spacing)
    }
}
