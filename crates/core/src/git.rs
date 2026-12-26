// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The branch a folder is on, read from the repository's files without running git.

use std::path::{Path, PathBuf};

/// Characters of a commit shown for a detached HEAD.
const SHORT_COMMIT: usize = 7;

/// The checked-out branch (or short commit) of the repository `folder` is in.
pub fn branch(folder: &Path) -> Option<String> {
    let head = std::fs::read_to_string(git_dir(folder)?.join("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: ") {
        Some(reference) => reference
            .strip_prefix("refs/heads/")
            .unwrap_or(reference)
            .to_owned(),
        None => head.chars().take(SHORT_COMMIT).collect(),
    })
}

fn git_dir(folder: &Path) -> Option<PathBuf> {
    folder.ancestors().find_map(|dir| {
        let entry = dir.join(".git");
        if entry.is_dir() {
            return Some(entry);
        }
        // In a worktree or submodule, `.git` is a file that names the directory.
        let text = std::fs::read_to_string(&entry).ok()?;
        Some(dir.join(text.trim().strip_prefix("gitdir: ")?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::new_id;

    #[test]
    fn reads_branches_worktrees_and_detached_heads() {
        let root = std::env::temp_dir().join(format!("redshift-git-{}", new_id()));
        let inner = root.join("repo/src");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::create_dir_all(root.join("repo/.git/worktrees/w")).unwrap();
        let head = root.join("repo/.git/HEAD");

        std::fs::write(&head, "ref: refs/heads/feature/zip\n").unwrap();
        assert_eq!(branch(&inner).as_deref(), Some("feature/zip"));

        std::fs::write(&head, "0123456789abcdef\n").unwrap();
        assert_eq!(branch(&inner).as_deref(), Some("0123456"));

        let worktree = root.join("w");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(worktree.join(".git"), "gitdir: ../repo/.git/worktrees/w\n").unwrap();
        std::fs::write(
            root.join("repo/.git/worktrees/w/HEAD"),
            "ref: refs/heads/w\n",
        )
        .unwrap();
        assert_eq!(branch(&worktree).as_deref(), Some("w"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
