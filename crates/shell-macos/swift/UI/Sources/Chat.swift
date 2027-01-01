// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// The widest the conversation grows; it is centered in wider space.
private let columnWidth: CGFloat = 760
/// The share of the column a message of the user takes at most.
private let userInset: CGFloat = 80
/// How far from the end still counts as at the end.
private let endSlack: CGFloat = 24
/// How much of the answers to an approval has to show for them to be in view.
private let answersInView = 0.9
private let sendSide: CGFloat = 28
/// The end of a conversation.
private let end = "end"
/// A top bar narrower than this shows the operation without its name, and the terminal in the menu.
private let compactBar: CGFloat = 640
/// A top bar from this on has words on the button for the next step to GitHub.
private let roomyBar: CGFloat = 760
/// Without the window's own buttons.
private let tightBar: CGFloat = 380
private let titleMinWidth: CGFloat = 48
/// Of the text of a note beside its buttons; with less they go below it.
private let noteMinWidth: CGFloat = 160
/// A message waits for files of this Mac for less, and nothing is to flash up then.
private let heldDelay = Duration.milliseconds(500)
/// Puts what came of a call under its name.
private let resultInset: CGFloat = Spacing.small + (Sizing.icon + Spacing.standard) * 2

@Observable
final class ChatModel {
    private(set) var snapshot: ChatSnapshot
    /// The rows, which the snapshot is without.
    private(set) var list: RowList
    /// Unsent text by session.
    private var drafts: [String: Draft] = [:]
    /// Texts for messages that the user starts over from, by the ID of the `RedoItem`.
    private var redrafts: [String: Draft] = [:]
    /// What is in the fields for another answer, by session and inquiry. Rust has the rest of an answer.
    private var owns: [String: [String]] = [:]
    /// What can be done about approvals and questions now, as Rust has it.
    private var guardState: GuardState?
    /// The last time that the keyboard was to go to a question.
    fileprivate private(set) var turn: QuestionTurn?
    /// A key for the choice with this number was pressed, and VoiceOver is to say what it did.
    @ObservationIgnored private var picked: Int?
    /// The question with the keyboard.
    @ObservationIgnored private var answering: QuestionSpot?
    fileprivate let rust: RustBridge
    fileprivate let editor = MessageEditor(isChat: true)
    fileprivate let completions: Completions
    fileprivate let effortPlace = MenuPlace()
    private let search: ChatSearch
    var finder: Finder { search.finder }

    init(_ snapshot: ChatSnapshot, rust: RustBridge) {
        self.rust = rust
        search = ChatSearch { rust.send($0) }
        completions = Completions(.message, of: editor)
        list = RowList(snapshot.rows, earlier: Int(snapshot.earlier))
        self.snapshot = snapshot.withoutRows
        Offered.shared.show(snapshot.completion)
    }

    func apply(_ new: ChatSnapshot) {
        if new.session?.id == snapshot.session?.id {
            list.apply(new.rows, keep: Int(new.keep), grows: new.grows, keepEnd: Int(new.keepEnd), earlier: Int(new.earlier))
        } else {
            finder.end()
            list = RowList(new.rows, earlier: Int(new.earlier))
        }
        search.apply(new.find)
        let new = new.withoutRows
        // While text streams, only rows change.
        guard new != snapshot else { return }
        // What is being composed belongs to the text that shows until now.
        if new.textID != snapshot.textID { editor.accept() }
        let isSame = new.session?.id == snapshot.session?.id
        snapshot = new
        Offered.shared.show(new.completion)
        if let spot = answering, !new.inquiries.contains(where: { $0.spot == spot.of }) {
            answering = nil
            // What was written there goes to the message, and so does the user.
            if isSame { DispatchQueue.main.async { [editor] in editor.goOn() } }
        }
    }

    /// The keyboard came to the question, or left it.
    fileprivate func focus(_ spot: QuestionSpot, _ isOn: Bool, in session: String) {
        rust.send(.focusQuestion(session: session, at: spot, on: isOn))
        if isOn {
            answering = spot
        } else if answering == spot, !rust.connection.isMissing {
            // Without a host the field is off, but the user has not left it.
            answering = nil
        }
    }

    /// Shows what the host has in the place of what the user was writing. Returns whether that is
    /// possible now.
    fileprivate func show(_ writing: Writing, in session: String, goesOn: Bool) -> Bool {
        let isShown = snapshot.session?.id == session
        if isShown, MessageEditor.isComposing { return false }
        switch writing {
        case let .message(text, mentions):
            let draft = Draft(text: text, mentions: mentions)
            drafts[session] = draft
            if isShown, redo == nil { editor.show(draft, of: session, goesOn: goesOn) }
        case let .again(id, text, mentions):
            let draft = Draft(text: text, mentions: mentions)
            redrafts[id] = draft
            if isShown, redo?.id == id { editor.show(draft, of: id, goesOn: goesOn) }
        case let .answers(errand, inquiry, written):
            owns[answersKey(session, errand, inquiry)] = written.map(\.own)
        case .comment, .reply:
            return false
        }
        return true
    }

    fileprivate func show(_ state: GuardState) {
        let before = guarded
        guardState = state
        if let picked, before?.inquiries != state.inquiries { announce(picked, before?.atQuestion) }
        picked = nil
    }

    /// Takes a choice of the question that the keys are about. Returns whether the event is for that.
    fileprivate func pick(_ event: NSEvent) -> Bool {
        guard let session = snapshot.session?.id, !snapshot.inquiries.isEmpty, rust.connection.isOpen, let number = ChoiceShortcut.number(event) else { return false }
        // Held down, it would go on to the next question.
        if !event.isARepeat {
            picked = Int(number)
            rust.send(.pickChoice(session: session, number: number))
        }
        return true
    }

    /// Says which choice was taken, and what is asked next.
    private func announce(_ number: Int, _ spot: QuestionSpot?) {
        guard let spot, let question = question(at: spot), question.choices.indices.contains(number - 1) else { return }
        let answers = guarded?.inquiries.first { $0.of == spot.of }?.answers ?? []
        let index = Int(spot.question)
        guard answers.indices.contains(index), answers[index].choices.contains(UInt32(number - 1)) else { return }
        let next = guarded?.atQuestion.flatMap { $0 == spot ? nil : self.question(at: $0)?.text }
        AccessibilityNotification.Announcement([question.choices[number - 1].label, next].compactMap(\.self).joined(separator: ". ")).post()
    }

    private func question(at spot: QuestionSpot) -> QuestionItem? {
        let questions = snapshot.inquiries.first { $0.spot == spot.of }?.questions ?? []
        return questions.indices.contains(Int(spot.question)) ? questions[Int(spot.question)] : nil
    }

    /// That of the session that shows.
    fileprivate var guarded: GuardState? {
        guardState.flatMap { $0.session == snapshot.session?.id ? $0 : nil }
    }

    fileprivate func state(of inquiry: InquiryItem) -> InquiryState? {
        guarded?.inquiries.first { $0.of == inquiry.spot }
    }

    /// The question of the inquiry whose choices the keys take.
    fileprivate func current(in inquiry: InquiryItem) -> Int? {
        guarded?.atQuestion.flatMap { $0.of == inquiry.spot ? Int($0.question) : nil }
    }

    fileprivate func canAnswer(_ approval: ApprovalItem) -> Bool {
        guarded?.answerable.contains { $0.errand == approval.asker?.errand && $0.approval == approval.id } == true
    }

    /// Scrolls to an approval, out of view or else the first of all. Without one, goes to the question.
    fileprivate func showWaiting() {
        let snapshot = snapshot
        let hidden = guarded?.outOfView.flatMap { wanted in
            snapshot.approvals.first { $0.asker?.errand == wanted.errand && $0.id == wanted.approval }
        }
        guard let approval = hidden ?? snapshot.approvals.first else { return showQuestion() }
        list.show(snapshot.approvals.count + snapshot.inquiries.count > 1 ? approval.key : nil)
    }

    /// Takes the keyboard to the choices of the question that the keys are about.
    fileprivate func showQuestion() {
        guard let spot = guarded?.atQuestion else { return }
        let count = snapshot.approvals.count + snapshot.inquiries.map(\.questions.count).reduce(0, +)
        list.show(count > 1 ? spot.key : nil)
        turn = QuestionTurn(at: spot, count: (turn?.count ?? 0) + 1)
    }

    /// Opens what the button for it opens.
    fileprivate func chooseEffort() {
        guard let session = snapshot.session else { return }
        let levels = [nil] + session.efforts.map { Optional($0.id) }
        let names = [L10n.effortDefault] + session.efforts.map(\.name)
        // Not on the main queue, which would stand still while the menu is open.
        RunLoop.main.perform { [rust, effortPlace] in
            MainActor.assumeIsolated {
                effortPlace.open(title: L10n.effortTitle, names: names, current: levels.firstIndex(of: session.effort)) {
                    rust.send(.setEffort(session: session.id, effort: levels[$0]))
                }
            }
        }
    }

    /// What the menu or a button does about the text that the user looks for, as in `redshift_ui_find`.
    func find(_ step: UInt8) {
        guard let session = snapshot.session, !list.rows.isEmpty else { return }
        guard step > 0, finder.isOpen else { return search.open(in: list, of: session.id) }
        finder.go(forward: step == 1)
    }

    /// What the user starts over from, if that has a text.
    private var redo: RedoItem? { snapshot.redo.flatMap { $0.undoes ? nil : $0 } }

    /// While the user starts over from a message, that takes the place of the draft.
    var draft: Draft {
        get {
            if let redo { return redrafts[redo.id] ?? Draft() }
            return snapshot.session.flatMap { drafts[$0.id] } ?? Draft()
        }
        set {
            guard let session = snapshot.session?.id, newValue != draft else { return }
            if let redo {
                redrafts[redo.id] = newValue
                rust.send(.write(session: session, writing: .again(redo: redo.id, text: newValue.text, mentions: newValue.mentions)))
            } else {
                drafts[session] = newValue
                rust.send(.write(session: session, writing: .message(text: newValue.text, mentions: newValue.mentions)))
            }
        }
    }
}

private func answersKey(_ session: String, _ errand: String?, _ inquiry: String) -> String {
    "\(session)/\(errand ?? "")/\(inquiry)"
}

extension ChatSnapshot {
    /// What the text in the message field is of.
    fileprivate var textID: String? { redo?.id ?? session?.id }

    fileprivate var withoutRows: ChatSnapshot {
        var rest = self
        rest.rows = []
        rest.keep = 0
        rest.grows = nil
        rest.keepEnd = 0
        rest.earlier = 0
        rest.find = nil
        return rest
    }
}

