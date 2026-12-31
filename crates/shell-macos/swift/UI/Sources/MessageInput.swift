// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import SwiftUI

private let maxLines: CGFloat = 10

/// A key that acts on the list of completions while it is open.
enum CompletionKey { case up, down, accept, submit, close }

/// The chat's input: Return sends, Shift-Return or Option-Return starts a line. It grows with its
/// text and then scrolls. Tab and Shift-Tab move the focus, and Option-Tab types a tab. Keys never
/// act on text an input method is still composing, and nothing is offered for it.
struct MessageInput: NSViewRepresentable {
    @Binding var text: String
    /// The bots marked in it.
    var mentions: Binding<[BotMention]> = .constant([])
    let label: String
    /// A change gives it the focus.
    let focus: String
    var editor: MessageEditor?
    let onSubmit: () -> Void
    /// ⌘Return.
    var onSubmitLater: (() -> Void)?
    /// Gets what is being typed at the insertion point, if it can be completed.
    var onTyping: (Completing?) -> Void = { _ in }
    /// Returns whether it handled the key.
    var onKey: (CompletionKey) -> Bool = { _ in false }
    /// Without it, files are text like any other.
    var onFiles: (([String]) -> Void)?
    /// Gets a pasted image in any format.
    var onImage: ((Data) -> Void)?

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = MessageTextView.scrollableTextView()
        scroll.drawsBackground = false
        scroll.hasHorizontalScroller = false
        scroll.autohidesScrollers = true
        guard let view = scroll.documentView as? MessageTextView else { return scroll }
        editor?.view = view
        if editor != nil { MessageEditor.chat = view }
        view.takesLostFocus = editor != nil
        if onFiles != nil { view.onFiles = { context.coordinator.parent.onFiles?($0) } }
        if onImage != nil { view.onImage = { context.coordinator.parent.onImage?($0) } }
        if onSubmitLater != nil { view.onSubmitLater = { context.coordinator.parent.onSubmitLater?() } }
        view.updateDragTypeRegistration()
        context.coordinator.followUndo(of: view)
        view.delegate = context.coordinator
        view.drawsBackground = false
        view.isRichText = false
        view.allowsUndo = true
        view.font = TextRole.listRow.nsFont()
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
        if !view.hasMarkedText(), view.string != text || view.mentions != mentions.wrappedValue {
            view.string = text
            // It took on what the text before began with.
            view.trimMarks()
            mentions.wrappedValue.forEach { view.mark($0.bot, at: Int($0.at)) }
            view.undoManager?.removeAllActions(withTarget: view)
        }
        view.setAccessibilityLabel(label)
        if context.coordinator.focused != focus {
            context.coordinator.focused = focus
            // The view may not be in its window yet.
            DispatchQueue.main.async { view.window?.makeFirstResponder(view) }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView scroll: NSScrollView, context _: Context) -> CGSize? {
        let width = proposal.width ?? 0
        guard width > 0, width.isFinite else { return nil }
        let font = TextRole.listRow.nsFont()
        let line = ceil(font.ascender - font.descender + font.leading) + 1
        let measured = (text.isEmpty || text.hasSuffix("\n") ? text + " " : text) as NSString
        let height = ceil(measured.boundingRect(
            with: NSSize(width: width, height: .greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading],
            attributes: [.font: font]
        ).height)
        let most = min(proposal.height ?? .infinity, line * maxLines)
        return CGSize(width: width, height: max(min(height, most), line))
    }

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: MessageInput
        var focused: String?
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
            read(view)
        }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? NSTextView else { return }
            if !view.hasMarkedText() { view.trimMarks() }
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
            parent.onTyping(view.window?.firstResponder === view ? view.typed?.what : nil)
        }

        func textView(_ view: NSTextView, doCommandBy selector: Selector) -> Bool {
            if let key = Self.keys[selector], !view.hasMarkedText(), !hasShift, parent.onKey(key) { return true }
            switch selector {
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

        private static let keys: [Selector: CompletionKey] = [
            #selector(NSResponder.moveUp(_:)): .up,
            #selector(NSResponder.moveDown(_:)): .down,
            #selector(NSResponder.insertTab(_:)): .accept,
            #selector(NSResponder.insertNewline(_:)): .submit,
            #selector(NSResponder.cancelOperation(_:)): .close,
            #selector(NSStandardKeyBindingResponding.complete(_:)): .close,
        ]
    }
}

