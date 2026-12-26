// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The folders of bots: a project's in `.agents/bots`, and the user's own. A project's come with
//! its repository: no symbolic link is followed, so that none leads out of it, and what is not
//! understood is told rather than guessed.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use redshift_core::bot::{
    SKILL, SKILLS, SOUL, Skill, Soul, folder_name, is_folder_name, same_name,
};
use redshift_core::id::new_id;
use redshift_core::text::visible;
use redshift_core::workspace::title_of;

use crate::cocoa::sha256;

const PARTS: [&str; 2] = [".agents", "bots"];
/// Where a project has its bots.
pub(crate) const FOLDER: &str = ".agents/bots";
const MAX_BOTS: usize = 50;
/// Bytes of a `SOUL.md`.
const MAX_SOUL: usize = 32 * 1024;
/// Of one of the user's own, which may be from before there was a limit.
const MAX_OWN_SOUL: usize = 256 * 1024;
/// Of all skills of a bot together, folders included in the count.
const MAX_SKILL_FILES: usize = 100;
const MAX_SKILL_BYTES: usize = 512 * 1024;
const MAX_DEPTH: usize = 8;
/// The Finder leaves it in any folder.
const FINDER_FILE: &str = ".DS_Store";

/// Where bots are.
#[derive(Debug, Clone)]
pub(crate) enum Home {
    /// The folder of the project.
    Project(PathBuf),
    /// The folder of the user's own bots, which every project has.
    Own(PathBuf),
}

/// What a bot's folder says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Read {
    /// To be shown: one short line, with hidden characters as codes.
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) soul: Soul,
    pub(crate) skills: Vec<Skill>,
    /// Every file that counts with its path in the folder and its text; `SOUL.md` is the first.
    pub(crate) files: Vec<(String, String)>,
    /// Tells this content from any other.
    pub(crate) mark: String,
}

impl Read {
    /// All of `SOUL.md`.
    pub(crate) fn text(&self) -> &str {
        &self.files[0].1
    }

    pub(crate) fn skill_files(&self) -> &[(String, String)] {
        &self.files[1..]
    }
}

/// A bot, or why there is none in the folder.
#[derive(Debug)]
pub(crate) struct Found {
    /// The folder's name, or [`FOLDER`] for a problem with all of them.
    pub(crate) folder: String,
    pub(crate) bot: Result<Head, Problem>,
}

/// What a list of bots shows.
#[derive(Debug)]
pub(crate) struct Head {
    pub(crate) name: String,
    pub(crate) description: String,
}

#[derive(Debug)]
pub(crate) enum Problem {
    Link,
    TooLarge(usize),
    TooMany,
    Skills,
    NoText,
    NoFile,
    NoSoul,
    BadName,
    SameName,
    Changed,
    /// Nothing more can be remembered.
    Full,
    /// With a file of the folder.
    In(String, Box<Self>),
    Other(io::Error),
}

impl Problem {
    pub(crate) fn text(&self) -> String {
        match self {
            Self::Link => tr!("bots-problem-link"),
            Self::TooLarge(size) => tr!("bots-problem-large", size = size / 1024),
            Self::TooMany => tr!("bots-problem-many", count = MAX_BOTS),
            Self::Skills => tr!(
                "bots-problem-skills",
                count = MAX_SKILL_FILES,
                size = MAX_SKILL_BYTES / 1024
            ),
            Self::NoText => tr!("bots-problem-text"),
            Self::NoFile => tr!("bots-problem-file"),
            Self::NoSoul => tr!("bots-problem-soul"),
            Self::BadName => tr!("bots-problem-folder"),
            Self::SameName => tr!("bots-problem-name"),
            Self::Changed => tr!("bots-problem-changed"),
            Self::Full => tr!("bots-problem-full"),
            Self::In(file, problem) => {
                tr!(
                    "bots-problem-in",
                    file = visible(file),
                    reason = problem.text()
                )
            }
            Self::Other(error) => error.to_string(),
        }
    }

    pub(crate) fn is_missing(&self) -> bool {
        matches!(self, Self::Other(error) if error.kind() == ErrorKind::NotFound)
    }

    fn of(self, file: &str) -> Self {
        Self::In(file.to_owned(), Box::new(self))
    }
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        match error.raw_os_error() {
            Some(libc::ELOOP) => Self::Link,
            Some(libc::ENOTDIR) => Self::NoFile,
            _ => Self::Other(error),
        }
    }
}

