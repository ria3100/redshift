// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import RedshiftUIBridge
import SwiftUI

/// Whether Rust would open `url`.
func canOpen(_ url: URL) -> Bool {
    Array(url.absoluteString.utf8).withUnsafeBufferPointer { redshift_ui_can_open($0.baseAddress, $0.count) }
}

/// A screen whose links are opened by Rust, which decides about each.
struct Opening<Content: View>: View {
    let content: Content

    var body: some View {
        content.environment(\.openURL, OpenURLAction { url in
            Array(url.absoluteString.utf8).withUnsafeBufferPointer { redshift_ui_open($0.baseAddress, $0.count) }
            return .handled
        })
    }
}

/// Text whose links say in a tooltip where they lead.
struct LinkedText: View {
    let text: AttributedString

    var body: some View {
        if text.runs[\.link].contains(where: { $0.0 != nil }) {
            pieces.overlayPreferenceValue(Text.LayoutKey.self) { layouts in
                GeometryReader { area in
                    Addresses(places: places(of: layouts, in: area))
                }
                .accessibilityHidden(true)
            }
        } else {
            Text(text)
        }
    }

    private var pieces: Text {
        text.runs[\.link].reduce(Text(verbatim: "")) { before, run in
            let piece = Text(AttributedString(text[run.1]))
            return Text("\(before)\(run.0.map { piece.customAttribute(Address(url: $0)) } ?? piece)")
        }
    }

    /// One for each line that a link is on.
    private func places(of layouts: Text.LayoutKey.Value, in area: GeometryProxy) -> [Addresses.Place] {
        layouts.flatMap { text in
            let origin = area[text.origin]
            return text.layout.joined().compactMap { run in
                run[Address.self].map {
                    let rect = run.typographicBounds.rect.offsetBy(dx: origin.x, dy: origin.y)
                    return Addresses.Place(rect: rect, address: $0.url.absoluteString)
                }
            }
        }
    }
}

private struct Address: TextAttribute {
    let url: URL
}

/// Tooltips over a text that takes the pointer itself.
private struct Addresses: NSViewRepresentable {
    struct Place: Equatable {
        let rect: CGRect
        let address: String
    }

    let places: [Place]

    func makeNSView(context _: Context) -> AddressView { AddressView() }

    func updateNSView(_ view: AddressView, context _: Context) { view.places = places }
}

final class AddressView: NSView, NSViewToolTipOwner {
    fileprivate var places: [Addresses.Place] = [] {
        didSet {
            guard places != oldValue else { return }
            removeAllToolTips()
            for place in places { addToolTip(place.rect, owner: self, userData: nil) }
        }
    }

    override var isFlipped: Bool { true }

    override func hitTest(_: NSPoint) -> NSView? { nil }

    func view(_: NSView, stringForToolTip _: NSView.ToolTipTag, point: NSPoint, userData _: UnsafeMutableRawPointer?) -> String {
        places.first { $0.rect.contains(point) }?.address ?? ""
    }
}
