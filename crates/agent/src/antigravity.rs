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
//! - A conversation that is resumed has its instructions, but not its model, effort and mode. New ones
//!   come after those.
//! - It runs a hook before an edit, which it finds in a folder that it is given. An edit is made when
//!   the hook fails or takes too long, so the hook itself refuses in all these cases.

use std::time::Duration;

use redshift_core::delegation::{Delegation, REFUSED};
use redshift_core::rewind::Cut;
use redshift_core::usage::Usage;
use redshift_core::workspace::Mode;
use serde_json::{Value, json};

use crate::acp::{Acp, Call, Dialect};
use crate::health::{listed, numbers, version};
use crate::quota;
use crate::{
    Abilities, Accepts, Agent, Ask, Denial, Event, Gate, Guide, Health, Host, Launch, Model,
    Offers, Program, Standing, Start, Trouble,
};

/// Earlier ones have not been tried.
const OLDEST: [u64; 3] = [1, 6, 4];
const OLDEST_NAME: &str = "1.6.4";

/// How `agy login --status` begins to say that nobody is. It fails in the same way when it could not
/// find out.
const SIGNED_OUT: &str = "Error: not signed in";

/// It gives up on a tool after 180 seconds, and nothing that a server says changes that.
const TOOL_PATIENCE: Duration = Duration::from_secs(150);

/// Makes this app's program ask the app whether an edit can be made; the path of the socket follows.
pub const GATE_ARGUMENT: &str = "--ask-to-edit";
const HOOKS: &str = ".agents/hooks.json";
/// The tools that edit files.
const EDITORS: &str = "^(write_file|edit_file)$";
/// Seconds for the hook. The program gives up much earlier.
const HOOK_PATIENCE: u64 = 60;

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
            set: &[],
        }
    }

    fn abilities(&self) -> Abilities {
        Abilities {
            starts_over: true,
            steering: true,
            denial: Denial::EndsTurn,
            images: true,
            modes: &Mode::ALL,
            accepts: Accepts::EditsInFolder,
            instructions: true,
            auto_needs_bot_apart: true,
            tools: true,
            tool_patience: Some(TOOL_PATIENCE),
        }
    }

    fn models(&self) -> Option<Vec<Model>> {
        None
    }

    /// An older one is asked nothing more: what it makes of the command is not known.
    fn health(&self, ask: &mut dyn Ask) -> Health {
        let Some((version, numbers)) = version(ask, &[""]) else {
            return Health {
                version: None,
                standing: Standing::Unclear,
            };
        };
        let standing = if numbers < OLDEST {
            Standing::TooOld {
                needed: OLDEST_NAME,
            }
        } else {
            match ask.run(&["login", "--status"], "") {
                Some(answered) if answered.success => Standing::Usable,
                Some(answered)
                    if [&answered.said, &answered.complained]
                        .iter()
                        .any(|text| text.trim_start().starts_with(SIGNED_OUT)) =>
                {
                    Standing::SignedOut
                }
                _ => Standing::Unclear,
            }
        };
        Health {
            version: Some(version),
            standing,
        }
    }

    fn offers(&self, ask: &mut dyn Ask) -> Option<Offers> {
        let answered = ask
            .run(&["models"], "")
            .filter(|answered| answered.success)?;
        listed(&answered.said)
    }

    fn usage(&self, ask: &mut dyn Ask) -> Option<Usage> {
        let answered = ask
            .run(&["usage", "--json"], "")
            .filter(|answered| answered.success)?;
        quota::antigravity(&answered.said)
    }

    fn tells_usage(&self) -> bool {
        true
    }

    fn guide(&self) -> Guide {
        Guide {
            install: "curl -fsSL https://antigravity.google/cli/install.sh | bash",
            update: "agy update",
            sign_in: "agy login",
            page: "https://antigravity.google/docs/getting-started?tab=cli",
        }
    }

    fn mention(&self, path: &str) -> String {
        format!("@{path}")
    }

    fn launch(&self, launch: &Launch, host: &Host) -> Start {
        let mut start = start(Acp::talk(&Antigravity, launch, host));
        if launch.delegation() != Delegation::Off {
            let folder = host.gate_files.to_string_lossy().into_owned();
            start.arguments.extend(["--add-dir".to_owned(), folder]);
            start.gate = Some(gate(host));
        }
        start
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
        relays: true,
        gate: None,
    }
}

