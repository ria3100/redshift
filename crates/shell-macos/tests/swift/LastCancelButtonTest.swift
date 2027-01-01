// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import SwiftUI

private final class Delegate: NSObject, NSTextViewDelegate {
    var uses = 0
    var hasUse = false

    func textView(_ view: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard selector == #selector(NSResponder.cancelOperation(_:)), hasUse else { return false }
        uses += 1
        return true
    }
}

private struct Field: NSViewRepresentable {
    let view: NSTextView

    func makeNSView(context: Context) -> NSTextView { view }
    func updateNSView(_ view: NSTextView, context: Context) {}
}

/// Passes a key that no view has a use for on to its buttons, as only one that shows does.
private final class Window: NSWindow {
    override var isVisible: Bool { true }
}

/// Presses Esc in a window that is never shown.
@main
private enum Test {
    static func main() {
        NSApplication.shared.setActivationPolicy(.prohibited)
        var pressed = 0
        let window = Window(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: [.titled], backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        let field = NSTextView()
        let delegate = Delegate()
        field.delegate = delegate
        window.contentView = NSHostingView(rootView: VStack {
            LastCancelButton { pressed += 1 } label: { Text("Back") }
            Field(view: field)
        })
        window.layoutIfNeeded()
        run()

        func expect(_ uses: Int, _ presses: Int, _ what: String) {
            // Through the queue of this program, so that it is the current event.
            NSApp.postEvent(esc(in: window), atStart: true)
            guard let event = NSApp.nextEvent(matching: .keyDown, until: nil, inMode: .default, dequeue: true) else {
                print("\(what): no event")
                exit(1)
            }
            window.sendEvent(event)
            run()
            guard delegate.uses == uses, pressed == presses else {
                print("\(what): used \(delegate.uses) times, pressed \(pressed) times")
                exit(1)
            }
        }
        window.makeFirstResponder(nil)
        expect(0, 1, "no field has the keys")
        window.makeFirstResponder(field)
        expect(0, 2, "the field has no use for it")
        delegate.hasUse = true
        expect(1, 2, "the field has a use for it")
        delegate.hasUse = false
        field.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        expect(1, 2, "a text is composed")
        field.unmarkText()
        expect(1, 3, "it is composed no more")
        print("ok")
    }

    static func esc(in window: NSWindow) -> NSEvent {
        NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
            context: nil, characters: "\u{1B}", charactersIgnoringModifiers: "\u{1B}", isARepeat: false, keyCode: 53
        )!
    }

    static func run() {
        let end = Date(timeIntervalSinceNow: 0.2)
        while end.timeIntervalSinceNow > 0 { _ = RunLoop.current.run(mode: .default, before: end) }
    }
}
