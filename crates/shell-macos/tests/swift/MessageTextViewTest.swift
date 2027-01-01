// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit

/// Notes what is told of the field, in order.
private final class Listener: NSObject, NSTextViewDelegate {
    var heard: [String] = []

    func hear(_ what: String) {
        // AppKit may tell of a text more than once.
        if heard.last != what { heard.append(what) }
    }

    func textDidChange(_ notification: Notification) {
        guard let view = notification.object as? NSTextView else { return }
        // What is composed is no text yet.
        if !view.hasMarkedText() { hear("text " + view.string) }
    }
}

/// Composes in a window that is never shown.
@main
private enum Test {
    static func main() {
        NSApplication.shared.setActivationPolicy(.prohibited)
        check("accepted as another text", ["on", "text 日本", "off"]) { $0.insertText("日本", replacementRange: nowhere) }
        check("accepted as it is", ["on", "text にほ", "off"]) { $0.unmarkText() }
        check("the keys go elsewhere", ["on", "text にほ", "off"]) { $0.window?.makeFirstResponder(nil) }
        check("the field goes away", ["on", "text にほ", "off"]) { $0.removeFromSuperview() }
        check("what it is in goes away", ["on", "text にほ", "off"]) { $0.superview?.removeFromSuperview() }
        edges()
        shortcuts()
        focus()
        print("ok")
    }

    /// A field that is in no window yet gets the keyboard there, but only once.
    static func focus() {
        let view = MessageTextView(frame: NSRect(x: 0, y: 0, width: 100, height: 200))
        let window = NSWindow(contentRect: view.frame, styleMask: [.titled], backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        view.takeFocus()
        for hasIt in [true, false] {
            window.contentView!.addSubview(view)
            _ = RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.2))
            guard (window.firstResponder === view) == hasIt else {
                print("has the keyboard: \(!hasIt)")
                exit(1)
            }
            view.removeFromSuperview()
        }
    }

    /// Keys come to the field first, but not while a text is composed.
    static func shortcuts() {
        let view = MessageTextView(frame: NSRect(x: 0, y: 0, width: 100, height: 200))
        let window = NSWindow(contentRect: view.frame, styleMask: [.titled], backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView!.addSubview(view)
        window.makeFirstResponder(view)
        var heard = 0
        var takes = true
        view.onShortcut = { _ in heard += 1; return takes }
        let arrow = "\u{F700}"
        let key = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [.option, .function, .numericPad], timestamp: 0, windowNumber: 0,
            context: nil, characters: arrow, charactersIgnoringModifiers: arrow, isARepeat: false, keyCode: 126
        )!
        func expect(_ place: Int, _ times: Int, _ what: String) {
            guard view.selectedRange().location == place, heard == times else {
                print("\(what): at \(view.selectedRange()), heard \(heard)")
                exit(1)
            }
        }
        view.string = "one\ntwo"
        view.setSelectedRange(NSRange(location: 6, length: 0))
        guard !view.isAtStart else { print("not at the start"); exit(1) }
        view.keyDown(with: key)
        expect(6, 1, "a key that was taken")
        takes = false
        view.keyDown(with: key)
        expect(4, 2, "one that was not does what it does on a Mac")
        view.setSelectedRange(NSRange(location: 0, length: 2))
        guard !view.isAtStart else { print("something is selected"); exit(1) }
        view.setSelectedRange(NSRange(location: 0, length: 0))
        guard view.isAtStart else { print("at the start"); exit(1) }
        view.setMarkedText("に", selectedRange: NSRange(location: 0, length: 0), replacementRange: nowhere)
        guard !view.isAtStart else { print("composed at the start"); exit(1) }
        view.keyDown(with: key)
        guard heard == 2 else { print("heard while a text is composed"); exit(1) }
    }

    /// Where ↑ and ↓ would leave the text.
    static func edges() {
        let view = MessageTextView(frame: NSRect(x: 0, y: 0, width: 100, height: 200))
        let window = NSWindow(contentRect: view.frame, styleMask: [.titled], backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView!.addSubview(view)
        let wrapped = String(repeating: "word ", count: 20)
        for (text, location, expected) in [
            ("", 0, [true, true]), ("one", 1, [true, true]),
            ("one\ntwo\nthree", 1, [true, false]), ("one\ntwo\nthree", 5, [false, false]), ("one\ntwo\nthree", 10, [false, true]),
            ("one\n", 4, [false, true]), ("one\n", 1, [true, false]),
            (wrapped, 2, [true, false]), (wrapped, 50, [false, false]), (wrapped, 97, [false, true]),
        ] {
            view.string = text
            view.setSelectedRange(NSRange(location: location, length: 0))
            let found = [true, false].map(view.isAtEdge)
            guard found == expected else {
                print("\(text.debugDescription) at \(location): \(found), not \(expected)")
                exit(1)
            }
        }
        view.setSelectedRange(NSRange(location: 0, length: 2))
        guard !view.isAtEdge(first: true) else {
            print("something is selected")
            exit(1)
        }
    }

    static let nowhere = NSRange(location: NSNotFound, length: 0)

    static func check(_ name: String, _ expected: [String], end: (MessageTextView) -> Void) {
        let frame = NSRect(x: 0, y: 0, width: 300, height: 100)
        let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        let listener = Listener()
        let view = MessageTextView(frame: frame)
        view.delegate = listener
        view.onComposing = { listener.hear($0 ? "on" : "off") }
        let around = NSView(frame: frame)
        around.addSubview(view)
        window.contentView!.addSubview(around)
        window.makeFirstResponder(view)
        for text in ["に", "にほ"] {
            view.setMarkedText(text, selectedRange: NSRange(location: text.utf16.count, length: 0), replacementRange: nowhere)
        }
        end(view)
        _ = RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.2))
        guard listener.heard == expected else {
            print("\(name): \(listener.heard), not \(expected)")
            exit(1)
        }
    }
}
