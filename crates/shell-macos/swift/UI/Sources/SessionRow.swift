// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let secondLineHeight: CGFloat = 14
let machineSymbol = "display"
private let pickedEdge: CGFloat = 1
private let machineMarkSize: CGFloat = 10

/// What can be done about a session; all of it is in the Session menu too.
struct SessionMenu: View {
    let session: SessionItem
    let rust: RustBridge

    var body: some View {
        Button(L10n.menuRenameSession) { rust.send(.askToRename(session: session.id)) }
            .disabled(!session.canRename)
        Button(L10n.attentionMarkUnread) { rust.send(.markUnread(session: session.id)) }
            .disabled(!session.canMarkUnread)
        if session.archived {
            Button(L10n.attentionUnarchive) { rust.send(.setArchived(session: session.id, on: false)) }
        } else {
            Button(session.archiveStops ? L10n.attentionArchiveStops : L10n.attentionArchive) { rust.send(.setArchived(session: session.id, on: true)) }
                .disabled(!session.canArchive)
            Menu(L10n.attentionSnooze) {
                snooze(L10n.attentionSnoozeHour, .hour)
                snooze(L10n.attentionSnoozeTomorrow, .tomorrow)
                snooze(L10n.attentionSnoozeWeek, .nextWeek)
                snooze(L10n.attentionSnoozeChoose, .choose)
            }
            .disabled(!session.canSnooze)
            if session.snoozedUntil != nil {
                Button(L10n.attentionSnoozeEnd) { rust.send(.endSnooze(session: session.id)) }
            }
        }
        Divider()
        Button(L10n.sidebarCopyFolder) { rust.send(.copyFolder(session: session.id)) }
            .disabled(!session.hasFolder)
        Button(L10n.sidebarReveal) { rust.send(.revealSession(session: session.id)) }
            .disabled(!session.canReveal)
        if let pull = session.pull {
            Button(L10n.sidebarShowPull(number: Int(pull.number))) { rust.send(.showPull(session: session.id)) }
        }
        Divider()
        Button(L10n.sidebarDeleteSession, role: .destructive) { rust.send(.deleteSession(session: session.id)) }
            .disabled(!session.canDelete)
    }

    private func snooze(_ title: String, _ until: SnoozeUntil) -> some View {
        Button(title) { rust.send(.snooze(session: session.id, until: until)) }
    }
}

/// What can be done about the sessions that the user picked. Each item says to how many of them.
struct PickedMenu: View {
    let picked: PickedSessions
    let rust: RustBridge

    var body: some View {
        item(L10n.sidebarPickedMarkUnread, picked.canMarkUnread, .markUnread)
        if picked.canArchive == 0, picked.canUnarchive > 0 {
            item(L10n.sidebarPickedUnarchive, picked.canUnarchive, .unarchive)
        } else {
            item(picked.archiveStops ? L10n.sidebarPickedArchiveStops : L10n.sidebarPickedArchive, picked.canArchive, .archive)
        }
        Menu(L10n.sidebarPickedSnooze(count: Int(picked.canSnooze))) {
            snooze(L10n.attentionSnoozeHour, .hour)
            snooze(L10n.attentionSnoozeTomorrow, .tomorrow)
            snooze(L10n.attentionSnoozeWeek, .nextWeek)
            snooze(L10n.attentionSnoozeChoose, .choose)
        }
        .disabled(picked.canSnooze == 0)
        if picked.canEndSnooze > 0 {
            item(L10n.sidebarPickedSnoozeEnd, picked.canEndSnooze, .endSnooze)
        }
        Divider()
        Button(L10n.sidebarPickedLeave) { rust.send(.leavePicked) }
        Divider()
        Button(L10n.sidebarPickedDelete(count: Int(picked.canDelete)), role: .destructive) { rust.send(.doToPicked(what: .delete)) }
            .disabled(picked.canDelete == 0)
    }

    private func item(_ title: (Int) -> String, _ count: UInt32, _ what: OnSessions) -> some View {
        Button(title(Int(count))) { rust.send(.doToPicked(what: what)) }.disabled(count == 0)
    }

    private func snooze(_ title: String, _ until: SnoozeUntil) -> some View {
        Button(title) { rust.send(.doToPicked(what: .snooze(until: until))) }
    }
}

/// What a press on a session is for.
enum RowPress {
    case open, pick
    /// All from the last one that was picked.
    case extend
    /// On the number of its pull request.
    case pull

    /// By the modifiers of the click. VoiceOver presses with keys of its own.
    fileprivate static var current: Self {
        guard let event = NSApp.currentEvent, event.type == .leftMouseUp || event.type == .leftMouseDown else { return .open }
        if event.modifierFlags.contains(.shift) { return .extend }
        return event.modifierFlags.contains(.command) ? .pick : .open
    }

    fileprivate var onPull: Self { self == .open ? .pull : self }
}

