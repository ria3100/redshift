// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The connection with the host, which is another process: it is started if there is none, and
//! connected to again if it is lost. What it sends is done in order, after what Swift was called
//! for before.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::process::Child;
use std::time::{Duration, Instant};

use redshift_host::attach::small_enough;
use redshift_host::contract::Action;
use redshift_host::envelope::{FROM_SCREEN, TO_SCREEN};
use redshift_host::i18n::language;
use redshift_host::link::{Heard, Link};
use redshift_host::macos::{after, soon};
use redshift_host::message::{FromScreen, PROTOCOL, Shown, ToScreen};
use redshift_host::serve;
use redshift_host::socket::{self, Peer, Reached, Refusal};

use crate::swift_ui::defer_to_swift;
use crate::{app, front, shells, views};

/// Seconds until it is tried to connect again: at first, and at most.
const FIRST_WAIT: f64 = 0.01;
const LONGEST_WAIT: f64 = 0.5;
/// How long it is tried.
const PATIENCE: Duration = Duration::from_secs(10);
/// Hosts that are started meanwhile: the first may meet one that is about to end.
const MOST_STARTS: u32 = 2;
/// A host that is gone sooner than this did not do its work. The user is asked after this many.
const STEADY: Duration = Duration::from_secs(10);
const MOST_FAILURES: u32 = 3;
/// How long another host may take to end its work.
const END_PATIENCE: Duration = Duration::from_secs(60);
/// Seconds between looks whether a host that was asked something has answered.
const LOOK: f64 = 1.0;
/// Seconds until it is asked again after it did.
const REST: f64 = 4.0;
/// Looks in a row without an answer until the user is told, and until they are asked what to do.
/// Neither the sleep of the Mac nor a time that this app was held up counts.
const LATE: u32 = 4;
const SILENT: u32 = 20;
/// Looks after which a user who waits is asked again, if the window does not show that they can end
/// the host.
const AGAIN: u32 = 60;
/// How long a host that does not answer has to end by itself, and how long until it is gone in any
/// case. A process that is stuck in the system cannot be killed.
const SILENT_PATIENCE: Duration = Duration::from_secs(5);
const KILL_PATIENCE: Duration = Duration::from_secs(15);
/// Bytes of an action besides an image.
const ACTION_ROOM: usize = 4096;

struct Connection {
    link: Link<FromScreen>,
    since: Instant,
    is_welcome: bool,
    /// Tells it from those before, whose last words may still come.
    number: u64,
    /// Looks since the host was asked something, until it answers ([`ends_silence`]).
    unanswered: Option<u32>,
    /// The look after which the user said that they wait for the answer.
    waited_since: Option<u32>,
}

/// How long the host has not answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Silence {
    None,
    Late,
    /// The user was asked, and can end it later on.
    Endless,
}

/// One go at connecting.
#[derive(Clone, Copy)]
struct Attempt {
    began: Instant,
    starts: u32,
    wait: f64,
}

/// Why there is no connection.
pub(crate) enum Trouble {
    NoHost,
    /// The last one does not answer, and either cannot be killed or may be another process now.
    Stuck,
    /// Something that is not Redshift.
    Stranger,
    /// A host of another build or version, which this app may end.
    Other(Other),
}

#[derive(Clone)]
pub(crate) struct Other {
    pub(crate) host: Peer,
    pub(crate) agents: Agents,
}

/// The agents of another host.
#[derive(Clone, Copy)]
pub(crate) enum Agents {
    /// So many work, as the host says.
    Working(usize),
    /// So many run. Whether they work is not known.
    Running(usize),
}

thread_local! {
    static CONNECTION: RefCell<Option<Connection>> = const { RefCell::new(None) };
    /// The host of the last connection.
    static HOST: RefCell<Option<Peer>> = const { RefCell::new(None) };
    /// That of the last that let this app in.
    static WELCOMED_BY: RefCell<Option<Peer>> = const { RefCell::new(None) };
    /// The host that this app started last.
    static CHILD: RefCell<Option<Child>> = const { RefCell::new(None) };
    static FAILURES: Cell<u32> = const { Cell::new(0) };
    /// A host that had let this app in is gone, and there was none since.
    static IS_LOST: Cell<bool> = const { Cell::new(false) };
    static NEXT_NUMBER: Cell<u64> = const { Cell::new(1) };
    static CONNECTIONS: Cell<u64> = const { Cell::new(0) };
    /// For the screen that the host keeps for a while if the connection breaks off.
    static TICKET: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Text of the user that the host has not said to have.
    static ON_THE_WAY: RefCell<VecDeque<(u64, Action)>> = const { RefCell::new(VecDeque::new()) };
}

