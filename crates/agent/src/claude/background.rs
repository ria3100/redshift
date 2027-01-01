// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What Claude Code goes on with after a turn. When a subagent that it left in the background ends,
//! it begins a turn by itself, unless a turn that runs takes that in.

use std::collections::HashSet;
use std::time::Duration;

use serde_json::Value;

use crate::Onward;

/// Has Claude Code say when nothing more comes ([`Background::heard_state`]).
pub(super) const TELLS_STATE: (&str, &str) = ("CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS", "1");

/// The kinds of work whose end is waited for. A command may be a server that never ends, and one
/// that watches cannot be told from it.
const WAITED: [&str; 2] = ["local_agent", "local_workflow"];

/// How long a turn that should come is waited for if Claude Code does not say when none does.
const PATIENCE: Duration = Duration::from_secs(10);

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a condition of its own"
)]
#[derive(Debug, Default)]
pub(super) struct Background {
    /// A turn runs, or a message for one was sent.
    turn: bool,
    /// A message was sent, and no turn has ended that was about it.
    asked: bool,
    /// The IDs of the work that is waited for.
    works: HashSet<String>,
    /// Those that the user stopped, as long as they are still listed.
    stopped: HashSet<String>,
    /// Anything runs, of whatever kind.
    any: bool,
    /// Another turn may come after this one.
    due: bool,
    /// It says when it is idle, so nothing has to be guessed.
    tells: bool,
    /// The last turn ended with something to come.
    left: bool,
    /// Counts the times that a turn was waited for.
    waits: u64,
}

impl Background {
    pub(super) fn onward(&self) -> Onward {
        if !self.works.is_empty() {
            Onward::Subagents
        } else if self.due {
            Onward::Turn
        } else {
            Onward::Nothing
        }
    }

    pub(super) fn runs_any(&self) -> bool {
        self.any
    }

    pub(super) fn has_turn(&self) -> bool {
        self.turn
    }

    /// A message was sent. In the middle of a turn it becomes part of that or gets one of its own.
    pub(super) fn prompted(&mut self) {
        if self.turn {
            self.expect();
        }
        self.turn = true;
        self.asked = true;
        self.left = false;
    }

    pub(super) fn turn_began(&mut self) {
        self.turn = true;
        if !self.tells {
            self.due = false;
        }
    }

    /// `by_itself` if the turn was not about a message.
    pub(super) fn turn_ended(&mut self, by_itself: bool) {
        self.turn = false;
        self.asked &= by_itself;
        if self.asked {
            self.expect();
        }
        self.left = self.onward() != Onward::Nothing;
    }

    /// The end of some work was taken in without a turn.
    pub(super) fn turn_skipped(&mut self) {
        self.turn = self.asked;
    }

    /// `tasks` is everything that runs in the background now.
    pub(super) fn listed(&mut self, tasks: &Value) {
        let tasks = tasks.as_array().map_or_default(Vec::as_slice);
        self.any = !tasks.is_empty();
        let mut works: HashSet<String> = tasks
            .iter()
            .filter(|task| WAITED.iter().any(|kind| task["task_type"] == *kind))
            .filter_map(|task| task["task_id"].as_str().map(str::to_owned))
            .collect();
        self.stopped.retain(|id| works.contains(id));
        works.retain(|id| !self.stopped.contains(id));
        if !self.works.is_subset(&works) {
            self.expect();
        }
        self.works = works;
    }

    pub(super) fn heard_state(&mut self, state: &Value) {
        self.tells = true;
        if state == "idle" {
            (self.turn, self.asked, self.due) = (false, false, false);
        }
    }

    /// The user stopped it, and all that is waited for with it.
    pub(super) fn interrupted(&mut self) {
        self.due = false;
        self.stopped.extend(self.works.drain());
    }

    pub(super) fn awaits(&self) -> Option<(u64, Duration)> {
        (self.due && !self.turn && !self.tells).then_some((self.waits, PATIENCE))
    }

    pub(super) fn give_up(&mut self, awaited: u64) {
        if self.awaits().is_some_and(|(waits, _)| waits == awaited) {
            (self.asked, self.due) = (false, false);
        }
    }

    /// Whether nothing comes any more after a turn that ended with something to come. Says so once.
    pub(super) fn has_settled(&mut self) -> bool {
        let settled = self.left && !self.turn && self.onward() == Onward::Nothing;
        self.left &= !settled;
        settled
    }

    fn expect(&mut self) {
        self.due = true;
        self.waits += 1;
    }
}
