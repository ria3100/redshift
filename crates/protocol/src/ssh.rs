// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The way to the host of another machine: the `ssh` of macOS, with what the user set for it, starts
//! `redshift --connect` there. Who the other machine is, is for `ssh` to find out by its key; what it
//! says is only taken for which of a few things went wrong.

use std::fs;
use std::io::{Error, ErrorKind, Read, Result as IoResult};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{Builder, sleep};
use std::time::{Duration, Instant};

use redshift_core::id::new_id;
use redshift_core::log;
use redshift_os::files::make_folder;
use redshift_os::group::{Signal, lead_group, tell_group};
use redshift_os::local::{UnixStream, stdio};
use redshift_os::wait::has_input;

use crate::arguments::START_ARGUMENT;
use crate::known_hosts::{HostKey, KnownHosts, Trouble, is_known, name_of, way_to_clear};
use crate::opening::{Opened, Standing, new_mark, read};

mod login;

use login::Login;

const SSH: &str = "/usr/bin/ssh";
/// Has a debug build run another program for it, for trials.
const OTHER_SSH: Option<&str> = if cfg!(debug_assertions) {
    Some("REDSHIFT_DEBUG_SSH")
} else {
    None
};
/// What `ssh` ends with for a failure of its own.
const OWN_FAILURE: i32 = 255;
/// For all until the other machine has said its line: the connection, its login shell and the host.
const PATIENCE: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(20);
/// For the last words of an `ssh` that has ended. What it started may keep its output open.
const LAST_WORDS: Duration = Duration::from_millis(500);
/// Bytes that the login shell may say before the line.
const MOST_NOISE: usize = 1 << 16;
/// Bytes of the last that `ssh` complained of.
const MOST_COMPLAINT: usize = 1 << 14;
/// Words in a list of files that `ssh` tells.
const MOST_WORDS: usize = 32;

/// Where Redshift is looked for on the other machine.
const FOLDERS: &str = r#"/Applications "$HOME/Applications""#;
const MISSING: &[u8] = b"missing";

/// What the user's settings for `ssh` do not change. The first value that it gets for one counts.
const OPTIONS: [&str; 24] = [
    "BatchMode=yes",
    "ConnectTimeout=15",
    "ServerAliveInterval=15",
    "ServerAliveCountMax=3",
    "StrictHostKeyChecking=yes",
    "UpdateHostKeys=no",
    "CheckHostIP=no",
    "VerifyHostKeyDNS=no",
    // Another connection was let in without a look at the key here.
    "ControlMaster=no",
    "ControlPath=none",
    "ClearAllForwardings=yes",
    "ForwardAgent=no",
    "ForwardX11=no",
    "Tunnel=no",
    "PermitLocalCommand=no",
    "RemoteCommand=none",
    "SessionType=default",
    "ForkAfterAuthentication=no",
    "StdinNull=no",
    "Compression=yes",
    // Its words tell what went wrong.
    "LogLevel=ERROR",
    "HashKnownHosts=no",
    "EscapeChar=none",
    "RequestTTY=no",
];

/// What the user writes after `ssh`, such as `mac-mini` or `user@192.0.2.10`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination(String);

impl Destination {
    /// `None` if it could be an option, or more than one word.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let is_word = |text: &str| !text.contains(|it: char| it.is_whitespace() || it.is_control());
        (!text.is_empty() && !text.starts_with('-') && is_word(text)).then(|| Self(text.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why `ssh` did not get in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The machine was never connected to. Its key is to be [looked at](Ssh::look).
    UnknownKey,
    ChangedKey,
    RevokedKey,
    NoSuchName,
    /// Nothing answers: it is off, asleep, or in another network.
    NoAnswer,
    /// It is there, but Remote Login is off.
    NotListening,
    /// It does not take the user's keys.
    NotLetIn,
}

#[derive(Debug)]
pub enum Failure {
    Refused(Refusal),
    /// `ssh` ended for another reason. These are its last words.
    Other(String),
    /// There is no Redshift where it is looked for.
    NoRedshift,
    /// Something ran there, but did not say the line. It may be a Redshift that is too old.
    NoLine,
    /// What the Redshift there said, which was not [`Standing::Ready`].
    Told(Opened),
    Late,
    /// [`Stop::stop`] was called.
    Stopped,
    /// The app's own file of keys, or one of the user's, cannot be used.
    Keys(Trouble),
    Io(Error),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Io(error)
    }
}

impl From<Trouble> for Failure {
    fn from(trouble: Trouble) -> Self {
        Self::Keys(trouble)
    }
}

impl Failure {
    /// Keeps the kind in the log, without the machine.
    fn note(self, what: &'static str) -> Self {
        match &self {
            Self::Io(error) => log::could_not(what, error),
            // It was noted where it happened.
            Self::Keys(_) | Self::Stopped => {}
            Self::Refused(refusal) => log::could_not_for(what, format_args!("{refusal:?}")),
            Self::Other(_) => log::could_not_for(what, "ssh failed"),
            Self::NoRedshift => log::could_not_for(what, "there is no Redshift"),
            Self::NoLine => log::could_not_for(what, "it did not say its line"),
            Self::Told(opened) => log::could_not_for(what, format_args!("{:?}", opened.state)),
            Self::Late => log::could_not_for(what, "it took too long"),
        }
        self
    }
}

pub type Result<T> = std::result::Result<T, Failure>;

/// What the host there is to do for a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    /// Let this one in.
    Join,
    /// Start first, though the user stopped it.
    Start,
}

