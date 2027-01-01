// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which files a screen may show: what goes with the messages of a session, and what an agent names
//! if it is in the session's folder.

use std::ffi::OsStr;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use redshift_core::text::visible_in_one_line;
use redshift_os::files::open_without_links;
use redshift_protocol::contract::Action;
use redshift_protocol::message::{Refusal, Showing};

use super::State;

/// What is shown as more than text if an agent names it. Of pages and the like, looking at them alone
/// loads what they ask for, which can tell others what the agent knows.
const SEEN: [&str; 20] = [
    "aiff", "bmp", "flac", "gif", "heic", "heif", "icns", "ico", "jpeg", "jpg", "m4a", "m4v",
    "mov", "mp3", "mp4", "pdf", "png", "tiff", "wav", "webp",
];

const LONGEST_EXTENSION: usize = 16;

/// Bytes at the start of a file that say whether it is text.
const LOOKS_AT: u64 = 8 << 10;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Viewed {
    pub(super) path: PathBuf,
    /// Says which file it really is.
    pub(super) title: String,
    pub(super) how: Showing,
}

impl State {
    /// `None` if the action is about no file.
    pub(super) fn file_to_show(&self, action: &Action) -> Option<Result<Viewed, Refusal>> {
        Some(match action {
            Action::ShowAttachment { session, path } => self.attachment_to_show(session, path),
            Action::ShowFile { session, place } => self
                .folder(session)
                .ok_or(Refusal::NoFile)
                .and_then(|folder| find(&folder, place)),
            _ => return None,
        })
    }

    /// The user chose it, so it may be anywhere, and a folder too.
    fn attachment_to_show(&self, session: &str, path: &str) -> Result<Viewed, Refusal> {
        let file = self.attachment(session, path).ok_or(Refusal::NoFile)?;
        // The screen follows no links.
        let path = file.path.canonicalize().map_err(|_| Refusal::NoFile)?;
        let about = path.metadata().map_err(|_| Refusal::NoFile)?;
        if !about.is_file() && !about.is_dir() {
            return Err(Refusal::NoFile);
        }
        Ok(Viewed {
            title: visible_in_one_line(&file.name).into_owned(),
            how: Showing::Preview {
                extension: extension_of(&path),
                is_chosen: true,
            },
            path,
        })
    }
}

/// The plain file that is at `place` in `folder`, wherever links lead.
fn find(folder: &Path, place: &str) -> Result<Viewed, Refusal> {
    let root = folder.canonicalize().map_err(|_| Refusal::NoFile)?;
    let named = without_dots(&folder.join(place));
    // Nothing elsewhere is even looked at: it can be a disk in the network.
    if !named.starts_with(folder) && !named.starts_with(&root) {
        return Err(Refusal::Outside);
    }
    let path = named.canonicalize().map_err(|_| Refusal::NoFile)?;
    let inside = path.strip_prefix(&root).map_err(|_| Refusal::Outside)?;
    if !path.metadata().is_ok_and(|about| about.is_file()) {
        return Err(Refusal::NoFile);
    }
    let extension = extension_of(&path);
    let how = if SEEN.contains(&&*extension) {
        Showing::Preview {
            extension,
            is_chosen: false,
        }
    } else if is_text(&path) {
        Showing::Text
    } else {
        return Err(Refusal::NoFile);
    };
    let title = visible_in_one_line(&inside.to_string_lossy()).into_owned();
    Ok(Viewed { path, title, how })
}

/// In small letters, or nothing if it is none of a usual kind.
fn extension_of(path: &Path) -> String {
    let extension = path.extension().and_then(OsStr::to_str).unwrap_or_default();
    let is_usual = extension.len() <= LONGEST_EXTENSION
        && extension.bytes().all(|byte| byte.is_ascii_alphanumeric());
    let extension = if is_usual { extension } else { "" };
    extension.to_ascii_lowercase()
}

/// As Git tells it.
fn is_text(path: &Path) -> bool {
    let mut start = Vec::new();
    let read =
        open_without_links(path).and_then(|file| file.take(LOOKS_AT).read_to_end(&mut start));
    read.is_ok() && !start.contains(&0)
}

