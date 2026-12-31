// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Whether the description of the types is how they are written: samples are made from it alone, and
//! have to come back as they are. The description and small samples of all types are kept in files,
//! where a change shows, and which other languages can read.

use std::collections::BTreeMap;
use std::path::PathBuf;

use redshift_shape::{Body, Declared, Kind, description, missing};
use redshift_vt::{
    Edit, Key, KeyAction, KeyEvent, Modifiers, MouseAction, MouseButton, MouseEvent, OptionKey,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::message::{self, Bytes, PROTOCOL, Part, Shown, Typed, all_declared};

/// How deep types are put into each other. What can be left out is, beyond it.
const DEEP: usize = 6;

struct Samples(BTreeMap<&'static str, Body>);

impl Samples {
    fn new() -> Self {
        let types = all_declared().into_iter();
        Self(types.map(|Declared { name, body }| (name, body)).collect())
    }

    fn value(&self, kind: &Kind, deep: usize) -> Value {
        match kind {
            // Also one character, and Base64.
            Kind::Text => "a".into(),
            Kind::Bool => true.into(),
            Kind::Number("f32" | "f64") => 0.5.into(),
            Kind::Number(_) => 7.into(),
            Kind::List(_) if deep == 0 => json!([]),
            Kind::List(inner) => json!([self.value(inner, deep)]),
            Kind::Optional(_) if deep == 0 => Value::Null,
            Kind::Optional(inner) => self.value(inner, deep),
            Kind::Array(inner, count) => vec![self.value(inner, deep); *count].into(),
            Kind::Named(name) => self.all(name, deep.saturating_sub(1)).swap_remove(0),
        }
    }

    fn object<'a>(
        &self,
        fields: impl IntoIterator<Item = &'a redshift_shape::Field>,
        deep: usize,
    ) -> Map<String, Value> {
        let fields = fields.into_iter();
        fields
            .map(|field| (field.name.clone(), self.value(&field.kind, deep)))
            .collect()
    }

    /// One for each variant.
    fn all(&self, name: &str, deep: usize) -> Vec<Value> {
        match &self.0[name] {
            Body::Struct(fields) => vec![self.object(fields, deep).into()],
            Body::Choice { variants, .. } => {
                let sample = |variant: &redshift_shape::Variant| {
                    let mut object = self.object(&variant.fields, deep);
                    object.insert("type".into(), variant.name.clone().into());
                    object.into()
                };
                variants.iter().map(sample).collect()
            }
            Body::Names(names) => names.iter().map(|name| name.clone().into()).collect(),
            Body::Written(_) => vec!["YQ==".into()],
        }
    }
}

fn again<T: DeserializeOwned + Serialize>(json: &str) -> serde_json::Result<String> {
    serde_json::from_str::<T>(json).and_then(|it| serde_json::to_string(&it))
}

/// Reads a type by its name and writes it again.
fn written_back(name: &str, value: &Value) -> serde_json::Result<Value> {
    let json = value.to_string();
    let written = message::written_back(name, &json)
        .or_else(|| crate::contract::written_back(name, &json))
        .unwrap_or_else(|| match name {
            "Typed" => again::<Typed>(&json),
            "Bytes" => again::<Bytes>(&json),
            "KeyEvent" => again::<KeyEvent>(&json),
            "Modifiers" => again::<Modifiers>(&json),
            "MouseEvent" => again::<MouseEvent>(&json),
            "Key" => again::<Key>(&json),
            "KeyAction" => again::<KeyAction>(&json),
            "OptionKey" => again::<OptionKey>(&json),
            "Edit" => again::<Edit>(&json),
            "MouseAction" => again::<MouseAction>(&json),
            "MouseButton" => again::<MouseButton>(&json),
            _ => Err(serde::de::Error::custom("not read here")),
        });
    written.and_then(|json| serde_json::from_str(&json))
}

fn fields_of<'a>(body: &'a Body, sample: &Value) -> &'a [redshift_shape::Field] {
    match body {
        Body::Struct(fields) => fields,
        Body::Choice { variants, .. } => {
            let is_it = |variant: &&redshift_shape::Variant| sample["type"] == *variant.name;
            &variants.iter().find(is_it).expect("its own type").fields
        }
        Body::Names(_) | Body::Written(_) => &[],
    }
}

#[test]
fn every_type_is_written_as_it_is_described() {
    let samples = Samples::new();
    for name in samples.0.keys() {
        for sample in samples.all(name, DEEP) {
            let back = written_back(name, &sample);
            assert_eq!(back.ok().as_ref(), Some(&sample), "{name}");
        }
        // With nothing in what can be empty.
        for sample in samples.all(name, 0) {
            let back = written_back(name, &sample);
            assert_eq!(back.ok().as_ref(), Some(&sample), "{name}");
        }
    }
}

#[test]
fn only_what_can_be_none_can_be_left_out() {
    let samples = Samples::new();
    for (name, body) in &samples.0 {
        for sample in samples.all(name, 1) {
            for field in fields_of(body, &sample) {
                let mut less = sample.clone();
                less.as_object_mut().unwrap().remove(&field.name);
                let is_read = written_back(name, &less).is_ok();
                let is_optional = matches!(field.kind, Kind::Optional(_));
                assert_eq!(is_read, is_optional, "{name}: {}", field.name);
            }
        }
    }
}

#[test]
fn a_screen_reads_every_snapshot() {
    for sample in Samples::new().all("Snapshot", DEEP) {
        let Shown { part, body } = serde_json::from_str(&sample.to_string()).unwrap();
        assert_eq!(body.get(), sample["body"].to_string());
        assert_eq!(
            serde_json::from_value::<Part>(sample["type"].clone()).unwrap(),
            part
        );
    }
}

#[test]
fn the_description_is_written() {
    let types = all_declared();
    assert_eq!(missing(&types), [""; 0]);
    write("protocol.json", &description(PROTOCOL, &types));
}

#[test]
fn the_samples_are_written() {
    let samples = Samples::new();
    let all = samples.0.keys().map(|name| {
        let lines = samples.all(name, 1).into_iter();
        let lines: Vec<_> = lines.map(|sample| format!("    {sample}")).collect();
        format!("  \"{name}\": [\n{}\n  ]", lines.join(",\n"))
    });
    let all: Vec<_> = all.collect();
    write("samples.json", &format!("{{\n{}\n}}\n", all.join(",\n")));
}

fn write(name: &str, text: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(name);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
        std::fs::write(&path, text).unwrap();
    }
}
