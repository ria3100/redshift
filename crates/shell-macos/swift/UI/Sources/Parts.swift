// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Parts that both screens use.

import DesignSystem
import RedshiftUIBridge
import SwiftUI

/// The bar at the top of both columns. Its content is centered on the window's own buttons, whose
/// centers are `windowButtonsCenter` from the top.
private let topBarHeight: CGFloat = 40
private let windowButtonsCenter: CGFloat = 16
/// Room for the window's close, minimize and zoom buttons.
let windowButtonsWidth: CGFloat = 80

private let numberWidth: CGFloat = 34
private let signWidth: CGFloat = 14
private let lineFill: Double = 0.14

let monogramSide: CGFloat = 18
let monogramRadius: CGFloat = 4

private let copiedTime: Duration = .seconds(1.5)

func copy(_ text: String) {
    // An empty text has no address.
    guard !text.isEmpty else { return }
    Array(text.utf8).withUnsafeBufferPointer { redshift_ui_copy($0.baseAddress, $0.count) }
}

/// Which part was just copied, for a moment.
@Observable
final class CopyMark {
    private(set) var part: RowPart?
    @ObservationIgnored private var end: Task<Void, Never>?

    func show(_ part: RowPart = .main) {
        self.part = part
        AccessibilityNotification.Announcement(L10n.chatCopied).post()
        end?.cancel()
        end = Task { [weak self] in
            try? await Task.sleep(for: copiedTime)
            if !Task.isCancelled { self?.part = nil }
        }
    }
}

struct CopyButton: View {
    let label: String
    let isDone: Bool
    let tooltip: String?
    let action: () -> Void

    init(_ label: String, isDone: Bool, tooltip: String? = nil, action: @escaping () -> Void) {
        self.label = label
        self.isDone = isDone
        self.tooltip = tooltip
        self.action = action
    }

    var body: some View {
        IconButton(label, symbol: isDone ? "checkmark" : "doc.on.doc", tooltip: tooltip, action: action)
    }
}

extension View {
    /// `materialInk` for what is on the window's glass, in the color of text, only at times.
    @ViewBuilder
    func materialInk(if applies: Bool) -> some View {
        if applies { materialInk() } else { self }
    }

    /// For symbols on the window's glass: `color` if it means something, else the secondary color.
    @ViewBuilder
    func symbolOnGlass(_ color: (some ShapeStyle)?) -> some View {
        if let color { foregroundStyle(color) } else { foregroundStyle(ColorRole.secondaryTextOnGlass).materialInk() }
    }

    /// Makes a row the top bar of a column.
    func topBar() -> some View {
        frame(height: windowButtonsCenter * 2)
            .frame(height: topBarHeight, alignment: .top)
    }
}

/// Two letters that stand for a project, on the window's glass.
struct Monogram: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.system(size: 9, weight: .bold))
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .materialInk()
            .frame(width: monogramSide, height: monogramSide)
            .background(Fill.selected, in: RoundedRectangle.rounded(monogramRadius))
            .accessibilityHidden(true)
    }
}

/// Who works in a session: its bot, or the agent itself.
struct AgentChip: View {
    let agent: String
    let bot: BotItem?
    /// On the window's glass.
    var onGlass = false

    var body: some View {
        let secondary = onGlass ? AnyShapeStyle(ColorRole.secondaryTextOnGlass) : AnyShapeStyle(ColorRole.secondaryText)
        HStack(spacing: Spacing.small) {
            Image(systemName: bot?.symbol.name ?? "sparkle")
                .foregroundStyle(secondary)
                .materialInk(if: onGlass)
                .accessibilityHidden(true)
            Text(bot?.name ?? agent)
                .foregroundStyle(secondary)
                .materialInk(if: onGlass)
                .lineLimit(1)
        }
        .textRole(.caption)
    }
}

/// "+12 −3" in the colors of added and removed lines.
struct LineCounts: View {
    let added: UInt32
    let removed: UInt32
    /// On glass the colors are too faint to read.
    var onGlass = false

