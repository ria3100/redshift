// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let sheetWidth: CGFloat = 580
/// The content scrolls beyond this height.
private let contentHeight: CGFloat = 460
private let minutesPerHour: UInt32 = 60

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
                        Image(systemName: item.bot.symbol)
                            .foregroundStyle(item.bot.tint.color)
                            .frame(width: Sizing.icon)
                            .accessibilityHidden(true)
                        Text(verbatim: item.bot.name)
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
                        }
                        .lineLimit(1)
                        state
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
            .disabled(!canEdit)
            .help(tooltip(project))
            .accessibilityElement(children: .combine)
            .accessibilityValue(item.checksWorktrees ? L10n.removalChecks : "")
            .accessibilityHint(L10n.schedulesEdit)
            .overlay(alignment: .topTrailing) {
                Toggle(L10n.schedulesOnNamed(bot: item.bot.name, project: project), isOn: isOn)
                    .formSwitch()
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

    /// What goes on, else what comes next; a problem says more than either.
    @ViewBuilder
    private var state: some View {
        if item.isBusy, let run = item.runs.first {
            Label(run.text, systemImage: run.result.symbol)
        } else if item.on, item.problem == nil {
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
        var lines = [L10n.schedulesEditNamed(bot: item.bot.name, project: project)]
        if let run = item.runs.first {
            lines.append(L10n.schedulesLast(result: run.text, time: shortTime(run.at, in: .middleOfSentence)))
        }
        return lines.joined(separator: "\n")
    }
}

/// What the user chose, before it is saved.
private struct Choices {
    enum When: CaseIterable {
        case hourly, daily, weekdays, weekly

        var title: String {
            switch self {
            case .hourly: L10n.schedulesHourly
            case .daily: L10n.schedulesDaily
            case .weekdays: L10n.schedulesWeekdays
            case .weekly: L10n.schedulesWeekly
            }
        }
    }

    struct Bot: Hashable {
        let folder: String
        let isOfProject: Bool
    }

    var project = ""
    var bot: Bot?
    var instruction = ""
    var when = When.daily
    var minute: UInt32 = 0
    var at: UInt32 = 9 * minutesPerHour
    var day: UInt32 = 0
    var agent = ""
    var model: String?
    var effort: String?
    var mode = AgentMode.auto

    init(_ sheet: ScheduleSheet) {
        guard let item = sheet.item else {
            project = sheet.project ?? sheet.projects.first?.id ?? ""
            bot = sheet.bot.map { Bot(folder: $0, isOfProject: sheet.isOfProject) }
            begin(with: sheet.agents.first { $0.id == sheet.defaultAgent }, sheet.defaultAgent)
            return
        }
        project = item.project
        bot = Bot(folder: item.bot.id, isOfProject: item.isOfProject)
        instruction = item.instruction
        agent = item.agent
        model = item.model
        effort = item.effort
        mode = item.mode
        switch item.trigger {
        case let .hourly(minute): (when, self.minute) = (.hourly, minute)
        case let .daily(at): (when, self.at) = (.daily, at)
        case let .weekdays(at): (when, self.at) = (.weekdays, at)
        case let .weekly(day, at): (when, self.day, self.at) = (.weekly, day, at)
        case .unknown: break
        }
    }

    private mutating func begin(with agent: ScheduleAgent?, _ id: String) {
        self.agent = id
        guard let agent else { return }
        (model, effort, mode) = (agent.model, agent.effort, agent.mode)
    }

    var trigger: ScheduleTrigger {
        switch when {
        case .hourly: .hourly(minute: minute)
        case .daily: .daily(at: at)
        case .weekdays: .weekdays(at: at)
        case .weekly: .weekly(day: day, at: at)
        }
    }

    var isComplete: Bool {
        bot != nil && !project.isEmpty && !instruction.allSatisfy(\.isWhitespace)
    }
}

/// Edits a schedule, or makes a new one. Rust closes it when the draft is saved.
struct ScheduleEditor: View {
    let latest: () -> ScheduleSheet
    let send: (Action) -> Void
    @State private var choices: Choices
    /// The draft that is being saved.
    @State private var saving: String?
    @State private var problem: String?

    init(sheet: ScheduleSheet, latest: @escaping () -> ScheduleSheet, send: @escaping (Action) -> Void) {
        self.latest = latest
        self.send = send
        _choices = State(initialValue: Choices(sheet))
    }

    private var sheet: ScheduleSheet { latest() }
    private var item: ScheduleItem? { sheet.item }
    private var project: ScheduleProject? { sheet.projects.first { $0.id == choices.project } }
    private var agent: ScheduleAgent? { sheet.agents.first { $0.id == choices.agent } }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            Text(item == nil ? L10n.schedulesNew : L10n.schedulesEdit)
                .textRole(.heading, weight: .semibold)
                .padding(.horizontal, Spacing.section)
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.section) {
                    if let problem = item?.problem { Problem(problem) }
                    work
                    time
                    means
                    if let item { history(item) }
                }
                .padding(.horizontal, Spacing.section)
                .padding(.vertical, Spacing.small)
            }
            .focusSection()
            .frame(height: contentHeight)
            if let problem { Problem(problem).padding(.horizontal, Spacing.section) }
            buttons
        }
        .padding(.vertical, Spacing.section)
        .frame(width: sheetWidth)
        .onChange(of: sheet.refused) { _, refused in
            guard let refused, refused.draft == saving else { return }
            saving = nil
            problem = refused.problem
        }
    }

    private func leave() { send(.closeSchedule(sheet: sheet.id)) }

    private var work: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            FormSection(nil) {
                SettingsRow(L10n.schedulesProject, description: project?.problem) {
                    Picker(L10n.schedulesProject, selection: $choices.project) {
                        if project == nil { Text(L10n.schedulesGoneProject).tag(choices.project) }
                        ForEach(sheet.projects, id: \.id) { Text(verbatim: $0.name).tag($0.id) }
                    }
                    .fixedSize()
                }
                SettingsRow(L10n.schedulesBot, description: bots.isEmpty ? L10n.schedulesNoBots : nil) {
                    Picker(L10n.schedulesBot, selection: $choices.bot) {
                        if let bot = choices.bot {
                            if !bots.contains(bot) { Text(verbatim: bot.folder).tag(Choices.Bot?.some(bot)) }
                        } else {
                            Text(verbatim: "–").tag(Choices.Bot?.none)
                        }
                        ForEach(project?.bots ?? [], id: \.choice) { bot in
                            Label { Text(verbatim: bot.bot.name) } icon: { Image(systemName: bot.bot.symbol) }
                                .tag(Choices.Bot?.some(bot.choice))
                        }
                    }
                    .fixedSize()
                }
            }
            .onChange(of: choices.project) {
                if let bot = choices.bot, bot.isOfProject, !bots.contains(bot) { choices.bot = nil }
            }
            Text(L10n.schedulesInstruction).textRole(.body, weight: .semibold)
            TextArea(L10n.schedulesInstruction, text: $choices.instruction, placeholder: L10n.schedulesInstructionPlaceholder)
        }
    }

    private var bots: [Choices.Bot] { project?.bots.map(\.choice) ?? [] }

    private var time: some View {
        FormSection(nil) {
            SettingsRow(L10n.schedulesWhen) {
                Picker(L10n.schedulesWhen, selection: $choices.when) {
                    ForEach(Choices.When.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                .fixedSize()
            }
            if choices.when == .weekly {
                SettingsRow(L10n.schedulesDay) {
                    Picker(L10n.schedulesDay, selection: $choices.day) {
                        ForEach(UInt32(0) ..< 7, id: \.self) { Text(verbatim: weekday($0)).tag($0) }
                    }
                    .fixedSize()
                }
            }
            if choices.when == .hourly {
                SettingsRow(L10n.schedulesMinute) {
                    Picker(L10n.schedulesMinute, selection: $choices.minute) {
                        ForEach(UInt32(0) ..< minutesPerHour, id: \.self) { Text(verbatim: twoDigits($0)).tag($0) }
                    }
                    .fixedSize()
                }
            } else {
                SettingsRow(L10n.schedulesTime) {
                    DatePicker(L10n.schedulesTime, selection: timeOfDay, displayedComponents: .hourAndMinute)
                        // With a stepper, the end of the time is cut off.
                        .datePickerStyle(.field)
                        .fixedSize()
                }
            }
        }
    }

    private var timeOfDay: Binding<Date> {
        Binding { date(at: choices.at) } set: { new in
            let parts = Calendar.current.dateComponents([.hour, .minute], from: new)
            choices.at = UInt32(parts.hour ?? 0) * minutesPerHour + UInt32(parts.minute ?? 0)
        }
    }

    private var means: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            FormSection(nil) {
                SettingsRow(L10n.agentTitle, description: agent?.problem) {
                    Picker(L10n.agentTitle, selection: $choices.agent) {
                        if agent == nil { Text(verbatim: item?.agentName ?? choices.agent).tag(choices.agent) }
                        ForEach(sheet.agents, id: \.id) { Text(verbatim: $0.name).tag($0.id) }
                    }
                    .fixedSize()
                }
                SettingsRow(L10n.modelTitle) {
                    Picker(L10n.modelTitle, selection: $choices.model) {
                        Text(L10n.modelDefault).tag(String?.none)
                        if let model = choices.model, !models.contains(where: { $0.id == model }) {
                            Text(verbatim: model).tag(String?.some(model))
                        }
                        ForEach(models, id: \.id) { Text(verbatim: $0.name).tag(String?.some($0.id)) }
                    }
                    .fixedSize()
                }
                if !efforts.isEmpty || choices.effort != nil {
                    SettingsRow(L10n.effortTitle) {
                        Picker(L10n.effortTitle, selection: $choices.effort) {
                            Text(L10n.effortDefault).tag(String?.none)
                            if let effort = choices.effort, !efforts.contains(where: { $0.id == effort }) {
                                Text(verbatim: effort).tag(String?.some(effort))
                            }
                            ForEach(efforts, id: \.id) { Text(verbatim: $0.name).tag(String?.some($0.id)) }
                        }
                        .fixedSize()
                    }
                }
                SettingsRow(L10n.modeTitle) {
                    Picker(L10n.modeTitle, selection: $choices.mode) {
                        ForEach(modes, id: \.self) { Text($0.title).tag($0) }
                    }
                    .fixedSize()
                }
            }
            .onChange(of: choices.agent) {
                (choices.model, choices.effort) = (agent?.model, agent?.effort)
                if !modes.contains(choices.mode) { choices.mode = .ask }
            }
            .onChange(of: choices.model) {
                if !efforts.contains(where: { $0.id == choices.effort }) { choices.effort = nil }
            }
            switch choices.mode {
            case .auto where refusesAuto: Problem(L10n.schedulesAutoWithBot(agent: agent?.name ?? choices.agent))
            case .ask, .acceptEdits: Note(L10n.schedulesAskWarning)
            case .auto, .full: EmptyView()
            }
        }
    }

    private var models: [ModelItem] { agent?.models ?? [] }
    private var efforts: [EffortItem] { agent?.efforts.first { $0.model == choices.model }?.efforts ?? [] }
    private var modes: [AgentMode] { agent?.modes ?? [choices.mode] }
    private var refusesAuto: Bool { project?.refusesAuto.contains(choices.agent) ?? false }

    private func history(_ item: ScheduleItem) -> some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            HStack {
                Text(L10n.schedulesRuns).textRole(.body, weight: .semibold).accessibilityAddTraits(.isHeader)
                Spacer()
                Button(L10n.schedulesRunNow, systemImage: "play.fill") { send(.runSchedule(schedule: item.id)) }
                    .buttonStyle(.normal)
                    .disabled(item.isBusy)
            }
            if item.runs.isEmpty {
                Note(L10n.schedulesNoRuns)
            } else {
                Card {
                    VStack(spacing: 0) {
                        ForEach(Array(item.runs.enumerated()), id: \.offset) { index, run in
                            if index > 0 { Divider() }
                            RunRow(run: run) { session in
                                leave()
                                send(.selectSession(session: session))
                            }
                        }
                    }
                }
            }
            if item.sessions > 0 { sessions(item) }
        }
    }

    private func sessions(_ item: ScheduleItem) -> some View {
        HStack {
            Note(L10n.schedulesSessions(count: Int(item.sessions)))
            Spacer()
            if item.checksWorktrees { ChecksWorktrees() }
            Button(L10n.schedulesTidy) { send(.tidySchedule(schedule: item.id)) }
                .buttonStyle(.normal)
                .disabled(item.checksWorktrees)
        }
    }

    private var buttons: some View {
        HStack(spacing: Spacing.standard) {
            if let item {
                Button(L10n.schedulesDelete) { send(.deleteSchedule(schedule: item.id)) }.buttonStyle(.destructive)
            }
            Spacer()
            Button(L10n.dialogCancel, action: leave)
                .buttonStyle(.normal)
                .keyboardShortcut(.cancelAction)
            Button(L10n.botsEditorSave, action: save)
                .buttonStyle(.primary)
                .keyboardShortcut(.defaultAction)
                .disabled(saving != nil || !choices.isComplete)
        }
        .controlSize(.large)
        .padding(.horizontal, Spacing.section)
    }

    /// The editor stays until it is written.
    private func save() {
        guard let bot = choices.bot else { return }
        let id = UUID().uuidString
        saving = id
        problem = nil
        send(.saveSchedule(draft: ScheduleDraft(
            id: id, schedule: item?.id, bot: bot.folder, isOfProject: bot.isOfProject, project: choices.project,
            instruction: choices.instruction, trigger: choices.trigger, agent: choices.agent, model: choices.model,
            effort: choices.effort, mode: choices.mode
        )))
    }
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
            Image(systemName: run.result.symbol)
                .foregroundStyle(run.result.color)
                .frame(width: Sizing.icon)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Spacing.tight) {
                Text(run.text).textRole(.body)
                Text(verbatim: [time, cause].compactMap { $0 }.joined(separator: " · "))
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

    private var cause: String? {
        run.byHand ? L10n.schedulesByHand : nil
    }
}

