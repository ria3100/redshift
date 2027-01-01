// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How much of what is large goes at once. What is between the two sides, `ssh` and the system, takes
//! in megabytes before the other side reads any, and all that is sent later waits behind that. So the
//! other side tells what of it came, and only some is ever on its way.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::envelope::PIECE;

/// Twice what came in this time may be on its way, which is half a second of the connection.
const LATELY: Duration = Duration::from_millis(250);
/// The least and the most bytes on their way.
const LEAST: usize = 2 * PIECE;
const MOST: usize = 4 << 20;
/// What came within this counts as one.
const TOGETHER: Duration = Duration::from_millis(10);
/// Bytes that wait here before who makes them has to.
const ROOM: usize = 8 * PIECE;

/// Of one side of a connection: what it sends, and what it has to tell of what came.
pub(crate) struct Flow {
    state: Mutex<State>,
    has_changed: Condvar,
}

#[derive(Default)]
struct State {
    /// Bytes that were not sent yet.
    waiting: usize,
    /// Bytes that were sent and of which the other side did not tell.
    on_way: usize,
    /// When it told of how many.
    lately: VecDeque<(Instant, usize)>,
    /// Bytes that came and of which the other side is to be told.
    untold: usize,
    /// The sending thread was woken and did not look since.
    is_woken: bool,
    is_over: bool,
}

impl State {
    fn most_on_way(&self, now: Instant) -> usize {
        let is_lately = |at: Instant| now.saturating_duration_since(at) < LATELY;
        let came = self.lately.iter().filter(|(at, _)| is_lately(*at));
        (2 * came.map(|(_, bytes)| bytes).sum::<usize>()).clamp(LEAST, MOST)
    }

    /// Whether the sending thread has to be woken for what changed.
    fn wakes(&mut self) -> bool {
        !std::mem::replace(&mut self.is_woken, true)
    }
}

impl Flow {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::default(),
            has_changed: Condvar::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("lock poisoned")
    }

    /// Another piece can go.
    pub(crate) fn has_room_on_way(&self, now: Instant) -> bool {
        let state = self.state();
        state.on_way + PIECE <= state.most_on_way(now)
    }

    pub(crate) fn add(&self, bytes: usize) {
        self.state().waiting += bytes;
    }

    /// The same, once few wait. Returns `false` if the connection ended.
    pub(crate) fn add_in_turn(&self, bytes: usize) -> bool {
        let is_full =
            |state: &mut State| !state.is_over && state.waiting > 0 && state.waiting + bytes > ROOM;
        let waited = self.has_changed.wait_while(self.state(), is_full);
        let mut state = waited.expect("lock poisoned");
        if !state.is_over {
            state.waiting += bytes;
        }
        !state.is_over
    }

    pub(crate) fn sent(&self, bytes: usize) {
        let mut state = self.state();
        state.waiting = state.waiting.saturating_sub(bytes);
        state.on_way += bytes;
        self.has_changed.notify_all();
    }

    /// The other side says that so many bytes came there. It is not believed about more than was sent.
    /// Returns whether the sending thread has to be woken.
    pub(crate) fn came_there(&self, bytes: usize, now: Instant) -> bool {
        let mut state = self.state();
        let bytes = bytes.min(state.on_way);
        if bytes == 0 {
            return false;
        }
        state.on_way -= bytes;
        while (state.lately.front()).is_some_and(|(at, _)| now.duration_since(*at) >= LATELY) {
            state.lately.pop_front();
        }
        match state.lately.back_mut() {
            Some((at, sum)) if now.duration_since(*at) < TOGETHER => *sum += bytes,
            _ => state.lately.push_back((now, bytes)),
        }
        state.wakes()
    }

    /// So many bytes came here. Returns whether the sending thread has to be woken.
    pub(crate) fn came_here(&self, bytes: usize) -> bool {
        let mut state = self.state();
        state.untold += bytes;
        bytes > 0 && state.wakes()
    }

    /// The sending thread looks.
    pub(crate) fn look(&self) {
        self.state().is_woken = false;
    }

    pub(crate) fn has_to_tell(&self) -> bool {
        self.state().untold > 0
    }

    /// Of how many bytes the other side is to be told now.
    pub(crate) fn tell(&self) -> u16 {
        let mut state = self.state();
        let bytes = u16::try_from(state.untold).unwrap_or(u16::MAX);
        state.untold -= usize::from(bytes);
        bytes
    }

    fn end(&self) {
        self.state().is_over = true;
        self.has_changed.notify_all();
    }
}