/// A session in two lines: its title, then its branch and how it is.
struct SessionRow: View {
    let session: SessionItem
    /// Where the rows of several projects are together.
    let project: ProjectItem?
    /// Where it is, if that is not clear from what is above it.
    let machine: SidebarMachine?
    let isSelected: Bool
    let isPicked: Bool
    let action: (RowPress) -> Void

    var body: some View {
        Button { action(.current) } label: { lines }
            .buttonStyle(.row(selected: isSelected))
            .overlay {
                if isPicked {
                    RoundedRectangle.rounded(Radius.row).strokeBorder(ColorRole.accent, lineWidth: pickedEdge).allowsHitTesting(false)
                }
            }
            .onKeyPress(.return, phases: .down) { press in
                switch press.modifiers.intersection([.command, .control, .option, .shift]) {
                case .command: action(.pick)
                case .shift: action(.extend)
                default: return .ignored
                }
                return .handled
            }
            .help(tooltip)
            .accessibilityElement(children: .combine)
            .accessibilityHint(Text(verbatim: details.joined(separator: ", ")))
            .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction(named: isPicked ? L10n.sidebarPickNot : L10n.sidebarPick) { action(.pick) }
            .overlayPreferenceValue(PullPlace.self) { place in
                if let place, let pull = session.pull { button(pull, at: place) }
            }
    }

    private func button(_ pull: PullMark, at place: SwiftUI.Anchor<CGRect>) -> some View {
        GeometryReader { row in
            let bounds = row[place].insetBy(dx: -Spacing.tight, dy: -Spacing.tight)
            PullButton(pull: pull) { action(RowPress.current.onPull) }
            .frame(width: bounds.width, height: bounds.height)
            .offset(x: bounds.minX, y: bounds.minY)
        }
    }

    private var lines: some View {
        HStack(alignment: .top, spacing: Spacing.standard) {
            if let project { ProjectIcon(machine: project.icon?.machine, id: project.icon?.id, monogram: project.monogram) }
            VStack(alignment: .leading, spacing: Spacing.tight) {
                Text(title)
                    .textRole(.listRow, weight: session.needsUser ? .semibold : .regular)
                    .foregroundStyle(session.title.isEmpty ? AnyShapeStyle(ColorRole.secondaryTextOnGlass) : AnyShapeStyle(ColorRole.text))
                    .materialInk()
                    .lineLimit(1)
                HStack(spacing: Spacing.standard) {
                    HStack(spacing: Spacing.small) {
                        if let machine { MachineMark(machine: machine) }
                        branch
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    if let operation = session.operation { OperationStateMark(mark: operation) }
                    if session.workers > 0 { WorkersMark(count: Int(session.workers)) }
                    if let pull = session.pull { PullNumber(pull: pull).anchorPreference(key: PullPlace.self, value: .bounds) { $0 } }
                    state
                }
                .textRole(.caption)
                // As high as one with a branch.
                .frame(minHeight: secondLineHeight)
            }
        }
        .padding(.horizontal, rowLeading)
        .padding(.vertical, Spacing.standard - Spacing.tight)
    }

    private var title: String { session.title.isEmpty ? L10n.sidebarUntitled : session.title }

    @ViewBuilder
    private var branch: some View {
        if let branch = session.branch {
            HStack(spacing: Spacing.small) {
                Group {
                    if session.place == .worktree { WorktreeSymbol() } else { Image(systemName: "arrow.triangle.branch") }
                }
                .accessibilityHidden(true)
                Text(verbatim: branch).lineLimit(1).truncationMode(.middle)
            }
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .materialInk()
        } else {
            Color.clear.frame(height: 1).accessibilityHidden(true)
        }
    }

    /// Never cut: the branch gives way.
    @ViewBuilder
    private var state: some View {
        if let meaning = session.meaning, let text = session.rowState {
            HStack(spacing: Spacing.small) {
                StateWord(meaning: meaning, text: text, onGlass: true, isSelected: isSelected)
                StateDot(meaning: meaning, text: text, onGlass: true)
            }
            .fixedSize()
        } else {
            TimelineView(.everyMinute) { context in
                HStack(spacing: Spacing.small) {
                    if let until = session.snoozedUntil {
                        Image(systemName: "moon.zzz").accessibilityLabel(L10n.attentionSnooze)
                        Text(shortAge(until - context.date.timeIntervalSince1970)).accessibilityLabel(shortTime(until))
                    } else {
                        Text(shortAge(context.date.timeIntervalSince1970 - session.changedAt))
                            .accessibilityLabel(age(since: session.changedAt, now: context.date))
                    }
                }
            }
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .materialInk()
            .fixedSize()
        }
    }

    /// What the row leaves out.
    private var details: [String] {
        let snooze = session.snoozedUntil.map { L10n.attentionSnoozedUntil(time: shortTime($0, in: .middleOfSentence)) }
        return [session.waitingFor ?? session.question, place, project?.main.name, session.bot?.name, session.agent, snooze].compactMap(\.self)
    }

    private var place: String {
        switch session.place {
        case .worktree: L10n.sidebarInWorktree
        case .newWorktree: L10n.placeWorktree
        case .folder: L10n.placeFolder
        }
    }

    /// Also all that may be cut short in the row.
    private var tooltip: String {
        ([title, session.branch].compactMap(\.self) + details + [machine?.label].compactMap(\.self)).joined(separator: "\n")
    }
}

/// Says that something is on another machine, and on which.
struct MachineMark: View {
    let machine: SidebarMachine

