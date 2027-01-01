// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import SwiftUI

/// When a sheet has come in, so that its scroll bars are seen.
private let opening: TimeInterval = 0.4

/// A wrapping field for longer text, which scrolls: Return starts a new line, Tab and Shift-Tab move
/// to the next field and the one before, and Option-Tab types a tab. Typing goes on at the end, or
/// where it was left.
public struct TextArea: View {
    public enum Height {
        /// Room for a few lines.
        case lines
        /// Room for a page. Gives way down to a few lines where there is less.
        case page

        fileprivate static let least: CGFloat = 96
        fileprivate var most: CGFloat { self == .page ? 264 : Self.least }
    }

    let label: String
    @Binding var text: String
    let placeholder: String
    let height: Height
    @State private var focused = false
    @Environment(\.isEnabled) private var enabled
    @Environment(\.colorSchemeContrast) private var contrast

    /// - Parameters:
    ///   - label: What VoiceOver reads; the visible label is the form row's.
    ///   - placeholder: Describes the content, not an instruction.
    public init(_ label: String, text: Binding<String>, placeholder: String = "", height: Height = .lines) {
        self.label = label
        _text = text
        self.placeholder = placeholder
        self.height = height
    }

    public var body: some View {
        let shape = RoundedRectangle.rounded(Radius.row)
        ScrollingInput(text: $text, label: label, placeholder: placeholder, onFocusChange: { focused = $0 })
            .background(alignment: .topLeading) {
                if text.isEmpty {
                    Text(placeholder)
                        .textRole(.body)
                        .foregroundStyle(Color(nsColor: ColorRole.placeholder(increasedContrast: contrast == .increased)))
                        .accessibilityHidden(true)
                }
            }
            .padding(Spacing.standard)
            .frame(minHeight: Height.least, idealHeight: height.most, maxHeight: height.most)
            .surface(.field, in: shape)
            .focusRing(focused, in: shape)
            .disabledLook(enabled)
    }
}

private struct ScrollingInput: NSViewRepresentable {
    @Binding var text: String
    let label: String
    let placeholder: String
    let onFocusChange: (Bool) -> Void
    @Environment(\.isEnabled) private var enabled

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = AreaScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        let view = AreaTextView(frame: .zero)
        view.autoresizingMask = .width
        view.isVerticallyResizable = true
        view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude)
        view.textContainer?.widthTracksTextView = true
        view.textContainer?.lineFragmentPadding = 0
        view.textContainerInset = .zero
        view.drawsBackground = false
        view.isRichText = false
        view.allowsUndo = true
        view.font = TextRole.body.nsFont()
        view.textColor = .labelColor
        // Commands are typed here.
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.show(text)
        view.delegate = context.coordinator
        view.textStorage?.delegate = context.coordinator
        view.onFocusChange = { context.coordinator.parent.onFocusChange($0) }
        scroll.documentView = view
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let view = scroll.documentView as? AreaTextView else { return }
        view.isEditable = enabled
        view.isSelectable = enabled
        view.setAccessibilityLabel(label)
        view.setAccessibilityPlaceholderValue(placeholder)
        // The text is left alone while an input method is composing, so the marked text survives.
        if !view.hasMarkedText(), view.string != text {
            view.show(text)
            view.undoManager?.removeAllActions(withTarget: view)
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView _: NSScrollView, context _: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions()
    }

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    final class Coordinator: NSObject, NSTextViewDelegate, NSTextStorageDelegate {
        var parent: ScrollingInput
        /// That of the window would undo what was written in another field.
        private let undoManager = UndoManager()

        init(parent: ScrollingInput) { self.parent = parent }

        func undoManager(for _: NSTextView) -> UndoManager? { undoManager }

        /// The view itself says nothing when a text is composed or an undo changes it.
        func textStorage(_ storage: NSTextStorage, didProcessEditing edited: NSTextStorageEditActions, range _: NSRange, changeInLength _: Int) {
            if edited.contains(.editedCharacters), parent.text != storage.string { parent.text = storage.string }
        }

        func textView(_ view: NSTextView, doCommandBy selector: Selector) -> Bool {
            switch selector {
            case #selector(NSResponder.insertTab(_:)):
                if !view.hasMarkedText() { view.window?.selectKeyView(following: view) }
            case #selector(NSResponder.insertBacktab(_:)):
                if !view.hasMarkedText() { view.window?.selectKeyView(preceding: view) }
            case #selector(NSResponder.cancelOperation(_:)):
                // The view would offer completions.
                if !view.hasMarkedText() { view.nextResponder?.doCommand(by: selector) }
            default:
                return false
            }
            return true
        }
    }
}

private final class AreaTextView: NSTextView {
    var onFocusChange: (Bool) -> Void = { _ in }

    /// Typing goes on at its end.
    func show(_ text: String) {
        string = text
        setSelectedRange(NSRange(location: (text as NSString).length, length: 0))
    }

    override func becomeFirstResponder() -> Bool {
        guard super.becomeFirstResponder() else { return false }
        onFocusChange(true)
        // A click sets the insertion point where it is, so the text has to stay there.
        let isClick = NSApp.currentEvent.map { [.leftMouseDown, .rightMouseDown].contains($0.type) } ?? false
        if !isClick { DispatchQueue.main.async { [self] in scrollRangeToVisible(selectedRange()) } }
        return true
    }

    /// What is composed stays as text when the keys go elsewhere.
    override func resignFirstResponder() -> Bool {
        guard super.resignFirstResponder() else { return false }
        if hasMarkedText() {
            unmarkText()
            inputContext?.discardMarkedText()
        }
        onFocusChange(false)
        return true
    }
}

/// Leaves scrolling to what it is in while all of its text shows.
private final class AreaScrollView: NSScrollView {
    override func scrollWheel(with event: NSEvent) {
        if let text = documentView, text.frame.height <= contentSize.height {
            nextResponder?.scrollWheel(with: event)
        } else {
            super.scrollWheel(with: event)
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + opening) { [weak self] in self?.flashScrollers() }
    }
}
