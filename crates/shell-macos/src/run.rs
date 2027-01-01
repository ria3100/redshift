// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Holds the [`App`] and the [`Wire`], tells the first what happens, and does what it wants, in that
//! order. Neither is borrowed meanwhile: a dialog lets more happen.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use redshift_i18n::language;
use redshift_os::after;
use redshift_protocol::contract::Action;
use redshift_protocol::message::FromScreen;
use redshift_screen::app::{App, Effect, Event, To};
use redshift_screen::connection::{self, OwnHost, User};
use redshift_screen::drafts::is_about;
use redshift_screen::hosts::HostId;
use redshift_screen::leaving::{self, How, Reply};
use redshift_screen::menus::{Command, Item, List, Row};
use redshift_screen::wire::{Post, Wire};

use crate::swift_ui::{defer_to_swift, is_queued};
use crate::{app, front, menu, shells, updates, views};

thread_local! {
    /// The user is asked whether to quit.
    static ASKS: Cell<bool> = const { Cell::new(false) };
    static APP: RefCell<App> = RefCell::new(App::new(language(), crate::debug::is_far()));
    static WIRE: RefCell<Wire> = RefCell::new(Wire::new(arrive));
}

/// What the app knows now.
pub(crate) fn with<R>(f: impl FnOnce(&App) -> R) -> R {
    APP.with_borrow(f)
}

pub(crate) fn tell(event: Event) {
    let effects = APP.with_borrow_mut(|app| app.on(event, Instant::now()));
    carry_out(effects);
}

/// What the item of `command` is to be like in a menu that opens now.
pub(crate) fn menu_item(command: &Command) -> Item {
    let is_in_shell = crate::shells::can_find();
    APP.with_borrow_mut(|app| app.menu_item(command, is_in_shell, Instant::now()))
}

/// What is in the menu of `list` when it opens now.
pub(crate) fn rows(list: List) -> Vec<Row> {
    with(|app| app.rows(list))
}

/// What the user did by choosing `command`, and for which host.
pub(crate) fn chosen(command: &Command) -> Vec<(HostId, Action)> {
    APP.with_borrow_mut(|app| app.chosen(command))
}

/// The app begins, or the user wants to try again.
pub(crate) fn connect() {
    tell(Event::Connection(connection::Event::Connects));
}

/// In order with what the user does.
fn arrive(post: Post) {
    defer_to_swift(move || {
        tell(match post {
            Post::Heard { number, what } => {
                Event::Connection(connection::Event::Heard { number, what })
            }
            Post::Time(alarm) => Event::Time {
                alarm,
                own: own_host(),
                user: user(),
            },
            Post::Looks { at, look } => Event::Looks { at, look },
            Post::Noted { system, past } => Event::Noted { system, past },
            Post::Machine(event) => Event::Machine(event),
            Post::Arranged(layout) => Event::Arranged(layout),
        });
    });
}

/// The app is about to end.
pub(crate) fn finish() {
    tell(Event::Ends);
    WIRE.with_borrow_mut(Wire::finish);
}

/// For the host of this Mac. Without a connection it is dropped.
pub(crate) fn send(message: FromScreen) {
    WIRE.with_borrow(|wire| wire.send(message));
}

/// Tells hosts something about the window.
pub(crate) fn tell_hosts(to: To, says: FromScreen) {
    tell(Event::Window { to, says });
}

pub(crate) fn own_host() -> OwnHost {
    WIRE.with_borrow_mut(Wire::own_host)
}

/// What the user is at.
pub(crate) fn user() -> User {
    User {
        is_busy: MainThreadMarker::new().is_some_and(front::is_busy),
        has_session: with(|app| app.menus().selected.is_some()),
        typed_at: front::typed_at(),
    }
}

/// Asks the user if need be. The answer is never [`Reply::Ask`].
pub(crate) fn asked_to_quit(mtm: MainThreadMarker, how: How) -> Reply {
    // The user has that question before them.
    if ASKS.get() {
        return Reply::No;
    }
    let own = own_host();
    let asked = |app: &mut App| app.asked_to_quit(how, own, Instant::now());
    let (mut reply, effects) = APP.with_borrow_mut(asked);
    carry_out(effects);
    while let Reply::Ask(dialog) = reply {
        ASKS.set(true);
        let answer = front::ask(mtm, &dialog);
        ASKS.set(false);
        let own = own_host();
        let answered = |app: &mut App| app.answered(answer, own, Instant::now());
        let (next, effects) = APP.with_borrow_mut(answered);
        carry_out(effects);
        reply = next;
    }
    reply
}

