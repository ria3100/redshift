// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reading conversations in the first form, in which all that the app asked of an agent was one kind
//! of item with marks for the reason. To be removed before the first release, with its uses in
//! [`crate::store`].

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub(crate) const VERSION: u32 = 1;

/// Of what a conversation's file or an undo's holds. Items keep their positions, as others name them
/// by those.
pub(crate) fn from_first(mut data: Value) -> Value {
    let items = if data.is_array() {
        &mut data
    } else {
        &mut data["items"]
    };
    for item in items.as_array_mut().into_iter().flatten() {
        if item["type"] == "watch" {
            let reason = if item["scheduled"] == true {
                "schedule"
            } else if item["resumes"] == true {
                "limit"
            } else {
                "watch"
            };
            *item = json!({ "type": "app", "text": item["text"], "reason": reason });
        }
    }
    data
}

/// Where a file in the first form stays when the next save takes its place.
pub(crate) fn kept(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".v1");
    name.into()
}

/// Keeps it as a second name of the file: saving renames a new file over the first one.
pub(crate) fn keep(path: &Path) -> io::Result<()> {
    match std::fs::hard_link(path, kept(path)) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}
