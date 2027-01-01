// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

private let sheetWidth: CGFloat = 580
/// The content scrolls beyond this height.
private let contentHeight: CGFloat = 460

/// What the user chose, before it is saved.
private struct Choices: Equatable {
    enum When: CaseIterable {
        case days, interval, once

        var title: String {
            switch self {
            case .days: L10n.schedulesRepeatDays
            case .interval: L10n.schedulesRepeatInterval
            case .once: L10n.schedulesRepeatOnce
            }
        }
    }

    var project = ""
    /// Without one the agent works alone.
    var bot: BotChoice?
    var instruction = ""
    var place = SchedulePlace.worktree
    var when = When.days
    var days: Set<UInt32> = []
    var at: UInt32 = 0
    var apart: UInt32 = 0
    var moment = Date.distantPast
    var agent = ""
    var model: String?
    var effort: String?
    var mode = AgentMode.auto

    init(_ sheet: ScheduleSheet) {
        // The first is taken last, and so is the way that is chosen.
        for trigger in sheet.firstTimes.reversed() { take(trigger) }
        guard let item = sheet.item else {
            project = sheet.project ?? sheet.projects.first?.id ?? ""
            bot = sheet.bot
            begin(with: sheet.agents.first { $0.id == sheet.defaultAgent }, sheet.defaultAgent)
            take(meansToBegin(in: sheet), in: sheet)
            return
        }
        project = item.project
        bot = item.bot?.choice
        instruction = item.instruction
        place = item.place
        agent = item.agent
        model = item.model
        effort = item.effort
        mode = item.mode
        take(item.trigger)
    }

    private mutating func take(_ trigger: ScheduleTrigger) {
        switch trigger {
        case let .every(minutes): (when, apart) = (.interval, minutes)
        case let .days(days, at): (when, self.days, self.at) = (.days, Set(days), at)
        case let .once(at): (when, moment) = (.once, Date(timeIntervalSince1970: Double(at)))
        case .unknown: break
        }
    }

    private mutating func begin(with agent: ScheduleAgent?, _ id: String) {
        self.agent = id
        guard let agent else { return }
        (model, effort, mode) = (agent.model, agent.effort, agent.mode)
    }

    private var means: ScheduleMeans { ScheduleMeans(agent: agent, model: model, effort: effort) }

    /// What the chosen bot works with, or else what a new schedule begins with.
    private func meansToBegin(in sheet: ScheduleSheet) -> ScheduleMeans {
        let bots = sheet.projects.first { $0.id == project }?.bots ?? []
        if let with = bots.first(where: { $0.choice == bot })?.with { return with }
        let agent = sheet.agents.first { $0.id == sheet.defaultAgent }
        return ScheduleMeans(agent: sheet.defaultAgent, model: agent?.model, effort: agent?.effort)
    }

    mutating func take(_ means: ScheduleMeans, in sheet: ScheduleSheet) {
        (agent, model, effort) = (means.agent, means.model, means.effort)
        let modes = sheet.agents.first { $0.id == agent }?.modes
        if let modes, !modes.contains(mode) { mode = .ask }
    }

    /// After another bot was chosen than in `old`. What the user chose themselves stays.
    mutating func follow(_ old: Choices, in sheet: ScheduleSheet) {
        guard sheet.item == nil, means == old.meansToBegin(in: sheet) else { return }
        take(meansToBegin(in: sheet), in: sheet)
    }

    var trigger: ScheduleTrigger {
        switch when {
        case .days: .days(days: days.sorted(), at: at)
        case .interval: .every(minutes: apart)
        case .once: .once(at: Int64(moment.timeIntervalSince1970))
        }
    }
}

/// Edits a schedule, or makes a new one. Rust closes it when the draft is saved.
struct ScheduleEditor: View {
    let latest: () -> ScheduleSheet
    /// The files of a bot, to agree to them.
    @Binding var agreement: BotSheet?
    let send: (Action) -> Void
    @State private var choices: Choices
    /// As it was opened.
    @State private var atFirst: Choices
    /// The user is asked whether what they changed is to go.
    @State private var asksToDiscard = false
    /// The draft that is being saved.
    @State private var saving: String?
    @State private var refused: ScheduleRefused?
    @Environment(\.isAway) private var isAway

    init(sheet: ScheduleSheet, latest: @escaping () -> ScheduleSheet, agreement: Binding<BotSheet?>, send: @escaping (Action) -> Void) {
        self.latest = latest
        _agreement = agreement
        self.send = send
        _atFirst = State(initialValue: Choices(sheet))
        _choices = _atFirst
    }

