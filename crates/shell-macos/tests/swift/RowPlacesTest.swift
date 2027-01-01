// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import Foundation

@main
private enum Test {
    static let heights: [(id: UInt32, height: CGFloat)] = (0..<60).map { index in
        let whole = CGFloat(16 + index * 37 % 400)
        return (id: UInt32(index * 2), height: whole + CGFloat(index) / 67)
    }

    static func places(_ anchor: Anchor<Int>, _ rows: ArraySlice<(id: UInt32, height: CGFloat)> = heights[...], width: CGFloat = 400) -> RowPlaces<Int> {
        RowPlaces(Array(rows), from: anchor, width: width, sizes: 1, spacing: 16)
    }

    static func main() {
        staysWhileScrolled()
        staysWhenNothingHappens()
        staysWhenRowsComeAndGo()
        keepsThePartWhenTheWidthChanges()
        print("ok")
    }

    static let start = Anchor(row: 20, top: 1390.9402985073068, sizes: 1, whole: 20000)

    static func staysWhileScrolled() {
        let first = places(start)
        var now = first
        for step in 0..<100_000 {
            let row = now.rows[step * 31 % now.rows.count]
            now = places(now.anchor(at: row.id, top: row.top + 7.3, whole: 20000)!)
        }
        for (a, b) in zip(first.rows, now.rows) { expect(abs(a.top - b.top) < 1e-6, "row \(a.id) went from \(a.top) to \(b.top)") }
        expect(abs(first.end - now.end) < 1e-6, "the end went from \(first.end) to \(now.end)")
    }

    /// The same row at the same place is no change, which would have all rows laid out again.
    static func staysWhenNothingHappens() {
        for row in places(start).rows {
            var anchor = places(start).anchor(at: row.id, top: row.top + 3.1, whole: nil)!
            for _ in 0..<3 {
                let again = places(anchor).anchor(at: row.id, top: row.top + 3.1, whole: nil)!
                expect(abs(again.top - anchor.top) < 1e-9, "row \(row.id) is held at \(again.top), not \(anchor.top)")
                anchor = again
            }
            expect(places(anchor).anchor(at: row.id, top: row.top + 3.1, whole: nil) == anchor, "row \(row.id) is held anew each time")
        }
    }

    static func staysWhenRowsComeAndGo() {
        let all = places(start)
        let anchor = all.anchor(at: 60, top: all.top(of: 60)!, whole: nil)!
        for row in places(anchor, heights[25..<40]).rows { expect(abs(row.top - all.top(of: row.id)!) < 1e-9, "row \(row.id) moved") }
        expect(all.anchor(at: 61, top: 0, whole: nil) == nil, "a row that is not there is held")
    }

    static func keepsThePartWhenTheWidthChanges() {
        let before = places(start)
        let row = before.rows[30]
        let shown = row.top + row.height / 4
        let wider = heights.map { (id: $0.id, height: $0.height * 2) }
        let after = places(before.anchor(at: row.id, top: shown, whole: nil)!, wider[...], width: 200)
        expect(abs(after.rows[30].top + after.rows[30].height / 4 - shown) < 1e-9, "another part of the row is at the top")
        let held = after.anchor(at: row.id, top: shown, whole: nil)!
        for (a, b) in zip(after.rows, places(held, wider[...], width: 200).rows) { expect(abs(a.top - b.top) < 1e-9, "row \(a.id) moved after the width changed") }
    }

    static func expect(_ holds: Bool, _ otherwise: String) {
        guard !holds else { return }
        print(otherwise)
        exit(1)
    }
}
