// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import SwiftUI

/// A picker whose choice may not come about, as when the user is asked first and does not agree. It
/// goes back to `value` by itself, so that a menu never marks what does not hold.
struct AnswerablePicker<Value: Hashable, Options: View>: View {
    private let title: String
    private let value: Value
    private let choose: (Value) -> Void
    private let options: Options
    @State private var chosen: Value?

    init(_ title: String, value: Value, choose: @escaping (Value) -> Void, @ViewBuilder options: () -> Options) {
        self.title = title
        self.value = value
        self.choose = choose
        self.options = options()
    }

    var body: some View {
        Picker(title, selection: Binding { chosen ?? value } set: { new in
            chosen = new
            choose(new)
            // AppKit marks the item again when the menu has closed. Until then the run loop is in
            // another mode, and SwiftUI only corrects the mark if the selection changes after that.
            RunLoop.main.perform(inModes: [.default]) {
                MainActor.assumeIsolated { chosen = nil }
            }
        }) { options }
    }
}