/// As the user wants it.
pub(crate) fn connect() {
    IS_LOST.set(false);
    begin();
}

fn begin() {
    go_on(Attempt {
        began: Instant::now(),
        starts: 0,
        wait: FIRST_WAIT,
    });
}

fn go_on(mut attempt: Attempt) {
    let error = match open() {
        Ok(()) => return,
        Err(Refusal::NoHost(error)) => error,
        Err(Refusal::Stranger(None)) => return front::explain(Trouble::Stranger),
        Err(Refusal::Stranger(Some(host))) => {
            let agents = Agents::Running(serve::running_agents());
            return front::explain(Trouble::Other(Other { host, agents }));
        }
    };
    if attempt.began.elapsed() > PATIENCE || (attempt.starts == MOST_STARTS && has_child_failed()) {
        eprintln!("redshift: could not reach the host: {error}");
        return front::explain(Trouble::NoHost);
    }
    if app::is_ending() && !is_host_running() {
        return app::quit_once_gone();
    }
    if IS_LOST.get() && !app::is_ending() && serve::is_stopped() {
        // This app could not be told.
        return app::stop_with_host();
    }
    if !is_host_running() && attempt.starts < MOST_STARTS {
        attempt.starts += 1;
        match serve::launch(std::env::args_os().skip(1)) {
            Ok(child) => CHILD.set(Some(child)),
            Err(error) => {
                eprintln!("redshift: could not start the host: {error}");
                return front::explain(Trouble::NoHost);
            }
        }
    }
    let wait = attempt.wait;
    attempt.wait = (wait * 2.0).min(LONGEST_WAIT);
    after(wait, move || go_on(attempt));
}

fn open() -> Result<(), Refusal> {
    let reached = socket::connect()?;
    let trusts = reached.trusts();
    let Reached { stream, host, .. } = reached;
    let number = CONNECTIONS.get() + 1;
    CONNECTIONS.set(number);
    let link = Link::new(&stream, (FROM_SCREEN, TO_SCREEN), trusts, move |what| {
        soon(move || defer_to_swift(move || hear(number, what)));
    })?;
    HOST.set(Some(host));
    let since = Instant::now();
    CONNECTION.set(Some(Connection {
        link,
        since,
        is_welcome: false,
        number,
        // It greets first.
        unanswered: Some(0),
        waited_since: None,
    }));
    after(LOOK, move || look(number));
    Ok(())
}

fn with_connection<R>(number: u64, f: impl FnOnce(&mut Connection) -> R) -> Option<R> {
    CONNECTION.with_borrow_mut(|connection| {
        let connection = connection.as_mut()?;
        (connection.number == number).then(|| f(connection))
    })
}

fn ask(number: u64) {
    let is_asked = with_connection(number, |connection| {
        connection.link.send(FromScreen::Ping);
        connection.unanswered = Some(0);
    });
    if is_asked.is_some() {
        after(LOOK, move || look(number));
    }
}

fn look(number: u64) {
    let Some((unanswered, waited_since)) = with_connection(number, |connection| {
        // While it waits for its agents, for an update, the script tells the user.
        if let Some(unanswered) = &mut connection.unanswered
            && !serve::is_updated()
        {
            *unanswered += 1;
        }
        (connection.unanswered, connection.waited_since)
    }) else {
        return;
    };
    let Some(unanswered) = unanswered else {
        return after(REST, move || ask(number));
    };
    after(LOOK, move || look(number));
    if unanswered < LATE {
        return;
    }
    views::set_silence(if waited_since.is_some() {
        Silence::Endless
    } else {
        Silence::Late
    });
    let asks = match waited_since {
        None => unanswered >= SILENT,
        Some(since) => !app::has_session() && unanswered >= since + AGAIN,
    };
    if asks {
        front::offer_to_end_silence();
    }
}

/// Whether the main thread of the host said something, or nobody is left to wait for.
fn ends_silence(what: &Heard<ToScreen<Shown>>) -> bool {
    match what {
        // Shells have threads of their own, and what is unreadable may have been of one. `Unsent` is
        // of this side.
        Heard::Message(ToScreen::Shell { .. }) | Heard::Unreadable | Heard::Unsent => false,
        Heard::Message(_) | Heard::Part | Heard::Closed => true,
    }
}

