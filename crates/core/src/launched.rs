// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Agent processes that the app started, and whether one that is found later is the same.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Takes over the processes whose parent has ended.
const LAUNCHD: u32 = 1;

/// A process of an agent as it is saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launched {
    pub session: String,
    pub pid: i32,
    #[serde(flatten)]
    pub identity: Identity,
}

/// What stays the same while a process lives, and differs for the next one with its ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// Microseconds since 1970.
    pub started: u64,
    pub program: PathBuf,
}

/// What the system says of a process ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// No process of this user has it.
    Nothing,
    Unreadable,
    Process {
        started: u64,
        program: Option<PathBuf>,
        parent: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Gone,
    /// The process that was saved, and the app that started it has ended.
    Left,
    /// It may be the one that was saved, or an app that still runs has it.
    Unclear,
}

impl Launched {
    pub fn judge(&self, found: &Found) -> Verdict {
        match found {
            Found::Nothing => Verdict::Gone,
            Found::Process { started, .. } if *started != self.identity.started => Verdict::Gone,
            Found::Process {
                program: Some(program),
                parent: LAUNCHD,
                ..
            } if *program == self.identity.program => Verdict::Left,
            Found::Process { .. } | Found::Unreadable => Verdict::Unclear,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> Launched {
        Launched {
            session: "s".into(),
            pid: 7,
            identity: Identity {
                started: 1000,
                program: "/bin/claude".into(),
            },
        }
    }

    fn found(started: u64, program: Option<&str>, parent: u32) -> Found {
        Found::Process {
            started,
            program: program.map(PathBuf::from),
            parent,
        }
    }

    #[test]
    fn only_the_very_process_whose_app_has_ended_is_left() {
        let judge = |found: Found| saved().judge(&found);
        let claude = Some("/bin/claude");
        assert_eq!(judge(found(1000, claude, 1)), Verdict::Left);
        assert_eq!(judge(Found::Nothing), Verdict::Gone);
        assert_eq!(
            judge(found(1001, claude, 1)),
            Verdict::Gone,
            "ID used again"
        );
    }

    #[test]
    fn what_does_not_fit_or_cannot_be_read_is_unclear() {
        let judge = |found: Found| saved().judge(&found);
        let claude = Some("/bin/claude");
        assert_eq!(
            judge(found(1000, claude, 50)),
            Verdict::Unclear,
            "has an app"
        );
        assert_eq!(judge(found(1000, Some("/bin/x"), 1)), Verdict::Unclear);
        assert_eq!(judge(found(1000, None, 1)), Verdict::Unclear);
        assert_eq!(judge(Found::Unreadable), Verdict::Unclear);
    }
}
