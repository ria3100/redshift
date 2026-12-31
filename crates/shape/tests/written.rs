// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! That what is written is what the description says.

use redshift_shape::{Body, camel, contract, description, missing};
use serde_json::{Value, json};

contract! {
    structs {
        struct Place { folder_name: String, line: Option<u32>, near: Vec<String> }
    }
    enums {
        enum Act { Go { place: Place, is_fast: bool }, Stay }
    }
}

#[test]
fn names_are_spelled_as_serde_does() {
    for (name, spelled) in [
        ("updated_at", "updatedAt"),
        ("AddProject", "addProject"),
        ("on", "on"),
    ] {
        assert_eq!(camel(name), spelled);
    }
}

#[test]
fn a_choice_names_its_type_and_its_fields() {
    let act = Act::Go {
        place: Place {
            folder_name: "a".into(),
            line: None,
            near: Vec::new(),
        },
        is_fast: true,
    };
    let place = json!({"folderName": "a", "line": null, "near": []});
    assert_eq!(
        serde_json::to_value(&act).unwrap(),
        json!({"type": "go", "place": place, "isFast": true})
    );
    assert_eq!(
        serde_json::to_value(Act::Stay).unwrap(),
        json!({"type": "stay"})
    );
}

#[test]
fn the_description_does_not_depend_on_the_order() {
    let mut types = declared();
    let first = description(1, &types);
    types.reverse();
    for one in &mut types {
        match &mut one.body {
            Body::Struct(fields) => fields.reverse(),
            Body::Choice { variants, .. } => variants.reverse(),
            Body::Names(names) => names.reverse(),
            Body::Written(_) => {}
        }
    }
    assert_eq!(description(1, &types), first);
    let value: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(
        value,
        json!({"protocol": 1, "types": {
            "Act": {"oneOf": {"go": {"isFast": "bool", "place": "Place"}, "stay": {}}},
            "Place": {"fields": {"folderName": "text", "line": "u32?", "near": "[text]"}},
        }})
    );
}

#[test]
fn nothing_is_named_that_is_not_there() {
    assert_eq!(missing(&declared()), [""; 0]);
    let mut types = declared();
    types.retain(|one| one.name != "Place");
    types.push(types[0].clone());
    assert_eq!(
        missing(&types),
        ["Act is there twice", "Place is not declared"]
    );
}
