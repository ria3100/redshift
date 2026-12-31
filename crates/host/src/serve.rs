// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The host as a process of its own: it lets screens in and passes on what they and the
//! controller have for each other. It outlives an app that crashed, for as long as an agent works.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::io::Result;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use redshift_core::id::new_id;
use redshift_core::launched::Launched;

use crate::contract::Action;
use crate::controller::screen::ScreenId;
use crate::controller::{self, attention, question};
use crate::envelope::{FROM_SCREEN, TO_SCREEN};
use crate::leftovers::identity;
use crate::link::{Heard, Link, Outlet};
use crate::macos::code::Token;
use crate::macos::process::{info, own_program, when_asked_to_end};
use crate::macos::{after, run_main_loop, soon};
use crate::message::{FromScreen, PROTOCOL, Report, ToScreen};
use crate::socket::{self, Door, Lock, Role};
use crate::{HOST_ARGUMENT, KEPT_ARGUMENT, profile, registration, rest, sharing, shells, update};

/// Seconds that who connects has to say hello.
const PATIENCE: f64 = 10.0;
const PAUSE: Duration = Duration::from_secs(1);
/// Seconds that the host waits for a screen to come back, and between looks whether it can end then.
const ALONE: f64 = 60.0;
const ALONE_POLL: f64 = 5.0;
/// Between looks at whether work goes on, while an update waits for it.
const UPDATE_POLL: f64 = 1.0;
/// For a screen to take the last message.
const PARTING: Duration = Duration::from_secs(2);
/// Seconds that the screen of a connection that broke off waits for its app.
const RETURN: f64 = 120.0;
/// Seconds between looks at whether a command can be told what came of sharing.
const SHARING_POLL: f64 = 0.25;
/// Seconds between looks whether text of the user is saved.
const SAVED_POLL: f64 = 0.1;

/// One that connected.
struct Guest {
    id: u64,
    /// Its process.
    pid: i32,
    role: Role,
    /// Shows that it hears.
    key: String,
    link: Link<ToScreen>,
    /// Once it said hello.
    screen: Option<ScreenId>,
    /// What it can have that screen back with.
    ticket: Option<String>,
    /// What it said to have from a connection before.
    returns: Option<String>,
    /// It said hello and has no screen.
    is_command: bool,
    /// It is told something that takes a while.
    waits: bool,
}

/// A screen whose connection broke off.
struct Away {
    ticket: String,
    screen: ScreenId,
}

thread_local! {
    static AWAY: RefCell<Vec<Away>> = const { RefCell::new(Vec::new()) };
    static GUESTS: RefCell<Vec<Guest>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static DOOR: RefCell<Option<Door>> = const { RefCell::new(None) };
    /// How often the host began to wait for a screen.
    static WAITS: Cell<u64> = const { Cell::new(0) };
    /// The user stopped the host, and it ends once the screens are gone.
    static STOPS: Cell<bool> = const { Cell::new(false) };
    /// It ends for an update, once no agent works.
    static MAKES_WAY: Cell<bool> = const { Cell::new(false) };
}

/// Starts the host apart from this process, so that it does not end with it. `arguments` are such as
/// the languages.
///
/// # Errors
///
/// It cannot be started.
pub fn launch(arguments: impl IntoIterator<Item = OsString>) -> Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg(HOST_ARGUMENT)
        .args(arguments)
        .env_remove(socket::MARK)
        .envs(profile::environment())
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    // SAFETY: `setsid` may be called between `fork` and `exec`.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.spawn()
}

/// What this program does as the host, on the main thread, until its work ends. Returns if there is
/// one for the data already, or if the keeper started it and the user stopped the last one.
///
/// # Errors
///
/// There is no place for the lock or the socket.
pub fn run() -> Result<()> {
    let data = profile::data();
    // Before anything of the data is read, and before agents that were left are ended.
    let Some(lock) = Lock::take(&data)? else {
        return Ok(());
    };
    // For `scripts/update.sh`, which asks only this process to end.
    lock.write(format!("{}\n", std::process::id()).as_bytes())?;
    let (mark, value) = socket::mark(&data);
    // SAFETY: No other thread runs yet.
    unsafe { std::env::set_var(mark, value) };
    let store = profile::store();
    let is_kept = std::env::args_os().any(|argument| argument == KEPT_ARGUMENT);
    if is_kept && (rest::is_on(&store) || update::is_on(&data)) {
        return Ok(());
    }
    rest::end(&store);
    update::end(&data);
    when_asked_to_end(|| soon(stop))?;
    own_program()?;
    controller::load(carry_out);
    listen(&data)?;
    sharing::start();
    await_screen();
    run_main_loop()
}