fn answered(number: u64) {
    let was_late = with_connection(number, |connection| {
        connection.waited_since = None;
        connection.unanswered.take() >= Some(LATE)
    });
    if was_late == Some(true) {
        views::set_silence(Silence::None);
    }
    front::end_asking_about_silence();
}

/// Whether the host was asked something and has not answered.
pub(crate) fn is_silent() -> bool {
    CONNECTION.with_borrow(|connection| {
        let unanswered = connection.as_ref().and_then(|it| it.unanswered);
        unanswered >= Some(LATE)
    })
}

/// The user waits for a host that does not answer.
pub(crate) fn wait_for_answer() {
    CONNECTION.with_borrow_mut(|connection| {
        if let Some(connection) = connection {
            connection.waited_since = connection.unanswered;
        }
    });
    views::set_silence(Silence::Endless);
}

/// Ends a host that does not answer, and starts another.
pub(crate) fn restart() {
    // What it says from now on is not heard: that it was stopped would quit the app.
    CONNECTION.take();
    views::set_silence(Silence::None);
    views::set_connected(false);
    eprintln!("redshift: the host does not answer, and is ended");
    HOST.with_borrow(|host| {
        if let Some(host) = host {
            host.end();
        }
    });
    await_silent_end(Instant::now(), false);
}

fn await_silent_end(since: Instant, is_killed: bool) {
    if app::is_leaving() {
        return;
    }
    if !is_host_running() {
        return connect();
    }
    let is_late = since.elapsed() > SILENT_PATIENCE;
    let is_stuck = if is_killed {
        since.elapsed() > KILL_PATIENCE
    } else {
        // It may have ended just now.
        is_late
            && !HOST.with_borrow(|host| host.as_ref().is_some_and(Peer::kill))
            && is_host_running()
    };
    if is_stuck {
        eprintln!("redshift: the host that does not answer could not be ended");
        return front::explain(Trouble::Stuck);
    }
    after(LONGEST_WAIT, move || {
        await_silent_end(since, is_killed || is_late);
    });
}

fn hear(number: u64, what: Heard<ToScreen<Shown>>) {
    if with_connection(number, |_| ()).is_none() {
        return;
    }
    if ends_silence(&what) {
        answered(number);
    }
    match what {
        Heard::Message(ToScreen::Greet { key }) => {
            if let Some(ticket) = TICKET.with_borrow(Clone::clone) {
                send(FromScreen::Return { ticket });
            }
            send(FromScreen::Hello {
                protocol: PROTOCOL,
                version: env!("CARGO_PKG_VERSION").to_owned(),
                language: language().to_owned(),
                key,
            });
        }
        Heard::Message(ToScreen::Ticket(ticket)) => TICKET.set(Some(ticket)),
        Heard::Message(ToScreen::Took(number)) => ON_THE_WAY.with_borrow_mut(|on_the_way| {
            on_the_way.retain(|(other, _)| *other > number);
        }),
        Heard::Message(message) => app::carry_out(message),
        Heard::Unreadable => {
            send(FromScreen::Lost);
            shells::watch_again();
        }
        Heard::Part | Heard::Unsent => {}
        Heard::Closed => {
            let Some(Connection {
                since, is_welcome, ..
            }) = CONNECTION.take()
            else {
                return;
            };
            if is_welcome {
                IS_LOST.set(true);
            }
            if app::is_leaving() {
                return;
            }
            if app::is_ending() {
                return app::quit_once_gone();
            }
            eprintln!("redshift: the connection with the host is lost");
            views::set_connected(false);
            shells::lost();
            let is_steady = since.elapsed() > STEADY;
            let failures = if is_steady { 1 } else { FAILURES.get() + 1 };
            FAILURES.set(failures);
            if failures >= MOST_FAILURES {
                FAILURES.set(0);
                front::explain(Trouble::NoHost);
            } else {
                begin();
            }
        }
    }
}

/// The host is there, and will show everything. What it may not have heard before goes back to
/// where the user wrote it: sent again, it could be there twice.
pub(crate) fn welcomed() {
    views::set_connected(true);
    IS_LOST.set(false);
    CONNECTION.with_borrow_mut(|connection| {
        if let Some(connection) = connection {
            connection.is_welcome = true;
        }
    });
    shells::watch_again();
    let host = HOST.with_borrow(Clone::clone);
    if WELCOMED_BY.replace(host.clone()) != host {
        views::let_go_of_redos();
    }
    for (_, action) in ON_THE_WAY.take() {
        views::give_back(action);
    }
}

