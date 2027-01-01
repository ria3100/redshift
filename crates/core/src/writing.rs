// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Writing into files that the next host writes too. A host that lets go of the data before it is gone
//! ends that first, for its threads go on until then.

use std::io::{Error, Result};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

static WRITES: Writes = Writes::new();

/// Runs `make`, unless writing has ended.
///
/// # Errors
///
/// As `make`, or writing has ended.
pub fn write<T>(make: impl FnOnce() -> Result<T>) -> Result<T> {
    WRITES.make(make)
}

/// From now on nothing is written. Waits for what is being written, for `limit` at most, and returns
/// whether that is done.
pub fn end(limit: Duration) -> bool {
    WRITES.end(limit)
}

struct Writes {
    state: Mutex<State>,
    fewer: Condvar,
}

struct State {
    underway: usize,
    has_ended: bool,
}

/// Something that is being written.
struct Write<'a>(&'a Writes);

impl Writes {
    const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                underway: 0,
                has_ended: false,
            }),
            fewer: Condvar::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn make<T>(&self, make: impl FnOnce() -> Result<T>) -> Result<T> {
        let _write = {
            let mut state = self.state();
            if state.has_ended {
                return Err(Error::other("the data may be another process's by now"));
            }
            state.underway += 1;
            Write(self)
        };
        make()
    }

    fn end(&self, limit: Duration) -> bool {
        let mut state = self.state();
        state.has_ended = true;
        let (_state, waited) = self
            .fewer
            .wait_timeout_while(state, limit, |state| state.underway > 0)
            .unwrap_or_else(PoisonError::into_inner);
        !waited.timed_out()
    }
}

impl Drop for Write<'_> {
    fn drop(&mut self) {
        self.0.state().underway -= 1;
        self.0.fewer.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::sync::mpsc::channel;

    use super::*;
    use crate::id::new_id;
    use crate::store::Store;

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn what_is_being_written_is_waited_for_and_nothing_comes_after_it() {
        let writes = &Writes::new();
        writes.make(|| Ok(())).unwrap();
        let (begins, began) = channel();
        let (goes_on, waits) = channel::<()>();
        std::thread::scope(|scope| {
            let write = scope.spawn(move || {
                writes.make(|| {
                    begins.send(()).unwrap();
                    waits.recv().map_err(Error::other)
                })
            });
            began.recv_timeout(LONG).unwrap();
            assert!(!writes.end(Duration::from_millis(50)), "it goes on");
            let mut is_written = false;
            let late = writes.make(|| {
                is_written = true;
                Ok(())
            });
            assert!(late.is_err() && !is_written);
            goes_on.send(()).unwrap();
            assert!(writes.end(LONG));
            write.join().unwrap().unwrap();
        });
    }

    const FOLDER: &str = "REDSHIFT_TEST_WRITING";

    /// Runs in a process of its own, as nothing can be written there afterwards.
    #[test]
    #[ignore = "it is run by the test below"]
    fn it_saves_and_lets_go() {
        let store = Store::new(std::env::var_os(FOLDER).unwrap());
        store.save_agents(&[]).unwrap();
        assert!(end(LONG));
        assert!(store.save_operations(&[]).is_err());
    }

    #[test]
    fn nothing_is_saved_once_writing_has_ended() {
        let folder = std::env::temp_dir().join(format!("redshift-writing-{}", new_id()));
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "writing::tests::it_saves_and_lets_go",
                "--ignored",
            ])
            .env(FOLDER, &folder)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let files = std::fs::read_dir(&folder).unwrap();
        let names: Vec<_> = files.map(|file| file.unwrap().file_name()).collect();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(status.unwrap().success());
        assert_eq!(names, ["agents.json"]);
    }
}
