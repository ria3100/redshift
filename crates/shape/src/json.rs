// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The description as a file: the same for the same types, however the code is written.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::{Body, Declared, Field, Kind};

/// What `protocol.json` says of `types`, by name: neither their order nor that of fields counts, as
/// JSON has none.
#[must_use]
pub fn description(protocol: u32, types: &[Declared]) -> String {
    let types: BTreeMap<_, _> = types.iter().map(|one| (one.name, &one.body)).collect();
    let mut out = format!("{{\n  \"protocol\": {protocol},\n  \"types\": {{");
    for (index, (name, body)) in types.iter().enumerate() {
        out += if index == 0 { "\n" } else { ",\n" };
        let _ = write!(out, "    \"{name}\": {{");
        match body {
            Body::Struct(fields) => {
                let _ = write!(out, "\n      \"fields\": {}\n    }}", object(fields, 6));
            }
            Body::Choice { variants, other } => {
                let variants: BTreeMap<_, _> = variants
                    .iter()
                    .map(|variant| (&variant.name, &variant.fields))
                    .collect();
                let lines: Vec<String> = variants
                    .iter()
                    .map(|(name, fields)| format!("        \"{name}\": {}", object(fields, 8)))
                    .collect();
                let _ = write!(
                    out,
                    "\n      \"oneOf\": {{\n{}\n      }}",
                    lines.join(",\n")
                );
                if let Some(other) = other {
                    let _ = write!(out, ",\n      \"else\": \"{other}\"");
                }
                out += "\n    }";
            }
            Body::Names(names) => {
                let names: BTreeSet<_> = names.iter().map(|name| format!("\"{name}\"")).collect();
                let names: Vec<_> = names.into_iter().collect();
                let _ = write!(out, "\n      \"names\": [{}]\n    }}", names.join(", "));
            }
            Body::Written(how) => {
                let _ = write!(out, "\n      \"text\": \"{how}\"\n    }}");
            }
        }
    }
    out += "\n  }\n}\n";
    out
}

fn object(fields: &[Field], indent: usize) -> String {
    if fields.is_empty() {
        return "{}".to_owned();
    }
    let fields: BTreeMap<_, _> = fields
        .iter()
        .map(|field| (&field.name, &field.kind))
        .collect();
    let space = " ".repeat(indent);
    let lines: Vec<String> = fields
        .iter()
        .map(|(name, kind)| format!("{space}  \"{name}\": \"{}\"", word(kind)))
        .collect();
    format!("{{\n{}\n{space}}}", lines.join(",\n"))
}

fn word(kind: &Kind) -> String {
    match kind {
        Kind::Text => "text".to_owned(),
        Kind::Bool => "bool".to_owned(),
        Kind::List(inner) => format!("[{}]", word(inner)),
        Kind::Optional(inner) => format!("{}?", word(inner)),
        Kind::Array(inner, count) => format!("[{}; {count}]", word(inner)),
        Kind::Number(name) | Kind::Named(name) => (*name).to_owned(),
    }
}

/// Names that something in `types` has but nothing tells of, and names that are there twice.
#[must_use]
pub fn missing(types: &[Declared]) -> Vec<String> {
    fn named(kind: &Kind, all: &mut BTreeSet<&'static str>) {
        match kind {
            Kind::Named(name) => {
                all.insert(name);
            }
            Kind::List(inner) | Kind::Optional(inner) | Kind::Array(inner, _) => named(inner, all),
            Kind::Text | Kind::Bool | Kind::Number(_) => {}
        }
    }
    let mut used = BTreeSet::new();
    let mut there = BTreeSet::new();
    let mut out = Vec::new();
    for one in types {
        if !there.insert(one.name) {
            out.push(format!("{} is there twice", one.name));
        }
        match &one.body {
            Body::Struct(fields) => fields
                .iter()
                .for_each(|field| named(&field.kind, &mut used)),
            Body::Choice { variants, .. } => variants
                .iter()
                .flat_map(|variant| &variant.fields)
                .for_each(|field| named(&field.kind, &mut used)),
            Body::Names(_) | Body::Written(_) => {}
        }
    }
    out.extend(
        used.difference(&there)
            .map(|name| format!("{name} is not declared")),
    );
    out
}
