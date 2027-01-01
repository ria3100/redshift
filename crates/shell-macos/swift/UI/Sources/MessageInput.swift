// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import RedshiftUIBridge
import SwiftUI

private let maxLines: CGFloat = 10

/// A key that acts on the list of completions while it is open. Esc is `cancel`.
enum CompletionKey { case up, down, accept, submit, close, cancel }

/// The chat's input: Return sends, Shift-Return or Option-Return starts a line. It grows with its
/// text and then scrolls. Tab and Shift-Tab move the focus, and Option-Tab types a tab. Keys never
/// act on text an input method is still composing, and nothing is offered for it.
struct MessageInput: NSViewRepresentable {
    @Binding var text: String
    /// The bots marked in it.
    var mentions: Binding<[BotMention]> = .constant([])
    let label: String
    /// What the text is of. A change gives it the focus.
    let focus: String
    var takesFocus = true
    var editor: MessageEditor?
    let onSubmit: () -> Void
    /// ⌘Return.
    var onSubmitLater: (() -> Void)?
    /// ⌥↑ before all of the text. Returns whether there was a message to bring back.
    var onEditQueued: () -> Bool = { false }
    /// Gets what is being typed at the insertion point, if it can be completed.
    var onTyping: (Completing?) -> Void = { _ in }
    /// Returns whether it handled the key.
    var onKey: (CompletionKey) -> Bool = { _ in false }
    /// Esc alone, pressed once, when nothing else has a use for it.
    var onCancel: (() -> Void)?
    /// Without it, files are text like any other.
    var onFiles: (([String]) -> Void)?
    /// Gets a pasted image in any format.
    var onImage: ((Data) -> Void)?
    /// Gets whether an input method composes a text, which `text` is without.
    var onComposing: ((Bool) -> Void)?

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = MessageTextView.scrollableTextView()
        scroll.drawsBackground = false
        scroll.hasHorizontalScroller = false
        scroll.autohidesScrollers = true
        guard let view = scroll.documentView as? MessageTextView else { return scroll }
        editor?.view = view
        let isChat = editor?.isChat == true
        view.takesLostFocus = isChat
        if isChat { view.onWindow = { [weak view] in MessageEditor.chat = view } }
        if onFiles != nil { view.onFiles = { context.coordinator.parent.onFiles?($0) } }
        if onImage != nil { view.onImage = { context.coordinator.parent.onImage?($0) } }
        view.onShortcut = { [weak view] event in
            let input = context.coordinator.parent
            if Shortcut.sendLater.matches(event), let submit = input.onSubmitLater {
                submit()
                return true
            }
            // Held down, it would take one after the other.
            guard Shortcut.editLastQueued.matches(event), !event.isARepeat, view?.isAtStart == true else { return false }
            return input.onEditQueued()
        }
        if onComposing != nil { view.onComposing = { context.coordinator.parent.onComposing?($0) } }
        view.updateDragTypeRegistration()
        context.coordinator.followUndo(of: view)
        view.delegate = context.coordinator
        view.drawsBackground = false
        view.isRichText = false
        view.allowsUndo = true
        view.textColor = .labelColor
        view.textContainerInset = .zero
        view.textContainer?.lineFragmentPadding = 0
        // Code and paths are typed here.
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.setAccessibilityLabel(label)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let view = scroll.documentView as? NSTextView else { return }
        let font = context.environment.textSizes.nsFont(.listRow)
        if context.coordinator.font != font {
            context.coordinator.font = font
            view.font = font
        }
        if !view.hasMarkedText(), view.string != text || view.mentions != mentions.wrappedValue {
            view.string = text
            view.setMarks(mentions.wrappedValue)
            view.undoManager?.removeAllActions(withTarget: view)
        }
        if let editor, editor.shown != focus {
            editor.shown = focus
            editor.recall = .none
        }
        view.setAccessibilityLabel(label)
        if context.coordinator.focused != focus {
            context.coordinator.focused = focus
            if takesFocus { DispatchQueue.main.async { (view as? MessageTextView)?.takeFocus() } }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView scroll: NSScrollView, context: Context) -> CGSize? {
        let width = proposal.width ?? 0
        guard width > 0, width.isFinite else { return nil }
        let font = context.environment.textSizes.nsFont(.listRow)
        let line = ceil(font.ascender - font.descender + font.leading) + 1
        let most = min(proposal.height ?? .infinity, line * maxLines)
        return CGSize(width: width, height: max(text.height(in: font, width: width, most: most), line))
    }

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: MessageInput
        var focused: String?
        /// As it was set. The view tells that of its first character, which may need another.
        var font: NSFont?
        private weak var view: NSTextView?

        init(parent: MessageInput) { self.parent = parent }

