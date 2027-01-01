// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import DesignSystem
import QuickLookUI

private let textInset: CGFloat = 12

/// Shows what is in a file, as text or as Quick Look does. Its own panel also has a button that opens the file in
/// another app, which could run what an agent wrote.
private final class PreviewView: NSView {
    private let preview = QLPreviewView(frame: .zero, style: .normal)

    private lazy var scroll = NSTextView.scrollablePlainDocumentContentTextView()
    private lazy var note = NSTextField(labelWithString: L10n.attachCut)

    override var acceptsFirstResponder: Bool { true }

    func show(text: String, isCut: Bool) {
        stop()
        preview?.isHidden = true
        if scroll.superview == nil {
            let page = NSStackView(views: [scroll, note])
            page.orientation = .vertical
            page.translatesAutoresizingMaskIntoConstraints = true
            page.edgeInsets.bottom = 0
            page.frame = bounds
            page.autoresizingMask = [.width, .height]
            addSubview(page)
        }
        scroll.superview?.isHidden = false
        note.isHidden = !isCut
        (scroll.superview as? NSStackView)?.edgeInsets.bottom = isCut ? Spacing.standard : 0
        guard let view = scroll.documentView as? NSTextView else { return }
        view.isEditable = false
        view.font = .monospacedSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
        view.textContainerInset = NSSize(width: textInset, height: textInset)
        view.string = text
        view.scroll(.zero)
    }

    func show(_ url: URL) {
        guard let preview else { return }
        scroll.superview?.isHidden = true
        preview.isHidden = false
        if preview.superview == nil {
            // The window shows other files after it was closed.
            preview.shouldCloseWithWindow = false
            preview.frame = bounds
            preview.autoresizingMask = [.width, .height]
            addSubview(preview)
        }
        preview.previewItem = url as NSURL
    }

    /// Nothing goes on playing once the window is closed.
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard let window else { return }
        NotificationCenter.default.addObserver(self, selector: #selector(stop), name: NSWindow.willCloseNotification, object: window)
    }

    @objc private func stop() { preview?.previewItem = nil }

    /// As the panel of Quick Look does.
    override func keyDown(with event: NSEvent) {
        if event.charactersIgnoringModifiers == " " { window?.close() } else { super.keyDown(with: event) }
    }

    override func cancelOperation(_: Any?) { window?.close() }

    static func at(_ host: UnsafeMutableRawPointer) -> PreviewView? {
        Unmanaged<AnyObject>.fromOpaque(host).takeUnretainedValue() as? PreviewView
    }
}

/// Returns a +1 retained NSView.
@_cdecl("redshift_ui_preview_view")
public func redshiftUIPreviewView() -> UnsafeMutableRawPointer? {
    Unmanaged.passRetained(PreviewView() as NSView).toOpaque()
}

@_cdecl("redshift_ui_preview")
public func redshiftUIPreview(_ host: UnsafeMutableRawPointer?, _ path: UnsafePointer<UInt8>?, _ len: Int) {
    guard let host, let path else { return }
    PreviewView.at(host)?.show(URL(filePath: String(decoding: UnsafeBufferPointer(start: path, count: len), as: UTF8.self)))
}

@_cdecl("redshift_ui_preview_text")
public func redshiftUIPreviewText(_ host: UnsafeMutableRawPointer?, _ text: UnsafePointer<UInt8>?, _ len: Int, _ isCut: Bool) {
    guard let host else { return }
    PreviewView.at(host)?.show(text: String(decoding: UnsafeBufferPointer(start: text, count: len), as: UTF8.self), isCut: isCut)
}