    var body: some View {
        HStack(spacing: Spacing.small) {
            if added > 0 { Text(verbatim: "+\(added)").foregroundStyle(onGlass ? ColorRole.text : ColorRole.success) }
            if removed > 0 { Text(verbatim: "−\(removed)").foregroundStyle(onGlass ? ColorRole.text : ColorRole.danger) }
        }
        .monospacedDigit()
        .materialInk(if: onGlass)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L10n.changesLines(added: Int(added), removed: Int(removed)))
    }
}

/// A line of a change with its numbers, before and after, and its sign.
struct DiffLine: View {
    let line: LineItem
    /// A comment is being written on it.
    var isCovered = false
    @Environment(\.textSizes) private var sizes

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            number(line.old)
            number(line.new)
            Text(verbatim: sign)
                .foregroundStyle(ColorRole.secondaryText)
                .frame(width: sizes.codeWidth(signWidth))
            Text(line.text.isEmpty ? " " : line.text)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .codeText()
        .padding(.vertical, 1)
        .padding(.trailing, Spacing.standard)
        .background(fill)
    }

    private func number(_ value: UInt32?) -> some View {
        Text(verbatim: value.map(String.init) ?? "")
            .foregroundStyle(ColorRole.tertiaryText)
            .lineLimit(1)
            .minimumScaleFactor(0.7)
            .frame(width: sizes.codeWidth(numberWidth), alignment: .trailing)
            .accessibilityHidden(true)
    }

    private var sign: String {
        switch line.kind {
        case .same: ""
        case .added: "+"
        case .removed: "−"
        }
    }

    private var fill: Color {
        if isCovered { return ColorRole.accent.opacity(lineFill) }
        return switch line.kind {
        case .same: Color.clear
        case .added: ColorRole.success.opacity(lineFill)
        case .removed: ColorRole.danger.opacity(lineFill)
        }
    }
}

/// "12s", "3m 5s".
func spokenDuration(_ seconds: Int) -> String {
    seconds < 60
        ? L10n.timeSecondsLong(seconds: seconds)
        : L10n.timeMinutesLong(minutes: seconds / 60, seconds: seconds % 60)
}

/// The largest unit of the time since then.
func age(since then: Double, now: Date) -> String {
    let minutes = Int(now.timeIntervalSince1970 - then) / 60
    switch minutes {
    case ..<1: return L10n.timeNow
    case ..<60: return L10n.timeMinutes(count: minutes)
    case ..<1440: return L10n.timeHours(count: minutes / 60)
    default: return L10n.timeDays(count: minutes / 1440)
    }
}

extension BotSymbol {
    static let all: [Self] = [
        .sparkles, .glasses, .beacon, .hammer, .ladybug, .checklist,
        .document, .shield, .wand, .magnifier, .box, .brush,
    ]

    /// In SF Symbols.
    var name: String {
        switch self {
        case .sparkles: "sparkles"
        case .glasses: "eyeglasses"
        case .beacon: "light.beacon.max"
        case .hammer: "hammer"
        case .ladybug: "ladybug"
        case .checklist: "checklist"
        case .document: "doc.text"
        case .shield: "shield"
        case .wand: "wand.and.stars"
        case .magnifier: "magnifyingglass"
        case .box: "shippingbox"
        case .brush: "paintbrush"
        }
    }

    var title: String {
        switch self {
        case .sparkles: L10n.botsSymbolSparkles
        case .glasses: L10n.botsSymbolGlasses
        case .beacon: L10n.botsSymbolBeacon
        case .hammer: L10n.botsSymbolHammer
        case .ladybug: L10n.botsSymbolLadybug
        case .checklist: L10n.botsSymbolChecklist
        case .document: L10n.botsSymbolDocument
        case .shield: L10n.botsSymbolShield
        case .wand: L10n.botsSymbolWand
        case .magnifier: L10n.botsSymbolMagnifier
        case .box: L10n.botsSymbolBox
        case .brush: L10n.botsSymbolBrush
        }
    }
}

