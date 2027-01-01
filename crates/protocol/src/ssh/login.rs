// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user's login shell has for `ssh`: an app opened from the Finder gets only what the
//! system has. The shell runs what the user's profile says, which may never end.

use std::env::{var, var_os};
use std::ffi::OsString;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use redshift_core::log;
use redshift_os::local::{UnixStream, stdio};
use redshift_os::shell::{login_shell, with_usual_folders};

use super::{Failure, Line, Result, Running, Stop, opening};
use crate::opening::new_mark;
use crate::place;

const PATIENCE: Duration = Duration::from_secs(8);
const PATH: &str = "PATH";
/// Where the program is that keeps the user's keys for `ssh`.
const AGENT: &str = "SSH_AUTH_SOCK";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Login {
    path: String,
    agent: Option<OsString>,
}

impl Login {
    /// Asks the shell the first time. Who comes meanwhile waits for the same answer.
    pub(super) fn of_user() -> Self {
        static ASKED: OnceLock<Login> = OnceLock::new();
        let asked = ASKED.get_or_init(|| {
            ask(login_shell, PATIENCE).unwrap_or_else(|_| {
                log::could_not_for("ask the login shell about ssh", "it did not answer");
                Self::of_app()
            })
        });
        asked.clone()
    }

    pub(super) fn of_app() -> Self {
        Self {
            path: with_usual_folders(&var(PATH).unwrap_or_default(), &place::home()),
            agent: var_os(AGENT),
        }
    }

    pub(super) fn give_to(&self, command: &mut Command) {
        command.env(PATH, &self.path);
        if let Some(agent) = &self.agent {
            command.env(AGENT, agent);
        }
    }
}

/// `shell` makes the login shell with what it is to run.
fn ask(shell: impl FnOnce(&str) -> Command, patience: Duration) -> Result<Login> {
    let until = Instant::now() + patience;
    let (path, agent) = (new_mark(), new_mark());
    let mut shell = shell(&format!(
        "printf '%s %s\\n' {path} \"$PATH\" {agent} \"$SSH_AUTH_SOCK\""
    ));
    let (stream, output) = UnixStream::pair()?;
    shell.stdin(Stdio::null()).stdout(stdio(output));
    let _shell = Running::start(shell, &Stop::default())?;
    let said = |mark: &str| match opening(&stream, mark, until)? {
        Line::Said(said) => String::from_utf8(said).map_err(|_| Failure::NoLine),
        Line::Ended | Line::TooMuch => Err(Failure::NoLine),
        Line::Late => Err(Failure::Late),
    };
    let (path, agent) = (said(&path)?, said(&agent)?);
    if path.is_empty() {
        return Err(Failure::NoLine);
    }
    Ok(Login {
        path,
        // One that the shell does not name is still that of the system.
        agent: Some(agent.into())
            .filter(|agent: &OsString| !agent.is_empty())
            .or_else(|| var_os(AGENT)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(before: &str, command: &str) -> Command {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", &format!("{before}\n{command}")]);
        shell
    }

    #[test]
    fn what_the_profile_sets_is_used_and_what_it_says_is_not() {
        let profile = "echo hello; PATH=/a:/b SSH_AUTH_SOCK='/keys of/mine'";
        let login = ask(|command| shell(profile, command), PATIENCE).unwrap();
        assert_eq!(login.path, "/a:/b");
        assert_eq!(login.agent, Some("/keys of/mine".into()));
        let mut command = Command::new("/usr/bin/env");
        login.give_to(&mut command);
        let output = command.env_remove("HOME").output().unwrap();
        let output = String::from_utf8(output.stdout).unwrap();
        assert!(
            output.contains("PATH=/a:/b\n") && output.contains("SSH_AUTH_SOCK=/keys of/mine\n")
        );
    }

    #[test]
    fn a_shell_without_keys_leaves_those_of_the_system() {
        let login = ask(|command| shell("unset SSH_AUTH_SOCK", command), PATIENCE).unwrap();
        assert_eq!(login.agent, var_os(AGENT));
    }

    #[test]
    fn a_shell_that_does_not_end_is_ended() {
        let began = Instant::now();
        let patience = Duration::from_millis(300);
        let asked = ask(|command| shell("sleep 60", command), patience);
        assert!(matches!(asked, Err(Failure::Late)));
        assert!(began.elapsed() < Duration::from_secs(10));
        let ended = ask(|_| shell("exit 1", ""), PATIENCE);
        assert!(matches!(ended, Err(Failure::NoLine)));
    }
}
