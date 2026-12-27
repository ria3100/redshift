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

/// All schedules, or the one that is edited.
struct ScheduleScreen: View {
    private enum Page: Equatable {
        case list
        case new
        case edit(String)
    }

    let sheet: ScheduleSheet
    let latest: () -> ScheduleSheet
    let send: (Action) -> Void
    @State private var page = Page.list

    var body: some View {
        let sheet = latest()
        Group {
            switch page {
            case .list:
                ScheduleList(sheet: sheet, send: send, add: { page = .new }, edit: { page = .edit($0) })
            case .new:
                ScheduleEditor(sheet: sheet, item: nil, send: send) { page = .list }
            case let .edit(id):
                if let item = sheet.items.first(where: { $0.id == id }) {
                    ScheduleEditor(sheet: sheet, item: item, send: send) { page = .list }.id(id)
                } else {
                    // It was deleted.
                    Color.clear.frame(height: contentHeight).onAppear { page = .list }
                }
            }
        }
        .padding(.vertical, Spacing.section)
        .frame(width: sheetWidth)
    }
}

private struct ScheduleList: View {
    let sheet: ScheduleSheet
    let send: (Action) -> Void
    let add: () -> Void
    let edit: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            VStack(alignment: .leading, spacing: Spacing.standard) {
                Text(title).textRole(.heading, weight: .semibold).lineLimit(2)
                Note(L10n.schedulesHelp)
                if sheet.isLost { Problem(L10n.schedulesLostTitle + "\n" + L10n.schedulesLost) }
            }
            .padding(.horizontal, Spacing.section)
            Group {
                if sheet.items.isEmpty {
                    EmptyState(L10n.schedulesEmpty, symbol: "clock", message: L10n.schedulesEmptyMessage)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    ScrollView {
                        VStack(spacing: Spacing.standard) {
                            ForEach(sheet.items) { item in
                                ScheduleCell(item: item, send: send) { edit(item.id) }
                            }
                        }
                        .padding(.horizontal, Spacing.section)
                        .padding(.vertical, Spacing.small)
                    }
                }
            }
            .frame(height: contentHeight)
            HStack(spacing: Spacing.standard) {
                Button(L10n.schedulesAdd, systemImage: "plus", action: add)
                    .buttonStyle(.normal)
                    .disabled(sheet.projects.isEmpty)
                Spacer()
                Button(L10n.schedulesClose) { send(.closeSchedules(sheet: sheet.id)) }
                    .buttonStyle(.normal)
                    .keyboardShortcut(.cancelAction)
            }
            .controlSize(.large)
            .padding(.horizontal, Spacing.section)
        }
    }

    private var title: String {
        guard let folder = sheet.onlyBot else { return L10n.schedulesTitle }
        let choices = sheet.projects.first { sheet.onlyProject == nil || $0.id == sheet.onlyProject }?.bots ?? []
        let bot = choices.first { $0.bot.id == folder && $0.isOfProject == (sheet.onlyProject != nil) }?.bot
        return L10n.schedulesTitleOf(bot: bot?.name ?? folder)
    }
}

private struct ScheduleCell: View {
    let item: ScheduleItem
    let send: (Action) -> Void
    let edit: () -> Void

