// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The forms with which MCP servers ask the user, as questions.

use serde_json::{Map, Value, json};

use crate::{Choice, Question, Reply};

/// A field of a form, for a question.
pub(crate) struct Field {
    key: String,
    /// What the agent gets for each choice.
    values: Vec<Value>,
    multiple: bool,
    /// The field for the user's own words.
    own: Option<String>,
}

impl Field {
    /// The user's own words are a value like the others.
    pub(crate) fn new(key: String, values: Vec<Value>, multiple: bool) -> Self {
        Self {
            key,
            values,
            multiple,
            own: None,
        }
    }
}

/// The questions of a form. A field that no question can stand for makes it none.
pub(crate) fn form(schema: &Value) -> (Vec<Field>, Vec<Question>) {
    let Some(properties) = schema["properties"].as_object() else {
        return Default::default();
    };
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut fields = Vec::new();
    let mut questions = Vec::new();
    for (key, property) in properties {
        let main = key.strip_suffix("_other");
        if main.is_some_and(|main| properties.contains_key(main)) {
            continue;
        }
        let multiple = property["type"] == "array";
        if !multiple && property["type"] != "string" {
            return Default::default();
        }
        let source = if multiple {
            &property["items"]
        } else {
            property
        };
        let titled = ["oneOf", "anyOf"]
            .iter()
            .find_map(|key| source[*key].as_array());
        let (values, choices): (Vec<Value>, Vec<Choice>) = match titled {
            Some(options) => options
                .iter()
                .map(|option| {
                    let label = option["title"].as_str().or(option["const"].as_str());
                    let choice = Choice {
                        label: label.unwrap_or_default().to_owned(),
                        detail: text(&option["description"]),
                    };
                    (option["const"].clone(), choice)
                })
                .unzip(),
            None => source["enum"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|value| {
                    let choice = Choice {
                        label: text(value),
                        detail: String::new(),
                    };
                    (value.clone(), choice)
                })
                .unzip(),
        };
        let title = property["title"].as_str().unwrap_or(key);
        questions.push(Question {
            text: title.to_owned(),
            header: String::new(),
            choices,
            multiple,
        });
        let own = format!("{key}_other");
        fields.push(Field {
            key: key.clone(),
            values,
            multiple,
            own: properties.contains_key(&own).then_some(own),
        });
    }
    (fields, questions)
}

pub(crate) fn filled(fields: &[Field], answers: &[Reply]) -> Value {
    let mut content = Map::new();
    for (field, answer) in fields.iter().zip(answers) {
        let taken = answer
            .taken
            .iter()
            .filter_map(|index| field.values.get(*index));
        let mut taken: Vec<Value> = taken.cloned().collect();
        let own = answer.own.trim();
        if !own.is_empty() {
            match &field.own {
                Some(key) => {
                    content.insert(key.clone(), json!(own));
                }
                None => taken.push(json!(own)),
            }
        }
        if field.multiple && !taken.is_empty() {
            content.insert(field.key.clone(), Value::Array(taken));
        } else if let Some(value) = taken.into_iter().next() {
            content.insert(field.key.clone(), value);
        }
    }
    Value::Object(content)
}