/// The host is of another version, and takes nothing.
pub(crate) fn refuse(working: usize) {
    CONNECTION.take();
    if app::is_ending() {
        // The user agreed to end what works.
        HOST.with_borrow(|host| {
            if let Some(host) = host {
                host.end();
            }
        });
        return app::quit_once_gone();
    }
    let host = HOST.with_borrow(Clone::clone);
    front::explain(host.map_or(Trouble::NoHost, |host| {
        let agents = Agents::Working(working);
        Trouble::Other(Other { host, agents })
    }));
}

/// Ends a host that is not this app's, and starts one.
pub(crate) fn replace(host: Peer) {
    host.end();
    await_end(host, Instant::now());
}

fn await_end(host: Peer, since: Instant) {
    if !host.is_running() {
        return connect();
    }
    if since.elapsed() > END_PATIENCE {
        eprintln!("redshift: the other host does not end");
        host.kill();
    }
    after(LONGEST_WAIT, move || await_end(host, since));
}

/// Whether there is a connection, and the host takes what the user does.
pub(crate) fn is_welcome() -> bool {
    CONNECTION.with_borrow(|connection| connection.as_ref().is_some_and(|it| it.is_welcome))
}

/// Returns whether there is a connection.
pub(crate) fn is_open() -> bool {
    CONNECTION.with_borrow(Option::is_some)
}

pub(crate) fn is_host_running() -> bool {
    let is_child = CHILD.with_borrow_mut(|child| {
        // This also lets go of one that ended.
        let ended = child.as_mut().map(Child::try_wait);
        matches!(ended, Some(Ok(None)))
    });
    is_child || HOST.with_borrow(|host| host.as_ref().is_some_and(Peer::is_running))
}

/// Not one that ended as there is another.
fn has_child_failed() -> bool {
    CHILD.with_borrow_mut(|child| {
        let ended = child.as_mut().map(Child::try_wait);
        matches!(ended, Some(Ok(Some(status))) if !status.success())
    })
}

/// Ends a host that does not end by itself.
pub(crate) fn kill_host() {
    HOST.with_borrow(|host| {
        if let Some(host) = host {
            host.kill();
        }
    });
    CHILD.with_borrow_mut(|child| {
        // One that was waited for is not signalled.
        if let Some(child) = child {
            let _ = child.kill();
        }
    });
}

/// Without a connection it is dropped.
pub(crate) fn send(message: FromScreen) {
    with_link(|link| link.send(message));
}

fn with_link(f: impl FnOnce(&Link<FromScreen>)) {
    CONNECTION.with_borrow(|connection| {
        if let Some(connection) = connection {
            f(&connection.link);
        }
    });
}

/// Forgets text on its way: the host has it.
pub(crate) fn parted() {
    ON_THE_WAY.take();
}

pub(crate) fn act(action: Action) {
    match action {
        Action::AttachImage { session, data } if data.len() > FROM_SCREEN - ACTION_ROOM => {
            with_link(|link| {
                link.send_made(|| {
                    let data = small_enough(data);
                    FromScreen::Act {
                        action: Box::new(Action::AttachImage { session, data }),
                        number: None,
                    }
                });
            });
        }
        Action::Send { .. } | Action::Queue { .. } | Action::SaveComment { .. } => {
            let number = NEXT_NUMBER.replace(NEXT_NUMBER.get() + 1);
            ON_THE_WAY.with_borrow_mut(|on_the_way| {
                on_the_way.push_back((number, action.clone()));
            });
            if is_open() {
                send(FromScreen::Act {
                    action: Box::new(action),
                    number: Some(number),
                });
            }
        }
        action => send(FromScreen::Act {
            action: Box::new(action),
            number: None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use redshift_host::message::FromShell;

    use super::*;

    #[test]
    fn only_the_main_thread_of_the_host_ends_a_silence() {
        let shell = ToScreen::Shell {
            shell: "s".into(),
            what: FromShell::Fitted {
                number: 1,
                is_done: true,
            },
        };
        for what in [Heard::Message(shell), Heard::Unreadable, Heard::Unsent] {
            assert!(!ends_silence(&what), "{what:?}");
        }
        for what in [
            Heard::Message(ToScreen::Pong),
            Heard::Message(ToScreen::Took(1)),
            Heard::Part,
            Heard::Closed,
        ] {
            assert!(ends_silence(&what), "{what:?}");
        }
    }
}
