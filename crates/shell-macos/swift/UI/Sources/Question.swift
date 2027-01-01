// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// Who asks, by name. The texts for each are their own, as only some names are in quotes.
enum Speaker {
    case agent(String), bot(String), worker(String)

    /// `asker` is `nil` for the session's own agent.
    init(_ asker: Asker?, in session: SessionHeader) {
        self = if let asker {
            asker.isWorker ? .worker(asker.name) : .bot(asker.name)
        } else {
            session.bot.map { .bot($0.name) } ?? .agent(session.agent)
        }
    }
}

/// The agent's questions, each with its choices and a field for another answer.
struct QuestionCard: View {
    let inquiry: InquiryItem
    let speaker: Speaker
    let session: String
    /// What is filled in, once Rust told of it.
    let state: InquiryState?
    /// The question whose choices the keys take, if it is one of these.
    let current: Int?
    let turn: QuestionTurn?
    /// What is in the field for another answer, by the index of its question.
    let own: (Int) -> Binding<String>
    /// Gets whether the keyboard is in a question.
    let onFocus: (QuestionSpot, Bool) -> Void
    let send: (Action) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.large) {
            HStack(spacing: Spacing.standard) {
                Image(systemName: "questionmark.bubble")
                    .foregroundStyle(ColorRole.accent)
                    .accessibilityHidden(true)
                Text(title)
                    .textRole(.listRow, weight: .semibold)
            }
            ForEach(inquiry.questions.indices, id: \.self) { index in
                QuestionView(question: inquiry.questions[index], answer: answer(index), isCurrent: index == current, turn: turn.flatMap { $0.at == spot(index) ? $0.count : nil }, own: own(index)) {
                    send(.takeChoice(session: session, at: spot(index), choice: UInt32($0)))
                } focus: {
                    onFocus(spot(index), $0)
                } submit: { submit() } submitAll: {
                    send(.submitAnswers(session: session, of: nil))
                }
                .id(spot(index).key)
            }
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.questionSkip) {
                    send(.answerQuestions(session: session, errand: inquiry.spot.errand, inquiry: inquiry.id, answers: nil))
                }
                    .buttonStyle(.normal)
                Button(L10n.questionAnswer, action: submit)
                    .buttonStyle(.primary)
                    .disabled(state?.isComplete != true)
            }
            .controlSize(.large)
        }
        .padding(Spacing.large)
        .surface(.card, in: RoundedRectangle.rounded(Radius.floating))
        .accessibilityElement(children: .contain)
    }

    private var title: String {
        switch speaker {
        case let .agent(name): L10n.questionTitle(agent: name)
        case let .bot(name): L10n.questionTitleBot(bot: name)
        case let .worker(name): L10n.questionTitleWorker(worker: name)
        }
    }

    private func answer(_ index: Int) -> WrittenAnswer {
        guard let answers = state?.answers, answers.indices.contains(index) else { return WrittenAnswer(choices: [], own: "", usesOwn: false) }
        return answers[index]
    }

    private func spot(_ index: Int) -> QuestionSpot { QuestionSpot(of: inquiry.spot, question: UInt32(index)) }

    /// Does nothing while a question has no answer.
    private func submit() { send(.submitAnswers(session: session, of: inquiry.spot)) }
}

/// The keyboard is to go to a question. The `count` tells one time from another.
struct QuestionTurn: Equatable {
    let at: QuestionSpot
    let count: Int
}

extension QuestionSpot {
    /// The agent and a bot may give two inquiries the same ID.
    var key: String { "\(of.errand ?? "")/\(of.inquiry)/\(question)" }
}

extension InquiryItem {
    var spot: InquiryKey { InquiryKey(errand: asker?.errand, inquiry: id) }
}

