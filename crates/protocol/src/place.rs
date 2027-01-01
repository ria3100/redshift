// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where data is saved.
//!
//! Launching with `REDSHIFT_TEMPORARY_PROFILE` set, or a test build (`scripts/bundle.sh --test`),
//! uses a new folder that is removed at quit, apart from the installed app's data. The app names it to
//! its host in the same variable.
//! `REDSHIFT_DATA=<folder>` uses that folder and keeps it (for development).
//! With the feature `temporary`, which only the tests of other crates ask for, there is such a new
//! folder too.

use std::path::PathBuf;
use std::sync::LazyLock;

use redshift_core::store::Store;
use redshift_os::{APP_DATA, bundle_id};

/// Ends the bundle ID of a test build.
pub const TEST_BUNDLE_SUFFIX: &str = ".test";

const FOLDER_VARIABLE: &str = "REDSHIFT_DATA";
const TEMPORARY_VARIABLE: &str = "REDSHIFT_TEMPORARY_PROFILE";

static TEMPORARY: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
    let named = std::env::var_os(TEMPORARY_VARIABLE).map(PathBuf::from);
    if let Some(named) = named.filter(|named| named.is_absolute()) {
        return Some(named);
    }
    let test_build = bundle_id().is_some_and(|id| id.ends_with(TEST_BUNDLE_SUFFIX));
    (cfg!(test)
        || cfg!(feature = "temporary")
        || test_build
        || std::env::var_os(TEMPORARY_VARIABLE).is_some())
    .then(|| std::env::temp_dir().join(format!("redshift-profile-{}", redshift_core::id::new_id())))
});

/// The folder used in place of the user's own, if any.
pub fn other_folder() -> Option<PathBuf> {
    std::env::var_os(FOLDER_VARIABLE)
        .map(PathBuf::from)
        .or_else(|| TEMPORARY.clone())
}

/// Holds all that is saved besides worktrees and bots.
pub fn data() -> PathBuf {
    other_folder().unwrap_or_else(|| home().join(APP_DATA).join("redshift"))
}

/// Holds what Redshift notes of itself.
pub fn logs() -> PathBuf {
    data().join("logs")
}

/// Where the app has copies of the files that it shows, which go away with it.
pub fn shown() -> PathBuf {
    std::env::temp_dir().join(format!("redshift-shown-{}", crate::reach::hash(&data())))
}

/// Whether this is the data that every Redshift of the user has.
#[must_use]
pub fn is_usual() -> bool {
    other_folder().is_none()
}

/// Whether macOS may start a keeper for it at login. Not with data that goes away, and no app that is
/// tried with other data may take the place of the user's; a test build has its own ID.
pub fn may_be_kept() -> bool {
    let is_test = || bundle_id().is_some_and(|id| id.ends_with(TEST_BUNDLE_SUFFIX));
    if std::env::var_os(FOLDER_VARIABLE).is_some() {
        is_test()
    } else {
        is_usual()
    }
}

pub fn store() -> Store {
    Store::new(data())
}

/// What a process with the same data has to be told.
pub fn environment() -> Option<(&'static str, PathBuf)> {
    Some((TEMPORARY_VARIABLE, TEMPORARY.clone()?))
}

pub fn discard_temporary() {
    if let Some(dir) = &*TEMPORARY {
        let _ = std::fs::remove_dir_all(dir);
    }
}

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}