private struct Note: View {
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

extension ScheduleBot {
    fileprivate var choice: Choices.Bot { Choices.Bot(folder: bot.id, isOfProject: isOfProject) }
}

extension ScheduleRun {
    fileprivate var text: String {
        switch result {
        case .running: L10n.schedulesResultRunning
        case .waits: L10n.schedulesResultWaits
        case .booked: L10n.schedulesResultBooked
        case .done: L10n.schedulesResultDone
        case .failed: L10n.schedulesResultFailed
        case .stopped: L10n.schedulesResultStopped
        case .interrupted: L10n.schedulesResultInterrupted
        case .limited: L10n.schedulesResultLimited
        case .skipped: L10n.schedulesResultSkipped(count: Int(times))
        case .skippedWaiting: L10n.schedulesSkippedWaiting(count: Int(times))
        case .skippedInUse: L10n.schedulesSkippedInUse(count: Int(times))
        }
    }
}

extension RunResult {
    fileprivate var symbol: String {
        switch self {
        case .running: "circle.dotted"
        case .waits: "hand.raised.fill"
        case .done: "checkmark.circle.fill"
        case .failed: "xmark.octagon.fill"
        case .stopped, .interrupted: "stop.circle"
        case .booked, .limited: "gauge.with.dots.needle.100percent"
        case .skipped, .skippedWaiting, .skippedInUse: "forward.end"
        }
    }

