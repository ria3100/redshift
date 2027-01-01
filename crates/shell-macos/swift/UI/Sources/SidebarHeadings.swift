// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What is around the rows of the sidebar: the tabs above them, their headings, and the bar below.

import DesignSystem
import SwiftUI

private let headingHeight: CGFloat = 28
private let tabHeight: CGFloat = 24
private let tabsPadding: CGFloat = 2
private let chevronSize: CGFloat = 9
private let noticeSize: CGFloat = 7
/// Around the dot, where the symbol below it is left out.
private let noticeEdge: CGFloat = 2
private let noticeInset: CGFloat = 5

/// Chooses how the sessions are arranged.
struct SidebarTabs: View {
    let tab: SidebarTab
    /// A session calls the user, which the other tab shows first.
    let othersWait: Bool
    let send: (Action) -> Void

    var body: some View {
        HStack(spacing: 0) {
            SidebarTabButton(L10n.sidebarInbox, isOn: tab == .inbox, notice: tab != .inbox && othersWait ? L10n.sidebarInboxWaits : nil) {
                send(.arrangeSidebar(tab: .inbox))
            }
            SidebarTabButton(L10n.sidebarProjects, isOn: tab == .projects) { send(.arrangeSidebar(tab: .projects)) }
        }
        .padding(tabsPadding)
        .background(Fill.hover, in: RoundedRectangle.rounded(Radius.row))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.sidebarArrange)
    }
}

private struct SidebarTabButton: View {
    let title: String
    let isOn: Bool
    let notice: String?
    let action: () -> Void
    @State private var hovered = false

    init(_ title: String, isOn: Bool, notice: String? = nil, action: @escaping () -> Void) {
        self.title = title
        self.isOn = isOn
        self.notice = notice
        self.action = action
    }

    var body: some View {
        let shape = RoundedRectangle.rounded(Radius.row - tabsPadding)
        Button(action: action) {
            HStack(spacing: Spacing.small) {
                Text(title)
                    .textRole(.body, weight: isOn ? .medium : .regular)
                    .foregroundStyle(isOn || hovered ? AnyShapeStyle(ColorRole.text) : AnyShapeStyle(ColorRole.secondaryTextOnGlass))
                    .materialInk()
                    .lineLimit(1)
                if notice != nil { Circle().fill(StatusColor.waiting.mark).frame(width: noticeSize, height: noticeSize) }
            }
            .frame(maxWidth: .infinity)
            .frame(height: tabHeight)
            .background { if isOn { shape.fill(Fill.selected).selectedEdge(in: shape) } }
            .contentShape(shape)
        }
        .buttonStyle(.bare(radius: Radius.row - tabsPadding, ring: .inside))
        .onHover { hovered = $0 }
        .help(notice ?? "")
        .accessibilityLabel(notice ?? title)
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

/// Opens and closes what is below it. What else it offers is beside the button, at the right.
struct FoldHeading<Mark: View, Controls: View>: View {
    let title: String
    /// What VoiceOver says for it.
    let label: String
    /// The tooltip of the name; what is beside it has its own.
    var help = ""
    let count: Int
    let isOpen: Bool
    var showsCount = false
    /// In the color of text, as the name of something.
    var isName = false
    /// Where that is, beside the name.
    var machine: SidebarMachine?
    /// The chevron stands where others have their symbol.
    var hasChevronFirst = false
    var hasControls = true
    let action: () -> Void
    @ViewBuilder let mark: Mark
    /// Given whether the pointer or the keyboard is there.
    @ViewBuilder let controls: (Bool) -> Controls
    @State private var hovered = false
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: Spacing.tight) {
            Button(action: action) {
                HStack(spacing: Spacing.standard) {
                    if hasChevronFirst { chevron.frame(width: monogramSide) }
                    mark
                    HStack(spacing: Spacing.small) {
                        if let machine {
                            // Without the name of the machine if there is no room for both.
                            ViewThatFits(in: .horizontal) {
                                HStack(spacing: Spacing.small) {
                                    name
                                    place(machine)
                                }
                                HStack(spacing: Spacing.small) {
                                    name
                                    MachineMark(machine: machine)
                                }
                            }
                        } else {
                            name
                        }
                        if !hasChevronFirst { chevron }
                    }
                    Spacer(minLength: 0)
                    if showsCount || !isOpen {
                        Text(count, format: .number)
                            .textRole(.caption)
                            .foregroundStyle(ColorRole.secondaryTextOnGlass)
                            .materialInk()
                    }
                }
                .padding(.leading, rowLeading)
                .padding(.trailing, hasControls ? Spacing.small : rowLeading)
                .frame(height: headingHeight)
                .contentShape(Rectangle())
            }
            .buttonStyle(.bare(radius: Radius.row, ring: .inside))
            .help(help)
            .accessibilityLabel(label)
            .accessibilityValue(isOpen ? L10n.sidebarListOpen(count: count) : L10n.sidebarListClosed(count: count))
            .accessibilityAddTraits(.isHeader)
            controls(hovered || focused)
        }
        .focused($focused)
        .padding(.trailing, hasControls ? Spacing.small : 0)
        .background { if hovered { RoundedRectangle.rounded(Radius.row).fill(Fill.hover) } }
        .onHover { hovered = $0 }
    }

