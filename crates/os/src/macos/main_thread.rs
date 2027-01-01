// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What waits for the main thread, and for a time.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::Mutex;

use block2::RcBlock;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode};
use objc2_foundation::{NSOperationQueue, NSRunLoop, NSRunLoopCommonModes, NSTimer};

/// Calls `f` once on the main thread after `seconds`, also while a menu or an alert is open.
pub fn after(seconds: f64, f: impl FnOnce() + 'static) {
    let f = Cell::new(Some(f));
    let block = RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| {
        if let Some(f) = f.take() {
            f();
        }
    });
    // SAFETY: The block runs once on the main run loop, which retains the non-repeating timer.
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(seconds, false, &block);
        NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
    }
}

/// Runs `work` on the main thread, in the order it was sent.
pub fn on_main(work: impl FnOnce() + Send + 'static) {
    let work = Cell::new(Some(work));
    let block = RcBlock::new(move || {
        if let Some(work) = work.take() {
            work();
        }
    });
    // SAFETY: The main queue runs the block once on the main thread; the closure is Send.
    unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
}

type Work = Box<dyn FnOnce() + Send>;

/// As [`on_main`], but also while something that began on the main thread in the same way waits
/// there for more of it, as quitting does.
pub fn soon(work: impl FnOnce() + Send + 'static) {
    static WAITING: Mutex<VecDeque<Work>> = Mutex::new(VecDeque::new());
    fn schedule() {
        let Some(run_loop) = CFRunLoop::main() else {
            return;
        };
        let block = RcBlock::new(run_next);
        // SAFETY: The block captures nothing, so any thread may make it. Common modes include
        // those of dialogs, menus and quitting.
        unsafe {
            let modes = kCFRunLoopCommonModes.map(|modes| &**modes);
            run_loop.perform_block(modes, Some(&block));
        }
        run_loop.wake_up();
    }
    /// Blocks that the run loop has taken wait until this one is over, so another is scheduled for
    /// what is left before the work runs.
    fn run_next() {
        let (work, is_last) = {
            let mut waiting = WAITING.lock().expect("no work runs while it is locked");
            (waiting.pop_front(), waiting.is_empty())
        };
        if let Some(work) = work {
            if !is_last {
                schedule();
            }
            work();
        }
    }
    let mut waiting = WAITING.lock().expect("no work runs while it is locked");
    waiting.push_back(Box::new(work));
    drop(waiting);
    schedule();
}

/// Runs what waits for the main thread, and what comes for it, in a program that is no app.
pub fn run_main_loop() -> ! {
    /// Seconds after which the loop is entered again at the latest.
    const TURN: f64 = 60.0;
    loop {
        // An app has a pool for each turn of its own accord.
        autoreleasepool(|_| {
            // SAFETY: Reads a constant of the framework.
            let mode = unsafe { kCFRunLoopDefaultMode };
            CFRunLoop::run_in_mode(mode, TURN, true);
        });
    }
}