/// What became of [`Ssh::connect`].
#[derive(Debug)]
pub struct Tried {
    /// The name of the machine in files of keys, once that is known.
    pub name: Option<String>,
    pub result: Result<Connected>,
}

/// A connection with the host of another machine, which has said that it is ready.
#[derive(Debug)]
pub struct Connected {
    /// The host's first envelope comes next. Only `ssh` has the other end.
    pub stream: UnixStream,
    pub opened: Opened,
    /// The connection ends when this is dropped.
    pub ssh: Running,
}

/// What can be done about a key that is not the one that is known.
#[derive(Debug)]
pub enum Examined {
    /// The app's own file is the one that counts, and may have the key from `before`.
    Own {
        before: Option<HostKey>,
        key: HostKey,
    },
    /// The user's own files know the machine, which only they change. `clears` is the command for it.
    Users { clears: Option<String> },
}

/// How `ssh` is run.
#[derive(Debug)]
pub struct Ssh {
    program: PathBuf,
    keys: KnownHosts,
    patience: Duration,
    login: fn() -> Login,
}

impl Default for Ssh {
    fn default() -> Self {
        Self {
            program: OTHER_SSH
                .and_then(std::env::var_os)
                .map_or_else(|| SSH.into(), Into::into),
            keys: KnownHosts::own(),
            patience: PATIENCE,
            login: Login::of_user,
        }
    }
}

impl Ssh {
    /// Connects to the host there. This can take up to a minute, so it is not for the main thread.
    pub fn connect(&self, to: &Destination, wish: Wish, stop: &Stop) -> Tried {
        let until = Instant::now() + self.patience;
        let settings = self.settings(to, stop, until);
        let name = settings.as_ref().ok().map(|settings| settings.name.clone());
        let result = settings
            .and_then(|settings| self.connect_with(&settings, (to, wish), stop, until))
            .map_err(|failure| {
                let failure = if stop.is_stopped() {
                    Failure::Stopped
                } else {
                    failure
                };
                failure.note("connect to another machine")
            });
        Tried { name, result }
    }

    fn connect_with(
        &self,
        settings: &Settings,
        (to, wish): (&Destination, Wish),
        stop: &Stop,
        until: Instant,
    ) -> Result<Connected> {
        let mut command = self.command();
        // One file or the other: with both, a key that changed in one could be hidden by the other.
        if self.keys.key_of(&settings.name)?.is_some() && !settings.is_known()? {
            command.args(own_keys(&self.keys.path()?)?);
        }
        let mark = new_mark();
        command.args(["--", to.as_str(), &line_there(&mark, wish, FOLDERS)]);
        let (stream, other) = UnixStream::pair()?;
        command
            .stdin(stdio(other.try_clone()?))
            .stdout(stdio(other));
        let mut ssh = Running::start(command, stop)?;
        match opening(&stream, &mark, until)? {
            Line::Said(said) if said == MISSING => Err(Failure::NoRedshift),
            Line::Said(said) => match read(&said) {
                Ok(opened) if opened.state == Standing::Ready => Ok(Connected {
                    stream,
                    opened,
                    ssh,
                }),
                Ok(opened) => Err(Failure::Told(opened)),
                Err(_) => Err(Failure::NoLine),
            },
            Line::Late => Err(Failure::Late),
            Line::TooMuch => Err(Failure::NoLine),
            Line::Ended => {
                let (status, words) = ssh.end(until)?;
                Err(if status.code() == Some(OWN_FAILURE) {
                    why(&words)
                } else {
                    Failure::NoLine
                })
            }
        }
    }

