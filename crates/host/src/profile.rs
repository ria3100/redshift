// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where the host has the worktrees and the bots. All else is with the data ([`place`]).

use std::path::PathBuf;

use redshift_protocol::place::{self, other_folder};

/// Under the home folder; a path without spaces, since the user and agents type it.
const WORKTREES_ROOT: &str = ".redshift/worktrees";
const BOTS_ROOT: &str = ".redshift/bots";

/// Holds the sessions' worktrees, in a folder for each project.
pub(crate) fn worktrees() -> PathBuf {
    other_folder().map_or_else(
        || place::home().join(WORKTREES_ROOT),
        |folder| folder.join("worktrees"),
    )
}

/// Holds the user's own bots and what all bots remember.
pub(crate) fn bots() -> PathBuf {
    other_folder().map_or_else(
        || place::home().join(BOTS_ROOT),
        |folder| folder.join("bots"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_has_no_data_of_the_user() {
        assert!(!place::is_usual());
        let own = place::home().join(".redshift");
        assert!(!worktrees().starts_with(&own) && !bots().starts_with(&own));
    }
}
