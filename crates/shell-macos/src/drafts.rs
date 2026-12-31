// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tells the host what the user is writing, and has Swift show what came of it.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use redshift_os::after;
use redshift_protocol::contract::{Action, Field, Writing};
use redshift_protocol::message::Revision;
use redshift_screen::drafts::{Came, Drafts, PAUSE};

use crate::swift_ui::{defer_to_swift, is_queued};
use crate::{guard, link, views};

thread_local! {
    static DRAFTS: RefCell<Drafts> = RefCell::default();
    static LOOKS: Cell<bool> = const { Cell::new(false) };
}

fn with<R>(f: impl FnOnce(&mut Drafts) -> R) -> R {
    DRAFTS.with_borrow_mut(f)
}

/// The user changed something that they are writing.
pub(crate) fn write(session: &str, writing: Writing) {
    guard::write(session, &writing);
    with(|drafts| drafts.write(session, writing));
    look_soon();
}

fn look_soon() {
    if !with(|drafts| drafts.has_more()) || LOOKS.replace(true) {
        return;
    }
    after(PAUSE.as_secs_f64(), || {
        // In order with what the user does.
        defer_to_swift(|| {
            LOOKS.set(false);
            tell(false);
            show();
            look_soon();
        });
    });
}

/// Tells the host of all that changed.
pub(crate) fn tell_all() {
    tell(true);
}

fn tell(all: bool) {
    if link::is_welcome() {
        for message in with(|drafts| drafts.news(Instant::now(), all)) {
            link::send(message);
        }
    }
}

/// For an action that sends what the user wrote. It is given back if it does not arrive.
pub(crate) fn send(action: &Action) -> Option<Revision> {
    let sent = with(|drafts| drafts.send(action, Instant::now()));
    if let Some((session, Field::Comment)) = action.sends() {
        guard::add_comment(&session);
    }
    if let Some((session, Field::Message)) = action.sends() {
        let nothing = Writing::Message {
            text: String::new(),
            mentions: Vec::new(),
        };
        guard::write(&session, &nothing);
    }
    sent
}

pub(crate) fn kept(id: &str) {
    with(|drafts| drafts.kept(id));
}

pub(crate) fn came(session: &str, came: Came, heard: Option<&str>) {
    with(|drafts| drafts.came(session, came, heard));
    show();
    look_soon();
}

/// Has the screen show what waits for that. Only for what [`defer_to_swift`] runs.
pub(crate) fn show() {
    for (key, writing, goes_on) in with(|drafts| drafts.waiting()) {
        let is_same = |action: &Action| match action {
            Action::Write { session, writing } => (session, &writing.field()) == (&key.0, &key.1),
            other => other.sends().as_ref() == Some(&key),
        };
        // The user has already changed it.
        if !is_queued(is_same) && views::show_draft(&key.0, writing.clone(), goes_on) {
            guard::came(&key.0, &writing);
            with(|drafts| drafts.shown(&key));
        }
    }
}

/// A host lets this app in.
pub(crate) fn welcomed() {
    for message in with(|drafts| drafts.again(Instant::now())) {
        link::send(message);
    }
    look_soon();
}

/// What the screen has, for a check without the window.
pub(crate) fn debug() -> String {
    with(|drafts| drafts.debug())
}
