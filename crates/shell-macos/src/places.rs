// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where a path leads, for deciding what an agent may touch without the user.

use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

/// The user's files are here too, under a second name.
const DATA_VOLUME: &str = "/System/Volumes/Data";

/// `path` with links and `..` followed and names in the case that the disk has. The end of it may be
/// missing. `None` if it is not certain where a file with that path would be.
pub(crate) fn resolve(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut real = PathBuf::from("/");
    let mut is_missing = false;
    for part in path.components() {
        match part {
            Component::Normal(name) if is_missing => real.push(name),
            Component::Normal(name) => {
                let next = real.join(name);
                match next.symlink_metadata() {
                    // Fails for a link that leads nowhere.
                    Ok(_) => real = first_name(next.canonicalize().ok()?),
                    Err(error) if error.kind() == ErrorKind::NotFound => {
                        is_missing = true;
                        real = next;
                    }
                    Err(_) => return None,
                }
            }
            Component::ParentDir if is_missing => return None,
            Component::ParentDir => {
                real.pop();
            }
            _ => {}
        }
    }
    Some(real)
}

fn first_name(path: PathBuf) -> PathBuf {
    let Ok(rest) = path.strip_prefix(DATA_VOLUME) else {
        return path;
    };
    let first = Path::new("/").join(rest);
    let identity = |path: &Path| path.metadata().ok().map(|file| (file.dev(), file.ino()));
    if identity(&first).is_some_and(|file| Some(file) == identity(&path)) {
        first
    } else {
        path
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_path_leads_where_a_file_would_be() {
        let root = std::env::temp_dir().join(redshift_core::id::new_id());
        std::fs::create_dir_all(root.join("Work/.git/hooks")).unwrap();
        std::fs::create_dir_all(root.join("other")).unwrap();
        std::fs::write(root.join("Work/a.txt"), "a").unwrap();
        symlink(root.join("other"), root.join("Work/out")).unwrap();
        symlink(".git/hooks", root.join("Work/hooks")).unwrap();
        symlink(root.join("nowhere"), root.join("Work/broken")).unwrap();
        let real = root.canonicalize().unwrap();
        let leads = |path: &str| {
            let path = resolve(&root.join(path))?;
            Some(path.strip_prefix(&real).ok()?.to_str()?.to_owned())
        };
        for (path, expected) in [
            ("Work/a.txt", Some("Work/a.txt")),
            ("Work/new/b.txt", Some("Work/new/b.txt")),
            ("Work/out/new.txt", Some("other/new.txt")),
            ("Work/out/../b.txt", Some("b.txt")),
            ("Work/hooks/pre-commit", Some("Work/.git/hooks/pre-commit")),
            ("Work/../other/x", Some("other/x")),
            ("Work/new/../../other/x", None),
            ("Work/broken", None),
            ("Work/broken/x", None),
            ("Work/a.txt/x", None),
        ] {
            assert_eq!(leads(path).as_deref(), expected, "{path}");
        }
        assert_eq!(resolve(Path::new("a.txt")), None);
        // Where the volume does not tell cases apart, both are one file.
        if root.join("work/A.TXT").exists() {
            assert_eq!(leads("work/A.TXT").as_deref(), Some("Work/a.txt"));
        }
        let twin = Path::new(DATA_VOLUME).join(real.strip_prefix("/").unwrap());
        if twin.exists() {
            assert_eq!(resolve(&twin.join("Work/new")), Some(real.join("Work/new")));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