    /// The key of a machine that is not known yet, for the user to compare. It asks for nothing else
    /// there. It takes as long as [`Ssh::connect`].
    ///
    /// # Errors
    ///
    /// The machine cannot be reached, or does not show one key.
    pub fn look(&self, at: &Destination, stop: &Stop) -> Result<HostKey> {
        let until = Instant::now() + self.patience;
        self.settings(at, stop, until)
            .and_then(|settings| self.look_with(&settings, at, stop, until))
            .map_err(|failure| not_looked(failure, stop))
    }

    /// Looks at the key that a machine has now, and where the one is that is known. It takes as long as
    /// [`Ssh::connect`].
    ///
    /// # Errors
    ///
    /// As those of [`Ssh::look`], or a file of keys cannot be used.
    pub fn examine(&self, at: &Destination, stop: &Stop) -> Result<Examined> {
        let until = Instant::now() + self.patience;
        self.settings(at, stop, until)
            .and_then(|settings| {
                if settings.is_known()? {
                    let clears = way_to_clear(&settings.name, &settings.files);
                    let clears = clears.unwrap_or_else(|error| {
                        log::could_not("read the user's keys of other machines", &error);
                        None
                    });
                    return Ok(Examined::Users { clears });
                }
                let before = self.keys.key_of(&settings.name)?;
                let key = self.look_with(&settings, at, stop, until)?;
                Ok(Examined::Own { before, key })
            })
            .map_err(|failure| not_looked(failure, stop))
    }

    fn look_with(
        &self,
        settings: &Settings,
        at: &Destination,
        stop: &Stop,
        until: Instant,
    ) -> Result<HostKey> {
        let folder = Scratch::new()?;
        let file = folder.0.join("key");
        let mut command = self.bare_command();
        command
            // Before the other, as the first value counts.
            .args(["-o", "StrictHostKeyChecking=accept-new"])
            .args(["-o", "PreferredAuthentications=none"])
            .args(["-o", "GlobalKnownHostsFile=/dev/null"])
            .args(own_keys(&file)?);
        command.args(options()).args(["--", at.as_str(), "true"]);
        command.stdin(Stdio::null()).stdout(Stdio::null());
        let (_, words) = Running::start(command, stop)?.end(until)?;
        let text = match fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Err(why(&words)),
            Err(error) => return Err(error.into()),
        };
        HostKey::read(&text, &settings.name).ok_or_else(|| Failure::Other(last_line(&words)))
    }

    fn command(&self) -> Command {
        let mut command = self.bare_command();
        command.args(options());
        command
    }

    fn bare_command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.arg("-T");
        (self.login)().give_to(&mut command);
        command
    }

    /// What the user's settings say of the machine. It is not connected to.
    fn settings(&self, of: &Destination, stop: &Stop, until: Instant) -> Result<Settings> {
        let mut command = self.command();
        command.args(["-G", "--", of.as_str()]);
        let (told, output) = UnixStream::pair()?;
        command.stdin(Stdio::null()).stdout(stdio(output));
        let mut ssh = Running::start(command, stop)?;
        let mut text = Vec::new();
        if !read_until(&told, until, |byte| {
            text.push(byte);
            text.len() < MOST_NOISE
        })? {
            return Err(Failure::Late);
        }
        let (status, words) = ssh.end(until)?;
        let settings = Settings::read(&String::from_utf8_lossy(&text));
        settings
            .filter(|_| status.success())
            .ok_or_else(|| Failure::Other(last_line(&words)))
    }
}

fn not_looked(failure: Failure, stop: &Stop) -> Failure {
    let failure = if stop.is_stopped() {
        Failure::Stopped
    } else {
        failure
    };
    failure.note("look at the key of a machine")
}

fn options() -> impl Iterator<Item = &'static str> {
    OPTIONS.into_iter().flat_map(|option| ["-o", option])
}

/// Has `ssh` know machines only by this file, and by that of the whole system.
fn own_keys(file: &Path) -> Result<[String; 4]> {
    let path = file.to_str().ok_or(Trouble::Unsafe)?;
    // `ssh` would take these for something else, even in quotes.
    if path.contains(['"', '\\', '$']) || path.contains(char::is_control) {
        return Err(Trouble::Unsafe.into());
    }
    let path = path.replace('%', "%%");
    Ok([
        "-o".into(),
        format!("UserKnownHostsFile=\"{path}\""),
        "-o".into(),
        "KnownHostsCommand=none".into(),
    ])
}

