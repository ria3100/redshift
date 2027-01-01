// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import SwiftUI

/// Where a shortcut opens the choices of a SwiftUI `Menu`, which nothing but the user can open.
final class MenuPlace: NSObject {
    fileprivate weak var view: NSView?
    private var choose: (Int) -> Void = { _ in }

    /// Opens a menu under the place, if it is in a window, and says which of `names` the user chose.
    /// Runs a nested event loop.
    func open(title: String, names: [String], current: Int?, choose: @escaping (Int) -> Void) {
        guard let view, view.window != nil else { return }
        self.choose = choose
        let menu = NSMenu()
        menu.addItem(.sectionHeader(title: title))
        for (index, name) in names.enumerated() {
            let item = menu.addItem(withTitle: name, action: #selector(chosen), keyEquivalent: "")
            item.target = self
            item.tag = index
            item.state = index == current ? .on : .off
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: view.isFlipped ? view.bounds.maxY : 0), in: view)
    }

    @objc private func chosen(_ item: NSMenuItem) { choose(item.tag) }
}

/// Lies behind the button of a `Menu`. Of the buttons that `ViewThatFits` measures, only the one that
/// is shown comes into a window.
struct MenuAnchor: NSViewRepresentable {
    let place: MenuPlace

    func makeNSView(context _: Context) -> NSView { AnchorView(place) }

    func updateNSView(_: NSView, context _: Context) {}
}

private final class AnchorView: NSView {
    private let place: MenuPlace

    init(_ place: MenuPlace) {
        self.place = place
        super.init(frame: .zero)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) { fatalError("made in code") }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { place.view = self }
    }

    override func hitTest(_: NSPoint) -> NSView? { nil }
}
