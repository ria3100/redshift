// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The commands of a project that the user runs in a session's folder: how one goes on and ends, how
//! it is stopped, and the port it gets.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Ports are given out in tens, so that a command can use the nine after its own, and below those
/// that macOS gives to connections.
const FIRST_PORT: u16 = 20_000;
const PORT_STEP: u16 = 10;
const PORT_SLOTS: u16 = 2900;
/// Slots tried for one that is free.
const PORT_TRIES: u16 = 200;

/// After SIGTERM and after SIGKILL.
const GRACE: Duration = Duration::from_secs(5);
const LAST_WAIT: Duration = Duration::from_secs(2);
/// What [`Stop`] takes at most.
pub const LONGEST_STOP: Duration = GRACE.saturating_add(LAST_WAIT);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// Goes on until the user stops it, like a server.
    Stays,
    /// Comes to a result, like tests.
    Ends,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation {
    pub id: String,
    pub name: String,
    /// For the user's login shell.
    pub command: String,
    pub kind: Kind,
}

/// The operations as the user left them in the editor: without blank ones, and each with a name. Fails
/// with the names of those that have no command.
pub fn tidy(operations: Vec<Operation>) -> Result<Vec<Operation>, Vec<String>> {
    let (complete, others): (Vec<_>, Vec<_>) = operations
        .into_iter()
        .partition(|operation| !operation.command.trim().is_empty());
    let mut unfinished: Vec<String> = others
        .into_iter()
        .map(|operation| operation.name.trim().to_owned())
        .collect();
    unfinished.retain(|name| !name.is_empty());
    if !unfinished.is_empty() {
        return Err(unfinished);
    }
    let complete = complete
        .into_iter()
        .map(|operation| {
            let command = operation.command.trim();
            let name = match operation.name.trim() {
                "" => command.lines().next().unwrap_or_default(),
                name => name,
            };
            Operation {
                name: name.to_owned(),
                command: command.to_owned(),
                ..operation
            }
        })
        .collect();
    Ok(complete)
}

/// How the shell of a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Signal(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed,
    /// By the user or the app.
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Runs,
    /// The shell has ended, and what it started goes on.
    Lingers,
    Stops,
    /// It was killed and still did not end.
    Stuck,
    Over,
}

/// How one run of a command goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Course {
    kind: Kind,
    exit: Option<Exit>,
    /// It was told to stop before the shell ended.
    interrupted: bool,
    /// It was told to stop after that.
    stopped_later: bool,
    phase: Phase,
}

impl Course {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            exit: None,
            interrupted: false,
            stopped_later: false,
            phase: Phase::Runs,
        }
    }

    pub fn stop(&mut self) {
        if self.phase != Phase::Over {
            self.interrupted |= self.exit.is_none();
            self.stopped_later |= self.exit.is_some();
            self.phase = Phase::Stops;
        }
    }

    pub fn shell_ended(&mut self, exit: Exit) {
        self.exit = Some(exit);
        if self.phase == Phase::Runs {
            self.phase = Phase::Lingers;
        }
    }

    pub fn all_ended(&mut self) {
        self.phase = Phase::Over;
    }

    pub fn gave_up(&mut self) {
        self.phase = Phase::Stuck;
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn exit(&self) -> Option<Exit> {
        self.exit
    }

    /// Something of it may still run.
    pub fn is_active(&self) -> bool {
        self.phase != Phase::Over
    }

    /// Telling it to stop makes a difference.
    pub fn can_stop(&self) -> bool {
        !matches!(self.phase, Phase::Stops | Phase::Over)
    }

    /// What came of it, as soon as that is known.
    pub fn outcome(&self) -> Option<Outcome> {
        let is_over = self.phase == Phase::Over;
        match self.exit {
            _ if self.interrupted => is_over.then_some(Outcome::Stopped),
            None => is_over.then_some(Outcome::Failed),
            // What was to go on has ended by itself, unless its shell only started it.
            Some(Exit::Code(0)) if self.kind == Kind::Stays => match self.phase {
                Phase::Over if self.stopped_later => Some(Outcome::Stopped),
                Phase::Over => Some(Outcome::Failed),
                _ => None,
            },
            Some(Exit::Code(0)) => Some(Outcome::Done),
            Some(_) => Some(Outcome::Failed),
        }
    }
}

/// What to do next to end processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Terminate,
    Kill,
    Wait,
    Ended,
    GiveUp,
}

/// Ends processes: they are asked to, and killed if they do not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stop {
    asked: bool,
    killed: bool,
}

impl Stop {
    /// `elapsed` is the time since the first step, and `runs` whether one of them does.
    pub fn next(&mut self, elapsed: Duration, runs: bool) -> Step {
        if !runs {
            Step::Ended
        } else if !std::mem::replace(&mut self.asked, true) {
            Step::Terminate
        } else if elapsed < GRACE {
            Step::Wait
        } else if !std::mem::replace(&mut self.killed, true) {
            Step::Kill
        } else if elapsed < GRACE + LAST_WAIT {
            Step::Wait
        } else {
            Step::GiveUp
        }
    }
}

