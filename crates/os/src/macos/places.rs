// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where macOS has things.

use std::path::{Path, PathBuf};

use objc2_foundation::{NSFileManager, NSString, NSURL};

/// Fetches what is on the web.
pub const CURL: &str = "/usr/bin/curl";

/// Where apps keep the data of the user with this home folder.
pub fn app_data(home: &Path) -> PathBuf {
    home.join("Library/Application Support")
}

/// Moves a file or a folder to the Trash.
pub fn trash(path: &Path) -> std::io::Result<()> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|error| std::io::Error::other(error.localizedDescription().to_string()))
}
