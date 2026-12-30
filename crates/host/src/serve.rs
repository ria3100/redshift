// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Lets screens in and passes on what they and the controller have for each other.

use std::cell::{Cell, RefCell};
use std::io::Result;
use std::os::unix::net::UnixStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use crate::controller::screen::ScreenId;
use crate::controller::{self, attention, question};
use crate::envelope::{FROM_SCREEN, TO_SCREEN};
use crate::link::{Heard, Link};
use crate::macos::{after, soon};
use crate::message::{FromScreen, PROTOCOL, ToScreen};
use crate::profile;
use crate::socket::{self, Door};

/// Seconds that who connects has to say hello.
const PATIENCE: f64 = 10.0;
const PAUSE: Duration = Duration::from_secs(1);

/// One that connected.
struct Guest {
    id: u64,
    link: Link<ToScreen>,
    /// Once it said hello.
    screen: Option<ScreenId>,
}

thread_local! {
    static GUESTS: RefCell<Vec<Guest>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static DOOR: RefCell<Option<Door>> = const { RefCell::new(None) };
}

/// Loads what was saved and listens for screens, on the main thread's run loop.
///
/// # Errors
///
/// There is no place for the socket.
pub fn start() -> Result<()> {
    controller::load(carry_out);
    let (door, listener) = Door::open(&profile::data())?;
    DOOR.set(Some(door));
    std::thread::Builder::new()
        .name("screens".into())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) if socket::is_own(&stream) => soon(move || let_in(&stream)),
                    Ok(_) => eprintln!("redshift: refused a process that is not a screen"),
                    Err(error) => {
                        eprintln!("redshift: could not let a screen in: {error}");
                        // It may be that too many files are open.
                        std::thread::sleep(PAUSE);
                    }
                }
            }
        })?;
    Ok(())
}

fn let_in(stream: &UnixStream) {
    let id = NEXT.replace(NEXT.get() + 1);
    let link = Link::new(stream, (TO_SCREEN, FROM_SCREEN), move |what| {
        soon(move || {
            // Else it would end the program, as this runs in a block of the system's.
            if catch_unwind(AssertUnwindSafe(|| hear(id, what))).is_err() {
                eprintln!("redshift: what a screen sent was dropped after a panic");
            }
        });
    });
    match link {
        Ok(link) => {
            let screen = None;
            GUESTS.with_borrow_mut(|guests| guests.push(Guest { id, link, screen }));
        }
        Err(error) => eprintln!("redshift: could not let a screen in: {error}"),
    }
    after(PATIENCE, move || {
        if screen_of(id).is_none() {
            forget(id);
        }
    });
}

fn screen_of(guest: u64) -> Option<ScreenId> {
    GUESTS.with_borrow(|guests| guests.iter().find(|other| other.id == guest)?.screen)
}

fn forget(guest: u64) {
    GUESTS.with_borrow_mut(|guests| guests.retain(|other| other.id != guest));
}

fn hear(guest: u64, what: Heard<FromScreen>) {
    let screen = screen_of(guest);
    match (screen, what) {
        (
            _,
            Heard::Message(FromScreen::Hello {
                protocol, language, ..
            }),
        ) => welcome(guest, protocol, &language),
        (Some(at), Heard::Message(message)) => take(at, message),
        // It may have been an `Ack`.
        (Some(at), Heard::Unreadable | Heard::Unsent) => controller::lost(at),
        (screen, Heard::Closed) => {
            forget(guest);
            if let Some(at) = screen {
                controller::close_screen(at);
            }
        }
        (None, _) => {}
    }
}

fn welcome(guest: u64, protocol: u32, language: &str) {
    let at = ScreenId::WINDOW;
    let is_there = GUESTS.with_borrow_mut(|guests| {
        if protocol == PROTOCOL {
            guests.retain(|other| other.id == guest || other.screen != Some(at));
        }
        let own = guests.iter_mut().find(|other| other.id == guest)?;
        own.link.send(ToScreen::Welcome {
            protocol: PROTOCOL,
            version: env!("CARGO_PKG_VERSION").to_owned(),
        });
        own.screen = (protocol == PROTOCOL).then_some(at);
        own.screen
    });
    if is_there.is_some() {
        controller::open_screen(at, language);
    } else {
        forget(guest);
    }
}

fn take(at: ScreenId, message: FromScreen) {
    match message {
        // Heard before.
        FromScreen::Hello { .. } => {}
        FromScreen::Act(action) => controller::perform(at, *action),
        FromScreen::Seen(sight) => attention::seen(at, sight),
        FromScreen::Activated => controller::activated(),
        FromScreen::CameForward => controller::window_came_forward(),
        FromScreen::SidebarShown(shown) => controller::set_sidebar_shown(at, shown),
        FromScreen::PanelShown(panel) => controller::set_panel(at, panel),
        FromScreen::OpenNotified(id) => controller::open_notified(at, id),
        FromScreen::Answered { id, answer } => question::answered(at, &id, answer),
        FromScreen::Unasked(id) => question::unasked(at, &id),
        FromScreen::Hold => question::hold(at),
        FromScreen::GoOn => question::go_on_asking(at),
        FromScreen::Ack(number) => controller::shown(at, number),
        FromScreen::Lost => controller::lost(at),
        FromScreen::Bye => {
            controller::shut_down();
            drop(DOOR.take());
            carry_out(at, ToScreen::Ended);
        }
    }
}

fn carry_out(at: ScreenId, what: ToScreen) {
    GUESTS.with_borrow(|guests| {
        if let Some(guest) = guests.iter().find(|guest| guest.screen == Some(at)) {
            guest.link.send(what);
        }
    });
}
