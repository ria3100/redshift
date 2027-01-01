// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Looks at what a shell or a command has started, on a thread of its own. macOS may not return from
//! that for as long as some other process takes to start, and who asks has more to do.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use redshift_os::group::{Member, Pack, Signal, tell};

/// After this, what can be done without a look is done.
const LATE: Duration = Duration::from_millis(500);

/// When each look began that has not returned.
static UNDERWAY: Underway = Underway(Mutex::new(Vec::new()));

struct Underway(Mutex<Vec<Instant>>);

impl Underway {
    fn all(&self) -> MutexGuard<'_, Vec<Instant>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn make<T>(&self, look: impl FnOnce() -> T) -> T {
        let began = Instant::now();
        self.all().push(began);
        let seen = look();
        let mut all = self.all();
        if let Some(at) = all.iter().position(|other| *other == began) {
            all.swap_remove(at);
        }
        seen
    }

    fn hangs(&self) -> bool {
        self.all().iter().any(|began| began.elapsed() >= LATE)
    }
}

/// Whether macOS does not return from a look, also at what nobody waits for any more.
pub(crate) fn hangs() -> bool {
    UNDERWAY.hangs()
}

struct Order {
    /// For those that were seen, before the look.
    tells: Vec<Signal>,
    ends: bool,
}

struct Found<T> {
    members: Vec<Member>,
    more: T,
}

/// What came of a look.
pub(crate) struct Seen<T> {
    pub(crate) members: Vec<Member>,
    pub(crate) more: T,
    /// The leader had ended when the look began.
    after_exit: bool,
}

impl<T> Seen<T> {
    /// Whether all has ended.
    pub(crate) fn is_over(&self) -> bool {
        self.after_exit && self.members.is_empty()
    }
}

/// One look is made at a time: while one does not return, no other begins.
pub(crate) struct Lookout<T> {
    leader: i32,
    orders: Sender<Order>,
    found: Receiver<Found<T>>,
    /// Those that were seen are to be told this with the next look.
    tells: Vec<Signal>,
    began: Option<Instant>,
    is_out: bool,
    has_exit: bool,
    /// The leader had ended when the last look began.
    after_exit: bool,
}

