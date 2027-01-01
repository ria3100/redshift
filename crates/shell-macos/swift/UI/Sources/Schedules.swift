// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

extension ScheduleSheet: Identifiable {}
extension ScheduleHistory: Identifiable {}
extension ListedSchedule: Identifiable {
    public var id: String { HostKey(machine: machine, id: item.id).description }
}

/// The schedules in the sidebar, on the window's glass.
struct ScheduleRows: View {
    let list: ListedSchedules
    let machines: [SidebarMachine]
    /// Those that a schedule can be added to.
    let hosts: [SidebarHost]
    let rust: RustBridge

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Spacing.small) {
                HStack(spacing: Spacing.small) {
                    SidebarHeading(L10n.sidebarSchedules).accessibilityLabel(L10n.schedulesTitle)
                    HelpButton(Help(label: L10n.schedulesHelpLabel, text: L10n.schedulesHelp)).materialInk()
                    Spacer()
                    AddOnHost(L10n.schedulesAdd, hosts: hosts, machines: machines, add: add(on:))
                }
                .padding(.trailing, Spacing.small)
                if let bot = list.onlyBot { filter(bot) }
                if list.isLost {
                    Problem(L10n.schedulesLostTitle + "\n" + L10n.schedulesLost, onGlass: true).padding(.horizontal, rowLeading)
                }
                if list.items.isEmpty {
                    empty
                } else {
                    LazyVStack(spacing: Spacing.small) {
                        ForEach(list.items) { ScheduleRow(item: $0.item, machine: machines.named($0.machine), send: rust.on($0.machine).send) }
                    }
                }
            }
            .sidebarContent()
        }
        .focusSection()
    }

    private func add(on machine: String?) { rust.on(machine).send(.editSchedule(schedule: nil)) }

    private func filter(_ bot: String) -> some View {
        HStack(spacing: Spacing.standard) {
            Text(L10n.schedulesOnly(bot: bot))
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryTextOnGlass)
                .materialInk()
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button { rust.send(.showPlace(place: .schedules)) } label: { Text(L10n.schedulesAll).materialInk() }
                .buttonStyle(.normal)
                .fixedSize()
        }
        .padding(.leading, rowLeading)
        .padding(.bottom, Spacing.small)
    }

    private var empty: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            SidebarNote(!hosts.isEmpty ? L10n.schedulesEmptyMessage : L10n.sidebarNoProjects)
            if let host = hosts.first {
                Button { add(on: host.machine) } label: { Label(L10n.schedulesAdd, systemImage: "plus").materialInk() }
                    .buttonStyle(.normal)
                    .padding(.leading, rowLeading)
            }
        }
        .padding(.top, Spacing.small)
    }
}

private struct ScheduleRow: View {
    let item: ScheduleItem
    let machine: SidebarMachine?
    let send: (Action) -> Void

    var body: some View {
        let project = item.projectName ?? L10n.schedulesGoneProject
        VStack(alignment: .leading, spacing: 0) {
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
                            if let machine { MachineMark(machine: machine) }
                            Text(item.trigger.text).layoutPriority(1)
                            Text(verbatim: "·").accessibilityHidden(true)
                            Text(verbatim: project)
                            if let bot = item.bot {
                                Text(verbatim: "·").accessibilityHidden(true)
                                Image(systemName: bot.bot.symbol.name).accessibilityHidden(true)
                                Text(verbatim: bot.name)
                            }
                        }
                        .lineLimit(1)
                        ScheduleOutlook(item: item)
                    }
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryTextOnGlass)
                    .materialInk()
                    if let problem = item.problem { Problem(problem, onGlass: true) }
                }
                .padding(.horizontal, rowLeading)
                .padding(.vertical, Spacing.standard - Spacing.tight)
            }
            .buttonStyle(.row())
            .disabled(!item.canEdit)
            .help(tooltip(project))
            .accessibilityElement(children: .combine)
            .accessibilityValue(item.checksWorktrees ? L10n.removalChecks : "")
            .accessibilityHint(L10n.schedulesEdit)
            .overlay(alignment: .topTrailing) {
                Toggle(L10n.schedulesOnNamed(name: item.name, project: project), isOn: isOn)
                    .formSwitch()
                    .disabled(!item.canSwitch)
                    .padding(.trailing, rowLeading)
                    .padding(.top, Spacing.standard - Spacing.tight)
            }
            if let run = item.last {
                LastRun(run: run, name: item.name) { send(.showScheduleHistory(schedule: item.id)) }
            }
            if item.canReview {
                remedy(L10n.schedulesReview, .reviewScheduledBot(schedule: item.id))
            }
            if item.canTidy {
                remedy(L10n.schedulesTidy, .tidySchedule(schedule: item.id))
                    .disabled(!item.canDeleteSessions)
            }
        }
        .contextMenu {
            Button(L10n.schedulesEdit, action: edit).disabled(!item.canEdit)
            Button(L10n.schedulesHistory) { send(.showScheduleHistory(schedule: item.id)) }
            Button(L10n.schedulesRunNow) { send(.runSchedule(schedule: item.id)) }.disabled(!item.canRun)
            Button(L10n.schedulesTidy) { send(.tidySchedule(schedule: item.id)) }.disabled(!item.canDeleteSessions)
            Divider()
            Button(L10n.schedulesDelete, role: .destructive) { send(.deleteSchedule(schedule: item.id)) }
        }
    }

    private func edit() { send(.editSchedule(schedule: item.id)) }

    private func remedy(_ title: String, _ action: Action) -> some View {
        Button { send(action) } label: { Text(title).materialInk() }
            .buttonStyle(.normal)
            .padding(.leading, rowLeading)
            .padding(.vertical, Spacing.small)
    }

    private var isOn: Binding<Bool> {
        Binding { item.on } set: { send(.setScheduleOn(schedule: item.id, on: $0)) }
    }

    private func tooltip(_ project: String) -> String {
        var lines = [L10n.schedulesEditNamed(name: item.name, project: project)]
        if let holder = item.waitsFor { lines.append(holder.text) }
        if let machine { lines.append(machine.label) }
        return lines.joined(separator: "\n")
    }
}