/// The agent and a bot may give two things the same ID.
extension ApprovalItem {
    fileprivate var key: String { (asker?.errand ?? "") + "/" + id }
}

extension InquiryItem {
    fileprivate var key: String { (asker?.errand ?? "") + "/" + id }
}

extension ChatModel {
    func own(at index: Int, of inquiry: InquiryItem, in session: String) -> Binding<String> {
        let key = answersKey(session, inquiry.asker?.errand, inquiry.id)
        return Binding {
            // Of an answer that was not begun there may be none.
            let known = self.owns[key] ?? []
            return known.indices.contains(index) ? known[index] : ""
        } set: { text in
            var known = self.owns[key] ?? []
            if known.count <= index { known += Array(repeating: "", count: index + 1 - known.count) }
            guard text != known[index] else { return }
            known[index] = text
            self.owns[key] = known
            self.rust.send(.writeOwnAnswer(session: session, at: QuestionSpot(of: inquiry.spot, question: UInt32(index)), own: text))
        }
    }
}

extension ChatRow {
    var id: UInt32 {
        switch self {
        case let .user(id, _, _, _, _, _), let .errand(id, _), let .redone(id, _), let .app(id, _, _), let .unreadable(id), let .assistant(id, _, _), let .work(id, _, _, _, _), let .interrupted(id, _, _),
             let .failed(id, _, _, _, _), let .renewed(id, _, _), let .remembered(id, _, _), let .notRemembered(id, _, _), let .notAsked(id, _), let .noWorkers(id, _), let .turnEnd(id, _, _, _, _): id
        case let .compacted(id): id
        }
    }
}

extension AppReason {
    var title: String {
        switch self {
        case .watch: L10n.watchRow
        case .limit: L10n.limitRowResumed
        case .cutOff: L10n.chatContinued
        case .schedule: L10n.schedulesRow
        case .workers: L10n.delegationReported
        case .errand: L10n.delegationMore
        }
    }

    var help: String { self == .workers ? L10n.delegationReportedShow : L10n.watchRowShow }

    var symbol: String {
        switch self {
        case .watch: "eye"
        case .limit, .cutOff: "play.circle"
        case .schedule: "clock"
        case .workers: "tray.and.arrow.down"
        case .errand: "arrow.turn.down.right"
        }
    }
}

extension Interruption {
    func title(inErrand: Bool) -> String {
        switch self {
        case .user: inErrand ? L10n.errandStateStopped : L10n.chatInterrupted
        case .quit: inErrand ? L10n.errandStateCutOff : L10n.chatCutOffQuit
        case .crash: inErrand ? L10n.errandStateCutOff : L10n.chatCutOffCrash
        }
    }
}

struct ChatScreen: View {
    @Bindable var model: ChatModel
    let rust: RustBridge
    /// Files are held over it.
    @State private var isTarget = false
    @State private var barWidth: CGFloat = 0

