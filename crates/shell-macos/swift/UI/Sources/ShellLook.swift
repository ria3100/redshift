// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import RedshiftUIBridge

/// Between the lines of text, in points.
private let lineGap: CGFloat = 2
private let lineWidth: CGFloat = 1
/// Characters whose glyphs are kept.
private let mostKept = 8192
/// The separators of prompts that are drawn as shapes.
private let firstSeparators: ClosedRange<UInt32> = 0xE0B0...0xE0B7
/// Those that fill a cell with a glyph of `symbols`.
private let otherSeparators: ClosedRange<UInt32> = 0xE0B8...0xE0D7

/// Symbols and logos for the numbers of Nerd Fonts, which mean nothing to the fonts of macOS
/// (`scripts/symbols.sh`). Each lies in a square as high as the font.
private let symbols: CTFontDescriptor? = Bundle.main.url(forResource: "Symbols", withExtension: "ttf")
    .flatMap { CTFontManagerCreateFontDescriptorsFromURL($0 as CFURL) as? [CTFontDescriptor] }?.first

/// The fonts of a terminal, and what they need to stay in its cells.
final class ShellFont {
    let cell: CGSize
    /// From the top of a cell.
    let baseline: CGFloat
    /// Regular, bold, italic, and both.
    private let fonts: [CTFont]
    private let symbolFont: CTFont?
    private var kept: [Key: Glyph] = [:]
    /// Of ASCII, for each of `fonts`; 0 if the font does not have it.
    private let plain: [[CGGlyph]]
    private let separators: [UInt32: CGPath]

    private struct Key: Hashable {
        let text: String
        let font: Int
        let isWide: Bool
        let hasRoom: Bool
    }

    struct Glyph {
        enum Shape {
            case glyph(CTFont, CGGlyph)
            /// Of several glyphs, or in colors of its own.
            case line(NSAttributedString)
        }

        let shape: Shape
        /// From the left of its cell.
        let x: CGFloat
        /// From the top of its cell to its baseline.
        let baseline: CGFloat
        /// Smaller than 1 if it would not fit.
        let scale: CGFloat
    }

    init(size: CGFloat, scale: CGFloat) {
        let regular = NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
        let bold = NSFont.monospacedSystemFont(ofSize: size, weight: .bold)
        let italic = { (font: NSFont) in NSFontManager.shared.convert(font, toHaveTrait: .italicFontMask) }
        fonts = [regular, bold, italic(regular), italic(bold)].map { $0 as CTFont }
        symbolFont = symbols.map { CTFontCreateWithFontDescriptor($0, size, nil) }
        plain = fonts.map { font in
            var glyphs = [CGGlyph](repeating: 0, count: 128)
            CTFontGetGlyphsForCharacters(font, (0..<128).map(UniChar.init), &glyphs, 128)
            return glyphs
        }
        var zero: UniChar = 0x30
        var glyph = CGGlyph()
        CTFontGetGlyphsForCharacters(fonts[0], &zero, &glyph, 1)
        var advance = CGSize.zero
        CTFontGetAdvancesForGlyphs(fonts[0], .horizontal, &glyph, &advance, 1)
        let (ascent, descent) = (CTFontGetAscent(fonts[0]), CTFontGetDescent(fonts[0]))
        // On whole pixels, so that all cells are drawn alike.
        let onPixels = { (length: CGFloat) in (length * scale).rounded(.up) / scale }
        let height = onPixels(ascent + descent + lineGap)
        cell = CGSize(width: (advance.width * scale).rounded() / scale, height: height)
        baseline = onPixels(ascent + (height - ascent - descent) / 2)
        var separators = Dictionary(uniqueKeysWithValues: firstSeparators.map { [cell] in ($0, separator($0, in: cell)) })
        if let symbolFont {
            for scalar in otherSeparators { separators[scalar] = filling(cell, with: scalar, of: symbolFont) }
        }
        self.separators = separators
    }

    /// From the top left of its cell.
    func separatorPath(_ scalar: UInt32) -> CGPath? {
        separators[scalar]
    }

