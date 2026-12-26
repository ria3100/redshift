// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The files of a project's bots, in `.agents/bots`. They come with the repository: no symbolic
//! link is followed, so that none leads out of the project, and what is not understood is told
//! rather than guessed.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use redshift_core::bot_file::{BadFrontMatter, BotFile, file_stem, is_bot_file, same_name};
use redshift_core::id::new_id;
use redshift_core::text::visible;
use redshift_core::workspace::title_of;

use crate::cocoa::sha256;

const PARTS: [&str; 2] = [".agents", "bots"];
/// The folder of the files, from the project's on.
pub(crate) const FOLDER: &str = ".agents/bots";
const MAX_BYTES: usize = 32 * 1024;
const MAX_FILES: usize = 50;

/// What a file says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Read {
    /// To be shown: one short line, with hidden characters as codes.
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) instructions: String,
    /// Tells this content of the file from any other.
    pub(crate) mark: String,
}

/// A bot of the project, or why there is none in the file.
#[derive(Debug)]
pub(crate) struct Found {
    /// The file's name, or [`FOLDER`] for a problem with all of them.
    pub(crate) file: String,
    pub(crate) bot: Result<Read, Problem>,
}

#[derive(Debug)]
pub(crate) enum Problem {
    Link,
    TooLarge,
    TooMany,
    NoText,
    NoFile,
    FrontMatter(BadFrontMatter),
    SameName,
    Changed,
    Other(io::Error),
}

impl Problem {
    pub(crate) fn text(&self) -> String {
        match self {
            Self::Link => tr!("bots-problem-link"),
            Self::TooLarge => tr!("bots-problem-large", size = MAX_BYTES / 1024),
            Self::TooMany => tr!("bots-problem-many", count = MAX_FILES),
            Self::NoText => tr!("bots-problem-text"),
            Self::NoFile => tr!("bots-problem-file"),
            Self::FrontMatter(BadFrontMatter::Open) => tr!("bots-problem-open"),
            Self::FrontMatter(BadFrontMatter::Line(line)) => {
                tr!("bots-problem-line", line = *line)
            }
            Self::SameName => tr!("bots-problem-name"),
            Self::Changed => tr!("bots-problem-changed"),
            Self::Other(error) => error.to_string(),
        }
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

/// What a bot's file is to say.
pub(crate) struct Draft {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) instructions: String,
}

/// The project's folder with the links on the way to it followed; those are the user's.
fn root(project: &Path) -> io::Result<PathBuf> {
    project.canonicalize()
}

/// Opens it unless a part of `path` is a symbolic link.
fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        // A pipe would block.
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(path)
}

/// Where the file is, if its name is one that a bot's file can have.
fn path_of(project: &Path, file: &str) -> Result<PathBuf, Problem> {
    if !is_bot_file(file) {
        return Err(Problem::NoFile);
    }
    Ok(root(project)?.join(FOLDER).join(file))
}

/// All files, by name. One that is there but cannot be used is among them with the reason.
pub(crate) fn read_all(project: &Path) -> Vec<Found> {
    let names = match names(project) {
        Ok(names) => names,
        Err(Problem::Other(error)) if error.kind() == ErrorKind::NotFound => return Vec::new(),
        Err(problem) => {
            return vec![Found {
                file: FOLDER.to_owned(),
                bot: Err(problem),
            }];
        }
    };
    let mut found: Vec<Found> = Vec::new();
    for file in names.iter().take(MAX_FILES) {
        let bot = read(project, file).and_then(|bot| {
            let taken = found
                .iter()
                .filter_map(|other| other.bot.as_ref().ok())
                .any(|other| same_name(&other.name, &bot.name));
            if taken {
                Err(Problem::SameName)
            } else {
                Ok(bot)
            }
        });
        found.push(Found {
            file: file.clone(),
            bot,
        });
    }
    if names.len() > MAX_FILES {
        found.push(Found {
            file: FOLDER.to_owned(),
            bot: Err(Problem::TooMany),
        });
    }
    found
}

fn names(project: &Path) -> Result<Vec<String>, Problem> {
    let folder = root(project)?.join(FOLDER);
    if !open(&folder)?.metadata()?.is_dir() {
        return Err(Problem::NoFile);
    }
    let mut names: Vec<String> = std::fs::read_dir(folder)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| is_bot_file(name))
        .collect();
    names.sort();
    Ok(names)
}

pub(crate) fn read(project: &Path, file: &str) -> Result<Read, Problem> {
    let text = text_of(&path_of(project, file)?)?;
    let bot = BotFile::parse(&text).map_err(Problem::FrontMatter)?;
    let name = bot
        .name
        .unwrap_or_else(|| file.trim_end_matches(".md").to_owned());
    Ok(Read {
        name: title_of(&visible(&name)),
        description: visible(&bot.description.unwrap_or_default()).into_owned(),
        instructions: bot.instructions,
        mark: sha256(text.as_bytes()),
    })
}

