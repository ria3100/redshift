// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Prints what the blocks of each Markdown text read as, or with `links` as the first argument the
// links in it that begin with "https:" or are to files that end with ".rs". The texts and the answer are JSON, as is a list of the
// characters that do not show.

import Foundation

@main
enum MarkdownBlocksTest {
    static func main() throws {
        let texts = try JSONDecoder().decode([String].self, from: Data(CommandLine.arguments[2].utf8))
        let read = CommandLine.arguments[1] == "links"
            ? texts.map(links)
            : texts.map { markdownBlocks($0, visible: visible).flatMap(\.texts).filter { !$0.isEmpty } }
        try FileHandle.standardOutput.write(contentsOf: JSONEncoder().encode(read))
    }

    private static let hidden = try? JSONDecoder().decode(Set<UInt32>.self, from: Data(CommandLine.arguments[3].utf8))

    private static func visible(_ text: String) -> String? {
        let scalars = text.unicodeScalars
        guard let hidden, scalars.contains(where: { hidden.contains($0.value) }) else { return nil }
        return scalars.map { hidden.contains($0.value) ? String(format: "⟨U+%04X⟩", $0.value) : String($0) }.joined()
    }

    private static func links(in source: String) -> [String] {
        let file = { (text: String, isLink: Bool) in
            text.hasSuffix(".rs") ? URL(string: (isLink ? "link:" : "code:") + text) : nil
        }
        return markdownBlocks(source, canOpen: { $0.scheme == "https" }, file: file).flatMap { block in
            var texts = [block.text]
            if case let .table(rows) = block.kind { texts += rows.flatMap(\.self) }
            return texts.flatMap { $0.runs.compactMap(\.link?.absoluteString) }
        }
    }
}
