// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Saving: the workspace in one file, and each task's conversation in its own.

use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::id::is_valid_id;
use crate::timeline::Item;
use crate::workspace::Workspace;

/// Raised when older data can no longer be read as it is.
const VERSION: u32 = 1;

const WORKSPACE_FILE: &str = "workspace.json";
const TASKS_DIR: &str = "tasks";

#[derive(Serialize, Deserialize)]
struct Versioned<T> {
    version: u32,
    data: T,
}

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `None` when nothing was saved. A file that cannot be read is renamed, so that saving does
    /// not overwrite it.
    pub fn load_workspace(&self) -> io::Result<Option<Workspace>> {
        read(&self.root.join(WORKSPACE_FILE))
    }

    pub fn save_workspace(&self, workspace: &Workspace) -> io::Result<()> {
        write(&self.root.join(WORKSPACE_FILE), workspace)
    }

    pub fn load_items(&self, task: &str) -> io::Result<Option<Vec<Item>>> {
        read(&self.task_file(task, "json")?)
    }

    pub fn save_items(&self, task: &str, items: &[Item]) -> io::Result<()> {
        write(&self.task_file(task, "json")?, &items)
    }

    /// Where the agent's error output goes; its folder exists afterwards.
    pub fn log_file(&self, task: &str) -> io::Result<PathBuf> {
        let path = self.task_file(task, "log")?;
        create_private_dir(&self.root.join(TASKS_DIR))?;
        Ok(path)
    }

    pub fn remove_task(&self, task: &str) -> io::Result<()> {
        for extension in ["json", "log"] {
            match std::fs::remove_file(self.task_file(task, extension)?) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    fn task_file(&self, task: &str, extension: &str) -> io::Result<PathBuf> {
        if !is_valid_id(task) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a task ID"));
        }
        Ok(self
            .root
            .join(TASKS_DIR)
            .join(format!("{task}.{extension}")))
    }
}

fn read<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let parsed = serde_json::from_slice::<Versioned<T>>(&bytes)
        .map_err(|error| error.to_string())
        .and_then(|file| {
            (file.version == VERSION)
                .then_some(file.data)
                .ok_or_else(|| format!("unknown version {}", file.version))
        });
    match parsed {
        Ok(data) => Ok(Some(data)),
        Err(reason) => {
            let aside = path.with_extension(format!("unreadable-{}", crate::id::new_id()));
            std::fs::rename(path, &aside)?;
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{reason}; kept as {}", aside.display()),
            ))
        }
    }
}

/// Writes a new file and renames it, so a crash keeps the old contents.
fn write<T: Serialize>(path: &Path, data: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        create_private_dir(dir)?;
    }
    let json = serde_json::to_vec(&Versioned {
        version: VERSION,
        data,
    })?;
    let temporary = path.with_extension("tmp");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(&json)?;
    file.sync_all()?;
    std::fs::rename(&temporary, path)
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::new_id;

    fn store() -> Store {
        Store::new(std::env::temp_dir().join(format!("redshift-store-{}", new_id())))
    }

    #[test]
    fn what_was_saved_is_read() {
        let store = store();
        assert_eq!(store.load_workspace().unwrap(), None);
        let mut workspace = Workspace::default();
        workspace.add_project(Path::new("/tmp/shop"));
        store.save_workspace(&workspace).unwrap();
        assert_eq!(store.load_workspace().unwrap(), Some(workspace));

        let items = [Item::User { text: "hi".into() }];
        store.save_items("a", &items).unwrap();
        assert_eq!(store.load_items("a").unwrap().as_deref(), Some(&items[..]));
        store.remove_task("a").unwrap();
        store.remove_task("a").unwrap();
        assert_eq!(store.load_items("a").unwrap(), None);
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn unreadable_files_are_kept() {
        let store = store();
        std::fs::create_dir_all(&store.root).unwrap();
        std::fs::write(store.root.join(WORKSPACE_FILE), "{").unwrap();
        assert!(store.load_workspace().is_err(), "reports the bad file");
        assert_eq!(store.load_workspace().unwrap(), None);
        assert_eq!(
            std::fs::read_dir(&store.root).unwrap().count(),
            1,
            "the bad file is still there under another name"
        );
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn task_ids_cannot_leave_the_folder() {
        assert!(store().save_items("../x", &[]).is_err(), "not an ID");
    }
}