    private var name: some View {
        Text(verbatim: title)
            .textRole(.body, weight: isName ? .medium : .regular)
            .foregroundStyle(isName || hovered ? AnyShapeStyle(ColorRole.text) : AnyShapeStyle(ColorRole.secondaryTextOnGlass))
            .materialInk()
            .lineLimit(1)
    }

    private func place(_ machine: SidebarMachine) -> some View {
        HStack(spacing: Spacing.small) {
            MachineMark(machine: machine)
            Text(verbatim: machine.name).foregroundStyle(ColorRole.secondaryTextOnGlass).materialInk().lineLimit(1)
        }
        .textRole(.caption)
    }

    private var chevron: some View {
        Image(systemName: "chevron.right")
            .font(.system(size: chevronSize, weight: .semibold))
            .rotationEffect(.degrees(isOpen ? 90 : 0))
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .materialInk()
            .accessibilityHidden(true)
    }
}

extension FoldHeading where Mark == EmptyView {
    init(
        title: String, label: String, count: Int, isOpen: Bool, showsCount: Bool = false, hasChevronFirst: Bool = false, hasControls: Bool = true,
        action: @escaping () -> Void, @ViewBuilder controls: @escaping (Bool) -> Controls
    ) {
        self.init(
            title: title, label: label, count: count, isOpen: isOpen, showsCount: showsCount, hasChevronFirst: hasChevronFirst, hasControls: hasControls,
            action: action, mark: { EmptyView() }, controls: controls
        )
    }
}

/// "…", for a menu that a right click opens too. Seen only where the user is, but always there for VoiceOver.
struct MoreMenu<Items: View>: View {
    let label: String
    let isShown: Bool
    @ViewBuilder let items: Items

    var body: some View {
        Menu { items } label: {
            Image(systemName: "ellipsis")
                .foregroundStyle(isShown ? AnyShapeStyle(ColorRole.secondaryTextOnGlass) : AnyShapeStyle(.clear))
                .materialInk()
                .frame(width: Sizing.iconButton, height: Sizing.iconButton)
                .contentShape(Rectangle())
        }
        // Clear and not transparent, which would hide the menu from VoiceOver and the keyboard too.
        .menuStyle(.bare(ring: .around))
        .menuIndicator(.hidden)
        .fixedSize()
        .help(label)
        .accessibilityLabel(label)
    }
}

/// At the bottom of the sidebar: the settings and the schedules, or the way back from these.
struct SidebarBar: View {
    let snapshot: SidebarSnapshot
    let send: (Action) -> Void

    var body: some View {
        Group {
            if snapshot.place == .schedules { back } else { places }
        }
        .padding(.horizontal, Spacing.standard)
        .padding(.vertical, Spacing.small)
    }

    private var places: some View {
        HStack(spacing: 0) {
            IconButton(L10n.settingsTitle, symbol: "gearshape", size: .large, tooltip: Shortcut.settings.after(L10n.settingsTitle)) {
                send(.openSettings(agent: nil))
            }
            .materialInk()
            .frame(maxWidth: .infinity)
            IconButton(snapshot.scheduleTrouble ? L10n.schedulesOpenTrouble : L10n.schedulesTitle, symbol: "clock", size: .large) {
                send(.showPlace(place: .schedules))
            }
            .leavesOutNotice(snapshot.scheduleTrouble)
            .materialInk()
            .notice(isShown: snapshot.scheduleTrouble)
            .frame(maxWidth: .infinity)
        }
    }

    private var back: some View {
        LastCancelButton { send(.showPlace(place: .sessions)) } label: {
            HStack(spacing: Spacing.standard) {
                Image(systemName: "arrow.left").frame(width: Sizing.icon)
                Text(L10n.sidebarBack).textRole(.body)
                Spacer(minLength: 0)
            }
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .materialInk()
            .padding(.horizontal, rowLeading)
            .frame(height: Sizing.largeIconButton)
        }
        .buttonStyle(.row())
        .help(L10n.sidebarBackToSessions)
        .accessibilityLabel(L10n.sidebarBackToSessions)
    }
}

private extension View {
    /// Sets a symbol off from the dot that `notice` puts on it. Before the symbol blends with the glass.
    @ViewBuilder
    func leavesOutNotice(_ isShown: Bool) -> some View {
        if isShown {
            mask {
                Rectangle()
                    .overlay(alignment: .topTrailing) {
                        Circle()
                            .frame(width: noticeSize + 2 * noticeEdge, height: noticeSize + 2 * noticeEdge)
                            .padding(noticeInset - noticeEdge)
                            .blendMode(.destinationOut)
                    }
                    .compositingGroup()
            }
        } else {
            self
        }
    }

    /// A dot at the top right of a symbol.
    func notice(isShown: Bool) -> some View {
        overlay(alignment: .topTrailing) {
            if isShown {
                Circle()
                    .fill(StatusColor.waiting.mark)
                    .frame(width: noticeSize, height: noticeSize)
                    .padding(noticeInset)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
    }
}
