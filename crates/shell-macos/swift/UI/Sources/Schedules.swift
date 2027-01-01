// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

extension ScheduleSheet: Identifiable {}
extension ScheduleItem: Identifiable {}

/// The schedules in the sidebar, on the window's glass.
struct ScheduleRows: View {
    let list: ScheduleList
    let hasProjects: Bool
    let send: (Action) -> Void

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Spacing.small) {
                HStack(spacing: Spacing.small) {
                    SidebarHeading(L10n.schedulesTitle)
                    HelpButton(Help(label: L10n.schedulesHelpLabel, text: L10n.schedulesHelp)).materialInk()
                    Spacer()
                    IconButton(L10n.schedulesAdd, symbol: "plus", action: add).disabled(!hasProjects).materialInk()
                }
                if let bot = list.onlyBot { filter(bot) }
                if list.isLost {
                    Problem(L10n.schedulesLostTitle + "\n" + L10n.schedulesLost, onGlass: true).padding(.horizontal, rowLeading)
                }
                if list.items.isEmpty {
                    empty
                } else {
                    LazyVStack(spacing: Spacing.small) {
                        ForEach(list.items) { ScheduleRow(item: $0, send: send) }
                    }
                }
            }
            .sidebarContent()
        }
        .focusSection()
    }

    private func add() { send(.editSchedule(schedule: nil)) }

    private func filter(_ bot: String) -> some View {
        HStack(spacing: Spacing.standard) {
            Text(L10n.schedulesOnly(bot: bot))
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryTextOnGlass)
                .materialInk()
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button { send(.showPlace(place: .schedules)) } label: { Text(L10n.schedulesAll).materialInk() }
                .buttonStyle(.normal)
                .fixedSize()
        }
        .padding(.leading, rowLeading)
        .padding(.bottom, Spacing.small)
    }

    private var empty: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            SidebarNote(hasProjects ? L10n.schedulesEmptyMessage : L10n.sidebarNoProjects)
            if hasProjects {
                Button(action: add) { Label(L10n.schedulesAdd, systemImage: "plus").materialInk() }
                    .buttonStyle(.normal)
                    .padding(.leading, rowLeading)
            }
        }
        .padding(.top, Spacing.small)
    }
}

private struct ScheduleRow: View {
    let item: ScheduleItem
    let send: (Action) -> Void

    var body: some View {
        let project = item.projectName ?? L10n.schedulesGoneProject
        VStack(alignment: .leading, spacing: Spacing.small) {
            Button(action: edit) {
                VStack(alignment: .leading, spacing: Spacing.tight) {
                    HStack(spacing: Spacing.standard) {
                        Text(verbatim: item.name)
                            .textRole(.listRow)
                            .foregroundStyle(ColorRole.text)
                            .materialInk()
                            .lineLimit(1)
                        if item.checksWorktrees { ChecksWorktrees().accessibilityHidden(true) }
                    }
                    .frame(height: Sizing.switchHeight)
                    .padding(.trailing, Sizing.switchWidth + Spacing.standard)
                    Group {
                        HStack(spacing: Spacing.small) {
                            Text(item.trigger.text).layoutPriority(1)
                            Text(verbatim: "·").accessibilityHidden(true)
                            Text(verbatim: project)
                            if let bot = item.bot?.bot {
                                Text(verbatim: "·").accessibilityHidden(true)
                                Image(systemName: bot.symbol.name).accessibilityHidden(true)
                                Text(verbatim: bot.name)
                            }
                        }
                        .lineLimit(1)
                        outlook
                    }
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryTextOnGlass)
                    .materialInk()
                    if item.isBusy, let run = item.runs.first { RunNote(run: run) }
                    if let problem = item.problem { Problem(problem, onGlass: true) }
                }
                .padding(.horizontal, rowLeading)
                .padding(.vertical, Spacing.standard - Spacing.tight)
            }
            .buttonStyle(.row())
            .disabled(!canEdit)
            .help(tooltip(project))
            .accessibilityElement(children: .combine)
            .accessibilityValue(item.checksWorktrees ? L10n.removalChecks : "")
            .accessibilityHint(L10n.schedulesEdit)
            .overlay(alignment: .topTrailing) {
                Toggle(L10n.schedulesOnNamed(name: item.name, project: project), isOn: isOn)
                    .formSwitch()
                    .disabled(item.isPast && !item.on)
                    .padding(.trailing, rowLeading)
                    .padding(.top, Spacing.standard - Spacing.tight)
            }
            if item.canReview {
                remedy(L10n.schedulesReview, .reviewScheduledBot(schedule: item.id))
            }
            if item.canTidy {
                remedy(L10n.schedulesTidy, .tidySchedule(schedule: item.id))
                    .disabled(item.checksWorktrees)
            }
        }
        .contextMenu {
            Button(L10n.schedulesEdit, action: edit).disabled(!canEdit)
            Button(L10n.schedulesRunNow) { send(.runSchedule(schedule: item.id)) }.disabled(item.isBusy || !canEdit)
            Button(L10n.schedulesTidy) { send(.tidySchedule(schedule: item.id)) }.disabled(item.sessions == 0 || item.checksWorktrees)
            Divider()
            Button(L10n.schedulesDelete, role: .destructive) { send(.deleteSchedule(schedule: item.id)) }
        }
    }

    private func edit() { send(.editSchedule(schedule: item.id)) }

    private func remedy(_ title: String, _ action: Action) -> some View {
        Button { send(action) } label: { Text(title).materialInk() }
            .buttonStyle(.normal)
            .padding(.leading, rowLeading)
            .padding(.bottom, Spacing.small)
    }

    /// Saving would replace a trigger that this version does not know.
    private var canEdit: Bool { item.trigger != .unknown }

    private var isOn: Binding<Bool> {
        Binding { item.on } set: { send(.setScheduleOn(schedule: item.id, on: $0)) }
    }

    /// What comes next, unless something goes on; a problem says more.
    @ViewBuilder
    private var outlook: some View {
        if !item.on, item.isPast {
            Text(L10n.schedulesOnceOff)
        } else if !item.isBusy, item.on, item.problem == nil {
            if let reset = item.limitResetsAt {
                Label(
                    L10n.limitReached(time: shortTime(reset, in: .middleOfSentence)),
                    systemImage: "gauge.with.dots.needle.100percent"
                )
                .fixedSize(horizontal: false, vertical: true)
            } else if item.isOwed {
                Text(L10n.schedulesOwed)
            } else if let next = item.next {
                Text(L10n.schedulesNext(time: shortTime(next)))
            }
        }
    }

    private func tooltip(_ project: String) -> String {
        var lines = [L10n.schedulesEditNamed(name: item.name, project: project)]
        if let run = item.runs.first {
            lines.append(L10n.schedulesLast(result: run.stateText.full, time: shortTime(run.at, in: .middleOfSentence)))
        }
        return lines.joined(separator: "\n")
    }
}

