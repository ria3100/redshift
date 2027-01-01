// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// How the state of a session, of a schedule's run and of an errand shows: a small dot and a short
// word, both in the color of what the state means.

import DesignSystem
import SwiftUI

private let dotSize: CGFloat = 7
private let blinkDuration: Double = 0.8
private let blinkMinOpacity: Double = 0.25

/// A state in words: a short one for a row, and all of it for the tooltip and VoiceOver.
struct StateText {
    let word: String
    let full: String

    init(_ word: String, full: String? = nil) {
        self.word = word
        self.full = full ?? word
    }

    var saysMore: Bool { full != word }
}

extension SessionItem {
    var stateText: StateText? {
        switch status {
        case .needsApproval:
            StateText(waitingFor != nil ? L10n.stateApproval : question != nil ? L10n.stateQuestion : L10n.stateWaiting)
        case .working: StateText(L10n.stateWorking)
        case .stopping: StateText(L10n.stateStopping)
        case .halfway: StateText(L10n.stateHalfway, full: L10n.rewindStatusUnfinished)
        case .failed: StateText(L10n.stateFailed)
        case .cutOff: StateText(L10n.stateCutOff)
        case .stuck: StateText(L10n.stateStuck, full: L10n.watchStatusStuck)
        case .awaitsPush: StateText(L10n.statePush, full: L10n.watchStatusPush)
        case .rewound: StateText(L10n.stateWatchPaused, full: L10n.watchStatusRewound)
        case .done: StateText(L10n.stateDone)
        case .returned: StateText(L10n.stateReturned, full: L10n.attentionReturned)
        case .pullEnded: StateText(L10n.statePullEnded, full: L10n.watchStatusEnded)
        case .booked: StateText(L10n.stateReset, full: L10n.limitStatusBooked)
        case .asksToResume: StateText(L10n.stateResume, full: L10n.limitStatusAsks)
        case .snoozed, .idle: nil
        }
    }
}

extension SessionItem {
    /// As the sidebar says it: the short word in English, and the user's language for the rest.
    var rowState: StateText? {
        guard let text = stateText else { return nil }
        let word: String? = switch status {
        case .needsApproval:
            waitingFor != nil ? L10n.sidebarStateApproval : question != nil ? L10n.sidebarStateQuestion : L10n.sidebarStateWaiting
        case .working: L10n.sidebarStateWorking
        case .stopping: L10n.sidebarStateStopping
        case .halfway: L10n.sidebarStateUnfinished
        case .failed: L10n.sidebarStateFailed
        case .cutOff: L10n.sidebarStateCutOff
        case .stuck: L10n.sidebarStateStuck
        case .awaitsPush: L10n.sidebarStatePush
        case .rewound: L10n.sidebarStatePaused
        case .done: L10n.sidebarStateDone
        case .returned: L10n.sidebarStateReturned
        case .pullEnded: L10n.sidebarStatePullEnded
        case .booked: L10n.sidebarStateReset
        case .asksToResume: L10n.sidebarStateResume
        case .snoozed, .idle: nil
        }
        return word.map { StateText($0, full: text.full) }
    }
}

extension ScheduleRun {
    var stateText: StateText {
        switch result {
        case .running: StateText(L10n.stateWorking)
        case .waits: StateText(L10n.stateWaiting)
        case .booked: StateText(L10n.stateReset, full: L10n.schedulesResultBooked)
        case .done: StateText(L10n.stateDone)
        case .failed: StateText(L10n.stateFailed)
        case .stopped: StateText(L10n.stateStopped)
        case .interrupted: StateText(L10n.stateCutOff, full: L10n.schedulesResultInterrupted)
        case .limited: StateText(L10n.stateLimited, full: L10n.schedulesResultLimited)
        }
    }
}

extension ErrandItem {
    /// In the panel, where one that waits for the user says so.
    func stateText(_ meaning: StateMeaning) -> StateText {
        switch state {
        case .running: StateText(meaning == .waits ? L10n.stateWaiting : L10n.stateWorking)
        case .done: StateText(L10n.stateDone)
        case .stopped: StateText(L10n.stateStopped)
        case .failed: StateText(L10n.stateFailed)
        case .limited: StateText(L10n.stateLimited)
        case .timedOut: StateText(L10n.stateTimedOut)
        case .cutOff: StateText(L10n.stateCutOff, full: L10n.errandStateCutOff)
        }
    }
}

