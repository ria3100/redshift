// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Antigravity (`agy acp`), an agent that speaks the Agent Client Protocol. What is known of its own
//! part was measured with 1.6.4.
//!
//! - It asks with "once" or "no" only, and a "no" ends the turn. So the app itself keeps what is
//!   allowed for the session, accepts edits and gives full access, all in the mode that asks. Its
//!   own mode for edits does not ask outside the session's folder either.
//! - A copy of a conversation is made at once, by a process that hears nothing else, and is there
//!   for the next one.
//! - A conversation that is resumed has its instructions, but not its model, effort and mode.

use redshift_core::rewind::Cut;
use redshift_core::workspace::Mode;
use serde_json::{Value, json};

use crate::acp::{Acp, Call, Dialect};
use crate::{Abilities, Agent, Denial, Event, Host, Launch, Model, Program, Start, Trouble};

/// Earlier ones have not been tried.
const OLDEST: [u64; 3] = [1, 6, 4];
const OLDEST_NAME: &str = "1.6.4";

pub(crate) struct Antigravity;

impl Agent for Antigravity {
    fn name(&self) -> &'static str {
        "Antigravity"
    }

    fn program(&self) -> Program {
        Program {
            name: "agy",
            folders: &[],
            unset: &[],
        }
    }

    fn abilities(&self) -> Abilities {
        Abilities {
            starts_over: true,
            steering: true,
            denial: Denial::EndsTurn,
            images: true,
            modes: &Mode::ALL,
            edits_stay: true,
            instructions: true,
            memory: true,
        }
    }

    fn models(&self) -> Option<Vec<Model>> {
        None
    }

    fn mention(&self, path: &str) -> String {
        format!("@{path}")
    }

    fn launch(&self, launch: &Launch, host: &Host) -> Start {
        start(Acp::talk(&Antigravity, launch, host))
    }

    /// Each would be a conversation in the user's list.
    fn naming(&self) -> Option<Vec<String>> {
        None
    }

    /// As with a name.
    fn listing(&self) -> Option<Start> {
        None
    }

    fn trial(&self, cut: &Cut, host: &Host) -> Option<Start> {
        Some(start(Acp::copy(&Antigravity, cut, host)))
    }

    fn can_cut(&self, heard: &[Event]) -> Result<Option<String>, Trouble> {
        let mut trouble = Trouble::NoAnswer;
        for event in heard {
            match event {
                Event::Ready { conversation } => return Ok(conversation.clone()),
                Event::Broken(reason) => trouble = reason.clone(),
                _ => {}
            }
        }
        Err(trouble)
    }
}

fn start(connection: Acp) -> Start {
    Start {
        arguments: vec!["acp".to_owned()],
        connection: Box::new(connection),
    }
}

impl Dialect for Antigravity {
    fn problem(&self, info: &Value) -> Option<Trouble> {
        let version = info["version"].as_str();
        let is_new = version
            .and_then(numbers)
            .is_some_and(|version| version >= OLDEST);
        (!is_new).then(|| Trouble::TooOld {
            found: version.map(str::to_owned),
            needed: OLDEST_NAME,
        })
    }

    fn mode(&self, mode: Mode) -> &'static str {
        match mode {
            Mode::Ask | Mode::AcceptEdits | Mode::Full => "default",
            Mode::Auto => "auto",
        }
    }

    fn opening(&self, instructions: Option<&str>, up_to: Option<&str>) -> Option<Value> {
        let mut meta = json!({});
        if let Some(text) = instructions {
            meta["antigravity"] = json!({ "systemPrompt": { "append": text } });
        }
        if let Some(message) = up_to {
            // Written as one key with dots it is ignored, and everything is copied.
            meta["jetbrains"] = json!({ "air": { "fork": { "messageId": message } } });
        }
        (meta != json!({})).then_some(meta)
    }

    fn tool(&self, server: &str, tool: &str) -> String {
        format!("mcp_{server}_{tool}")
    }

    fn command<'a>(&self, input: &'a Value) -> Option<&'a str> {
        input["CommandLine"].as_str()
    }

    fn purpose<'a>(&self, input: &'a Value) -> Option<&'a str> {
        input["toolSummary"]
            .as_str()
            .filter(|text| !text.is_empty())
    }

    fn is_remark(&self, key: &str) -> bool {
        matches!(
            key,
            "toolSummary" | "WaitMsBeforeAsync" | "NotificationTimeoutSeconds"
        )
    }

    fn settings(&self) -> &'static [&'static str] {
        &[".agents", ".agent", ".gemini", ".antigravitycli"]
    }

    fn output<'a>(&self, call: &Call<'a>) -> (Option<&'a str>, bool) {
        let text = call.output();
        let failed = call.exit_code().is_some_and(|code| code != 0);
        let own = text
            .filter(|_| call.exit_code() == Some(0))
            .and_then(|text| text.split_once("Command output:\n"))
            .map(|(_, own)| own);
        (own.or(text), failed)
    }
}

/// Of a version such as `1.6.4` or `1.7.0-beta`.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let version = version.split(['-', '+']).next()?;
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let numbers = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_version_is_not_worked_with() {
        let old = |version: Value| {
            let info = json!({ "name": "Antigravity ACP Server", "version": version });
            Antigravity.problem(&info).is_some()
        };
        for version in ["1.6.4", "1.6.10", "1.10.0", "2.0.0-beta.1"] {
            assert!(!old(json!(version)), "{version}");
        }
        for version in ["1.6.3", "1.5.9", "0.9.0", "new", ""] {
            assert!(old(json!(version)), "{version}");
        }
        assert!(old(Value::Null), "it does not say");
    }

    #[test]
    fn a_copy_names_its_last_message_in_nested_keys() {
        let meta = Antigravity.opening(None, Some("step-1"));
        let expected = json!({ "jetbrains": { "air": { "fork": { "messageId": "step-1" } } } });
        assert_eq!(meta, Some(expected));
        assert_eq!(Antigravity.opening(None, None), None);
    }

    #[test]
    fn a_cut_is_known_by_the_copy() {
        let ready = Event::Ready {
            conversation: Some("copy".into()),
        };
        let refused = Trouble::Refused("no step 9".into());
        assert_eq!(Antigravity.can_cut(&[ready]), Ok(Some("copy".into())));
        let broken = [Event::Broken(refused.clone())];
        assert_eq!(Antigravity.can_cut(&broken), Err(refused));
        assert_eq!(Antigravity.can_cut(&[]), Err(Trouble::NoAnswer));
    }
}
