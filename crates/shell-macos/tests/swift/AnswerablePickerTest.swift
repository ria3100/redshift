// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import SwiftUI

private final class Setting: ObservableObject {
    @Published var value = "a"
    var asked = 0
}

private struct Page: View {
    @ObservedObject var setting: Setting

    var body: some View {
        AnswerablePicker("Setting", value: setting.value, choose: { new in
            // The user does not agree to "c".
            if new == "c" { setting.asked += 1 } else { setting.value = new }
        }) {
            ForEach(["a", "b", "c"], id: \.self) { Text($0).tag($0) }
        }
    }
}

/// Chooses in menus of a window that is never shown.
@main
private enum Test {
    static func main() {
        NSApplication.shared.setActivationPolicy(.prohibited)
        let setting = Setting()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 100), styleMask: [.titled], backing: .buffered, defer: true)
        window.contentView = NSHostingView(rootView: Page(setting: setting))
        window.layoutIfNeeded()
        run(.default)
        guard let button = popUp(in: window.contentView!) else { return fail("there is no menu") }
        window.makeFirstResponder(button)
        for (choice, expected, asked) in [("c", "a", 1), ("c", "a", 2), ("b", "b", 2), ("c", "b", 3), ("a", "a", 3)] {
            choose(choice, in: button)
            let marked = button.itemArray.filter { $0.state == .on }.map(\.title)
            guard marked == [expected], setting.value == expected else { return fail("\(marked) is marked after \(choice), not \(expected)") }
            guard setting.asked == asked else { return fail("asked \(setting.asked) times, not \(asked)") }
            guard popUp(in: window.contentView!) === button, window.firstResponder === button else { return fail("the focus is lost") }
        }
        print("ok")
    }

    /// As a click does: AppKit marks the item again when it is done with the menu.
    static func choose(_ title: String, in button: NSPopUpButton) {
        let index = button.indexOfItem(withTitle: title)
        button.menu!.performActionForItem(at: index)
        run(.eventTracking)
        button.selectItem(at: index)
        run(.default)
    }

    static func run(_ mode: RunLoop.Mode) {
        let end = Date(timeIntervalSinceNow: 0.2)
        while end.timeIntervalSinceNow > 0 { _ = RunLoop.current.run(mode: mode, before: end) }
    }

    static func popUp(in view: NSView) -> NSPopUpButton? {
        if let button = view as? NSPopUpButton { return button }
        return view.subviews.lazy.compactMap(popUp).first
    }

    static func fail(_ reason: String) {
        print(reason)
        exit(1)
    }
}
