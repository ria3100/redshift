// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import RedshiftUIBridge
import SwiftUI

private let inset: CGFloat = 8
/// Programs draw for no less.
private let leastColumns: CGFloat = 2
private let cursorWidth: CGFloat = 2
/// New lines are read out once none came for this long, and no more than these.
private let readingPause: Duration = .milliseconds(400)
private let mostRead = 5
/// While a selection is dragged past the edge: how often the view scrolls, and by up to how many lines,
/// which is reached this far from the edge.
private let dragPause: TimeInterval = 0.08
private let mostDragged: CGFloat = 15
private let dragRamp: CGFloat = 50

/// What is around a terminal and changes with it.
@Observable
final class ShellState {
    fileprivate(set) var follows = true
    /// Why something that the user typed did not arrive. Empty if everything did.
    fileprivate(set) var notice = ""
    /// Where the link leads that a click would open. Empty if there is none.
    fileprivate(set) var address = ""
    @ObservationIgnored fileprivate weak var view: ShellView? { didSet { search.view = view } }
    let search = ShellSearch()

    func jump() { view?.jump() }
    func closeNotice() { view?.closeNotice() }
    /// Who typed in the shell shown before goes on in the next one.
    fileprivate var passesKeyboard = false
}

/// The search in a terminal and its history.
final class ShellSearch: Findable {
    let finder = Finder(label: L10n.terminalFindField)
    fileprivate weak var view: ShellView?

    init() {
        finder.searched = self
        finder.onFocus = { [weak self] in self?.view?.finding($0) }
    }

    func look(for text: String) { view?.find(text) }
    func go(forward: Bool) { view?.findBeside(forward) }
    func clear() { view?.find("") }
    func takeKeyboard() { view?.takeKeyboard() }

    /// As in `redshift_ui_find`.
    fileprivate func find(_ step: UInt8) {
        guard step > 0, finder.isOpen else { return finder.open() }
        finder.go(forward: step == 1)
    }

    fileprivate func apply(_ found: RedshiftShellFound) {
        let text = { (start: UnsafePointer<UInt8>?, length: Int) in
            String(decoding: UnsafeBufferPointer(start: start, count: length), as: UTF8.self)
        }
        guard finder.isOpen, text(found.text, found.length) == finder.text else { return }
        finder.show(FindCount(text: finder.text, at: found.number == 0 ? nil : Int(found.number), total: Int(found.total)))
        if found.is_moved || found.number == 0 { finder.announce(text(found.line, found.line_length)) }
    }
}

/// What the shell `shell` shows, with a way back to its end.
struct ShellPane: View {
    let shell: String
    let optionIsMeta: Bool
    /// The shell goes away while the user types there.
    let onLeave: () -> Void
    @State private var state = ShellState()

    var body: some View {
        ShellContent(shell: shell, optionIsMeta: optionIsMeta, onLeave: onLeave, state: state)
            .id(shell)
            .overlay(alignment: .topTrailing) {
                if state.search.finder.isOpen { FindBar(finder: state.search.finder).transition(.opacity) }
            }
            .animation(.fade, value: state.search.finder.isOpen)
            .onChange(of: shell) { state.search.finder.end() }
            .overlay(alignment: .bottomTrailing) {
                VStack(alignment: .trailing, spacing: Spacing.standard) {
                    if !state.follows {
                        IconButton(L10n.operationOutputJump, symbol: "arrow.down", size: .toolbar) { state.jump() }
                            .floatingGlass(.control, in: Circle())
                    }
                    if !state.notice.isEmpty {
                        NoteLine(symbol: "exclamationmark.triangle", text: state.notice) {
                            IconButton(L10n.terminalLostClose, symbol: "xmark") { state.closeNotice() }
                        }
                        .padding(.vertical, Spacing.small)
                        .floatingGlass(.reading, in: RoundedRectangle(cornerRadius: Radius.floating))
                    }
                }
                .padding(Spacing.large)
            }
            .overlay(alignment: .bottomLeading) {
                if !state.address.isEmpty {
                    // The start says whose page it is.
                    Text(state.address)
                        .foregroundStyle(ColorRole.text)
                        .textRole(.caption)
                        .lineLimit(2)
                        .truncationMode(.tail)
                        .padding(.horizontal, Spacing.standard)
                        .padding(.vertical, Spacing.small)
                        .floatingGlass(.reading, in: RoundedRectangle(cornerRadius: Radius.floating))
                        .padding(Spacing.standard)
                        .allowsHitTesting(false)
                }
            }
    }
}

private struct ShellContent: NSViewRepresentable {
    let shell: String
    let optionIsMeta: Bool
    let onLeave: () -> Void
    let state: ShellState

    func makeNSView(context: Context) -> ShellView { ShellView(shell: shell, state: state) }
    func updateNSView(_ view: ShellView, context: Context) {
        view.optionIsMeta = optionIsMeta
        view.textSize = context.environment.textSizes.codeSize()
        view.onLeave = onLeave
    }
    static func dismantleNSView(_ view: ShellView, coordinator: ()) { view.close() }
}

/// Rust has the terminal and says what is to be drawn, each time the display is ready for it. The
/// scroll view is as high as all lines; only those that can be seen are there.
final class ShellView: NSScrollView {
    private let state: ShellState
    private let surface: ShellSurface
    private let page = ShellPage()
    private var id: UInt64 = 0
    private var link: CADisplayLink?
    private var isChanging = false
    /// The last move of the mouse while it selects, and what scrolls while it is past the edge.
    private var dragged: NSEvent?
    private var dragging: Timer?
    fileprivate var onLeave: () -> Void = {}
    /// Lines of the history and of the screen, the first that is seen, and how many are.
    private var place: (total: UInt64, first: UInt64, seen: UInt64) = (0, 0, 0)
    private var columns = 0
    fileprivate var textSize = TextRole.caption.size { didSet { if textSize != oldValue { restyle() } } }
    var optionIsMeta: Bool {
        get { surface.optionIsMeta }
        set { surface.optionIsMeta = newValue }
    }