/// Whether the user stopped the host, and none started since.
#[must_use]
pub fn is_stopped() -> bool {
    rest::is_on(&profile::store())
}

/// Whether the app is about to be replaced, so that its host is to end too.
#[must_use]
pub fn is_updated() -> bool {
    update::is_on(&profile::data())
}

/// Whether the host goes on without a window.
#[must_use]
pub fn is_shared() -> bool {
    registration::is_wanted()
}

/// How many agents a host that cannot be asked has started, whether they work or not.
#[must_use]
pub fn running_agents() -> usize {
    let agents = profile::store().load_agents().ok().flatten();
    let is_there = |agent: &Launched| identity(agent.pid).as_ref() == Some(&agent.identity);
    agents.map_or(0, |agents| {
        agents.iter().filter(|agent| is_there(agent)).count()
    })
}

fn listen(data: &Path) -> Result<()> {
    let (door, listener) = Door::open(data)?;
    DOOR.set(Some(door));
    let data = data.to_owned();
    std::thread::Builder::new()
        .name("screens".into())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        if let Some((token, role)) = socket::admit(&stream, &data) {
                            soon(move || let_in(&stream, token, role));
                        } else {
                            eprintln!("redshift: refused a process that may not ask for anything");
                        }
                    }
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

/// Ends all if no screen comes, once no agent works, unless the host is shared.
pub(crate) fn await_screen() {
    let wait = WAITS.get() + 1;
    WAITS.set(wait);
    after(ALONE, move || end_when_idle(wait));
}

fn end_when_idle(wait: u64) {
    // It waits anew once it is not shared any more.
    if WAITS.get() != wait || has_screen() || sharing::holds() {
        return;
    }
    if controller::works_alone() {
        after(ALONE_POLL, move || end_when_idle(wait));
    } else {
        end();
    }
}

/// Else the host is asked again later.
pub(crate) fn end_if_unused() {
    if !has_screen() && !controller::works_alone() {
        end();
    }
}

fn has_screen() -> bool {
    GUESTS.with_borrow(|guests| guests.iter().any(|guest| guest.screen.is_some()))
}

/// Ends for the user, who did not ask in a screen. The screens go first, so that what was done there
/// before still counts.
fn stop() {
    if STOPS.get() {
        return;
    }
    if is_updated() {
        if !MAKES_WAY.replace(true) {
            make_way();
            return;
        }
        // Asked a second time, it does not wait.
    } else {
        rest::begin(&profile::store());
    }
    STOPS.set(true);
    GUESTS.with_borrow(|guests| {
        for guest in guests.iter().filter(|guest| guest.screen.is_some()) {
            guest.link.send(ToScreen::Stopped);
        }
    });
    if has_screen() {
        after(PARTING.as_secs_f64(), end);
    } else {
        end();
    }
}

/// Ends once no agent works, also none that waits for the user, unless the update is given up. A
/// window is left to the script, as it would start another host.
fn make_way() {
    if STOPS.get() {
        return;
    }
    let data = profile::data();
    if !update::is_on(&data) {
        MAKES_WAY.set(false);
        update::end_wait(&data);
        return;
    }
    let working = controller::working().max(usize::from(controller::works_alone()));
    if working == 0 && !has_screen() {
        end();
    }
    update::wait_for(&data, working);
    after(UPDATE_POLL, make_way);
}

/// Ends the work, saves everything, and ends this process.
fn end() {
    update::end_wait(&profile::data());
    controller::shut_down();
    drop(DOOR.take());
    for guest in GUESTS.take() {
        if guest.screen.is_some() {
            guest.link.send(ToScreen::Ended);
        }
        guest.link.finish(PARTING);
    }
    std::process::exit(0);
}

