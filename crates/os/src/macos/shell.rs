// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The shell that macOS gives a user, and where programs are installed on it.

/// The shell of a user who has not chosen one.
pub const SHELL: &str = "/bin/zsh";
/// Where programs are that the user installed for all, first the one of Homebrew.
pub const INSTALLED: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];
