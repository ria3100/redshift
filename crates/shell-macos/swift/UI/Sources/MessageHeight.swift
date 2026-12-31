// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit

/// How much of a paragraph is measured at first. It mostly fills the lines that a field has.
private let firstMeasured = 1000

/// What begins a line for AppKit; a vertical tab does not.
private let lineEnds = CharacterSet.newlines.subtracting(CharacterSet(charactersIn: "\u{0B}"))

extension String {
    /// How high it is in lines of `width`, but no more than `most`. Reads only as much of it as that takes.
    func height(in font: NSFont, width: CGFloat, most: CGFloat) -> CGFloat {
        let text = self as NSString
        var height: CGFloat = 0
        var start = 0
        while true {
            // One paragraph at a time: AppKit takes much longer the more lines it measures at once.
            var length = firstMeasured
            var end: NSRange
            while true {
                let read = min(length, text.length - start)
                end = text.rangeOfCharacter(from: lineEnds, range: NSRange(location: start, length: read))
                let isWhole = end.length > 0 || start + read == text.length
                let stop = end.length > 0 ? end.location : isWhole ? text.length : text.rangeOfComposedCharacterSequence(at: start + read).location
                let more = text.substring(with: NSRange(location: start, length: stop - start)).wholeHeight(in: font, width: width)
                // Text that goes on is only as high or higher.
                if ceil(height + more) >= most { return most }
                if isWhole {
                    height += more
                    break
                }
                length *= 4
            }
            guard end.length > 0 else { return ceil(height) }
            start = NSMaxRange(end)
            // A return and a line feed are one.
            if start < text.length, text.substring(with: NSRange(location: end.location, length: 2)) == "\r\n" { start += 1 }
        }
    }

    private func wholeHeight(in font: NSFont, width: CGFloat) -> CGFloat {
        ((isEmpty ? " " : self) as NSString).boundingRect(
            with: NSSize(width: width, height: .greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading],
            attributes: [.font: font]
        ).height
    }
}