        /// AppKit does not say that undoing changed the text.
        func followUndo(of view: NSTextView) {
            self.view = view
            for name in [Notification.Name.NSUndoManagerDidUndoChange, .NSUndoManagerDidRedoChange] {
                NotificationCenter.default.addObserver(self, selector: #selector(undone), name: name, object: nil)
            }
        }

        @objc private func undone(_ notification: Notification) {
            guard let view, notification.object as? UndoManager === view.undoManager else { return }
            changed(view)
        }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? NSTextView, parent.editor?.isShowing != true else { return }
            if !view.hasMarkedText() { view.trimMarks() }
            changed(view)
        }

        /// The user did it.
        private func changed(_ view: NSTextView) {
            parent.editor?.goesOn = false
            parent.editor?.recall = .none
            read(view)
        }

        private func read(_ view: NSTextView) {
            parent.text = view.string
            parent.mentions.wrappedValue = view.mentions
            report(view)
        }

        func textViewDidChangeSelection(_ notification: Notification) {
            guard let view = notification.object as? NSTextView else { return }
            // It also changes while SwiftUI updates the view.
            DispatchQueue.main.async { self.report(view) }
        }

        func textDidEndEditing(_: Notification) { parent.onTyping(nil) }

        private func report(_ view: NSTextView) {
            // A name at the end of what was brought back is not being typed.
            let isTyped = view.window?.firstResponder === view && parent.editor?.recall != .shown
            parent.onTyping(isTyped ? view.typed?.what : nil)
        }

        func textView(_ view: NSTextView, doCommandBy selector: Selector) -> Bool {
            if let key = Self.keys[selector], !view.hasMarkedText(), !hasShift, parent.onKey(key) { return true }
            switch selector {
            case #selector(NSResponder.cancelOperation(_:)):
                guard let cancel = parent.onCancel else { return false }
                if !view.hasMarkedText(), isPressedAlone { cancel() }
            case #selector(NSResponder.insertNewline(_:)):
                if hasShift { view.insertNewlineIgnoringFieldEditor(nil) } else { parent.onSubmit() }
            case #selector(NSResponder.insertTab(_:)):
                if !view.hasMarkedText() { view.window?.selectKeyView(following: view) }
            case #selector(NSResponder.insertBacktab(_:)):
                if !view.hasMarkedText() { view.window?.selectKeyView(preceding: view) }
            default:
                return false
            }
            return true
        }

        private var hasShift: Bool { NSApp.currentEvent?.modifierFlags.contains(.shift) == true }

        private var isPressedAlone: Bool {
            guard let event = NSApp.currentEvent, event.type == .keyDown else { return true }
            return !event.isARepeat && event.modifierFlags.isDisjoint(with: [.command, .control, .option, .shift])
        }

        private static let keys: [Selector: CompletionKey] = [
            #selector(NSResponder.moveUp(_:)): .up,
            #selector(NSResponder.moveDown(_:)): .down,
            #selector(NSResponder.insertTab(_:)): .accept,
            #selector(NSResponder.insertNewline(_:)): .submit,
            #selector(NSResponder.cancelOperation(_:)): .cancel,
            #selector(NSStandardKeyBindingResponding.complete(_:)): .close,
        ]
    }
}

extension View {
    /// Does for the buttons beside a `MessageInput` what its `onCancel` does. Not for what the field
    /// is in, which would get the key before it.
    func onCancelKey(perform action: @escaping () -> Void) -> some View {
        onKeyPress(.escape, phases: .down) { press in
            guard press.modifiers.isDisjoint(with: [.command, .control, .option, .shift]), !NSApp.isComposing else { return .ignored }
            action()
            return .handled
        }
    }
}

/// Reaches the text view of a `MessageInput` to change its text as if typed, so it can be undone.
final class MessageEditor {
    /// Its view takes the keys when nothing else does.
    let isChat: Bool
    fileprivate(set) weak var view: MessageTextView?
    /// What the text in the view is of.
    fileprivate var shown: String?
    /// The text changes, but the user does not change it.
    fileprivate var isShowing = false
    /// A text is about to come that the user goes on with.
    fileprivate var goesOn = false
    /// What the user said before is about to come, or is there and was not changed.
    fileprivate enum Recall { case none, asked, shown }
    fileprivate var recall = Recall.none
    /// That of the chat in the window.
    fileprivate static weak var chat: NSTextView?

    init(isChat: Bool = false) { self.isChat = isChat }

    /// An input method composes a text, which nothing may take the place of.
    static var isComposing: Bool {
        NSApp.isComposing
    }

