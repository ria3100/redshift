// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import ImageIO
import SwiftUI

private let thumbnailSide: CGFloat = 40
private let nameWidth: CGFloat = 160

/// Files that go, or went, with a message.
struct AttachmentList: View {
    let files: [AttachmentItem]
    /// Without it, the files stay.
    var remove: ((AttachmentItem) -> Void)?

    var body: some View {
        FlowRow(spacing: Spacing.standard) {
            ForEach(files, id: \.path) { file in
                AttachmentChip(file: file, remove: remove.map { remove in { remove(file) } })
            }
        }
    }
}

private struct AttachmentChip: View {
    let file: AttachmentItem
    let remove: (() -> Void)?
    @State private var thumbnail: CGImage?

    var body: some View {
        HStack(spacing: Spacing.standard) {
            Group {
                if let thumbnail {
                    Image(decorative: thumbnail, scale: 1).resizable().scaledToFill()
                } else {
                    Image(systemName: file.isImage ? "photo" : "doc").foregroundStyle(ColorRole.secondaryText)
                }
            }
            .frame(width: thumbnailSide, height: thumbnailSide)
            .background(Fill.hover)
            .clipShape(RoundedRectangle.rounded(Radius.row))
            .accessibilityHidden(true)
            Text(file.name)
                .textRole(.caption)
                .lineLimit(1)
                .truncationMode(.middle)
                .frame(maxWidth: nameWidth, alignment: .leading)
                .fixedSize()
            if let remove {
                IconButton(L10n.attachRemove(name: file.name), symbol: "xmark", action: remove)
            }
        }
        .padding(.trailing, remove == nil ? Spacing.standard : 0)
        .overlay { RoundedRectangle.rounded(Radius.row).stroke(Fill.border, lineWidth: 1) }
        .help(file.isImage ? file.name : file.path)
        .task(id: file.path) {
            if file.isImage { thumbnail = await loadThumbnail(file.path, side: Int(thumbnailSide * 2)) }
        }
    }
}

@concurrent
private nonisolated func loadThumbnail(_ path: String, side: Int) async -> CGImage? {
    guard let source = CGImageSourceCreateWithURL(URL(filePath: path) as CFURL, nil) else { return nil }
    return CGImageSourceCreateThumbnailAtIndex(source, 0, [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceThumbnailMaxPixelSize: side,
    ] as CFDictionary)
}

/// Lays its views in rows, as many in each as fit.
private struct FlowRow: Layout {
    let spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let places = places(subviews, width: proposal.width ?? .infinity)
        return CGSize(width: places.map(\.maxX).max() ?? 0, height: places.map(\.maxY).max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        for (view, place) in zip(subviews, places(subviews, width: bounds.width)) {
            view.place(at: CGPoint(x: bounds.minX + place.minX, y: bounds.minY + place.minY), proposal: ProposedViewSize(place.size))
        }
    }

    private func places(_ subviews: Subviews, width: CGFloat) -> [CGRect] {
        var next = CGPoint.zero
        var rowHeight: CGFloat = 0
        return subviews.map { view in
            let size = view.sizeThatFits(.unspecified)
            if next.x > 0, next.x + size.width > width {
                next = CGPoint(x: 0, y: next.y + rowHeight + spacing)
                rowHeight = 0
            }
            defer {
                next.x += size.width + spacing
                rowHeight = max(rowHeight, size.height)
            }
            return CGRect(origin: next, size: size)
        }
    }
}
