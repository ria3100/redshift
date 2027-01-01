// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The files a bot remembers in, on this Mac only. Every change is made under a lock and adds to what
//! the files say by then, so sessions that remember at once, and the user's editor, lose nothing of
//! each other.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use redshift_core::bot::{folder_name, is_folder_name};
use redshift_core::log;
use redshift_core::memory::{INDEX, Note, TOPICS, merged};
use redshift_os::files::{Opening as _, make_folder, open_without_links as open};
use redshift_os::sha256;

use crate::bots::{Problem, check_folder, replace, text_of};

/// In the folder of the user's own bots; hidden, so that no bot has this name.
const PROJECTS: &str = ".projects";
const LOCK: &str = ".lock";
/// Characters of a project's mark in the name of its folder.
const MARK_LENGTH: usize = 12;
/// Bytes of a file.
const MAX_BYTES: usize = 64 * 1024;
const MAX_TOPICS: usize = 100;

/// Where a bot remembers. The folder may not exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Memory {
    /// The folder of the user's own bots, which holds all memories.
    root: PathBuf,
    /// From there.
    path: PathBuf,
}

/// Holds the memories of the bots of the project in this folder, from the user's own bots on.
fn of_bots(project: &Path) -> Option<PathBuf> {
    let name = project.file_name()?.to_string_lossy();
    let mark = sha256(project.as_os_str().as_encoded_bytes());
    let folder = format!("{}-{}", folder_name(&name), &mark[..MARK_LENGTH]);
    Some(Path::new(PROJECTS).join(folder))
}

/// A file of a memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Page {
    /// Its path in the memory's folder.
    pub(crate) file: String,
    pub(crate) text: String,
}

/// What the user made of a page.
pub(crate) struct Edit {
    pub(crate) file: String,
    /// What the page said when it was shown.
    pub(crate) base: String,
    pub(crate) text: String,
}

impl Memory {
    /// Of one of the user's own bots, in its folder.
    pub(crate) fn of_own(root: &Path, bot: &str) -> Option<Self> {
        is_folder_name(bot).then(|| Self {
            root: root.to_path_buf(),
            path: bot.into(),
        })
    }

    /// Of a bot of the project in this folder. All worktrees of the project have the same.
    pub(crate) fn of_project(root: &Path, project: &Path, bot: &str) -> Option<Self> {
        let folder = of_bots(project)?;
        is_folder_name(bot).then(|| Self {
            root: root.to_path_buf(),
            path: folder.join(bot),
        })
    }

    /// Has the bots of a project whose folder moved find what they remember. Returns where that still
    /// is if it could not, as there is something for the new folder already.
    pub(crate) fn move_project(root: &Path, from: &Path, to: &Path) -> Result<(), PathBuf> {
        let (Some(from), Some(to)) = (of_bots(from), of_bots(to)) else {
            return Ok(());
        };
        let (from, to) = (root.join(from), root.join(to));
        if from == to || from.symlink_metadata().is_err() {
            return Ok(());
        }
        // An empty folder makes way; one with something in it does not.
        std::fs::rename(&from, &to).map_err(|error| {
            log::could_not("move what bots remember", &error);
            from
        })
    }

    pub(crate) fn folder(&self) -> PathBuf {
        self.root.join(&self.path)
    }

    /// From the folder of the user's own bots.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// The folder without links, those of the user on the way to the bots excepted.
    fn real(&self) -> io::Result<PathBuf> {
        Ok(self.root.canonicalize()?.join(&self.path))
    }