/// What a bot's `SOUL.md` is to say.
pub(crate) struct Draft {
    pub(crate) name: String,
    /// What follows the heading.
    pub(crate) body: String,
}

/// What came of saving a [`Draft`].
#[derive(Debug)]
pub(crate) struct Saved {
    pub(crate) folder: String,
    pub(crate) read: Read,
    /// The skills are those the bot had when it was opened to be edited.
    pub(crate) same_skills: bool,
}

impl Home {
    /// The folder with the bots. The links on the way to the project or to the user's own bots are
    /// followed; those are the user's.
    fn path(&self) -> io::Result<PathBuf> {
        Ok(match self {
            Self::Project(project) => project.canonicalize()?.join(FOLDER),
            Self::Own(folder) => folder.canonicalize()?,
        })
    }

    fn bot(&self, folder: &str) -> Result<PathBuf, Problem> {
        if !is_folder_name(folder) {
            return Err(Problem::BadName);
        }
        Ok(self.path()?.join(folder))
    }

    /// The same, made if there is none.
    fn made(&self) -> Result<PathBuf, Problem> {
        match self {
            Self::Project(project) => {
                let mut folder = project.canonicalize()?;
                for part in PARTS {
                    folder.push(part);
                    match DirBuilder::new().create(&folder) {
                        Err(error) if error.kind() != ErrorKind::AlreadyExists => {
                            return Err(error.into());
                        }
                        _ => check_folder(&folder)?,
                    }
                }
                Ok(folder)
            }
            Self::Own(folder) => {
                DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(folder)?;
                Ok(folder.canonicalize()?)
            }
        }
    }

    fn max_soul(&self) -> usize {
        match self {
            Self::Project(_) => MAX_SOUL,
            Self::Own(_) => MAX_OWN_SOUL,
        }
    }

    /// Whether two bots cannot have the same name.
    fn is_strict(&self) -> bool {
        matches!(self, Self::Project(_))
    }
}

/// Opens it unless a part of `path` is a symbolic link.
pub(crate) fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        // A pipe would block.
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(path)
}

pub(crate) fn check_folder(path: &Path) -> Result<(), Problem> {
    if open(path)?.metadata()?.is_dir() {
        Ok(())
    } else {
        Err(Problem::NoFile)
    }
}

/// All bots, by folder. One that is there but cannot be used is among them with the reason.
pub(crate) fn read_all(home: &Home) -> Vec<Found> {
    let names = match names(home) {
        Ok(names) => names,
        Err(problem) if problem.is_missing() => return Vec::new(),
        Err(problem) => {
            return vec![Found {
                folder: FOLDER.to_owned(),
                bot: Err(problem),
            }];
        }
    };
    let mut found: Vec<Found> = Vec::new();
    for folder in names.iter().take(MAX_BOTS) {
        let bot = read(home, folder).and_then(|bot| {
            let taken = found
                .iter()
                .filter_map(|other| other.bot.as_ref().ok())
                .any(|other| same_name(&other.name, &bot.name));
            if taken && home.is_strict() {
                Err(Problem::SameName)
            } else {
                Ok(Head {
                    name: bot.name,
                    description: bot.description,
                })
            }
        });
        found.push(Found {
            folder: folder.clone(),
            bot,
        });
    }
    if names.len() > MAX_BOTS {
        found.push(Found {
            folder: FOLDER.to_owned(),
            bot: Err(Problem::TooMany),
        });
    }
    found
}

/// The names of the folders, and of the links, which are told as a problem.
fn names(home: &Home) -> Result<Vec<String>, Problem> {
    let folder = home.path()?;
    check_folder(&folder)?;
    let mut names: Vec<String> = std::fs::read_dir(folder)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let is_file = entry.file_type().ok()?.is_file();
            let name = entry.file_name().to_string_lossy().into_owned();
            (!is_file && !name.starts_with('.')).then_some(name)
        })
        .collect();
    names.sort();
    Ok(names)
}

