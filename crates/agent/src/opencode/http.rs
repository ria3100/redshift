// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is said to the server and heard from it, as messages of a line of JSON each. Whoever carries
//! them turns them into HTTP:
//!
//! - It listens to `/api/event` first, and sends nothing before that says `server.connected`. Each
//!   event is passed on as `{"event": …}`.
//! - `{"id": 1, "method": "POST", "path": "/api/session", "body": …}` is a request. The next one is
//!   sent only when it was answered, as their order matters.
//! - The answer is passed on as `{"id": 1, "status": 200, "body": …}`; without a readable body that
//!   is `null`.

use std::fmt::Write as _;

use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub(super) enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

pub(super) fn request(id: u64, method: Method, path: &str, body: &Value) -> String {
    let method = match method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Put => "PUT",
        Method::Patch => "PATCH",
        Method::Delete => "DELETE",
    };
    json!({ "id": id, "method": method, "path": path, "body": body }).to_string()
}

pub(super) enum Heard {
    Answer {
        id: u64,
        /// The body, or what the server said instead if it did not do it.
        result: Result<Value, Refusal>,
    },
    Event {
        kind: String,
        data: Value,
        /// In milliseconds since 1970.
        at: Option<i64>,
    },
}

pub(super) struct Refusal {
    pub(super) status: u64,
    pub(super) message: String,
}

/// `None` for anything else.
pub(super) fn heard(message: &str) -> Option<Heard> {
    let mut message: Value = serde_json::from_str(message).ok()?;
    if let Some(id) = message["id"].as_u64() {
        let status = message["status"].as_u64()?;
        let body = message["body"].take();
        let result = if (200..300).contains(&status) {
            Ok(body)
        } else {
            let message = body["message"].as_str().map(str::to_owned);
            Err(Refusal {
                status,
                message: message.unwrap_or_else(|| format!("HTTP {status}")),
            })
        };
        return Some(Heard::Answer { id, result });
    }
    let event = message.get_mut("event")?;
    let kind = event["type"].as_str()?.to_owned();
    let at = event["created"].as_i64();
    let data = event["data"].take();
    Some(Heard::Event { kind, data, at })
}

/// As a part of a path or a value in a query.
pub(super) fn escaped(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}
