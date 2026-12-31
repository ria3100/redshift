// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import RedshiftUIBridge

/// The line below the part that is being chosen, and below the rest.
private let currentLine: CGFloat = 2
private let otherLine: CGFloat = 1

/// A word that an input method makes, before it is entered. It lies in the cells from the cursor on,
/// over what the program has there.
struct ShellWord {
    let text: NSAttributedString
    /// In `text`: what is being chosen, or where the next character goes.
    let selected: NSRange

    struct Cell {
        let x: Int
        let text: String
        let isWide: Bool
        let isCurrent: Bool
        /// Where it begins in the text.
        let offset: Int
        var width: Int { isWide ? 2 : 1 }
    }

    struct Placed {
        var rows: [[Cell]] = [[]]
        var caret: (x: Int, row: Int) = (0, 0)

        func cell(at offset: Int) -> (x: Int, row: Int) {
            for (index, cells) in rows.enumerated() {
                if let cell = cells.last(where: { $0.offset <= offset }), index == rows.count - 1 || rows[index + 1].first.map({ $0.offset > offset }) ?? true {
                    return (cell.x, index)
                }
            }
            return caret
        }
    }

    var hasCaret: Bool { selected.length == 0 }

    func placed(from start: Int, columns: Int, font: ShellFont) -> Placed {
        var placed = Placed()
        var (x, offset) = (start, 0)
        for character in text.string {
            let string = String(character)
            let isWide = font.isWide(string)
            if x + (isWide ? 2 : 1) > columns, x > 0 {
                placed.rows.append([])
                x = 0
            }
            if offset <= selected.location { placed.caret = (x, placed.rows.count - 1) }
            placed.rows[placed.rows.count - 1].append(Cell(x: x, text: string, isWide: isWide, isCurrent: isCurrent(offset), offset: offset))
            x += isWide ? 2 : 1
            offset += string.utf16.count
        }
        if selected.location >= offset {
            if x >= columns {
                placed.rows.append([])
                x = 0
            }
            placed.caret = (x, placed.rows.count - 1)
        }
        return placed
    }

    /// Input methods show it by a thick line, or by what is selected.
    private func isCurrent(_ offset: Int) -> Bool {
        let style = text.attribute(.underlineStyle, at: offset, effectiveRange: nil) as? Int ?? 0
        return style & 0xF == NSUnderlineStyle.thick.rawValue || NSLocationInRange(offset, selected)
    }

    /// Where the context is, the first cell of the row is, and y goes down.
    static func draw(_ cells: [Cell], in context: CGContext, font: ShellFont, color: CGColor) {
        var bytes: [UInt8] = []
        let own = cells.map { cell in
            var own = RedshiftShellCell()
            own.x = UInt16(clamping: cell.x)
            own.is_wide = cell.isWide
            own.text = UInt32(bytes.count)
            bytes += Array(cell.text.utf8)
            own.length = UInt32(bytes.count) - own.text
            return own
        }
        let look = own.withUnsafeBufferPointer { own in
            bytes.withUnsafeBufferPointer { ShellRowLook(own, text: $0, font: font) }
        }
        look.draw(in: context, font: font, color: color)
        context.setFillColor(color)
        for cell in cells {
            let height = cell.isCurrent ? currentLine : otherLine
            let isLast = cell.offset == cells.last?.offset
            // Parts side by side are told apart.
            let gap: CGFloat = isLast || cells.first { $0.offset > cell.offset }?.isCurrent != cell.isCurrent ? 1 : 0
            context.fill(CGRect(x: CGFloat(cell.x) * font.cell.width, y: font.cell.height - height, width: CGFloat(cell.width) * font.cell.width - gap, height: height))
        }
    }
}

extension NSColor {
    /// Black or white, whichever is further from `argb`.
    static func readable(on argb: UInt32) -> NSColor {
        let part = { (shift: UInt32) in Double(argb >> shift & 0xFF) / 255 }
        return 0.299 * part(16) + 0.587 * part(8) + 0.114 * part(0) > 0.5 ? .black : .white
    }
}
