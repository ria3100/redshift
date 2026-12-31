// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import Foundation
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