    /// Its advance is that of a cell.
    func plainGlyph(_ byte: UInt8, style: Int) -> (font: CTFont, glyph: CGGlyph)? {
        guard byte < 128, plain[style][Int(byte)] != 0 else { return nil }
        return (fonts[style], plain[style][Int(byte)])
    }

    func glyph(_ text: String, style: Int, isWide: Bool, hasRoom: Bool) -> Glyph {
        let key = Key(text: text, font: style, isWide: isWide, hasRoom: hasRoom)
        if let glyph = kept[key] { return glyph }
        let glyph = make(text, fonts[style], width: cell.width * (isWide ? 2 : 1), hasRoom: hasRoom)
        if kept.count >= mostKept { kept = [:] }
        kept[key] = glyph
        return glyph
    }

    /// Whether a character takes two cells. Only for text that no terminal has: programs decide it for
    /// the rest.
    func isWide(_ text: String) -> Bool {
        let attributed = NSAttributedString(string: text, attributes: [.font: fonts[0]])
        return CTLineGetTypographicBounds(CTLineCreateWithAttributedString(attributed), nil, nil, nil) > cell.width * 1.3
    }

    private func make(_ text: String, _ own: CTFont, width: CGFloat, hasRoom: Bool) -> Glyph {
        var units = Array(text.utf16)
        let isOne = text.unicodeScalars.count == 1
        var glyphs = [CGGlyph](repeating: 0, count: units.count)
        var font = own
        if isOne, let symbolFont, text.unicodeScalars.first?.properties.generalCategory == .privateUse,
            CTFontGetGlyphsForCharacters(symbolFont, &units, &glyphs, units.count)
        {
            return symbol(glyphs[0], of: symbolFont, in: width, hasRoom: hasRoom)
        }
        if !CTFontGetGlyphsForCharacters(font, &units, &glyphs, units.count) {
            // Programs mean the character, unless they ask for the picture.
            let isText = isOne && text.unicodeScalars.allSatisfy { !$0.properties.isEmojiPresentation }
            let wanted = isText ? text + "\u{FE0E}" : text
            font = CTFontCreateForString(own, wanted as CFString, CFRange(location: 0, length: wanted.utf16.count))
        }
        let hasColors = CTFontGetSymbolicTraits(font).contains(.traitColorGlyphs)
        if isOne, !hasColors, CTFontGetGlyphsForCharacters(font, &units, &glyphs, units.count) {
            var advance = CGSize.zero
            CTFontGetAdvancesForGlyphs(font, .horizontal, &glyphs, &advance, 1)
            return place(.glyph(font, glyphs[0]), advance.width, in: width)
        }
        let attributed = NSAttributedString(string: text, attributes: [
            .font: font, NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String): true,
        ])
        let length = CTLineGetTypographicBounds(CTLineCreateWithAttributedString(attributed), nil, nil, nil)
        return place(.line(attributed), length, in: width)
    }

    /// In the middle of its cell, also from top to bottom. With room it has the size of the text, and
    /// starts where its cell does.
    private func symbol(_ glyph: CGGlyph, of font: CTFont, in width: CGFloat, hasRoom: Bool) -> Glyph {
        let (ascent, descent) = (CTFontGetAscent(font), CTFontGetDescent(font))
        let square = ascent + descent
        let scale = min((hasRoom ? 2 : 1) * width / square, 1)
        let top = (cell.height - square * scale) / 2
        return Glyph(shape: .glyph(font, glyph), x: hasRoom ? 0 : (width - square * scale) / 2, baseline: top + ascent * scale, scale: scale)
    }

    private func place(_ shape: Glyph.Shape, _ length: CGFloat, in width: CGFloat) -> Glyph {
        // What is a little wider than it should be does not touch its neighbor yet.
        let scale = length > width * 1.05 ? width / length : 1
        return Glyph(shape: shape, x: (width - length * scale) / 2, baseline: baseline, scale: scale)
    }
}

/// What a line of a terminal looks like, from the top left of its first cell. It stays the same
/// wherever the line is.
struct ShellRowLook {
    private struct Run {
        let font: CTFont
        let argb: UInt32
        var glyphs: [CGGlyph]
        /// Up is up here.
        var places: [CGPoint]
    }

