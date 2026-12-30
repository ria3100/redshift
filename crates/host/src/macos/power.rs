// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Keeps the Mac from going to sleep.

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, ns_string};

/// Until this is dropped, the Mac does not go to sleep because nobody uses it. The display does, and
/// the Mac too if its lid is closed or its battery is low. macOS ends it with the process.
pub(crate) struct StaysAwake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl StaysAwake {
    pub(crate) fn begin() -> Self {
        // As `pmset -g assertions` lists it.
        let reason = ns_string!("Redshift: agents or commands are working");
        let options = NSActivityOptions::IdleSystemSleepDisabled;
        Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, reason))
    }
}

impl Drop for StaysAwake {
    fn drop(&mut self) {
        // SAFETY: It is what `beginActivityWithOptions:reason:` returned, and is ended once.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}