fn let_in(stream: &UnixStream, token: Token, role: Role) {
    let id = NEXT.replace(NEXT.get() + 1);
    // The other end can be handed to another process, or that can run another program.
    let trusts = move |stream: &UnixStream| Token::of(stream) == Some(token);
    let link = Link::new(stream, (TO_SCREEN, FROM_SCREEN), trusts, move |what| {
        soon(move || {
            // Else it would end the program, as this runs in a block of the system's.
            if catch_unwind(AssertUnwindSafe(|| hear(id, what))).is_err() {
                eprintln!("redshift: what a screen sent was dropped after a panic");
            }
        });
    });
    match link {
        Ok(link) => {
            let key = new_id();
            link.send(ToScreen::Greet { key: key.clone() });
            let guest = Guest {
                id,
                pid: token.pid(),
                role,
                key,
                link,
                screen: None,
                ticket: None,
                returns: None,
                is_command: false,
                waits: false,
            };
            GUESTS.with_borrow_mut(|guests| guests.push(guest));
        }
        Err(error) => eprintln!("redshift: could not let a screen in: {error}"),
    }
    forget_if_unused_later(id);
}

/// Of a guest that shows nothing, unless it waits.
fn forget_if_unused_later(id: u64) {
    after(PATIENCE, move || {
        let waits = GUESTS.with_borrow(|guests| guests.iter().any(|it| it.id == id && it.waits));
        if screen_of(id).is_none() && !waits {
            forget(id);
        }
    });
}

fn screen_of(guest: u64) -> Option<ScreenId> {
    GUESTS.with_borrow(|guests| guests.iter().find(|other| other.id == guest)?.screen)
}

fn role_of(guest: u64) -> Option<Role> {
    GUESTS.with_borrow(|guests| Some(guests.iter().find(|other| other.id == guest)?.role))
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
                protocol,
                language,
                key,
                ..
            }),
        ) if has_key(guest, &key) => welcome(guest, protocol, &language),
        (_, Heard::Message(FromScreen::Ping)) => send(guest, ToScreen::Pong),
        (Some(_), Heard::Message(FromScreen::Bye)) => {
            if !STOPS.get() && role_of(guest) == Some(Role::Window) {
                if !is_updated() {
                    rest::begin(&profile::store());
                }
                end();
            } else {
                leave(guest);
            }
        }
        (Some(at), Heard::Message(FromScreen::Act { action, .. }))
            if matches!(*action, Action::Leave { .. }) =>
        {
            if let Action::Leave { messages, comments } = *action {
                controller::leave_screen(at, messages, comments);
                send(guest, ToScreen::Parted);
                leave(guest);
            }
        }
        (Some(at), Heard::Message(message)) => take(at, message),
        // It may have been an `Ack`.
        (Some(at), Heard::Unreadable) => {
            controller::lost(at);
            shells::lost(at);
        }
        (Some(at), Heard::Unsent) => controller::lost(at),
        (_, Heard::Closed) => break_off(guest),
        (None, Heard::Message(FromScreen::Return { ticket })) => {
            with_guest(guest, |guest| guest.returns = Some(ticket));
        }
        (None, Heard::Message(message)) if is_command(guest) => obey(guest, &message),
        (None, _) => {}
    }
}

fn leave(guest: u64) {
    let screen = screen_of(guest);
    forget(guest);
    if let Some(at) = screen {
        shells::leave(at);
        controller::close_screen(at);
        if STOPS.get() && !has_screen() {
            end();
        }
        await_screen();
    }
}

/// Its app may only have lost the connection. The window waits for that anyway.
fn break_off(guest: u64) {
    let has = with_guest(guest, |guest| guest.screen.zip(guest.ticket.take()));
    let Some((screen, ticket)) = has.flatten().filter(|_| !STOPS.get()) else {
        return leave(guest);
    };
    forget(guest);
    shells::leave(screen);
    controller::part_screen(screen);
    let last = ticket.clone();
    AWAY.with_borrow_mut(|all| all.push(Away { ticket, screen }));
    after(RETURN, move || {
        if let Some(screen) = take_away(&last) {
            controller::close_screen(screen);
        }
    });
    await_screen();
}

