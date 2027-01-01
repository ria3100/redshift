// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The keys by which `ssh` knows other machines. Those that the user agreed to in the app are in a
//! file of its own. What the user has for `ssh` is only read: `ssh` takes a machine that either
//! file knows, so one that is there is never added here too, as that would hide a key that changed.

use std::fmt::{Display, Formatter};
use std::io::{Error, ErrorKind, Read as _, Result as IoResult};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as BASE64, STANDARD_NO_PAD};
use redshift_core::text::visible;
use redshift_core::{log, saving};
use redshift_os::files::{is_link, is_own_folder, is_private_file, open_without_links};
use redshift_os::sha256_digest;

use crate::place;

const NAME: &str = "known_hosts";
/// Under the home folder. `ssh` separates files by spaces, which the folder of the data has.
const FOLDER: &str = ".redshift";
const KEYGEN: &str = "/usr/bin/ssh-keygen";
/// What `ssh-keygen` ends with if the file does not have what is looked for.
const NOT_FOUND: i32 = 1;
const USUAL_PORT: u16 = 22;

/// One change at a time.
static CHANGES: Mutex<()> = Mutex::new(());

#[derive(Debug)]
pub enum Trouble {
    /// The file or its folder is a link, of another user, or open to others.
    Unsafe,
    /// Another key is known for the machine.
    OtherKey,
    Io(Error),
}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        Self::Io(error)
    }
}

impl Trouble {
    /// Keeps it in the log, without the machine.
    fn note(self, what: &'static str) -> Self {
        match &self {
            Self::Unsafe => log::could_not_for(what, "the file is not only the user's"),
            Self::OtherKey => log::could_not_for(what, "another key is known"),
            Self::Io(error) => log::could_not(what, error),
        }
        self
    }
}

pub type Result<T> = std::result::Result<T, Trouble>;

/// The name that `ssh` has for a machine in such files. `alias` is the user's `HostKeyAlias`.
#[must_use]
pub fn name_of(host: &str, port: u16, alias: Option<&str>) -> String {
    let name = match alias {
        Some(alias) => alias.to_owned(),
        None if port == USUAL_PORT => host.to_owned(),
        None => format!("[{host}]:{port}"),
    };
    name.to_ascii_lowercase()
}

/// A name that stands for itself in such a file, and for nothing else.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['#', '@', '|'])
        && name
            .bytes()
            .all(|it| it.is_ascii_graphic() && !b",*?!\"".contains(&it))
}

/// The key of a machine, as a line of such a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKey {
    name: String,
    kind: String,
    key: Vec<u8>,
}

impl HostKey {
    /// `None` if the line is not one key of the machine `name` alone.
    #[must_use]
    pub fn read(line: &str, name: &str) -> Option<Self> {
        let mut words = line.trim_end_matches(['\r', '\n']).split(' ');
        let (first, kind, key) = (words.next()?, words.next()?, words.next()?);
        if words.next().is_some() || first != name || !is_name(name) {
            return None;
        }
        let key = BASE64.decode(key).ok()?;
        // The key says its kind too.
        let (length, rest) = key.split_first_chunk()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        (rest.get(..length)? == kind.as_bytes() && rest.len() > length).then(|| Self {
            name: name.to_owned(),
            kind: kind.to_owned(),
            key,
        })
    }

    /// As `ssh` shows it.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        let digest = STANDARD_NO_PAD.encode(sha256_digest(&self.key));
        format!("SHA256:{digest}")
    }
}

/// Without the end of the line.
impl Display for HostKey {
    fn fmt(&self, to: &mut Formatter<'_>) -> std::fmt::Result {
        let Self { name, kind, key } = self;
        write!(to, "{name} {kind} {}", BASE64.encode(key))
    }
}