/// Nobody waits for room any more once it is dropped.
pub(crate) struct End(pub(crate) Arc<Flow>);

impl Drop for End {
    fn drop(&mut self) {
        self.0.end();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const PATIENCE: Duration = Duration::from_secs(10);

    /// Sends as much as it may.
    fn fill(flow: &Flow, now: Instant) -> usize {
        let mut pieces = 0;
        while flow.has_room_on_way(now) {
            flow.sent(PIECE);
            pieces += 1;
            assert!(pieces <= MOST / PIECE, "without an end");
        }
        pieces
    }

    #[test]
    fn what_is_on_its_way_follows_how_fast_it_comes_there() {
        let (flow, start) = (Flow::new(), Instant::now());
        assert_eq!(fill(&flow, start) * PIECE, LEAST);
        // Nothing more goes however long nobody tells of it.
        assert_eq!(fill(&flow, start + 100 * SECOND), 0);

        let now = start + SECOND;
        flow.came_there(LEAST, now);
        assert_eq!(fill(&flow, now) * PIECE, 2 * LEAST);
        for _ in 0..10 {
            flow.came_there(MOST, now);
            fill(&flow, now);
        }
        flow.came_there(MOST, now);
        assert_eq!(fill(&flow, now) * PIECE, MOST, "never more");

        let later = now + LATELY;
        assert!(!flow.has_room_on_way(later), "it became slow");
        flow.came_there(MOST - PIECE, later + LATELY);
        flow.came_there(PIECE, later + 3 * LATELY);
        assert_eq!(fill(&flow, later + 3 * LATELY) * PIECE, LEAST);
    }

    #[test]
    fn what_the_other_side_makes_up_opens_nothing_and_stops_nothing() {
        let (flow, now) = (Flow::new(), Instant::now());
        assert!(!flow.came_there(usize::MAX, now), "nothing was sent");
        assert_eq!(fill(&flow, now) * PIECE, LEAST);
        for _ in 0..1000 {
            assert!(!flow.came_there(0, now));
        }
        assert!(!flow.has_room_on_way(now));
        assert!(flow.came_there(usize::MAX, now));
        assert_eq!(flow.state().on_way, 0);
        assert_eq!(fill(&flow, now) * PIECE, 2 * LEAST, "as if all came");
        for byte in 0..1000 {
            assert!(!flow.came_there(1, now + byte * Duration::from_millis(1)));
        }
        let kept = flow.state().lately.len();
        assert!(kept <= 26, "{kept}");
        assert_eq!(flow.state().on_way, 2 * LEAST - 1000);
    }

    #[test]
    fn the_sending_thread_is_woken_once_until_it_looks() {
        let flow = Flow::new();
        assert!(!flow.came_here(0));
        assert!(flow.came_here(PIECE));
        assert!(!flow.came_here(PIECE));
        flow.look();
        assert_eq!((flow.tell(), flow.tell()), (u16::MAX, 1));
        assert!(!flow.has_to_tell());
        assert!(flow.came_here(1));
    }

    #[test]
    fn who_makes_more_waits_for_room_and_not_after_the_end() {
        let flow = Arc::new(Flow::new());
        let end = End(flow.clone());
        assert!(flow.add_in_turn(2 * ROOM), "one alone may be larger");
        let (to, added) = channel();
        let other = flow.clone();
        std::thread::spawn(move || {
            for _ in 0..2 {
                to.send(other.add_in_turn(ROOM)).unwrap();
            }
        });
        let soon = Duration::from_millis(50);
        assert!(added.recv_timeout(soon).is_err());
        flow.sent(ROOM);
        assert!(added.recv_timeout(soon).is_err(), "not all has gone");
        flow.sent(ROOM);
        assert_eq!(added.recv_timeout(PATIENCE), Ok(true));
        assert!(added.recv_timeout(soon).is_err());
        drop(end);
        assert_eq!(added.recv_timeout(PATIENCE), Ok(false));
        assert!(!flow.add_in_turn(1));
    }
}