    var body: some View {
        let project = item.projectName ?? L10n.schedulesGoneProject
        VStack(alignment: .leading, spacing: Spacing.standard) {
            HStack(spacing: Spacing.standard) {
                Button(action: edit) {
                    HStack(alignment: .top, spacing: Spacing.standard) {
                        Image(systemName: item.bot.symbol)
                            .foregroundStyle(item.bot.tint.color)
                            .frame(width: Sizing.icon)
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: Spacing.tight) {
                            HStack(spacing: Spacing.small) {
                                Text(verbatim: item.bot.name).textRole(.body, weight: .semibold)
                                Text(verbatim: project)
                                    .textRole(.caption)
                                    .foregroundStyle(ColorRole.secondaryText)
                            }
                            .lineLimit(1)
                            Text(item.trigger.text).textRole(.body)
                            Text(status)
                                .textRole(.caption)
                                .foregroundStyle(ColorRole.secondaryText)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .disabled(!canEdit)
                .help(L10n.schedulesEdit)
                .accessibilityHint(L10n.schedulesEditNamed(bot: item.bot.name, project: project))
                Toggle(L10n.schedulesOnNamed(bot: item.bot.name, project: project), isOn: isOn)
                    .formSwitch()
            }
            if let problem = item.problem {
                Problem(problem)
                if item.canReview {
                    Button(L10n.schedulesReview) { send(.reviewScheduledBot(schedule: item.id)) }.buttonStyle(.normal)
                }
                if item.canTidy {
                    Button(L10n.schedulesTidy) { send(.tidySchedule(schedule: item.id)) }.buttonStyle(.normal)
                }
            } else if let reset = item.limitResetsAt {
                Label(
                    L10n.limitReached(time: shortTime(reset, in: .middleOfSentence)),
                    systemImage: "gauge.with.dots.needle.100percent"
                )
                .textRole(.caption)
                .foregroundStyle(ColorRole.secondaryText)
            }
        }
        .padding(Spacing.medium)
        .surface(.card, in: RoundedRectangle.rounded(Radius.panel))
        .contextMenu {
            Button(L10n.schedulesEdit, action: edit).disabled(!canEdit)
            Button(L10n.schedulesRunNow) { send(.runSchedule(schedule: item.id)) }.disabled(item.isBusy || !canEdit)
            Button(L10n.schedulesTidy) { send(.tidySchedule(schedule: item.id)) }.disabled(item.worktrees == 0)
            Divider()
            Button(L10n.schedulesDelete) { send(.deleteSchedule(schedule: item.id)) }
        }
    }

    /// Saving would replace a trigger that this version does not know.
    private var canEdit: Bool { item.trigger != .unknown }

    private var isOn: Binding<Bool> {
        Binding { item.on } set: { send(.setScheduleOn(schedule: item.id, on: $0)) }
    }

    private var status: String {
        var parts: [String] = []
        if !item.on {
            parts.append(L10n.schedulesOff)
        } else if item.isOwed {
            parts.append(L10n.schedulesOwed)
        } else if let next = item.next {
            parts.append(L10n.schedulesNext(time: shortTime(next)))
        }
        if let run = item.runs.first {
            parts.append(L10n.schedulesLast(result: run.text, time: shortTime(run.at, in: .middleOfSentence)))
        }
        return parts.joined(separator: "\n")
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

    init(_ sheet: ScheduleSheet, _ item: ScheduleItem?) {
        guard let item else {
            project = sheet.onlyProject ?? sheet.project ?? sheet.projects.first?.id ?? ""
            bot = sheet.onlyBot.map { Bot(folder: $0, isOfProject: sheet.onlyProject != nil) }
            agent = sheet.defaultAgent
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

private struct ScheduleEditor: View {
    let sheet: ScheduleSheet
    let item: ScheduleItem?
    let send: (Action) -> Void
    let leave: () -> Void
    @State private var choices: Choices
    /// The draft that is being saved.
    @State private var saving: String?
    @State private var problem: String?

    init(sheet: ScheduleSheet, item: ScheduleItem?, send: @escaping (Action) -> Void, leave: @escaping () -> Void) {
        self.sheet = sheet
        self.item = item
        self.send = send
        self.leave = leave
        _choices = State(initialValue: Choices(sheet, item))
    }

    private var project: ScheduleProject? { sheet.projects.first { $0.id == choices.project } }
    private var agent: ScheduleAgent? { sheet.agents.first { $0.id == choices.agent } }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            HStack(spacing: Spacing.standard) {
                IconButton(L10n.schedulesBack, symbol: "chevron.backward", action: leave)
                Text(item == nil ? L10n.schedulesNew : L10n.schedulesEdit).textRole(.heading, weight: .semibold)
            }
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
            .frame(height: contentHeight)
            if let problem { Problem(problem).padding(.horizontal, Spacing.section) }
            buttons
        }
        .onChange(of: sheet.saved) { _, saved in
            guard let saved, saved.draft == saving else { return }
            saving = nil
            problem = saved.problem
            if saved.problem == nil { leave() }
        }
    }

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
                (choices.model, choices.effort) = (nil, nil)
                if !modes.contains(choices.mode) { choices.mode = .ask }
            }
            .onChange(of: choices.model) { choices.effort = nil }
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
                                send(.closeSchedules(sheet: sheet.id))
                                send(.selectSession(session: session))
                            }
                        }
                    }
                }
            }
            if item.worktrees > 0 { worktrees(item) }
        }
    }

    private func worktrees(_ item: ScheduleItem) -> some View {
        HStack {
            Note(L10n.schedulesWorktrees(count: Int(item.worktrees)))
            Spacer()
            Button(L10n.schedulesTidy) { send(.tidySchedule(schedule: item.id)) }.buttonStyle(.normal)
        }
    }

    private var buttons: some View {
        HStack(spacing: Spacing.standard) {
            if let item {
                Button(L10n.schedulesDelete) { send(.deleteSchedule(schedule: item.id)) }.buttonStyle(.normal)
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

private struct Problem: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Label {
            Text(text).fixedSize(horizontal: false, vertical: true)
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
        case .skipped: "forward.end"
        }
    }

    fileprivate var color: Color {
        switch self {
        case .waits: ColorRole.warning
        case .done: ColorRole.success
        case .failed: ColorRole.danger
        case .running, .booked, .stopped, .interrupted, .limited, .skipped: ColorRole.secondaryText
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
