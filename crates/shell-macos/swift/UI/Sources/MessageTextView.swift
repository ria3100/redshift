// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit

/// Takes files and images from the pasteboard and from drags, besides text.
final class MessageTextView: NSTextView {
    /// It came into a window.
    var onWindow: (() -> Void)?
    var onFiles: (([String]) -> Void)?
    var onImage: ((Data) -> Void)?
    /// Whether a key was for the field that has the keys, while nothing is composed.
    var onShortcut: ((NSEvent) -> Bool)?
    var onComposing: ((Bool) -> Void)?
    /// Takes the focus when the part that has it goes away and nobody or, behind a sheet, just the next part gets it.
    /// A text that goes away without a sheet leaves it to nobody.
    var takesLostFocus = false
    private var focusChange: NSKeyValueObservation?
    private var awaitsWindow = false
    private weak var focused: NSView?
    private var losesText = false
    private var isTaking = false
    private var isComposing = false { didSet { if isComposing != oldValue { onComposing?(isComposing) } } }

    private static let images: [NSPasteboard.PasteboardType] = [.png, .tiff]

    /// What is composed stays as text when the keys go elsewhere, as they do when the field is hidden.
    override func resignFirstResponder() -> Bool {
        guard super.resignFirstResponder() else { return false }
        accept()
        return true
    }

    /// AppKit takes the keys from a field that goes away without asking it.
    override func viewWillMove(toWindow window: NSWindow?) {
        super.viewWillMove(toWindow: window)
        guard window == nil, hasMarkedText() else { return }
        // Not while SwiftUI updates its views. Until then nobody else keeps the delegate.
        DispatchQueue.main.async { [self, delegate] in
            withExtendedLifetime(delegate) { accept() }
        }
    }

    /// Whether the insertion point is on the first line, or on the last, as the lines are shown.
    func isAtEdge(first: Bool) -> Bool {
        let selected = selectedRange()
        guard selected.length == 0, !hasMarkedText() else { return false }
        let length = (string as NSString).length
        let edge = first ? 0 : length
        if selected.location == edge { return true }
        let line = { (location: Int) in self.firstRect(forCharacterRange: NSRange(location: location, length: 0), actualRange: nil) }
        let (own, other) = (line(selected.location), line(edge))
        return abs(own.midY - other.midY) < own.height / 2
    }

    /// Ends what an input method composes, as text.
    func accept() {
        guard hasMarkedText() else { return }
        unmarkText()
        inputContext?.discardMarkedText()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        focusChange = takesLostFocus ? window?.observe(\.firstResponder) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.followFocus() }
        } : nil
        if window != nil { onWindow?() }
        if window != nil, awaitsWindow { DispatchQueue.main.async { [weak self] in self?.takeFocus() } }
    }

    /// Takes the keyboard, or does so once it is in a window.
    func takeFocus() {
        awaitsWindow = window == nil
        window?.makeFirstResponder(self)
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

    // AppKit does not say that the text changed while one is composed.
    override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        take { super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange) }
    }

    override func unmarkText() {
        take {
            super.unmarkText()
            // Else nobody hears of the text that stays.
            if isComposing, !hasMarkedText() { didChangeText() }
        }
    }

    override func insertText(_ string: Any, replacementRange: NSRange) {
        take { super.insertText(string, replacementRange: replacementRange) }
    }

    /// Says whether a text is composed once all that `change` does is done, so that what is accepted
    /// counts as written before. AppKit does one of these within another.
    private func take(_ change: () -> Void) {
        let isOutermost = !isTaking
        isTaking = true
        change()
        guard isOutermost else { return }
        isTaking = false
        isComposing = hasMarkedText()
    }

    /// Whether the insertion point is before all of the text.
    var isAtStart: Bool { selectedRange() == NSRange(location: 0, length: 0) && !hasMarkedText() }

    override func keyDown(with event: NSEvent) {
        if let onShortcut, !hasMarkedText(), onShortcut(event) { return }
        super.keyDown(with: event)
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if let onShortcut, window?.firstResponder === self, !hasMarkedText(), onShortcut(event) { return true }
        return super.performKeyEquivalent(with: event)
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
