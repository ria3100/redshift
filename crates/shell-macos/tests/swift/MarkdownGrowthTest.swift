// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Prints each text whose blocks are not those of the whole once it has grown, and how many bytes are
// parsed while a long one grows.

import Foundation

private let parts = [
    "a **b** c\nnext", "# h `x`", "Title\n===", "Title\n---", "a\n-", "a\n2. b", "---", "* * *",
    "- a\n- b\n  - c\n\n    more\n- [ ] task", "- a\n  1. b\n     - c\n\n       d\n\n  e", "1. a\n\n2. b", "1. a\n1. b\n1. c", "1. a\n3. b\n4. c\n\n4. d", "1. a\n2) b\n3) c", "- a\n* b\n+ c", "- a\n1. b\n2. c", "0. a\n1. b", "- a\n - b\n- c", "  - a\n- b\n  - c", "- a\nlazy\n- b", "> - a\n- b", "|a|\n|-|\n- b", "3. c\n4. d", "+ x\n\n\n\n+ y", "-", "1) a\n\n\n   b",
    "- a\n\nb", "text\n- item\ntext", "-     code\n\n      more", "10. a\n\n    b",
    "> q\n> r\n>\n> s", "> x\n\n> y", "> q\nlazy", "- > a\n\n  > b", "> - a\n>\n>   b", "> ```\n> a\n\nb",
    "|a|b|\n|-|-|\n|c|d `e`|", "|a|\n|-|\n|b|\nc",
    "```rust\nlet x;\n\nlet y;\n# no\n- no\n```", "~~~\na\n\n```\nb\n~~~", "````\n```\n\n```\n````", "  ```\n  a\n\nb\n  ```", "```\nopen\n\n# no",
    "- a\n\n  ```\n  code\n\n  x\n  ```\n- b\nc", "- a\n```\nx\n\ny\n```", "1. ```\n   a\n\n   b\n   ```", "10. a\n   ```\nb\n\nc\n   ```",
    "- a\n# h\n  ```\nb\n\nc\n  ```", "- - -\n  ```\nb\n\nc\n  ```", "a\n-\n  ```\nb\n\nc\n  ```", "a\n2. b\n   ```\nb\n\nc\n   ```", "- a\n2. b\n   ```\nb\n\nc\n   ```",
    "1. a\n2. b\n   ```\n   c\n\n   d\n   ```", "- a\n\n ```\nb\n\nc\n ```", "1.\ta\n\n\t```\n\tb\n\n\tc\n\t```",
    "    ind\n\n    b", "\ta", " a\n\n  b", "a\n    b",
    "a&amp;b &#x202E; \\*c\\*", "a\u{202E}b `c\u{202E}` **\u{200B}**", "```\n\u{202E}\n\n&#x202E;\n```", "|\u{202E}a|\n|-|\n|`\u{202E}`|",
    "日本**語**\n次", "👩\u{200D}💻 か\u{3099}\n\n\u{301}b", "\u{3000}字下げ", "\u{FEFF}a",
    "*un closed **x", "`open\n\nclose`", "**open\n\nclose**", "a [l](http://a.b \"t\") ![i](x.png)", "a  \nb\\\nc", "$$\nx\n\ny\n$$",
    "[ref] [ref][] [x][ref]", "a[^1]", "http://a.b",
]
private let others = [
    "[ref]: http://a.b", "> [ref]: http://a.b", "- [ref]: <http://a.b>", "[re\nf]: http://a.b", "[ref]:\nhttp://a.b", "[r\\]f]: http://a.b",
    "<div>\nx\n\ny\n</div>", "<!-- a\n\nb -->", "<pre>\na\n\nb</pre>", "- <!-- a\n\nb -->", "a <b>c</b>\n\n</b>", "<details>\n<summary>s</summary>\n\n```\na\n\nb\n```\n\n</details>",
    "<div>\n```\n\nb\n\nc\n```", "<div>\n- a\n\n  ```\nb\n\nc\n  ```", "<b>x</b> y\n```\na\n\nb\n```", "<PRE>\na\n\n# b\n</PRE>", "<?a\n\n# b\n?>", "-\n\n  ```\n  a\n\nb\n  ```", "-\n  a\n\n  ```\n  b\n\n  c\n  ```", "<div>\n[ref]: a\n\n[ref]: b\n</div>",
    "a\r\n\r\nb", "```\r\na\r\n\r\nb\r\n```", "```\na\n\n```\r\n\n# b\n\nc", "1) a\n1. b\n2. c", "1. a\n2. b\nlazy\n1. c\n2. d", "- a\nlazy\n\n  b\n  ```\nx\n\ny\n  ```", "1.\n\n5. b\n6. c", "a\n2. b\n1. c", "a\r\r[ref]: http://a.b",
]

