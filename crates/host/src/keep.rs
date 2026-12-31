// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The keeper: a small process that starts a host whenever there is none, unless the user stopped
//! it. The host is apart from it, so its work goes on when the keeper ends.

use std::ffi::OsString;
use std::io::Result;
use std::time::{Duration, Instant};

use redshift_core::store::Store;

use crate::macos::process::own_program;
use crate::socket::Lock;
use crate::{KEPT_ARGUMENT, profile, rest, serve};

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
    let data = profile::data();
    let store = profile::store();
    let program = own_program()?;
    let mut given = vec![OsString::from(KEPT_ARGUMENT)];
    given.extend(arguments);
    // Whoever has the lock now takes the mark away, or makes a new one.
    if let Some(_lock) = Lock::try_take(&data)? {
        rest::drop_unclaimed(&store);
    }
    let mut failures = 0;
    loop {
        let lock = Lock::wait(&data)?;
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
        serve::launch(given.clone())?.wait()?;
        if start.elapsed() < STEADY {
            nap(&store, pause(failures));
            failures += 1;
        } else {
            failures = 0;
        }
    }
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
    use super::*;

    #[test]
    fn hosts_that_fail_are_started_less_and_less() {
        let seconds: Vec<u64> = [0, 1, 2, 5, 6, 40].map(|n| pause(n).as_secs()).into();
        assert_eq!(seconds, [1, 2, 4, 32, 60, 60]);
    }
}