    var body: some View {
        Image(systemName: machineSymbol)
            .font(.system(size: machineMarkSize))
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .materialInk()
            .help(machine.label)
            .accessibilityLabel(machine.label)
    }
}

/// Seconds in the short form of the sidebar.
private func shortAge(_ seconds: Double) -> String {
    let minutes = Int(seconds) / 60
    return switch minutes {
    case ..<1: L10n.sidebarNow
    case ..<60: L10n.sidebarMinutes(count: minutes)
    case ..<1440: L10n.sidebarHours(count: minutes / 60)
    default: L10n.sidebarDays(count: minutes / 1440)
    }
}

/// Where the number of the pull request is in a row.
private struct PullPlace: PreferenceKey {
    static let defaultValue: SwiftUI.Anchor<CGRect>? = nil

    static func reduce(value: inout SwiftUI.Anchor<CGRect>?, nextValue: () -> SwiftUI.Anchor<CGRect>?) { value = value ?? nextValue() }
}

/// Lies over the number, as a button in the label of another gets no clicks.
private struct PullButton: View {
    let pull: PullMark
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            RoundedRectangle.rounded(Radius.button).fill(hovered ? AnyShapeStyle(Fill.hover) : AnyShapeStyle(.clear)).contentShape(Rectangle())
        }
        .buttonStyle(.bare(ring: .around))
        .onHover { hovered = $0 }
        .help([L10n.sidebarShowPull(number: Int(pull.number)), pull.title, pull.look.label].compactMap(\.self).joined(separator: "\n"))
        .accessibilityLabel(L10n.sidebarShowPull(number: Int(pull.number)))
    }
}

/// The pull request of the branch, as it was the last time that GitHub was asked.
private struct PullNumber: View {
    let pull: PullMark

    var body: some View {
        HStack(spacing: Spacing.tight) {
            Image(systemName: look.symbol).symbolOnGlass(look.color?.mark)
            Text(verbatim: "#\(pull.number)")
                .monospacedDigit()
                .foregroundStyle(ColorRole.secondaryTextOnGlass)
                .materialInk()
        }
        .fixedSize()
        .accessibilityElement()
        .accessibilityLabel([L10n.sidebarPull(number: Int(pull.number)), look.label].compactMap(\.self).joined(separator: ", "))
    }

    private var look: (symbol: String, color: StatusColor?, label: String?) { pull.look }
}

extension PullMark {
    fileprivate var look: (symbol: String, color: StatusColor?, label: String?) {
        switch state {
        case .open: ("arrow.triangle.pull", nil, nil)
        case .draft: ("arrow.triangle.pull", nil, L10n.publishDraft)
        case .merged: ("arrow.triangle.merge", .done, L10n.publishMerged)
        case .closed: ("xmark", nil, L10n.publishClosed)
        }
    }
}

/// How many workers work for the agent.
private struct WorkersMark: View {
    let count: Int

    var body: some View {
        let label = L10n.delegationWorking(count: count)
        HStack(spacing: Spacing.tight) {
            Image(systemName: workerSymbol)
            Text(count, format: .number).monospacedDigit()
        }
        .textRole(.caption)
        .foregroundStyle(ColorRole.secondaryTextOnGlass)
        .materialInk()
        .fixedSize()
        .help(label)
        .accessibilityElement()
        .accessibilityLabel(label)
    }
}

/// What goes on besides the agent, whose own mark stays beside it.
private struct OperationStateMark: View {
    let mark: OperationMark

    var body: some View {
        Group {
            switch mark.state {
            case .runs:
                Image(systemName: "terminal")
                    .foregroundStyle(ColorRole.secondaryTextOnGlass)
                    .materialInk()
            case .failed:
                Image(systemName: "terminal.fill").foregroundStyle(StatusColor.failed.mark)
            case .removing:
                ProgressView().controlSize(.mini)
            }
        }
        .textRole(.caption)
        .help(label)
        .accessibilityLabel(label)
    }

    private var label: String {
        switch mark.state {
        case .runs: L10n.operationMarkRuns(names: mark.names)
        case .failed: L10n.operationMarkFailed(names: mark.names)
        case .removing: L10n.operationMarkRemoving
        }
    }
}