    init(shell: String, state: ShellState) {
        self.state = state
        surface = ShellSurface()
        super.init(frame: .zero)
        drawsBackground = false
        hasVerticalScroller = true
        hasHorizontalScroller = true
        autohidesScrollers = true
        // The window hides the title bar, and would move the content for it.
        automaticallyAdjustsContentInsets = false
        horizontalScrollElasticity = .none
        page.addSubview(surface)
        documentView = page
        if state.view?.hasKeyboard == true { state.passesKeyboard = true }
        state.view = self
        contentView.postsBoundsChangedNotifications = true
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: contentView)
        NSWorkspace.shared.notificationCenter.addObserver(
            self, selector: #selector(restyle), name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil
        )
        surface.onFocus = { [weak self] hasFocus in
            guard let self else { return }
            if hasFocus { sendFit() }
            redshift_shell_focus(id, hasFocus)
        }
        surface.onKey = { [weak self] in
            guard let self else { return false }
            return done(redshift_shell_key(id, Unmanaged.passUnretained($0).toOpaque(), optionIsMeta))
        }
        surface.onKeyEquivalent = { [weak self] in
            guard let self else { return false }
            return done(redshift_shell_key_equivalent(id, Unmanaged.passUnretained($0).toOpaque()))
        }
        surface.onMouse = { [weak self] in
            guard let self else { return false }
            let isTaken = tell($0)
            if $0.type != .mouseMoved { drag($0.type == .leftMouseDragged && !isTaken ? $0 : nil) }
            return isTaken
        }
        surface.onHover = { [weak self] in self?.showLink() }
        surface.hasSelection = { [weak self] in self.map { redshift_shell_has_selection($0.id) } ?? false }
        surface.follows = { [weak self] in self?.state.follows ?? true }
        surface.onEdit = { [weak self] edit in
            guard let self else { return }
            switch edit {
            case .copy: redshift_shell_copy(id)
            case .quote:
                redshift_shell_quote(id)
                // The user goes on writing there.
                MessageEditor.focusChat()
            case .selectAll: redshift_shell_select_all(id)
            case .jump: jump()
            }
            changed()
        }
        surface.onText = { [weak self] text, isPasted in
            guard let self else { return }
            var text = text
            _ = done(text.withUTF8 { redshift_shell_text(id, $0.baseAddress, $0.count, isPasted) })
        }
        surface.onCompose = { [weak self] isComposing in
            guard let self else { return }
            redshift_shell_compose(id, isComposing)
            // The word is at the cursor.
            if isComposing, !state.follows { jump() }
        }
        let link = displayLink(target: self, selector: #selector(tick))
        link.isPaused = true
        link.add(to: .main, forMode: .common)
        self.link = link
        id = Array(shell.utf8).withUnsafeBufferPointer {
            redshift_shell_open($0.baseAddress, $0.count, Unmanaged.passUnretained(self).toOpaque())
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    isolated deinit { close() }

    func close() {
        // It keeps this view.
        link?.invalidate()
        link = nil
        drag(nil)
        if id != 0 { redshift_shell_close(id) }
        id = 0
    }

    private var hasKeyboard: Bool { window?.firstResponder === surface }
    fileprivate func takeKeyboard() { window?.makeFirstResponder(surface) }

    /// There is something new.
    fileprivate func changed() { link?.isPaused = false }

    @objc private func tick() {
        if refresh() == 0 { link?.isPaused = true }
    }

    private var isAtEnd: Bool { contentView.bounds.maxY >= page.frame.height - 1 }

    /// What `body` moves was not moved by the user. It can lay the view out, and so be called within
    /// itself.
    private func change(_ body: () -> Void) {
        let wasChanging = isChanging
        isChanging = true
        defer { isChanging = wasChanging }
        body()
    }

    // MARK: Input

    /// Does what Rust says about a key. Returns whether it was for the shell.
    private func done(_ key: RedshiftShellKey) -> Bool {
        let page = contentView.bounds.height - surface.font.cell.height
        // There can be a notice.
        changed()
        switch key {
        case .other: return false
        case .nothing: break
        case .typed: if !state.follows { jump() }
        case .pageUp: scroll(to: contentView.bounds.minY - page)
        case .pageDown: scroll(to: contentView.bounds.minY + page)
        case .start: scroll(to: 0)
        case .end: jump()
        case .discard: surface.discard()
        }
        return true
    }

    /// Shows where a click with Command would lead.
    private func showLink() {
        var (link, spans, address) = (RedshiftShellLink(), [RedshiftShellSpan](), "")
        if id != 0, let window, window.isKeyWindow, NSEvent.modifierFlags.contains(.command) {
            let point = surface.convert(window.mouseLocationOutsideOfEventStream, from: nil)
            let at = surface.cell(at: point)
            if surface.bounds.contains(point), redshift_shell_link(id, Float(at.x), Float(at.y), &link) {
                spans = Array(UnsafeBufferPointer(start: link.spans, count: link.span_count))
                address = String(decoding: UnsafeBufferPointer(start: link.address, count: link.length), as: UTF8.self)
            }
        }
        if state.address != address { state.address = address }
        surface.link = spans.map { ShellSurface.Span(row: Int($0.row), cells: Int($0.first)..<Int($0.end)) }
    }

    private func tell(_ event: NSEvent) -> Bool {
        let at = surface.cell(at: event)
        // Something can be selected now, or not any more.
        changed()
        return redshift_shell_mouse(id, Unmanaged.passUnretained(event).toOpaque(), Float(at.x), Float(at.y))
    }

    /// Goes on scrolling while the mouse is held past the edge.
    private func drag(_ event: NSEvent?) {
        dragged = event
        guard let event, lines(past: event) != 0 else {
            dragging?.invalidate()
            dragging = nil
            return
        }
        guard dragging == nil else { return }
        let timer = Timer(timeInterval: dragPause, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.dragOn() }
        }
        RunLoop.main.add(timer, forMode: .common)
        dragging = timer
    }

    private func dragOn() {
        guard let dragged else { return }
        scroll(to: contentView.bounds.minY + lines(past: dragged) * surface.font.cell.height)
        _ = tell(dragged)
    }

    private func lines(past event: NSEvent) -> CGFloat {
        let (y, height) = (surface.convert(event.locationInWindow, from: nil).y, surface.bounds.height)
        let past = y < 0 ? y : max(y - height, 0)
        guard past != 0 else { return 0 }
        let part = min(max(past / dragRamp, -1), 1)
        return (past < 0 ? -1 : 1) + (part * (mostDragged - 1)).rounded()
    }

    /// The view moves by exactly what it is told. The scroll view itself leaves out some of it, and
    /// then stops before the end, where the program would not get the mouse.
    override func scrollWheel(with event: NSEvent) {
        let (at, line) = (surface.cell(at: event), surface.font.cell.height)
        let isTaken = redshift_shell_wheel(id, Unmanaged.passUnretained(event).toOpaque(), Float(at.x), Float(at.y), line)
        // Arrows are typed.
        if isTaken { return changed() }
        var (x, y) = (event.scrollingDeltaX, event.scrollingDeltaY)
        if !event.hasPreciseScrollingDeltas {
            // With Shift, a wheel with notches turns sideways.
            if y == 0, event.modifierFlags.contains(.shift) { (x, y) = (0, x) }
            (x, y) = (x * line, y * line)
        }
        // A finger never goes quite straight.
        if abs(x) > abs(y) { y = 0 } else { x = 0 }
        guard x != 0 || y != 0 else { return }
        scroll(to: CGPoint(x: contentView.bounds.minX - x, y: contentView.bounds.minY - y))
        flashScrollers()
    }

    private func scroll(to y: CGFloat) { scroll(to: CGPoint(x: contentView.bounds.minX, y: y)) }

    private func scroll(to origin: CGPoint) {
        let wanted = backingAlignedRect(CGRect(origin: origin, size: contentView.bounds.size), options: .alignAllEdgesNearest)
        contentView.scroll(to: contentView.constrainBoundsRect(wanted).origin)
        reflectScrolledClipView(contentView)
    }

    // MARK: Size and colors

    override func tile() {
        // The clip view moves in this, which is not the user.
        change {
            super.tile()
            arrange()
        }
        if !state.follows, isAtEnd { jump() }
        sendFit()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        restyle()
        guard window != nil else { return }
        let isAwaited = redshift_shell_takes_keyboard(id)
        if isAwaited || state.passesKeyboard { takeKeyboard() }
        state.passesKeyboard = false
    }

    override func viewWillMove(toWindow new: NSWindow?) {
        super.viewWillMove(toWindow: new)
        guard new == nil, hasKeyboard else { return }
        state.passesKeyboard = true
        onLeave()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        restyle()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        restyle()
    }

    override func viewDidUnhide() {
        super.viewDidUnhide()
        sendFit()
    }

    @objc private func restyle() {
        guard let window else { return }
        // Also if the size cannot be sent now: how lines look was made for the font before.
        if surface.setFont(size: textSize, scale: window.backingScaleFactor), id != 0 { redshift_shell_draw_anew(id) }
        verticalLineScroll = surface.font.cell.height
        sendFit()
        arrange()
        changed()
    }

    private func sendFit() {
        guard id != 0, let window, !isHiddenOrHasHiddenAncestor else { return }
        let cell = surface.font.cell
        let area = contentView.bounds.insetBy(dx: inset, dy: inset)
        guard area.width >= cell.width * leastColumns, area.height >= cell.height else { return }
        var fit = RedshiftShellFit()
        fit.columns = UInt16(clamping: Int(area.width / cell.width))
        fit.rows = UInt16(clamping: Int(area.height / cell.height))
        fit.cell_width = UInt32(cell.width * window.backingScaleFactor)
        fit.cell_height = UInt32(cell.height * window.backingScaleFactor)
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        fit.is_dark = isDark
        let contrast = Fill.increasedContrastOverride ?? NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast
        fit.is_strong = contrast
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let page = NSColor.windowBackgroundColor
            let colors = [solid(.labelColor, on: page), page] + TerminalColors.named(isDark: isDark, increasedContrast: contrast)
            withUnsafeMutableBytes(of: &fit.colors) { bytes in
                for (index, color) in colors.enumerated() {
                    let color = color.usingColorSpace(.sRGB) ?? .gray
                    for (part, value) in [color.redComponent, color.greenComponent, color.blueComponent].enumerated() {
                        bytes[index * 3 + part] = UInt8((min(max(value, 0), 1) * 255).rounded())
                    }
                }
            }
        }
        redshift_shell_fit(id, &fit)
        changed()
    }