    private struct Fill {
        let rect: CGRect
        let color: CGColor
    }

    private struct Figure {
        let path: CGPath
        let x: CGFloat
        let color: CGColor
    }

    private struct Line {
        let line: CTLine
        let at: CGPoint
        let scale: CGFloat
        let color: CGColor
    }

    private struct Rule {
        let kind: UInt16
        let x: CGFloat
        var width: CGFloat
        let argb: UInt32
    }

    private var backgrounds: [(x: CGFloat, width: CGFloat, argb: UInt32)] = []
    private var fills: [Fill] = []
    private var figures: [Figure] = []
    private var runs: [Run] = []
    private var lines: [Line] = []
    private var rules: [Rule] = []
    /// The characters that are there, and the cells that they start in.
    private(set) var texts: [(x: Int, text: String, isWide: Bool)] = []

    init() {}

    init(_ cells: UnsafeBufferPointer<RedshiftShellCell>, text: UnsafeBufferPointer<UInt8>, font: ShellFont) {
        for cell in cells {
            let x = CGFloat(cell.x) * font.cell.width
            let width = font.cell.width * (cell.is_wide ? 2 : 1)
            if cell.background != 0 { addBackground(x, width, cell.background) }
            addRules(cell, x, width)
            guard cell.length > 0 else { continue }
            let bytes = UnsafeBufferPointer(rebasing: text[Int(cell.text)..<Int(cell.text + cell.length)])
            let style = Int(cell.style & 3)
            if bytes.count == 1, let (used, id) = font.plainGlyph(bytes[0], style: style) {
                texts.append((Int(cell.x), String(UnicodeScalar(bytes[0])), cell.is_wide))
                add(id, used, at: CGPoint(x: x, y: -font.baseline), cell.foreground)
                continue
            }
            let text = String(decoding: bytes, as: UTF8.self)
            texts.append((Int(cell.x), text, cell.is_wide))
            let color = CGColor.of(argb: cell.foreground)
            let scalars = text.unicodeScalars
            if let first = scalars.first, scalars.count == 1, let parts = blockParts(first.value) {
                for part in parts.rects {
                    fills.append(Fill(rect: part.scaled(to: CGSize(width: width, height: font.cell.height), at: x), color: color.copy(alpha: color.alpha * parts.alpha) ?? color))
                }
                continue
            }
            if let first = scalars.first, scalars.count == 1, let path = font.separatorPath(first.value) {
                figures.append(Figure(path: path, x: x, color: color))
                continue
            }
            let glyph = font.glyph(text, style: style, isWide: cell.is_wide, hasRoom: cell.has_room)
            let at = CGPoint(x: x + glyph.x, y: glyph.baseline)
            switch glyph.shape {
            case .glyph(let used, let id) where glyph.scale == 1:
                add(id, used, at: CGPoint(x: at.x, y: -at.y), cell.foreground)
            case .glyph(let used, _):
                let attributed = NSAttributedString(string: text, attributes: [
                    .font: used, NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String): true,
                ])
                lines.append(Line(line: CTLineCreateWithAttributedString(attributed), at: at, scale: glyph.scale, color: color))
            case .line(let attributed):
                lines.append(Line(line: CTLineCreateWithAttributedString(attributed), at: at, scale: glyph.scale, color: color))
            }
        }
    }

    private mutating func add(_ glyph: CGGlyph, _ font: CTFont, at place: CGPoint, _ argb: UInt32) {
        let last = runs.count - 1
        if last >= 0, runs[last].argb == argb, runs[last].font === font {
            runs[last].glyphs.append(glyph)
            runs[last].places.append(place)
        } else {
            runs.append(Run(font: font, argb: argb, glyphs: [glyph], places: [place]))
        }
    }

    private mutating func addBackground(_ x: CGFloat, _ width: CGFloat, _ argb: UInt32) {
        if let last = backgrounds.last, last.argb == argb, last.x + last.width == x {
            backgrounds[backgrounds.count - 1].width += width
        } else {
            backgrounds.append((x, width, argb))
        }
    }

    private mutating func addRules(_ cell: RedshiftShellCell, _ x: CGFloat, _ width: CGFloat) {
        let struck: UInt16 = 1 << 6, above: UInt16 = 1 << 7, below: UInt16 = 7 << 8
        for kind in [cell.style & struck, cell.style & above, cell.style & below] where kind != 0 {
            let argb = kind & below != 0 ? cell.underline : cell.foreground
            if let at = rules.lastIndex(where: { $0.kind == kind }), rules[at].argb == argb, rules[at].x + rules[at].width == x {
                rules[at].width += width
            } else {
                rules.append(Rule(kind: kind, x: x, width: width, argb: argb))
            }
        }
    }

    /// Where the context is, x goes to the right and y down. `color` is for all of the text instead
    /// of its own.
    func draw(in context: CGContext, font: ShellFont, color: CGColor? = nil) {
        if color == nil {
            for background in backgrounds {
                context.setFillColor(CGColor.of(argb: background.argb))
                context.fill(CGRect(x: background.x, y: 0, width: background.width, height: font.cell.height))
            }
        }
        for fill in fills {
            context.setFillColor(color ?? fill.color)
            context.fill(fill.rect)
        }
        for figure in figures {
            context.setFillColor(color ?? figure.color)
            var place = CGAffineTransform(translationX: figure.x, y: 0)
            guard let path = figure.path.copy(using: &place) else { continue }
            context.addPath(path)
            context.fillPath()
        }
        context.saveGState()
        context.scaleBy(x: 1, y: -1)
        context.textMatrix = .identity
        for run in runs {
            context.setFillColor(color ?? CGColor.of(argb: run.argb))
            CTFontDrawGlyphs(run.font, run.glyphs, run.places, run.glyphs.count, context)
        }
        for line in lines {
            context.saveGState()
            context.setFillColor(color ?? line.color)
            context.translateBy(x: line.at.x, y: -line.at.y)
            context.scaleBy(x: line.scale, y: line.scale)
            context.textPosition = .zero
            CTLineDraw(line.line, context)
            context.restoreGState()
        }
        context.restoreGState()
        for rule in rules { draw(rule, in: context, font: font, color: color) }
    }

    private func draw(_ rule: Rule, in context: CGContext, font: ShellFont, color: CGColor?) {
        let below = font.baseline + 2
        let line = { (y: CGFloat) in CGRect(x: rule.x, y: y, width: rule.width, height: lineWidth) }
        let color = color ?? CGColor.of(argb: rule.argb)
        context.setFillColor(color)
        switch rule.kind {
        case 1 << 6: context.fill(line((font.baseline * 0.68).rounded()))
        case 1 << 7: context.fill(line(0))
        case 2 << 8: context.fill([line(below - 1), line(below + 1)])
        case 3 << 8:
            context.saveGState()
            context.setStrokeColor(color)
            context.setLineWidth(lineWidth)
            context.clip(to: CGRect(x: rule.x, y: 0, width: rule.width, height: font.cell.height))
            let step = font.cell.width / 2
            context.move(to: CGPoint(x: rule.x, y: below))
            for index in 0..<Int((rule.width / step).rounded(.up)) {
                let x = rule.x + CGFloat(index) * step
                context.addQuadCurve(to: CGPoint(x: x + step, y: below), control: CGPoint(x: x + step / 2, y: below + (index % 2 == 0 ? 2 : -2)))
            }
            context.strokePath()
            context.restoreGState()
        case 4 << 8, 5 << 8:
            let (on, off): (CGFloat, CGFloat) = rule.kind == 4 << 8 ? (1, 1) : (3, 2)
            context.fill(stride(from: rule.x, to: rule.x + rule.width, by: on + off).map { CGRect(x: $0, y: below, width: on, height: lineWidth) })
        default: context.fill(line(below))
        }
    }
}