    fileprivate var color: Color {
        switch self {
        case .waits: ColorRole.warning
        case .done: ColorRole.success
        case .failed: ColorRole.danger
        case .running, .booked, .stopped, .interrupted, .limited, .skipped, .skippedWaiting, .skippedInUse:
            ColorRole.secondaryText
        }
    }
}

extension ScheduleTrigger {
    fileprivate var text: String {
        switch self {
        case let .hourly(minute): L10n.schedulesWhenHourly(minute: twoDigits(minute))
        case let .daily(at): L10n.schedulesWhenDaily(time: clock(at))
        case let .weekdays(at): L10n.schedulesWhenWeekdays(time: clock(at))
        case let .weekly(day, at): L10n.schedulesWhenWeekly(day: weekday(day), time: clock(at))
        case .unknown: L10n.schedulesWhenUnknown
        }
    }
}

private func twoDigits(_ number: UInt32) -> String { String(format: "%02u", number) }

/// Today at this many minutes after midnight.
private func date(at minutes: UInt32) -> Date {
    let time = (hour: Int(minutes / minutesPerHour), minute: Int(minutes % minutesPerHour))
    return Calendar.current.date(bySettingHour: time.hour, minute: time.minute, second: 0, of: Date()) ?? Date()
}

private func clock(_ minutes: UInt32) -> String {
    DateFormatter.localizedString(from: date(at: minutes), dateStyle: .none, timeStyle: .short)
}

/// The name of a day counted from Monday; the system counts from Sunday.
private func weekday(_ day: UInt32) -> String {
    let names = DateFormatter().standaloneWeekdaySymbols ?? []
    let index = (Int(day) + 1) % 7
    return names.indices.contains(index) ? names[index] : ""
}