/// A time with its day: "Tomorrow at 9:00", or with the date when it is further away.
func shortTime(_ seconds: Double, in context: Formatter.Context = .standalone) -> String {
    let formatter = DateFormatter()
    formatter.formattingContext = context
    formatter.dateStyle = .short
    formatter.timeStyle = .short
    formatter.doesRelativeDateFormatting = true
    return formatter.string(from: Date(timeIntervalSince1970: seconds))
}

/// Worktrees are looked at before the user is asked about them.
struct ChecksWorktrees: View {
    var body: some View {
        ProgressView().controlSize(.mini).accessibilityLabel(L10n.removalChecks).help(L10n.removalChecks)
    }
}

extension EnvironmentValues {
    /// There is no connection with the host that a sheet is of.
    @Entry var isAway = false
    /// The name of that host; `nil` is this Mac.
    @Entry var sheetMachine: String?
    /// The height of the window that a sheet is shown in.
    @Entry fileprivate var windowHeight = CGFloat.infinity
}

/// As high as its content, up to `height` if that can give way.
private struct AtMostHigh: Layout {
    let height: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        let ideal = content.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
        return ideal.height <= height ? ideal : content.sizeThatFits(ProposedViewSize(width: proposal.width, height: height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

private struct WithinWindow: ViewModifier {
    @Environment(\.windowHeight) private var height

    func body(content: Content) -> some View { AtMostHigh(height: height) { content } }
}

private struct TellsSheetsItsHeight: ViewModifier {
    @State private var height = CGFloat.infinity

    func body(content: Content) -> some View {
        content
            .environment(\.windowHeight, height)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
    }
}

extension View {
    /// A sheet is no higher than the window where its content can give way, so that its buttons show.
    func withinWindow() -> some View { modifier(WithinWindow()) }

    /// For the sheets in a view that is as high as the window.
    func tellsSheetsItsHeight() -> some View { modifier(TellsSheetsItsHeight()) }
}

/// Says above a sheet which other machine it is of.
private struct OnMachine: ViewModifier {
    let machine: SidebarMachine?
    let isAway: Bool

    func body(content: Content) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if let machine {
                HStack(spacing: Spacing.standard) {
                    Label(machine.label, systemImage: machineSymbol).lineLimit(1)
                    if isAway { Text(L10n.sidebarSheetAway).fixedSize().foregroundStyle(ColorRole.danger) }
                }
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
                .padding([.horizontal, .top], Spacing.section)
                .padding(.bottom, -Spacing.standard)
            }
            content
        }
        .environment(\.isAway, machine != nil && isAway)
        .environment(\.sheetMachine, machine?.label)
    }
}

/// The open views with something that the user typed and did not save.
@MainActor private var unsaved: Set<UUID> = []

@_cdecl("redshift_ui_has_unsaved_text")
public func redshiftUIHasUnsavedText() -> Bool { !unsaved.isEmpty }

private struct HoldsText: ViewModifier {
    let isChanged: Bool
    @State private var id = UUID()

    func body(content: Content) -> some View {
        content
            .onChange(of: isChanged, initial: true) {
                if isChanged { unsaved.insert(id) } else { unsaved.remove(id) }
            }
            .onDisappear { unsaved.remove(id) }
    }
}

extension View {
    /// For a sheet of that machine; `nil` is this Mac.
    func isOn(_ machine: SidebarMachine?, isAway: Bool) -> some View { modifier(OnMachine(machine: machine, isAway: isAway)) }

    /// Quitting asks before what the user typed in this is lost.
    func holdsText(_ isChanged: Bool) -> some View { modifier(HoldsText(isChanged: isChanged)) }

    /// Asks whether what the user entered is to go. Return and Esc keep it.
    func asksToDiscard(isPresented: Binding<Bool>, discard: @escaping () -> Void) -> some View {
        alert(L10n.dialogDiscardTitle, isPresented: isPresented) {
            Button(L10n.dialogDiscardKeep, role: .cancel) {}.keyboardShortcut(.defaultAction)
            Button(L10n.dialogDiscardButton, role: .destructive, action: discard)
        }
    }
}