/// What comes next, unless something goes on; a problem says more.
struct ScheduleOutlook: View {
    let item: ScheduleItem

    var body: some View {
        if !item.on, item.isPast, item.waitsFor == nil {
            Text(L10n.schedulesOnceOff)
        } else if !item.isBusy, item.on || item.waitsFor != nil, item.problem == nil {
            if let reset = item.limitResetsAt {
                Label(
                    L10n.limitReached(time: shortTime(reset, in: .middleOfSentence)),
                    systemImage: "gauge.with.dots.needle.100percent"
                )
                .fixedSize(horizontal: false, vertical: true)
            } else if let holder = item.waitsFor {
                // What matters is said before the title or at the end, so only the title is cut.
                Text(holder.text)
                    .lineLimit(2)
                    .truncationMode(.middle)
                    .fixedSize(horizontal: false, vertical: true)
            } else if item.isOwed {
                Text(L10n.schedulesOwed)
            } else if let next = item.next {
                Text(L10n.schedulesNext(time: shortTime(next)))
            }
        }
    }
}

/// How the last run went, and when. Leads to the history.
private struct LastRun: View {
    let run: ScheduleRun
    /// Of the schedule.
    let name: String
    let showHistory: () -> Void

    var body: some View {
        Button(action: showHistory) {
            HStack(alignment: .firstTextBaseline, spacing: Spacing.small) {
                StateDot(meaning: run.meaning, text: run.stateText, onGlass: true)
                VStack(alignment: .leading, spacing: Spacing.tight) {
                    // The time goes below a result that leaves no room for it.
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: Spacing.small) {
                            result.fixedSize()
                            Text(verbatim: "·").accessibilityHidden(true)
                            time
                        }
                        VStack(alignment: .leading, spacing: Spacing.tight) {
                            result.fixedSize(horizontal: false, vertical: true)
                            time
                        }
                    }
                    ForEach(run.skippedTexts, id: \.self) {
                        Text(verbatim: $0).materialInk().fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Image(systemName: "chevron.forward").accessibilityHidden(true).materialInk()
            }
            .textRole(.caption)
            .foregroundStyle(ColorRole.secondaryTextOnGlass)
            .padding(.horizontal, rowLeading)
            .padding(.vertical, Spacing.tight)
            .contentShape(.rect)
        }
        .buttonStyle(.row())
        .help(L10n.schedulesHistoryNamed(name: name))
        .accessibilityLabel(spoken)
        .accessibilityHint(L10n.schedulesHistoryNamed(name: name))
    }

    private var spoken: String {
        let last = L10n.schedulesLast(result: run.stateText.full, time: shortTime(run.at, in: .middleOfSentence))
        return ([last] + run.skippedTexts).formatted(.list(type: .and, width: .narrow))
    }

    private var result: some View {
        StateWord(meaning: run.meaning, text: StateText(run.stateText.full), onGlass: true)
            .textRole(.caption, weight: .semibold)
    }

    private var time: some View {
        Text(verbatim: shortTime(run.at)).lineLimit(1).materialInk()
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

extension FolderHolder {
    fileprivate var text: String {
        switch why {
        case .working: L10n.schedulesWaitsForWork(session: title)
        case .waiting: L10n.schedulesWaitsForAnswer(session: title)
        case .leftRunning: L10n.schedulesWaitsForCommands(session: title)
        }
    }
}

extension ScheduleTrigger {
    var text: String {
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
