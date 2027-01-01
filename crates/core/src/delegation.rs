// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A session's agent can leave work to workers: agents that it gives errands to and that go on by
//! themselves. What the user asked for goes on across turns then, until all workers are done and the
//! agent has heard of it. [`Request`] decides what comes next, without doing any of it.

use serde::{Deserialize, Serialize};

use crate::errand::{Errand, State};
use crate::timeline::{Item, errands};

/// Workers that a session can have at work at the same time.
pub const MOST_WORKERS: usize = 1;
/// Turns that the app begins to pass on reports before the user has to say that it goes on.
pub const MOST_TURNS: usize = 20;

/// Whether a session's agent leaves work to workers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Delegation {
    #[default]
    Off,
    /// The agent decides that for each request.
    Auto,
    /// The agent edits nothing itself.
    Always,
}

const ROLE: &str = "`start_worker` has a worker, another agent, do work in this folder. It and \
     `tell_worker` return at once: then end your turn with a short word to the user. When the worker \
     is done, the app begins your next turn with its report. Do not wait for it, and do not look for \
     it in the meantime. It knows nothing of this conversation, so tell it all it has to know. When \
     it reports, look at the changes yourself. Have what is wrong or missing done with \
     `tell_worker`, which goes on in the worker's conversation, and then report to the user. Workers \
     commit and push nothing; do that yourself when the user asks for it.\n\n\
     The user knows them as \"Worker\". Write it that way to the user, in every language. When the \
     user wants something from a Worker, use these tools.";

const ALWAYS: &str = "In this session you plan, divide the work, check what comes of it and report \
     to the user. You change no files, not even for a small fix, and not with a command either, such \
     as one that redirects its output or a script that writes. Workers make all changes. Questions, \
     research and plans need no worker.";

const AUTO: &str = "Decide for each request of the user whether you do it yourself or leave it to a \
     worker.\n\
     - Yourself: questions, research, finding a cause, a fix in a few places.\n\
     - A worker: an implementation across several parts, work with many steps, a change that someone \
     other than its writer should check.\n\
     In doubt do it yourself. What the user says about it comes first. Once a worker has begun, it \
     makes all changes for that request, corrections as well: until the user's next message you edit \
     no file, and change none with a command either.";

/// Told to an agent that tries to edit a file which is a worker's to change.
pub const REFUSED: &str = "A worker makes the changes for this request, so you cannot edit files. \
     Tell the worker what to change with `tell_worker`, or start one with `start_worker` if there \
     is none.";

/// Told to an agent whose session should have workers, when the app cannot have them.
pub const UNAVAILABLE: &str = "There are no workers in this session for now, whatever else you are \
     told of them. Do all work yourself, and edit files yourself.";

/// Goes with the user's message after which the agent can edit files again.
pub const EDITS_AGAIN: &str = "You can edit files again. Decide anew for the message below whether \
     you do it yourself or leave it to a worker.";

impl Delegation {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde calls it with a reference"
    )]
    pub(crate) fn is_off(&self) -> bool {
        *self == Self::Off
    }

    /// What the agent is told of it besides its instructions.
    pub fn rules(self) -> Option<String> {
        let rules = match self {
            Self::Off => return None,
            Self::Auto => AUTO,
            Self::Always => ALWAYS,
        };
        Some(format!("# Workers\n\n{rules}\n\n{ROLE}"))
    }

    /// Goes with the first message after the user changed it. An agent can keep the instructions that
    /// its conversation began with.
    pub fn news(self) -> String {
        let now = self.rules().unwrap_or_else(|| {
            "You have no workers any more. Do all work yourself, and edit files again.".to_owned()
        });
        format!(
            "The user has changed whether you leave work to workers. This takes the place of all \
             that you were told of workers before.\n\n{now}"
        )
    }
}

/// Who edits files for a request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Hands {
    #[default]
    Agent,
    /// Workers will, though none has begun.
    Workers,
    Begun,
}

/// What goes on for something that the user, a watch or a schedule asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Request {
    /// Turns that the app began to pass on reports.
    turns: usize,
    hands: Hands,
    /// The user stopped a worker, so the agent gives out no more work.
    barred: bool,
    /// Nothing begins by itself any more: the user stopped it, or a turn failed.
    halted: bool,
}

/// What of a session goes on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Doing {
    /// The agent has a turn.
    pub turn: bool,
    pub workers: usize,
    /// Reports that the agent has to hear.
    pub reports: usize,
    /// The agent goes on by itself: subagents of its own work, or a turn is about to begin.
    pub onward: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// The agent, a subagent or a worker goes on.
    Waits,
    /// The agent gets the reports in a turn that the app begins.
    Report,
    /// The user has to say that it goes on.
    Asks,
    Over,
}

impl Request {
    /// Something new is asked for. Returns whether the agent can edit files again, which it could
    /// not before.
    pub fn renew(&mut self, delegation: Delegation, doing: Doing) -> bool {
        let before = std::mem::take(self);
        self.hands = match delegation {
            // Both would work in the same folder.
            _ if doing.workers > 0 => Hands::Begun,
            Delegation::Off | Delegation::Auto => Hands::Agent,
            Delegation::Always => Hands::Workers,
        };
        before.refuses_edits() && !self.refuses_edits()
    }

    /// A worker begins to work for it.
    pub fn delegate(&mut self) {
        self.hands = Hands::Begun;
    }

    pub fn refuses_edits(&self) -> bool {
        self.hands != Hands::Agent
    }

    /// Its changes cannot be told apart by turns.
    pub fn is_delegated(&self) -> bool {
        self.hands == Hands::Begun
    }

