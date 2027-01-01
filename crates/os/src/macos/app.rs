// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What macOS knows of the app that this program is in.

use objc2_foundation::NSBundle;

/// The ID of the app that this program is in, if it is in one.
pub fn bundle_id() -> Option<String> {
    Some(NSBundle::mainBundle().bundleIdentifier()?.to_string())
}

/// The app's languages that the user prefers, the first one most.
pub fn languages() -> Vec<String> {
    let languages = NSBundle::mainBundle().preferredLocalizations();
    languages.iter().map(|code| code.to_string()).collect()
}
