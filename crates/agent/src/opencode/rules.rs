// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What OpenCode may do in a mode.
//!
//! For each action and resource the last rule that fits counts, and those of a conversation come
//! after the ones of its agent, which has OpenCode's own and the user's. So these are given with the
//! agent's put in again: what one of them denies stays denied, what it asks about is asked about, and
//! what it allows is what the mode makes of it.

use std::collections::BTreeSet;
use std::path::Path;

use redshift_core::workspace::Mode;
use serde_json::{Value, json};

const ANY: &str = "*";

/// What only reads, or asks by itself for all that it does. The same as in T3 Code, and `execute`:
/// the program that it runs has nothing but tools, and each of those asks.
const HARMLESS: [&str; 8] = [
    "read",
    "glob",
    "grep",
    "question",
    "todowrite",
    "skill",
    "subagent",
    "execute",
];

/// Files that OpenCode itself asks about before they are read.
const SECRETS: [(&str, &str); 3] = [
    ("*.env", "ask"),
    ("*.env.*", "ask"),
    ("*.env.example", "allow"),
];

/// They are done without a question whatever the rules say, unless they are denied. A schedule would
/// run without the app.
const SCHEDULES: [&str; 5] = [
    "automation_create",
    "automation_update",
    "automation_pause",
    "automation_resume",
    "automation_delete",
];

/// What holds in any mode, whatever the agent's own rules are.
#[derive(Default)]
pub(super) struct Fixed<'a> {
    /// Others edit for now.
    pub(super) no_edits: bool,
    /// Folders whose files are not edited.
    pub(super) locked: BTreeSet<&'a Path>,
    /// The name of the server with the app's tools, and whether they are for this conversation.
    pub(super) tools: Option<(&'a str, bool)>,
}

/// `agent` has the rules of the agent that works in the conversation.
pub(super) fn rules(mode: Mode, agent: &[Value], fixed: &Fixed<'_>) -> Value {
    let mut all = of_mode(mode);
    for told in agent {
        let part = |key: &str| told[key].as_str().unwrap_or(ANY);
        let (action, resource) = (part("action"), part("resource"));
        // None before it counts.
        let is_for_all = action == ANY && resource == ANY;
        if is_for_all {
            all.clear();
        }
        match told["effect"].as_str() {
            Some("allow") if is_for_all => all = of_mode(mode),
            Some("allow") => all.push(rule(action, resource, allowed(mode, action))),
            Some("deny") => all.push(rule(action, resource, "deny")),
            _ if mode == Mode::Full => all.push(rule(action, resource, "allow")),
            _ => all.push(rule(action, resource, "ask")),
        }
    }
    all.extend(SCHEDULES.map(|action| rule(action, ANY, "deny")));
    for folder in &fixed.locked {
        let folder = folder.to_string_lossy();
        all.push(rule("edit", &folder, "deny"));
        all.push(rule("edit", &format!("{folder}/*"), "deny"));
    }
    if fixed.no_edits {
        all.push(rule("edit", ANY, "deny"));
    }
    if let Some((server, is_for_it)) = fixed.tools {
        let effect = if is_for_it { "allow" } else { "deny" };
        all.push(rule(&format!("{server}_*"), ANY, effect));
    }
    Value::Array(all)
}

fn of_mode(mode: Mode) -> Vec<Value> {
    let mut all = vec![rule(ANY, ANY, allowed(mode, ANY))];
    if mode != Mode::Full {
        all.extend(HARMLESS.map(|action| rule(action, ANY, "allow")));
        all.extend(SECRETS.map(|(files, effect)| rule("read", files, effect)));
    }
    all
}

/// What the mode makes of an action that OpenCode or the user allows. Edits are asked about in every
/// mode but [`Mode::Full`], and the app answers for the user where the mode accepts them.
fn allowed(mode: Mode, action: &str) -> &'static str {
    if mode == Mode::Full || HARMLESS.contains(&action) {
        "allow"
    } else {
        "ask"
    }
}

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({ "action": action, "resource": resource, "effect": effect })
}