    /// Programs know only colors without transparency.
    private func solid(_ color: NSColor, on page: NSColor) -> NSColor {
        guard let color = color.usingColorSpace(.sRGB) else { return color }
        return page.usingColorSpace(.sRGB)?.blended(withFraction: color.alphaComponent, of: color.withAlphaComponent(1)) ?? color
    }

    // MARK: Drawing

    /// Draws what is new. Returns what Rust says of that.
    @discardableResult
    private func refresh() -> UInt8 {
        guard id != 0 else { return 0 }
        var frame = RedshiftShellFrame()
        let next = redshift_shell_frame(id, &frame)
        show(notice: String(decoding: UnsafeBufferPointer(start: frame.notice, count: frame.notice_length), as: UTF8.self))
        guard next == 1 else { return next }
        place = (frame.total, frame.first, frame.seen)
        columns = Int(frame.columns)
        surface.take(frame)
        var found = RedshiftShellFound()
        if redshift_shell_found(id, &found) {
            let follows = place.first + place.seen >= place.total
            if found.is_moved, state.follows != follows { state.follows = follows }
            state.search.apply(found)
        }
        arrange()
        // Another line can be under the mouse.
        if !state.address.isEmpty { showLink() }
        return next
    }

    private func show(notice: String) {
        guard state.notice != notice else { return }
        state.notice = notice
        guard !notice.isEmpty else { return }
        NSAccessibility.post(element: surface, notification: .announcementRequested, userInfo: [
            .announcement: notice, .priority: NSAccessibilityPriorityLevel.high.rawValue,
        ])
    }