    /// What is in [`INDEX`].
    pub(crate) fn index(&self) -> Result<String, Problem> {
        match self.real() {
            Ok(folder) => text_or_none(&folder.join(INDEX)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(error.into()),
        }
    }

    /// [`INDEX`], which may be empty, and the topics by name.
    pub(crate) fn pages(&self) -> Result<Vec<Page>, Problem> {
        let mut pages = vec![Page {
            file: INDEX.to_owned(),
            text: self.index()?,
        }];
        let names = match self.real().map_err(Problem::from).and_then(|f| topics(&f)) {
            Err(problem) if problem.is_missing() => return Ok(pages),
            names => names?,
        };
        let folder = self.real()?;
        for name in names {
            let file = format!("{TOPICS}/{name}");
            let text = text_of(&folder.join(&file), MAX_BYTES)
                .map_err(|problem| Problem::In(file.clone(), Box::new(problem)))?;
            pages.push(Page { file, text });
        }
        Ok(pages)
    }

    /// Adds the note. `false` if it is there already.
    pub(crate) fn add(&self, note: &Note) -> Result<bool, Problem> {
        let (folder, _lock) = self.lock()?;
        let mut is_new = false;
        // First, so that no line leads to a file that is not there.
        if let Some(topic) = &note.topic {
            let topics_folder = folder.join(TOPICS);
            make(&topics_folder)?;
            let path = topics_folder.join(&topic.file);
            let old = text_or_none(&path)?;
            if old.is_empty() && topics(&folder)?.len() >= MAX_TOPICS {
                return Err(Problem::Full);
            }
            if let Some(text) = topic.added_to(&old) {
                write(&path, &text)?;
                is_new = true;
            }
        }
        let path = folder.join(INDEX);
        if let Some(text) = note.added_to(&text_or_none(&path)?) {
            write(&path, &text)?;
            is_new = true;
        }
        Ok(is_new)
    }

    /// Writes what the user made of the pages; an empty topic is removed. Nothing is written if one
    /// of them was changed other than by adding to it.
    pub(crate) fn save(&self, edits: &[Edit]) -> Result<(), Problem> {
        let (folder, _lock) = self.lock()?;
        let mut texts = Vec::new();
        for edit in edits {
            let is_page = edit.file == INDEX
                || edit
                    .file
                    .strip_prefix(TOPICS)
                    .and_then(|name| name.strip_prefix('/'))
                    .is_some_and(is_topic);
            if !is_page {
                return Err(Problem::BadName);
            }
            let path = folder.join(&edit.file);
            let now = text_or_none(&path)?;
            let text = merged(&edit.base, &edit.text, &now).ok_or(Problem::Changed)?;
            if text.len() > MAX_BYTES {
                return Err(Problem::Full);
            }
            texts.push((path, text));
        }
        for (path, text) in texts {
            if text.is_empty() {
                match std::fs::remove_file(path) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => {
                        return Err(error.into());
                    }
                    _ => {}
                }
            } else {
                write(&path, &text)?;
            }
        }
        Ok(())
    }

    /// The folder, and the lock on it until it is dropped.
    fn lock(&self) -> Result<(PathBuf, File), Problem> {
        let mut folder = self.root.canonicalize()?;
        if self.path.starts_with(PROJECTS) {
            for part in &self.path {
                folder.push(part);
                make(&folder)?;
            }
        } else {
            // Without it the bot is gone.
            folder.push(&self.path);
            check_folder(&folder)?;
        }
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .private()
            .without_links()
            .open(folder.join(LOCK))?;
        lock.lock()?;
        Ok((folder, lock))
    }
}

fn is_topic(name: &str) -> bool {
    is_folder_name(name) && Path::new(name).extension().is_some_and(|kind| kind == "md")
}

fn topics(folder: &Path) -> Result<Vec<String>, Problem> {
    let folder = folder.join(TOPICS);
    check_folder(&folder)?;
    let mut names: Vec<String> = std::fs::read_dir(folder)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| is_topic(name))
        .collect();
    names.sort();
    Ok(names)
}

fn make(folder: &Path) -> Result<(), Problem> {
    match make_folder(folder) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error.into()),
        _ => check_folder(folder),
    }
}

fn text_or_none(path: &Path) -> Result<String, Problem> {
    match open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        _ => text_of(path, MAX_BYTES),
    }
}

