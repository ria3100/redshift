// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What macOS starts at login, and lists for the user in the settings under Login Items.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSError, NSString};

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

/// What macOS says of what it is to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    NotRegistered,
    /// It may start. That does not tell whether it can.
    Enabled,
    /// The user has to allow it in the settings.
    NeedsApproval,
    NotFound,
}

/// A launch agent whose property list is in the app.
pub struct Agent(Retained<AnyObject>);

impl Agent {
    /// `label` names it, and its property list.
    pub fn new(label: &str) -> Self {
        let name = NSString::from_str(&format!("{label}.plist"));
        // SAFETY: The method takes a string and returns an object.
        Self(unsafe { msg_send![class!(SMAppService), agentServiceWithPlistName: &*name] })
    }

    pub fn state(&self) -> State {
        // SAFETY: Takes no arguments and returns an integer.
        let state: isize = unsafe { msg_send![&*self.0, status] };
        match state {
            0 => State::NotRegistered,
            1 => State::Enabled,
            2 => State::NeedsApproval,
            _ => State::NotFound,
        }
    }

    pub fn register(&self) -> Result<(), String> {
        // SAFETY: Takes only where to put an error, and returns whether it was done.
        let done: Result<(), Retained<NSError>> =
            unsafe { msg_send![&*self.0, registerAndReturnError: _] };
        done.map_err(|error| told(&error))
    }

    /// Also ends it if it runs.
    pub fn unregister(&self) -> Result<(), String> {
        // SAFETY: Takes only where to put an error, and returns whether it was done.
        let done: Result<(), Retained<NSError>> =
            unsafe { msg_send![&*self.0, unregisterAndReturnError: _] };
        done.map_err(|error| told(&error))
    }
}

/// Opens the settings of macOS where the user allows what starts at login.
pub fn open_login_items() {
    // SAFETY: Takes no arguments and returns nothing.
    let () = unsafe { msg_send![class!(SMAppService), openSystemSettingsLoginItems] };
}

fn told(error: &NSError) -> String {
    format!(
        "{} ({} {})",
        error.localizedDescription(),
        error.domain(),
        error.code()
    )
}