pub(crate) fn read(home: &Home, folder: &str) -> Result<Read, Problem> {
    let path = home.bot(folder)?;
    check_folder(&path)?;
    let text = text_of(&path.join(SOUL), home.max_soul()).map_err(|problem| {
        if problem.is_missing() {
            Problem::NoSoul
        } else {
            problem.of(SOUL)
        }
    })?;
    let soul = Soul::parse(&text);
    let mut files = vec![(SOUL.to_owned(), text)];
    let mut left = Left {
        files: MAX_SKILL_FILES,
        bytes: MAX_SKILL_BYTES,
    };
    read_folder(&path, SKILLS, 0, &mut left, &mut files)?;
    Ok(Read {
        name: title_of(&visible(soul.name.as_deref().unwrap_or(folder))),
        description: soul.description(),
        skills: skills(&files)?,
        mark: mark(&files),
        soul,
        files,
    })
}

/// How much more is read of a bot's skills.
struct Left {
    files: usize,
    bytes: usize,
}

/// Reads all files below `relative` in the bot's folder.
fn read_folder(
    bot: &Path,
    relative: &str,
    depth: usize,
    left: &mut Left,
    files: &mut Vec<(String, String)>,
) -> Result<(), Problem> {
    let folder = bot.join(relative);
    match check_folder(&folder) {
        Err(problem) if depth == 0 && problem.is_missing() => return Ok(()),
        checked => checked.map_err(|problem| problem.of(relative))?,
    }
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == FINDER_FILE {
            continue;
        }
        left.files = left.files.checked_sub(1).ok_or(Problem::Skills)?;
        let name = name
            .into_string()
            .map_err(|name| Problem::BadName.of(&name.to_string_lossy()))?;
        entries.push((format!("{relative}/{name}"), entry.file_type()?.is_dir()));
    }
    entries.sort();
    for (path, is_folder) in entries {
        if is_folder {
            if depth == MAX_DEPTH {
                return Err(Problem::Skills);
            }
            read_folder(bot, &path, depth + 1, left, files)?;
            continue;
        }
        let text = text_of(&bot.join(&path), left.bytes).map_err(|problem| match problem {
            Problem::TooLarge(_) => Problem::Skills,
            other => other.of(&path),
        })?;
        left.bytes -= text.len();
        files.push((path, text));
    }
    Ok(())
}

/// The skills among a bot's files.
fn skills(files: &[(String, String)]) -> Result<Vec<Skill>, Problem> {
    let mut skills = Vec::new();
    for (path, text) in files {
        let mut parts = path.split('/');
        if let (Some(SKILLS), Some(name), Some(SKILL), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        {
            if !is_folder_name(name) {
                return Err(Problem::BadName.of(path));
            }
            skills.push(Skill::parse(name, text));
        }
    }
    Ok(skills)
}

fn mark(files: &[(String, String)]) -> String {
    let mut all = Vec::new();
    for (path, text) in files {
        // With the lengths no two sets of files are the same bytes.
        for part in [path, text] {
            all.extend((part.len() as u64).to_be_bytes());
            all.extend(part.as_bytes());
        }
    }
    sha256(&all)
}

pub(crate) fn text_of(path: &Path, max: usize) -> Result<String, Problem> {
    let file = open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Problem::NoFile);
    }
    let mut bytes = Vec::new();
    // What counts is what is read: the file may grow meanwhile.
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(Problem::TooLarge(max));
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.contains('\0'))
        .ok_or(Problem::NoText)
}

/// Writes a new bot, or the `SOUL.md` of the one in the folder if its content still has the mark.
pub(crate) fn save(home: &Home, of: Option<(&str, &str)>, draft: &Draft) -> Result<Saved, Problem> {
    let own = of.map(|(folder, _)| folder);
    let taken = home.is_strict()
        && read_all(home).iter().any(|other| {
            Some(other.folder.as_str()) != own
                && other
                    .bot
                    .as_ref()
                    .is_ok_and(|bot| same_name(&bot.name, &draft.name))
        });
    if taken {
        return Err(Problem::SameName);
    }
    let name = draft.name.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut soul = Soul {
        name: Some(name),
        body: draft.body.trim().to_owned(),
    };
    let Some((folder, mark)) = of else {
        let text = checked(home, &soul)?;
        let folder = free_folder(home, &draft.name, &[])?;
        make(home, &folder, &text)?;
        return Ok(Saved {
            read: read(home, &folder)?,
            folder,
            same_skills: true,
        });
    };
    let before = read(home, folder)?;
    if before.mark != mark {
        return Err(Problem::Changed);
    }
    if before.name == draft.name.trim() {
        // What is shown of the name can be less than there is.
        soul.name.clone_from(&before.soul.name);
    }
    if soul != before.soul {
        let path = home.bot(folder)?.join(SOUL);
        replace(&path, &checked(home, &soul)?, || {
            if read(home, folder)?.mark == mark {
                Ok(())
            } else {
                Err(Problem::Changed)
            }
        })?;
    }
    let read = read(home, folder)?;
    Ok(Saved {
        folder: folder.to_owned(),
        same_skills: read.skill_files() == before.skill_files(),
        read,
    })
}