    var body: some View {
        VStack(spacing: 0) {
            topBar.needsHost(rust.connection)
            VStack(spacing: 0) {
                if let departure = model.snapshot.departure {
                    DepartureNote(departure: departure) { rust.send($0) }
                        .padding(.horizontal, Spacing.section)
                        .padding(.vertical, Spacing.standard)
                        .frame(maxWidth: columnWidth)
                }
                if let session = model.snapshot.session {
                    VStack(spacing: 0) {
                        Conversation(model: model, session: session, rust: rust)
                            .id(session.id)
                            .overlay(alignment: .topTrailing) {
                                if model.finder.isOpen { FindBar(finder: model.finder).transition(.opacity) }
                            }
                            .animation(.fade, value: model.finder.isOpen)
                            .overlay(alignment: .bottomLeading) { undoNote }
                            .onChange(of: rust.connection.isOpen) { _, isOpen in if isOpen { model.finder.look() } }
                            .needsHost(rust.connection)
                        // Takes what it needs first, and is lower where that is more than there is.
                        Composer(model: model, session: session, rust: rust)
                            .layoutPriority(1)
                    }
                    .background { ChoiceKeys(press: model.pick).accessibilityHidden(true) }
                    .dropDestination(for: URL.self) { urls, _ in
                        let paths = urls.filter(\.isFileURL).map { $0.path(percentEncoded: false) }
                        if !paths.isEmpty { rust.send(.attach(session: session.id, paths: paths)) }
                        return !paths.isEmpty
                    } isTargeted: { isTarget = $0 }
                    .overlay {
                        if isTarget {
                            RoundedRectangle.rounded(Radius.panel).strokeBorder(ColorRole.accent, lineWidth: 2)
                                .allowsHitTesting(false)
                        }
                    }
                } else {
                    empty.overlay(alignment: .bottomLeading) { undoNote }.needsHost(rust.connection)
                    if rust.connection.notDone != nil || model.snapshot.unsaved != nil {
                        VStack(spacing: Spacing.standard) {
                            NotDoneNote(connection: rust.connection)
                            if let unsaved = model.snapshot.unsaved { UnsavedNote(text: unsaved) }
                        }
                        .padding(.horizontal, Spacing.section)
                        .padding(.bottom, Spacing.large)
                        .frame(maxWidth: columnWidth)
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .panel()
            .padding(.leading, model.snapshot.panels.sidebar ? 0 : Spacing.standard)
            .padding([.trailing, .bottom], Spacing.standard)
        }
        .ignoresSafeArea()
        .sheet(item: memory) { sheet in
            MemoryEditor(sheet: sheet) { rust.send($0) }.withinWindow()
        }
        .sheet(item: commands) { sheet in
            CommandEditor(sheet: sheet) { rust.send($0) }
        }
        .sheet(item: pick) { pick in
            if let session = model.snapshot.session { StartPicker(pick: pick, session: session.id) { rust.send($0) } }
        }
        .tellsSheetsItsHeight()
    }

    private var pick: Binding<StartPick?> {
        let session = model.snapshot.session?.id
        return Binding { model.snapshot.pick } set: { new in
            if new == nil, let session { rust.send(.pickStart(session: session, kind: .pulls, query: nil)) }
        }
    }

    private var commands: Binding<CommandSheet?> {
        let sheet = model.snapshot.commands
        return Binding { sheet } set: { new in
            if new == nil, let sheet { rust.send(.closeCommands(sheet: sheet.id)) }
        }
    }

    private var memory: Binding<MemorySheet?> {
        let sheet = model.snapshot.memory
        return Binding { sheet } set: { new in
            if new == nil, let sheet { rust.send(.closeMemory(sheet: sheet.id)) }
        }
    }

    /// There is hardly room for the buttons.
    private var isTight: Bool {
        barWidth - (model.snapshot.panels.sidebar ? 0 : windowButtonsWidth) < tightBar
    }

    private var topBar: some View {
        HStack(spacing: Spacing.standard) {
            if !model.snapshot.panels.sidebar {
                IconButton(L10n.sidebarToggle, symbol: "sidebar.left", size: .toolbar, tooltip: Shortcut.sidebar.after(L10n.sidebarToggle)) {
                    rust.send(.toggleSidebar)
                }
                .materialInk()
            }
            if let session = model.snapshot.session {
                if !isTight { ProjectIcon(id: session.icon, monogram: session.monogram) }
                title(of: session)
            }
            Spacer(minLength: 0)
            if let session = model.snapshot.session {
                RunControls(session: session, size: isTight ? .tight : barWidth < compactBar ? .compact : .full) { rust.send($0) }
                if let publish = session.publish {
                    PublishControls(publish: publish, showsPull: model.snapshot.panels.beside == .pull, session: session.id, hasRoom: barWidth >= roomyBar) { rust.send($0) }
                }
                WatchControls(session: session) { rust.send($0) }.id(session.id)
                if barWidth >= compactBar {
                    IconButton(L10n.terminalToggle, symbol: "terminal", isOn: model.snapshot.panels.terminal, size: .toolbar, tooltip: Shortcut.terminal.after(L10n.terminalToggle)) {
                        rust.send(.toggleTerminal)
                    }
                    .materialInk()
                }
                if !isTight {
                    IconButton(L10n.changesToggle, symbol: "plus.forwardslash.minus", isOn: model.snapshot.panels.beside == .changes, size: .toolbar, tooltip: Shortcut.changes.after(L10n.changesToggle)) {
                        rust.send(.toggleChanges)
                    }
                    .materialInk()
                }
            }
        }
        .padding(.leading, model.snapshot.panels.sidebar ? Spacing.standard : windowButtonsWidth)
        .padding(.trailing, Spacing.large)
        // The width there is, also when the content needs more.
        .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
        .topBar()
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { barWidth = $0 }
    }

    /// The title and the folder, each cut off only as long as enough of it stays to be told; the
    /// sidebar has the title too.
    private func title(of session: SessionHeader) -> some View {
        let title = Text(session.title.isEmpty ? L10n.sidebarUntitled : session.title)
            .textRole(.body, weight: .semibold)
            .materialInk()
            .lineLimit(1)
            .help(session.title)
        let path = Text(session.path)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .materialInk()
            .lineLimit(1)
            .truncationMode(.middle)
            .frame(minWidth: titleMinWidth, idealWidth: titleMinWidth, alignment: .leading)
            .help(session.path)
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: Spacing.standard) {
                title.fixedSize()
                path
            }
            title
            title.frame(minWidth: titleMinWidth, idealWidth: titleMinWidth, alignment: .leading)
            Color.clear.frame(width: 0, height: 0)
        }
    }

    /// Where the sidebar would have it.
    private var undoNote: some View {
        FloatingUndoNote(isShown: !model.snapshot.panels.sidebar) { rust.send($0) }
    }

    private var empty: some View {
        Group {
            if model.snapshot.hasProjects {
                EmptyState(L10n.chatNoSessionTitle, symbol: "bubble.left.and.text.bubble.right", message: L10n.chatNoSessionMessage) {
                    Button(L10n.menuNewSession) { rust.send(.newSession(project: nil, bot: nil, inFolder: false)) }.buttonStyle(.primary)
                }
            } else {
                // The content is at least as high as the view, so it begins at the top when it grows.
                GeometryReader { area in
                    ScrollView {
                        VStack(spacing: Spacing.standard) {
                            EmptyState(L10n.chatNoProjectsTitle, symbol: "folder", message: L10n.chatNoProjectsMessage) {
                                Button(L10n.menuAddProject) { rust.send(.addProject) }.buttonStyle(.primary)
                            }
                            .fixedSize(horizontal: false, vertical: true)
                            AgentGuide(agents: model.snapshot.agents) { rust.send($0) }
                        }
                        .padding(Spacing.section)
                        .frame(maxWidth: .infinity, minHeight: area.size.height)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// VoiceOver reads the title also when it is not shown.
private struct OptionalTitle: LabelStyle {
    let isShown: Bool

    func makeBody(configuration: Configuration) -> some View {
        if isShown {
            Label { configuration.title } icon: { configuration.icon }.labelStyle(.titleAndIcon)
        } else {
            Label { configuration.title } icon: { configuration.icon }.labelStyle(.iconOnly)
        }
    }
}

/// Text that is cut off rather than having its row take another form.
private struct Shortened: Layout {
    let enough: CGFloat = 80

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        let whole = content.sizeThatFits(.unspecified).width
        return content.sizeThatFits(ProposedViewSize(width: min(whole, proposal.width ?? enough), height: proposal.height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

/// Whether a conversation is kept at its end. Its functions stay the same: a new one in the
/// environment would make everything inside look again.
@Observable
private final class Following {
    var follows = true
    fileprivate(set) var isAtEnd = true
    fileprivate(set) var isAtStart = false
    @ObservationIgnored var userScrolls = false
    @ObservationIgnored var place: Place?
    @ObservationIgnored var fitting: Task<Void, Never>?
    @ObservationIgnored var restsAt: CGFloat = 0
    /// Where it is being scrolled to, and only the rows there are placed.
    @ObservationIgnored var goal: CGFloat?
    @ObservationIgnored private(set) var stay: () -> Void = {}
    @ObservationIgnored private(set) var revealed: (Bool) -> Void = { _ in }
    @ObservationIgnored var showFound: (FindMark) -> Void = { _ in }
    @ObservationIgnored private(set) var found: (FindMark) -> Void = { _ in }

    init() {
        stay = { [weak self] in self?.follows = false }
        found = { [weak self] mark in self?.showFound(mark) }
        revealed = { [weak self] atEnd in if !atEnd { self?.follows = false } }
    }
}

/// How long nothing has to move to count as not being scrolled.
private let stillTime = Duration.seconds(0.2)

/// Where a conversation is scrolled to.
private struct Place: Equatable {
    let top: CGFloat
    let box: CGFloat
    let content: CGFloat
    let covered: CGFloat
    var isAtEnd: Bool { top + box >= content - endSlack }

    init(_ geometry: ScrollGeometry) {
        top = geometry.shown.minY
        box = geometry.shown.height
        content = geometry.contentSize.height
        covered = geometry.contentInsets.top
    }

    /// Whether it is elsewhere in the same content, not only covered more or less.
    func isScrolled(from before: Self) -> Bool {
        top != before.top && content == before.content && covered == before.covered
    }
}

/// Is kept at its end while it grows, until the user scrolls away from there, opens something, or
/// goes up in it by key. Goes to the end again when `restart` changes.
///
/// The rows of `list` are one stop for Tab: ↑ ↓ go through what can be pressed, ⌥↑ ⌥↓ through the
/// user's messages, ← → close and open, Return and Space press, Esc goes to the message field.
/// What else `content` has takes the focus itself.
struct GrowingScroll<Content: View, Restart: Equatable>: View {
    let restart: Restart
    let list: RowList
    let session: String
    let errand: String?
    let rust: RustBridge
    /// Files of the session can be looked at from here.
    let showsFiles: Bool
    /// How much of the top is covered. It can be scrolled free.
    var covered: CGFloat = 0
    @ViewBuilder let content: (RowActions) -> Content
    @State private var position = ScrollPosition()
    @State private var state = Following()
    @FocusState private var focused: Bool

    var body: some View {
        ScrollViewReader { reader in
            let toEnd = {
                if list.placeEnd() { state.goal = .infinity } else if state.goal != .infinity { state.goal = nil }
                reader.scrollTo(end, anchor: .bottom)
            }
            ScrollView {
                content(actions)
                    .readingSizes()
                    .overlay(alignment: .bottom) { Color.clear.frame(height: 1).id(end).accessibilityHidden(true) }
                    .coordinateSpace(.named(conversationSpace))
            }
                .contentMargins(.top, covered, for: .scrollContent)
                .opening(files: showsFiles ? { rust.send(.showFile(session: session, place: $0)) } : nil)
                .onChange(of: showsFiles, initial: true) { list.showsFiles = showsFiles }
                .environment(\.onReveal, state.revealed)
                .environment(\.onFound, state.found)
                .modifier(ListKeys(
                    label: L10n.chatList, hint: L10n.chatListHint, value: list.spot.map(list.spoken) ?? "",
                    focused: $focused, position: $position, act: { act($0, toEnd: toEnd) }
                ))
                .defaultScrollAnchor(.bottom, for: .initialOffset)
                .onScrollPhaseChange { _, phase in
                    state.userScrolls = phase == .interacting || phase == .decelerating || phase == .tracking
                    if state.userScrolls { state.goal = nil; list.wish = nil; list.found() } else { DispatchQueue.main.async(execute: check) }
                }
                .onScrollGeometryChange(for: Place.self, of: Place.init) { before, now in
                    if let goal = state.goal {
                        let arrived = abs(now.top - min(goal, now.content - now.box)) < 1
                        if arrived || now.isScrolled(from: before) && goal != .infinity { state.goal = nil }
                    }
                    state.place = now
                    let isAtStart = now.top < endSlack
                    if isAtStart != state.isAtStart { state.isAtStart = isAtStart }
                    // Until then, where it is says nothing.
                    if state.goal != nil, !state.follows { return }
                    let isAtEnd = now.isAtEnd && list.hasEnd
                    let wasAtEnd = state.isAtEnd
                    if isAtEnd != wasAtEnd { state.isAtEnd = isAtEnd }
                    // Growing content moves the end away too; only scrolling lets go. That of a scroll bar
                    // or of VoiceOver has no phase, but moves up in content that stays as it is.
                    let movedUp = now.isScrolled(from: before) && now.box == before.box && now.top < before.top
                    if isAtEnd {
                        if !wasAtEnd { state.follows = true }
                    } else if state.userScrolls || movedUp {
                        state.follows = false
                    }
                    if state.follows, now.content != before.content || now.box != before.box || now.covered != before.covered {
                        // What shows is known only after that.
                        return toEnd()
                    }
                    DispatchQueue.main.async(execute: check)
                }
                .onAppear {
                    list.check = check
                    list.show = { card in
                        list.wish = nil
                        state.follows = true
                        toEnd()
                        guard let card else { return }
                        // The rows at the end have to be there first.
                        DispatchQueue.main.async {
                            state.follows = false
                            state.goal = nil
                            reader.scrollTo(card, anchor: .bottom)
                        }
                    }
                    state.showFound = { mark in
                        DispatchQueue.main.async {
                            guard list.sought == mark else { return }
                            list.found()
                            state.goal = nil
                            reader.scrollTo(mark, anchor: .center)
                        }
                    }
                    list.seek = { mark in
                        state.follows = false
                        if let top = list.place(RowSpot(row: mark.row, part: .main)) { go(toRow: top) } else { state.showFound(mark) }
                    }
                    list.ask = { rust.send(.showEarlier(session: session, row: $0, toStart: $1)) }
                    list.moved = {
                        if state.follows { toEnd() } else if let goal = state.goal { position.scrollTo(y: goal) }
                    }
                }
                .onChange(of: restart) { list.wish = nil; state.follows = true; toEnd() }
                .onChange(of: rust.connection.isOpen) { _, isOpen in
                    guard isOpen else { return }
                    list.askAgain()
                    check()
                }
                .onChange(of: focused) {
                    list.isFocused = focused
                    if focused { list.enter() }
                }
                .onChange(of: list.spot) { _, spot in
                    guard focused, let spot else { return }
                    if !list.shows(spot) { state.follows = false }
                    if let top = list.place(spot) { go(toRow: top) }
                    AccessibilityNotification.Announcement(list.spoken(spot)).post()
                }
                .overlay(alignment: .top) {
                    if list.earlier > 0, list.wish != nil || list.lacksSought || state.isAtStart { EarlierRow().padding(.top, covered) }
                }
                .overlay(alignment: .bottomTrailing) {
                    if !state.follows, !state.isAtEnd {
                        IconButton(L10n.chatJump, symbol: "arrow.down", size: .toolbar) {
                            list.wish = nil
                            state.follows = true
                            toEnd()
                        }
                        .floatingGlass(.control, in: Circle())
                        .padding(Spacing.large)
                    }
                }
        }
    }

    /// Has the row that is placed at `top` in the middle.
    private func go(toRow top: CGFloat) {
        let goal = max(list.origin + top - (state.place?.box ?? 0) / 2, 0)
        state.goal = goal
        position.scrollTo(y: goal)
    }

    /// Places the rows that what shows needs, and asks for those that are not here yet.
    private func check() {
        if let wish = list.wish { go(wish) }
        guard let place = state.place, !list.isMoving, state.goal == nil else { return }
        let top = place.top - list.origin
        list.place(top: top, box: place.box)
        if list.isNearFirst(top: top, box: place.box) { list.needEarlier() }
        if state.follows { return fit() }
        // A wheel has no phase that tells when it is over, and would lose what it turned meanwhile.
        // What comes in below does not count as scrolling.
        if state.fitting != nil, state.restsAt == place.top { return }
        state.restsAt = place.top
        state.fitting?.cancel()
        state.fitting = Task {
            try? await Task.sleep(for: stillTime)
            guard !Task.isCancelled else { return }
            state.fitting = nil
            fit()
        }
    }

    /// Makes the room for the rows that are not placed fit. Only when nothing scrolls, since that moves everything.
    private func fit() {
        guard let place = state.place, state.goal == nil, !state.userScrolls else { return }
        if let by = list.fit(box: place.box), !state.follows { state.goal = place.top + by }
        if !state.follows { list.hold(top: place.top - list.origin) }
    }

    private var actions: RowActions {
        RowActions(session: session, errand: errand, rust: rust, showsFiles: showsFiles, stay: state.stay)
    }

    /// Goes up to something, or asks for it and goes there once it is here.
    private func go(_ key: ListKey) {
        let isThere = switch key {
        case .previous: list.move(forward: false)
        case .previousGroup: list.moveToUser(forward: false)
        default: list.earlier == 0
        }
        guard isThere || list.earlier == 0 else {
            if list.wish != key { AccessibilityNotification.Announcement(L10n.chatEarlier).post() }
            list.wish = key
            return list.needEarlier(toStart: key == .toStart)
        }
        list.wish = nil
        guard key == .toStart else { return }
        if let top = state.place?.top, top > 0 { state.goal = 0 }
        list.placeStart()
        position.scrollTo(edge: .top)
    }

    private func act(_ key: ListKey, toEnd: () -> Void) -> Bool {
        switch key {
        case .previous, .previousGroup, .toStart:
            state.follows = false
            go(key)
            return true
        default: list.wish = nil
        }
        switch key {
        case .next:
            // Below the last there is only text.
            if !list.move(forward: true) { state.follows = true; toEnd() }
        case .nextGroup: _ = list.moveToUser(forward: true)
        case .open: actions.setOpen(true, in: list)
        case .close: actions.setOpen(false, in: list)
        case .press: if let spot = list.spot, let model = list.model(of: spot) { actions.press(spot.part, of: model) }
        case .leave:
            if let spot = list.spot, let model = list.model(of: spot), model.showsTokens {
                model.showsTokens = false
            } else {
                MessageEditor.focusChat()
            }
        case .toEnd: state.follows = true; toEnd()
        case .pageUp:
            state.follows = false
            return false
        default: return false
        }
        return true
    }
}

/// The first rows are on their way.
private struct EarlierRow: View {
    var body: some View {
        HStack(spacing: Spacing.standard) {
            ProgressView().controlSize(.mini).accessibilityHidden(true)
            Text(L10n.chatEarlier).textRole(.caption).foregroundStyle(.secondary)
        }
        .padding(.horizontal, Spacing.medium)
        .padding(.vertical, Spacing.small)
        .floatingGlass(.control, in: Capsule())
        .padding(Spacing.large)
        .accessibilityElement(children: .combine)
    }
}

private struct Conversation: View {
    let model: ChatModel
    let session: SessionHeader
    let rust: RustBridge

    var body: some View {
        let snapshot = model.snapshot
        if model.list.rows.isEmpty, snapshot.workingSince == nil {
            EmptyState(
                session.bot.map { L10n.chatEmptyBotTitle(bot: $0.name, project: session.project) } ?? L10n.chatEmptyTitle(project: session.project),
                symbol: session.bot?.symbol.name ?? "sparkle"
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            GrowingScroll(restart: model.list.turns, list: model.list, session: session.id, errand: nil, rust: rust, showsFiles: snapshot.canShowFiles, covered: model.finder.isOpen ? findBarRoom : 0) { actions in
                VStack(alignment: .leading, spacing: Spacing.large) {
                    if !model.list.rows.isEmpty { RowsView(list: model.list, actions: actions).equatable() }
                    ForEach(snapshot.approvals, id: \.key) { approval in
                        ApprovalCard(approval: approval, speaker: Speaker(approval.asker, in: session), isReady: model.canAnswer(approval)) {
                            rust.send(.decide(session: session.id, errand: approval.asker?.errand, approval: approval.id, decision: $0))
                        } see: {
                            rust.send(.seeApproval(session: session.id, errand: approval.asker?.errand, approval: approval.id, inView: $0))
                        }
                    }
                    ForEach(snapshot.inquiries, id: \.key) { inquiry in
                        QuestionCard(inquiry: inquiry, speaker: Speaker(inquiry.asker, in: session), session: session.id, state: model.state(of: inquiry), current: model.current(in: inquiry), turn: model.turn) {
                            model.own(at: $0, of: inquiry, in: session.id)
                        } onFocus: {
                            model.focus($0, $1, in: session.id)
                        } send: { rust.send($0) }
                    }
                    if let since = snapshot.workingSince, snapshot.approvals.isEmpty, snapshot.inquiries.isEmpty {
                        WorkingRow(since: since, progress: snapshot.progress, retry: snapshot.retry)
                    }
                }
                .padding(.horizontal, Spacing.section)
                .padding(.vertical, Spacing.large)
                .frame(maxWidth: columnWidth)
                .frame(maxWidth: .infinity)
            }
        }
    }
}

/// A row of the session's conversation, or of a bot's on an errand.
struct RowView: View, Equatable {
    let model: RowModel
    let actions: RowActions

    /// The functions do the same for a row as long as it is there.
    nonisolated static func == (a: RowView, b: RowView) -> Bool { a.model === b.model }

    var body: some View {
        switch model.row {
        case let .user(_, text, mentions, files, quotes, canRedo):
            HStack(alignment: .top, spacing: Spacing.small) {
                if canRedo {
                    IconButton(L10n.rewindBegin, symbol: "arrow.uturn.backward") {
                        press(.main)
                    }
                    .listStop(model.stop(.main))
                }
                VStack(alignment: .leading, spacing: Spacing.standard) {
                    if !files.isEmpty { AttachmentList(files: files, session: actions.session, row: model, show: actions.showsFiles ? { press(.file($0.path)) } : nil) }
                    if !text.isEmpty {
                        Text(marked(text, mentions).marking(model.find))
                            .textRole(.listRow)
                            .lineSpacing(Spacing.small)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                            .findAnchor(model.find, in: text)
                            .help(origins(mentions))
                    }
                    SentQuotes(quotes: quotes, model: model) { press(.quote($0)) }
                }
                .padding(.horizontal, Spacing.medium)
                .padding(.vertical, Spacing.standard)
                .background(Fill.hover, in: RoundedRectangle.rounded(Radius.floating))
                .focusRing(!canRedo && model.current != nil, in: RoundedRectangle.rounded(Radius.floating))
                .listStop(model.stop(.main))
                .findFrame(model.find, count: model.find.map { mark in model.texts.reduce(0) { $0 + findRanges(of: mark.text, in: $1).count } } ?? 0)
            }
            .padding(.leading, canRedo ? userInset - Sizing.iconButton - Spacing.small : userInset)
            .frame(maxWidth: .infinity, alignment: .trailing)
        case let .redone(_, canUndo):
            HStack(spacing: Spacing.medium) {
                note(L10n.rewindRedone, symbol: "arrow.uturn.backward")
                if canUndo {
                    Button(L10n.rewindUndoBegin) { press(.main) }.buttonStyle(.normal).listStop(model.stop(.main))
                }
            }
        case let .app(_, text, reason):
            RequestRow(title: reason.title, symbol: reason.symbol, help: reason.help, text: text, isOpen: model.showsRequest, stop: model.stop(.main)) { press(.main) }
        case let .notAsked(_, text):
            note(text, symbol: "xmark.circle")
        case let .noWorkers(_, text):
            note(text, symbol: "exclamationmark.triangle")
        case .compacted:
            note(L10n.contextCompacted, symbol: "arrow.down.right.and.arrow.up.left")
        case .unreadable:
            note(L10n.chatUnreadable, symbol: "questionmark.circle")
        case let .assistant(_, text, _):
            Markdown(source: text, row: model, find: model.find).equatable()
        case let .work(_, summary, hasFailed, isOpen, entries):
            WorkRow(summary: summary, hasFailed: hasFailed, entries: entries, isOpen: isOpen, model: model, press: press)
        case let .errand(_, errand):
            ErrandRow(errand: errand, model: model, press: press)
        case let .interrupted(_, by, canContinue):
            HStack(spacing: Spacing.medium) {
                note(by.title(inErrand: actions.errand != nil), symbol: by == .user ? "stop.circle" : "power")
                if canContinue {
                    Button(L10n.chatContinue) { press(.main) }.buttonStyle(.normal).listStop(model.stop(.main))
                }
            }
        case let .renewed(_, text, turns):
            RenewedRow(turns: turns, text: text, isOpen: model.showsRequest, stop: model.stop(.main)) { press(.main) }
        case let .failed(_, text, resetsAt, remedy, failure):
            let text = resetsAt.map { L10n.errandLimit(time: shortTime($0, in: .middleOfSentence)) } ?? text
            VStack(alignment: .leading, spacing: Spacing.standard) {
                Label(failure.title, systemImage: failure == .limit ? "gauge.with.dots.needle.100percent" : "exclamationmark.triangle.fill")
                    .textRole(.body, weight: .semibold)
                    .foregroundStyle(failure == .limit ? ColorRole.text : ColorRole.danger)
                if !text.isEmpty {
                    Text(text)
                        .codeText()
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let remedy {
                    Button(remedy.title) { press(.main) }.buttonStyle(.normal).listStop(model.stop(.main))
                }
            }
            .padding(Spacing.medium)
            .frame(maxWidth: .infinity, alignment: .leading)
            .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
        case let .remembered(_, text, file):
            HStack(alignment: .firstTextBaseline, spacing: Spacing.medium) {
                memory(L10n.chatRemembered, text: text, detail: file)
                Button(L10n.chatMemory) { press(.main) }
                    .buttonStyle(.normal)
                    .listStop(model.stop(.main))
            }
        case let .notRemembered(_, text, reason):
            memory(L10n.chatNotRemembered, text: text, detail: reason)
        case let .turnEnd(_, seconds, tokens, changes, hasAnswer):
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Spacing.medium) { turnEnd(seconds, tokens, changes, hasAnswer) }
                VStack(alignment: .leading, spacing: Spacing.standard) { turnEnd(seconds, tokens, changes, hasAnswer) }
            }
        }
    }

    @ViewBuilder
    private func turnEnd(_ seconds: UInt32, _ tokens: TokenCounts?, _ changes: ChangeCounts?, _ hasAnswer: Bool) -> some View {
        HStack(spacing: Spacing.small) {
            note(L10n.chatWorked(time: spokenDuration(Int(seconds))), symbol: "clock")
            if let tokens {
                Text(verbatim: "·")
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                    .accessibilityHidden(true)
                TokensButton(tokens: tokens, model: model) { press(.tokens) }
            }
            if hasAnswer {
                CopyButton(L10n.chatCopyAnswer, isDone: model.copied.part == .answer) { press(.answer) }
                    .listStop(model.stop(.answer))
            }
        }
        if let changes {
            Button { press(.main) } label: {
                HStack(spacing: Spacing.standard) {
                    Text(L10n.changesFiles(count: Int(changes.files)))
                    LineCounts(added: changes.added, removed: changes.removed)
                }
            }
            .buttonStyle(.normal)
            .listStop(model.stop(.main))
            .help(L10n.changesOfTurn)
        }
    }

    private func press(_ part: RowPart) { actions.press(part, of: model) }

    private func memory(_ title: String, text: String, detail: String?) -> some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            note(title, symbol: WorkKind.memory.symbol)
            Text(verbatim: text)
                .textRole(.body)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if let detail {
                Text(verbatim: detail)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func note(_ text: String, symbol: String) -> some View {
        Label(text, systemImage: symbol)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
    }
}

/// Tool calls in a row: a summary that opens to the calls. The one that runs shows either way.
private struct WorkRow: View {
    let summary: String
    let hasFailed: Bool
    let entries: [WorkEntry]
    let isOpen: Bool
    let model: RowModel
    let press: (RowPart) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            Button { press(.main) } label: {
                HStack(spacing: Spacing.standard) {
                    Image(systemName: "checklist")
                        .accessibilityHidden(true)
                    Text(summary)
                    if hasFailed { FailedMark() }
                    Image(systemName: "chevron.right")
                        .textRole(.caption, weight: .semibold)
                        .rotationEffect(.degrees(isOpen ? 90 : 0))
                        .accessibilityHidden(true)
                }
                .textRole(.body)
                .foregroundStyle(ColorRole.secondaryText)
                .contentShape(Rectangle())
            }
            .buttonStyle(.bare())
            .listStop(model.stop(.main))
            ForEach(entries.filter { isOpen || $0.status == .running }, id: \.id) { entry in
                VStack(alignment: .leading, spacing: Spacing.small) {
                    WorkEntryRow(entry: entry, isFull: isOpen)
                    if let result = entry.result {
                        WorkResultView(result: result, isFull: entry.full, stop: model.stop(.result(entry.id))) { press(.result(entry.id)) }
                            .padding(.leading, resultInset)
                    }
                }
            }
        }
        .animation(.fade, value: isOpen)
    }
}

private struct WorkEntryRow: View {
    let entry: WorkEntry
    let isFull: Bool

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
            mark
                .frame(width: Sizing.icon)
            Image(systemName: entry.kind.symbol)
                .foregroundStyle(ColorRole.secondaryText)
                .frame(width: Sizing.icon)
                .accessibilityHidden(true)
            Text(entry.name)
                .foregroundStyle(ColorRole.secondaryText)
                .fixedSize()
            Text(entry.detail)
                .codeText()
                .lineLimit(isFull ? nil : 1)
                .truncationMode(.middle)
                .textSelection(.enabled)
        }
        .textRole(.caption)
        .padding(.leading, Spacing.small)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var mark: some View {
        switch entry.status {
        case .running:
            ProgressView().controlSize(.mini).accessibilityLabel(L10n.chatEntryRunning)
        case .done:
            Image(systemName: "checkmark").foregroundStyle(ColorRole.secondaryText).accessibilityLabel(L10n.chatEntryDone)
        case .failed:
            FailedMark()
        }
    }
}

private struct FailedMark: View {
    var body: some View {
        Image(systemName: "xmark").foregroundStyle(ColorRole.danger).accessibilityLabel(L10n.chatEntryFailed)
    }
}

/// What came of a call: both ends of an output, or the change to a file.
struct WorkResultView: View {
    let result: WorkResult
    let isFull: Bool
    /// Of the button for more or less; without it there is none.
    var stop: ListStop?
    let toggle: () -> Void

    var body: some View {
        switch result {
        case let .text(start, hidden, omitted, end):
            framed {
                text(start)
                rest(hidden: hidden, omitted: omitted)
                text(end)
            }
        case let .patch(hunks, hidden, omitted):
            framed {
                ForEach(hunks.indices, id: \.self) { index in
                    if index > 0 { note("⋯") }
                    ForEach(hunks[index].lines.indices, id: \.self) { DiffLine(line: hunks[index].lines[$0]) }
                }
                rest(hidden: hidden, omitted: omitted)
            }
        case let .read(first, last, total):
            Text(total == 0 ? L10n.chatResultEmptyFile : L10n.chatResultRead(first: Int(first), last: Int(last), total: Int(total)))
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
        }
    }

    private func framed(@ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            content()
            if isFull { button(L10n.chatResultLess) }
        }
        .padding(.vertical, Spacing.small)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay { RoundedRectangle.rounded(Radius.row).stroke(Fill.border, lineWidth: 1) }
        .clipShape(RoundedRectangle.rounded(Radius.row))
    }

    @ViewBuilder
    private func text(_ text: String) -> some View {
        if !text.isEmpty {
            Text(text)
                .codeText()
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, Spacing.standard)
        }
    }

    @ViewBuilder
    private func rest(hidden: UInt32, omitted: UInt32) -> some View {
        if hidden > 0 {
            button(L10n.chatResultMore(count: Int(hidden)))
        } else if omitted > 0 {
            note(L10n.chatResultOmitted(count: Int(omitted)))
        }
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .padding(.horizontal, Spacing.standard)
            .padding(.vertical, Spacing.small)
    }

    @ViewBuilder
    private func button(_ title: String) -> some View {
        if let stop {
            Button(action: toggle) { note(title).frame(maxWidth: .infinity, alignment: .leading).background(Fill.hover).contentShape(Rectangle()) }
                .buttonStyle(.bare(radius: Radius.row, ring: .inside))
                .listStop(stop)
        }
    }
}

extension WorkKind {
    var symbol: String {
        switch self {
        case .command: "terminal"
        case .edit: "pencil"
        case .read: "doc.text"
        case .search: "magnifyingglass"
        case .memory: "brain"
        case .other: "wrench.and.screwdriver"
        case .unknown: "questionmark.circle"
        }
    }
}

private struct WorkingRow: View {
    let since: Double
    let progress: SessionProgress
    let retry: RetryItem?

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            working
            if progress == .agent, let retry {
                Label {
                    Text(verbatim: [L10n.chatRetries(time: shortTime(retry.at, in: .middleOfSentence)), retry.reason].filter { !$0.isEmpty }.joined(separator: " · "))
                        .fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: "arrow.clockwise").accessibilityHidden(true)
                }
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
            }
        }
    }

    private var working: some View {
        TimelineView(.periodic(from: Date(timeIntervalSince1970: since), by: 1)) { context in
            HStack(spacing: Spacing.standard) {
                ProgressView().controlSize(.mini).accessibilityHidden(true)
                let time = spokenDuration(max(Int(context.date.timeIntervalSince1970 - since), 0))
                Text(text(time))
                    .textRole(.caption)
                    .monospacedDigit()
                    .foregroundStyle(ColorRole.secondaryText)
            }
        }
    }
}

extension WorkingRow {
    private func text(_ time: String) -> String {
        switch progress {
        case .agent: L10n.chatWorking(time: time)
        case .preparing: L10n.chatPreparing(time: time)
        case .written(let process?): L10n.chatWrittenBy(process: String(process), time: time)
        case .written: L10n.chatWritten(time: time)
        case .rewinding: L10n.rewindRuns
        case .removing: L10n.removalRuns
        case .stopping, .stopIsLate: L10n.chatStopping
        case .workers: L10n.delegationWaits(time: time)
        case .subagents: L10n.chatSubagents(time: time)
        }
    }
}

/// What the agent asks to do, all of it, with the answers. No key allows it.
private struct ApprovalCard: View {
    let approval: ApprovalItem
    let speaker: Speaker
    /// It was in view for long enough that a press is about it.
    let isReady: Bool
    let decide: (Decision) -> Void
    let see: (Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: "exclamationmark.shield")
                    .foregroundStyle(ColorRole.warning)
                    .accessibilityHidden(true)
                Text(title)
                    .textRole(.listRow, weight: .semibold)
            }
            if let reason = approval.reason {
                Text(reason)
                    .textRole(.body)
                    .foregroundStyle(ColorRole.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
            // Wrapped and never cut: what is allowed is what is read.
            Text(approval.text)
                .codeText(.body)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Spacing.medium)
                .background(ColorRole.page, in: RoundedRectangle.rounded(Radius.row))
                .overlay { RoundedRectangle.rounded(Radius.row).stroke(Fill.border, lineWidth: 1) }
            if approval.kind == .unknown {
                Text(L10n.approvalNeedsUpdate)
                    .textRole(.body)
                    .foregroundStyle(ColorRole.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.approvalDeny) { decide(.deny) }
                    .buttonStyle(.normal)
                if approval.kind != .unknown {
                    Button(L10n.approvalAllow) { decide(.allow) }
                        .buttonStyle(.primary)
                }
                if approval.kind != .unknown, !approval.sessionScope.isEmpty {
                    Menu {
                        let scope = approval.sessionScope.joined(separator: ", ")
                        // A bot's process ends with its errand.
                        Button(approval.asker == nil ? L10n.approvalSession(scope: scope) : L10n.approvalErrand(scope: scope)) { decide(.allowForSession) }
                    } label: {
                        Image(systemName: "ellipsis")
                    }
                    .menuIndicator(.hidden)
                    .menuStyle(.normal)
                    .fixedSize()
                    .help(L10n.approvalMore)
                    .accessibilityLabel(L10n.approvalMore)
                }
            }
            .controlSize(.large)
            .disabled(!isReady)
            .onScrollVisibilityChange(threshold: answersInView, see)
            .onDisappear { see(false) }
        }
        .padding(Spacing.large)
        .surface(.card, in: RoundedRectangle.rounded(Radius.floating))
        .accessibilityElement(children: .contain)
    }

    private var title: String {
        switch speaker {
        case let .agent(name):
            switch approval.kind {
            case .command: L10n.approvalCommand(agent: name)
            case .edit: L10n.approvalEdit(agent: name)
            case .read: L10n.approvalRead(agent: name)
            case .search: L10n.approvalSearch(agent: name)
            case .memory: L10n.approvalMemory(agent: name)
            case .other: L10n.approvalOther(agent: name, tool: approval.tool)
            case .unknown: L10n.approvalUnknown(agent: name)
            }
        case let .bot(name):
            switch approval.kind {
            case .command: L10n.approvalBotCommand(bot: name)
            case .edit: L10n.approvalBotEdit(bot: name)
            case .read: L10n.approvalBotRead(bot: name)
            case .search: L10n.approvalBotSearch(bot: name)
            case .memory: L10n.approvalBotMemory(bot: name)
            case .other: L10n.approvalBotOther(bot: name, tool: approval.tool)
            case .unknown: L10n.approvalBotUnknown(bot: name)
            }
        case let .worker(name):
            switch approval.kind {
            case .command: L10n.approvalWorkerCommand(worker: name)
            case .edit: L10n.approvalWorkerEdit(worker: name)
            case .read: L10n.approvalWorkerRead(worker: name)
            case .search: L10n.approvalWorkerSearch(worker: name)
            case .memory: L10n.approvalWorkerMemory(worker: name)
            case .other: L10n.approvalWorkerOther(worker: name, tool: approval.tool)
            case .unknown: L10n.approvalWorkerUnknown(worker: name)
            }
        }
    }
}

/// Says that the session is archived or snoozed, or that it could be archived or watched.
private struct PutAwayNote: View {
    let session: SessionHeader
    let send: (Action) -> Void