/// What runs on the other machine, in whatever shell the user has there. `folders` are words of `sh`.
fn line_there(mark: &str, wish: Wish, folders: &str) -> String {
    let start = match wish {
        Wish::Join => String::new(),
        Wish::Start => format!(" {START_ARGUMENT}"),
    };
    format!(
        "exec /bin/sh -c 'for a in {folders}; do r=\"$a/Redshift.app/Contents/MacOS/redshift\"; \
         [ -x \"$r\" ] && exec \"$r\" --connect {mark}{start}; done; echo \"{mark} missing\"'"
    )
}

/// What `ssh -G` tells.
#[derive(Debug, PartialEq, Eq)]
struct Settings {
    /// Of the machine in files of keys.
    name: String,
    files: Vec<PathBuf>,
}

impl Settings {
    fn read(text: &str) -> Option<Self> {
        let of = |key: &str| {
            let mut lines = text.lines().filter_map(|line| line.split_once(' '));
            lines.find(|(name, _)| *name == key).map(|(_, value)| value)
        };
        let port = of("port")?.parse().ok()?;
        let lists = [of("userknownhostsfile"), of("globalknownhostsfile")];
        Some(Self {
            name: name_of(of("hostname")?, port, of("hostkeyalias")),
            files: lists.into_iter().flatten().flat_map(files).collect(),
        })
    }

    /// Whether the user's own files say something of the machine.
    fn is_known(&self) -> Result<bool> {
        is_known(&self.name, &self.files).map_err(|error| {
            log::could_not("read the user's keys of other machines", &error);
            Failure::Keys(Trouble::Io(error))
        })
    }
}

/// The files in a list, in which nothing tells a space in a path from one between two. So these are
/// all that it may mean; most of them are not there.
fn files(list: &str) -> Vec<PathBuf> {
    let words: Vec<&str> = list.split(' ').take(MOST_WORDS).collect();
    let from = |start: usize| (start + 1..=words.len()).map(move |end| (start, end));
    (0..words.len())
        .flat_map(from)
        .map(|(start, end)| words[start..end].join(" "))
        .filter(|path| path.starts_with('/'))
        .map(PathBuf::from)
        .collect()
}

enum Line {
    /// What came after the mark.
    Said(Vec<u8>),
    Ended,
    Late,
    TooMuch,
}

/// Reads up to the line that begins with `mark`, and nothing of what comes after it.
fn opening(from: &UnixStream, mark: &str, until: Instant) -> IoResult<Line> {
    let (mut line, mut count, mut said) = (Vec::new(), 0, None);
    let is_over = read_until(from, until, |byte| {
        count += 1;
        if byte != b'\n' {
            line.push(byte);
        } else if let Some(rest) = line.strip_prefix(mark.as_bytes())
            && let Some(rest) = rest.strip_prefix(b" ")
        {
            said = Some(rest.trim_ascii_end().to_vec());
        } else {
            line.clear();
        }
        said.is_none() && count < MOST_NOISE
    })?;
    Ok(match said {
        Some(said) => Line::Said(said),
        None if !is_over => Line::Late,
        None if count == MOST_NOISE => Line::TooMuch,
        None => Line::Ended,
    })
}

/// Gives `take` one byte after the other until it returns `false`, or the other side ends. `false` if
/// that took too long.
fn read_until(
    mut from: &UnixStream,
    until: Instant,
    mut take: impl FnMut(u8) -> bool,
) -> IoResult<bool> {
    let mut byte = [0];
    loop {
        if !has_input(from, Some(until.saturating_duration_since(Instant::now())))? {
            return Ok(false);
        }
        match from.read(&mut byte) {
            Ok(1) if take(byte[0]) => {}
            Ok(_) => return Ok(true),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::ConnectionReset => return Ok(true),
            Err(error) => return Err(error),
        }
    }
}

/// Gives up what waits for another machine, from any thread. `ssh` ends at once then.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<Mutex<Stopping>>);

#[derive(Debug, Default)]
struct Stopping {
    is_stopped: bool,
    /// The group of what runs now. Its leader was not waited for, so the ID is still its own.
    group: Option<i32>,
}

impl Stop {
    pub fn stop(&self) {
        let mut stopping = self.lock();
        stopping.is_stopped = true;
        if let Some(group) = stopping.group {
            tell_group(group, Signal::Kill);
        }
    }

    fn is_stopped(&self) -> bool {
        self.lock().is_stopped
    }

