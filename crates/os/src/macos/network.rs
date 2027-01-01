// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! When the Mac comes into another network.

use std::cell::Cell;
use std::ffi::{c_int, c_void};

use block2::{Block, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;

/// `nw_path_status_satisfied`
const IS_THERE: c_int = 1;

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_path_monitor_create() -> *mut AnyObject;
    fn nw_path_monitor_set_queue(monitor: &AnyObject, queue: &c_void);
    fn nw_path_monitor_set_update_handler(
        monitor: &AnyObject,
        handler: &Block<dyn Fn(*mut AnyObject)>,
    );
    fn nw_path_monitor_start(monitor: &AnyObject);
    fn nw_path_get_status(path: *mut AnyObject) -> c_int;
}

unsafe extern "C" {
    /// What `dispatch_get_main_queue` returns the address of.
    static _dispatch_main_q: c_void;
}

/// Calls `changed` on the main thread whenever the network is another one, or is there again, until
/// the process ends.
pub fn watch(changed: impl Fn() + 'static) {
    // macOS also tells how it is at first.
    let is_first = Cell::new(true);
    let handler = RcBlock::new(move |path: *mut AnyObject| {
        // SAFETY: macOS gives the block a path, which lasts as long as the call.
        let is_there = unsafe { nw_path_get_status(path) } == IS_THERE;
        if !is_first.replace(false) && is_there {
            changed();
        }
    });
    // SAFETY: It returns an object that is the caller's, or null.
    let monitor = unsafe { Retained::from_raw(nw_path_monitor_create()) };
    if let Some(monitor) = monitor {
        // SAFETY: The queue is a static one. The monitor copies the block, and calls it on that queue
        // alone, so on the main thread, where it was made. The queue is set before the start.
        unsafe {
            nw_path_monitor_set_queue(&monitor, &_dispatch_main_q);
            nw_path_monitor_set_update_handler(&monitor, &handler);
            nw_path_monitor_start(&monitor);
        }
        // It lasts as long as the process.
        std::mem::forget(monitor);
    }
}
