// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let panelWidth: CGFloat = 340
/// The comments scroll beyond this height.
private let remarksHeight: CGFloat = 180

/// The watch over the session's pull request: a button that tells how it goes, and its settings.
struct WatchControls: View {
    let session: SessionHeader
    let send: (Action) -> Void
    @State private var isShown = false

    var body: some View {
        if let pull {
            IconButton(label, symbol: symbol, isOn: isOn, size: .toolbar) { isShown.toggle() }
                .materialInk()
                .popover(isPresented: $isShown, arrowEdge: .bottom) {
                    WatchPanel(pull: pull, watch: current, session: session.id, isOperated: !session.stops.isEmpty, send: send)
                }
        }
    }

    /// The watch, unless it was over another pull request than the one that can be watched now.
    private var current: WatchItem? {
        session.watch.flatMap { $0.on || session.canWatch == nil || session.canWatch == $0.pull ? $0 : nil }
    }

    private var pull: UInt32? { current?.pull ?? session.canWatch }
    private var isOn: Bool { current?.on ?? false }

    private var label: String {
        guard let current else { return L10n.watchButton }
        return current.on ? L10n.watchButtonState(number: String(current.pull), state: current.state) : current.state
    }

    private var symbol: String {
        switch current?.mark {
        case .stuck: "eye.trianglebadge.exclamationmark"
        case .none, .ended: "eye"
        case .quiet, .working, .awaitsPush, .paused: "eye.fill"
        }
    }
}

private struct WatchPanel: View {
    let pull: UInt32
    let watch: WatchItem?
    let session: String
    /// An operation may change the session's files.
    let isOperated: Bool
    let send: (Action) -> Void

    private var isOn: Bool { watch?.on ?? false }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            setting(L10n.watchTitle(number: String(pull)), detail: L10n.watchHelp, isOn: isOn) {
                send(.setWatch(session: session, on: $0))
            }
            if let watch {
                state(watch)
                if watch.on {
                    setting(L10n.watchAutoPush, detail: L10n.watchAutoPushHelp, isOn: watch.autoPush) {
                        send(.setAutoPush(session: session, on: $0))
                    }
                    if watch.autoPush, isOperated { caption(L10n.watchOperated) }
                }
                if !watch.givenUp.isEmpty { givenUp(watch.givenUp) }
                if !watch.others.isEmpty { others(watch.others) }
                if watch.cut { caption(L10n.watchCut) }
            }
        }
        .padding(Spacing.large)
        .frame(width: panelWidth, alignment: .leading)
    }

    private func setting(_ title: String, detail: String, isOn: Bool, set: @escaping (Bool) -> Void) -> some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            HStack(spacing: Spacing.standard) {
                Text(title).textRole(.body, weight: .semibold)
                Spacer(minLength: Spacing.standard)
                Toggle(title, isOn: Binding(get: { isOn }, set: set)).formSwitch()
            }
            caption(detail)
        }
    }

    private func state(_ watch: WatchItem) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
            VStack(alignment: .leading, spacing: Spacing.small) {
                Text(watch.state)
                    .textRole(.body)
                    .fixedSize(horizontal: false, vertical: true)
                if watch.on, let problem = watch.pushProblem {
                    caption(L10n.watchPushProblem)
                    caption(problem).textSelection(.enabled)
                }
                if watch.on, let trouble = watch.trouble { caption(trouble.title) }
                if let time = watch.checkedAt { caption(L10n.watchChecked(time: shortTime(time, in: .middleOfSentence))) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if watch.mark == .paused {
                Button(L10n.watchResume) { send(.resumeWatch(session: session)) }.buttonStyle(.normal)
            } else if watch.canRetry {
                Button(L10n.watchRetry) { send(.retryWatch(session: session)) }.buttonStyle(.normal)
            }
        }
        .padding(Spacing.medium)
        .background(Fill.hover, in: RoundedRectangle.rounded(Radius.row))
    }

    private func givenUp(_ problems: [String]) -> some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            Text(L10n.watchGivenUp).textRole(.body, weight: .semibold)
            ForEach(Array(problems.enumerated()), id: \.offset) { _, problem in
                Text(verbatim: problem).textRole(.caption).lineLimit(2)
            }
        }
    }

    private func others(_ remarks: [RemarkItem]) -> some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            Text(L10n.watchOthers).textRole(.body, weight: .semibold)
            caption(L10n.watchOthersHelp)
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.standard) {
                    ForEach(remarks, id: \.id) { remark in
                        RemarkRow(remark: remark) { send(.openRemark(session: session, remark: remark.id)) }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .focusSection()
            .frame(maxHeight: remarksHeight)
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func caption(_ text: String) -> some View {
        Text(text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
    }
}

private struct RemarkRow: View {
    let remark: RemarkItem
    let open: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
            VStack(alignment: .leading, spacing: 0) {
                Text(verbatim: [remark.author, remark.place].compactMap(\.self).joined(separator: " · "))
                    .foregroundStyle(ColorRole.secondaryText)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text(verbatim: remark.text).lineLimit(2)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            IconButton(L10n.watchRemarkOpen(author: remark.author), symbol: "arrow.up.right.square", action: open)
        }
        .textRole(.caption)
    }
}

/// What the app asked of the agent, as for the watch or after a usage limit. It is not the user's,
/// so it is no bubble.
struct RequestRow: View {
    let title: String
    let symbol: String
    let text: String
    let isOpen: Bool
    let stop: ListStop
    let toggle: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            Button(action: toggle) {
                HStack(spacing: Spacing.standard) {
                    Image(systemName: symbol).accessibilityHidden(true)
                    Text(title)
                    Image(systemName: "chevron.right")
                        .font(TextRole.caption.font(.semibold))
                        .rotationEffect(.degrees(isOpen ? 90 : 0))
                        .accessibilityHidden(true)
                }
                .textRole(.body)
                .foregroundStyle(ColorRole.secondaryText)
                .contentShape(Rectangle())
            }
            .buttonStyle(.bare())
            .listStop(stop)
            .help(L10n.watchRowShow)
            if isOpen {
                Text(verbatim: text)
                    .textRole(.caption)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(Spacing.medium)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
            }
        }
        .animation(.fade, value: isOpen)
    }
}
