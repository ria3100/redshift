// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import Foundation

/// Reads every sample of the types that screens have, and writes it again.
@main
private enum Test {
    static func main() throws {
        let file = try Data(contentsOf: URL(filePath: CommandLine.arguments[1]))
        guard let samples = try JSONSerialization.jsonObject(with: file) as? [String: [Any]] else {
            return fail("the samples are not lists by name")
        }
        for (name, type) in types {
            guard let all = samples[name], !all.isEmpty else { return fail("\(name) has no sample") }
            for sample in all {
                do {
                    var more = sample
                    if var fields = sample as? [String: Any] {
                        fields["ofALaterVersion"] = ["type": "new"]
                        more = fields
                    }
                    let value = try JSONDecoder().decode(type, from: data(more))
                    let back = try JSONSerialization.jsonObject(with: JSONEncoder().encode(value), options: .fragmentsAllowed)
                    guard try data(without(back)) == data(without(sample)) else {
                        return fail("\(name) is written otherwise: \(back)")
                    }
                } catch {
                    return fail("\(name) cannot be read: \(error)")
                }
            }
        }
        // Rows are counted, and an approval waits, so neither is left out.
        let row = try JSONDecoder().decode(ChatRow.self, from: Data(#"{"type":"new","id":7,"text":"a"}"#.utf8))
        guard row == .unreadable(id: 7) else { return fail("an unknown row is \(row)") }
        let kind = try JSONDecoder().decode(WorkKind.self, from: Data(#"{"type":"new"}"#.utf8))
        guard kind == .unknown else { return fail("an unknown kind of work is \(kind)") }
    }

    static func data(_ json: Any) throws -> Data {
        try JSONSerialization.data(withJSONObject: json, options: [.sortedKeys, .fragmentsAllowed])
    }

    /// Swift leaves out what is `nil`, which reads the same.
    static func without(_ json: Any) -> Any {
        switch json {
        case let fields as [String: Any]: fields.filter { !($0.value is NSNull) }.mapValues(without)
        case let all as [Any]: all.map(without)
        default: json
        }
    }

    static func fail(_ why: String) {
        print(why)
        exit(1)
    }
}