    private var sheet: ScheduleSheet { latest() }
    private var item: ScheduleItem? { sheet.item }
    private var project: ScheduleProject? { sheet.projects.first { $0.id == choices.project } }
    private var agent: ScheduleAgent? { sheet.agents.first { $0.id == choices.agent } }

    private var isChanged: Bool { choices != atFirst }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            Text(item == nil ? L10n.schedulesNew : L10n.schedulesEdit)
                .textRole(.heading, weight: .semibold)
                .padding(.horizontal, Spacing.section)
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.section) {
                    if let problem = item?.problem { Problem(problem) }
                    instruction
                    work
                    time
                    means
                }
                .padding(.horizontal, Spacing.section)
                .padding(.vertical, Spacing.small)
            }
            .focusSection()
            .frame(height: contentHeight)
            if let refused, refused.part == nil { Problem(refused.problem).padding(.horizontal, Spacing.section) }
            buttons
        }
        .padding(.vertical, Spacing.section)
        .frame(width: sheetWidth)
        .onChange(of: isAway) { saving = nil }
        .onChange(of: sheet.refused) { _, refused in
            guard let refused, refused.draft == saving else { return }
            saving = nil
            self.refused = refused
        }
        .onChange(of: choices) { old, new in
            refused = nil
            if (old.bot, old.project) != (new.bot, new.project) { choices.follow(old, in: sheet) }
        }
        .holdsText(isChanged)
        .asksToDiscard(isPresented: $asksToDiscard, discard: leave)
        .sheet(item: $agreement) { shown in
            BotAgreement(sheet: shown, project: sheet.projects.first { $0.id == shown.project }?.name ?? "", send: send)
        }
    }

    /// Why the draft was not saved, below what the user can change about that.
    @ViewBuilder
    private func refusal(_ parts: SchedulePart...) -> some View {
        if let refused, let part = refused.part, parts.contains(part) { Problem(refused.problem) }
    }

    private func cancel() {
        if isChanged { asksToDiscard = true } else { leave() }
    }

    private func leave() { send(.closeSchedule(sheet: sheet.id)) }

    private var instruction: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            Text(L10n.schedulesInstruction).textRole(.body, weight: .semibold)
            TextArea(L10n.schedulesInstruction, text: $choices.instruction, placeholder: L10n.schedulesInstructionPlaceholder)
            refusal(.instruction)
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
                SettingsRow(L10n.schedulesPlace, description: choices.place == .folder ? L10n.schedulesPlaceFolderNote : L10n.schedulesPlaceWorktreeNote) {
                    Picker(L10n.schedulesPlace, selection: $choices.place) {
                        Text(L10n.schedulesPlaceWorktree).tag(SchedulePlace.worktree)
                        Text(L10n.schedulesPlaceFolder).tag(SchedulePlace.folder)
                    }
                    .fixedSize()
                }
                SettingsRow(L10n.schedulesBot, description: needsReview ? L10n.schedulesBotOfProject : nil) {
                    Picker(L10n.schedulesBot, selection: $choices.bot) {
                        Text(L10n.schedulesBotNone).tag(BotChoice?.none)
                        if let bot = choices.bot, !bots.contains(bot) {
                            Text(verbatim: bot.folder).tag(BotChoice?.some(bot))
                        }
                        ForEach(project?.bots ?? [], id: \.choice) { bot in
                            Label { Text(verbatim: bot.name) } icon: { Image(systemName: bot.bot.symbol.name) }
                                .tag(BotChoice?.some(bot.choice))
                        }
                    }
                    .fixedSize()
                }
            }
            .onChange(of: choices.project) {
                // A folder of the same name has another bot there.
                if choices.bot?.isOfProject == true { choices.bot = nil }
            }
            if needsReview, let bot = choices.bot {
                Button(L10n.schedulesReview) { send(.reviewChosenBot(project: choices.project, bot: bot.folder)) }
                    .buttonStyle(.normal)
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            if project?.needsFolder == true, choices.place == .worktree {
                Problem(L10n.schedulesPlaceNeeded)
            } else {
                refusal(.project, .place)
            }
        }
    }

    private var bots: [BotChoice] { project?.bots.map(\.choice) ?? [] }

    /// It comes with the repository, and the user has not agreed to its files, or to these.
    private var needsReview: Bool {
        guard let chosen = project?.bots.first(where: { $0.choice == choices.bot }) else { return false }
        let isKnownToWait = item.map { $0.canReview && $0.project == choices.project && $0.bot?.choice == choices.bot }
        return !chosen.isAgreed || isKnownToWait == true
    }

    private var time: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            FormSection(nil) {
                SettingsRow(L10n.schedulesWhen) {
                    Picker(L10n.schedulesWhen, selection: $choices.when) {
                        ForEach(Choices.When.allCases, id: \.self) { Text($0.title).tag($0) }
                    }
                    .fixedSize()
                }
                switch choices.when {
                case .days:
                    SettingsRow(L10n.schedulesDay) { DayPicker(days: $choices.days) }
                    SettingsRow(L10n.schedulesTime) {
                        DatePicker(L10n.schedulesTime, selection: timeOfDay, displayedComponents: .hourAndMinute)
                            // With a stepper, the end of the time is cut off.
                            .datePickerStyle(.field)
                            .fixedSize()
                    }
                case .interval:
                    SettingsRow(L10n.schedulesInterval, description: L10n.schedulesIntervalNote(minutes: Int(sheet.leastApart))) {
                        IntervalPicker(minutes: $choices.apart, least: sheet.leastApart, most: sheet.mostApart)
                    }
                case .once:
                    SettingsRow(L10n.schedulesDate, description: isOver ? L10n.schedulesOnceOff : L10n.schedulesOnceNote) {
                        DatePicker(L10n.schedulesDate, selection: $choices.moment, displayedComponents: [.date, .hourAndMinute])
                            .datePickerStyle(.field)
                            .fixedSize()
                    }
                }
            }
            refusal(.time)
        }
    }

    /// It stays off as long as the user leaves its time as it is.
    private var isOver: Bool {
        guard let item else { return false }
        return item.isPast && !item.on && item.trigger == choices.trigger
    }

    private var timeOfDay: Binding<Date> {
        Binding { timeOfToday(choices.at) } set: { new in
            let parts = Calendar.current.dateComponents([.hour, .minute], from: new)
            choices.at = UInt32(parts.hour ?? 0) * minutesPerHour + UInt32(parts.minute ?? 0)
        }
    }

    private var means: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            FormSection(nil) {
                SettingsRow(L10n.agentTitle, description: agent.flatMap { problem(of: $0) }) {
                    Picker(L10n.agentTitle, selection: agentID) {
                        if agent == nil { Text(verbatim: item?.agentName ?? choices.agent).tag(choices.agent) }
                        ForEach(sheet.agents, id: \.id) { agent in
                            // As a button, the second text stands below the first.
                            Button {} label: {
                                Text(verbatim: agent.name)
                                if let problem = problem(of: agent) { Text(verbatim: problem) }
                            }
                            .tag(agent.id)
                            .selectionDisabled(problem(of: agent) != nil)
                        }
                    }
                    .fixedSize()
                }
                SettingsRow(L10n.modelTitle) {
                    Picker(L10n.modelTitle, selection: modelID) {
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
            switch choices.mode {
            case _ where isModeRefused:
                Problem(L10n.schedulesModeWithBot(mode: choices.mode.title, agent: agent?.name ?? choices.agent))
            case .ask, .acceptEdits: Note(L10n.schedulesAskWarning)
            case .auto, .full: EmptyView()
            }
            refusal(.agent, .mode)
        }
    }

    /// Another agent has other models, efforts and modes.
    private var agentID: Binding<String> {
        Binding { choices.agent } set: { id in
            guard id != choices.agent else { return }
            let agent = sheet.agents.first { $0.id == id }
            choices.take(ScheduleMeans(agent: id, model: agent?.model, effort: agent?.effort), in: sheet)
        }
    }

    private var modelID: Binding<String?> {
        Binding { choices.model } set: { model in
            guard model != choices.model else { return }
            let efforts = agent?.efforts.first { $0.model == model }?.efforts ?? []
            choices.model = model
            if !efforts.contains(where: { $0.id == choices.effort }) { choices.effort = nil }
        }
    }

    /// Why the agent cannot be chosen.
    private func problem(of agent: ScheduleAgent) -> String? {
        (choices.bot == nil ? nil : agent.botProblem) ?? agent.problem
    }

    private var models: [ModelItem] { agent?.models ?? [] }
    private var efforts: [EffortItem] { agent?.efforts.first { $0.model == choices.model }?.efforts ?? [] }
    private var modes: [AgentMode] { agent?.modes ?? [choices.mode] }
    private var isModeRefused: Bool {
        let refused = choices.place == .folder ? project?.refusedModesInFolder : project?.refusedModes
        return refused?.contains {
            $0.agent == choices.agent && $0.mode == choices.mode && (choices.bot != nil || $0.withoutBot)
        } ?? false
    }

    private var buttons: some View {
        HStack(spacing: Spacing.standard) {
            if let item {
                Button(L10n.schedulesDelete) { send(.deleteSchedule(schedule: item.id)) }.buttonStyle(.destructive).disabled(isAway)
            }
            Spacer()
            Button(L10n.dialogCancel, action: cancel)
                .buttonStyle(.normal)
                .keyboardShortcut(.cancelAction)
            Button(L10n.botsEditorSave, action: save)
                .buttonStyle(.primary)
                .keyboardShortcut(.defaultAction)
                .disabled(saving != nil || isAway)
        }
        .controlSize(.large)
        .padding(.horizontal, Spacing.section)
    }

    /// The editor stays until it is written.
    private func save() {
        let id = UUID().uuidString
        saving = id
        refused = nil
        send(.saveSchedule(draft: ScheduleDraft(
            id: id, schedule: item?.id, bot: choices.bot, project: choices.project,
            instruction: choices.instruction, place: choices.place, trigger: choices.trigger, agent: choices.agent, model: choices.model,
            effort: choices.effort, mode: choices.mode
        )))
    }
}

