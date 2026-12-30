// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The PATH of the user's login shell: an app opened from the Finder gets only the system's. The
//! shell runs what the user's profile says, which may never end.

use std::env::{join_paths, split_paths};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::check;
use crate::macos::SHELL;
use crate::work::spawn;

/// How long callers wait, counted from when the shell was started.
const PATIENCE: Duration = Duration::from_secs(8);
/// The shell is ended after this time. Until then its answer still counts for later callers.
const LIMIT: Duration = Duration::from_secs(60);

struct Asked {
    began: Instant,
    ended: bool,
    path: Option<String>,
}

static ASKED: Mutex<Option<Asked>> = Mutex::new(None);
static ENDED: Condvar = Condvar::new();

fn asked() -> MutexGuard<'static, Option<Asked>> {
    ASKED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits for the shell the first time, but not for long. Without an answer it is the app's own PATH
/// with the folders that programs are usually installed in.
pub(crate) fn login_path() -> String {
    let mut state = asked();
    let began = state
        .get_or_insert_with(|| {
            spawn(|| {
                let path = ask();
                if let Some(asked) = &mut *asked() {
                    asked.ended = true;
                    asked.path = path;
                }
                ENDED.notify_all();
            });
            Asked {
                began: Instant::now(),
                ended: false,
                path: None,
            }
        })
        .began;
    let left = PATIENCE.saturating_sub(began.elapsed());
    let waits = |state: &mut Option<Asked>| state.as_ref().is_some_and(|asked| !asked.ended);
    let (state, _) = ENDED
        .wait_timeout_while(state, left, waits)
        .unwrap_or_else(PoisonError::into_inner);
    let path = state.as_ref().and_then(|asked| asked.path.clone());
    path.unwrap_or_else(|| {
        let own = std::env::var("PATH").unwrap_or_default();
        fallback(&own, &crate::profile::home())
    })
}

fn ask() -> Option<String> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| SHELL.into());
    let mut command = Command::new(shell);
    command.args(["-l", "-c", "printf %s \"$PATH\""]);
    let answered = check::answer(command, LIMIT);
    if answered.is_none() {
        eprintln!("redshift: the login shell did not tell its PATH");
    }
    let path = answered?.said.trim().to_owned();
    (!path.is_empty()).then_some(path)
}

fn fallback(own: &str, home: &std::path::Path) -> String {
    let mut folders: Vec<PathBuf> = split_paths(own).filter(|dir| dir.is_absolute()).collect();
    let usual = [
        home.join(".local/bin"),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        "/usr/bin".into(),
        "/bin".into(),
        "/usr/sbin".into(),
        "/sbin".into(),
    ];
    for folder in usual {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    join_paths(folders)
        .ok()
        .and_then(|path| path.into_string().ok())
        .unwrap_or_else(|| own.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_the_shell_the_usual_folders_are_searched() {
        assert_eq!(
            fallback("/usr/bin:/bin:/opt/homebrew/bin:odd", "/home".as_ref()),
            "/usr/bin:/bin:/opt/homebrew/bin:/home/.local/bin:/usr/local/bin:/usr/sbin:/sbin"
        );
    }

    #[test]
    fn a_shell_that_does_not_end_is_ended() {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "sleep 30"]);
        let began = Instant::now();
        assert_eq!(check::answer(shell, Duration::from_millis(100)), None);
        assert!(began.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn what_the_profile_leaves_running_does_not_hold_it_up() {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "sleep 5 & printf /a:/b"]);
        let answered = check::answer(shell, LIMIT).unwrap();
        assert_eq!(answered.said, "/a:/b");
    }
}
