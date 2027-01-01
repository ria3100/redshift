// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Finds the icons of projects: a file of the project, or else the picture that GitHub has of who
//! owns its repository. Nobody vouches for either, so each is read only up to a size and drawn anew.

mod svg;

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use redshift_core::icon::{FILES, LAST_FILES, Owners, PAGES, named_in};
use redshift_core::store::Store;
use redshift_os::files::open_without_links;
use redshift_os::{CURL, image, sha256};

use crate::github::public_owner;
use crate::work::repository;

/// Pixels of the longer side: enough for where it is shown, on any screen.
const SIDE: u32 = 64;
/// Bytes of a file that is read.
const MAX_FILE: u64 = 4 << 20;
const MAX_SVG: u64 = 256 << 10;
const MAX_PAGE: u64 = 128 << 10;
/// Bytes of a picture that is fetched.
const MAX_PICTURE: usize = 1 << 20;
/// Seconds until no connection is waited for any more, and no answer.
const MAX_CONNECT: u32 = 5;
const MAX_FETCH: u32 = 15;
/// Where GitHub sends who asks for a picture.
const PICTURES: &str = "https://avatars.githubusercontent.com/";
/// What `curl` ends with when it reached nobody.
const UNREACHED: [i32; 3] = [5, 6, 7];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Icon {
    /// The hash of what is in it, so the same icon has the same ID.
    pub(crate) id: String,
    /// A PNG in Base64.
    pub(crate) png: String,
}

/// By the ID of the project.
pub(crate) type Icons = HashMap<String, Icon>;

/// What came of asking for something on the web.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fetched {
    /// Nobody was asked, as there is no connection.
    Unreached,
    Failed,
    /// It is at this address.
    Moved(String),
    Here(Vec<u8>),
}

type Web<'a> = &'a dyn Fn(&str) -> Fetched;

impl Icon {
    fn new(png: &[u8]) -> Self {
        Self::kept(BASE64.encode(png))
    }

    fn kept(png: String) -> Self {
        Self {
            id: sha256(png.as_bytes()),
            png,
        }
    }
}

/// Looks for the icons of `projects`, each with its folder. `tell` gets all that are known, once
/// before the web is asked, and again if that changed any. Not on the main thread.
pub(crate) fn look(
    projects: &[(String, PathBuf)],
    store: &Store,
    now: i64,
    web: Web<'_>,
    tell: &dyn Fn(Icons),
) {
    let saved = store.load_owners();
    if let Err(error) = &saved {
        redshift_core::log::could_not("read the pictures of owners", error);
    }
    let saved = saved.ok().flatten().unwrap_or_default();
    let mut owners = saved.clone();
    let mut own = Icons::new();
    // By their marks.
    let mut names = HashMap::new();
    for (project, folder) in projects {
        if let Some(icon) = in_folder(folder) {
            own.insert(project.clone(), icon);
            owners.set(project, None);
        } else if folder.is_dir() {
            let name = owner_of(folder);
            let mark = name.as_ref().map(|name| sha256(name.as_bytes()));
            owners.set(project, mark.clone());
            names.extend(mark.zip(name));
        }
    }
    owners.keep_only(&projects.iter().map(|(project, _)| &**project).collect());
    let all = |owners: &Owners| {
        let mut all = own.clone();
        for (project, _) in projects {
            if let Some(picture) = owners.picture_for(project) {
                all.insert(project.clone(), Icon::kept(picture.to_owned()));
            }
        }
        all
    };
    let known = all(&owners);
    tell(known.clone());
    for (mark, name) in names {
        if !owners.is_due(&mark, now) {
            continue;
        }
        match picture_of(&name, web) {
            Ok(picture) => owners.answered(&mark, now, picture),
            Err(NoConnection) => break,
        }
    }
    if owners != saved
        && let Err(error) = store.save_owners(&owners)
    {
        redshift_core::log::could_not("save the pictures of owners", &error);
    }
    let all = all(&owners);
    if all != known {
        tell(all);
    }
}

/// Without those that tell no project from another, as two of them or more have them.
pub(crate) fn telling(mut icons: Icons) -> Icons {
    let mut count: HashMap<String, usize> = HashMap::new();
    for icon in icons.values() {
        *count.entry(icon.id.clone()).or_default() += 1;
    }
    icons.retain(|_, icon| count[&icon.id] == 1);
    icons
}