fn checked(home: &Home, soul: &Soul) -> Result<String, Problem> {
    let text = soul.write();
    if text.len() > home.max_soul() {
        return Err(Problem::TooLarge(home.max_soul()));
    }
    Ok(text)
}

/// The name of a folder for a bot called `name` that is neither there nor among `taken`.
pub(crate) fn free_folder(home: &Home, name: &str, taken: &[String]) -> Result<String, Problem> {
    let folder = home.made()?;
    let stem = folder_name(name);
    let mut count = 1;
    loop {
        let name = if count == 1 {
            stem.clone()
        } else {
            format!("{stem}-{count}")
        };
        let is_free = match std::fs::symlink_metadata(folder.join(&name)) {
            Err(error) if error.kind() == ErrorKind::NotFound => true,
            Err(error) => return Err(error.into()),
            Ok(_) => false,
        };
        if is_free && !taken.iter().any(|other| same_name(other, &name)) {
            return Ok(name);
        }
        count += 1;
    }
}

/// Makes the folder with this `SOUL.md`, unless it has one.
pub(crate) fn make(home: &Home, folder: &str, soul: &str) -> Result<(), Problem> {
    let path = home.made()?.join(folder);
    match DirBuilder::new().create(&path) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error.into()),
        _ => check_folder(&path)?,
    }
    let path = path.join(SOUL);
    match open(&path) {
        Err(error) if error.kind() == ErrorKind::NotFound => replace(&path, soul, || Ok(())),
        Err(error) => Err(error.into()),
        Ok(_) => Ok(()),
    }
}