/// The glyph that `font` has for `scalar`, with its square as wide and high as `cell`.
private func filling(_ cell: CGSize, with scalar: UInt32, of font: CTFont) -> CGPath? {
    var unit = UniChar(scalar)
    var glyph = CGGlyph()
    guard CTFontGetGlyphsForCharacters(font, &unit, &glyph, 1) else { return nil }
    let (ascent, descent) = (CTFontGetAscent(font), CTFontGetDescent(font))
    let square = ascent + descent
    var place = CGAffineTransform(scaleX: cell.width / square, y: -cell.height / square).translatedBy(x: 0, y: -ascent)
    return CTFontCreatePathForGlyph(font, glyph, &place)
}

extension CGColor {
    static func of(argb: UInt32) -> CGColor {
        let part = { (shift: UInt32) in CGFloat(argb >> shift & 0xFF) / 255 }
        return CGColor(srgbRed: part(16), green: part(8), blue: part(0), alpha: part(24))
    }
}

extension CGRect {
    /// From parts of a cell to points.
    fileprivate func scaled(to cell: CGSize, at x: CGFloat) -> CGRect {
        CGRect(x: x + minX * cell.width, y: minY * cell.height, width: width * cell.width, height: height * cell.height)
    }
}

/// The blocks of U+2580 to U+259F as parts of a cell, which fonts leave gaps between.
private func blockParts(_ scalar: UInt32) -> (rects: [CGRect], alpha: CGFloat)? {
    let whole = CGRect(x: 0, y: 0, width: 1, height: 1)
    let part = { (x: CGFloat, y: CGFloat, width: CGFloat, height: CGFloat) in CGRect(x: x, y: y, width: width, height: height) }
    switch scalar {
    case 0x2580: return ([part(0, 0, 1, 0.5)], 1)
    case 0x2581...0x2588:
        let height = CGFloat(scalar - 0x2580) / 8
        return ([part(0, 1 - height, 1, height)], 1)
    case 0x2589...0x258F: return ([part(0, 0, CGFloat(0x2590 - scalar) / 8, 1)], 1)
    case 0x2590: return ([part(0.5, 0, 0.5, 1)], 1)
    case 0x2591...0x2593: return ([whole], CGFloat(scalar - 0x2590) / 4)
    case 0x2594: return ([part(0, 0, 1, 0.125)], 1)
    case 0x2595: return ([part(0.875, 0, 0.125, 1)], 1)
    case 0x2596...0x259F:
        // Upper left, upper right, lower left, lower right.
        let quarters: [UInt8] = [0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111]
        let bits = quarters[Int(scalar - 0x2596)]
        let rects = (0..<4).filter { bits >> (3 - $0) & 1 == 1 }.map { part($0 % 2 == 0 ? 0 : 0.5, $0 < 2 ? 0 : 0.5, 0.5, 0.5) }
        return (rects, 1)
    default: return nil
    }
}

