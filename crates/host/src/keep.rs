// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The keeper: a small process that starts a host whenever there is none, unless the user stopped
//! it. The host is apart from it, so its work goes on when the keeper ends.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io::{Read as _, Result};
use std::path::Path;
use std::time::{Duration, Instant};

use redshift_core::launched::Registered;
use redshift_core::store::Store;
use redshift_os::process::own_program;
use redshift_protocol::arguments::KEPT_ARGUMENT;
use redshift_protocol::marks::{rest, update};
use redshift_protocol::{place, reach};

use crate::admit::Lock;
use crate::registration;

/// A keeper has its lock for as long as it runs, and says there which app it is of.
const RUNNING: &str = "keeper.lock";
/// Between looks whether the host is still to be left alone. A mark of a command is claimed as soon.
const REST_POLL: Duration = Duration::from_secs(3);
/// A host that is gone sooner did not do its work.
const STEADY: Duration = Duration::from_secs(10);
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);

/// What this program does as the keeper. Returns once its app is gone. `arguments` go to the hosts.
///
/// # Errors
///
/// There is no place for the lock, or no host can be started.
pub fn run(arguments: impl IntoIterator<Item = OsString>) -> Result<()> {
    let data = place::data();
    let store = place::store();
    let program = own_program()?;
    tell_that_it_runs(&data);
    let mut given = vec![OsString::from(KEPT_ARGUMENT)];
    given.extend(arguments);
    // Whoever has the lock now takes the mark away, or makes a new one.
    if let Some(_lock) = Lock::try_take(&data)? {
        rest::drop_unclaimed(&store);
    }
    let mut failures = 0;
    loop {
        let lock = Lock::wait(&data)?;
        // The program can be gone for a moment then.
        if update::is_on(&data) {
            drop(lock);
            std::thread::sleep(REST_POLL);
            continue;
        }
        if !program.exists() {
            return Ok(());
        }
        rest::claim(&store);
        drop(lock);
        if rest::is_on(&store) {
            while rest::is_on(&store) && !rest::is_unclaimed(&store) {
                std::thread::sleep(REST_POLL);
            }
            continue;
        }
        let start = Instant::now();
        // Without another host it has the lock until it ends. Else it ends soon, and the lock tells
        // when the other does.
        reach::launch(given.clone())?.wait()?;
        if start.elapsed() < STEADY {
            nap(&store, pause(failures));
            failures += 1;
        } else {
            failures = 0;
        }
    }
}

/// Apart from the rest, as the keeper before may still be about to end.
fn tell_that_it_runs(data: &Path) {
    let data = data.to_owned();
    let told = std::thread::Builder::new()
        .name("running".into())
        .spawn(move || {
            let told = registration::own_app().and_then(|own| {
                let own = serde_json::to_vec(&own).map_err(|error| error.to_string())?;
                let lock = Lock::wait_for(&data, RUNNING).map_err(|error| error.to_string())?;
                lock.write(&own).map_err(|error| error.to_string())?;
                Ok(lock)
            });
            match told {
                // The lock is to last as long as the process.
                Ok(lock) => std::mem::forget(lock),
                Err(error) => eprintln!("redshift: the keeper cannot tell that it runs: {error}"),
            }
        });
    if let Err(error) = told {
        eprintln!("redshift: the keeper cannot tell that it runs: {error}");
    }
}

/// The app of the keeper that runs for `data`.
pub(crate) fn running(data: &Path) -> Option<Registered> {
    let mut file = File::open(data.join(RUNNING)).ok()?;
    // Shared, so that two who look do not take each other for a keeper.
    match file.try_lock_shared() {
        Err(TryLockError::WouldBlock) => {}
        _ => return None,
    }
    let mut text = Vec::new();
    file.read_to_end(&mut text).ok()?;
    serde_json::from_slice(&text).ok()
}

/// After so many hosts in a row that ended soon, and one more.
fn pause(failures: u32) -> Duration {
    let pause = 2_u32.checked_pow(failures).map(|times| FIRST_PAUSE * times);
    pause.map_or(LONGEST_PAUSE, |pause| pause.min(LONGEST_PAUSE))
}

/// Less if there is a mark.
fn nap(store: &Store, pause: Duration) {
    let start = Instant::now();
    while start.elapsed() < pause && !rest::is_on(store) {
        std::thread::sleep(REST_POLL.min(pause));
    }
}

#[cfg(test)]
mod tests {
    use redshift_core::id::new_id;

    use super::*;

    #[test]
    fn hosts_that_fail_are_started_less_and_less() {
        let seconds: Vec<u64> = [0, 1, 2, 5, 6, 40].map(|n| pause(n).as_secs()).into();
        assert_eq!(seconds, [1, 2, 4, 32, 60, 60]);
    }

    #[test]
    fn a_keeper_is_known_while_it_has_its_lock() {
        let data = std::env::temp_dir().join(format!("redshift-keep-{}", new_id()));
        assert_eq!(running(&data), None);
        let own = Registered {
            code: "a".into(),
            program: "/A".into(),
        };
        let lock = Lock::wait_for(&data, RUNNING).unwrap();
        assert_eq!(running(&data), None, "it did not say yet which");
        lock.write(b"longer than what comes after it, by far, and no app at all")
            .unwrap();
        lock.write(&serde_json::to_vec(&own).unwrap()).unwrap();
        assert_eq!(running(&data), Some(own));
        drop(lock);
        // What another test starts has it too, until it runs its program.
        let start = Instant::now();
        while running(&data).is_some() {
            assert!(start.elapsed() < STEADY, "it ended");
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_dir_all(data);
    }
}
