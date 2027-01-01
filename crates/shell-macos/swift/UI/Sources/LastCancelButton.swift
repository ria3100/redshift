// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import SwiftUI

/// A button that Esc presses too, but only where nothing else has a use for it.
struct LastCancelButton<Label: View>: View {
    let action: () -> Void
    @ViewBuilder let label: Label

    var body: some View {
        Button {
            // All else takes Esc before this, except for a text that is being composed.
            if NSApp.currentEvent?.type != .leftMouseUp, NSApp.isComposing { return }
            action()
        } label: { label }
            .keyboardShortcut(.cancelAction)
    }
}

extension NSApplication {
    /// An input method composes a text in some window.
    var isComposing: Bool {
        windows.contains { ($0.firstResponder as? NSTextView)?.hasMarkedText() == true }
    }
}