    /// Puts what differs in `draft` in the place of what is there, if the view shows `focus`. What
    /// the user selected and can undo stays. If they go on there, or the field was empty, the insertion
    /// point goes after what is new.
    func show(_ draft: Draft, of focus: String, goesOn: Bool = false) {
        guard let view, shown == focus, let storage = view.textStorage else { return }
        isShowing = true
        defer { isShowing = false }
        let change = view.string.change(to: draft.text)
        if change.range.length > 0 || !change.text.isEmpty {
            let selected = view.selectedRange(), wasEmpty = storage.length == 0
            view.breakUndoCoalescing()
            guard view.shouldChangeText(in: change.range, replacementString: change.text) else { return }
            storage.replaceCharacters(in: change.range, with: NSAttributedString(string: change.text, attributes: view.typingAttributes))
            view.didChangeText()
            view.breakUndoCoalescing()
            if goesOn, recall != .none {
                recall = .shown
                view.setSelectedRange(NSRange(location: storage.length, length: 0))
                view.scrollRangeToVisible(view.selectedRange())
            } else if goesOn || self.goesOn || wasEmpty {
                self.goesOn = false
                view.setSelectedRange(NSRange(location: change.end, length: 0))
                view.scrollRangeToVisible(view.selectedRange())
            } else {
                let start = change.moved(selected.location)
                view.setSelectedRange(NSRange(location: start, length: max(change.moved(NSMaxRange(selected)) - start, 0)))
            }
        }
        view.setMarks(draft.mentions)
    }

    /// Whether ↑ or ↓ would leave the text, so that it can bring up another one. The one that comes
    /// is shown from its end.
    func recalls(earlier: Bool) -> Bool {
        guard let view, view.isAtEdge(first: earlier) else { return false }
        if recall == .none { recall = .asked }
        return true
    }

    /// Ends what an input method composes there, as text.
    func accept() { view?.accept() }

    /// Takes the keys from a field that goes away, after the text and after what is about to come.
    func goOn() {
        guard let view, let window = view.window else { return }
        let holder = window.firstResponder
        // The host of the whole screen has it for a part that SwiftUI draws.
        let isFree = holder === window || (holder as? NSText)?.isFieldEditor == true || (holder as? NSView).map { $0 !== view && view.isDescendant(of: $0) } == true
        guard isFree, window.makeFirstResponder(view) else { return }
        view.setSelectedRange(NSRange(location: (view.string as NSString).length, length: 0))
        goesOn = true
    }

    /// Takes the keys to the chat's message field, from anywhere in its window.
    static func focusChat() {
        if let chat { chat.window?.makeFirstResponder(chat) }
    }

    /// Puts `text` in the place of what is typed. With a `bot`, that is its name, and means it.
    func complete(with text: String, bot: PointedBot? = nil) {
        guard let view, !view.hasMarkedText(), let typed = view.typed else { return }
        if let bot {
            view.insertText(text + " ", replacementRange: typed.range)
            view.mark(bot, at: typed.range.location)
            view.didChangeText()
            view.window?.makeFirstResponder(view)
            return
        }
        view.insertText((typed.needsSpace ? " " : "") + text, replacementRange: typed.range)
        view.window?.makeFirstResponder(view)
    }

    /// What is typed, as it stands in the text.
    var typedText: String? {
        view.flatMap { view in view.typed.map { (view.string as NSString).substring(with: $0.range) } }
    }
}

extension NSTextView {
    /// What is typed at the insertion point and can be completed.
    fileprivate var typed: (what: Completing, range: NSRange, needsSpace: Bool)? {
        let caret = selectedRange()
        guard caret.length == 0, !hasMarkedText(), !isMarked(before: caret.location) else { return nil }
        let before = (string as NSString).substring(to: caret.location), bytes = Array(before.utf8)
        var found = RedshiftTyped()
        guard redshift_ui_typed(bytes, bytes.count, &found) else { return nil }
        let name = (before as NSString).substring(from: found.start + 1)
        let range = NSRange(location: found.start, length: caret.location - found.start)
        return (found.is_command ? .command(text: name) : .file(text: name), range, found.needs_space)
    }
}

/// A piece of a text that gets another one in its place.
private struct TextChange {
    let range: NSRange
    let text: String

    /// Where `text` ends.
    var end: Int { range.location + text.utf16.count }

    /// Where a position is afterwards. What comes at the insertion point goes after it.
    func moved(_ position: Int) -> Int {
        if position <= range.location { return position }
        return position < NSMaxRange(range) ? end : position - NSMaxRange(range) + end
    }
}

extension String {
    /// The least that makes `other` of it, in whole characters.
    fileprivate func change(to other: String) -> TextChange {
        let start = commonPrefix(with: other, options: .literal).utf16.count
        let old = self as NSString, new = other as NSString
        var end = 0
        while end < min(old.length, new.length) - start, old.character(at: old.length - end - 1) == new.character(at: new.length - end - 1) { end += 1 }
        // Not between the halves of a character.
        let isWhole = { (text: NSString) in
            let position = text.length - end
            return position == text.length || text.rangeOfComposedCharacterSequence(at: position).location == position
        }
        while end > 0, !isWhole(old) || !isWhole(new) { end -= 1 }
        return TextChange(
            range: NSRange(location: start, length: old.length - end - start),
            text: new.substring(with: NSRange(location: start, length: new.length - end - start))
        )
    }
}