fn text_of(path: &Path) -> Result<String, Problem> {
    let file = open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Problem::NoFile);
    }
    let mut bytes = Vec::new();
    // What counts is what is read: the file may grow meanwhile.
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(Problem::TooLarge);
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.contains('\0'))
        .ok_or(Problem::NoText)
}

/// Writes a new file, or the one named `file` if its content still has the mark. Returns the file's
/// name and what it says now.
pub(crate) fn save(
    project: &Path,
    file: Option<(&str, &str)>,
    draft: &Draft,
) -> Result<(String, Read), Problem> {
    let own = file.map(|(file, _)| file);
    let taken = read_all(project).iter().any(|other| {
        Some(other.file.as_str()) != own
            && other
                .bot
                .as_ref()
                .is_ok_and(|bot| same_name(&bot.name, &draft.name))
    });
    if taken {
        return Err(Problem::SameName);
    }
    let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let content = BotFile {
        name: Some(one_line(&draft.name)),
        description: Some(one_line(&draft.description)).filter(|text| !text.is_empty()),
        instructions: draft.instructions.trim().to_owned(),
    };
    let file = if let Some((file, mark)) = file {
        let now = read(project, file)?;
        if now.mark != mark {
            return Err(Problem::Changed);
        }
        let same = now.name == draft.name.trim()
            && now.description == draft.description.trim()
            && now.instructions == content.instructions;
        if same {
            return Ok((file.to_owned(), now));
        }
        replace(&path_of(project, file)?, mark, &content)?;
        file.to_owned()
    } else {
        create(project, &content)?
    };
    let read = read(project, &file)?;
    Ok((file, read))
}

fn checked(content: &BotFile, original: &str) -> Result<String, Problem> {
    let text = content.write(original).map_err(Problem::FrontMatter)?;
    if text.len() > MAX_BYTES {
        return Err(Problem::TooLarge);
    }
    Ok(text)
}

fn new_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW_ANY)
        .open(path)
}