fn take_away(ticket: &str) -> Option<ScreenId> {
    AWAY.with_borrow_mut(|all| {
        let index = all.iter().position(|away| away.ticket == ticket)?;
        Some(all.swap_remove(index).screen)
    })
}

/// The screen that the ticket is for, which is taken from a connection that has it still: that one
/// is dead, and the host has not heard of it yet.
fn take_back(ticket: &str) -> Option<ScreenId> {
    take_away(ticket).or_else(|| {
        let dead = GUESTS.with_borrow_mut(|guests| {
            let has = |guest: &Guest| guest.ticket.as_deref() == Some(ticket);
            let index = guests.iter().position(has)?;
            Some(guests.remove(index))
        })?;
        let screen = dead.screen?;
        controller::part_screen(screen);
        Some(screen)
    })
}

/// A screen on another machine.
fn far_screen(guest: u64) -> Option<ScreenId> {
    let returns = with_guest(guest, |guest| guest.returns.take()).flatten();
    let screen = screen_of(guest)
        .or_else(|| take_back(&returns?))
        .or_else(controller::add_screen)?;
    let ticket = new_id();
    send(guest, ToScreen::Ticket(ticket.clone()));
    with_guest(guest, |guest| guest.ticket = Some(ticket));
    Some(screen)
}

fn with_guest<R>(guest: u64, f: impl FnOnce(&mut Guest) -> R) -> Option<R> {
    GUESTS.with_borrow_mut(|guests| guests.iter_mut().find(|other| other.id == guest).map(f))
}

fn is_command(guest: u64) -> bool {
    GUESTS.with_borrow(|guests| {
        let mut guests = guests.iter();
        guests.any(|other| other.id == guest && other.is_command)
    })
}

fn obey(guest: u64, message: &FromScreen) {
    if matches!(message, FromScreen::Share) {
        sharing::turn_on();
        set_waits(guest, true);
        return report_once_shared(guest);
    }
    let report = report();
    match message {
        FromScreen::Stop { now } if *now || !report.is_at_work() => {
            send(guest, ToScreen::Stopped);
            stop();
        }
        FromScreen::AskReport | FromScreen::Stop { .. } => send(guest, ToScreen::Report(report)),
        _ => {}
    }
}

fn report() -> Report {
    let screens = GUESTS.with_borrow(|guests| {
        let screens = guests.iter().filter(|guest| guest.screen.is_some());
        screens.count()
    });
    controller::report(screens)
}

fn report_once_shared(guest: u64) {
    if sharing::is_at_work() {
        after(SHARING_POLL, move || {
            if is_command(guest) {
                report_once_shared(guest);
            }
        });
    } else {
        send(guest, ToScreen::Report(report()));
        set_waits(guest, false);
        forget_if_unused_later(guest);
    }
}

fn set_waits(guest: u64, waits: bool) {
    GUESTS.with_borrow_mut(|guests| {
        if let Some(guest) = guests.iter_mut().find(|other| other.id == guest) {
            guest.waits = waits;
        }
    });
}

fn has_key(guest: u64, key: &str) -> bool {
    GUESTS.with_borrow(|guests| {
        let guest = guests.iter().find(|other| other.id == guest);
        guest.is_some_and(|guest| guest.key == key)
    })
}

fn welcome(guest: u64, protocol: u32, language: &str) {
    if STOPS.get() {
        // Its app was opened after that, and starts another host once this one is gone.
        return;
    }
    send(
        guest,
        ToScreen::Welcome {
            protocol: PROTOCOL,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            working: controller::working(),
        },
    );
    let at = match role_of(guest) {
        _ if protocol != PROTOCOL => None,
        Some(Role::Command) => {
            GUESTS.with_borrow_mut(|guests| {
                if let Some(guest) = guests.iter_mut().find(|other| other.id == guest) {
                    guest.is_command = true;
                }
            });
            return;
        }
        Some(Role::Window) => match app_with_window(guest) {
            Some(app) => {
                send(guest, ToScreen::Taken { app });
                None
            }
            None => Some(ScreenId::WINDOW),
        },
        Some(Role::Far) => far_screen(guest),
        None => None,
    };
    let Some(at) = at else {
        return forget(guest);
    };
    GUESTS.with_borrow_mut(|guests| {
        if let Some(guest) = guests.iter_mut().find(|other| other.id == guest) {
            guest.screen = Some(at);
            if at == ScreenId::WINDOW {
                sharing::window_came(guest.pid);
            }
        }
    });
    // One that had the window before may not have left yet.
    shells::leave(at);
    controller::open_screen(at, language);
}

