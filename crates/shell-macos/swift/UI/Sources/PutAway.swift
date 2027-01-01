// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let floatingWidth: CGFloat = 320

/// What can be undone of what the user has just put away.
@Observable
final class PutAway {
    static let shared = PutAway()

    fileprivate(set) var notice: PutAwayNotice?
    /// The keys of Undo are for it.
    fileprivate(set) var hasKeys = false
}

/// What was put away, and the way back. Nothing of it is cut off: what does not come back has to be
/// read before.
struct UndoNote: View {
    let notice: PutAwayNotice
    let send: (Action) -> Void

    var body: some View {
        HStack(spacing: Spacing.standard) {
            VStack(alignment: .leading, spacing: Spacing.tight) {
                Text(notice.words).textRole(.body).foregroundStyle(ColorRole.text)
                if let kept = notice.keptWords {
                    Text(kept).textRole(.caption).foregroundStyle(ColorRole.text)
                }
                if notice.stopped {
                    Text(L10n.putAwayStopped).textRole(.caption).foregroundStyle(ColorRole.text)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            if notice.left == nil {
                Button(L10n.putAwayUndo) { send(.undoPutAway(id: notice.id)) }
                    .buttonStyle(.normal)
                    .fixedSize()
                    .help(PutAway.shared.hasKeys ? Shortcut.undo.after(L10n.putAwayUndo) : L10n.putAwayUndo)
            }
        }
        .padding(.leading, Spacing.medium)
        .padding(.trailing, Spacing.standard)
        .padding(.vertical, Spacing.standard)
    }
}

/// The same in the sidebar, which makes room for it.
struct SidebarUndoNote: View {
    let send: (Action) -> Void

    var body: some View {
        let notice = PutAway.shared.notice
        VStack(spacing: 0) {
            if let notice {
                UndoNote(notice: notice, send: send)
                    .background(Fill.hover, in: .rounded(Radius.panel))
                    .padding(.horizontal, Spacing.standard)
                    .padding(.top, Spacing.small)
                    .transition(.opacity)
            }
        }
        .animation(.fade, value: notice)
    }
}

/// The same over the chat, while the sidebar is hidden.
struct FloatingUndoNote: View {
    let isShown: Bool
    let send: (Action) -> Void

    var body: some View {
        let notice = isShown ? PutAway.shared.notice : nil
        ZStack {
            if let notice {
                UndoNote(notice: notice, send: send)
                    .frame(maxWidth: floatingWidth)
                    .floatingGlass(.reading, in: RoundedRectangle(cornerRadius: Radius.floating))
                    .padding(Spacing.large)
                    .transition(.opacity)
            }
        }
        .animation(.fade, value: notice)
    }
}

private extension PutAwayNotice {
    var words: String {
        if let left { return L10n.putAwayUndone(count: Int(count), left: Int(left)) }
        return switch kind {
        case .archived: L10n.putAwayArchived(count: Int(count))
        case .snoozed: L10n.putAwaySnoozed(count: Int(count))
        }
    }

    var keptWords: String? {
        guard kept > 0 else { return nil }
        return switch kind {
        case .archived: L10n.putAwayKeptArchived(count: Int(kept))
        case .snoozed: L10n.putAwayKeptSnoozed(count: Int(kept))
        }
    }

    /// For VoiceOver, which does not come across it by itself in time.
    func spoken(hasKeys: Bool) -> String {
        let undo = left == nil && hasKeys ? Shortcut.undo.after(L10n.putAwayUndo) : nil
        return [words, keptWords, stopped ? L10n.putAwayStopped : nil, undo].compactMap(\.self).joined(separator: ". ")
    }
}

@_cdecl("redshift_ui_show_put_away")
public func redshiftUIShowPutAway(_ json: UnsafePointer<UInt8>?, _ len: Int, _ hasKeys: Bool) {
    let notice = decode(PutAwayNotice?.self, json, len) ?? nil
    let isNew = notice?.id != PutAway.shared.notice?.id
    PutAway.shared.notice = notice
    PutAway.shared.hasKeys = hasKeys
    if isNew, let notice { AccessibilityNotification.Announcement(notice.spoken(hasKeys: hasKeys)).post() }
}
