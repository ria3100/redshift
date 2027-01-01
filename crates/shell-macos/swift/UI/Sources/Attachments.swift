// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import ImageIO
import RedshiftUIBridge
import SwiftUI

private let thumbnailSide: CGFloat = 40
private let nameWidth: CGFloat = 160

/// Files that go, or went, with a message.
struct AttachmentList: View {
    let files: [AttachmentItem]
    /// Those that are still on their way.
    var coming: [ComingItem] = []
    let session: String
    /// Those that the keys of the conversation go through, if they do.
    var row: RowModel?
    /// Without it, they cannot be looked at from here.
    let show: ((AttachmentItem) -> Void)?
    /// Without it, the files stay.
    var remove: ((AttachmentItem) -> Void)?
    var stop: (ComingItem) -> Void = { _ in }

    var body: some View {
        FlowRow(spacing: Spacing.standard) {
            ForEach(files, id: \.path) { file in
                AttachmentChip(
                    file: file, session: session, stop: row?.stop(.file(file.path)),
                    show: show.map { show in { show(file) } }, remove: remove.map { remove in { remove(file) } }
                )
            }
            ForEach(coming, id: \.id) { item in ComingChip(item: item) { stop(item) } }
        }
    }
}

private struct ComingChip: View {
    let item: ComingItem
    let stop: () -> Void

    var body: some View {
        HStack(spacing: Spacing.standard) {
            HStack(spacing: Spacing.standard) {
                ProgressView().controlSize(.small)
                    .frame(width: thumbnailSide, height: thumbnailSide)
                    .background(Fill.hover)
                    .clipShape(RoundedRectangle.rounded(Radius.row))
                    .accessibilityHidden(true)
                Text(item.name)
                    .textRole(.caption)
                    .foregroundStyle(ColorRole.secondaryText)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .frame(maxWidth: nameWidth, alignment: .leading)
                    .fixedSize()
            }
            .padding(.trailing, Spacing.standard)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(L10n.attachOnWay(name: item.name))
            IconButton(L10n.attachStop(name: item.name), symbol: "xmark", action: stop)
        }
        .padding(.trailing, Spacing.small)
        .overlay { RoundedRectangle.rounded(Radius.row).stroke(Fill.border, lineWidth: 1) }
        .help(L10n.attachOnWay(name: item.name))
    }
}

private struct AttachmentChip: View {
    let file: AttachmentItem
    let session: String
    let stop: ListStop?
    let show: (() -> Void)?
    let remove: (() -> Void)?
    @State private var thumbnail: CGImage?

    var body: some View {
        HStack(spacing: Spacing.standard) {
            if let show {
                let button = Button(action: show) { content }
                    .buttonStyle(.bare(radius: Radius.row, ring: .inside))
                    .accessibilityLabel(L10n.attachShow(name: file.name))
                if let stop { button.listStop(stop) } else { button }
            } else {
                content
            }
            if let remove {
                IconButton(L10n.attachRemove(name: file.name), symbol: "xmark", action: remove)
            }
        }
        .padding(.trailing, remove == nil ? 0 : Spacing.small)
        .overlay { RoundedRectangle.rounded(Radius.row).stroke(Fill.border, lineWidth: 1) }
        .help(file.isImage ? file.name : file.path)
        .task(id: file.path) {
            if file.isImage { thumbnail = await Pictures.shared.picture(of: file.path, in: session) }
        }
    }

    private var content: some View {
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
        }
        .padding(.trailing, Spacing.standard)
        .contentShape(Rectangle())
    }
}

/// Small pictures of images, which come from the host.
private final class Pictures {
    static let shared = Pictures()
    /// Those who wait, by the path of the image.
    private var waiting: [String: [UUID: AsyncStream<Data>.Continuation]] = [:]

    /// Waits until there is one, or the view is gone.
    func picture(of path: String, in session: String) async -> CGImage? {
        let id = UUID()
        let (pictures, comes) = AsyncStream.makeStream(of: Data.self)
        waiting[path, default: [:]][id] = comes
        defer {
            waiting[path]?[id] = nil
            if waiting[path]?.isEmpty == true { waiting[path] = nil }
        }
        let (session, path) = (Array(session.utf8), Array(path.utf8))
        redshift_ui_sees_image(session, session.count, path, path.count)
        for await picture in pictures { return await decoded(picture) }
        return nil
    }

    func show(_ picture: Data, of path: String) {
        waiting[path]?.values.forEach { $0.yield(picture) }
    }
}

@concurrent
private nonisolated func decoded(_ picture: Data) async -> CGImage? {
    guard let source = CGImageSourceCreateWithData(picture as CFData, nil) else { return nil }
    return CGImageSourceCreateImageAtIndex(source, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary)
}

@_cdecl("redshift_ui_show_picture")
public func redshiftUIShowPicture(_ path: UnsafePointer<UInt8>?, _ pathLen: Int, _ data: UnsafePointer<UInt8>?, _ len: Int) {
    guard let path, let data else { return }
    let name = String(decoding: UnsafeBufferPointer(start: path, count: pathLen), as: UTF8.self)
    Pictures.shared.show(Data(bytes: data, count: len), of: name)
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
