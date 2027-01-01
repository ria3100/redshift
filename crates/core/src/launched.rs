// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Processes that the app started, agents and the commands of operations, and whether one that is
//! found later is the same.

use std::path::PathBuf;

use redshift_os::process::Started;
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
    pub started: Started,
    /// `None` if its file was gone.
    pub program: Option<PathBuf>,
}

/// A process as it is saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub pid: i32,
    #[serde(flatten)]
    pub identity: Identity,
}

/// One time that the user logged in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// Other at each start of the Mac.
    pub boot: String,
    /// Other for each login since then. `None` if whoever noted it may be in another one.
    pub session: Option<i32>,
}

/// The keeper as macOS is to start it at login. It is kept as long as the user wants that.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keeper {
    /// `None` until it was seen to run, or the user has to allow it.
    pub registered: Option<Registered>,
    /// It was seen to run since it was registered for that app.
    #[serde(default)]
    pub has_run: bool,
    /// Which attempt to register it is the last.
    #[serde(default)]
    pub attempt: Option<String>,
}

/// The app that a keeper was registered for. macOS does not start it for another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registered {
    /// The hash that its signature has.
    pub code: String,
    pub program: PathBuf,
}

/// The processes of an operation, or of a shell that the user types into, as they are saved. The shell
/// leads a process group, which goes on without it as long as anything it started does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchedGroup {
    pub session: String,
    /// What the user calls the operation.
    pub name: String,
    pub app: Known,
    /// The ID of the shell's process, and of the group.
    pub group: i32,
    /// The shell, and what was below it when this was saved.
    pub members: Vec<Known>,
    /// The user types into it. Such a shell only ends when its terminal is gone, and what it runs has
    /// groups of its own.
    #[serde(default)]
    pub in_terminal: bool,
}

/// What the system says of a saved group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundGroup {
    pub app: Found,
    /// In the order they were saved.
    pub members: Vec<Found>,
    /// There are processes with the group's ID.
    pub is_there: bool,
}

/// What the system says of a process ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// No process of this user has it.
    Nothing,
    Unreadable,
    Process {
        started: Started,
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
                program,
                parent: LAUNCHD,
                ..
            } if *program == self.identity.program => Verdict::Left,
            Found::Process { .. } | Found::Unreadable => Verdict::Unclear,
        }
    }
}

impl LaunchedGroup {
    pub fn judge(&self, found: &FoundGroup) -> Verdict {
        let is_same = |known: &Known, found: &Found| matches!(found, Found::Process { started, .. } if *started == known.identity.started);
        if is_same(&self.app, &found.app) || found.app == Found::Unreadable {
            // Another launch with the same data still has it.
            return if found.is_there {
                Verdict::Unclear
            } else {
                Verdict::Gone
            };
        }
        let members = || self.members.iter().zip(&found.members);
        if members().any(|(known, found)| known.is(found)) {
            return Verdict::Left;
        }
        // One that runs another program by now.
        if members().any(|(known, found)| is_same(known, found) || *found == Found::Unreadable) {
            return Verdict::Unclear;
        }
        let has_new_leader = members().any(|(known, found)| {
            known.pid == self.group && matches!(found, Found::Process { .. })
        });
        // An ID is not given to a new process as long as a group has it.
        if found.is_there && !has_new_leader {
            Verdict::Unclear
        } else {
            Verdict::Gone
        }
    }
}

impl Known {
    /// Whether it is the very process that was saved.
    pub fn is(&self, found: &Found) -> bool {
        matches!(
            found,
            Found::Process { started, program, .. }
                if *started == self.identity.started && *program == self.identity.program
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(number: u64) -> Started {
        serde_json::from_value(number.into()).unwrap()
    }

    #[test]
    fn what_was_saved_with_a_number_is_read_and_saved_the_same() {
        let text = r#"{"session":"s","pid":7,"started":1767225600123456,"program":"/bin/claude"}"#;
        let saved: Launched = serde_json::from_str(text).unwrap();
        assert_eq!(saved.identity.started, start(1_767_225_600_123_456));
        assert_eq!(serde_json::to_string(&saved).unwrap(), text);
    }

    fn group(app: Found, members: Vec<Found>, is_there: bool) -> Verdict {
        let known = |pid, started, program: &str| Known {
            pid,
            identity: Identity {
                started: start(started),
                program: Some(program.into()),
            },
        };
        let saved = LaunchedGroup {
            session: "s".into(),
            name: "Dev".into(),
            app: known(5, 500, "/bin/app"),
            group: 7,
            members: vec![known(7, 1000, "/bin/zsh"), known(8, 1001, "/bin/node")],
            in_terminal: false,
        };
        saved.judge(&FoundGroup {
            app,
            members,
            is_there,
        })
    }

    #[test]
    fn a_group_is_left_as_long_as_one_of_it_is() {
        let shell = || found(1000, Some("/bin/zsh"), 1);
        let child = || found(1001, Some("/bin/node"), 1);
        let gone = || Found::Nothing;
        assert_eq!(group(gone(), vec![shell(), child()], true), Verdict::Left);
        let orphan = group(gone(), vec![gone(), child()], true);
        assert_eq!(orphan, Verdict::Left, "the shell has ended");
        let other_app = found(501, Some("/bin/app"), 1);
        assert_eq!(group(other_app, vec![shell(), gone()], true), Verdict::Left);
        assert_eq!(group(gone(), vec![gone(), gone()], false), Verdict::Gone);
    }

    #[test]
    fn a_group_that_is_not_known_for_sure_is_unclear() {
        let gone = || Found::Nothing;
        let app = found(500, Some("/bin/app"), 1);
        let shell = found(1000, Some("/bin/zsh"), 5);
        let has_app = group(app, vec![shell, gone()], true);
        assert_eq!(has_app, Verdict::Unclear, "its app runs");
        let nobody = group(gone(), vec![gone(), gone()], true);
        assert_eq!(
            nobody,
            Verdict::Unclear,
            "only processes that were not saved"
        );
        let other = found(1000, Some("/bin/x"), 1);
        assert_eq!(group(gone(), vec![other, gone()], true), Verdict::Unclear);
        let hidden = group(gone(), vec![gone(), Found::Unreadable], false);
        assert_eq!(hidden, Verdict::Unclear);
    }

    #[test]
    fn a_process_without_its_file_is_known_by_its_start() {
        let known = Known {
            pid: 7,
            identity: Identity {
                started: start(1000),
                program: None,
            },
        };
        assert!(known.is(&found(1000, None, 1)));
        assert!(!known.is(&found(1001, None, 1)), "a later one");
        assert!(!known.is(&found(1000, Some("/bin/x"), 1)), "another one");
    }

    #[test]
    fn a_group_with_an_id_that_was_used_again_is_gone() {
        let next = found(2000, Some("/bin/zsh"), 1);
        let verdict = group(Found::Nothing, vec![next, Found::Nothing], true);
        assert_eq!(verdict, Verdict::Gone);
    }

    fn saved() -> Launched {
        Launched {
            session: "s".into(),
            pid: 7,
            identity: Identity {
                started: start(1000),
                program: Some("/bin/claude".into()),
            },
        }
    }

    fn found(started: u64, program: Option<&str>, parent: u32) -> Found {
        Found::Process {
            started: start(started),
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
