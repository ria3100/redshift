// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tells the guard what the chat shows and the user does, and has Swift show what came of it.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use redshift_os::after;
use redshift_protocol::contract::{ApprovalKey, ComposePlace, GuardState, Writing};
use redshift_screen::guard::{Guard, Target};

use crate::swift_ui::defer_to_swift;
use crate::views;

thread_local! {
    static GUARD: RefCell<Guard> = RefCell::default();
    /// What the chat shows of it.
    static SHOWN: RefCell<Option<GuardState>> = const { RefCell::new(None) };
    static LOOKS: Cell<bool> = const { Cell::new(false) };
}

/// The chat shows the snapshot `json`. This and the functions up to [`look`] are only for what
/// [`defer_to_swift`] runs.
pub(crate) fn show(json: &str) {
    match serde_json::from_str(json) {
        Ok(chat) => GUARD.with_borrow_mut(|guard| guard.show(chat, Instant::now())),
        Err(error) => eprintln!("redshift: could not read what waits for the user: {error}"),
    }
    look();
}

/// The answers to an approval came into view or went out of it.
pub(crate) fn see(session: &str, approval: ApprovalKey, is_in_view: bool) {
    GUARD.with_borrow_mut(|guard| guard.see(session, approval, is_in_view, Instant::now()));
    look();
}

/// The user changed a field to this.
pub(crate) fn write(session: &str, writing: &Writing) {
    let now = Instant::now();
    let spot = |place| (session.to_owned(), place);
    GUARD.with_borrow_mut(|guard| match writing {
        Writing::Message { text, .. } => guard.write(spot(ComposePlace::Message), text, now),
        Writing::Comment { comment } => {
            let text = comment.as_ref().map_or("", |comment| &comment.text);
            guard.write(spot(ComposePlace::Comment), text, now);
        }
        Writing::Answers { answers, .. } => {
            let is_written = answers.iter().any(|answer| !answer.own.is_empty());
            guard.answer(session, is_written, now);
        }
        Writing::Again { .. } => {}
    });
    look();
}

/// The host changed a field to this.
pub(crate) fn came(session: &str, writing: &Writing) {
    if let Writing::Message { text, .. } = writing {
        GUARD.with_borrow_mut(|guard| guard.came(session, text, Instant::now()));
        look();
    } else {
        write(session, writing);
    }
}

/// The comment that the user wrote goes to the host.
pub(crate) fn add_comment(session: &str) {
    GUARD.with_borrow_mut(|guard| guard.add_comment(session, Instant::now()));
}

/// An input method began to compose a text there, or ended that.
pub(crate) fn compose(session: &str, place: ComposePlace, on: bool) {
    let spot = (session.to_owned(), place);
    GUARD.with_borrow_mut(|guard| guard.compose(spot, on, Instant::now()));
    look();
}

/// Has the chat show what is so now, and looks again when that changes.
pub(crate) fn look() {
    let now = Instant::now();
    let (state, next) = GUARD.with_borrow(|guard| (guard.state(now), guard.next_change(now)));
    if SHOWN.with_borrow(|shown| shown.as_ref() != Some(&state)) && views::show_guard(&state) {
        SHOWN.set(Some(state));
    }
    if let Some(next) = next
        && !LOOKS.replace(true)
    {
        after(next.duration_since(now).as_secs_f64(), || {
            defer_to_swift(|| {
                LOOKS.set(false);
                look();
            });
        });
    }
}

/// The approval that a menu answers which opens now.
pub(crate) fn target() -> Option<Target> {
    GUARD.with_borrow(|guard| guard.oldest_answerable(Instant::now()))
}

/// Whether an approval or a question waits in the selected session.
pub(crate) fn has_waiting() -> bool {
    GUARD.with_borrow(Guard::has_waiting)
}

/// What the chat was given, for a check without the window.
pub(crate) fn debug() -> String {
    SHOWN.with_borrow(|shown| serde_json::to_string(shown).unwrap_or_default())
}