fn create(project: &Path, content: &BotFile) -> Result<String, Problem> {
    let text = checked(content, "")?;
    let mut folder = root(project)?;
    for part in PARTS {
        folder.push(part);
        match DirBuilder::new().create(&folder) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error.into()),
            _ => {}
        }
        if !open(&folder)?.metadata()?.is_dir() {
            return Err(Problem::NoFile);
        }
    }
    let stem = file_stem(content.name.as_deref().unwrap_or_default());
    let mut count = 1;
    loop {
        let name = if count == 1 {
            format!("{stem}.md")
        } else {
            format!("{stem}-{count}.md")
        };
        let path = folder.join(&name);
        match new_file(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(text.as_bytes()) {
                    let _ = std::fs::remove_file(path);
                    return Err(error.into());
                }
                return Ok(name);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists && count <= MAX_FILES => {
                count += 1;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

fn replace(path: &Path, mark: &str, content: &BotFile) -> Result<(), Problem> {
    let text = checked(content, &text_of(path)?)?;
    let temporary = path.with_file_name(format!(".{}.tmp", new_id()));
    let written = (|| {
        let mut file = new_file(&temporary)?;
        file.set_permissions(open(path)?.metadata()?.permissions())?;
        file.write_all(text.as_bytes())?;
        if sha256(text_of(path)?.as_bytes()) != mark {
            return Err(Problem::Changed);
        }
        std::fs::rename(&temporary, path).map_err(Problem::from)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// Where the file is, to be shown in the Finder. It may be a link.
pub(crate) fn place(project: &Path, file: &str) -> Option<PathBuf> {
    if file == FOLDER {
        Some(project.join(FOLDER))
    } else {
        is_bot_file(file).then(|| project.join(FOLDER).join(file))
    }
}

/// Where the file is, if it is one and no link leads there.
pub(crate) fn regular(project: &Path, file: &str) -> Result<PathBuf, Problem> {
    let path = path_of(project, file)?;
    if !open(&path)?.metadata()?.is_file() {
        return Err(Problem::NoFile);
    }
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

        fn write(&self, file: &str, text: impl AsRef<[u8]>) {
            fs::write(self.0.join(FOLDER).join(file), text).unwrap();
        }

        fn text(&self, file: &str) -> String {
            fs::read_to_string(self.0.join(FOLDER).join(file)).unwrap()
        }

        /// Each file with its bot's name, or with the problem.
        fn found(&self) -> Vec<(String, String)> {
            read_all(&self.0)
                .into_iter()
                .map(|found| {
                    let what = match found.bot {
                        Ok(bot) => bot.name,
                        Err(problem) => format!("{problem:?}"),
                    };
                    (found.file, what)
                })
                .collect()
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn draft(name: &str, instructions: &str) -> Draft {
        Draft {
            name: name.into(),
            description: String::new(),
            instructions: instructions.into(),
        }
    }

    #[test]
    fn files_are_read_or_say_why_not() {
        let project = Project::new();
        let outside = Project::new();
        outside.write("secret.md", "Secret");
        project.write("a.md", "---\nname: Reviewer\n---\nReview");
        project.write("b.md", "---\nname: reviewer\n---\nOther");
        project.write("c.md", "---\nname: X");
        project.write("d.md", vec![b'x'; MAX_BYTES + 1]);
        project.write("e.md", [0xFF, 0xFE]);
        project.write("f.md", "a\u{202E}b");
        project.write("note.txt", "no bot");
        project.write(".hidden.md", "no bot");
        fs::create_dir(project.0.join(FOLDER).join("g.md")).unwrap();
        symlink(
            outside.0.join(FOLDER).join("secret.md"),
            project.0.join(FOLDER).join("h.md"),
        )
        .unwrap();
        let expected = [
            ("a.md", "Reviewer"),
            ("b.md", "SameName"),
            ("c.md", "FrontMatter(Open)"),
            ("d.md", "TooLarge"),
            ("e.md", "NoText"),
            ("f.md", "f"),
            ("g.md", "NoFile"),
            ("h.md", "Link"),
        ];
        assert_eq!(
            project.found(),
            expected.map(|(file, what)| (file.to_owned(), what.to_owned()))
        );
        for file in ["../x.md", "../../secret.md", "h.md"] {
            assert!(read(&project.0, file).is_err(), "{file}");
            assert!(regular(&project.0, file).is_err(), "{file}");
        }
    }

    #[test]
    fn a_linked_folder_is_neither_read_nor_written() {
        let outside = Project::new();
        outside.write("secret.md", "Secret");
        for part in [".agents", FOLDER] {
            let project = Project::new();
            fs::remove_dir_all(project.0.join(part)).unwrap();
            symlink(outside.0.join(part), project.0.join(part)).unwrap();
            assert_eq!(
                project.found(),
                [(FOLDER.to_owned(), "Link".to_owned())],
                "{part}"
            );
            let saved = save(&project.0, None, &draft("New", "Do"));
            assert!(matches!(saved, Err(Problem::Link)), "{part}: {saved:?}");
        }
        assert_eq!(outside.found().len(), 1, "nothing was added there");
    }

    #[test]
    fn a_new_file_replaces_nothing() {
        let project = Project::new();
        fs::remove_dir_all(project.0.join(".agents")).unwrap();
        assert_eq!(project.found(), []);
        let (file, bot) = save(&project.0, None, &draft("コード 整理", "Do")).unwrap();
        assert_eq!(
            (file.as_str(), &*bot.name),
            ("コード-整理.md", "コード 整理")
        );
        assert!(matches!(
            save(&project.0, None, &draft("コード 整理 ", "Other")),
            Err(Problem::SameName)
        ));
        let (file, _) = save(&project.0, None, &draft("コード/整理", "Other")).unwrap();
        assert_eq!(file, "コード-整理-2.md");
        assert!(project.text("コード-整理.md").contains("Do"));
    }

    #[test]
    fn a_file_changed_elsewhere_is_not_overwritten() {
        let project = Project::new();
        project.write("a.md", "---\nname: A\ntools: x\n---\nOne\n");
        let mark = read(&project.0, "a.md").unwrap().mark;
        let (_, same) = save(&project.0, Some(("a.md", &mark)), &draft("A", "One")).unwrap();
        assert_eq!(same.mark, mark, "nothing to write");
        let (_, new) = save(&project.0, Some(("a.md", &mark)), &draft("A", "Two")).unwrap();
        assert_ne!(new.mark, mark);
        assert_eq!(project.text("a.md"), "---\nname: A\ntools: x\n---\n\nTwo\n");
        assert!(matches!(
            save(&project.0, Some(("a.md", &mark)), &draft("A", "Three")),
            Err(Problem::Changed)
        ));
        let files = fs::read_dir(project.0.join(FOLDER)).unwrap().count();
        assert_eq!(files, 1, "no temporary file stays");
    }

    #[test]
    fn only_so_many_files_are_read() {
        let project = Project::new();
        for index in 0..=MAX_FILES {
            project.write(&format!("{index:03}.md"), "Do");
        }
        let found = project.found();
        assert_eq!(found.len(), MAX_FILES + 1);
        assert_eq!(
            found.last().unwrap(),
            &(FOLDER.to_owned(), "TooMany".to_owned())
        );
    }
}