/// Writes the file at once or not at all, and not if `check` fails when all is ready.
pub(crate) fn replace(
    path: &Path,
    text: &str,
    check: impl FnOnce() -> Result<(), Problem>,
) -> Result<(), Problem> {
    let temporary = path.with_file_name(format!(".{}.tmp", new_id()));
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW_ANY)
            .open(&temporary)?;
        if let Ok(old) = open(path) {
            file.set_permissions(old.metadata()?.permissions())?;
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        check()?;
        std::fs::rename(&temporary, path).map_err(Problem::from)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// Where the bot is, to be shown in the Finder. It may be a link.
pub(crate) fn place(home: &Home, folder: &str) -> Option<PathBuf> {
    let bots = match home {
        Home::Project(project) => project.join(FOLDER),
        Home::Own(folder) => folder.clone(),
    };
    if folder == FOLDER {
        Some(bots)
    } else {
        // One that cannot be used because of its name can still be shown.
        (!folder.contains('/') && !folder.starts_with('.')).then(|| bots.join(folder))
    }
}

/// Where the bot is, if it is a folder and no link leads there.
pub(crate) fn regular(home: &Home, folder: &str) -> Result<PathBuf, Problem> {
    let path = home.bot(folder)?;
    check_folder(&path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    struct Project(PathBuf);

    impl Project {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("redshift-bots-{}", new_id()));
            fs::create_dir_all(path.join(FOLDER)).unwrap();
            Self(path)
        }

        fn home(&self) -> Home {
            Home::Project(self.0.clone())
        }

        fn path(&self, path: &str) -> PathBuf {
            self.0.join(FOLDER).join(path)
        }

        fn write(&self, path: &str, text: impl AsRef<[u8]>) {
            let path = self.path(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn text(&self, path: &str) -> String {
            fs::read_to_string(self.path(path)).unwrap()
        }

        fn read(&self, folder: &str) -> Result<Read, Problem> {
            read(&self.home(), folder)
        }

        fn save(&self, of: Option<(&str, &str)>, name: &str, body: &str) -> Result<Saved, Problem> {
            let draft = Draft {
                name: name.into(),
                body: body.into(),
            };
            save(&self.home(), of, &draft)
        }

        /// Each folder with its bot's name, or with the problem.
        fn found(&self) -> Vec<(String, String)> {
            read_all(&self.home())
                .into_iter()
                .map(|found| {
                    let what = match found.bot {
                        Ok(bot) => bot.name,
                        Err(problem) => format!("{problem:?}"),
                    };
                    (found.folder, what)
                })
                .collect()
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn folders_are_read_or_say_why_not() {
        let project = Project::new();
        let outside = Project::new();
        outside.write("secret/SOUL.md", "Secret");
        project.write("a/SOUL.md", "# Reviewer\n\nReview");
        project.write("b/SOUL.md", "# reviewer");
        project.write("c/notes.md", "no soul");
        project.write("d/SOUL.md", vec![b'x'; MAX_SOUL + 1]);
        project.write("e/SOUL.md", [0xFF, 0xFE]);
        project.write("f/SOUL.md", "a\u{202E}b");
        project.write("g),Bash,Read(x/SOUL.md", "rule");
        project.write("old.md", "no bot");
        project.write(".hidden/SOUL.md", "no bot");
        symlink(outside.path("secret"), project.path("h")).unwrap();
        fs::create_dir(project.path("i")).unwrap();
        symlink(outside.path("secret/SOUL.md"), project.path("i/SOUL.md")).unwrap();
        let expected = [
            ("a", "Reviewer"),
            ("b", "SameName"),
            ("c", "NoSoul"),
            ("d", "In(\"SOUL.md\", TooLarge(32768))"),
            ("e", "In(\"SOUL.md\", NoText)"),
            ("f", "f"),
            ("g),Bash,Read(x", "BadName"),
            ("h", "Link"),
            ("i", "In(\"SOUL.md\", Link)"),
        ];
        assert_eq!(
            project.found(),
            expected.map(|(folder, what)| (folder.to_owned(), what.to_owned()))
        );
        for folder in ["..", "../bots", "h", ".hidden"] {
            assert!(project.read(folder).is_err(), "{folder}");
            assert!(regular(&project.home(), folder).is_err(), "{folder}");
        }
    }

    #[test]
    fn every_file_of_the_skills_counts() {
        let project = Project::new();
        project.write("a/SOUL.md", "# A");
        let none = project.read("a").unwrap();
        assert_eq!(none.skills, []);
        project.write("a/skills/ship/SKILL.md", "Ships.");
        project.write("a/skills/ship/scripts/run.sh", "one");
        project.write("a/skills/.DS_Store", [0xFF]);
        project.write("a/notes.md", "not a part of the bot");
        let first = project.read("a").unwrap();
        let paths: Vec<_> = first.files.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "SOUL.md",
                "skills/ship/SKILL.md",
                "skills/ship/scripts/run.sh"
            ]
        );
        assert_eq!(first.skills, [Skill::parse("ship", "Ships.")]);
        project.write("a/skills/ship/scripts/run.sh", "two");
        let second = project.read("a").unwrap();
        project.write("a/skills/ship/.env", "two");
        let third = project.read("a").unwrap();
        let marks = [&none.mark, &first.mark, &second.mark, &third.mark];
        for (index, mark) in marks.iter().enumerate() {
            assert!(!marks[..index].contains(mark), "{index}");
        }
    }

    #[test]
    fn skills_that_cannot_be_read_are_told() {
        let outside = Project::new();
        outside.write("secret/SKILL.md", "Secret");
        let problem = |prepare: &dyn Fn(&Project)| {
            let project = Project::new();
            project.write("a/SOUL.md", "# A");
            prepare(&project);
            format!("{:?}", project.read("a").unwrap_err())
        };
        let links = |target: &str, path: &str| {
            let (target, path) = (outside.path(target), path.to_owned());
            problem(&move |project: &Project| {
                fs::create_dir_all(project.path("a/skills/x")).unwrap();
                symlink(&target, project.path(&path)).unwrap();
            })
        };
        assert_eq!(
            links("secret/SKILL.md", "a/skills/x/SKILL.md"),
            "In(\"skills/x/SKILL.md\", Link)"
        );
        assert_eq!(links("secret", "a/skills/y"), "In(\"skills/y\", Link)");
        assert_eq!(
            problem(&|project| symlink(outside.path(""), project.path("a/skills")).unwrap()),
            "In(\"skills\", Link)"
        );
        assert_eq!(
            problem(&|project| project.write("a/skills/x/logo.png", [0x89, 0xFF])),
            "In(\"skills/x/logo.png\", NoText)"
        );
        assert_eq!(
            problem(&|project| project.write("a/skills/x*/SKILL.md", "x")),
            "In(\"skills/x*/SKILL.md\", BadName)"
        );
        assert_eq!(
            problem(&|project| {
                for file in ["one", "two"] {
                    let text = vec![b'x'; MAX_SKILL_BYTES / 2 + 1];
                    project.write(&format!("a/skills/{file}"), text);
                }
            }),
            "Skills"
        );
        assert_eq!(
            problem(&|project| {
                for file in 0..=MAX_SKILL_FILES {
                    project.write(&format!("a/skills/{file}"), "x");
                }
            }),
            "Skills"
        );
        assert_eq!(
            problem(&|project| {
                let deep = "x/".repeat(MAX_DEPTH + 1);
                project.write(&format!("a/skills/{deep}SKILL.md"), "x");
            }),
            "Skills"
        );
    }

    #[test]
    fn a_linked_folder_is_neither_read_nor_written() {
        let outside = Project::new();
        outside.write("secret/SOUL.md", "Secret");
        for part in [".agents", FOLDER] {
            let project = Project::new();
            fs::remove_dir_all(project.0.join(part)).unwrap();
            symlink(outside.0.join(part), project.0.join(part)).unwrap();
            assert_eq!(
                project.found(),
                [(FOLDER.to_owned(), "Link".to_owned())],
                "{part}"
            );
            let saved = project.save(None, "New", "Do");
            assert!(matches!(saved, Err(Problem::Link)), "{part}: {saved:?}");
        }
        assert_eq!(outside.found().len(), 1, "nothing was added there");
    }

    #[test]
    fn a_new_bot_replaces_nothing() {
        let project = Project::new();
        fs::remove_dir_all(project.0.join(".agents")).unwrap();
        assert_eq!(project.found(), []);
        let saved = project.save(None, "コード 整理", "Do").unwrap();
        assert_eq!(
            (saved.folder.as_str(), &*saved.read.name),
            ("コード-整理", "コード 整理")
        );
        assert!(matches!(
            project.save(None, "コード 整理 ", "Other"),
            Err(Problem::SameName)
        ));
        let other = project.save(None, "コード/整理", "Other").unwrap();
        assert_eq!(other.folder, "コード-整理-2");
        assert_eq!(project.text("コード-整理/SOUL.md"), "# コード 整理\n\nDo\n");
        make(&project.home(), "コード-整理", "Again").unwrap();
        assert!(project.text("コード-整理/SOUL.md").contains("Do"));
    }

    #[test]
    fn a_bot_changed_elsewhere_is_not_overwritten() {
        let project = Project::new();
        let long = "A".repeat(100);
        project.write("a/SOUL.md", format!("# {long}\nOne\n"));
        let old = project.read("a").unwrap();
        let (name, mark) = (old.name.as_str(), old.mark.as_str());
        let same = project.save(Some(("a", mark)), name, "One").unwrap();
        assert_eq!(same.read.mark, mark, "nothing to write");
        let new = project.save(Some(("a", mark)), name, "Two").unwrap();
        assert_ne!(new.read.mark, mark);
        assert_eq!(project.text("a/SOUL.md"), format!("# {long}\n\nTwo\n"));
        assert!(matches!(
            project.save(Some(("a", mark)), name, "Three"),
            Err(Problem::Changed)
        ));
        let mark = new.read.mark;
        project.write("a/skills/x/SKILL.md", "New");
        assert!(matches!(
            project.save(Some(("a", &mark)), name, "Three"),
            Err(Problem::Changed)
        ));
        let files = fs::read_dir(project.path("a")).unwrap().count();
        assert_eq!(files, 2, "no temporary file stays");
    }

    #[test]
    fn only_so_many_bots_are_read() {
        let project = Project::new();
        for index in 0..=MAX_BOTS {
            project.write(&format!("{index:03}/SOUL.md"), "Do");
        }
        let found = project.found();
        assert_eq!(found.len(), MAX_BOTS + 1);
        assert_eq!(
            found.last().unwrap(),
            &(FOLDER.to_owned(), "TooMany".to_owned())
        );
    }
}
