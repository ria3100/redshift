// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import Foundation
import RedshiftUIBridge

/// Sends actions to Rust. They are queued and run after the current event, so a view may send
/// from anywhere, including while Rust is updating it.
struct RustBridge {
    let view: UInt64
    /// With the host that the view is of.
    let connection = Connection()
    /// The other machine that the actions are about; `nil` is the one of the view.
    private(set) var machine: String?

    init(view: UInt64) { self.view = view }

    /// For what is on that machine, in a view that has several.
    func on(_ machine: String?) -> RustBridge {
        var bridge = self
        bridge.machine = machine
        return bridge
    }

    func send(_ action: Action) {
        guard let json = try? JSONEncoder().encode(action) else { return }
        json.withUnsafeBytes { bytes in
            redshift_ui_action(view, machine, bytes.baseAddress?.assumingMemoryBound(to: UInt8.self), bytes.count)
        }
    }
}

/// Decodes `len` bytes of JSON from Rust.
nonisolated func decode<T: Decodable>(_ type: T.Type, _ json: UnsafePointer<UInt8>?, _ len: Int) -> T? {
    guard let json else { return nil }
    return try? JSONDecoder().decode(type, from: Data(bytes: json, count: len))
}

/// A value for a Fluent variable.
nonisolated public protocol L10nArgument: Encodable, Sendable {}
extension String: L10nArgument {}
extension Int: L10nArgument {}

/// Looks up a UI string in Rust's Fluent catalogs. Called by the generated `L10n` keys.
nonisolated func localized(_ key: String, _ args: [String: any L10nArgument] = [:]) -> String {
    var argsJSON: String?
    if !args.isEmpty {
        let object = args.mapValues { AnyEncodable($0) }
        argsJSON = (try? JSONEncoder().encode(object)).flatMap { String(data: $0, encoding: .utf8) }
    }
    let raw: UnsafeMutablePointer<CChar>? = key.withCString { key in
        if let argsJSON {
            return argsJSON.withCString { redshift_ui_text(key, $0) }
        }
        return redshift_ui_text(key, nil)
    }
    guard let raw else { return key }
    defer { redshift_ui_free_string(raw) }
    return String(cString: raw)
}

/// `text` with every character that would not show as its code, or `nil` if it has none.
nonisolated func visible(_ text: String) -> String? {
    var text = text
    guard let raw = text.withUTF8({ redshift_ui_visible($0.baseAddress, $0.count) }) else { return nil }
    defer { redshift_ui_free_string(raw) }
    return String(cString: raw)
}

nonisolated private struct AnyEncodable: Encodable {
    let value: any Encodable
    init(_ value: any Encodable) { self.value = value }
    func encode(to encoder: any Encoder) throws { try value.encode(to: encoder) }
}