private struct QuestionView: View {
    let question: QuestionItem
    let answer: WrittenAnswer
    /// The keys with a number take its choices.
    let isCurrent: Bool
    /// Changes when the keyboard is to come to the choices.
    let turn: Int?
    @Binding var own: String
    let take: (Int) -> Void
    /// Gets whether the keyboard is anywhere in it.
    let focus: (Bool) -> Void
    let submit: () -> Void
    /// Answers as Return in the message field does.
    let submitAll: () -> Void
    /// The choices are one stop for Tab, also while that goes only to fields.
    @FocusState private var isAtChoices: Bool
    @State private var highlighted = 0
    /// Space was pressed, and VoiceOver is to say what it did.
    @State private var isTaking = false
    @State private var isTyping = false

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.standard) {
            if !caption.isEmpty {
                Text(caption)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
            }
            Text(question.text)
                .textRole(.listRow)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            VStack(spacing: Spacing.tight) {
                ForEach(question.choices.indices, id: \.self) { index in
                    let isTaken = answer.choices.contains(UInt32(index))
                    ChoiceRow(choice: question.choices[index], mark: mark(isTaken), isTaken: isTaken, keys: isCurrent ? ChoiceShortcut.text(index + 1) : nil) {
                        take(index)
                    }
                    .listStop(ListStop(isCurrent: isAtChoices && highlighted == index, reveals: true) {})
                }
            }
            // Beside the choices, so that each of them stays an element of its own.
            .background {
                if !question.choices.isEmpty {
                    Color.clear
                        .focusable(interactions: .edit)
                        .focused($isAtChoices)
                        .focusEffectDisabled()
                        .onKeyPress(phases: [.down, .repeat], action: press)
                        .allowsHitTesting(false)
                        .accessibilityElement()
                        .accessibilityLabel(question.text)
                        .accessibilityValue(spoken(highlighted))
                        .accessibilityHint(L10n.questionChoicesHint)
                }
            }
            HStack(spacing: Spacing.standard) {
                Image(systemName: mark(answer.usesOwn))
                    .foregroundStyle(answer.usesOwn ? ColorRole.accent : ColorRole.secondaryText)
                    .frame(width: Sizing.icon)
                    .accessibilityHidden(true)
                InputField(L10n.questionOwn, text: $own, placeholder: L10n.questionOwn, onSubmit: submit, onFocus: { isTyping = $0 })
            }
            .padding(.horizontal, Spacing.standard)
        }
        .accessibilityElement(children: .contain)
        .onChange(of: isTyping || isAtChoices) { focus($1) }
        .onChange(of: isAtChoices) { if $1 { highlighted = answer.choices.first.map(Int.init) ?? 0 } }
        .onChange(of: turn) { if $1 != nil { isAtChoices = true } }
        .onChange(of: answer.choices) {
            if isTaking { say(highlighted) }
            isTaking = false
        }
    }

    private func press(_ press: KeyPress) -> KeyPress.Result {
        guard press.modifiers.isDisjoint(with: [.command, .control, .option, .shift]) else { return .ignored }
        let isHeld = press.phase == .repeat
        switch press.key {
        case .upArrow: highlight(highlighted - 1)
        case .downArrow: highlight(highlighted + 1)
        case .space:
            if !isHeld {
                isTaking = true
                take(highlighted)
            }
        case .return: if !isHeld { submitAll() }
        case .escape: MessageEditor.focusChat()
        default: return .ignored
        }
        return .handled
    }

    private func highlight(_ index: Int) {
        guard question.choices.indices.contains(index) else { return }
        highlighted = index
        say(index)
    }

    private func say(_ index: Int) { AccessibilityNotification.Announcement(spoken(index)).post() }

    private func spoken(_ index: Int) -> String {
        guard question.choices.indices.contains(index) else { return "" }
        let label = question.choices[index].label
        return answer.choices.contains(UInt32(index)) ? L10n.questionChoiceTaken(choice: label) : label
    }

    private var caption: String {
        [question.header, question.multiple ? L10n.questionSeveral : ""].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private func mark(_ isTaken: Bool) -> String {
        if question.multiple { return isTaken ? "checkmark.square.fill" : "square" }
        return isTaken ? "largecircle.fill.circle" : "circle"
    }
}

private struct ChoiceRow: View {
    let choice: ChoiceItem
    let mark: String
    let isTaken: Bool
    /// Those that take it, if they do now.
    let keys: String?
    let take: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: take) {
            HStack(alignment: .firstTextBaseline, spacing: Spacing.standard) {
                Image(systemName: mark)
                    .foregroundStyle(isTaken ? ColorRole.accent : ColorRole.secondaryText)
                    .frame(width: Sizing.icon)
                VStack(alignment: .leading, spacing: Spacing.tight) {
                    Text(choice.label).textRole(.body, weight: .medium)
                    if !choice.detail.isEmpty {
                        Text(choice.detail)
                            .textRole(.caption)
                            .foregroundStyle(ColorRole.secondaryText)
                    }
                }
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                if let keys {
                    Text(verbatim: keys)
                        .textRole(.caption)
                        .foregroundStyle(ColorRole.secondaryText)
                        .accessibilityHidden(true)
                }
            }
            .padding(Spacing.standard)
            .background {
                if hovered || isTaken { RoundedRectangle.rounded(Radius.row).fill(Fill.hover) }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.bare(radius: Radius.row, ring: .inside))
        .onHover { hovered = $0 }
        .accessibilityAddTraits(isTaken ? .isSelected : [])
    }
}