/// Has the app that has the window already come forward, and returns its process.
fn app_with_window(guest: u64) -> Option<i32> {
    let at = Some(ScreenId::WINDOW);
    GUESTS.with_borrow_mut(|guests| {
        let own = guests.iter().find(|other| other.id == guest)?.pid;
        // One that connects again, or that ended, may not have been heard of yet.
        guests.retain(|other| {
            other.id == guest
                || other.screen != at
                || (other.pid != own && info(other.pid).is_some())
        });
        let first = guests
            .iter()
            .find(|other| other.id != guest && other.screen == at)?;
        first.link.send(ToScreen::ComeForward);
        Some(first.pid)
    })
}

fn send(guest: u64, what: ToScreen) {
    GUESTS.with_borrow(|guests| {
        if let Some(guest) = guests.iter().find(|other| other.id == guest) {
            guest.link.send(what);
        }
    });
}

fn take(at: ScreenId, message: FromScreen) {
    match message {
        // Heard before.
        FromScreen::Hello { .. }
        | FromScreen::Return { .. }
        | FromScreen::Ping
        | FromScreen::Bye
        // Only commands ask for these.
        | FromScreen::AskReport
        | FromScreen::Share
        | FromScreen::Stop { .. } => {}
        FromScreen::Act { action, number } => {
            let session = match &*action {
                Action::Send { session, .. } | Action::Queue { session, .. } => session.clone(),
                _ => String::new(),
            };
            controller::perform(at, *action);
            if let Some(number) = number {
                tell_once_saved(at, number, session);
            }
        }
        FromScreen::Seen(sight) => attention::seen(at, sight),
        FromScreen::Activated => controller::activated(),
        FromScreen::CameForward => controller::window_came_forward(),
        FromScreen::SidebarShown(shown) => controller::set_sidebar_shown(at, shown),
        FromScreen::PanelShown(panel) => controller::set_panel(at, panel),
        FromScreen::TerminalShown(shown) => controller::set_terminal_shown(at, shown),
        FromScreen::SettingsShown => controller::show_settings(at),
        FromScreen::OpenNotified(id) => controller::open_notified(at, id),
        FromScreen::Answered { id, answer } => question::answered(at, &id, answer),
        FromScreen::Unasked(id) => question::unasked(at, &id),
        FromScreen::Hold => question::hold(at),
        FromScreen::GoOn => question::go_on_asking(at),
        FromScreen::Ack(number) => controller::shown(at, number),
        FromScreen::Lost => {
            controller::lost(at);
            shells::lost(at);
        }
        FromScreen::Shell { shell, what } => {
            if let Some(outlet) = outlet(at) {
                shells::take(at, shell, what, outlet);
            }
        }
    }
}

/// A message can wait for a file that is read, or for the user to agree to a bot.
fn tell_once_saved(at: ScreenId, number: u64, session: String) {
    if controller::holds_text(&session) {
        after(SAVED_POLL, move || tell_once_saved(at, number, session));
    } else {
        carry_out(at, ToScreen::Took(number));
    }
}

fn outlet(at: ScreenId) -> Option<Outlet<ToScreen>> {
    GUESTS.with_borrow(|guests| {
        let guest = guests.iter().find(|guest| guest.screen == Some(at))?;
        Some(guest.link.outlet())
    })
}

fn carry_out(at: ScreenId, what: ToScreen) {
    GUESTS.with_borrow(|guests| {
        if let Some(guest) = guests.iter().find(|guest| guest.screen == Some(at)) {
            guest.link.send(what);
        }
    });
}
