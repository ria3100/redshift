// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Codex, through `codex app-server`: JSON-RPC 2.0 without its header over the program's input and
//! output, a message a line.

mod item;
mod talk;

use redshift_core::rewind::Cut;
use redshift_core::workspace::Mode;
use serde_json::{Value, json};

use self::talk::Talk;
use crate::health::version;
use crate::{
    Abilities, Agent, Ask, Denial, Event, Guide, Health, Host, Launch, Model, Offers, Program,
    Standing, Start, Trouble,
};

/// Earlier ones are left out by T3 Code too.
const OLDEST: [u64; 3] = [0, 156, 0];
const OLDEST_NAME: &str = "0.156.0";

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
            starts_over: false,
            steering: true,
            denial: Denial::GoesOn,
            images: true,
            modes: &Mode::ALL,
            edits_stay: false,
            instructions: false,
            auto_needs_bot_apart: true,
            tools: false,
            tool_patience: None,
        }
    }

    fn models(&self) -> Option<Vec<Model>> {
        None
    }

    fn health(&self, ask: &mut dyn Ask) -> Health {
        let Some((version, numbers)) = version(ask, "codex-cli ") else {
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
        start(Talk::new(launch, host))
    }

    fn naming(&self) -> Option<Vec<String>> {
        None
    }

    fn listing(&self) -> Option<Start> {
        None
    }

    fn trial(&self, _cut: &Cut, _host: &Host) -> Option<Start> {
        None
    }

    fn can_cut(&self, _heard: &[Event]) -> Result<Option<String>, Trouble> {
        Ok(None)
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

/// What [`Talk::look`] heard: all models, and then each with its efforts, the default one last.
fn offered(heard: &[Event]) -> Option<Offers> {
    let mut offers = Offers::default();
    let mut using = None;
    for event in heard {
        match event {
            Event::Models(models) => offers.models.clone_from(models),
            Event::Using(model) => using = Some(&**model),
            Event::Efforts(efforts) => {
                offers.set_efforts(using, efforts.clone());
                offers.set_efforts(None, efforts.clone());
            }
            _ => {}
        }
    }
    (!offers.models.is_empty()).then_some(offers)
}

/// What Codex may do in a mode. It holds commands in a sandbox, and asks to leave that.
#[derive(Debug, PartialEq)]
struct Rules {
    /// When it asks.
    approval: Value,
    /// Who answers. Codex may choose the reviewer itself if this is not said.
    reviewer: &'static str,
    sandbox: &'static str,
    /// The sandbox until the first turn, in the words for that. Only a turn takes a sandbox that
    /// leaves out the user's own settings of it, and Codex can go on by itself with a conversation
    /// that it opens.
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
