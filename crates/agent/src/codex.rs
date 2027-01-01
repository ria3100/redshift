// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Codex, through `codex app-server`: JSON-RPC 2.0 without its header over the program's input and
//! output, a message a line.

mod count;
mod hook;
mod item;
mod shell;
mod talk;

use redshift_core::delegation::Delegation;
use redshift_core::rewind::Cut;
use redshift_core::usage::Usage;
use redshift_core::workspace::Mode;
use serde_json::{Value, json};

use self::talk::Talk;
use crate::health::{offered, tried, version};
use crate::{
    Abilities, Accepts, Agent, Ask, Denial, Event, Guide, Health, Host, Launch, Model, NAMING,
    Offers, Program, Standing, Start, Trouble,
};

/// Earlier ones are left out by T3 Code too.
const OLDEST: [u64; 3] = [0, 156, 0];
const OLDEST_NAME: &str = "0.156.0";

/// What can bring tools of others.
const NO_PLUGINS: &[&str] = &[
    "features.apps=false",
    "features.connectors=false",
    "features.plugins=false",
];
/// For a process that only answers, and quickly.
const NO_TOOLS: &[&str] = &[
    "approval_policy=\"never\"",
    "features.hooks=false",
    "features.image_generation=false",
    "features.multi_agent=false",
    "features.multi_agent_v2=false",
    "features.shell_tool=false",
    "features.unified_exec=false",
    "features.view_image=false",
    "model_reasoning_effort=\"low\"",
    // A program of the user's that is called after each turn.
    "notify=[]",
    "web_search=\"disabled\"",
];

/// What it gets as a bot is made here, but in a mode in which it runs commands without asking it
/// could still change the bot's own files where these are in the same folder.
const WORKS_AS_BOT: bool = false;

pub(crate) struct Codex;

impl Agent for Codex {
    fn name(&self) -> &'static str {
        "Codex"
    }

    fn program(&self) -> Program {
        Program {
            name: "codex",
            folders: &[],
            unset: &[],
            set: &[],
        }
    }

    fn abilities(&self) -> Abilities {
        Abilities {
            starts_over: true,
            steering: true,
            denial: Denial::GoesOn,
            images: true,
            modes: &Mode::ALL,
            accepts: Accepts::Sandboxed,
            instructions: WORKS_AS_BOT,
            auto_needs_bot_apart: true,
            tools: WORKS_AS_BOT,
            tool_patience: None,
        }
    }

    fn models(&self) -> Option<Vec<Model>> {
        None
    }

    fn health(&self, ask: &mut dyn Ask) -> Health {
        let Some((version, numbers)) = version(ask, &["codex-cli "]) else {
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
            let heard = ask.talk(start(Talk::look())).unwrap_or_default();
            if heard.contains(&Event::Broken(Trouble::SignedOut)) {
                Standing::SignedOut
            } else if offered(&heard).is_some() {
                Standing::Usable
            } else {
                Standing::Unclear
            }
        };
        Health {
            version: Some(version),
            standing,
        }
    }

    fn offers(&self, ask: &mut dyn Ask) -> Option<Offers> {
        offered(&ask.talk(start(Talk::look()))?)
    }

    fn usage(&self, ask: &mut dyn Ask) -> Option<Usage> {
        let heard = ask.talk(start(Talk::allowance()))?;
        heard.into_iter().find_map(|event| match event {
            Event::Usage(usage) => Some(usage),
            _ => None,
        })
    }

    fn tells_usage(&self) -> bool {
        true
    }

    fn guide(&self) -> Guide {
        Guide {
            install: "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
            update: "codex update",
            sign_in: "codex login",
            page: "https://learn.chatgpt.com/docs/auth",
        }
    }

    fn mention(&self, path: &str) -> String {
        if path.contains(char::is_whitespace) {
            format!("\"{path}\"")
        } else {
            path.to_owned()
        }
    }

    fn launch(&self, launch: &Launch, host: &Host) -> Start {
        let talk = Talk::new(launch, host);
        if WORKS_AS_BOT {
            equipped(talk.with_tools(), launch, host)
        } else {
            start(talk)
        }
    }

    /// It goes to the provider in the user's settings, as the session does, so these stay and what
    /// could act is turned off.
    fn naming(&self, ask: &mut dyn Ask) -> Option<Vec<String>> {
        let mut listing = settings(NO_PLUGINS);
        listing.extend(["mcp", "list", "--json"].map(str::to_owned));
        let listing: Vec<&str> = listing.iter().map(String::as_str).collect();
        let answered = ask.run(&listing, "").filter(|answered| answered.success)?;
        let servers = servers_off(&answered.said)?;

        let mut arguments = vec!["exec".to_owned()];
        arguments.extend(settings(NO_PLUGINS));
        arguments.extend(settings(NO_TOOLS));
        arguments.extend(settings(&[&servers]));
        let rest = [
            "--ephemeral",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--thread-source",
            "branch_name",
            // What it reads from its input is put after this.
            NAMING,
        ];
        arguments.extend(rest.map(str::to_owned));
        Some(arguments)
    }

    fn listing(&self) -> Option<Start> {
        None
    }

    fn trial(&self, cut: &Cut, host: &Host) -> Option<Start> {
        Some(start(Talk::try_cut(cut, host)))
    }

    fn can_cut(&self, heard: &[Event]) -> Result<Option<String>, Trouble> {
        tried(heard)
    }
}