    fn lock(&self) -> MutexGuard<'_, Stopping> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An `ssh`. When this is dropped it is ended, as is what it started, and waited for: that is not
/// for the main thread.
#[derive(Debug)]
pub struct Running {
    child: Child,
    stop: Stop,
    complaint: Arc<Mutex<Vec<u8>>>,
    reads: std::thread::JoinHandle<()>,
}

impl Running {
    /// The command has to be dropped for the other side of what it holds to end, so it is taken.
    fn start(mut command: Command, stop: &Stop) -> Result<Self> {
        let mut stopping = stop.lock();
        if stopping.is_stopped {
            return Err(Failure::Stopped);
        }
        let mut child = lead_group(command.stderr(Stdio::piped())).spawn()?;
        stopping.group = i32::try_from(child.id()).ok();
        drop(stopping);
        let complaint = Arc::default();
        let from = child.stderr.take();
        let to = Arc::clone(&complaint);
        let reads = Builder::new().name("ssh-complaint".into()).spawn(move || {
            if let Some(from) = from {
                keep_last(from, &to);
            }
        });
        match reads {
            Ok(reads) => Ok(Self {
                child,
                stop: stop.clone(),
                complaint,
                reads,
            }),
            Err(error) => {
                end(&mut child, stop);
                Err(error.into())
            }
        }
    }

    /// Gives it time to end by itself, as it does once it has passed on all that it was given.
    pub fn wait(&mut self, patience: Duration) {
        let start = Instant::now();
        while matches!(has_ended(&mut self.child, &self.stop), Ok(None))
            && start.elapsed() < patience
        {
            sleep(POLL);
        }
    }

    /// Waits for its end, and returns what it complained of.
    fn end(&mut self, until: Instant) -> Result<(ExitStatus, String)> {
        let status = loop {
            if let Some(status) = has_ended(&mut self.child, &self.stop)? {
                break status;
            }
            if Instant::now() >= until {
                return Err(Failure::Late);
            }
            sleep(POLL);
        };
        let ended = Instant::now();
        while !self.reads.is_finished() && ended.elapsed() < LAST_WORDS {
            sleep(POLL);
        }
        let complaint = self
            .complaint
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Ok((status, String::from_utf8_lossy(&complaint).into_owned()))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        end(&mut self.child, &self.stop);
    }
}

/// Once it was waited for, its ID may be that of another group.
fn has_ended(child: &mut Child, stop: &Stop) -> IoResult<Option<ExitStatus>> {
    let mut stopping = stop.lock();
    let status = child.try_wait()?;
    if status.is_some() {
        stopping.group = None;
    }
    Ok(status)
}

fn end(child: &mut Child, stop: &Stop) {
    while let Ok(None) = has_ended(child, stop) {
        if let Some(group) = stop.lock().group {
            tell_group(group, Signal::Kill);
        }
        sleep(Duration::from_millis(1));
    }
}

fn keep_last(mut from: impl Read, to: &Mutex<Vec<u8>>) {
    let mut bytes = [0; 1024];
    while let Ok(length @ 1..) = from.read(&mut bytes) {
        let mut all = to.lock().unwrap_or_else(PoisonError::into_inner);
        all.extend_from_slice(&bytes[..length]);
        let surplus = all.len().saturating_sub(MOST_COMPLAINT);
        all.drain(..surplus);
    }
}

/// What the words of `ssh` mean. They are the same in every language.
fn why(words: &str) -> Failure {
    let known = [
        ("REVOKED HOST KEY", Refusal::RevokedKey),
        (
            "REMOTE HOST IDENTIFICATION HAS CHANGED",
            Refusal::ChangedKey,
        ),
        ("host key is known for", Refusal::UnknownKey),
        ("Could not resolve hostname", Refusal::NoSuchName),
        ("Connection refused", Refusal::NotListening),
        ("timed out", Refusal::NoAnswer),
        ("No route to host", Refusal::NoAnswer),
        ("Host is down", Refusal::NoAnswer),
        ("Network is unreachable", Refusal::NoAnswer),
        ("Permission denied (", Refusal::NotLetIn),
        ("Too many authentication failures", Refusal::NotLetIn),
    ];
    let found = known.iter().find(|(part, _)| words.contains(part));
    found.map_or_else(
        || Failure::Other(last_line(words)),
        |(_, refusal)| Failure::Refused(*refusal),
    )
}

/// It may come from the other machine, so nothing in it can move a cursor.
fn last_line(words: &str) -> String {
    let line = words.lines().rev().find(|line| !line.trim().is_empty());
    let plain = |it: &char| !it.is_control();
    line.unwrap_or_default()
        .trim()
        .chars()
        .filter(plain)
        .collect()
}

/// A folder that only the user can open, which is gone when this is dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> IoResult<Self> {
        let folder = std::env::temp_dir().join(format!("redshift-key-{}", new_id()));
        make_folder(&folder)?;
        Ok(Self(folder))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests;