    var body: some View {
        state
        switch session.worktreeNote {
        case let .cleared(at): note("arrow.triangle.branch", L10n.clearingDone(time: shortTime(at, in: .middleOfSentence))) {}
        case let .told(text): note("arrow.triangle.branch", text) {}
        case nil: EmptyView()
        }
    }

    @ViewBuilder
    private var state: some View {
        if session.archived {
            note("archivebox", L10n.attentionArchivedNote) {
                Button(L10n.attentionUnarchive) { send(.setArchived(session: session.id, on: false)) }
            }
        } else if let until = session.snoozedUntil {
            note("moon.zzz", L10n.attentionSnoozedUntil(time: shortTime(until, in: .middleOfSentence))) {
                Button(L10n.attentionSnoozeEnd) { send(.endSnooze(session: session.id)) }
            }
        } else if let pull = session.merged {
            note("arrow.triangle.merge", L10n.attentionMerged(number: String(pull))) {
                Button(session.archiveStops ? L10n.attentionArchiveStops : L10n.attentionMergedArchive) {
                    send(.setArchived(session: session.id, on: true))
                }
                IconButton(L10n.attentionMergedKeep, symbol: "xmark") { send(.keepSession(session: session.id, pull: pull)) }
            }
        } else if let pull = session.offersWatch {
            note("eye", L10n.watchOffer(number: String(pull))) {
                Button(L10n.watchOfferYes) { send(.setWatch(session: session.id, on: true)) }
                IconButton(L10n.watchOfferNo, symbol: "xmark") { send(.declineWatch(session: session.id)) }
            }
        }
    }

