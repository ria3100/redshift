// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import RedshiftUIBridge
import SwiftUI

/// What Rust holds for a Swift screen: an AppKit view that hosts the SwiftUI content.
///
/// - With `rebuildsOnAppearance`, the hosting view is made again when the window's appearance
///   changes: glass inside an `NSHostingView` keeps the look it was first drawn with while colors
///   around it follow. Screens without glass leave it off. The screen's state lives in its
///   model, outside the hosting view, so nothing is lost.
/// - With `measures`, its height follows the content at the width AppKit gives it. That makes a
///   second copy of the content, so only small screens without side effects measure; screens that
///   fill the space Rust gives them (and long lists) do not.
/// - When Rust releases it, Rust is told, so the screen's pending requests are denied.
final class SwiftScreenHost<Model: AnyObject, Content: View>: NSView, SnapshotReceiver {
    let rust: RustBridge
    let model: Model
    private let content: (Model) -> Content
    private let apply: (Model, UnsafePointer<UInt8>?, Int) -> Bool
    private let rebuildsOnAppearance: Bool
    private let measures: Bool
    private var hosting: NSHostingView<Opening<Content>>?
    /// Measures the content at a given width (`NSHostingView` has no such call). It is a second
    /// copy of the content, so hosts are only for small screens without side effects when made.
    private var measure: NSHostingController<Opening<Content>>?
    private var appearanceName: NSAppearance.Name?
    /// The content's height at the current width: AppKit gives the width, SwiftUI wraps text in
    /// it, and this tells AppKit the resulting height.
    private lazy var height = heightAnchor.constraint(equalToConstant: 0)

    init(
        rust: RustBridge,
        model: Model,
        rebuildsOnAppearance: Bool,
        measures: Bool = true,
        apply: @escaping (Model, UnsafePointer<UInt8>?, Int) -> Bool,
        content: @escaping (Model) -> Content
    ) {
        self.rust = rust
        self.model = model
        self.content = content
        self.apply = apply
        self.rebuildsOnAppearance = rebuildsOnAppearance
        self.measures = measures
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        makeHosting()
        height.isActive = measures
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    isolated deinit {
        redshift_ui_view_closed(rust.view)
    }

    func receive(_ json: UnsafePointer<UInt8>?, _ len: Int) -> Bool {
        apply(model, json, len)
    }

    override func layout() {
        super.layout()
        guard let measure, bounds.width > 0 else { return }
        measure.rootView = Opening(content: content(model))
        let fitting = measure.sizeThatFits(in: NSSize(width: bounds.width, height: .greatestFiniteMagnitude)).height
        if abs(fitting - height.constant) > 0.5 {
            height.constant = fitting
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        guard rebuildsOnAppearance else { return }
        let name = effectiveAppearance.name
        if let appearanceName, appearanceName != name {
            makeHosting()
        }
        appearanceName = name
    }

    private func makeHosting() {
        let focused = window?.firstResponder.flatMap { $0 as? NSView }.map { $0.isDescendant(of: self) } ?? false
        hosting?.removeFromSuperview()
        let view = NSHostingView(rootView: Opening(content: content(model)))
        view.translatesAutoresizingMaskIntoConstraints = false
        // Content changes (a row appearing) invalidate the intrinsic size, which lays this view
        // out again; its height comes from `layout`.
        view.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        view.setContentHuggingPriority(.defaultLow, for: .vertical)
        if !measures {
            view.sizingOptions = []
        }
        addSubview(view)
        NSLayoutConstraint.activate([
            view.leadingAnchor.constraint(equalTo: leadingAnchor),
            view.trailingAnchor.constraint(equalTo: trailingAnchor),
            view.topAnchor.constraint(equalTo: topAnchor),
            view.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        hosting = view
        if measures {
            measure = NSHostingController(rootView: Opening(content: content(model)))
        }
        if focused { window?.makeFirstResponder(view) }
    }
}

/// `REDSHIFT_DEBUG_ACCESSIBILITY` (`contrast`, `opaque`, `still`): screens look as with those
/// accessibility settings on, for checking them without changing the system's. Only in a debug build.
#if DEBUG
    let debugAccessibility = AccessibilityPreview(ProcessInfo.processInfo.environment["REDSHIFT_DEBUG_ACCESSIBILITY"])
#else
    let debugAccessibility: AccessibilityPreview? = nil
#endif

/// A host that takes new snapshots from Rust.
protocol SnapshotReceiver: AnyObject {
    /// Returns whether it could be read.
    func receive(_ json: UnsafePointer<UInt8>?, _ len: Int) -> Bool
}

/// Applies a snapshot from Rust to the screen `host` is. Returns whether it could be read.
@_cdecl("redshift_ui_update")
public func redshiftUIUpdate(_ host: UnsafeMutableRawPointer?, _ json: UnsafePointer<UInt8>?, _ len: Int) -> Bool {
    guard let host else { return false }
    let object = Unmanaged<AnyObject>.fromOpaque(host).takeUnretainedValue()
    return (object as? SnapshotReceiver)?.receive(json, len) ?? false
}

/// The model of the screen `host` is.
func model<Model: AnyObject>(_ type: Model.Type, of host: UnsafeMutableRawPointer?) -> Model? {
    guard let host else { return nil }
    let object = Unmanaged<AnyObject>.fromOpaque(host).takeUnretainedValue()
    return (object as? any ModelHolder)?.anyModel as? Model
}

/// That of the view that is `host`.
func connection(of host: UnsafeMutableRawPointer?) -> Connection? {
    guard let host else { return nil }
    return (Unmanaged<AnyObject>.fromOpaque(host).takeUnretainedValue() as? any ModelHolder)?.rust.connection
}

protocol ModelHolder: AnyObject {
    var anyModel: AnyObject { get }
    var rust: RustBridge { get }
}

extension SwiftScreenHost: ModelHolder {
    var anyModel: AnyObject { model }
}