/// `path` with each `..` taken as one reads it, whatever is a link.
fn without_dots(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;

    use redshift_core::timeline::Attachment;
    use redshift_protocol::message::ToScreen;

    use super::super::screen::ScreenId;
    use super::super::testing::{open, with_sessions};
    use super::*;

    fn show(place: &str) -> Action {
        Action::ShowFile {
            session: "a".into(),
            place: place.into(),
        }
    }

    #[test]
    fn only_plain_files_in_the_folder_are_shown() {
        let (state, data) = with_sessions();
        let folder = state.workspace.projects[0].path.clone();
        let root = folder.canonicalize().unwrap();
        std::fs::create_dir(folder.join("src")).unwrap();
        std::fs::create_dir(folder.join("folder.png")).unwrap();
        for file in ["src/a.rs", "b\u{202E}.txt", "../secret", "../shop2"] {
            std::fs::write(folder.join(file), "x").unwrap();
        }
        let _socket = UnixListener::bind(folder.join("socket")).unwrap();
        for (link, to) in [
            ("inside", "src/a.rs"),
            ("outside", "../secret"),
            ("up", ".."),
            ("lost", "nothing"),
            ("there", "src"),
        ] {
            symlink(to, folder.join(link)).unwrap();
        }
        let absolute = |path: &Path| path.to_string_lossy().into_owned();
        for (place, real) in [
            ("src/a.rs", "src/a.rs"),
            ("./src/../src/a.rs", "src/a.rs"),
            ("inside", "src/a.rs"),
            ("there/a.rs", "src/a.rs"),
            ("up/../src/a.rs", "src/a.rs"),
            (&absolute(&folder.join("src/a.rs")), "src/a.rs"),
            (&absolute(&root.join("src/a.rs")), "src/a.rs"),
        ] {
            let shown = Viewed {
                path: root.join(real),
                title: real.into(),
                how: Showing::Text,
            };
            assert_eq!(find(&folder, place), Ok(shown), "{place}");
        }
        for (name, text, as_text) in [
            ("a.PNG", "\0", Some(false)),
            ("a.html", "<p>", Some(true)),
            ("a.svg", "<svg>", Some(true)),
            ("a.webloc", "x", Some(true)),
            ("a.docx", "PK\0", None),
            ("Makefile", "", Some(true)),
        ] {
            std::fs::write(folder.join(name), text).unwrap();
            let shown = find(&folder, name).map(|file| file.how);
            let preview = || Showing::Preview {
                extension: "png".into(),
                is_chosen: false,
            };
            let how = as_text.map(|as_text| if as_text { Showing::Text } else { preview() });
            assert_eq!(shown, how.ok_or(Refusal::NoFile), "{name}");
        }
        let hidden = find(&folder, "b\u{202E}.txt").unwrap();
        assert_eq!(hidden.title, "b⟨U+202E⟩.txt");
        for (place, why) in [
            ("../secret", Refusal::Outside),
            ("src/../../secret", Refusal::Outside),
            ("../shop2", Refusal::Outside),
            ("outside", Refusal::Outside),
            ("up/secret", Refusal::Outside),
            ("/etc/hosts", Refusal::Outside),
            ("/nothing", Refusal::Outside),
            ("nothing", Refusal::NoFile),
            ("lost", Refusal::NoFile),
            ("src", Refusal::NoFile),
            ("folder.png", Refusal::NoFile),
            ("", Refusal::NoFile),
            ("socket", Refusal::NoFile),
            ("src/a.rs/b", Refusal::NoFile),
        ] {
            assert_eq!(find(&folder, place), Err(why), "{place}");
            assert_eq!(state.refusal(ScreenId::WINDOW, &show(place)), Some(why));
        }
        std::fs::remove_dir_all(&folder).unwrap();
        let gone = state.refusal(ScreenId::WINDOW, &show("src/a.rs"));
        assert_eq!(gone, Some(Refusal::NoFile));
        drop(state);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn only_usual_extensions_are_passed_on() {
        for (path, extension) in [
            ("a.PDF", "pdf"),
            ("a.tar.gz", "gz"),
            ("a", ""),
            (".png", ""),
            ("a.p\u{202E}g", ""),
            ("a.p g", ""),
            ("a.abcdefghijklmnopq", ""),
        ] {
            assert_eq!(extension_of(Path::new(path)), extension, "{path}");
        }
    }

    #[test]
    fn a_file_goes_only_to_a_screen_on_this_machine() {
        let (mut state, data) = with_sessions();
        let folder = state.workspace.projects[0].path.clone();
        std::fs::write(folder.join("a.rs"), "x").unwrap();
        std::fs::write(data.join("note.txt"), "x").unwrap();
        let note = data.join("note.txt").to_string_lossy().into_owned();
        state.change_drafts("a", |drafts| {
            drafts.attachments.push(Attachment {
                name: "note\n.txt".into(),
                path: note.clone().into(),
                is_image: false,
            });
        });
        let attachment = |session: &str, path: &str| Action::ShowAttachment {
            session: session.into(),
            path: path.into(),
        };
        let far = state.screens.add(None);
        open(&mut state, far);
        for action in [show("a.rs"), attachment("a", &note)] {
            assert_eq!(state.refusal(far, &action), Some(Refusal::Elsewhere));
            assert_eq!(state.refusal(ScreenId::WINDOW, &action), None);
        }
        for (at, can) in [(far, false), (ScreenId::WINDOW, true)] {
            let screen = state.screens.get(at).unwrap();
            let shown = (state.chat(screen), state.errands_shown(screen));
            assert_eq!((shown.0.can_show_files, shown.1.can_show_files), (can, can));
        }

        state.for_screens.clear();
        state.perform(ScreenId::WINDOW, show("a.rs"));
        state.perform(ScreenId::WINDOW, attachment("a", &note));
        let path = folder.canonicalize().unwrap().join("a.rs");
        let shown = [
            (path, "a.rs", Showing::Text),
            (
                Path::new(&note).canonicalize().unwrap(),
                "note⟨U+000A⟩.txt",
                Showing::Preview {
                    extension: "txt".into(),
                    is_chosen: true,
                },
            ),
        ];
        let shown = shown.map(|(path, title, how)| {
            let path = path.to_string_lossy().into_owned();
            let title = title.to_owned();
            let file = ToScreen::ShowFile { path, title, how };
            (ScreenId::WINDOW, file)
        });
        assert_eq!(state.for_screens.drain(..).collect::<Vec<_>>(), shown);

        let refusal = |state: &State, action| state.refusal(ScreenId::WINDOW, &action);
        for other in [attachment("b", &note), attachment("a", "/etc/hosts")] {
            assert_eq!(refusal(&state, other), Some(Refusal::NoFile));
        }
        std::fs::remove_file(&note).unwrap();
        let gone = refusal(&state, attachment("a", &note));
        assert_eq!(gone, Some(Refusal::NoFile));
        drop(state);
        std::fs::remove_dir_all(data).unwrap();
    }
}
