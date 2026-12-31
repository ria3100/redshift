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
        print("ok")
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