/// What goes on in a row on the window's glass.
private struct RunNote: View {
    let run: ScheduleRun

    var body: some View {
        HStack(spacing: Spacing.small) {
            StateDot(meaning: run.meaning, text: run.stateText, onGlass: true)
            StateWord(meaning: run.meaning, text: run.stateText, onGlass: true)
        }
        .textRole(.caption, weight: .semibold)
    }
}

struct RunRow: View {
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
        return details + run.skipped.map { L10n.schedulesSkipped(count: Int($0.times), why: $0.why.word) }
    }

    /// Without the day if the run began on that.
    private func timeOfDue(_ due: Double) -> String {
        let (dueDate, began) = (Date(timeIntervalSince1970: due), Date(timeIntervalSince1970: run.at))
        guard Calendar.current.isDate(dueDate, inSameDayAs: began) else { return shortTime(due) }
        return DateFormatter.localizedString(from: dueDate, dateStyle: .none, timeStyle: .short)
    }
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

struct Note: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryText)
            .fixedSize(horizontal: false, vertical: true)
    }
}

struct Problem: View {
    let text: String
    let onGlass: Bool

    init(_ text: String, onGlass: Bool = false) {
        self.text = text
        self.onGlass = onGlass
    }

    var body: some View {
        Label {
            Text(text).materialInk(if: onGlass).fixedSize(horizontal: false, vertical: true)
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(ColorRole.warning)
        }
        .textRole(.caption)
    }
}

extension ScheduleTrigger {
    fileprivate var text: String {
        switch self {
        case let .every(minutes):
            L10n.schedulesWhenInterval(hours: Int(minutes / minutesPerHour), minutes: Int(minutes % minutesPerHour))
        case let .days(days, at):
            switch Set(days) {
            case Set(weekFromMonday): L10n.schedulesWhenDaily(time: clock(at))
            case workdays: L10n.schedulesWhenWeekdays(time: clock(at))
            default: L10n.schedulesWhenDays(days: names(of: days), time: clock(at))
            }
        case let .once(at): L10n.schedulesWhenOnce(time: shortTime(Double(at), in: .middleOfSentence))
        case .unknown: L10n.schedulesWhenUnknown
        }
    }
}

let minutesPerHour: UInt32 = 60
/// Days count from Monday.
let weekFromMonday = Array(UInt32(0) ..< 7)
let workdays: Set<UInt32> = [0, 1, 2, 3, 4]

/// Today at this many minutes after midnight.
func timeOfToday(_ minutes: UInt32) -> Date {
    let time = (hour: Int(minutes / minutesPerHour), minute: Int(minutes % minutesPerHour))
    return Calendar.current.date(bySettingHour: time.hour, minute: time.minute, second: 0, of: Date()) ?? Date()
}

private func clock(_ minutes: UInt32) -> String {
    DateFormatter.localizedString(from: timeOfToday(minutes), dateStyle: .none, timeStyle: .short)
}

/// The names of days, short if there are several.
private func names(of days: [UInt32]) -> String {
    let formatter = DateFormatter()
    let names = days.count == 1 ? formatter.standaloneWeekdaySymbols : formatter.shortStandaloneWeekdaySymbols
    return days.sorted().map { weekday($0, in: names ?? []) }.formatted(.list(type: .and, width: .narrow))
}

/// The name of a day out of `names`, which begin with Sunday.
func weekday(_ day: UInt32, in names: [String]) -> String {
    let index = (Int(day) + 1) % weekFromMonday.count
    return names.indices.contains(index) ? names[index] : ""
}
