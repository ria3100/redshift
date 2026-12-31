// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The user's login shell, and where programs usually are.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The shell of a user who has not chosen one.
const SHELL: &str = "/bin/zsh";
/// Where programs are that the user installed for all, first the one of Homebrew.
pub const INSTALLED: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];
const OF_MACOS: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// The login shell with `command`: it reads what the user's profile says first.
pub fn login_shell(command: &str) -> Command {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| SHELL.into());
    let mut shell = Command::new(shell);
    shell.args(["-l", "-c", command]);
    shell
}

/// Where a user with this home folder installs programs for themselves.
pub fn own_programs(home: &Path) -> PathBuf {
    home.join(".local/bin")
}

/// The folders that programs are usually in.
pub fn usual_folders(home: &Path) -> impl Iterator<Item = PathBuf> {
    let shared = INSTALLED.into_iter().chain(OF_MACOS).map(PathBuf::from);
    std::iter::once(own_programs(home)).chain(shared)
}