/// One of `firstSeparators`, which continue the background of the cell next to them: a triangle or half
/// an ellipse, or only its line, to the right or to the left.
private func separator(_ scalar: UInt32, in cell: CGSize) -> CGPath {
    let kind = scalar - firstSeparators.lowerBound
    let (isLine, isLeft, isRound) = (kind & 1 != 0, kind & 2 != 0, kind & 4 != 0)
    let half = isLine ? lineWidth / 2 : 0
    let middle = cell.height / 2
    var place = CGAffineTransform(translationX: isLeft ? cell.width : 0, y: 0).scaledBy(x: isLeft ? -1 : 1, y: 1)
    let path = CGMutablePath()
    if isRound {
        let ellipse = CGAffineTransform(translationX: 0, y: middle).scaledBy(x: cell.width - half, y: middle - half)
        path.addArc(center: .zero, radius: 1, startAngle: -.pi / 2, endAngle: .pi / 2, clockwise: false, transform: ellipse)
    } else {
        // The corner of a line reaches further than half its width.
        let corner = half * hypot(cell.width, middle) / middle
        path.addLines(between: [.zero, CGPoint(x: cell.width - corner, y: middle), CGPoint(x: 0, y: cell.height)])
    }
    guard isLine else {
        path.closeSubpath()
        return path.copy(using: &place) ?? path
    }
    let line = path.copy(strokingWithWidth: lineWidth, lineCap: .square, lineJoin: .miter, miterLimit: 10)
    let area = CGPath(rect: CGRect(origin: .zero, size: cell), transform: nil)
    let inside = line.intersection(area)
    return inside.copy(using: &place) ?? inside
}