/// Reaches the text view of a `MessageInput` to change its text as if typed, so it can be undone.
final class MessageEditor {
    fileprivate(set) weak var view: NSTextView?
    /// That of the chat.
    fileprivate static weak var chat: NSTextView?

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
        let before = (view.string as NSString).substring(to: typed.range.location)
        // The agent sees a mention only after a space.
        let needsSpace = before.last.map { !$0.isWhitespace } ?? false
        view.insertText((needsSpace ? " " : "") + text, replacementRange: typed.range)
        view.window?.makeFirstResponder(view)
    }

    /// What is typed, as it stands in the text.
    var typedText: String? {
        view.flatMap { view in view.typed.map { (view.string as NSString).substring(with: $0.range) } }
    }
}

extension NSTextView {
    /// What is typed at the insertion point: `@` and a part of a bot's or a file's name, or `/` and a part of
    /// a command at the start of the text.
    fileprivate var typed: (what: Completing, range: NSRange)? {
        let caret = selectedRange()
        guard caret.length == 0, !hasMarkedText(), !isMarked(before: caret.location) else { return nil }
        let before = (string as NSString).substring(to: caret.location)
        let word = before.suffix(while: { !$0.isWhitespace })
        if word.count == before.count, word.first == "/" {
            return (.command(text: String(word.dropFirst())), NSRange(location: 0, length: caret.location))
        }
        guard let at = word.lastIndex(of: "@") else { return nil }
        // Not in an address; Japanese has no space before it.
        if at > word.startIndex, word[word.index(before: at)].isASCII { return nil }
        let mention = word[at...]
        let length = mention.utf16.count
        return (.file(text: String(mention.dropFirst())), NSRange(location: caret.location - length, length: length))
    }
}

extension String {
    fileprivate func suffix(while belongs: (Character) -> Bool) -> Substring {
        self[(lastIndex { !belongs($0) }.map { index(after: $0) } ?? startIndex)...]
    }
}

/// Takes files and images from the pasteboard and from drags, besides text.
final class MessageTextView: NSTextView {
    var onFiles: (([String]) -> Void)?
    var onImage: ((Data) -> Void)?
    var onSubmitLater: (() -> Void)?
    /// Takes the focus when the part that has it goes away and nobody or, behind a sheet, just the next part gets it.
    /// A text that goes away without a sheet leaves it to nobody.
    var takesLostFocus = false
    private var focusChange: NSKeyValueObservation?
    private weak var focused: NSView?
    private var losesText = false

    private static let returns: Set<String> = ["\r", "\u{3}"]
    private static let images: [NSPasteboard.PasteboardType] = [.png, .tiff]

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        focusChange = takesLostFocus ? window?.observe(\.firstResponder) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.followFocus() }
        } : nil
    }

    private func followFocus() {
        guard let window else { return }
        let before = focused
        let hasSheet = window.attachedSheet != nil
        if let view = window.firstResponder as? NSView {
            focused = view
            losesText = view is NSText
            // AppKit gives it to the next part when one goes away. Behind a sheet nobody chose that.
            guard hasSheet, view !== self else { return }
        } else if losesText, !hasSheet {
            return
        }
        // SwiftUI may give it to a part that takes the place of the one before.
        DispatchQueue.main.async { [weak self, weak before] in
            guard let self, let window = self.window, hasSheet || window.firstResponder === window else { return }
            let isThere = before.map { $0.window === window && !$0.isHiddenOrHasHiddenAncestor } ?? false
            if !isThere { window.makeFirstResponder(self) }
        }
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let modifiers = event.modifierFlags.intersection([.command, .shift, .option, .control])
        guard let onSubmitLater, modifiers == .command, Self.returns.contains(event.charactersIgnoringModifiers ?? ""),
              window?.firstResponder === self, !hasMarkedText()
        else { return super.performKeyEquivalent(with: event) }
        onSubmitLater()
        return true
    }

    override var readablePasteboardTypes: [NSPasteboard.PasteboardType] {
        ours(super.readablePasteboardTypes)
    }

    override var acceptableDragTypes: [NSPasteboard.PasteboardType] {
        ours(super.acceptableDragTypes)
    }

    private func ours(_ types: [NSPasteboard.PasteboardType]) -> [NSPasteboard.PasteboardType] {
        (onFiles == nil ? [] : [.fileURL]) + types + (onImage == nil ? [] : Self.images)
    }

    override func readSelection(from pasteboard: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool {
        if let onFiles,
           let urls = pasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL],
           !urls.isEmpty {
            onFiles(urls.map { $0.path(percentEncoded: false) })
            return true
        }
        // An app that offers text with its picture means the text.
        if let onImage, pasteboard.string(forType: .string) == nil,
           let image = Self.images.lazy.compactMap({ pasteboard.data(forType: $0) }).first {
            onImage(image)
            return true
        }
        return super.readSelection(from: pasteboard, type: type)
    }
}