/// That of a file in the project's folder.
fn in_folder(folder: &Path) -> Option<Icon> {
    let root = folder.canonicalize().ok()?;
    let first = |files: &[&str]| files.iter().find_map(|file| icon_at(&root, file));
    first(&FILES)
        .or_else(|| {
            PAGES.iter().find_map(|page| {
                // The rest of a long page is not needed.
                let text = start_of(&root, page, MAX_PAGE)?;
                let text = String::from_utf8_lossy(&text);
                let named = named_in(page, &text);
                named.iter().find_map(|file| icon_at(&root, file))
            })
        })
        .or_else(|| first(&LAST_FILES))
}

fn icon_at(root: &Path, file: &str) -> Option<Icon> {
    let extension = Path::new(file).extension();
    let is_svg = extension.is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
    let most = if is_svg { MAX_SVG } else { MAX_FILE };
    let bytes = start_of(root, file, most + 1)?;
    if u64::try_from(bytes.len()).ok()? > most {
        return None;
    }
    let png = if is_svg {
        svg::icon(str::from_utf8(&bytes).ok()?, SIDE)
    } else {
        image::icon(&bytes, SIDE)
    };
    png.map(|png| Icon::new(&png))
}

/// The first bytes of a file, unless it is outside of `root`, also by a link.
fn start_of(root: &Path, file: &str, most: u64) -> Option<Vec<u8>> {
    let path = root.join(file).canonicalize().ok()?;
    if !path.starts_with(root) {
        return None;
    }
    // A link that came to be since is not followed.
    let file = open_without_links(&path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn owner_of(folder: &Path) -> Option<String> {
    let address = repository(folder)?.usual_address()?;
    // It is the same in any case.
    Some(public_owner(&address)?.to_lowercase())
}

struct NoConnection;

/// The picture that GitHub has of an owner, small, if there is one.
fn picture_of(owner: &str, web: Web<'_>) -> Result<Option<String>, NoConnection> {
    let mut fetched = web(&format!("https://github.com/{owner}.png?size={SIDE}"));
    if let Fetched::Moved(address) = fetched {
        fetched = if address.starts_with(PICTURES) {
            web(&address)
        } else {
            Fetched::Failed
        };
    }
    match fetched {
        Fetched::Unreached => Err(NoConnection),
        Fetched::Failed | Fetched::Moved(_) => Ok(None),
        Fetched::Here(bytes) => Ok(image::icon(&bytes, SIDE).map(|png| BASE64.encode(png))),
    }
}

/// Fetches what is at `address`, without anything that says who asks.
pub(crate) fn fetch(address: &str) -> Fetched {
    // No test is to ask anybody.
    if cfg!(test) {
        return Fetched::Unreached;
    }
    fetch_with(Path::new(CURL), address)
}

fn fetch_with(curl: &Path, address: &str) -> Fetched {
    let mut command = Command::new(curl);
    // Has to come first: without the settings of the user, which can have a login.
    command.arg("--disable");
    command.args(["--silent", "--globoff", "--proto", "=https"]);
    command.args(["--connect-timeout", &MAX_CONNECT.to_string()]);
    command.args(["--max-time", &MAX_FETCH.to_string()]);
    command.args(["--max-filesize", &MAX_PICTURE.to_string()]);
    command.args(["--write-out", "%{stderr}%{http_code} %{redirect_url}"]);
    command.args(["--url", address]);
    command.current_dir(std::env::temp_dir());
    command.stdin(Stdio::null());
    let Ok(output) = command.output() else {
        return Fetched::Failed;
    };
    match output.status.code() {
        Some(0) => {}
        Some(code) if UNREACHED.contains(&code) => return Fetched::Unreached,
        _ => return Fetched::Failed,
    }
    let about = String::from_utf8_lossy(&output.stderr);
    match about.trim().split_once(' ') {
        Some((code, to)) if code.starts_with('3') => Fetched::Moved(to.to_owned()),
        None if about.trim() == "200" && output.stdout.len() <= MAX_PICTURE => {
            Fetched::Here(output.stdout)
        }
        _ => Fetched::Failed,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use resvg::tiny_skia::{Color, Pixmap};

    use super::*;

    const NOW: i64 = 1_000_000;
    const DAY: i64 = 24 * 60 * 60;

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    impl Folder {
        fn new() -> Self {
            let folder = std::env::temp_dir().join(redshift_core::id::new_id());
            std::fs::create_dir(&folder).unwrap();
            Self(folder)
        }

        fn write(&self, file: &str, bytes: impl AsRef<[u8]>) {
            let path = self.0.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }

        fn store(&self) -> Store {
            Store::new(self.0.join("data"))
        }

        /// A project whose repository is at `address`.
        fn project(&self, name: &str, address: &str) -> (String, PathBuf) {
            let folder = self.0.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            for args in [&["init", "-q"][..], &["remote", "add", "origin", address]] {
                let git = Command::new("git").args(args).current_dir(&folder).status();
                assert!(git.unwrap().success());
            }
            (name.to_owned(), folder)
        }
    }

    fn png(red: u8, side: u32) -> Vec<u8> {
        let mut image = Pixmap::new(side, side).unwrap();
        image.fill(Color::from_rgba8(red, 0, 0, 255));
        image.encode_png().unwrap()
    }

    fn red(icon: &Icon) -> u8 {
        let png = BASE64.decode(&icon.png).unwrap();
        Pixmap::decode_png(&png).unwrap().pixels()[0].red()
    }

    /// All that is told, one after the other.
    fn told(
        folder: &Folder,
        projects: &[(String, PathBuf)],
        now: i64,
        web: impl Fn(&str) -> Fetched,
    ) -> Vec<Icons> {
        let told = RefCell::default();
        let tell = |icons| RefCell::<Vec<Icons>>::borrow_mut(&told).push(icons);
        look(projects, &folder.store(), now, &web, &tell);
        told.into_inner()
    }

    fn nobody(address: &str) -> Fetched {
        panic!("{address} was asked for");
    }

    #[test]
    fn files_come_before_pages_and_those_before_the_rest() {
        let folder = Folder::new();
        let found = |folder: &Folder| in_folder(&folder.0).map(|icon| red(&icon));
        assert_eq!(found(&folder), None);
        folder.write("static/favicon.png", png(10, 8));
        assert_eq!(found(&folder), Some(10));
        folder.write("web/a b.png", png(20, 8));
        folder.write("web/index.html", r#"<link rel="icon" href="a%20b.png">"#);
        assert_eq!(found(&folder), Some(20));
        folder.write("assets/logo.png", png(30, 8));
        assert_eq!(found(&folder), Some(30));
        folder.write("favicon.ico", "not an image");
        assert_eq!(found(&folder), Some(30), "the next one is taken");
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><rect width="1" height="1" fill="#280000"/></svg>"##;
        folder.write("favicon.svg", svg);
        assert_eq!(found(&folder), Some(40));
    }

    #[test]
    fn nothing_outside_of_the_project_is_read() {
        let folder = Folder::new();
        folder.write("outside.png", png(10, 8));
        folder.write(
            "project/index.html",
            r#"<link rel="icon" href="../outside.png">"#,
        );
        let project = folder.0.join("project");
        symlink("../outside.png", project.join("favicon.png")).unwrap();
        symlink("..", project.join("assets")).unwrap();
        folder.write("logo.png", png(10, 8));
        assert_eq!(in_folder(&project), None);
        folder.write("project/in.png", png(20, 8));
        symlink("in.png", project.join("favicon.ico")).unwrap();
        assert!(in_folder(&project).is_some(), "a link within it is fine");
    }

    #[test]
    fn only_files_of_a_size_and_a_format_are_read() {
        let folder = Folder::new();
        std::fs::create_dir(folder.0.join("favicon.png")).unwrap();
        assert_eq!(in_folder(&folder.0), None);
        let mut long = png(10, 8);
        long.resize(usize::try_from(MAX_FILE).unwrap() + 1, 0);
        folder.write("app/icon.png", long);
        folder.write("app/favicon.png", b"%PDF-1.4");
        folder.write("assets/icon.png", png(10, 4097));
        assert_eq!(in_folder(&folder.0), None);
        folder.write("assets/logo.png", png(10, 300));
        let small = BASE64.decode(in_folder(&folder.0).unwrap().png).unwrap();
        assert_eq!(Pixmap::decode_png(&small).unwrap().width(), SIDE);
    }

    #[test]
    fn the_owner_is_asked_for_once_a_day_and_kept() {
        let folder = Folder::new();
        let projects = [folder.project("a", "git@github.com:Alice/a.git")];
        let asked = RefCell::<Vec<String>>::default();
        let web = |address: &str| {
            asked.borrow_mut().push(address.to_owned());
            if address.starts_with("https://github.com/") {
                Fetched::Moved(format!("{PICTURES}u/1?s=64"))
            } else {
                Fetched::Here(png(10, 64))
            }
        };
        let all = told(&folder, &projects, NOW, web);
        assert_eq!(all.len(), 2);
        assert!(all[0].is_empty());
        assert_eq!(red(&all[1]["a"]), 10);
        let expected = [
            "https://github.com/alice.png?size=64",
            &format!("{PICTURES}u/1?s=64"),
        ];
        assert_eq!(*asked.borrow(), expected);
        let kept = vec![all[1].clone()];
        assert_eq!(told(&folder, &projects, NOW + DAY - 1, nobody), kept);
        for answer in [Fetched::Unreached, Fetched::Failed] {
            let again = told(&folder, &projects, NOW + DAY, |_| answer.clone());
            assert_eq!(again, kept, "it stays without an answer");
        }
        assert_eq!(told(&folder, &projects, NOW + DAY + 1, nobody), kept);
        let saved = std::fs::read_to_string(folder.0.join("data/owners.json")).unwrap();
        assert!(!saved.to_lowercase().contains("alice"));
        told(&folder, &[], NOW, nobody);
        let owners = folder.store().load_owners().unwrap().unwrap();
        assert_eq!(owners, Owners::default(), "it goes with the project");
    }

    #[test]
    fn nobody_is_asked_about_others() {
        let folder = Folder::new();
        let own = folder.project("own", "https://github.com/alice/own");
        folder.write("own/favicon.png", png(10, 8));
        let projects = [
            own,
            folder.project("lab", "https://gitlab.com/alice/a.git"),
            folder.project("company", "https://shop.ghe.com/alice/a.git"),
            ("none".to_owned(), folder.0.join("none")),
        ];
        let all = told(&folder, &projects, NOW, nobody);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].keys().collect::<Vec<_>>(), ["own"]);
    }

    #[test]
    fn a_picture_comes_only_from_where_github_has_them() {
        for to in [
            "https://example.com/a.png",
            "http://avatars.githubusercontent.com/u/1",
            "https://avatars.githubusercontent.com.example.com/u/1",
            "https://avatars.githubusercontent.com@example.com/u/1",
        ] {
            let web = |address: &str| {
                assert!(address.starts_with("https://github.com/"), "{address}");
                Fetched::Moved(to.to_owned())
            };
            assert!(matches!(picture_of("alice", &web), Ok(None)), "{to}");
        }
        let twice = |_: &str| Fetched::Moved(format!("{PICTURES}u/1"));
        assert!(matches!(picture_of("alice", &twice), Ok(None)));
        let text = |_: &str| Fetched::Here(b"<html>".to_vec());
        assert!(matches!(picture_of("alice", &text), Ok(None)));
    }

    #[test]
    fn an_icon_that_two_have_tells_of_neither() {
        let icon = |red| Icon::new(&png(red, 8));
        let icons = [("a", 10), ("b", 10), ("c", 20)];
        let icons = icons.map(|(project, red)| (project.to_owned(), icon(red)));
        let telling = telling(icons.into());
        assert_eq!(telling.keys().collect::<Vec<_>>(), ["c"]);
    }

    /// With a program in the place of `curl`.
    #[test]
    fn what_curl_says_is_understood() {
        let folder = Folder::new();
        let curl = folder.0.join("curl");
        let says = |script: &str| {
            std::fs::write(&curl, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o700)).unwrap();
            fetch_with(&curl, "https://github.com/a.png")
        };
        let here = says(r#"[ "$1" = --disable ] && printf abc; printf '200 ' >&2"#);
        assert_eq!(here, Fetched::Here(b"abc".to_vec()));
        let moved = says("printf '302 https://a.b/c' >&2");
        assert_eq!(moved, Fetched::Moved("https://a.b/c".into()));
        assert_eq!(says("printf abc; printf '404 ' >&2"), Fetched::Failed);
        assert_eq!(says("exit 28"), Fetched::Failed);
        assert_eq!(says("exit 6"), Fetched::Unreached);
        assert_eq!(
            says("yes | head -c 1048577; printf '200 ' >&2"),
            Fetched::Failed
        );
    }
}