    private func note(_ symbol: String, _ text: String, @ViewBuilder actions: () -> some View) -> some View {
        NoteLine(symbol: symbol, text: text, actions: actions)
    }
}

/// A line over the message field: what is particular about the session, and what to do about it.
struct NoteLine<Actions: View>: View {
    let symbol: String
    let text: String
    @ViewBuilder let actions: Actions

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Spacing.standard) {
                words.frame(minWidth: noteMinWidth, idealWidth: noteMinWidth, maxWidth: .infinity, alignment: .leading)
                buttons
            }
            VStack(alignment: .trailing, spacing: Spacing.small) {
                words.frame(maxWidth: .infinity, alignment: .leading)
                HStack(spacing: Spacing.standard) { buttons }
            }
        }
        .textRole(.body)
        .foregroundStyle(ColorRole.secondaryText)
        .padding(.horizontal, Spacing.medium)
    }

    private var words: some View {
        HStack(spacing: Spacing.standard) {
            Image(systemName: symbol).accessibilityHidden(true)
            Text(text).lineLimit(3).fixedSize(horizontal: false, vertical: true)
        }
    }

    private var buttons: some View {
        actions.buttonStyle(.normal).fixedSize()
    }
}

private struct NotDoneNote: View {
    let connection: Connection

    var body: some View {
        if let text = connection.notDone {
            NoteLine(symbol: "exclamationmark.circle", text: text) {}
        }
    }
}

