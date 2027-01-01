// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The user's login shell, and where programs usually are.

use std::env::{join_paths, split_paths};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The shell of a user who has not chosen one.
const SHELL: &str = "/bin/zsh";
/// Where programs are that the user installed for all, first the one of Homebrew.
pub const INSTALLED: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];
/// Lists the programs that are shells.
const SHELLS: &str = "/etc/shells";
const OF_MACOS: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// The login shell with `command`: it reads what the user's profile says first.
pub fn login_shell(command: &str) -> Command {
    let mut shell = Command::new(own_shell());
    shell.args(["-l", "-c", command]);
    shell
}

/// The shell that the user chose.
pub fn own_shell() -> PathBuf {
    chosen(std::env::var_os("SHELL"))
}

fn chosen(shell: Option<OsString>) -> PathBuf {
    let shell = shell.filter(|shell| !shell.is_empty());
    shell.map_or_else(|| SHELL.into(), PathBuf::from)
}

/// The login shell as a terminal starts it, for a user who types there.
pub fn shell_in_terminal() -> Command {
    let shell = own_shell();
    let mut first = OsString::from("-");
    first.push(shell.file_name().unwrap_or_default());
    let mut command = Command::new(shell);
    // What a login shell goes by.
    std::os::unix::process::CommandExt::arg0(&mut command, first);
    command
}

/// Whether `program` waits for commands, as far as the system and the user's choice tell.
pub fn is_shell(program: &Path) -> bool {
    is_any_shell(|path| path == program || path.canonicalize().is_ok_and(|path| path == program))
}

/// As [`is_shell`], for a program whose file is gone, so that only its name is known.
pub fn is_name_of_shell(name: &str) -> bool {
    is_any_shell(|path| path.file_name().is_some_and(|own| own == name))
}

fn is_any_shell(is_same: impl Fn(&Path) -> bool) -> bool {
    is_same(&own_shell())
        || std::fs::read_to_string(SHELLS)
            .is_ok_and(|shells| shells.lines().any(|line| is_same(Path::new(line.trim()))))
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

/// The PATH `own` with the folders that programs are usually in at its end.
pub fn with_usual_folders(own: &str, home: &Path) -> String {
    let mut folders: Vec<PathBuf> = split_paths(own).filter(|dir| dir.is_absolute()).collect();
    for folder in usual_folders(home) {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    join_paths(folders)
        .ok()
        .and_then(|path| path.into_string().ok())
        .unwrap_or_else(|| own.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_folders_are_searched_after_the_others() {
        assert_eq!(
            with_usual_folders("/usr/bin:/bin:/opt/homebrew/bin:odd", "/home".as_ref()),
            "/usr/bin:/bin:/opt/homebrew/bin:/home/.local/bin:/usr/local/bin:/usr/sbin:/sbin"
        );
    }

    #[test]
    fn a_user_without_a_shell_of_their_own_has_that_of_the_system() {
        assert_eq!(chosen(None), Path::new(SHELL));
        assert_eq!(chosen(Some(OsString::new())), Path::new(SHELL));
        assert_eq!(chosen(Some("/bin/bash".into())), Path::new("/bin/bash"));
    }

    #[test]
    fn a_shell_is_known_by_its_file_or_by_its_name_alone() {
        assert!(is_shell(Path::new("/bin/zsh")) && is_name_of_shell("zsh"));
        assert!(!is_shell(Path::new("/bin/sleep")) && !is_name_of_shell("sleep"));
        assert!(!is_name_of_shell(""));
    }
}
