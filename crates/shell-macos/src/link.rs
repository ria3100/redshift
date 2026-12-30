// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The connection with the host. What it sends is done in order, after what Swift was called for
//! before.

use std::cell::RefCell;

use redshift_host::attach::small_enough;
use redshift_host::contract::Action;
use redshift_host::envelope::{FROM_SCREEN, TO_SCREEN};
use redshift_host::i18n::language;
use redshift_host::link::{Heard, Link};
use redshift_host::macos::{after, soon};
use redshift_host::message::{FromScreen, PROTOCOL, Shown, ToScreen};
use redshift_host::socket;

use crate::app;
use crate::swift_ui::defer_to_swift;

/// Seconds until it is tried to connect again.
const RETRY: f64 = 1.0;
/// Bytes of an action besides an image.
const ACTION_ROOM: usize = 4096;

thread_local! {
    static LINK: RefCell<Option<Link<FromScreen>>> = const { RefCell::new(None) };
}

pub(crate) fn connect() {
    let link = socket::connect().and_then(|stream| {
        Link::new(&stream, (FROM_SCREEN, TO_SCREEN), |what| {
            soon(move || defer_to_swift(move || hear(what)));
        })
    });
    match link {
        Ok(link) => {
            link.send(FromScreen::Hello {
                protocol: PROTOCOL,
                version: env!("CARGO_PKG_VERSION").to_owned(),
                language: language().to_owned(),
            });
            LINK.set(Some(link));
        }
        Err(error) => {
            eprintln!("redshift: could not reach the host: {error}");
            after(RETRY, connect);
        }
    }
}

fn hear(what: Heard<ToScreen<Shown>>) {
    match what {
        Heard::Message(message) => app::carry_out(message),
        Heard::Unreadable => send(FromScreen::Lost),
        Heard::Unsent => {}
        Heard::Closed => {
            LINK.take();
            if !app::may_quit_now() {
                eprintln!("redshift: the host is gone");
                after(RETRY, connect);
            }
        }
    }
}

/// Returns whether there is a connection.
pub(crate) fn is_open() -> bool {
    LINK.with_borrow(Option::is_some)
}

pub(crate) fn send(message: FromScreen) {
    LINK.with_borrow(|link| {
        if let Some(link) = link {
            link.send(message);
        }
    });
}

pub(crate) fn act(action: Action) {
    match action {
        Action::AttachImage { session, data } if data.len() > FROM_SCREEN - ACTION_ROOM => {
            let make = || {
                let data = small_enough(data);
                FromScreen::Act(Box::new(Action::AttachImage { session, data }))
            };
            LINK.with_borrow(|link| {
                if let Some(link) = link {
                    link.send_made(make);
                }
            });
        }
        action => send(FromScreen::Act(Box::new(action))),
    }
}
