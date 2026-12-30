// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where data is saved.
//!
//! Launching with `REDSHIFT_TEMPORARY_PROFILE` set, or a test build (`scripts/bundle.sh --test`),
//! uses a new folder that is removed at quit, apart from the installed app's data.
//! `REDSHIFT_DATA=<folder>` uses that folder and keeps it (for development).

use std::path::PathBuf;
use std::sync::LazyLock;

use redshift_core::store::Store;

/// Under the home folder.
const DATA_ROOT: &str = "Library/Application Support/redshift";

/// Under the home folder; a path without spaces, since the user and agents type it.
const WORKTREES_ROOT: &str = ".redshift/worktrees";
const BOTS_ROOT: &str = ".redshift/bots";

/// Ends the bundle ID of a test build.
const TEST_BUNDLE_SUFFIX: &str = ".test";

const FOLDER_VARIABLE: &str = "REDSHIFT_DATA";

static TEMPORARY: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
    let test_build = objc2_foundation::NSBundle::mainBundle()
        .bundleIdentifier()
        .is_some_and(|id| id.to_string().ends_with(TEST_BUNDLE_SUFFIX));
    (cfg!(test) || test_build || std::env::var_os("REDSHIFT_TEMPORARY_PROFILE").is_some()).then(
        || std::env::temp_dir().join(format!("redshift-profile-{}", redshift_core::id::new_id())),
    )
});

/// The folder used in place of the user's own, if any.
fn other_folder() -> Option<PathBuf> {
    std::env::var_os(FOLDER_VARIABLE)
        .map(PathBuf::from)
        .or_else(|| TEMPORARY.clone())
}

pub(crate) fn store() -> Store {
    Store::new(other_folder().unwrap_or_else(|| home().join(DATA_ROOT)))
}

/// Holds the sessions' worktrees, in a folder for each project.
pub(crate) fn worktrees() -> PathBuf {
    other_folder().map_or_else(
        || home().join(WORKTREES_ROOT),
        |folder| folder.join("worktrees"),
    )
}

/// Holds the user's own bots and what all bots remember.
pub(crate) fn bots() -> PathBuf {
    other_folder().map_or_else(|| home().join(BOTS_ROOT), |folder| folder.join("bots"))
}

pub(crate) fn discard_temporary() {
    if let Some(dir) = &*TEMPORARY {
        let _ = std::fs::remove_dir_all(dir);
    }
}

pub(crate) fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}