    fileprivate func closeNotice() {
        redshift_shell_close_notice(id)
        changed()
    }

    /// Lays the lines out, and has the ones that Rust names be seen.
    private func arrange() {
        let cell = surface.font.cell
        let seen = contentView.bounds.size
        let isWider = CGFloat(columns) * cell.width + 2 * inset > seen.width
        let high = 2 * inset + CGFloat(place.total) * cell.height
        // The first line of the screen is at the top, unless not all of it fits.
        let end = CGFloat(place.total - min(place.seen, place.total)) * cell.height + seen.height
        change {
            page.setFrameSize(CGSize(width: isWider ? CGFloat(columns) * cell.width + 2 * inset : seen.width, height: max(high, end)))
            var origin = contentView.bounds.origin
            if state.follows {
                origin.y = page.frame.height - seen.height
            } else {
                let beyond = (origin.y / cell.height).truncatingRemainder(dividingBy: 1) * cell.height
                let first = CGFloat(place.first) * cell.height
                // Rust moved it, as lines at the start are gone.
                if abs(origin.y - first) >= cell.height { origin.y = first + max(beyond, 0) }
            }
            if origin != contentView.bounds.origin {
                contentView.scroll(to: contentView.constrainBoundsRect(CGRect(origin: origin, size: seen)).origin)
                reflectScrolledClipView(contentView)
            }
            placeSurface()
        }
    }

    private func placeSurface() {
        let seen = contentView.bounds
        surface.frame = seen
        surface.top = inset + CGFloat(place.first) * surface.font.cell.height - seen.minY
        surface.left = inset - seen.minX
    }

    @objc private func scrolled() {
        guard !isChanging, id != 0 else { return }
        let seen = contentView.bounds
        let isAtEnd = isAtEnd
        if state.follows != isAtEnd { state.follows = isAtEnd }
        if isAtEnd {
            redshift_shell_scroll_to_end(id)
        } else {
            redshift_shell_scroll(id, UInt64(max(seen.minY / surface.font.cell.height, 0)))
        }
        if refresh() != 1 { placeSurface() }
        changed()
    }

    fileprivate func find(_ text: String) {
        var text = text
        text.withUTF8 { redshift_shell_find(id, $0.baseAddress, $0.count) }
        changed()
    }

    fileprivate func findBeside(_ forward: Bool) { redshift_shell_find_beside(id, forward) }
    fileprivate func finding(_ isFinding: Bool) { redshift_shell_finding(id, isFinding) }
    fileprivate func find(_ step: UInt8) { state.search.find(step) }

    func jump() {
        guard id != 0 else { return }
        state.follows = true
        redshift_shell_scroll_to_end(id)
        if refresh() != 1 { arrange() }
        changed()
    }
}

/// As high as all lines.
private final class ShellPage: NSView {
    override var isFlipped: Bool { true }
}

/// What the menus do to a terminal besides pasting.
private enum ShellEdit { case copy, quote, selectAll, jump }

/// The part that can be seen.
final class ShellSurface: NSView, NSMenuItemValidation {
    fileprivate private(set) var font = ShellFont(size: TextRole.caption.size, scale: 2)
    private var size = TextRole.caption.size
    private var scale: CGFloat = 2
    /// Where the first line that is seen is.
    fileprivate var top: CGFloat = 0 { didSet { if top != oldValue { needsDisplay = true } } }
    fileprivate var left: CGFloat = 0 { didSet { if left != oldValue { needsDisplay = true } } }
    fileprivate var onFocus: (Bool) -> Void = { _ in }
    fileprivate var onKey: (NSEvent) -> Bool = { _ in false }
    fileprivate var onKeyEquivalent: (NSEvent) -> Bool = { _ in false }
    fileprivate var onText: (_ text: String, _ isPasted: Bool) -> Void = { _, _ in }
    fileprivate var onCompose: (Bool) -> Void = { _ in }
    /// The word that an input method makes, and is not entered yet.
    private var composed: ShellWord? {
        didSet {
            needsDisplay = true
            if (composed == nil) != (oldValue == nil) { onCompose(composed != nil) }
        }
    }
    /// What the input method makes of the key that it has now.
    private var made: (texts: [String], isLeft: Bool)?
    fileprivate var optionIsMeta = false
    /// A key that is held and is no part of a word.
    private var plainKey: UInt16?
    private var columns = 0
    fileprivate var onMouse: (NSEvent) -> Bool = { _ in false }
    fileprivate var onHover: () -> Void = {}
    struct Span: Equatable {
        let row: Int
        let cells: Range<Int>
    }
    /// What a click with Command would open.
    fileprivate var link: [Span] = [] {
        didSet {
            guard link != oldValue else { return }
            for span in link + oldValue { setNeedsDisplay(rect(of: span.row)) }
            window?.invalidateCursorRects(for: self)
        }
    }
    fileprivate var onEdit: (ShellEdit) -> Void = { _ in }
    fileprivate var hasSelection: () -> Bool = { false }
    /// The end is seen.
    fileprivate var follows: () -> Bool = { true }
    /// As `onFocus` was told last.
    private var hasFocus = false
    /// Where moves of the mouse are told.
    private var moves: NSTrackingArea?

    private struct Key: Hashable {
        let one: UInt64
        let two: UInt64
    }

    private struct Row: Equatable {
        let key: Key
        let y: Int
        /// Cells.
        let selected: Range<Int>
        let found: [Found]
    }