private struct UnsavedNote: View {
    let text: String

    var body: some View {
        NoteLine(symbol: "externaldrive.badge.exclamationmark", text: text) {}
    }
}

/// Gets the keys that are pressed while the keyboard is in the chat and no input method composes a text.
private struct ChoiceKeys: NSViewRepresentable {
    /// Returns whether it was for that.
    let press: (NSEvent) -> Bool

    final class Catcher: NSView {
        var press: (NSEvent) -> Bool = { _ in false }

        override func performKeyEquivalent(with event: NSEvent) -> Bool {
            if event.type == .keyDown, isInChat, !MessageEditor.isComposing, press(event) { return true }
            return super.performKeyEquivalent(with: event)
        }

        /// The chat is all that one host shows.
        private var isInChat: Bool {
            var chat: NSView = self
            while let parent = chat.superview, !(chat is any SnapshotReceiver) { chat = parent }
            return (window?.firstResponder as? NSView)?.isDescendant(of: chat) == true
        }
    }

    func makeNSView(context _: Context) -> Catcher { Catcher() }

    func updateNSView(_ view: Catcher, context _: Context) { view.press = press }
}

private struct Composer: View {
    @Bindable var model: ChatModel
    let session: SessionHeader
    let rust: RustBridge
    /// The field shows a text of an input method, which the draft is without.
    @State private var isComposing = false
    @State private var showsHeld = false

    var body: some View {
        let snapshot = model.snapshot
        VStack(spacing: Spacing.standard) {
            if rust.connection.isMissing {
                NoteLine(symbol: "bolt.horizontal", text: L10n.hostReconnecting) {
                    ProgressView().controlSize(.small).accessibilityHidden(true)
                }
            } else if rust.connection.silence != .none {
                NoteLine(symbol: "hourglass", text: L10n.hostSilent) {
                    if rust.connection.silence == .endless {
                        Button(L10n.hostSilentRestartAsk) { rust.send(.restartHost) }
                    } else {
                        ProgressView().controlSize(.small).accessibilityHidden(true)
                    }
                }
            }
            NotDoneNote(connection: rust.connection)
            if let unsaved = snapshot.unsaved {
                UnsavedNote(text: unsaved)
            }
            VStack(spacing: Spacing.standard) { notes }.needsHost(rust.connection)
            VStack(alignment: .leading, spacing: Spacing.medium) {
                if let redo = snapshot.redo {
                    RedoPanel(redo: redo, session: session.id, stops: session.stops) { rust.send($0) }
                        .readingSizes(onlyCode: true)
                } else {
                    if !snapshot.queue.isEmpty { queue }
                    if showsHeld, !snapshot.held.isEmpty {
                        HeldList(items: snapshot.held) { rust.send(.editQueued(session: session.id, id: $0.id)) }
                            .needsHost(rust.connection)
                    }
                    if snapshot.comments > 0 { comments }
                }
                if snapshot.redo?.undoes != true {
                    QuoteList(quotes: snapshot.quotes) { rust.send(.removeQuote(session: session.id, quote: $0.id)) }
                    ForEach(snapshot.missing, id: \.id) { item in
                        NoteLine(symbol: "exclamationmark.triangle", text: item.text) {
                            Button(L10n.attachLostClose) { rust.send(.stopBringing(session: session.id, id: item.id)) }
                        }
                    }
                    if !snapshot.attachments.isEmpty || !snapshot.coming.isEmpty {
                        AttachmentList(files: snapshot.attachments, coming: snapshot.coming, session: session.id, show: snapshot.canShowFiles ? {
                            rust.send(.showAttachment(session: session.id, path: $0.path))
                        } : nil) {
                            rust.send(.removeAttachment(session: session.id, path: $0.path))
                        } stop: {
                            rust.send(.stopBringing(session: session.id, id: $0.id))
                        }
                    }
                    HStack(alignment: .bottom, spacing: Spacing.standard) {
                        input
                        if snapshot.workingSince != nil, snapshot.redo == nil, !isBlank { sendMenu }
                        sendButton
                    }
                    bar.needsHost(rust.connection)
                }
            }
            .padding(Spacing.medium)
            .surface(.field, in: RoundedRectangle.rounded(Radius.floating))
            .overlay(alignment: .topLeading) {
                if !model.completions.items.isEmpty {
                    // Above the field: no height of its own, so it grows upward.
                    CompletionsView(completions: model.completions).frame(height: 0, alignment: .bottom).offset(y: -Spacing.standard)
                }
            }
        }
        .completes(model.completions, in: session.id, rust: rust)
        .padding(.horizontal, Spacing.section)
        .padding(.bottom, Spacing.large)
        .frame(maxWidth: columnWidth)
        .task(id: snapshot.held.isEmpty) {
            showsHeld = false
            guard !snapshot.held.isEmpty, (try? await Task.sleep(for: heldDelay)) != nil else { return }
            showsHeld = true
        }
    }

    /// What is particular about the session.
    @ViewBuilder
    private var notes: some View {
        let snapshot = model.snapshot
        let waiting = Waiting.shared.count
        if waiting > 0 {
            Button { rust.send(.nextWaiting) } label: {
                HStack(spacing: Spacing.standard) {
                    Text(L10n.chatNext)
                    Image(systemName: "arrow.right").accessibilityHidden(true)
                    Text(verbatim: Shortcut.nextWaiting.text).foregroundStyle(ColorRole.secondaryText)
                }
            }
            .buttonStyle(.normal)
            .help(L10n.chatNextTooltip(count: waiting))
        }
        PutAwayNote(session: session) { rust.send($0) }
        if let limit = session.limit { LimitNote(limit: limit, session: session.id) { rust.send($0) } }
        if snapshot.progress == .stopIsLate {
            NoteLine(symbol: "exclamationmark.octagon", text: L10n.chatStopLate) {
                Button(L10n.chatForceStop) { rust.send(.forceStop(session: session.id)) }
            }
        }
        if snapshot.asksToGoOn {
            NoteLine(symbol: "person.2", text: L10n.delegationAsks) {
                Button(L10n.delegationEnd) { rust.send(.stop(session: session.id)) }
                Button(L10n.delegationContinue) { rust.send(.continueRequest(session: session.id)) }
            }
        }
        if session.isLost, snapshot.redo == nil { LostNote(session: session.id) { rust.send($0) } }
        if let unfinished = snapshot.unfinished, snapshot.redo == nil {
            UnfinishedNote(unfinished: unfinished, session: session.id) { rust.send($0) }
        }
        if let reason = session.cannotGoOn {
            Caution(text: reason).frame(maxWidth: .infinity, alignment: .leading)
        } else if snapshot.redo == nil, let note = model.guarded?.note {
            sendNote(note)
        }
    }

    /// What sending does to what waits for the user.
    @ViewBuilder
    private func sendNote(_ note: SendNote) -> some View {
        let hears = model.snapshot.hearsWhileAsking
        switch note {
        case let .denies(count, others):
            NoteLine(symbol: "exclamationmark.shield", text: others == 0 ? L10n.chatSendDenies(count: Int(count)) : L10n.chatSendDeniesSome(count: Int(count), others: String(others))) {}
        case .answers:
            NoteLine(symbol: "questionmark.bubble", text: L10n.chatSendAnswers) {}
        case let .leavesApprovals(count):
            NoteLine(symbol: "exclamationmark.shield", text: hears ? L10n.chatSendLeaves(count: Int(count)) : L10n.chatSendLeavesLater(count: Int(count))) {
                let denies = model.guarded?.settled ?? []
                Button(L10n.chatSendDeny) { send(denying: denies) }.disabled(!canSend || denies.isEmpty)
            }
        case .leavesQuestions:
            NoteLine(symbol: "questionmark.bubble", text: hears ? L10n.chatSendLeavesQuestion : L10n.chatSendLeavesQuestionLater) {}
        case let .outOfView(count):
            NoteLine(symbol: "exclamationmark.shield", text: L10n.chatWaiting(count: Int(count))) {
                Button(L10n.chatWaitingShow) { model.showWaiting() }
            }
        }
    }