/// The port for the commands of `session`: the one it had, or else one that goes by its ID. `taken`
/// are those of other sessions.
pub fn port_for(
    session: &str,
    before: Option<u16>,
    taken: &[u16],
    is_free: impl Fn(u16) -> bool,
) -> Option<u16> {
    let mark = session.bytes().fold(0x811C_9DC5_u32, |mark, byte| {
        (mark ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    let slot = u16::try_from(mark % u32::from(PORT_SLOTS)).unwrap_or_default();
    let others = (0..PORT_TRIES).map(|next| FIRST_PORT + (slot + next) % PORT_SLOTS * PORT_STEP);
    before
        .into_iter()
        .chain(others)
        .find(|port| !taken.contains(port) && is_free(*port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_ends_with_a_result() {
        let mut course = Course::new(Kind::Ends);
        assert_eq!((course.phase(), course.outcome()), (Phase::Runs, None));
        course.shell_ended(Exit::Code(1));
        assert_eq!(course.phase(), Phase::Lingers, "its children may go on");
        assert_eq!(course.outcome(), Some(Outcome::Failed), "known already");
        assert!(course.is_active());
        course.all_ended();
        assert!(!course.is_active());
        let mut course = Course::new(Kind::Ends);
        course.shell_ended(Exit::Code(0));
        course.all_ended();
        assert_eq!(course.outcome(), Some(Outcome::Done));
        let mut course = Course::new(Kind::Ends);
        course.shell_ended(Exit::Signal(9));
        assert_eq!(course.outcome(), Some(Outcome::Failed));
    }

    #[test]
    fn a_command_that_is_stopped_did_not_fail() {
        let mut course = Course::new(Kind::Ends);
        course.stop();
        course.shell_ended(Exit::Signal(15));
        assert_eq!((course.phase(), course.outcome()), (Phase::Stops, None));
        course.all_ended();
        assert_eq!(course.outcome(), Some(Outcome::Stopped));
        course.stop();
        assert_eq!(course.phase(), Phase::Over);
    }

    #[test]
    fn stopping_what_a_command_left_keeps_its_result() {
        let mut course = Course::new(Kind::Ends);
        course.shell_ended(Exit::Code(2));
        course.stop();
        course.gave_up();
        assert!(course.is_active(), "it may still run");
        assert_eq!(course.outcome(), Some(Outcome::Failed));
        course.stop();
        assert_eq!(course.phase(), Phase::Stops, "it can be tried again");
    }

    #[test]
    fn what_is_to_go_on_fails_when_it_ends_by_itself() {
        let mut course = Course::new(Kind::Stays);
        course.shell_ended(Exit::Code(0));
        assert_eq!(course.outcome(), None, "what it started goes on");
        let mut stopped = course;
        course.all_ended();
        assert_eq!(course.outcome(), Some(Outcome::Failed));
        stopped.stop();
        stopped.all_ended();
        assert_eq!(stopped.outcome(), Some(Outcome::Stopped));
    }

    #[test]
    fn processes_are_killed_only_if_they_do_not_end() {
        let mut stop = Stop::default();
        assert_eq!(stop.next(Duration::ZERO, true), Step::Terminate);
        assert_eq!(stop.next(GRACE / 2, true), Step::Wait);
        assert_eq!(stop.next(GRACE / 2, false), Step::Ended);
        assert_eq!(stop.next(GRACE, true), Step::Kill);
        assert_eq!(stop.next(GRACE, true), Step::Wait);
        assert_eq!(stop.next(GRACE + LAST_WAIT, true), Step::GiveUp);
        assert_eq!(Stop::default().next(Duration::ZERO, false), Step::Ended);
    }

    #[test]
    fn a_session_keeps_its_port() {
        let first = port_for("a", None, &[], |_| true).unwrap();
        assert_eq!(port_for("a", None, &[], |_| true), Some(first));
        assert_eq!(port_for("a", Some(30_000), &[], |_| true), Some(30_000));
        assert_ne!(port_for("b", None, &[], |_| true), Some(first));
        assert!((FIRST_PORT..49_152 - PORT_STEP).contains(&first));
    }

    #[test]
    fn a_port_that_others_have_is_left_to_them() {
        let first = port_for("a", None, &[], |_| true).unwrap();
        let next = port_for("a", Some(first), &[first], |_| true).unwrap();
        assert_ne!(next, first);
        assert_eq!(next % PORT_STEP, 0);
        assert_eq!(port_for("a", None, &[], |port| port != first), Some(next));
        assert_eq!(port_for("a", Some(first), &[], |_| false), None);
    }

    #[test]
    fn blank_operations_are_left_out_and_named_ones_need_a_command() {
        let operation = |name: &str, command: &str| Operation {
            id: "i".into(),
            name: name.into(),
            command: command.into(),
            kind: Kind::Ends,
        };
        let tidied = tidy(vec![
            operation(" ", "\n "),
            operation(" ", " make\nx "),
            operation(" Dev ", "npm run dev"),
        ])
        .unwrap();
        let found: Vec<_> = tidied.iter().map(|o| (&*o.name, &*o.command)).collect();
        assert_eq!(found, [("make", "make\nx"), ("Dev", "npm run dev")]);
        let named = tidy(vec![
            operation(" Test ", ""),
            operation("", ""),
            operation("Dev", "npm run dev"),
            operation("Lint", " \n"),
        ]);
        assert_eq!(named, Err(vec!["Test".to_owned(), "Lint".to_owned()]));
    }
}
