// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import AppKit
import RedshiftUIBridge

/// The keys for something, which `shortcuts.rs` has.
typealias Shortcut = RedshiftShortcut

/// The keys that take a choice of a question.
enum ChoiceShortcut {
    /// Counts from 1. Only the first choices have keys.
    static func text(_ number: Int) -> String? {
        guard let raw = redshift_ui_choice_shortcut(number) else { return nil }
        defer { redshift_ui_free_string(raw) }
        return String(cString: raw)
    }

    /// The number of the choice that the event is for.
    static func number(_ event: NSEvent) -> UInt32? {
        let number = redshift_ui_choice(Unmanaged.passUnretained(event).toOpaque())
        return number == 0 ? nil : UInt32(number)
    }
}

extension Shortcut {
    var text: String {
        guard let raw = redshift_ui_shortcut(self) else { return "" }
        defer { redshift_ui_free_string(raw) }
        return String(cString: raw)
    }

    /// For a tooltip.
    func after(_ label: String) -> String { "\(label) (\(text))" }

    func matches(_ event: NSEvent) -> Bool {
        redshift_ui_shortcut_matches(self, Unmanaged.passUnretained(event).toOpaque())
    }
}
