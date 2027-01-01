// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import Foundation

/// Where the placed rows are: everything else follows from the place of one of them, so rows can
/// come and go around it while what shows stays where it is, also in the middle of a scroll.
nonisolated struct Anchor<Sizes: Equatable & Sendable>: Equatable, Sendable {
    var row: UInt32
    var top: CGFloat
    /// What of it was above what shows, how high it was, and how wide the rows and how large their text
    /// were. With others that part of it stays where it is, since all heights change.
    var above: CGFloat = 0
    var height: CGFloat = 0
    var width: CGFloat = 0
    var sizes: Sizes
    /// The height of the whole conversation, `nil` when it ends with the last placed row.
    var whole: CGFloat?
}

/// Rows one under another, all from where one of them is. What a view tells of its place is rounded to
/// pixels; an anchor comes from here instead, so that it puts every row where it already is.
nonisolated struct RowPlaces<Sizes: Equatable & Sendable>: Sendable {
    struct Row: Sendable {
        let id: UInt32
        let height: CGFloat
        fileprivate(set) var top: CGFloat = 0
    }

    private(set) var rows: [Row]
    /// Where the last one ends.
    private(set) var end: CGFloat
    private let width: CGFloat
    private let sizes: Sizes

    init(_ heights: [(id: UInt32, height: CGFloat)], from anchor: Anchor<Sizes>, width: CGFloat, sizes: Sizes, spacing: CGFloat) {
        self.width = width
        self.sizes = sizes
        rows = heights.map { Row(id: $0.id, height: $0.height) }
        var top: CGFloat = 0
        var shift = anchor.top
        for index in rows.indices {
            let row = rows[index]
            if row.id == anchor.row {
                shift = anchor.top - top
                if anchor.height > 0, abs(anchor.width - width) > 0.5 || anchor.sizes != sizes { shift += anchor.above * (1 - row.height / anchor.height) }
            }
            rows[index].top = top
            top += row.height + spacing
        }
        for index in rows.indices { rows[index].top += shift }
        end = max(top - spacing, 0) + shift
    }

    func top(of id: UInt32) -> CGFloat? { rows.first { $0.id == id }?.top }

    /// Has the row `id` stay. `top` is where what shows begins, among the rows.
    func anchor(at id: UInt32, top: CGFloat, whole: CGFloat?) -> Anchor<Sizes>? {
        guard let row = rows.first(where: { $0.id == id }) else { return nil }
        let above = min(max(top - row.top, 0), row.height)
        return Anchor(row: id, top: row.top, above: above, height: row.height, width: width, sizes: sizes, whole: whole)
    }
}
