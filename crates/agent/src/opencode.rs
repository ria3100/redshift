// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! OpenCode 2, through the server that `opencode serve --stdio` starts for one session. That tells
//! its address and then speaks HTTP; see [`http`] for what the messages here stand for.
//!
//! It has no sandbox and no reviewer of its own: what is not asked about is done.

mod call;
mod http;
mod talk;

use redshift_core::rewind::Cut;
use redshift_core::workspace::Mode;
use serde_json::{Value, json};

use self::talk::Talk;
use crate::health::{offered, version};
use crate::{
    Abilities, Agent, Ask, Denial, Event, Guide, Health, Host, Launch, Model, Offers, Program,
    Standing, Start, Trouble,
};

/// Earlier ones are left out by T3 Code too.
const OLDEST: [u64; 3] = [2, 0, 18];
const OLDEST_NAME: &str = "2.0.18";

pub(crate) struct OpenCode;

impl Agent for OpenCode {
    fn name(&self) -> &'static str {
        "OpenCode"
    }

    fn program(&self) -> Program {
        Program {
            name: "opencode",
            folders: &[".opencode/bin"],
            unset: &[],
            set: &[],
        }
    }

    fn abilities(&self) -> Abilities {
        Abilities {
            starts_over: false,
            steering: true,
            denial: Denial::GoesOn,
            // That depends on the model, which cannot be told yet.
            images: false,
            modes: &[Mode::Ask, Mode::AcceptEdits, Mode::Full],
            edits_stay: false,
            instructions: false,
            auto_needs_bot_apart: false,
            tools: false,
            tool_patience: None,
        }
    }

    fn models(&self) -> Option<Vec<Model>> {
        None
    }

    fn health(&self, ask: &mut dyn Ask) -> Health {
        // Version 1 says only the number.
        let Some((version, numbers)) = version(ask, &["opencode v", ""]) else {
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
            if offered(&heard).is_some() {
                Standing::Usable
            } else if heard.contains(&Event::Models(Vec::new())) {
                Standing::SignedOut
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
            install: "curl -fsSL https://opencode.ai/v2/install | bash",
            update: "opencode upgrade",
            sign_in: "opencode auth login",
            page: "https://opencode.ai/docs/",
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
        arguments: ["serve", "--stdio"].map(str::to_owned).to_vec(),
        connection: Box::new(connection),
        relays: false,
        gate: None,
    }
}

/// What OpenCode may do in a mode. The last rule that fits counts, and these come after the user's
/// own. Without any it would do nearly everything unasked.
fn rules(mode: Mode) -> Value {
    let rule =
        |action: &str, effect: &str| json!({ "action": action, "resource": "*", "effect": effect });
    let edits = match mode {
        Mode::Full => return json!([rule("*", "allow")]),
        Mode::AcceptEdits => "allow",
        // It has no automatic mode, so that must not mean more than the strictest.
        Mode::Ask | Mode::Auto => "ask",
    };
    json!([
        rule("shell", "ask"),
        rule("edit", edits),
        rule("external_directory", "ask"),
    ])
}

#[cfg(test)]
mod tests;
