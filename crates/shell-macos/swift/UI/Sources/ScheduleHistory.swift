// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let sheetWidth: CGFloat = 580
/// The runs scroll beyond this height.
private let runsHeight: CGFloat = 360

/// What came of a schedule. Its settings are in the editor.
struct ScheduleHistoryView: View {
    let latest: () -> ScheduleHistory
    let send: (Action) -> Void
    @State private var height: CGFloat = 0
    @Environment(\.isAway) private var isAway

    private var history: ScheduleHistory { latest() }
    private var item: ScheduleItem { history.item }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            VStack(alignment: .leading, spacing: Spacing.tight) {
                Text(verbatim: item.name)
                    .textRole(.heading, weight: .semibold)
                    .lineLimit(2)
                    .accessibilityAddTraits(.isHeader)
                Group {
                    HStack(spacing: Spacing.small) {
                        Text(item.trigger.text)
                        Text(verbatim: "·").accessibilityHidden(true)
                        Text(verbatim: item.projectName ?? L10n.schedulesGoneProject).lineLimit(1)
                    }
                    ScheduleOutlook(item: item)
                }
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
            }
            if let holder = item.waitsFor {
                Button(L10n.schedulesWaitsOpen) { open(holder.session) }.buttonStyle(.normal)
            }
            if let problem = item.problem { Problem(problem) }
            if history.runs.isEmpty {
                Note(L10n.schedulesNoRuns)
            } else {
                runs
            }
            if item.sessions > 0 { sessions }
            buttons
        }
        .padding(Spacing.section)
        .frame(width: sheetWidth)
    }

    private var runs: some View {
        ScrollView {
            Card {
                VStack(spacing: 0) {
                    ForEach(Array(history.runs.enumerated()), id: \.offset) { index, run in
                        if index > 0 { Divider() }
                        RunRow(run: run, open: open)
                    }
                }
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
        }
        .focusSection()
        .frame(height: min(height, runsHeight))
        .accessibilityLabel(L10n.schedulesRuns)
    }

    private var sessions: some View {
        HStack {
            Note(L10n.schedulesSessions(count: Int(item.sessions)))
            Spacer()
            if item.checksWorktrees { ChecksWorktrees() }
            Button(L10n.schedulesTidy) { send(.tidySchedule(schedule: item.id)) }
                .buttonStyle(.normal)
                .disabled(!item.canDeleteSessions || isAway)
        }
    }

    private var buttons: some View {
        HStack(spacing: Spacing.standard) {
            Button(L10n.schedulesHistoryEdit) { send(.editSchedule(schedule: item.id)) }
                .buttonStyle(.normal)
                .disabled(!item.canEdit || isAway)
            Button(L10n.schedulesRunNow) { send(.runSchedule(schedule: item.id)) }
                .buttonStyle(.normal)
                .disabled(!item.canRun || isAway)
            Spacer()
            Button(L10n.schedulesHistoryClose, action: close)
                .buttonStyle(.primary)
                .keyboardShortcut(.defaultAction)
        }
        .controlSize(.large)
        .onExitCommand(perform: close)
    }

    private func open(_ session: String) {
        close()
        send(.selectSession(session: session))
    }

    private func close() { send(.closeSchedule(sheet: history.id)) }
}

private struct RunRow: View {
    let run: ScheduleRun
    let open: (String) -> Void

    var body: some View {
        let time = shortTime(run.at)
        if let session = run.session {
            Button { open(session) } label: { content(time, opens: true) }
                .buttonStyle(.row(selected: false))
                .help(L10n.schedulesRunOpen(time: time))
        } else {
            content(time, opens: false)
        }
    }

    private func content(_ time: String, opens: Bool) -> some View {
        HStack(spacing: Spacing.standard) {
            StateDot(meaning: run.meaning, text: run.stateText).frame(width: Sizing.icon)
            VStack(alignment: .leading, spacing: Spacing.tight) {
                StateWord(meaning: run.meaning, text: run.stateText)
                    .textRole(.body)
                    // The line below says it too.
                    .accessibilityHidden(run.stateText.saysMore)
                Text(verbatim: details(time).joined(separator: " · "))
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if opens {
                Image(systemName: "chevron.forward")
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.tertiaryText)
                    .accessibilityHidden(true)
            }
        }
        .padding(.vertical, Spacing.standard)
        .padding(.horizontal, Spacing.formInset)
        .contentShape(.rect)
    }

    private func details(_ time: String) -> [String] {
        var details = [time]
        if let due = run.due { details.append(L10n.schedulesRunDue(time: timeOfDue(due))) }
        if run.byHand { details.append(L10n.schedulesByHand) }
        if run.stateText.saysMore { details.append(run.stateText.full) }
        return details + run.skippedTexts
    }

    /// Without the day if the run began on that.
    private func timeOfDue(_ due: Double) -> String {
        let (dueDate, began) = (Date(timeIntervalSince1970: due), Date(timeIntervalSince1970: run.at))
        guard Calendar.current.isDate(dueDate, inSameDayAs: began) else { return shortTime(due) }
        return DateFormatter.localizedString(from: dueDate, dateStyle: .none, timeStyle: .short)
    }
}

extension ScheduleRun {
    /// The times that passed because of it.
    var skippedTexts: [String] { skipped.map { L10n.schedulesSkipped(count: Int($0.times), why: $0.why.word) } }
}

extension SkipReason {
    fileprivate var word: String {
        switch self {
        case .running: L10n.stateWorking
        case .waiting: L10n.stateWaiting
        case .inUse: L10n.schedulesInUse
        }
    }
}