fn gate(host: &Host) -> Gate {
    let refuses = json!({ "decision": "deny", "reason": REFUSED }).to_string();
    // The shell refuses if the program is not there any more or got no answer.
    let command = format!(
        "{} {GATE_ARGUMENT} {} {} || echo {}",
        quoted(&host.executable.to_string_lossy()),
        quoted(&host.gate.to_string_lossy()),
        host.protocol,
        quoted(&refuses)
    );
    let hook = json!({ "type": "command", "command": command, "timeout": HOOK_PATIENCE });
    let hooks = json!({
        "redshift": { "PreToolUse": [{ "matcher": EDITORS, "hooks": [hook] }] },
    });
    Gate {
        file: HOOKS,
        text: hooks.to_string(),
        allows: json!({ "decision": "allow" }).to_string(),
        refuses,
    }
}

/// For the shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

impl Dialect for Antigravity {
    fn tool_patience(&self) -> Option<Duration> {
        Some(TOOL_PATIENCE)
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::tests::program;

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
    fn what_is_not_certain_is_unclear() {
        let standing =
            |answers: &[(&str, bool, &str)]| Antigravity.health(&mut program(answers)).standing;
        let new = ("--version", true, "1.6.4\n");
        let says = |success, text| standing(&[new, ("login --status", success, text)]);
        assert_eq!(says(true, "Signed in as someone."), Standing::Usable);
        let out = "Error: not signed in; run 'antigravity login' to sign in\n";
        assert_eq!(says(false, out), Standing::SignedOut);
        assert_eq!(says(false, "Error: no network"), Standing::Unclear);
        assert_eq!(standing(&[new]), Standing::Unclear, "it did not answer");
        assert_eq!(standing(&[]), Standing::Unclear);
        let old = [("--version", true, "1.5.9"), ("login --status", true, "")];
        let needed = OLDEST_NAME;
        assert_eq!(standing(&old), Standing::TooOld { needed });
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

    #[test]
    fn a_copy_that_is_cut_off_is_no_consent() {
        let host = Host {
            folder: "/w".into(),
            executable: "/app/redshift".into(),
            protocol: 1,
            socket: "/run/tools".into(),
            gate: "/run/gate/edits".into(),
            gate_files: "/run/gate/hooks".into(),
            resolve: |_| None,
        };
        let cut = Cut {
            conversation: "s".into(),
            at: "step-1".into(),
        };
        let info = json!({ "name": "Antigravity ACP Server", "version": OLDEST_NAME });
        let hello = json!({ "protocolVersion": 1, "agentInfo": info });
        let hello = json!({ "jsonrpc": "2.0", "id": 1, "result": hello }).to_string();
        let copied = json!({ "sessionId": "copy" });
        let copied = json!({ "jsonrpc": "2.0", "id": 2, "result": copied }).to_string();
        let tried = |lines: &[&str]| {
            let mut talk = Antigravity.trial(&cut, &host).unwrap().connection;
            talk.start();
            let events = lines.iter().flat_map(|line| talk.handle(line).events);
            Antigravity.can_cut(&events.collect::<Vec<_>>())
        };
        for length in 0..copied.len() {
            let heard = tried(&[&hello, &copied[..length]]);
            assert_eq!(heard, Err(Trouble::NoAnswer), "{length}");
        }
        assert_eq!(tried(&[&hello, &copied]), Ok(Some("copy".into())));
    }
}