impl<T: Send + 'static> Lookout<T> {
    /// `leader` leads a group, and is not waited for while this is there, so its ID is its own. `look`
    /// brings the pack up to date, and is told whether that is being ended. `wake` is called after
    /// each look.
    pub(crate) fn new(
        leader: i32,
        look: impl Fn(&mut Pack, bool) -> T + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let (orders, todo) = channel::<Order>();
        let (tell, found) = channel();
        crate::work::spawn(move || {
            let mut pack = Pack::of(leader);
            for order in todo {
                let more = UNDERWAY.make(|| {
                    for signal in order.tells {
                        pack.tell_others(leader, signal);
                    }
                    look(&mut pack, order.ends)
                });
                let members = pack.members.clone();
                if tell.send(Found { members, more }).is_err() {
                    return;
                }
                wake();
            }
        });
        Self {
            leader,
            orders,
            found,
            tells: Vec::new(),
            began: None,
            is_out: false,
            has_exit: false,
            after_exit: false,
        }
    }

    /// Tells the leader at once and the others, each of which has to be looked at before, as soon as
    /// that can be.
    pub(crate) fn tell(&mut self, signal: Signal) {
        tell(self.leader, signal);
        self.tell_others(signal);
    }

    pub(crate) fn tell_others(&mut self, signal: Signal) {
        self.tells.push(signal);
    }

    /// Whether the others have yet to be told something, as the last look began before that.
    pub(crate) fn has_to_tell(&self) -> bool {
        !self.tells.is_empty()
    }

    /// Only what is seen by a look that begins after this can be over.
    pub(crate) fn leader_ended(&mut self) {
        self.has_exit = true;
    }

    /// Has it look again: `pause` after the last look began, or at once if there is something to tell
    /// or the leader has ended since. Not while a look has not returned. Returns whether one begins.
    pub(crate) fn go_on(&mut self, pause: Duration, ends: bool) -> bool {
        let is_due = self.began.is_none_or(|began| began.elapsed() >= pause)
            || !self.tells.is_empty()
            || self.has_exit && !self.after_exit;
        if self.is_out || !is_due {
            return false;
        }
        self.is_out = true;
        self.began = Some(Instant::now());
        self.after_exit = self.has_exit;
        let tells = std::mem::take(&mut self.tells);
        // Without its thread it is as if the look did not return.
        let _ = self.orders.send(Order { tells, ends });
        true
    }

    /// What came of the last look, once.
    pub(crate) fn seen(&mut self) -> Option<Seen<T>> {
        let Found { members, more } = self.found.try_recv().ok()?;
        self.is_out = false;
        Some(Seen {
            members,
            more,
            after_exit: self.after_exit,
        })
    }

    pub(crate) fn is_late(&self) -> bool {
        self.is_out && self.began.is_some_and(|began| began.elapsed() >= LATE)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::process::{Child, Command};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex};

    use redshift_os::group::{exit_of, lead_group};

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(15);

    /// Has looks not return, as macOS does.
    #[derive(Clone, Default)]
    pub(crate) struct Gate(Arc<(Mutex<bool>, Condvar)>, Arc<AtomicUsize>);

    impl Gate {
        pub(crate) fn set(&self, is_shut: bool) {
            *self.0.0.lock().unwrap() = is_shut;
            self.0.1.notify_all();
        }

        /// To be called by each look.
        pub(crate) fn pass(&self) {
            self.1.fetch_add(1, Ordering::SeqCst);
            let is_shut = self.0.0.lock().unwrap();
            drop(self.0.1.wait_while(is_shut, |is_shut| *is_shut).unwrap());
        }

        /// How many looks began.
        pub(crate) fn count(&self) -> usize {
            self.1.load(Ordering::SeqCst)
        }
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < PATIENCE, "in vain: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn started(script: &str) -> (Child, i32) {
        let mut command = Command::new("/bin/sh");
        let child = lead_group(command.args(["-c", script])).spawn().unwrap();
        let pid = child.id().cast_signed();
        (child, pid)
    }

    #[test]
    fn only_a_look_that_takes_long_hangs() {
        let underway = Underway(Mutex::new(Vec::new()));
        let gate = Gate::default();
        gate.set(true);
        std::thread::scope(|scope| {
            let look = scope.spawn(|| underway.make(|| gate.pass()));
            until("the look", || gate.count() == 1);
            assert!(underway.make(|| underway.all().len() == 2));
            assert_eq!(underway.all().len(), 1);
            let began = underway.all()[0];
            assert!(!underway.hangs() || began.elapsed() >= LATE);
            until("it to be late", || underway.hangs());
            assert!(began.elapsed() >= LATE);
            gate.set(false);
            look.join().unwrap();
        });
        assert!(!underway.hangs());
    }

    #[test]
    fn a_look_that_does_not_return_is_the_only_one_and_what_was_to_be_told_waits_for_it() {
        let gate = Gate::default();
        let (mut child, leader) = started("/bin/sleep 60 & /bin/sleep 60 & wait");
        let theirs = gate.clone();
        let look = move |pack: &mut Pack, _| {
            theirs.pass();
            pack.gather();
        };
        let mut lookout = Lookout::new(leader, look, || {});
        let mut others = Vec::new();
        until("all three", || {
            lookout.go_on(Duration::ZERO, false);
            let Some(seen) = lookout.seen() else {
                return false;
            };
            others = seen.members;
            others.len() == 3
        });
        others.retain(|member| member.pid != leader);

        gate.set(true);
        lookout.go_on(Duration::ZERO, true);
        let began = gate.count();
        until("a late look", || lookout.is_late());
        lookout.tell(Signal::Kill);
        until("the end of the leader", || exit_of(leader).is_some());
        lookout.leader_ended();
        for _ in 0..10 {
            lookout.go_on(Duration::ZERO, true);
        }
        assert!(gate.count() <= began.max(1) + 1, "one at a time");
        assert!(lookout.seen().is_none());
        assert!(others.iter().all(Member::runs_still), "nobody looked");

        gate.set(false);
        until("the look", || lookout.seen().is_some());
        until("the end of all", || {
            lookout.go_on(Duration::ZERO, true);
            lookout.seen().is_some_and(|seen| seen.is_over())
        });
        assert!(!others.iter().any(Member::runs_still));
        child.wait().unwrap();
    }

    #[test]
    fn nothing_is_over_by_a_look_that_began_before_the_end() {
        let gate = Gate::default();
        gate.set(true);
        let (mut child, leader) = started("exit");
        let theirs = gate.clone();
        let look = move |pack: &mut Pack, _| {
            theirs.pass();
            pack.gather();
        };
        let mut lookout = Lookout::new(leader, look, || {});
        lookout.go_on(Duration::ZERO, false);
        until("the end", || exit_of(leader).is_some());
        lookout.leader_ended();
        gate.set(false);
        let mut seen = None;
        until("the look", || {
            seen = lookout.seen();
            seen.is_some()
        });
        let seen = seen.unwrap();
        assert!(seen.members.is_empty() && !seen.is_over());
        // The next one does not wait for its time.
        lookout.go_on(PATIENCE, false);
        until("another look", || {
            lookout.seen().is_some_and(|seen| seen.is_over())
        });
        child.wait().unwrap();
    }
}
