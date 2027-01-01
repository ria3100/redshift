// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import Foundation

@main
private enum Test {
    static func main() {
        let kept = TextSizes(conversation: ReadingSize.conversation.standard, code: ReadingSize.code.standard)
        check(kept == TextSizes(), "the standard sizes are those of the roles")
        for role in TextRole.allCases {
            check(kept.size(role) == role.size && kept.codeSize(role) == role.size, "\(role) has its size")
        }
        check(kept.codeWidth(34) == 34 && kept.width(20, .listRow) == 20, "a width stays with the size")

        let small = TextSizes(conversation: 12, code: 11)
        check([.listRow, .body, .caption].map(small.size) == [12, 11, 10], "notes get no smaller than 10")
        check([.body, .caption].map(small.codeSize) == [11, 10], "nor does small code")

        let large = TextSizes(conversation: 20, code: 18)
        check([.heading, .listRow, .body, .caption].map(large.size) == [23, 20, 19, 17], "all roles get larger")
        check([.body, .caption].map(large.codeSize) == [18, 16], "so does code")
        check(large.codeWidth(33) == 48 && large.width(20, .listRow) == 29, "a width grows with the size")

        let odd = TextSizes(conversation: 400, code: -3)
        check(odd == TextSizes(conversation: 20, code: 11), "what cannot be chosen counts as the nearest that can")
        for size in ReadingSize.allCases { check(size.choices.contains(size.standard), "\(size) can be set back") }
        print("ok")
    }

    static func check(_ holds: Bool, _ what: String) {
        guard !holds else { return }
        print("not so: \(what)")
        exit(1)
    }
}
