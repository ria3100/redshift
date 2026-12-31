// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import DesignSystem
import SwiftUI

/// What the user has filled in for one question.
struct AnswerDraft: Hashable {
    var choices: Set<Int> = []
    var own = ""
    /// `own` is part of the answer. It stays in its field when another choice is taken.
    var usesOwn = false

    init() {}

    init(_ written: WrittenAnswer) {
        choices = Set(written.choices.map(Int.init))
        own = written.own
        usesOwn = written.usesOwn
    }

    /// As it is now, also if it is no answer yet.
    var written: WrittenAnswer {
        WrittenAnswer(choices: choices.sorted().map(UInt32.init), own: own, usesOwn: usesOwn)
    }

    var isAnswer: Bool { !choices.isEmpty || !ownAnswer.isEmpty }

    var answer: QuestionAnswer {
        QuestionAnswer(choices: choices.sorted().map(UInt32.init), own: ownAnswer)
    }

    private var ownAnswer: String {
        usesOwn ? own.trimmingCharacters(in: .whitespacesAndNewlines) : ""
    }
}

/// The agent's questions, each with its choices and a field for another answer.
struct QuestionCard: View {
    let inquiry: InquiryItem
    let agent: String
    /// One for each question.
    @Binding var drafts: [AnswerDraft]
    /// Gets whether the keyboard is in a field for another answer.
    let onTyping: (Bool) -> Void
    /// Gets `nil` when the user skips.
    let answer: ([QuestionAnswer]?) -> Void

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
                QuestionView(question: inquiry.questions[index], draft: $drafts[index], onTyping: onTyping, submit: submit)
            }
            HStack(spacing: Spacing.standard) {
                Spacer()
                Button(L10n.questionSkip) { answer(nil) }
                    .buttonStyle(.normal)
                Button(L10n.questionAnswer, action: submit)
                    .buttonStyle(.primary)
                    .disabled(!isComplete)
            }
            .controlSize(.large)
        }
        .padding(Spacing.large)
        .surface(.card, in: RoundedRectangle.rounded(Radius.floating))
        .accessibilityElement(children: .contain)
    }

    private var title: String {
        if let asker = inquiry.asker, asker.isWorker { return L10n.questionTitleWorker(worker: asker.name) }
        return L10n.questionTitle(agent: agent)
    }

    private var isComplete: Bool { drafts.allSatisfy(\.isAnswer) }

    private func submit() {
        if isComplete { answer(drafts.map(\.answer)) }
    }
}

private struct QuestionView: View {
    let question: QuestionItem
    @Binding var draft: AnswerDraft
    let onTyping: (Bool) -> Void
    let submit: () -> Void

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
                    ChoiceRow(choice: question.choices[index], mark: mark(draft.choices.contains(index)), isTaken: draft.choices.contains(index)) {
                        take(index)
                    }
                }
            }
            HStack(spacing: Spacing.standard) {
                Image(systemName: mark(draft.usesOwn))
                    .foregroundStyle(draft.usesOwn ? ColorRole.accent : ColorRole.secondaryText)
                    .frame(width: Sizing.icon)
                    .accessibilityHidden(true)
                InputField(L10n.questionOwn, text: own, placeholder: L10n.questionOwn, onSubmit: submit, onFocus: onTyping)
            }
            .padding(.horizontal, Spacing.standard)
        }
        .accessibilityElement(children: .contain)
    }

    private var caption: String {
        [question.header, question.multiple ? L10n.questionSeveral : ""].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private var own: Binding<String> {
        Binding(get: { draft.own }, set: { text in
            guard text != draft.own else { return }
            draft.own = text
            draft.usesOwn = !text.isEmpty
            if draft.usesOwn, !question.multiple { draft.choices = [] }
        })
    }

    private func mark(_ isTaken: Bool) -> String {
        if question.multiple { return isTaken ? "checkmark.square.fill" : "square" }
        return isTaken ? "largecircle.fill.circle" : "circle"
    }

    private func take(_ index: Int) {
        if question.multiple {
            draft.choices.formSymmetricDifference([index])
        } else {
            draft.choices = [index]
            draft.usesOwn = false
        }
    }
}

private struct ChoiceRow: View {
    let choice: ChoiceItem
    let mark: String
    let isTaken: Bool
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
