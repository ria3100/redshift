// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Writes the types of the protocol for Swift, which the next build of the app compiles. It is not a
//! test of the app, as that only builds once they are there.

use std::fmt::Write as _;
use std::path::Path;

use redshift_protocol::contract;
use redshift_shape::{Body, Declared, Field, Kind, Variant, missing};

const HEADER: &str = "\
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Generated from crates/protocol/src/contract.rs by `cargo test`; do not edit.

import Foundation
";

fn swift(kind: &Kind) -> String {
    match kind {
        Kind::Text => "String".into(),
        Kind::Bool => "Bool".into(),
        Kind::Number("u32") => "UInt32".into(),
        Kind::Number("u64") => "UInt64".into(),
        Kind::Number("i64") => "Int64".into(),
        Kind::Number("f64") => "Double".into(),
        Kind::Number(other) => panic!("{other} has no type in Swift yet"),
        Kind::List(inner) => format!("[{}]", swift(inner)),
        Kind::Optional(inner) => format!("{}?", swift(inner)),
        Kind::Array(..) => panic!("arrays have no type in Swift yet"),
        Kind::Named(name) => (*name).into(),
    }
}

fn parameters(fields: &[Field]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .map(|field| format!("{}: {}", field.name, swift(&field.kind)))
        .collect();
    fields.join(", ")
}

fn swift_struct(name: &str, fields: &[Field]) -> String {
    let mut out = format!("nonisolated public struct {name}: Codable, Hashable, Sendable {{\n");
    for Field { name, kind } in fields {
        let _ = writeln!(out, "    public var {name}: {}", swift(kind));
    }
    let _ = writeln!(out, "\n    public init({}) {{", parameters(fields));
    for Field { name, .. } in fields {
        let _ = writeln!(out, "        self.{name} = {name}");
    }
    out += "    }\n}\n";
    out
}

/// An enum with associated values, coded as serde does it. All that are not known are read as `other`.
fn swift_enum(name: &str, variants: &[Variant], other: Option<&str>) -> String {
    let mut out = format!("nonisolated public enum {name}: Codable, Hashable, Sendable {{\n");
    for Variant { name, fields } in variants {
        let _ = if fields.is_empty() {
            writeln!(out, "    case {name}")
        } else {
            writeln!(out, "    case {name}({})", parameters(fields))
        };
    }
    let fields = variants.iter().flat_map(|variant| &variant.fields);
    let mut keys: Vec<&str> = fields.map(|field| &*field.name).collect();
    keys.sort_unstable();
    keys.dedup();
    keys.insert(0, "type");
    let _ = writeln!(
        out,
        "\n    private enum CodingKeys: String, CodingKey {{\n        case {}\n    }}",
        keys.join(", ")
    );
    out += &decoder(variants, other);
    out += &encoder(variants);
    out += "}\n";
    out
}

fn decoder(variants: &[Variant], other: Option<&str>) -> String {
    let mut out = String::from("\n    public init(from decoder: any Decoder) throws {\n");
    out += "        let container = try decoder.container(keyedBy: CodingKeys.self)\n";
    out += "        switch try container.decode(String.self, forKey: .type) {\n";
    let is_other = |variant: &&Variant| Some(&*variant.name) == other;
    let (last, first): (Vec<_>, Vec<_>) = variants.iter().partition(is_other);
    for Variant { name, fields } in first.into_iter().chain(last) {
        let _ = if Some(&**name) == other {
            writeln!(out, "        default:")
        } else {
            writeln!(out, "        case \"{name}\":")
        };
        if fields.is_empty() {
            let _ = writeln!(out, "            self = .{name}");
            continue;
        }
        let values = fields.iter().map(|Field { name, kind }| {
            let (how, kind) = match kind {
                Kind::Optional(inner) => ("decodeIfPresent", swift(inner)),
                kind => ("decode", swift(kind)),
            };
            format!("{name}: try container.{how}({kind}.self, forKey: .{name})")
        });
        let values: Vec<String> = values.collect();
        let _ = writeln!(out, "            self = .{name}({})", values.join(", "));
    }
    if other.is_some() {
        out += "        }\n    }\n";
        return out;
    }
    out += "        case let other:\n";
    out += "            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: \"unknown \\(other)\")\n";
    out += "        }\n    }\n";
    out
}

fn encoder(variants: &[Variant]) -> String {
    let mut out = String::from("\n    public func encode(to encoder: any Encoder) throws {\n");
    out += "        var container = encoder.container(keyedBy: CodingKeys.self)\n";
    out += "        switch self {\n";
    for Variant { name, fields } in variants {
        if fields.is_empty() {
            let _ = writeln!(out, "        case .{name}:");
        } else {
            let names: Vec<&str> = fields.iter().map(|field| &*field.name).collect();
            let _ = writeln!(out, "        case let .{name}({}):", names.join(", "));
        }
        let _ = writeln!(
            out,
            "            try container.encode(\"{name}\", forKey: .type)"
        );
        for Field { name, kind } in fields {
            let how = match kind {
                Kind::Optional(_) => "encodeIfPresent",
                _ => "encode",
            };
            let _ = writeln!(
                out,
                "            try container.{how}({name}, forKey: .{name})"
            );
        }
    }
    out += "        }\n    }\n";
    out
}

fn source(types: &[Declared]) -> String {
    let types = types.iter().map(|Declared { name, body }| match body {
        Body::Struct(fields) => format!("\n{}", swift_struct(name, fields)),
        Body::Choice { variants, other } => {
            format!("\n{}", swift_enum(name, variants, other.as_deref()))
        }
        Body::Names(_) | Body::Written(_) => panic!("{name} has no type in Swift yet"),
    });
    [HEADER.to_owned()].into_iter().chain(types).collect()
}

#[test]
fn the_types_are_written_for_swift() {
    let types = contract::declared();
    assert_eq!(missing(&types), [""; 0]);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../shell-macos/swift/UI/Generated/Contract.swift");
    let source = source(&types);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(source.as_str()) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, source).unwrap();
    }
}