fn carry_out(effects: Vec<Effect>) {
    for effect in effects {
        do_one(effect);
    }
}

fn do_one(effect: Effect) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    match effect {
        Effect::Wire(order) => {
            if let Some(event) = WIRE.with_borrow_mut(|wire| wire.carry_out(order)) {
                tell(Event::Connection(event));
            }
        }
        Effect::Later(event) => after(0.0, move || tell(*event)),
        Effect::ShowState(host, state) => views::show_connection(&host, state),
        Effect::AskAboutHost(question) => {
            let facts = WIRE.with_borrow(|wire| wire.facts(&question));
            let answer = front::ask_about_host(mtm, &question, facts);
            tell(Event::SaidOfHost {
                question,
                answer,
                own: own_host(),
            });
        }
        Effect::EndAskingAboutSilence => front::end_asking_about_silence(),
        Effect::ShowShared(on) => menu::set_shared(mtm, on),
        Effect::ShowNotDone(host, words) => views::show_not_done(&host, words.as_deref()),
        Effect::ShowPutAway(shown) => {
            menu::set_undo(mtm, shown.as_ref().map(|shown| shown.has_keys));
            crate::swift_ui::show_put_away(shown.as_ref());
        }
        Effect::ShowWaiting(count) => crate::swift_ui::show_waiting_count(count),
        Effect::ShowPart(host, shown) => {
            views::show(&host, shown);
        }
        Effect::LoseShells => shells::lost(),
        Effect::WatchShells => shells::watch_again(),
        Effect::WatchForOlder => front::watch_for_older(),
        Effect::ShowDrafts(host) => show_drafts(host),
        Effect::ShowGuard(host) => show_guard(host),
        Effect::ShowPicture { path, data } => crate::swift_ui::show_picture(path, data),
        Effect::Pass { from, message } => app::carry_out(from, *message),
        Effect::AskForHost { on, id, question } => {
            let answer = front::answer_to(mtm, &question);
            tell(Event::AnswersQuestion { on, id, answer });
        }
        Effect::AskToLeave(about, dialog) => {
            let answer = front::ask(mtm, &dialog);
            tell(Event::Leaving(leaving::Event::Answered(about, answer)));
        }
        Effect::Terminate => after(0.0, move || {
            NSApplication::sharedApplication(mtm).terminate(None);
        }),
        Effect::ReplyToMac => {
            NSApplication::sharedApplication(mtm).replyToApplicationShouldTerminate(true);
        }
        Effect::InstallUpdate => updates::go_on(),
        Effect::ForgetUpdate => updates::forget(),
        Effect::BringForward { app } => {
            if !crate::debug::reads_actions() {
                front::bring_forward(app);
            }
        }
        Effect::ShowFront(host) => app::show_front(&host),
        Effect::ShowBlank { title } => app::show_blank(&title),
        Effect::ForgetHost(host) => views::forget(&host),
        Effect::TellWindow(host) => app::tell_window(host),
        Effect::TellPanels(host) => app::tell_panels(&host),
        Effect::OpenReport(report) => app::open_report(&report),
        Effect::ShowReport(report) => {
            views::show_report(&report);
        }
        Effect::CloseReport => app::close_report(),
        Effect::ShowMachines(machines) => crate::swift_ui::show_machines(&machines),
        Effect::Copy(text) => front::copy(&text),
        Effect::OpenPage(url) => front::open_url(url),
    }
}

/// Has the fields show what waits for that.
pub(crate) fn show_drafts(on: HostId) {
    let waiting = with(|app| app.waiting_drafts(&on));
    let shown = waiting.into_iter().filter_map(|(key, writing, goes_on)| {
        // The user has already changed it.
        let is_changed = is_queued(&on, |action| is_about(action, &key));
        let is_shown = !is_changed && views::show_draft(&on, &key.0, writing.clone(), goes_on);
        is_shown.then_some((key, writing))
    });
    let shown = shown.collect();
    tell(Event::DraftsShown { on, shown });
}

fn show_guard(on: HostId) {
    if let Some(state) = with(|app| app.guard_to_show(&on, Instant::now()))
        && views::show_guard(&on, &state)
    {
        tell(Event::GuardShown { on, state });
    }
}