/// The days of the week to choose from, each a button that is on or off.
private struct DayPicker: View {
    @Binding var days: Set<UInt32>

    var body: some View {
        HStack(spacing: Spacing.small) {
            ForEach(weekFromMonday, id: \.self) { day in
                let isOn = days.contains(day)
                Button { toggle(day) } label: {
                    Text(verbatim: weekday(day, in: DateFormatter().veryShortStandaloneWeekdaySymbols))
                        .textRole(.body, weight: isOn ? .semibold : .regular)
                        .foregroundStyle(isOn ? ColorRole.page : ColorRole.secondaryText)
                        .frame(width: Sizing.toolbarButton, height: Sizing.toolbarButton)
                        .background { Circle().fill(isOn ? AnyShapeStyle(ColorRole.text) : AnyShapeStyle(Fill.hover)) }
                        .contentShape(.circle)
                }
                .buttonStyle(.bare(radius: Sizing.toolbarButton / 2, ring: .around))
                .accessibilityRepresentation {
                    Toggle(isOn: Binding { days.contains(day) } set: { _ in toggle(day) }) {
                        Text(verbatim: weekday(day, in: DateFormatter().standaloneWeekdaySymbols))
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.schedulesDay)
    }

    private func toggle(_ day: UInt32) { days.formSymmetricDifference([day]) }
}

/// So many hours and minutes. Offers only what is between `least` and `most`.
private struct IntervalPicker: View {
    @Binding var minutes: UInt32
    let least: UInt32
    let most: UInt32

    var body: some View {
        HStack(spacing: Spacing.standard) {
            Picker(L10n.schedulesIntervalHours, selection: hours) {
                ForEach(least / minutesPerHour ... most / minutesPerHour, id: \.self) { Text(verbatim: "\($0)").tag($0) }
            }
            .fixedSize()
            Text(L10n.schedulesIntervalHours).textRole(.body).accessibilityHidden(true)
            Picker(L10n.schedulesIntervalMinutes, selection: $minutes) {
                ForEach(range(of: minutes / minutesPerHour), id: \.self) { Text(verbatim: "\($0 % minutesPerHour)").tag($0) }
            }
            .fixedSize()
            Text(L10n.schedulesIntervalMinutes).textRole(.body).accessibilityHidden(true)
        }
    }

    /// The minutes stay unless they cannot be chosen with these hours.
    private var hours: Binding<UInt32> {
        Binding { minutes / minutesPerHour } set: { hours in
            let range = range(of: hours)
            minutes = min(max(hours * minutesPerHour + minutes % minutesPerHour, range.lowerBound), range.upperBound)
        }
    }

    private func range(of hours: UInt32) -> ClosedRange<UInt32> {
        let first = hours * minutesPerHour
        return max(first, least) ... min(first + minutesPerHour - 1, most)
    }
}

extension ScheduleBot {
    /// Told apart from another of that name.
    var name: String { named(bot.name, whose: origin) }

    fileprivate var choice: BotChoice { BotChoice(folder: bot.id, isOfProject: isOfProject) }
}