extension StateMeaning {
    /// `nil` for what is only told, in the secondary color.
    var color: StatusColor? {
        switch self {
        case .failed: .failed
        case .done: .done
        case .waits: .waiting
        case .working: .working
        case .other: nil
        }
    }
}

extension View {
    /// For a symbol on a panel whose shape tells the state.
    @ViewBuilder
    func stateColor(_ meaning: StateMeaning) -> some View {
        if let color = meaning.color { foregroundStyle(color.mark) } else { foregroundStyle(ColorRole.secondaryText) }
    }
}

/// The dot of a state. The word beside it says the same to VoiceOver.
struct StateDot: View {
    let meaning: StateMeaning
    let text: StateText
    var onGlass = false

    var body: some View {
        Group {
            switch meaning.color {
            case .working?: BlinkingDot(color: StatusColor.working.mark)
            case let color?: Circle().fill(color.mark)
            case nil where onGlass: Circle().fill(ColorRole.secondaryTextOnGlass).materialInk()
            case nil: Circle().fill(ColorRole.secondaryText)
            }
        }
        .frame(width: dotSize, height: dotSize)
        .help(text.full)
        .accessibilityHidden(true)
    }
}

struct StateWord: View {
    let meaning: StateMeaning
    let text: StateText
    var onGlass = false
    var isSelected = false

    var body: some View {
        Group {
            if let color = meaning.color, onGlass {
                Text(text.word).foregroundStyle(color.text(isSelected: isSelected)).statusInk()
            } else if let color = meaning.color {
                Text(text.word).foregroundStyle(color.text(isSelected: isSelected))
            } else if onGlass {
                Text(text.word).foregroundStyle(ColorRole.secondaryTextOnGlass).materialInk()
            } else {
                Text(text.word).foregroundStyle(ColorRole.secondaryText)
            }
        }
        .fixedSize()
        .help(text.full)
        .accessibilityLabel(text.full)
    }
}

private struct BlinkingDot: View {
    let color: StatusColor.Ink
    @Environment(\.self) private var environment

    var body: some View {
        BlinkingLayer(color: color.resolve(in: environment).cgColor, blinks: !environment.accessibilityReduceMotion)
    }
}

/// Blinks in Core Animation: one that SwiftUI repeats takes the app's time for every frame.
private struct BlinkingLayer: NSViewRepresentable {
    let color: CGColor
    let blinks: Bool

    func makeNSView(context: Context) -> BlinkingDotView { BlinkingDotView() }

    func updateNSView(_ view: BlinkingDotView, context: Context) {
        view.color = color
        view.blinks = blinks
    }
}

private final class BlinkingDotView: NSView {
    private static let blink = "blink"
    private let dot = CALayer()

    var color: CGColor? {
        didSet { withoutActions { dot.backgroundColor = color } }
    }

    var blinks = false {
        didSet { if blinks != oldValue { animate() } }
    }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(dot)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("made in code only") }

    override func layout() {
        super.layout()
        withoutActions {
            dot.frame = bounds
            dot.cornerRadius = bounds.height / 2
        }
    }

    /// A layer outside a window loses its animations.
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        animate()
    }

    /// The row takes the clicks.
    override func hitTest(_: NSPoint) -> NSView? { nil }

    private func animate() {
        dot.removeAnimation(forKey: Self.blink)
        guard blinks, window != nil else { return }
        let animation = CABasicAnimation(keyPath: #keyPath(CALayer.opacity))
        animation.fromValue = 1
        animation.toValue = blinkMinOpacity
        animation.duration = blinkDuration
        animation.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        animation.autoreverses = true
        animation.repeatCount = .infinity
        animation.isRemovedOnCompletion = false
        dot.add(animation, forKey: Self.blink)
    }

    private func withoutActions(_ change: () -> Void) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        change()
        CATransaction.commit()
    }
}
