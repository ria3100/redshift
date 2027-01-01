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
        match file.metadata() {
            Ok(about) if about.is_file() => {}
            Ok(_) if file == Path::new("/dev/null") => continue,
            // It may be a pipe, which nobody writes to.
            Ok(_) => return Err(ErrorKind::InvalidInput.into()),
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        }
        // `ssh-keygen` also finds names that are hashed and patterns.
        let status = Command::new(KEYGEN)
            .arg("-F")
            .arg(name)
            .arg("-f")
            .arg(file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        match status.code() {
            Some(0) => return Ok(true),
            Some(NOT_FOUND) => {}
            _ => return Err(Error::other("ssh-keygen failed")),
        }
    }
    Ok(false)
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

    /// Whether it has a key of the machine.
    ///
    /// # Errors
    ///
    /// The file cannot be used.
    pub fn has(&self, name: &str) -> Result<bool> {
        let loaded = self.load();
        loaded
            .map(|(_, text)| text.lines().any(|line| HostKey::read(line, name).is_some()))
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

    fn try_to_add(&self, key: &HostKey) -> Result<()> {
        let _one = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
        let (path, mut text) = self.load()?;
        let line = key.to_string();
        if text.lines().any(|other| other == line) {
            return Ok(());
        }
        if is_known(&key.name, std::slice::from_ref(&path))? {
            return Err(Trouble::OtherKey);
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
        assert!(own.has("a.example").unwrap() && !own.has("b.example").unwrap());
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
    fn the_file_of_a_test_is_not_the_users() {
        let own = place::home().join(FOLDER);
        assert!(!KnownHosts::own().folder.starts_with(own));
    }
}