    /// The user stopped a worker and nothing else. The agent hears of it.
    pub fn bar(&mut self) {
        self.barred = true;
    }

    pub fn is_barred(&self) -> bool {
        self.barred
    }

    /// The user stopped everything, or the agent's turn failed. Reports go with the next message.
    pub fn halt(&mut self) {
        self.halted = true;
    }

    /// It goes on after a usage limit.
    pub fn resume(&mut self) {
        self.halted = false;
    }

    /// The user lets it go on after [`Next::Asks`].
    pub fn go_on(&mut self) {
        self.turns = 0;
    }

    /// The app begins a turn with reports.
    pub fn begin_turn(&mut self) {
        self.turns += 1;
    }

    pub fn next(&self, doing: Doing) -> Next {
        let reports = doing.reports > 0 && !self.halted;
        match () {
            () if doing.turn => Next::Waits,
            () if reports && self.turns < MOST_TURNS => Next::Report,
            () if doing.workers > 0 || doing.onward => Next::Waits,
            () if reports => Next::Asks,
            () => Next::Over,
        }
    }
}

/// The errands of workers that the agent hears of in a turn of its own.
pub fn reports(items: &[Item]) -> impl Iterator<Item = &Errand> {
    errands(items).filter(|errand| {
        errand.worker.is_some()
            && errand.is_owed
            // One at the limit goes on after it, or is told with the user's next message.
            && !matches!(errand.state, State::Running | State::Limited)
    })
}

/// The errand of a worker that reached the usage limit and can go on after it.
pub fn limited(items: &[Item]) -> Option<&Errand> {
    errands(items)
        .rev()
        .find(|errand| errand.worker.is_some() && errand.is_owed && errand.state == State::Limited)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TURN: Doing = Doing {
        turn: true,
        workers: 0,
        reports: 0,
        onward: false,
    };
    const WORKER: Doing = Doing {
        turn: false,
        workers: 1,
        reports: 0,
        onward: false,
    };
    const REPORT: Doing = Doing {
        turn: false,
        workers: 0,
        reports: 1,
        onward: false,
    };

    #[test]
    fn a_request_is_over_when_the_agent_has_heard_all_reports() {
        let mut request = Request::default();
        assert_eq!(request.next(TURN), Next::Waits);
        request.delegate();
        assert_eq!(request.next(WORKER), Next::Waits, "the turn ended before");
        let during = Doing {
            turn: true,
            ..REPORT
        };
        assert_eq!(request.next(during), Next::Waits, "after the turn");
        assert_eq!(request.next(REPORT), Next::Report);
        request.begin_turn();
        assert_eq!(request.next(Doing::default()), Next::Over);
    }

    #[test]
    fn a_request_waits_for_what_the_agent_goes_on_with() {
        let onward = |doing| Doing {
            onward: true,
            ..doing
        };
        let mut request = Request::default();
        assert_eq!(request.next(onward(Doing::default())), Next::Waits);
        assert_eq!(request.next(onward(REPORT)), Next::Report);
        request.halt();
        assert_eq!(request.next(onward(REPORT)), Next::Waits);
        assert_eq!(request.next(Doing::default()), Next::Over);
    }

    #[test]
    fn reports_wait_for_the_user_after_many_turns() {
        let mut request = Request::default();
        for _ in 0..MOST_TURNS {
            assert_eq!(request.next(REPORT), Next::Report);
            request.begin_turn();
        }
        assert_eq!(request.next(REPORT), Next::Asks);
        request.go_on();
        assert_eq!(request.next(REPORT), Next::Report);
    }

    #[test]
    fn nothing_begins_by_itself_after_a_stop() {
        let mut request = Request::default();
        request.halt();
        assert_eq!(request.next(REPORT), Next::Over);
        assert_eq!(request.next(WORKER), Next::Waits);
        request.resume();
        assert_eq!(request.next(REPORT), Next::Report);
        request.halt();
        request.renew(Delegation::Auto, Doing::default());
        assert_eq!(request.next(REPORT), Next::Report);
    }

    #[test]
    fn edits_are_refused_from_the_first_worker_to_the_next_message() {
        let mut request = Request::default();
        let renew = |request: &mut Request, doing| {
            let again = request.renew(Delegation::Auto, doing);
            (request.refuses_edits(), again)
        };
        assert_eq!(renew(&mut request, Doing::default()), (false, false));
        request.delegate();
        assert!(request.refuses_edits() && request.is_delegated());
        assert_eq!(renew(&mut request, WORKER), (true, false), "it still works");
        assert_eq!(renew(&mut request, Doing::default()), (false, true));
        assert!(!request.is_delegated());
        request.renew(Delegation::Always, Doing::default());
        assert!(request.refuses_edits());
        assert!(request.renew(Delegation::Off, Doing::default()));
    }

    #[test]
    fn a_stopped_worker_bars_others_until_the_next_message() {
        let mut request = Request::default();
        request.delegate();
        request.bar();
        assert_eq!(request.next(REPORT), Next::Report, "the agent hears of it");
        assert!(request.is_barred());
        request.renew(Delegation::Auto, Doing::default());
        assert!(!request.is_barred());
    }

    #[test]
    fn only_sessions_that_delegate_hear_of_workers() {
        assert_eq!(Delegation::default().rules(), None);
        let rules = [Delegation::Auto, Delegation::Always].map(|which| which.rules().unwrap());
        assert_ne!(rules[0], rules[1]);
        assert!(rules.iter().all(|rules| rules.contains("`tell_worker`")));
        assert!(Delegation::Auto.news().ends_with(&rules[0]));
        assert!(!Delegation::Off.news().contains("start_worker"));
    }
}
