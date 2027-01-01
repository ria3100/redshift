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

/// Links to files that an agent names. Only `Markdown` makes them: what an agent writes cannot have one
/// (`canOpen` refuses them, and Rust finds no file in them).
enum FileLink {
    private static let scheme = "redshift-file"

    /// To the file that a link to `text` leads to, or that `text` means as code.
    static func found(in text: String, isLink: Bool) -> URL? {
        var text = text
        guard let raw = text.withUTF8({ redshift_ui_file_in($0.baseAddress, $0.count, isLink) }) else { return nil }
        defer { redshift_ui_free_string(raw) }
        let place = String(cString: raw).addingPercentEncoding(withAllowedCharacters: .alphanumerics)
        return place.flatMap { URL(string: "\(scheme):\($0)") }
    }

    /// As the agent wrote it.
    static func place(of url: URL) -> String? {
        guard url.scheme == scheme else { return nil }
        return url.absoluteString.dropFirst(scheme.count + 1).removingPercentEncoding
    }
}

extension EnvironmentValues {
    /// Agents' files are links here.
    @Entry var linksFiles = false
}

/// A screen whose links are opened by Rust, which decides about each.
struct Opening<Content: View>: View {
    let content: Content

    var body: some View { content.opening(files: nil) }
}

extension View {
    /// Without `files`, what an agent names as a file is only text.
    func opening(files: ((String) -> Void)?) -> some View {
        environment(\.linksFiles, files != nil)
            .environment(\.openURL, OpenURLAction { url in
                if let place = FileLink.place(of: url) {
                    files?(place)
                } else {
                    Array(url.absoluteString.utf8).withUnsafeBufferPointer { redshift_ui_open($0.baseAddress, $0.count) }
                }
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
                    return Addresses.Place(rect: rect, address: FileLink.place(of: $0.url) ?? $0.url.absoluteString)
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