@main
enum MarkdownGrowthTest {
    /// Used for all texts, which have little to do with each other.
    private static var growth = MarkdownGrowth()
    private static var different: [String] = []
    /// One in how many pairs is tried. All of them take a minute.
    private static let rarity = CommandLine.arguments.contains("all") ? 1 : 23

    static func main() throws {
        let all = parts + others
        for part in all { grow(part, by: 1) }
        for (at, first) in all.enumerated() {
            for (then, second) in all.enumerated() where (at + then * 7) % rarity == 0 {
                grow(first + "\n\n" + second, by: 2 + (at + then) % 5)
            }
        }
        var chance = Chance()
        for _ in 0 ..< 3000 / rarity {
            let some = (0 ..< 3 + chance.next(5)).map { _ in all[chance.next(all.count)] }
            grow(some.joined(separator: chance.next(2) == 0 ? "\n" : "\n\n"), by: 5 + chance.next(19))
        }
        replace()
        let result = Result(different: different, whole: size(of: long), parsed: cost(of: long), definedLate: cost(of: long + "[a]: http://a.b\n\nb"),
                            lists: ["- one `a`\n", "1. one\n      - two\n"].map { cost(of: list(of: $0)) })
        try FileHandle.standardOutput.write(contentsOf: JSONEncoder().encode(result))
    }

    private struct Result: Encodable {
        let different: [String]
        let whole: Int
        let parsed: Int
        let definedLate: Int
        /// Of lists as long as the other text.
        let lists: [Int]
    }

    private static func check(_ text: String) {
        let open = { (url: URL) in url.scheme == "http" }
        let file = { (text: String, isLink: Bool) in URL(string: "\(isLink ? "link" : "code"):\(text.utf8.count)") }
        if growth.read(text, canOpen: open, file: file, visible: visible) != markdownBlocks(text, canOpen: open, file: file, visible: visible) { different.append(text) }
    }

    private static func grow(_ text: String, by step: Int) {
        let scalars = Array(text.unicodeScalars)
        for end in stride(from: step, to: scalars.count + step, by: step) {
            var part = String.UnicodeScalarView()
            part.append(contentsOf: scalars[..<min(end, scalars.count)])
            check(String(part))
        }
    }

    /// The same text may come again shorter, or with another middle or start.
    private static func replace() {
        let text = "# One\n\ntwo\n\nthree\n\nfour\n\nfive"
        for other in ["# One\n\ntwo\n\nthree", "# One\n\n2\n\nthree\n\nfour\n\nfive and six", "# Uno\n\ntwo\n\nthree\n\nfour\n\nfive and six", "", "another\n\none"] {
            check(text)
            check(other)
            check(other + " and more\n\nof it\n\n- a")
        }
    }

    private static let long = String(repeating: "## h\n\n1. one\n\n   ```sh\n   x\n\n   y\n   ```\n2. two\n\n<b>text</b> `d`\n\n```\na[0]: b\n\nc\n```\n\n", count: 40)

    private static func list(of item: String) -> String {
        (0 ..< size(of: long) / size(of: item)).map { item.replacing("1.", with: "\($0 + 1).") }.joined()
    }

    private static func size(of text: String) -> Int { text.utf8.count }

    /// How many bytes are parsed while it grows by 50 at a time.
    private static func cost(of text: String) -> Int {
        var growth = MarkdownGrowth()
        var parsed = 0
        // Each text that is parsed is asked about first.
        let count = { (text: String) -> String? in parsed += text.utf8.count; return nil }
        for end in stride(from: 50, to: text.utf8.count + 50, by: 50) { _ = growth.read(String(text.prefix(end)), visible: count) }
        return parsed
    }

    private static func visible(_ text: String) -> String? {
        let hidden: Set<Unicode.Scalar> = ["\u{202E}", "\u{200B}"]
        let scalars = text.unicodeScalars
        guard scalars.contains(where: hidden.contains) else { return nil }
        return scalars.map { hidden.contains($0) ? String(format: "⟨U+%04X⟩", $0.value) : String($0) }.joined()
    }
}

/// The same numbers every time.
private struct Chance {
    private var state: UInt64 = 1

    mutating func next(_ count: Int) -> Int {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return Int((state >> 33) % UInt64(count))
    }
}
