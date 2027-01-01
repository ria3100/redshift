// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What an agent leaves that ends without being told to, as when it crashed. Afterwards that cannot
//! be told from other processes, so what an agent runs is looked at now and then while it works.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use redshift_core::log;
use redshift_os::group::{Member, started_by};

use crate::leftovers::while_there;

const INTERVAL: Duration = Duration::from_secs(3);

/// Those that work, or did when they were last looked at.
static WATCHED: Mutex<Vec<Programs>> = Mutex::new(Vec::new());
static ADDED: Condvar = Condvar::new();

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The programs that an agent started itself. What those started is found through them, also later:
/// none of that has another parent because the agent ended, only if it was let go before.
#[derive(Clone, Default)]
pub(crate) struct Programs(Arc<Seen>);

#[derive(Default)]
struct Seen {
    works: AtomicBool,
    /// `None` until it runs, and once it is gone.
    agent: Mutex<Option<Member>>,
    programs: Mutex<Vec<Member>>,
}

impl Programs {
    pub(crate) fn begin(&self, agent: Option<Member>) {
        *lock(&self.0.agent) = agent;
    }

    /// It is looked at from now on, or once more and then no longer.
    pub(crate) fn set_working(&self, works: bool) {
        if self.0.works.swap(works, Ordering::Relaxed) == works || !works {
            return;
        }
        let mut watched = lock(&WATCHED);
        if !watched.iter().any(|one| one.is(self)) {
            watched.push(self.clone());
        }
        drop(watched);
        ADDED.notify_one();
        watch();
    }

    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn works(&self) -> bool {
        self.0.works.load(Ordering::Relaxed)
    }

    pub(crate) fn look(&self) {
        let Some(agent) = lock(&self.0.agent).clone() else {
            return;
        };
        if let Some(programs) = while_there(&agent, started_by) {
            *lock(&self.0.programs) = programs;
        }
    }

    /// The agent is gone. Returns those that it had when it was last looked at.
    pub(crate) fn end(&self) -> Vec<Member> {
        self.0.works.store(false, Ordering::Relaxed);
        *lock(&self.0.agent) = None;
        std::mem::take(&mut *lock(&self.0.programs))
    }
}

/// Has a thread look at those that work. It sleeps while none does.
fn watch() {
    static WATCHES: OnceLock<()> = OnceLock::new();
    WATCHES.get_or_init(|| {
        let thread = std::thread::Builder::new().name("agent-watch".into());
        let watches = thread.spawn(|| {
            loop {
                look_at_all();
                std::thread::sleep(INTERVAL);
            }
        });
        if let Err(error) = watches {
            log::could_not("start a thread", &error);
        }
    });
}

fn look_at_all() {
    let watched = ADDED
        .wait_while(lock(&WATCHED), |watched| watched.is_empty())
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    // One that stopped working is looked at for the last time.
    let rest: Vec<&Programs> = watched.iter().filter(|one| !one.works()).collect();
    for one in &watched {
        one.look();
    }
    lock(&WATCHED).retain(|one| one.works() || !rest.iter().any(|other| other.is(one)));
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub(crate) fn is_watched(programs: &Programs) -> bool {
        lock(&WATCHED).iter().any(|one| one.is(programs))
    }
}

#[cfg(test)]
mod tests {
    use super::testing::is_watched;
    use super::*;

    #[test]
    fn an_agent_is_looked_at_only_while_it_works_and_once_after() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("300")
            .spawn()
            .unwrap();
        let own = std::process::id().cast_signed();
        let programs = Programs::default();
        programs.begin(Member::find(own));
        let knows = || {
            let found = lock(&programs.0.programs);
            found.iter().any(|one| one.pid == child.id().cast_signed())
        };
        let until = |is_so: &dyn Fn() -> bool| {
            let began = std::time::Instant::now();
            while !is_so() {
                assert!(began.elapsed() < Duration::from_secs(60));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        assert!(!is_watched(&programs) && !knows());
        programs.set_working(true);
        until(&knows);
        assert!(is_watched(&programs));
        lock(&programs.0.programs).clear();
        programs.set_working(false);
        until(&|| !is_watched(&programs));
        assert!(knows(), "after the end of its work");
        child.kill().unwrap();
        child.wait().unwrap();
        assert_ne!(programs.end(), []);
        programs.look();
        assert!(programs.end().is_empty(), "it is gone");
    }
}