fn write(path: &Path, text: &str) -> Result<(), Problem> {
    if text.len() > MAX_BYTES {
        return Err(Problem::Full);
    }
    replace(path, text, || Ok(()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use redshift_core::id::new_id;

    use super::*;

    struct Root(PathBuf);

    impl Root {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("redshift-memory-{}", new_id()));
            fs::create_dir_all(path.join("review")).unwrap();
            Self(path)
        }

        fn own(&self) -> Memory {
            Memory::of_own(&self.0, "review").unwrap()
        }

        fn project(&self, project: &str) -> Memory {
            Memory::of_project(&self.0, Path::new(project), "review").unwrap()
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn note(text: &str) -> Note {
        Note::new(text, None, None).unwrap()
    }

    fn edit(file: &str, base: &str, text: &str) -> Edit {
        Edit {
            file: file.into(),
            base: base.into(),
            text: text.into(),
        }
    }

    #[test]
    fn what_a_projects_bots_remember_goes_with_its_folder() {
        let root = Root::new();
        let go = |to: &str| Memory::move_project(&root.0, Path::new("/old/shop"), Path::new(to));
        assert_eq!(go("/new/shop"), Ok(()), "there is nothing yet");
        let old = root.project("/old/shop").folder();
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join(INDEX), "one").unwrap();
        assert_eq!(go("/new/shop"), Ok(()));
        let new = root.project("/new/shop").folder();
        assert_eq!(fs::read_to_string(new.join(INDEX)).unwrap(), "one");
        fs::create_dir_all(&old).unwrap();
        assert_eq!(go("/new/shop"), Err(old.parent().unwrap().into()));
        assert_eq!(fs::read_to_string(new.join(INDEX)).unwrap(), "one");
    }

    #[test]
    fn bots_with_the_same_name_remember_apart() {
        let root = Root::new();
        let all = [root.own(), root.project("/a/shop"), root.project("/b/shop")];
        for (index, memory) in all.iter().enumerate() {
            assert!(memory.add(&note(&index.to_string())).unwrap());
        }
        for (index, memory) in all.iter().enumerate() {
            assert_eq!(memory.index().unwrap(), format!("- {index}\n"));
        }
        for bot in ["..", "../x", ".projects", "a/b"] {
            assert_eq!(Memory::of_own(&root.0, bot), None, "{bot}");
        }
    }

    #[test]
    fn details_are_kept_by_topic() {
        let root = Root::new();
        let memory = root.own();
        assert_eq!(memory.pages().unwrap().len(), 1, "an empty index");
        let of = |details: &str| Note::new("Release", Some("Release"), Some(details)).unwrap();
        assert!(memory.add(&of("One")).unwrap());
        assert!(memory.add(&of("Two")).unwrap());
        assert!(!memory.add(&of("Two")).unwrap(), "it is there");
        let pages: Vec<_> = memory
            .pages()
            .unwrap()
            .into_iter()
            .map(|page| (page.file, page.text))
            .collect();
        assert_eq!(
            pages,
            [
                (INDEX.into(), "- Release (memory/Release.md)\n".into()),
                ("memory/Release.md".to_owned(), "One\n\nTwo\n".to_owned())
            ]
        );
        memory
            .save(&[edit("memory/Release.md", "One\n\nTwo\n", " ")])
            .unwrap();
        assert_eq!(memory.pages().unwrap().len(), 1);
    }

    #[test]
    fn sessions_and_the_editor_lose_nothing_of_each_other() {
        let root = Root::new();
        let memory = root.project("/a/shop");
        memory.add(&note("old")).unwrap();
        let base = memory.index().unwrap();
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let memory = &memory;
                scope.spawn(move || {
                    for index in 0..10 {
                        memory.add(&note(&format!("{thread}.{index}"))).unwrap();
                    }
                });
            }
            scope.spawn(|| memory.save(&[edit(INDEX, &base, "- edited\n")]).unwrap());
        });
        let index = memory.index().unwrap();
        assert_eq!(index.lines().count(), 81, "{index}");
        assert!(index.starts_with("- edited\n") && !index.contains("- old"));
        let changed = memory.save(&[edit(INDEX, "- old\n", "")]);
        assert!(matches!(changed, Err(Problem::Changed)), "{changed:?}");
    }

    #[test]
    fn nothing_is_written_outside_the_memory() {
        let root = Root::new();
        let memory = root.own();
        for file in ["../x.md", "SOUL.md", "memory/../SOUL.md", "memory/.x.md"] {
            assert!(memory.save(&[edit(file, "", "x")]).is_err(), "{file}");
        }
        let outside = Root::new();
        symlink(&outside.0, root.0.join("review/memory")).unwrap();
        let topic = Note::new("a", Some("t"), Some("d")).unwrap();
        assert!(matches!(memory.add(&topic), Err(Problem::Link)));
        assert_eq!(fs::read_dir(&outside.0).unwrap().count(), 1);
        fs::remove_dir_all(root.0.join("review")).unwrap();
        assert!(memory.add(&note("a")).is_err(), "the bot is gone");
        assert!(!root.0.join("review").exists());
    }

    #[test]
    fn a_full_memory_takes_no_more() {
        let root = Root::new();
        let memory = root.own();
        fs::write(root.0.join("review").join(INDEX), "x".repeat(MAX_BYTES)).unwrap();
        assert!(matches!(memory.add(&note("a")), Err(Problem::Full)));
        assert_eq!(memory.index().unwrap().len(), MAX_BYTES);
    }
}
