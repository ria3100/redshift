// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Prints what the blocks of each Markdown text read as. The texts and the answer are JSON.

import Foundation

@main
enum MarkdownBlocksTest {
    static func main() throws {
        let texts = try JSONDecoder().decode([String].self, from: Data(CommandLine.arguments[1].utf8))
        let read = texts.map { markdownBlocks($0).flatMap(\.texts).filter { !$0.isEmpty } }
        try FileHandle.standardOutput.write(contentsOf: JSONEncoder().encode(read))
    }
}
