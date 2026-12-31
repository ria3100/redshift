// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit

/// Compares the height with that of a text view.
@main
private enum Test {
    static let font = NSFont.systemFont(ofSize: 14)
    static let parts = [
        "a", "word ", "日本語", "👨‍👩‍👧", "e\u{301}", "\n", "\n\n", " ", "\t", "/a/path/without/spaces/", "العربية ", "。", "- ", "ก็", "\r\n", "\r", "\u{2028}", "\u{2029}", "\u{85}", "\u{0C}",
    ]

    static func main() {
        for text in ["", "\n", "a", "a\n", "a\n\n", "a\n\nb", "a\r\n", "a\r\n\r\n"] { check(text) }
        for text in ["i", "W", "日", "word ", "\n"] {
            // Around what is measured at first, and far more than fills the lines.
            for count in [199, 200, 201, 999, 1000, 1001, 1500] { check(String(repeating: text, count: count)) }
        }
        var random = Steps()
        for _ in 0..<40 {
            let few = (0..<4).map { _ in parts[random.next(parts.count)] }
            let count = 1 + random.next(random.next(2) == 0 ? 20 : 600)
            check((0..<count).map { _ in few[random.next(few.count)] }.joined())
        }
        print("ok")
    }

    static let view = {
        let view = NSTextView(frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        view.font = font
        view.textContainer!.lineFragmentPadding = 0
        view.textContainer!.widthTracksTextView = false
        return view
    }()

    static func height(of text: String, width: CGFloat) -> CGFloat {
        view.textContainer!.size = NSSize(width: width, height: .greatestFiniteMagnitude)
        view.string = text
        let manager = view.textLayoutManager!
        manager.ensureLayout(for: manager.documentRange)
        return ceil(manager.usageBoundsForTextContainer.height)
    }

    static func check(_ text: String) {
        for width: CGFloat in [40, 300, 560.5, 1400] {
            let shown = height(of: text, width: width)
            for most: CGFloat in [60, 180] {
                let (height, expected) = (text.height(in: font, width: width, most: most), min(shown, most))
                guard height != expected else { continue }
                print("\(height), not \(expected), at \(width) for \(text.count) characters: \(text.unicodeScalars.prefix(60).map { String($0.value, radix: 16) })")
                exit(1)
            }
        }
    }
}

/// The same numbers each time.
private struct Steps {
    var state: UInt64 = 7

    mutating func next(_ limit: Int) -> Int {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return Int(state >> 33) % limit
    }
}
