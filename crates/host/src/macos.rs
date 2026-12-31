// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the host needs of macOS. Nothing else in this crate calls Apple's APIs or goes by where
//! macOS has things.

pub(crate) mod code;
pub(crate) mod image;
pub(crate) mod login_item;
pub use login_item::open_login_items;
pub(crate) mod power;
pub(crate) mod process;
pub(crate) mod reading;

use std::cell::Cell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Mutex;

use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_foundation::{CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode};
use objc2_foundation::{
    NSBundle, NSDate, NSDateFormatter, NSDateFormatterStyle, NSFileManager, NSOperationQueue,
    NSRunLoop, NSRunLoopCommonModes, NSString, NSTimeZone, NSTimer, NSURL,
};

/// Under the home folder, where apps keep their data.
pub(crate) const APP_DATA: &str = "Library/Application Support";
/// The user's files are here too, under a second name.
pub(crate) const DATA_VOLUME: &str = "/System/Volumes/Data";
/// The shell of a user who has not chosen one.
pub(crate) const SHELL: &str = "/bin/zsh";
/// Opening a file fails if any part of its path is a symbolic link.
pub(crate) const NO_LINKS: i32 = libc::O_NOFOLLOW_ANY;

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
pub(crate) fn run_main_loop() -> ! {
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

/// The SHA-256 of `bytes` in hexadecimal.
pub(crate) fn sha256(bytes: &[u8]) -> String {
    unsafe extern "C" {
        fn CC_SHA256(data: *const c_void, length: u32, digest: *mut u8) -> *mut u8;
    }
    let mut digest = [0; 32];
    let length = u32::try_from(bytes.len()).expect("less than 4 GB is hashed");
    // SAFETY: It reads `length` bytes of `bytes` and writes the 32 bytes of a digest.
    unsafe { CC_SHA256(bytes.as_ptr().cast(), length, digest.as_mut_ptr()) };
    digest.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[expect(
    clippy::cast_precision_loss,
    reason = "seconds since 1970 are far below 2^52"
)]
fn date(seconds: i64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(seconds as f64)
}

/// Seconds that local time is ahead of UTC at a time.
pub(crate) fn time_offset(at: i64) -> i64 {
    let offset = NSTimeZone::localTimeZone().secondsFromGMTForDate(&date(at));
    i64::try_from(offset).unwrap_or_default()
}

/// As [`time_offset`], in the time zone with this name; as here if macOS does not know it.
pub(crate) fn time_offset_in(zone: &str, at: i64) -> i64 {
    let Some(zone) = NSTimeZone::timeZoneWithName(&NSString::from_str(zone)) else {
        return time_offset(at);
    };
    i64::try_from(zone.secondsFromGMTForDate(&date(at))).unwrap_or_default()
}

/// The name of the time zone that the Mac is in now.
pub(crate) fn time_zone() -> String {
    // Without this, a change while the app runs is not seen.
    NSTimeZone::resetSystemTimeZone();
    NSTimeZone::localTimeZone().name().to_string()
}

/// A day and time in the user's format.
pub(crate) fn short_time(at: i64) -> String {
    NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(
        &date(at),
        NSDateFormatterStyle::ShortStyle,
        NSDateFormatterStyle::ShortStyle,
    )
    .to_string()
}

/// The ID of the app that this program is in, if it is in one.
pub(crate) fn bundle_id() -> Option<String> {
    Some(NSBundle::mainBundle().bundleIdentifier()?.to_string())
}

/// The app's languages that the user prefers, the first one most.
pub(crate) fn languages() -> Vec<String> {
    let languages = NSBundle::mainBundle().preferredLocalizations();
    languages.iter().map(|code| code.to_string()).collect()
}

/// Moves a file or a folder to the Trash.
pub(crate) fn trash(path: &Path) -> std::io::Result<()> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|error| std::io::Error::other(error.localizedDescription().to_string()))
}