/// Whether one of `files` says something of the machine, be it that its key is revoked. Those that
/// are not there are left out.
///
/// # Errors
///
/// One cannot be read. It may know the machine then.
pub fn is_known(name: &str, files: &[PathBuf]) -> IoResult<bool> {
    for file in files {
        if found(name, file)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The lines of `file` about the machine, if there are any.
fn found(name: &str, file: &Path) -> IoResult<Option<String>> {
    match file.metadata() {
        Ok(about) if about.is_file() => {}
        Ok(_) if file == Path::new("/dev/null") => return Ok(None),
        // It may be a pipe, which nobody writes to.
        Ok(_) => return Err(ErrorKind::InvalidInput.into()),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    // `ssh-keygen` also finds names that are hashed and patterns.
    let output = Command::new(KEYGEN)
        .arg("-F")
        .arg(name)
        .arg("-f")
        .arg(file)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    match output.status.code() {
        Some(0) => Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned())),
        Some(NOT_FOUND) => Ok(None),
        _ => Err(Error::other("ssh-keygen failed")),
    }
}

/// The command by which the user takes the machine out of their own file, if it is in one of `files`
/// alone and that command can do it.
///
/// # Errors
///
/// One cannot be read.
pub(crate) fn way_to_clear(name: &str, files: &[PathBuf]) -> IoResult<Option<String>> {
    let mut all = Vec::new();
    for file in files {
        if let Some(lines) = found(name, file)? {
            all.push((file, lines));
        }
    }
    let [(file, lines)] = all.as_slice() else {
        return Ok(None);
    };
    Ok(clearing(name, file, lines, &place::home()))
}

fn clearing(name: &str, file: &Path, lines: &str, home: &Path) -> Option<String> {
    let path = file.to_str()?;
    let is_plain = |text: &str| visible(text) == text;
    // It leaves patterns and what an authority signed, and may not write the system's files.
    let mut entries = lines.lines().filter(|line| !line.starts_with('#'));
    let can_clear = entries.all(|line| {
        let names = line.split(' ').next().unwrap_or_default();
        !names.starts_with('@') && !names.contains(['*', '?', '!'])
    });
    if !can_clear || !file.starts_with(home) || !is_plain(name) || !is_plain(path) {
        return None;
    }
    let mut command = format!("ssh-keygen -R {}", word(name));
    if file != home.join(".ssh/known_hosts") {
        command.push_str(" -f ");
        command.push_str(&word(path));
    }
    Some(command)
}

/// As one word of a shell.
fn word(text: &str) -> String {
    let is_safe = |it: u8| it.is_ascii_alphanumeric() || b".-_:/@%+".contains(&it);
    if !text.is_empty() && text.bytes().all(is_safe) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The app's own file. Before each use it is made sure that nobody else could write to it.
#[derive(Debug)]
pub struct KnownHosts {
    folder: PathBuf,
}

impl KnownHosts {
    #[cfg(test)]
    pub(crate) fn of(folder: PathBuf) -> Self {
        Self { folder }
    }

    #[must_use]
    pub fn own() -> Self {
        let folder = place::other_folder().unwrap_or_else(|| place::home().join(FOLDER));
        Self { folder }
    }

    /// Where it is, for `ssh`. It may not be there yet.
    ///
    /// # Errors
    ///
    /// It cannot be used.
    pub fn path(&self) -> Result<PathBuf> {
        self.load()
            .map(|(path, _)| path)
            .map_err(|trouble| trouble.note("use the keys of other machines"))
    }

    /// The key that it has of the machine.
    ///
    /// # Errors
    ///
    /// The file cannot be used.
    pub fn key_of(&self, name: &str) -> Result<Option<HostKey>> {
        let loaded = self.load();
        loaded
            .map(|(_, text)| text.lines().find_map(|line| HostKey::read(line, name)))
            .map_err(|trouble| trouble.note("use the keys of other machines"))
    }

    /// Remembers a key that the user agreed to.
    ///
    /// # Errors
    ///
    /// The file cannot be used or written, or has another key for the machine.
    pub fn add(&self, key: &HostKey) -> Result<()> {
        self.try_to_add(key)
            .map_err(|trouble| trouble.note("remember the key of a machine"))
    }

    /// Remembers a key that the user agreed to, in the place of `before`, which they saw too.
    ///
    /// # Errors
    ///
    /// The file cannot be used or written, or has yet another key for the machine.
    pub fn replace(&self, before: &HostKey, key: &HostKey) -> Result<()> {
        self.try_to_replace(Some(before), key)
            .map_err(|trouble| trouble.note("replace the key of a machine"))
    }

    fn try_to_add(&self, key: &HostKey) -> Result<()> {
        self.try_to_replace(None, key)
    }

    fn try_to_replace(&self, before: Option<&HostKey>, key: &HostKey) -> Result<()> {
        let _one = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
        let (path, mut text) = self.load()?;
        let line = key.to_string();
        if text.lines().any(|other| other == line) {
            return Ok(());
        }
        let is_before =
            |line: &str| before.is_some() && HostKey::read(line, &key.name).as_ref() == before;
        // Patterns of the user count too, and a key that is not the one they saw.
        if let Some(lines) = found(&key.name, &path)? {
            let mut lines = lines.lines().filter(|line| !line.starts_with('#'));
            if !lines.all(is_before) {
                return Err(Trouble::OtherKey);
            }
            text = text
                .split_inclusive('\n')
                .filter(|line| !is_before(line))
                .collect();
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&line);
        text.push('\n');
        Ok(saving::write(&path, text.as_bytes())?)
    }

    /// Forgets the machine. Other lines stay as they are.
    ///
    /// # Errors
    ///
    /// The file cannot be used or written.
    pub fn remove(&self, name: &str) -> Result<()> {
        self.try_to_remove(name)
            .map_err(|trouble| trouble.note("forget the key of a machine"))
    }

    fn try_to_remove(&self, name: &str) -> Result<()> {
        let _one = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
        let (path, text) = self.load()?;
        let is_of = |line: &&str| HostKey::read(line, name).is_some();
        let rest: String = text
            .split_inclusive('\n')
            .filter(|line| !is_of(line))
            .collect();
        if rest != text {
            saving::write(&path, rest.as_bytes())?;
        }
        Ok(())
    }

    /// Where the file is and what it says, which is nothing if it is not there.
    fn load(&self) -> Result<(PathBuf, String)> {
        // The home folder may be behind a link, but not what is in it.
        let (parent, name) = self
            .folder
            .parent()
            .zip(self.folder.file_name())
            .ok_or(Trouble::Unsafe)?;
        let folder = parent.canonicalize()?.join(name);
        let path = folder.join(NAME);
        let none = |path| Ok((path, String::new()));
        match is_own_folder(&folder) {
            Ok(true) => {}
            Ok(false) => return Err(Trouble::Unsafe),
            Err(error) if error.kind() == ErrorKind::NotFound => return none(path),
            Err(error) => return Err(error.into()),
        }
        let mut file = match open_without_links(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return none(path),
            Err(error) if is_link(&error) => return Err(Trouble::Unsafe),
            Err(error) => return Err(error.into()),
        };
        if !is_private_file(&file)? {
            return Err(Trouble::Unsafe);
        }
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Ok((path, text))
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use redshift_core::id::new_id;

    use super::*;

    const ONE: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f";
    const OTHER: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIB8eHRwbGhkYFxYVFBMSERAPDg0MCwoJCAcGBQQDAgEA";

    const THIRD: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIAcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcH";

    struct Trial(PathBuf, KnownHosts);

    impl Trial {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("redshift-hosts-{}", new_id()));
            fs::create_dir(&root).unwrap();
            let folder = root.join("own");
            Self(root, KnownHosts { folder })
        }

        fn file(&self) -> PathBuf {
            self.1.folder.join(NAME)
        }

        fn text(&self) -> String {
            fs::read_to_string(self.file()).unwrap()
        }

        fn is_unsafe(&self) -> bool {
            let before = fs::read(self.file()).ok();
            let results = [
                self.1.path().map(drop),
                self.1.add(&key("new.example", ONE)),
                self.1.remove("a.example"),
            ];
            let all = results
                .iter()
                .all(|result| matches!(result, Err(Trouble::Unsafe)));
            all && fs::read(self.file()).ok() == before
        }
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn key(name: &str, key: &str) -> HostKey {
        HostKey::read(&format!("{name} ssh-ed25519 {key}\n"), name).unwrap()
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_machine_has_the_name_that_ssh_gives_it() {
        assert_eq!(name_of("Mac.example", 22, None), "mac.example");
        assert_eq!(name_of("192.0.2.1", 2222, None), "[192.0.2.1]:2222");
        assert_eq!(name_of("192.0.2.1", 2222, Some("Work")), "work");
    }

    #[test]
    fn only_a_key_of_that_machine_alone_is_read() {
        let line = format!("a.example ssh-ed25519 {ONE}");
        let read = HostKey::read(&line, "a.example").unwrap();
        assert_eq!(read.to_string(), line);
        for (line, name) in [
            (line.clone(), "b.example"),
            (format!("{line} comment"), "a.example"),
            (format!("@revoked {line}"), "@revoked"),
            (
                format!("a.example,b.example ssh-ed25519 {ONE}"),
                "a.example",
            ),
            (format!("*.example ssh-ed25519 {ONE}"), "*.example"),
            (format!("a.example ssh-rsa {ONE}"), "a.example"),
            (format!("a.example ssh-ed25519 {}", &ONE[..20]), "a.example"),
            ("a.example ssh-ed25519 ????".into(), "a.example"),
            (format!("{line}\n{line}"), "a.example"),
            (String::new(), ""),
        ] {
            assert_eq!(HostKey::read(&line, name), None, "{line}");
        }
    }

    #[test]
    fn the_fingerprint_is_the_one_that_ssh_shows() {
        let trial = Trial::new();
        let key = key("a.example", ONE);
        trial.1.add(&key).unwrap();
        let shown = Command::new(KEYGEN)
            .arg("-lf")
            .arg(trial.file())
            .output()
            .unwrap();
        let shown = String::from_utf8(shown.stdout).unwrap();
        assert_eq!(shown.split(' ').nth(1), Some(key.fingerprint().as_str()));
    }

    #[test]
    fn a_key_is_kept_until_it_is_removed_and_never_replaced() {
        let trial = Trial::new();
        let (own, a) = (&trial.1, key("a.example", ONE));
        assert!(own.path().is_ok() && !trial.file().exists());
        own.remove("a.example").unwrap();
        own.add(&a).unwrap();
        own.add(&key("[a.example]:2222", OTHER)).unwrap();
        own.add(&a).unwrap();
        let both = format!("a.example ssh-ed25519 {ONE}\n[a.example]:2222 ssh-ed25519 {OTHER}\n");
        assert_eq!(trial.text(), both);
        assert!(own.key_of("a.example").unwrap().is_some());
        assert!(own.key_of("b.example").unwrap().is_none());
        let changed = own.add(&key("a.example", OTHER));
        assert!(matches!(changed, Err(Trouble::OtherKey)));
        assert_eq!(trial.text(), both);
        own.remove("a.example").unwrap();
        assert!(!is_known("a.example", &[trial.file()]).unwrap());
        assert!(is_known("[a.example]:2222", &[trial.file()]).unwrap());
        own.add(&key("a.example", OTHER)).unwrap();
    }

    #[test]
    fn lines_that_the_user_wrote_stay_and_count() {
        let trial = Trial::new();
        trial.1.add(&key("a.example", ONE)).unwrap();
        let written = format!("# mine\n*.home ssh-ed25519 {ONE}");
        fs::write(trial.file(), &written).unwrap();
        let hidden = trial.1.add(&key("mac.home", OTHER));
        assert!(matches!(hidden, Err(Trouble::OtherKey)));
        trial.1.remove("mac.home").unwrap();
        assert_eq!(trial.text(), written);
        trial.1.add(&key("b.example", OTHER)).unwrap();
        let more = format!("{written}\nb.example ssh-ed25519 {OTHER}\n");
        assert_eq!(trial.text(), more);
    }

    #[test]
    fn a_file_that_others_could_change_is_not_used() {
        let trial = Trial::new();
        trial.1.add(&key("a.example", ONE)).unwrap();
        let (file, folder) = (trial.file(), trial.1.folder.clone());
        for mode in [0o644, 0o620, 0o602, 0o400] {
            set_mode(&file, mode);
            assert!(trial.is_unsafe(), "{mode:o}");
        }
        set_mode(&file, 0o600);
        for (mode, is_unsafe) in [(0o775, true), (0o702, true), (0o755, false)] {
            set_mode(&folder, mode);
            assert_eq!(trial.1.path().is_err(), is_unsafe, "{mode:o}");
        }
        let aside = trial.0.join("aside");
        fs::rename(&file, &aside).unwrap();
        symlink(&aside, &file).unwrap();
        assert!(trial.is_unsafe(), "the file is a link");
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(trial.1.path().is_err(), "it is a folder");
        fs::remove_dir(&file).unwrap();
        fs::rename(&aside, &file).unwrap();
        let moved = trial.0.join("moved");
        fs::rename(&folder, &moved).unwrap();
        symlink(&moved, &folder).unwrap();
        assert!(trial.is_unsafe(), "the folder is a link");
    }

    #[test]
    fn what_the_user_has_for_ssh_is_looked_through() {
        let trial = Trial::new();
        let file = trial.0.join("theirs");
        let has = |text: &str, name: &str| {
            fs::write(&file, text).unwrap();
            is_known(
                name,
                &[trial.0.join("gone"), "/dev/null".into(), file.clone()],
            )
            .unwrap()
        };
        let line = format!("a.example ssh-ed25519 {ONE}\n");
        assert!(has(&line, "a.example"));
        assert!(!has(&line, "b.example") && !has(&line, "[a.example]:2222"));
        assert!(!has("", "a.example"));
        assert!(has(&format!("@revoked {line}"), "a.example"));
        assert!(has(&format!("*.example ssh-ed25519 {ONE}\n"), "a.example"));
        fs::write(&file, &line).unwrap();
        let hashed = Command::new(KEYGEN)
            .args(["-q", "-H", "-f"])
            .arg(&file)
            .output()
            .unwrap();
        assert!(hashed.status.success());
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("|1|") && has(&text, "a.example"));
        set_mode(&file, 0);
        assert!(is_known("a.example", std::slice::from_ref(&file)).is_err());
        assert!(is_known("a.example", std::slice::from_ref(&trial.0)).is_err());
    }

    #[test]
    fn a_key_takes_the_place_of_the_one_that_the_user_saw() {
        let trial = Trial::new();
        let (old, new) = (key("a.example", ONE), key("a.example", OTHER));
        let beside = key("b.example", ONE);
        trial.1.add(&beside).unwrap();
        trial.1.add(&old).unwrap();
        // Another is there than the user saw.
        let replaced = trial.1.replace(&new, &key("a.example", THIRD));
        assert!(matches!(replaced, Err(Trouble::OtherKey)));
        trial.1.replace(&old, &new).unwrap();
        assert_eq!(trial.1.key_of("a.example").unwrap(), Some(new.clone()));
        assert_eq!(trial.1.key_of("b.example").unwrap(), Some(beside));
        let path = trial.1.path().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2, "{text}");
        fs::write(&path, format!("{text}*.example ssh-ed25519 {ONE}\n")).unwrap();
        let replaced = trial.1.replace(&new, &old);
        assert!(matches!(replaced, Err(Trouble::OtherKey)));
    }

    #[test]
    fn a_command_is_given_only_if_it_does_what_is_wanted() {
        let home = Path::new("/home/me");
        let usual = home.join(".ssh/known_hosts");
        let clear = |name: &str, file: &Path, entry: &str| {
            let lines = format!("# Host {name} found: line 1\n{entry} ssh-ed25519 {ONE}\n");
            clearing(name, file, &lines, home)
        };
        let gives = |name: &str| clear(name, &usual, name);
        assert_eq!(gives("a.example").unwrap(), "ssh-keygen -R a.example");
        let port = gives("[a.example]:2222").unwrap();
        assert_eq!(port, "ssh-keygen -R '[a.example]:2222'");
        let odd = gives("a;'$(b)").unwrap();
        assert_eq!(odd, r"ssh-keygen -R 'a;'\''$(b)'");
        assert_eq!(gives("a\u{202e}b"), None);
        assert!(clear("a", &usual, "|1|x=|y=").is_some());
        assert!(clear("a", &usual, "a,b").is_some());
        let other = clear("a", &home.join("my keys"), "a").unwrap();
        assert_eq!(other, "ssh-keygen -R a -f '/home/me/my keys'");
        assert_eq!(clear("a", Path::new("/etc/ssh/ssh_known_hosts"), "a"), None);
        assert_eq!(clear("a.b", &usual, "*.b"), None);
        assert_eq!(clear("a", &usual, "@cert-authority a"), None);
    }

    #[test]
    fn no_command_is_given_for_a_machine_in_two_files() {
        let trial = Trial::new();
        let files = ["one", "two"].map(|name| trial.0.join(name));
        let line = format!("a.example ssh-ed25519 {ONE}\n");
        for file in &files {
            fs::write(file, &line).unwrap();
        }
        assert_eq!(way_to_clear("a.example", &files).unwrap(), None);
        assert_eq!(way_to_clear("b.example", &files).unwrap(), None);
        set_mode(&files[0], 0);
        assert!(way_to_clear("a.example", &files).is_err());
    }

    #[test]
    fn the_file_of_a_test_is_not_the_users() {
        let own = place::home().join(FOLDER);
        assert!(!KnownHosts::own().folder.starts_with(own));
    }
}
