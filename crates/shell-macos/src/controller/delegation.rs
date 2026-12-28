// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user, a watch or a schedule asked for goes on across turns of the session's agent while
//! workers are at it. What follows from its end, such as the next message of the queue, waits for
//! that.

use redshift_core::delegation::{Doing, Next, reports};
use redshift_core::errand;
use redshift_core::workspace::Outcome;

use super::{Live, State, go_on_soon, now};

/// The last turn of a request that may go on.
pub(super) struct Ended {
    /// Its position in the conversation.
    pub(super) turn: usize,
    /// `None` if the user stopped it.
    pub(super) outcome: Option<Outcome>,
}

impl Live {
    fn doing(&self) -> Doing {
        let timeline = &self.exchange.timeline;
        let works = |errand: &&errand::Errand| {
            errand.worker.is_some() && errand.state == errand::State::Running
        };
        Doing {
            turn: self.working_since.is_some(),
            workers: timeline.errands().filter(works).count(),
            reports: reports(timeline.items()).count(),
        }
    }
}

impl State {
    /// Goes on with the request after a turn or a worker of it ended.
    pub(super) fn settle_request(&mut self, session: &str) {
        let Some(live) = self.lives.get(session) else {
            return;
        };
        match live.request.next(live.doing()) {
            Next::Over => self.end_request(session),
            Next::Waits | Next::Report | Next::Asks => {}
        }
    }

    fn end_request(&mut self, session: &str) {
        let Some(live) = self.lives.get_mut(session) else {
            return;
        };
        let began = live.began.take();
        let before = live.before.take();
        let Some(Ended { turn, outcome }) = live.ended.take() else {
            return;
        };
        match before.and_then(|before| live.errands.hold_turn(turn, before)) {
            Some(before) => self.capture(session, turn, before),
            None => go_on_soon(session),
        }
        self.settle_limit(session, outcome);
        self.end_run(session, outcome, began.unwrap_or_else(now));
        let is_told = self.end_watch_turn(session, outcome);
        let seen = self.sees(session);
        if let Some(entry) = self.workspace.session_mut(session)
            && !is_told
            && let Some(alert) = entry.end_turn(outcome, seen)
        {
            self.notify(session, alert);
        }
    }
}
