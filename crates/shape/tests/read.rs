// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How messages are read, whoever wrote them.

use redshift_shape::Readable as _;

redshift_shape::contract! {
    messages {
        enum Said<T = u32> {
            Nothing,
            Much { number: u64, what_else: Vec<T> },
        }
    }
}

#[test]
fn a_message_is_read_wherever_its_type_is() {
    let much = Said::Much {
        number: 7,
        what_else: vec![1, 2],
    };
    let written = serde_json::to_string(&much).unwrap();
    assert_eq!(written, r#"{"type":"much","number":7,"whatElse":[1,2]}"#);
    for json in [
        &*written,
        r#" { "type" : "much", "number": 7, "whatElse": [1, 2] } "#,
        r#"{"number":7,"whatElse":[1,2],"type":"much"}"#,
        r#"{"number":7,"new":{"type":"nothing"},"whatElse":[1,2],"type":"m\u0075ch"}"#,
        r#"{"type":"m\u0075ch","number":7,"whatElse":[1,2]}"#,
    ] {
        assert_eq!(Said::read(json.as_bytes()).unwrap(), much, "{json}");
    }
    let nothing = <Said>::read(br#"{"type":"nothing","new":1}"#).unwrap();
    assert_eq!(nothing, Said::Nothing);
}

#[test]
fn what_is_no_message_is_not_read() {
    for json in [
        "",
        "7",
        r#""nothing""#,
        "{}",
        r#"{"type":7}"#,
        r#"{"type":"noth"#,
        r#"{"type":"nothing""#,
        r#"{"type":"nothing"}}"#,
        r#"{"type":"unknown"}"#,
        r#"{"type":"much","number":7}"#,
        r#"{"type":"much","number":7,"whatElse":[1,2]"#,
    ] {
        assert!(<Said>::read(json.as_bytes()).is_err(), "{json}");
    }
}
