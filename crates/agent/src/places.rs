// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which files a call may touch without the user. Nothing here reads the disk: the app resolves the
//! paths, with links and `..`, and tells `None` for one that it cannot be sure of.

use std::path::{Component, Path, PathBuf};

use crate::{BotLaunch, Host};

/// Its hooks and settings run commands.
const GIT: &str = ".git";

pub(crate) enum Verdict {
    Allow,
    Deny,
    Ask,
}

pub(crate) struct Places {
    host: Host,
    /// The session's folder.
    folder: Option<PathBuf>,
    reads: Vec<PathBuf>,
    locked: Vec<PathBuf>,
    settings: &'static [&'static str],
}

impl Places {
    pub(crate) fn new(
        host: &Host,
        bot: Option<&BotLaunch>,
        settings: &'static [&'static str],
    ) -> Self {
        let resolved = |folders: &[PathBuf]| {
            let folders = folders.iter();
            folders
                .filter_map(|folder| (host.resolve)(folder))
                .collect()
        };
        // One that cannot be resolved is still locked under its name.
        let locked = |folders: &[PathBuf]| {
            let folders = folders.iter();
            folders
                .map(|folder| (host.resolve)(folder).unwrap_or_else(|| folder.clone()))
                .collect()
        };
        Self {
            folder: (host.resolve)(&host.folder),
            reads: bot.map_or_else(Vec::new, |bot| resolved(&bot.reads)),
            locked: bot.map_or_else(Vec::new, |bot| locked(&bot.locked)),
            host: host.clone(),
            settings,
        }
    }

    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        (self.host.resolve)(&self.host.folder.join(path))
    }

    /// All are in the session's folder, and none is a file that can make something run commands.
    pub(crate) fn are_open(&self, paths: &[&Path]) -> bool {
        let Some(folder) = &self.folder else {
            return false;
        };
        let is_open = |path: &&Path| {
            let path = self.resolve(path);
            let within = path
                .as_deref()
                .and_then(|path| path.strip_prefix(folder).ok());
            within.is_some_and(|within| {
                within.file_name().is_some() && !within.components().any(|part| self.is_kept(part))
            })
        };
        !paths.is_empty() && paths.iter().all(is_open)
    }

    fn is_kept(&self, part: Component<'_>) -> bool {
        // Some file systems leave out characters that nobody sees.
        let name = part.as_os_str().to_string_lossy();
        let name: String = name.chars().filter(char::is_ascii).collect();
        let mut kept = self.settings.iter().chain([&GIT]);
        kept.any(|kept| name.eq_ignore_ascii_case(kept))
    }

    /// All are files of the bot that it reads.
    pub(crate) fn are_readable(&self, paths: &[&Path]) -> bool {
        let is_readable = |path: &&Path| {
            let path = self.resolve(path);
            path.is_some_and(|path| self.reads.iter().any(|folder| path.starts_with(folder)))
        };
        !paths.is_empty() && paths.iter().all(is_readable)
    }

    /// The folders whose files the bot must not change.
    pub(crate) fn locked_folders(&self) -> &[PathBuf] {
        &self.locked
    }

    /// The first of them that the bot must not change.
    pub(crate) fn locked(&self, paths: &[&Path]) -> Option<String> {
        let is_locked = |path: &Path| {
            let full = self.host.folder.join(path);
            let real = self.resolve(path).unwrap_or(full);
            self.locked.iter().any(|folder| is_within(&real, folder))
        };
        let path = paths.iter().find(|path| is_locked(path))?;
        Some(path.to_string_lossy().into_owned())
    }

    /// Whether what can change all within `path` could change such a file. `None` is a place that
    /// is not known.
    pub(crate) fn reaches_locked(&self, path: Option<&Path>) -> bool {
        let reaches = |locked: &PathBuf| {
            path.is_none_or(|path| {
                let full = self.host.folder.join(path);
                meets(locked, &self.resolve(path).unwrap_or(full))
            })
        };
        self.locked.iter().any(reaches)
    }

    /// Whether the agent could edit such a file as one of its own folder.
    pub(crate) fn has_locked_within(&self) -> bool {
        let folder = self.folder.as_ref().unwrap_or(&self.host.folder);
        self.locked.iter().any(|locked| meets(locked, folder))
    }
}

/// Whether one of the two folders is in the other.
pub fn meets(one: &Path, other: &Path) -> bool {
    is_within(one, other) || is_within(other, one)
}

/// Whatever the case: most volumes do not tell it apart.
fn is_within(path: &Path, folder: &Path) -> bool {
    let fold = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    fold(path).starts_with(fold(folder))
}
