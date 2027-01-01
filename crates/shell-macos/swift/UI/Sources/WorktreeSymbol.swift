// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import SwiftUI

private let size = CGSize(width: 14, height: 12)
private let lineWidth: CGFloat = 1.1
private nonisolated let dot: CGFloat = 1.3

/// A folder with a branch in its corner, for what SF Symbols has nothing. Beside text of the size `caption`.
struct WorktreeSymbol: View {
    var body: some View {
        ZStack {
            Lines().stroke(style: StrokeStyle(lineWidth: lineWidth, lineCap: .round, lineJoin: .round))
            Dots().fill()
        }
        .frame(width: size.width, height: size.height)
    }
}

private nonisolated let top = CGPoint(x: 8, y: 6.3)
private nonisolated let side = CGPoint(x: 12.3, y: 8.4)

private nonisolated struct Lines: Shape {
    func path(in _: CGRect) -> Path {
        Path { path in
            // The folder, open where the branch is.
            path.move(to: CGPoint(x: 5.4, y: 10.6))
            path.addLine(to: CGPoint(x: 2.1, y: 10.6))
            path.addQuadCurve(to: CGPoint(x: 0.7, y: 9.2), control: CGPoint(x: 0.7, y: 10.6))
            path.addLine(to: CGPoint(x: 0.7, y: 2.4))
            path.addQuadCurve(to: CGPoint(x: 2.1, y: 1), control: CGPoint(x: 0.7, y: 1))
            path.addLine(to: CGPoint(x: 4.5, y: 1))
            path.addLine(to: CGPoint(x: 6, y: 2.6))
            path.addLine(to: CGPoint(x: 11.6, y: 2.6))
            path.addQuadCurve(to: CGPoint(x: 13, y: 4), control: CGPoint(x: 13, y: 2.6))
            path.addLine(to: CGPoint(x: 13, y: 5))
            // The branch.
            path.move(to: top)
            path.addLine(to: CGPoint(x: top.x, y: 11.4))
            path.move(to: CGPoint(x: top.x, y: 10.6))
            path.addQuadCurve(to: side, control: CGPoint(x: side.x, y: 10.6))
        }
    }
}

private nonisolated struct Dots: Shape {
    func path(in _: CGRect) -> Path {
        Path { path in
            for center in [top, side] {
                path.addEllipse(in: CGRect(x: center.x - dot, y: center.y - dot, width: 2 * dot, height: 2 * dot))
            }
        }
    }
}