    /// Cells with the text that the user looks for.
    private struct Found: Equatable {
        let cells: Range<Int>
        let isCurrent: Bool
    }

    private struct Cursor: Equatable {
        var x = 0
        var y = 0
        var shape: UInt8 = 0
        var color: UInt32 = 0
        var text: UInt32 = 0
    }

    private var rows: [Row] = []
    private var looks: [Key: ShellRowLook] = [:]
    private var cursor = Cursor()
    /// If a program chose one.
    private var ownBackground: UInt32 = 0
    private var seen = 0
    private var unread: [Key] = []
    private var reading: Task<Void, Never>?

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        // Rows beyond the edges are drawn only for the part that is seen.
        clipsToBounds = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }

    /// Returns whether it is another.
    fileprivate func setFont(size: CGFloat, scale: CGFloat) -> Bool {
        guard size != self.size || scale != self.scale else { return false }
        (self.size, self.scale) = (size, scale)
        font = ShellFont(size: size, scale: scale)
        needsDisplay = true
        return true
    }

    fileprivate func take(_ frame: RedshiftShellFrame) {
        let cells = UnsafeBufferPointer(start: frame.cells, count: frame.cell_count)
        let text = UnsafeBufferPointer(start: frame.text, count: frame.text_length)
        let before = Dictionary(rows.map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
        let found = Dictionary(grouping: UnsafeBufferPointer(start: frame.found, count: frame.found_count)) { Int($0.row) }
        var new: [Key: ShellRowLook] = [:]
        rows = UnsafeBufferPointer(start: frame.rows, count: frame.row_count).map { row in
            let key = Key(one: row.id.0, two: row.id.1)
            if row.is_new {
                let own = UnsafeBufferPointer(rebasing: cells[Int(row.first)..<Int(row.first + row.count)])
                new[key] = ShellRowLook(own, text: text, font: font)
                if row.count > 0 { note(key) }
            } else {
                new[key] = looks[key] ?? ShellRowLook()
            }
            let selected = Int(row.selected.0)..<max(Int(row.selected.0), Int(row.selected.1))
            let now = Row(key: key, y: Int(row.y), selected: selected, found: (found[Int(row.y)] ?? []).map {
                Found(cells: Int($0.first)..<max(Int($0.first), Int($0.end)), isCurrent: $0.is_current)
            })
            if row.is_new || before[key] != now { setNeedsDisplay(rect(of: now.y)) }
            return now
        }
        looks = new
        seen = Int(frame.seen)
        columns = Int(frame.columns)
        let now = Cursor(x: Int(frame.cursor_x), y: Int(frame.cursor_y), shape: frame.cursor_shape, color: frame.cursor_color, text: frame.cursor_text)
        if now != cursor {
            setNeedsDisplay(rect(of: cursor.y))
            setNeedsDisplay(rect(of: now.y))
            cursor = now
            if composed != nil {
                needsDisplay = true
                inputContext?.invalidateCharacterCoordinates()
            }
        }
        if frame.is_all_new || ownBackground != frame.background || before.count != rows.count { needsDisplay = true }
        ownBackground = frame.background
        if isFocused { NSAccessibility.post(element: self, notification: .valueChanged) }
    }

    private func rect(of row: Int) -> CGRect {
        CGRect(x: 0, y: top + CGFloat(row) * font.cell.height, width: bounds.width, height: font.cell.height)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.clear(dirtyRect)
        if ownBackground != 0 {
            context.setFillColor(CGColor.of(argb: ownBackground))
            context.fill(dirtyRect)
        }
        for row in rows {
            let rect = rect(of: row.y)
            guard rect.intersects(dirtyRect), let look = looks[row.key] else { continue }
            context.saveGState()
            context.translateBy(x: left, y: rect.minY)
            look.draw(in: context, font: font)
            for found in row.found {
                if found.isCurrent {
                    draw(found.cells, of: look, on: .orange, text: .black, in: context)
                } else {
                    let text = ownBackground == 0 ? NSColor.labelColor : .readable(on: ownBackground)
                    draw(found.cells, of: look, on: .systemYellow.withAlphaComponent(FindMark.otherFill), text: text, in: context)
                }
            }
            if !row.selected.isEmpty { drawSelection(row.selected, of: look, in: context) }
            for span in link where span.row == row.y {
                context.setFillColor(NSColor.linkColor.cgColor)
                context.fill(CGRect(
                    x: CGFloat(span.cells.lowerBound) * font.cell.width, y: font.cell.height - 1,
                    width: CGFloat(span.cells.count) * font.cell.width, height: 1
                ))
            }
            if cursor.shape != 0, cursor.y == row.y, composed == nil { drawCursor(on: look, in: context) }
            context.restoreGState()
        }
        if let composed { draw(composed, in: context) }
    }

    /// In the colors of selected text, as programs choose theirs without knowing these.
    private func drawSelection(_ selected: Range<Int>, of look: ShellRowLook, in context: CGContext) {
        let (back, text): (NSColor, NSColor) = isFocused
            ? (.selectedTextBackgroundColor, .selectedTextColor)
            : (.unemphasizedSelectedTextBackgroundColor, .unemphasizedSelectedTextColor)
        draw(selected, of: look, on: back, text: text, in: context)
    }

    private func draw(_ selected: Range<Int>, of look: ShellRowLook, on back: NSColor, text: NSColor, in context: CGContext) {
        // A wide character is selected as a whole.
        let isWide = { (x: Int) in look.texts.contains { $0.isWide && $0.x == x } }
        let start = selected.lowerBound - (isWide(selected.lowerBound - 1) ? 1 : 0)
        let end = selected.upperBound + (isWide(selected.upperBound - 1) ? 1 : 0)
        let area = CGRect(x: CGFloat(start) * font.cell.width, y: 0, width: CGFloat(end - start) * font.cell.width, height: font.cell.height)
        context.saveGState()
        context.clip(to: area)
        context.clear(area)
        if ownBackground != 0 {
            context.setFillColor(CGColor.of(argb: ownBackground))
            context.fill(area)
        }
        context.setFillColor(back.cgColor)
        context.fill(area)
        look.draw(in: context, font: font, color: text.cgColor)
        context.restoreGState()
    }

    private func place(_ word: ShellWord) -> ShellWord.Placed {
        word.placed(from: cursor.x, columns: columns, font: font)
    }

    /// The row that the word begins in. All of it is seen, also from the last row.
    private func firstRow(_ placed: ShellWord.Placed) -> Int { min(cursor.y, seen - placed.rows.count) }

    private func draw(_ word: ShellWord, in context: CGContext) {
        let placed = place(word)
        let text = ownBackground == 0 ? NSColor.labelColor : .readable(on: ownBackground)
        for (index, cells) in placed.rows.enumerated() {
            context.saveGState()
            context.translateBy(x: left, y: rect(of: firstRow(placed) + index).minY)
            if let start = cells.first?.x, let end = cells.last.map({ $0.x + $0.width }) {
                let area = CGRect(x: CGFloat(start) * font.cell.width, y: 0, width: CGFloat(end - start) * font.cell.width, height: font.cell.height)
                context.clear(area)
                if ownBackground != 0 {
                    context.setFillColor(CGColor.of(argb: ownBackground))
                    context.fill(area)
                }
            }
            ShellWord.draw(cells, in: context, font: font, color: text.cgColor)
            if placed.caret.row == index, word.hasCaret {
                context.setFillColor(text.cgColor)
                context.fill(CGRect(x: CGFloat(placed.caret.x) * font.cell.width, y: 0, width: cursorWidth, height: font.cell.height))
            }
            context.restoreGState()
        }
    }

    private func drawCursor(on look: ShellRowLook, in context: CGContext) {
        let isWide = look.texts.contains { $0.x == cursor.x && $0.isWide }
        let rect = CGRect(x: CGFloat(cursor.x) * font.cell.width, y: 0, width: font.cell.width * (isWide ? 2 : 1), height: font.cell.height)
        let color = cursor.color != 0 ? CGColor.of(argb: cursor.color) : NSColor.labelColor.cgColor
        context.setFillColor(color)
        guard isFocused else {
            context.setStrokeColor(color)
            context.setLineWidth(1)
            return context.stroke(rect.insetBy(dx: 0.5, dy: 0.5))
        }
        switch cursor.shape {
        case 2: context.fill(CGRect(x: rect.minX, y: 0, width: cursorWidth, height: rect.height))
        case 3: context.fill(CGRect(x: rect.minX, y: rect.height - cursorWidth, width: rect.width, height: cursorWidth))
        default:
            context.fill(rect)
            context.clip(to: rect)
            look.draw(in: context, font: font, color: .of(argb: cursor.text))
        }
    }

    // MARK: Focus

    override var acceptsFirstResponder: Bool { true }

    private var isFocused: Bool { window?.firstResponder === self && window?.isKeyWindow == true }

    override func becomeFirstResponder() -> Bool {
        // The window names it after this.
        DispatchQueue.main.async { [weak self] in self?.focusChanged() }
        return true
    }

    override func resignFirstResponder() -> Bool {
        DispatchQueue.main.async { [weak self] in self?.focusChanged() }
        return true
    }

    /// The input method has the first say. A key is the program's if it was left, or only types what
    /// it does by itself.
    override func keyDown(with event: NSEvent) {
        // macOS would offer accents for it.
        if event.isARepeat, event.keyCode == plainKey { return press(event) }
        plainKey = nil
        let wasComposing = composed != nil
        // The keys of macOS for text have some with Control that wait for another. Input methods change
        // their mode with Control and Shift.
        let held = event.modifierFlags
        let isForProgram = held.contains(.command) || held.contains(.control) && !held.contains(.shift)
            || optionIsMeta && held.contains(.option)
        if !wasComposing, isForProgram { return press(event) }
        made = ([], false)
        interpretKeyEvents([event])
        let (texts, isLeft) = made ?? ([], false)
        made = nil
        if !wasComposing, composed == nil, texts.isEmpty ? isLeft : texts == [event.characters ?? ""] {
            plainKey = event.keyCode
            return press(event)
        }
        for text in texts { onText(text, false) }
        if isLeft, composed == nil { press(event) }
    }

    private func press(_ event: NSEvent) {
        if !onKey(event) { super.keyDown(with: event) }
    }

    /// The window takes Control-Tab before any view gets it as a key, and asks along the responders
    /// for this. The focus stays until the word is entered, as with the other keys.
    @objc private func selectNextKeyView(_ sender: Any?) { leave(by: #selector(NSWindow.selectNextKeyView(_:)), sender) }
    @objc private func selectPreviousKeyView(_ sender: Any?) { leave(by: #selector(NSWindow.selectPreviousKeyView(_:)), sender) }

    private func leave(by selector: Selector, _ sender: Any?) {
        if composed == nil { nextResponder?.tryToPerform(selector, with: sender) }
    }

    override func keyUp(with event: NSEvent) {
        if !onKey(event) { super.keyUp(with: event) }
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        (isFocused && onKeyEquivalent(event)) || super.performKeyEquivalent(with: event)
    }

    /// Only text, like everything that programs read.
    @objc private func pasteAsPlainText(_ sender: Any?) {
        if let text = NSPasteboard.general.string(forType: .string) { onText(text, true) }
    }

    @objc private func copy(_ sender: Any?) { onEdit(.copy) }
    @objc private func quoteSelection(_ sender: Any?) { onEdit(.quote) }
    @objc private func jumpToEnd(_ sender: Any?) { onEdit(.jump) }
    override func selectAll(_ sender: Any?) { onEdit(.selectAll) }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(pasteAsPlainText): composed == nil && NSPasteboard.general.availableType(from: [.string]) != nil
        case #selector(copy(_:)), #selector(quoteSelection): hasSelection()
        case #selector(jumpToEnd): !follows()
        default: true
        }
    }

    /// A click with Control can be for the program, so `mouseDown` opens the menu for that.
    override func menu(for event: NSEvent) -> NSMenu? { event.type == .leftMouseDown ? nil : menu() }

    private func menu() -> NSMenu {
        let menu = NSMenu()
        for (title, action) in [
            (L10n.terminalQuote, #selector(quoteSelection)),
            (L10n.menuCopy, #selector(copy(_:))),
            (L10n.menuPaste, #selector(pasteAsPlainText)),
            (L10n.menuSelectAll, #selector(selectAll)),
            (L10n.operationOutputJump, #selector(jumpToEnd)),
        ] {
            menu.addItem(withTitle: title, action: action, keyEquivalent: "").target = self
        }
        menu.insertItem(.separator(), at: 4)
        menu.insertItem(.separator(), at: 1)
        return menu
    }

    // MARK: The mouse

    /// In cells from the top left of the screen, which is what is seen first at the end.
    fileprivate func cell(at event: NSEvent) -> CGPoint {
        cell(at: convert(event.locationInWindow, from: nil))
    }

    fileprivate func cell(at point: CGPoint) -> CGPoint {
        CGPoint(x: (point.x - left) / font.cell.width, y: (point.y - top) / font.cell.height)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        // It follows the size by itself.
        guard moves == nil else { return }
        let area = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        moves = area
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        if !onMouse(event), event.modifierFlags.contains(.control) { NSMenu.popUpContextMenu(menu(), with: event, for: self) }
    }

    override func resetCursorRects() { addCursorRect(bounds, cursor: link.isEmpty ? .iBeam : .pointingHand) }

    override func mouseDragged(with event: NSEvent) { _ = onMouse(event) }
    override func mouseUp(with event: NSEvent) { _ = onMouse(event) }
    override func mouseMoved(with event: NSEvent) {
        _ = onMouse(event)
        onHover()
    }

    override func mouseExited(with event: NSEvent) { onHover() }

    override func flagsChanged(with event: NSEvent) {
        super.flagsChanged(with: event)
        onHover()
    }

    override func rightMouseDown(with event: NSEvent) {
        if !onMouse(event) { super.rightMouseDown(with: event) }
    }

    override func rightMouseDragged(with event: NSEvent) { _ = onMouse(event) }
    override func rightMouseUp(with event: NSEvent) { _ = onMouse(event) }
    override func otherMouseDown(with event: NSEvent) { _ = onMouse(event) }
    override func otherMouseDragged(with event: NSEvent) { _ = onMouse(event) }
    override func otherMouseUp(with event: NSEvent) { _ = onMouse(event) }

    override func viewWillMove(toWindow new: NSWindow?) {
        super.viewWillMove(toWindow: new)
        let center = NotificationCenter.default
        for name in [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification] {
            if let window { center.removeObserver(self, name: name, object: window) }
            if let new { center.addObserver(self, selector: #selector(focusChanged), name: name, object: new) }
        }
    }

    @objc private func focusChanged() {
        guard isFocused != hasFocus else { return }
        hasFocus = isFocused
        if !hasFocus { discard() }
        redrawCursor()
        for row in rows where !row.selected.isEmpty { setNeedsDisplay(rect(of: row.y)) }
        onHover()
        onFocus(hasFocus)
    }

    private func redrawCursor() { setNeedsDisplay(rect(of: cursor.y)) }

    // MARK: VoiceOver

    /// The lines that can be seen, without what is left empty at their ends.
    private var spoken: [String] {
        let shown = rows.filter { $0.y >= 0 && $0.y < seen }
        return shown.map { row in looks[row.key].map(self.text) ?? "" }
    }

    private func text(of look: ShellRowLook) -> String {
        var (text, column) = ("", 0)
        for part in look.texts {
            text += String(repeating: " ", count: max(part.x - column, 0)) + part.text
            column = part.x + (part.isWide ? 2 : 1)
        }
        return text
    }

    private var value: NSString { spoken.joined(separator: "\n") as NSString }

    /// Of each line, in UTF-16 units and without its end.
    private var ranges: [NSRange] {
        var start = 0
        return spoken.map { line in
            defer { start += line.utf16.count + 1 }
            return NSRange(location: start, length: line.utf16.count)
        }
    }

    /// The cell that the character `offset` of the line `row` starts in, or the other way.
    private func column(at offset: Int, of row: Int) -> Int {
        var (units, column) = (0, 0)
        for part in parts(of: row) {
            if offset <= units + part.x - column { return column + offset - units }
            units += part.x - column + part.text.utf16.count
            column = part.x + (part.isWide ? 2 : 1)
        }
        return column + max(offset - units, 0)
    }

    private func offset(of wanted: Int, in row: Int) -> Int {
        var (units, column) = (0, 0)
        for part in parts(of: row) {
            if wanted <= part.x { return units + max(wanted - column, 0) }
            units += part.x - column + part.text.utf16.count
            column = part.x + (part.isWide ? 2 : 1)
        }
        return units
    }

    private func parts(of row: Int) -> [(x: Int, text: String, isWide: Bool)] {
        rows.first { $0.y == row }.flatMap { looks[$0.key]?.texts } ?? []
    }

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .textArea }
    override func accessibilityLabel() -> String? { L10n.terminalName }
    override func accessibilityValue() -> Any? { value }
    override func accessibilityNumberOfCharacters() -> Int { value.length }
    override func accessibilityVisibleCharacterRange() -> NSRange { NSRange(location: 0, length: value.length) }
    override func accessibilityInsertionPointLineNumber() -> Int { cursor.y }
    override func accessibilitySelectedText() -> String? { accessibilityString(for: accessibilitySelectedTextRange()) }

    /// What can be seen of the selection, or where the cursor is.
    override func accessibilitySelectedTextRange() -> NSRange {
        let ranges = ranges
        let selected = rows.filter { !$0.selected.isEmpty && ranges.indices.contains($0.y) }
        if let first = selected.first, let last = selected.last {
            let start = ranges[first.y].location + min(offset(of: first.selected.lowerBound, in: first.y), ranges[first.y].length)
            let end = ranges[last.y].location + min(offset(of: last.selected.upperBound, in: last.y), ranges[last.y].length)
            return NSRange(location: start, length: max(end - start, 0))
        }
        guard ranges.indices.contains(cursor.y) else { return NSRange(location: value.length, length: 0) }
        return NSRange(location: ranges[cursor.y].location + offset(of: cursor.x, in: cursor.y), length: 0)
    }

    override func accessibilityString(for range: NSRange) -> String? {
        let value = value
        return NSMaxRange(range) <= value.length ? value.substring(with: range) : nil
    }

    override func accessibilityLine(for index: Int) -> Int {
        ranges.lastIndex { $0.location <= index } ?? 0
    }

    override func accessibilityRange(forLine line: Int) -> NSRange {
        let ranges = ranges
        return ranges.indices.contains(line) ? ranges[line] : NSRange(location: NSNotFound, length: 0)
    }

    override func accessibilityFrame(for range: NSRange) -> NSRect {
        let ranges = ranges
        let (first, last) = (accessibilityLine(for: range.location), accessibilityLine(for: max(NSMaxRange(range) - 1, range.location)))
        guard ranges.indices.contains(first), ranges.indices.contains(last) else { return .zero }
        var area = rect(of: first).union(rect(of: last))
        if first == last {
            let start = column(at: range.location - ranges[first].location, of: first)
            let end = column(at: NSMaxRange(range) - ranges[first].location, of: first)
            area.origin.x = left + CGFloat(start) * font.cell.width
            area.size.width = CGFloat(max(end - start, 1)) * font.cell.width
        }
        return window?.convertToScreen(convert(area.intersection(bounds), to: nil)) ?? .zero
    }

    /// Has a new line read out once programs are quiet.
    private func note(_ key: Key) {
        guard isFocused, NSWorkspace.shared.isVoiceOverEnabled else { return }
        unread.removeAll { $0 == key }
        unread.append(key)
        if unread.count > mostRead { unread.removeFirst() }
        reading?.cancel()
        reading = Task { [weak self] in
            try? await Task.sleep(for: readingPause)
            guard !Task.isCancelled else { return }
            self?.readOut()
        }
    }

    private func readOut() {
        let lines = unread.compactMap { looks[$0].map(self.text) }
        let text = lines.filter { !$0.isEmpty }.joined(separator: "\n")
        unread = []
        guard !text.isEmpty else { return }
        NSAccessibility.post(element: self, notification: .announcementRequested, userInfo: [
            .announcement: text, .priority: NSAccessibilityPriorityLevel.medium.rawValue,
        ])
    }
}

// MARK: Input methods

extension ShellSurface: NSTextInputClient {
    /// The word is not entered: the program gets nothing that the user has not agreed to.
    fileprivate func discard() {
        guard composed != nil else { return }
        composed = nil
        inputContext?.discardMarkedText()
    }

    func insertText(_ string: Any, replacementRange: NSRange) {
        composed = nil
        let text = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        guard !text.isEmpty else { return }
        // Without a key it is from the panel of characters, from dictation or from a click.
        if made != nil { made?.texts.append(text) } else { onText(text, false) }
    }

    override func doCommand(by selector: Selector) { made?.isLeft = true }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        let text = string as? NSAttributedString ?? NSAttributedString(string: string as? String ?? "")
        composed = text.length == 0 ? nil : ShellWord(text: text, selected: selectedRange)
    }

    func unmarkText() { composed = nil }
    func hasMarkedText() -> Bool { composed != nil }
    func markedRange() -> NSRange { composed.map { NSRange(location: 0, length: $0.text.length) } ?? NSRange(location: NSNotFound, length: 0) }
    func selectedRange() -> NSRange { composed?.selected ?? NSRange(location: 0, length: 0) }
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [.underlineStyle, .markedClauseSegment] }

    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        guard let text = composed?.text, NSMaxRange(range) <= text.length else { return nil }
        actualRange?.pointee = range
        return text.attributedSubstring(from: range)
    }

    func characterIndex(for point: NSPoint) -> Int { NSNotFound }

    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        var (x, y) = (cursor.x, cursor.y)
        if let composed {
            let placed = place(composed)
            let at = placed.cell(at: range.location)
            (x, y) = (at.x, firstRow(placed) + at.row)
        }
        actualRange?.pointee = range
        let area = CGRect(origin: CGPoint(x: left + CGFloat(x) * font.cell.width, y: rect(of: y).minY), size: font.cell)
        return window?.convertToScreen(convert(area, to: nil)) ?? .zero
    }
}

/// The user is to type into `view`, a `ShellView`.
@_cdecl("redshift_ui_shell_take_keyboard")
public func redshiftUIShellTakeKeyboard(_ view: UnsafeMutableRawPointer?) {
    guard let view else { return }
    Unmanaged<ShellView>.fromOpaque(view).takeUnretainedValue().takeKeyboard()
}

/// There is something new for `view`, a `ShellView`.
@_cdecl("redshift_ui_shell_changed")
public func redshiftUIShellChanged(_ view: UnsafeMutableRawPointer?) {
    guard let view else { return }
    Unmanaged<ShellView>.fromOpaque(view).takeUnretainedValue().changed()
}

/// Looks for a text in `view`, a `ShellView`. `step` is as in `redshift_ui_find`.
@_cdecl("redshift_ui_shell_find")
public func redshiftUIShellFind(_ view: UnsafeMutableRawPointer?, _ step: UInt8) {
    guard let view else { return }
    Unmanaged<ShellView>.fromOpaque(view).takeUnretainedValue().find(step)
}
