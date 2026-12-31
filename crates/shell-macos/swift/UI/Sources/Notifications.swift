// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// Whether macOS lets notifications of the app through, which only this Mac knows.
@Observable
private final class Permission {
    static let shared = Permission()

    var isBlocked = false
}

/// Which notifications the user gets, and what is in the way of them.
struct NotificationRows: View {
    let settings: NotificationSettings
    let send: (Action) -> Void
    @FocusState private var focus: Part?

    private enum Part { case first, open }

    var body: some View {
        let isBlocked = Permission.shared.isBlocked
        Group {
            if isBlocked {
                HStack(spacing: Spacing.standard) {
                    Image(systemName: "exclamationmark.circle.fill")
                        .foregroundStyle(ColorRole.warning)
                        .accessibilityHidden(true)
                    Text(L10n.settingsNotifyBlocked)
                        .textRole(.caption)
                        .foregroundStyle(ColorRole.text)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    Button(L10n.settingsNotifyOpen) { send(.openNotificationSettings) }
                        .buttonStyle(.normal)
                        .focused($focus, equals: .open)
                }
                .padding(.horizontal, Spacing.formInset)
                .padding(.vertical, Spacing.medium)
            }
            SettingsRow(L10n.settingsNotifyAnswers, description: L10n.settingsNotifyAnswersDetail) {
                Toggle(L10n.settingsNotifyAnswers, isOn: isOn(.answers, settings.answers))
                    .formSwitch()
                    .focused($focus, equals: .first)
            }
            SettingsRow(L10n.settingsNotifyDone) {
                Toggle(L10n.settingsNotifyDone, isOn: isOn(.done, settings.done)).formSwitch()
            }
            SettingsRow(L10n.settingsNotifyFailed, description: L10n.settingsNotifyFailedDetail) {
                Toggle(L10n.settingsNotifyFailed, isOn: isOn(.failures, settings.failures)).formSwitch()
            }
            SettingsRow(L10n.settingsNotifySound) {
                Toggle(L10n.settingsNotifySound, isOn: isOn(.sound, settings.sound))
                    .formSwitch()
                    .disabled(!settings.canSound)
            }
        }
        .onChange(of: focus) { old, new in
            // The button went with the focus.
            if old == .open, new == nil, !Permission.shared.isBlocked { focus = .first }
        }
    }

    private func isOn(_ setting: NotificationSetting, _ on: Bool) -> Binding<Bool> {
        Binding { on } set: { send(.setNotifications(setting: setting, on: $0)) }
    }
}

@_cdecl("redshift_ui_set_notifications_blocked")
public func redshiftUISetNotificationsBlocked(_ on: Bool) {
    if on != Permission.shared.isBlocked { Permission.shared.isBlocked = on }
}