fn start(connection: Talk) -> Start {
    Start {
        arguments: vec!["app-server".to_owned()],
        connection: Box::new(connection),
        relays: false,
        gate: None,
    }
}

/// With the app's tools and, where workers may edit in its place, the hook for that.
fn equipped(talk: Talk, launch: &Launch, host: &Host) -> Start {
    let relays = talk.server().is_some();
    let mut start = start(talk);
    start.relays = relays;
    if launch.delegation() != Delegation::Off {
        let hook = settings(&[&hook::setting(host)]);
        start.arguments.splice(0..0, hook);
        start.gate = Some(hook::gate());
    }
    start
}

fn settings(all: &[&str]) -> Vec<String> {
    let all = all.iter().flat_map(|setting| ["--config", setting]);
    all.map(str::to_owned).collect()
}

/// The setting that turns off all servers in what `codex mcp list --json` said. An empty table would
/// leave them as they are. `None` if they cannot be read.
fn servers_off(said: &str) -> Option<String> {
    let servers: Vec<Value> = serde_json::from_str(said).ok()?;
    let off: Option<Vec<String>> = servers
        .iter()
        // A string of JSON is one of TOML too.
        .map(|server| {
            Some(format!(
                "{}={{enabled=false}}",
                json!(server["name"].as_str()?)
            ))
        })
        .collect();
    Some(format!("mcp_servers={{{}}}", off?.join(",")))
}

/// What Codex may do in a mode. It holds commands in a sandbox, and asks to leave that.
#[derive(Debug, PartialEq)]
struct Rules {
    /// When it asks.
    approval: Value,
    /// Who answers. Codex may choose the reviewer itself if this is not said.
    reviewer: &'static str,
    sandbox: &'static str,
    /// The sandbox until the first turn of a conversation that goes on or is copied, in the words
    /// for that. Only a turn takes a sandbox that leaves out the user's own settings of it, and Codex
    /// can go on by itself with a conversation that it opens.
    opening: &'static str,
}

fn rules(mode: Mode) -> Rules {
    match mode {
        Mode::Ask => Rules {
            approval: json!("untrusted"),
            reviewer: "user",
            sandbox: "readOnly",
            opening: "read-only",
        },
        // Commands that stay in the sandbox are not asked about either.
        Mode::AcceptEdits => Rules {
            approval: json!("on-request"),
            reviewer: "user",
            sandbox: "workspaceWrite",
            opening: "read-only",
        },
        Mode::Auto => Rules {
            approval: json!("on-request"),
            reviewer: "auto_review",
            sandbox: "workspaceWrite",
            opening: "read-only",
        },
        // With `never`, tools of MCP servers that ask would be refused.
        Mode::Full => Rules {
            approval: json!({ "granular": {
                "mcp_elicitations": true,
                "request_permissions": false,
                "rules": false,
                "sandbox_approval": false,
                "skill_approval": false,
            } }),
            reviewer: "user",
            sandbox: "dangerFullAccess",
            opening: "danger-full-access",
        },
    }
}

#[cfg(test)]
mod tests;
