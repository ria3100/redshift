// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! OpenCode 2, through the server that `opencode serve --stdio` starts for one session. That tells
//! its address and then speaks HTTP; see [`http`] for what the messages here stand for.
//!
//! It has no sandbox and no reviewer of its own: what is not asked about is done.

mod call;
mod http;
mod rules;
mod talk;

use redshift_core::rewind::Cut;
use redshift_core::workspace::Mode;

use self::talk::Talk;
use crate::health::{offered, tried, version};
use crate::{
    Abilities, Accepts, Agent, Ask, Denial, Event, Guide, Health, Host, Launch, Model, Offers,
    Program, Server, Standing, Start, Trouble,
};

/// What is said here follows the source of this one. Much of it is experimental there, and earlier
/// ones have only parts of it.
const OLDEST: [u64; 3] = [2, 7, 0];
const OLDEST_NAME: &str = "2.7.0";
/// A summary that is written ahead costs tokens, also when it is never used.
const SETTINGS: (&str, &str) = (
    "OPENCODE_CONFIG_CONTENT",
    r#"{"compaction":{"background":false}}"#,
);

const SERVER: Server = Server {
    user: "opencode",
    password: "OPENCODE_PASSWORD",
    events: "/api/event",
};

pub(crate) struct OpenCode;

impl Agent for OpenCode {
    fn name(&self) -> &'static str {
        "OpenCode"
    }

    fn program(&self) -> Program {
        Program {
            name: "opencode",
            folders: &[".opencode/bin"],
            unset: &["OPENCODE_SERVER_PASSWORD"],
            set: &[SETTINGS],
        }
    }

    fn abilities(&self) -> Abilities {
        Abilities {
            starts_over: true,
            steering: true,
            denial: Denial::GoesOn,
            // To a model that sees none OpenCode says that one was there.
            images: true,
            modes: &[Mode::Ask, Mode::AcceptEdits, Mode::Full],
            accepts: Accepts::Edits,
            instructions: true,
            needs_bot_apart: &[],
            tools: true,
            workers: true,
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

    fn naming(&self, _ask: &mut dyn Ask) -> Option<Vec<String>> {
        None
    }

    fn listing(&self) -> Option<Start> {
        None
    }

    fn trial(&self, cut: &Cut, _host: &Host) -> Option<Start> {
        Some(start(Talk::try_cut(cut)))
    }

    fn can_cut(&self, heard: &[Event]) -> Result<Option<String>, Trouble> {
        tried(heard)
    }
}

fn start(connection: Talk) -> Start {
    Start {
        arguments: ["serve", "--stdio"].map(str::to_owned).to_vec(),
        relays: connection.has_tools(),
        connection: Box::new(connection),
        gate: None,
        server: Some(SERVER),
    }
}

#[cfg(test)]
mod tests;