    private var sendingDenies: Bool {
        if model.snapshot.redo == nil, case .denies = model.guarded?.note { return true }
        return false
    }

    private var input: some View {
        MessageInput(text: $model.draft.text, mentions: $model.draft.mentions, label: placeholder, focus: model.snapshot.redo?.id ?? session.id, editor: model.editor, onSubmit: pressReturn, onSubmitLater: sendLater, onEditQueued: editLastQueued) {
            model.completions.typed = $0
        } onKey: {
            press($0)
        } onFiles: {
            rust.send(.attach(session: session.id, paths: $0))
        } onImage: {
            rust.send(.attachImage(session: session.id, data: $0.base64EncodedString()))
        } onComposing: {
            isComposing = $0
            rust.send(.compose(session: session.id, place: .message, on: $0))
        }

            .overlay(alignment: .topLeading) {
                if model.draft.text.isEmpty, !isComposing {
                    Text(placeholder)
                        .textRole(.listRow)
                        .foregroundStyle(ColorRole.secondaryText)
                        .lineLimit(1)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
            .readingSizes()
            .padding(.vertical, Spacing.small)
    }

    private func press(_ key: CompletionKey) -> Bool {
        if let isHandled = model.completions.press(key) { return isHandled }
        return switch key {
        case .cancel: leaveRedo()
        case .up: recall(earlier: true)
        case .down: recall(earlier: false)
        case .accept, .submit, .close: false
        }
    }

    /// What is written stays, before what comes.
    private func editLastQueued() -> Bool {
        guard model.completions.items.isEmpty, model.snapshot.redo == nil, rust.connection.isOpen, let last = model.snapshot.queue.last else { return false }
        rust.send(.editQueued(session: session.id, id: last.id))
        return true
    }

    /// ↑ and ↓ go through what the user said, from an empty message on.
    private func recall(earlier: Bool) -> Bool {
        guard model.draft.text.isEmpty || model.snapshot.isRecalled, model.editor.recalls(earlier: earlier) else { return false }
        rust.send(.recall(session: session.id, earlier: earlier))
        return true
    }

    /// Esc does what Cancel does. What was changed stays in the message.
    private func leaveRedo() -> Bool {
        guard let redo = model.snapshot.redo, redo.state != .runs else { return false }
        rust.send(.cancelRedo(session: session.id))
        return true
    }

    private var placeholder: String {
        if model.guarded?.returnAnswers == true { return L10n.chatPlaceholderAnswers(key: Shortcut.send.text) }
        let denies = model.guarded?.denies ?? []
        if model.snapshot.approvals.contains(where: { $0.asker == nil && denies.contains($0.id) }) { return L10n.chatPlaceholderApproval(key: Shortcut.sendLater.text) }
        if model.snapshot.inquiries.contains(where: { $0.asker == nil && denies.contains($0.id) }) { return L10n.chatPlaceholderQuestion(key: Shortcut.sendLater.text) }
        return model.snapshot.workingSince == nil ? L10n.chatPlaceholder : L10n.chatPlaceholderWorking(key: Shortcut.sendLater.text)
    }

    /// There is nothing to send.
    private var isBlank: Bool {
        (model.snapshot.comments == 0 || model.snapshot.redo != nil) && model.snapshot.quotes.isEmpty && model.snapshot.attachments.isEmpty && model.draft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// The comments on the changes that go with the message.
    private var comments: some View {
        HStack(spacing: Spacing.small) {
            Button { if model.snapshot.panels.beside != .changes { rust.send(.toggleChanges) } } label: {
                Label(L10n.changesComments(count: Int(model.snapshot.comments)), systemImage: "text.bubble")
            }
            .buttonStyle(.bare())
            IconButton(L10n.changesCommentsRemove, symbol: "xmark") { rust.send(.deleteComments(session: session.id)) }
        }
        .textRole(.caption)
        .padding(.leading, Spacing.standard)
        .background(Fill.hover, in: RoundedRectangle.rounded(Radius.row))
    }

    private var queue: some View {
        let denies = model.guarded?.settled ?? []
        return QueueList(items: model.snapshot.queue, state: model.snapshot.queueState, canSend: model.snapshot.canSendQueued, denies: !denies.isEmpty && model.snapshot.approvals.contains { $0.asker == nil && denies.contains($0.id) }) {
            rust.send(.sendQueued(session: session.id, id: $0.id, denies: denies))
        } edit: {
            rust.send(.editQueued(session: session.id, id: $0.id))
        } remove: {
            rust.send(.removeQueued(session: session.id, id: $0.id))
        } resume: {
            rust.send(.resumeQueue(session: session.id))
        }
    }

    private var sendMenu: some View {
        Menu {
            Button { send() } label: {
                Text(sendingDenies ? L10n.chatSendDeny : L10n.queueSendNow)
                Text(verbatim: Shortcut.send.text)
            }
            Button(action: sendLater) {
                Text(L10n.queueSendLater)
                Text(verbatim: Shortcut.sendLater.text)
            }
        } label: {
            Image(systemName: "chevron.down")
                .foregroundStyle(ColorRole.secondaryText)
                .frame(width: Sizing.iconButton, height: sendSide)
                .contentShape(Rectangle())
        }
        .menuStyle(.bare(ring: .around))
        .menuIndicator(.hidden)
        .fixedSize()
        .help(L10n.queueOptions)
        .accessibilityLabel(L10n.queueOptions)
    }

    private var canSend: Bool {
        rust.connection.isOpen && !isBlank && model.snapshot.takesMessage
    }

    /// Stops a working agent, unless there is text to send it.
    private var sendButton: some View {
        let redoes = model.snapshot.redo != nil
        let stop = isBlank && !redoes ? model.snapshot.stop : nil
        let stops = stop != nil
        let forces = stop == .force
        let isStopping = stop == .stopping
        let label = forces ? L10n.chatForceStop : isStopping ? L10n.chatStopping : stops ? L10n.chatStop : redoes ? L10n.rewindSend : sendingDenies ? L10n.chatSendDeny : L10n.chatSend
        return Button {
            if forces { rust.send(.forceStop(session: session.id)) } else if stops { rust.send(.stop(session: session.id)) } else { send() }
        } label: {
            Image(systemName: forces ? "xmark" : stops ? "stop.fill" : "arrow.up")
                .font(TextRole.body.font(.semibold))
                .foregroundStyle(ColorRole.page)
                .frame(width: sendSide, height: sendSide)
                .background(ColorRole.text, in: RoundedRectangle.rounded(Radius.row))
        }
        .buttonStyle(.bare(radius: Radius.row, ring: .around))
        .disabled(!rust.connection.isOpen || isStopping || !stops && !canSend)
        .opacity(!rust.connection.isOpen || isStopping || !stops && !canSend ? Sizing.disabledOpacity : 1)
        .help(stops ? Shortcut.stop.after(label) : label)
        .accessibilityLabel(label)
    }

    /// In a narrow chat the names of the place and the mode go, then what is about the agent gets a
    /// line of its own.
    private var bar: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Spacing.large) {
                workControls(named: true)
                Spacer(minLength: 0)
                contextLabel
                agentControls
            }
            HStack(spacing: Spacing.large) {
                workControls(named: false)
                Spacer(minLength: 0)
                contextLabel
                agentControls
            }
            VStack(alignment: .leading, spacing: Spacing.small) {
                HStack(spacing: Spacing.large) {
                    workControls(named: true)
                    contextLabel
                }
                HStack(spacing: Spacing.large) { agentControls }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .textRole(.caption)
        .foregroundStyle(ColorRole.secondaryText)
    }

    @ViewBuilder
    private func workControls(named: Bool) -> some View {
        IconButton(L10n.attachChoose, symbol: "paperclip") { rust.send(.chooseFiles(session: session.id)) }
        if session.canChoosePlace {
            Shortened { placeMenu(named: named) }
        } else if let branch = session.branch {
            Shortened {
                Label(branch, systemImage: "arrow.triangle.branch")
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .help(branch)
        }
        if !session.modes.isEmpty { modeMenu(named: named) }
        if let delegation = session.delegation { delegationMenu(delegation, named: named) }
    }

    @ViewBuilder
    private var contextLabel: some View {
        if let context = session.context { ContextLabel(context: context, agent: session.agent) }
    }

    @ViewBuilder
    private var agentControls: some View {
        if session.canChooseAgent {
            if session.bot != nil { AgentChip(agent: session.agent, bot: session.bot) }
            agentMenu
        } else {
            AgentChip(agent: session.agent, bot: session.bot)
        }
        if session.cannotGoOn == nil {
            modelMenu
            if !session.efforts.isEmpty { effortMenu }
        }
        if let usage = session.usage { UsageButton(usage: usage, agent: session.agent) { rust.send(.readUsage) } }
    }

    /// Where the session will work; it is settled when the session begins.
    private func placeMenu(named: Bool) -> some View {
        let inFolder = session.place == .folder
        return Menu {
            Toggle(isOn: Binding(get: { !inFolder }, set: { _ in rust.send(.setPlace(session: session.id, inFolder: false)) })) {
                Text(L10n.placeWorktree)
                Text(worktreeDetail)
            }
            Button(L10n.placeBranchChoose) { rust.send(.listBranches(session: session.id, query: "")) }
            Button(L10n.startMenu) { rust.send(.pickStart(session: session.id, kind: .pulls, query: "")) }
            Toggle(isOn: Binding(get: { inFolder }, set: { _ in rust.send(.setPlace(session: session.id, inFolder: true)) })) {
                Text(L10n.placeFolder)
                Text(L10n.placeFolderDetail)
            }
        } label: {
            Label(inFolder ? L10n.placeFolder : startName ?? L10n.placeWorktree, systemImage: inFolder ? "folder" : "arrow.triangle.branch")
                .labelStyle(OptionalTitle(isShown: named))
                .foregroundStyle(ColorRole.secondaryText)
                .lineLimit(1)
                .truncationMode(.middle)
        }
        .menuStyle(.bare())
        .fixedSize(horizontal: startName == nil || inFolder || !named, vertical: true)
        .help(inFolder ? L10n.placeTitle : startName ?? L10n.placeTitle)
        .popover(isPresented: listsBranches, arrowEdge: .top) {
            if let branches = model.snapshot.branches {
                BranchPanel(list: branches, session: session.id) { rust.send($0) }
            }
        }
    }

    private var startName: String? { session.startsAt.map { L10n.placeBranchFrom(branch: $0) } }

    private var worktreeDetail: String {
        if let start = session.startsAt { return L10n.placeWorktreeDetail(branch: start) }
        return session.latestMain.map { L10n.placeWorktreeLatest(branch: $0) } ?? L10n.placeWorktreeDetail(branch: session.branch ?? "")
    }

    private var listsBranches: Binding<Bool> {
        Binding { model.snapshot.branches != nil } set: { shown in
            if !shown { rust.send(.listBranches(session: session.id, query: nil)) }
        }
    }

    private func modeMenu(named: Bool) -> some View {
        Menu {
            ForEach(session.modes, id: \.self) { mode in
                Toggle(isOn: Binding(get: { session.mode == mode }, set: { _ in rust.send(.setMode(session: session.id, mode: mode)) })) {
                    Text(mode.title)
                    Text(mode.detail(in: session))
                }
            }
        } label: {
            Label(session.mode.title, systemImage: session.mode == .full ? "exclamationmark.shield" : "checkmark.shield")
                .labelStyle(OptionalTitle(isShown: named))
                .foregroundStyle(session.mode == .full ? ColorRole.warning : ColorRole.secondaryText)
        }
        .menuStyle(.bare())
        .fixedSize()
        .help(L10n.modeTitle)
    }

    private func delegationMenu(_ current: DelegationChoice, named: Bool) -> some View {
        Menu {
            Section(L10n.delegationTitle) {
                ForEach(DelegationChoice.all, id: \.self) { choice in
                    Toggle(isOn: Binding(get: { current == choice }, set: { _ in rust.send(.setDelegation(session: session.id, delegation: choice)) })) {
                        Text(choice.title)
                        Text(choice.detail)
                    }
                }
            }
            .disabled(!session.canChooseDelegation)
            if !session.canChooseDelegation { Text(L10n.delegationFixed) }
        } label: {
            Label(current.named, systemImage: "person.2")
                .labelStyle(OptionalTitle(isShown: named))
                .foregroundStyle(ColorRole.secondaryText)
        }
        .menuStyle(.bare())
        .fixedSize()
        .help(L10n.delegationTitle)
        .accessibilityLabel(L10n.delegationTitle)
        .accessibilityValue(current.title)
    }

    /// It is settled with the first message.
    private var agentMenu: some View {
        let current = model.snapshot.agents.first { $0.id == session.agentId }
        let needsSetup = current?.needsSetup ?? false
        let problem = current?.problem
        return Menu {
            Section(L10n.agentTitle) {
                ForEach(model.snapshot.agents, id: \.id) { agent in
                    Toggle(isOn: Binding(get: { agent.id == session.agentId }, set: { _ in rust.send(.setAgent(session: session.id, agent: agent.id)) })) {
                        Text(agent.name)
                        if let refusal = agent.refusal {
                            Text(refusal)
                        } else if agent.state != .usable {
                            Text(agent.stateText)
                        }
                    }
                    .disabled(agent.problem != nil)
                }
            }
            Divider()
            Button(L10n.agentSettings) { rust.send(.openSettings(agent: needsSetup ? session.agentId : nil)) }
        } label: {
            Label(session.agent, systemImage: problem == nil ? "sparkle" : "exclamationmark.triangle")
                .foregroundStyle(problem != nil ? ColorRole.warning : ColorRole.secondaryText)
        }
        .menuStyle(.bare())
        .fixedSize()
        .help(problem.map { L10n.agentStateNamed(agent: session.agent, state: $0) } ?? L10n.agentTitle)
        .accessibilityLabel(L10n.agentTitle)
        .accessibilityValue(problem.map { L10n.agentStateNamed(agent: session.agent, state: $0) } ?? session.agent)
    }

    private var modelMenu: some View {
        Menu {
            Picker(L10n.modelTitle, selection: Binding(get: { session.model }, set: { rust.send(.setModel(session: session.id, model: $0)) })) {
                Text(L10n.modelDefault).tag(String?.none)
                ForEach(session.models, id: \.id) { Text($0.name).tag(String?.some($0.id)) }
            }
            .pickerStyle(.inline)
        } label: {
            Text(session.modelName)
        }
        .menuStyle(.bare())
        .fixedSize()
        .help(L10n.modelTitle)
    }

    private var effortMenu: some View {
        Menu {
            Picker(L10n.effortTitle, selection: Binding(get: { session.effort }, set: { rust.send(.setEffort(session: session.id, effort: $0)) })) {
                Text(L10n.effortDefault).tag(String?.none)
                ForEach(session.efforts, id: \.id) { Text($0.name).tag(String?.some($0.id)) }
            }
            .pickerStyle(.inline)
        } label: {
            Text(session.efforts.first { $0.id == session.effort }?.name ?? L10n.effortDefault)
        }
        .menuStyle(.bare())
        .fixedSize()
        .background(MenuAnchor(place: model.effortPlace).accessibilityHidden(true))
        .help(Shortcut.chooseEffort.after(L10n.effortTitle))
    }

    private func sendLater() {
        guard canSend else { return }
        if model.snapshot.redo != nil { return send() }
        rust.send(.queue(session: session.id, text: model.draft.text, mentions: model.draft.mentions))
        model.draft = Draft()
    }

    /// Sends the message, or without one the answers to questions. Rust looks whether that is meant.
    private func pressReturn() {
        if !isBlank { return send() }
        // Held down, it may still be for what was sent before.
        if let event = NSApp.currentEvent, event.type == .keyDown, event.isARepeat { return }
        rust.send(.submitAnswers(session: session.id, of: nil))
    }

    /// Denies what the user was told, or `denying` if they chose that.
    private func send(denying: [String]? = nil) {
        guard canSend else { return }
        if let redo = model.snapshot.redo {
            // The text stays until it is sent: it may turn out that something else would change.
            rust.send(.redo(session: session.id, redo: redo.id, text: model.draft.text, mentions: model.draft.mentions))
            return
        }
        rust.send(.send(session: session.id, text: model.draft.text, mentions: model.draft.mentions, denies: denying ?? model.guarded?.denies ?? []))
        model.draft = Draft()
    }
}

extension DelegationChoice {
    static let all: [Self] = [.off, .auto, .always]

    var title: String {
        switch self {
        case .off: L10n.delegationOff
        case .auto: L10n.delegationAuto
        case .always: L10n.delegationAlways
        }
    }

    /// Says by itself what it is about.
    fileprivate var named: String {
        switch self {
        case .off: L10n.delegationNamedOff
        case .auto: L10n.delegationNamedAuto
        case .always: L10n.delegationNamedAlways
        }
    }

    fileprivate var detail: String {
        switch self {
        case .off: L10n.delegationOffDetail
        case .auto: L10n.delegationAutoDetail
        case .always: L10n.delegationAlwaysDetail
        }
    }
}

extension AgentMode {
    static let all: [Self] = [.ask, .acceptEdits, .auto, .full]

    var title: String {
        switch self {
        case .ask: L10n.modeAsk
        case .acceptEdits: L10n.modeEdits
        case .auto: L10n.modeAuto
        case .full: L10n.modeFull
        }
    }

    fileprivate func detail(in session: SessionHeader) -> String {
        switch self {
        case .ask: L10n.modeAskDetail
        case .acceptEdits:
            switch session.accepts {
            case .edits: L10n.modeEditsDetail
            case .editsInFolder: L10n.modeEditsFolderDetail
            case .sandboxed: L10n.modeEditsSandboxedDetail
            }
        case .auto: L10n.modeAutoDetail(agent: session.agent)
        case .full: L10n.modeFullDetail
        }
    }
}

/// Makes the chat for view `view` from a JSON `ChatSnapshot`; returns a +1 retained NSView, or
/// null if the snapshot cannot be read.
@_cdecl("redshift_ui_chat_view")
public func redshiftUIChatView(_ view: UInt64, _ json: UnsafePointer<UInt8>?, _ len: Int) -> UnsafeMutableRawPointer? {
    guard let snapshot = decode(ChatSnapshot.self, json, len) else { return nil }
    let rust = RustBridge(view: view)
    let host = SwiftScreenHost(rust: rust, model: ChatModel(snapshot, rust: rust), rebuildsOnAppearance: false, measures: false, apply: { model, json, len in
        guard let snapshot = decode(ChatSnapshot.self, json, len) else { return false }
        model.apply(snapshot)
        return true
    }, content: { ChatScreen(model: $0, rust: rust).accessibilityPreview(debugAccessibility) })
    return Unmanaged.passRetained(host as NSView).toOpaque()
}

/// Shows a JSON `GuardState` in the chat `host` is. Returns whether it could be read.
@_cdecl("redshift_ui_show_guard")
public func redshiftUIShowGuard(_ host: UnsafeMutableRawPointer?, _ json: UnsafePointer<UInt8>?, _ len: Int) -> Bool {
    guard let state = decode(GuardState.self, json, len), let chat = model(ChatModel.self, of: host) else { return false }
    chat.show(state)
    return true
}

/// Scrolls the chat `host` is to what waits for the user. The keyboard goes to a question, never to an approval.
@_cdecl("redshift_ui_show_waiting")
public func redshiftUIShowWaiting(_ host: UnsafeMutableRawPointer?) {
    model(ChatModel.self, of: host)?.showWaiting()
}

/// Takes the keyboard to the question that the keys are about in the chat `host` is.
@_cdecl("redshift_ui_show_question")
public func redshiftUIShowQuestion(_ host: UnsafeMutableRawPointer?) {
    model(ChatModel.self, of: host)?.showQuestion()
}

/// Opens the choices of how much the agent thinks in the chat `host` is.
@_cdecl("redshift_ui_choose_effort")
public func redshiftUIChooseEffort(_ host: UnsafeMutableRawPointer?) {
    model(ChatModel.self, of: host)?.chooseEffort()
}

/// Takes the keyboard to the message field, if there is one.
@_cdecl("redshift_ui_go_to_message")
public func redshiftUIGoToMessage() { MessageEditor.focusChat() }

/// Shows the writing of a JSON `Action.write` in the chat or the panel that `host` is. Returns
/// whether that is possible now. If the user `goesOn` there, the insertion point goes after what is new.
@_cdecl("redshift_ui_show_draft")
public func redshiftUIShowDraft(_ host: UnsafeMutableRawPointer?, _ json: UnsafePointer<UInt8>?, _ len: Int, _ goesOn: Bool) -> Bool {
    guard case let .write(session, writing) = decode(Action.self, json, len) else { return false }
    if let chat = model(ChatModel.self, of: host) { return chat.show(writing, in: session, goesOn: goesOn) }
    if let pull = model(PullModel.self, of: host) { return pull.show(writing, in: session, goesOn: goesOn) }
    return model(ChangesModel.self, of: host)?.show(writing, in: session, goesOn: goesOn) ?? false
}
