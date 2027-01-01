// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where the host listens for screens, and that there is one host for the data. Only this program
//! gets in, and not from below the host: an agent runs as the same user, and could otherwise
//! approve what it asks for.

use std::fs::{File, TryLockError};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use redshift_agent::{GATE_ARGUMENT, RELAY_ARGUMENT};
use redshift_core::log;
use redshift_os::files::{Opening as _, is_private_folder, make_folders, make_private, rewrite};
use redshift_os::local::{SocketAddr, UnixListener, UnixStream};
use redshift_os::peer::{Token, has_argument};
use redshift_os::process::{info, session};
use redshift_protocol::arguments::{
    AS_FAR, COMMAND_ARGUMENT, CONNECT_ARGUMENT, HOST_ARGUMENT, KEEP_ARGUMENT,
};
use redshift_protocol::marks;
use redshift_protocol::reach::{is_own, mark, places};

use crate::remote_login;

const LOCK: &str = "host.lock";
const LOCK_PATIENCE: Duration = Duration::from_secs(5);
const LOCK_POLL: Duration = Duration::from_millis(20);
/// Processes above another one that are looked at.
const MOST_ABOVE: usize = 100;

/// The socket, which is gone when this is dropped.
pub(crate) struct Door {
    path: PathBuf,
}

impl Door {
    pub(crate) fn open(data: &Path) -> Result<(Self, UnixListener)> {
        let [with_data, apart] = places(data);
        let listener = listen(&with_data).map(|listener| (with_data, listener));
        let (path, listener) =
            listener.or_else(|_| Ok::<_, Error>((apart.clone(), listen(&apart)?)))?;
        Ok((Self { path }, listener))
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        // It stays if it has data.
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

fn listen(path: &Path) -> Result<UnixListener> {
    SocketAddr::from_pathname(path)?;
    if let Some(folder) = path.parent() {
        make_folders(folder)?;
        if !is_private_folder(folder)? {
            return Err(Error::from(ErrorKind::PermissionDenied));
        }
    }
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    make_private(path)?;
    Ok(listener)
}

/// Held as long as this process is the host of the data. The system lets go of it when the process
/// ends in whatever way.
pub(crate) struct Lock {
    file: File,
}

impl Lock {
    /// Waits for a host that is about to end. `None` if there is another one.
    pub(crate) fn take(data: &Path) -> Result<Option<Self>> {
        Self::take_within(data, LOCK_PATIENCE)
    }

    /// `None` if another process has it now.
    pub(crate) fn try_take(data: &Path) -> Result<Option<Self>> {
        Self::take_within(data, Duration::ZERO)
    }

    /// Waits for as long as another process has it.
    pub(crate) fn wait(data: &Path) -> Result<Self> {
        Self::wait_for(data, LOCK)
    }

    /// Of another file in the data.
    pub(crate) fn wait_for(data: &Path, name: &str) -> Result<Self> {
        let file = Self::open(data, name)?;
        loop {
            match file.lock() {
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                result => return result.map(|()| Self { file }),
            }
        }
    }

    /// Lets another process have it before this one is gone, whoever has the file open too.
    pub(crate) fn release(&self) -> Result<()> {
        self.file.unlock()
    }

    /// Replaces what the file says.
    pub(crate) fn write(&self, text: &[u8]) -> Result<()> {
        rewrite(&self.file, text)
    }

    fn open(data: &Path, name: &str) -> Result<File> {
        make_folders(data)?;
        // Closed in what this process starts, as it would hold the lock too.
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .private()
            .open(data.join(name))
    }

    fn take_within(data: &Path, patience: Duration) -> Result<Option<Self>> {
        let file = Self::open(data, LOCK)?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(Self { file })),
                Err(TryLockError::WouldBlock) if start.elapsed() < patience => {
                    std::thread::sleep(LOCK_POLL);
                }
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
    }
}

/// What wants in. Its process does not say so itself: what it was started with tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// The app's window on this Mac.
    Window,
    /// The app on another Mac, through [`crate::connect`].
    Far,
    /// [`crate::command`], which shows nothing.
    Command,
}

/// What this program runs as, if that may ask for something. As a relay it would pass on what anybody gives
/// it. So it does for an app on another machine, for which [`admit`] asks more.
fn role(pid: i32) -> Option<Role> {
    let silent = [RELAY_ARGUMENT, GATE_ARGUMENT, HOST_ARGUMENT, KEEP_ARGUMENT];
    if has_argument(pid, &silent)? {
        return None;
    }
    if has_argument(pid, &[CONNECT_ARGUMENT])? {
        return Some(Role::Far);
    }
    if has_argument(pid, &[COMMAND_ARGUMENT])? {
        return Some(Role::Command);
    }
    let is_far = AS_FAR.map_or(Some(false), |far| has_argument(pid, &[far]))?;
    Some(if is_far { Role::Far } else { Role::Window })
}

/// Who wants in to the host of `data`, if they may.
pub(crate) fn admit(stream: &UnixStream, data: &Path) -> Option<(Token, Role)> {
    let token = Token::of(stream)?;
    let role = role(token.pid())?;
    let connects = has_argument(token.pid(), &[CONNECT_ARGUMENT])?;
    // A window may have the mark: `open` passes it on when an agent opens the app for the user.
    let is_marked = (role == Role::Command || connects) && is_marked(token.pid(), data)?;
    let is_below = is_marked || is_from(token.pid(), std::process::id());
    if !is_own(stream, token) || is_below {
        return None;
    }
    if connects {
        if !marks::is_shared() {
            return None;
        }
        if let Err(doubt) = remote_login::check(token.pid()) {
            let why = doubt.words();
            log::refused(
                "the host",
                Some(why),
                format_args!("another machine: {why}"),
            );
            return None;
        }
    }
    Some((token, role))
}

/// Whether the host of `data` started this process, or something above it. That host may have ended.
pub(crate) fn is_from_host(data: &Path) -> bool {
    let (name, value) = mark(data);
    std::env::var_os(name).is_some_and(|own| own == *value)
}

/// Whether the host of `data` started `pid`, or something above it, as far as its environment tells.
/// `None` if that cannot be read.
fn is_marked(pid: i32, data: &Path) -> Option<bool> {
    let (name, value) = mark(data);
    has_argument(pid, &[&format!("{name}={value}")])
}

/// Whether the host of `data`, which is the process `host`, started this one or something above it.
pub(crate) fn is_below_host(data: &Path, host: i32) -> bool {
    let own = i32::try_from(std::process::id());
    is_from_host(data) || own.is_ok_and(|own| is_from(own, host.cast_unsigned()))
}

/// Whether `pid` was started by what the process `host` started. If those between have ended, its
/// session tells, as the host leads one of its own.
fn is_from(pid: i32, host: u32) -> bool {
    let parent = |pid: &u32| Some(info(i32::try_from(*pid).ok()?)?.parent);
    let above = std::iter::successors(info(pid).map(|info| info.parent), parent);
    above.take(MOST_ABOVE).any(|pid| pid == host)
        || (pid.cast_unsigned() != host && session(pid).map(i32::cast_unsigned) == Some(host))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};

    use redshift_core::id::new_id;
    use redshift_os::group::{Signal, tell};
    use redshift_protocol::reach::{NAME, connect_to};

    use super::*;
    use crate::leftovers::is_program;

    /// Below `/tmp`, where a path can be short.
    fn folder(name: &str) -> PathBuf {
        let folder = Path::new("/tmp").join(format!("redshift-{}", &new_id()[..8]));
        folder.join(name)
    }

    fn mode(path: &Path) -> u32 {
        path.symlink_metadata().unwrap().mode() & 0o777
    }

    #[test]
    fn what_a_program_was_started_as_cannot_be_hidden() {
        let shell = |first: &str, second: &str| {
            Command::new("/bin/sh")
                .arg0("")
                .args(["-c", "read x", first, second])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap()
        };
        let as_far = if cfg!(debug_assertions) {
            Role::Far
        } else {
            Role::Window
        };
        for (first, second, is) in [
            (RELAY_ARGUMENT, "", None),
            ("", RELAY_ARGUMENT, None),
            ("a", "b", Some(Role::Window)),
            ("a", "--as-far", Some(as_far)),
            (HOST_ARGUMENT, "--as-far", None),
            (COMMAND_ARGUMENT, "--as-far", Some(Role::Command)),
            (COMMAND_ARGUMENT, RELAY_ARGUMENT, None),
            (KEEP_ARGUMENT, "", None),
            (CONNECT_ARGUMENT, "", Some(Role::Far)),
            (COMMAND_ARGUMENT, CONNECT_ARGUMENT, Some(Role::Far)),
            (CONNECT_ARGUMENT, RELAY_ARGUMENT, None),
            (COMMAND_ARGUMENT, KEEP_ARGUMENT, None),
        ] {
            let mut child = shell(first, second);
            let pid = i32::try_from(child.id()).unwrap();
            assert_eq!(role(pid), is, "{first:?} {second:?}");
            child.kill().unwrap();
            child.wait().unwrap();
        }
    }

    #[test]
    fn only_the_user_reaches_the_socket() {
        let data = folder("data");
        // One that was left there.
        std::fs::create_dir_all(data.parent().unwrap()).unwrap();
        for _ in 0..2 {
            let (door, _listener) = Door::open(&data).unwrap();
            assert_eq!(door.path, data.join(NAME));
            assert_eq!((mode(&data), mode(&door.path)), (0o700, 0o600));
            assert!(connect_to(&data).is_ok());
            std::mem::forget(door);
        }
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn a_long_path_or_an_open_folder_is_not_used() {
        let (long, open) = (folder(&"long".repeat(40)), folder("open"));
        std::fs::create_dir_all(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        for data in [long, open] {
            let (door, listener) = Door::open(&data).unwrap();
            let apart = places(&data)[1].clone();
            assert_eq!(door.path, apart);
            assert_eq!(mode(apart.parent().unwrap()), 0o700);
            let reached = connect_to(&data).unwrap();
            assert!(reached.host.is_running());
            let (guest, _) = listener.accept().unwrap();
            let token = Token::of(&guest).unwrap();
            assert!(is_own(&guest, token) && reached.trusts()(&reached.stream));
            drop(door);
            assert!(!apart.parent().unwrap().exists());
            let _ = std::fs::remove_dir_all(data.parent().unwrap());
        }
    }

    #[test]
    fn another_process_is_refused() {
        let data = folder("data");
        let (door, listener) = Door::open(&data).unwrap();
        let mut other = std::process::Command::new("/usr/bin/nc")
            .arg("-U")
            .arg(&door.path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let (guest, _) = listener.accept().unwrap();
        assert!(!is_own(&guest, Token::of(&guest).unwrap()));
        let _ = other.kill();
        let _ = other.wait();
        drop(door);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn the_data_has_one_host() {
        let data = folder("data");
        let held = Lock::take(&data).unwrap();
        assert!(held.is_some());
        assert_eq!((mode(&data), mode(&data.join(LOCK))), (0o700, 0o600));
        // What it starts does not hold it on.
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap();
        assert!(Lock::take_within(&data, Duration::ZERO).unwrap().is_none());
        drop(held);
        assert!(Lock::take_within(&data, LOCK_POLL).unwrap().is_some());
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    /// Runs its arguments in a session of its own, whose parents have ended, and names the process.
    const DETACHED: &str = "use POSIX; $| = 1; fork and exit; setsid; fork and exit; \
        print \"$$\\n\"; exec @ARGV";

    #[test]
    #[ignore = "a process for other tests, which waits to be ended"]
    fn waits() {
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn a_mark_stays_when_a_session_and_the_parents_do_not() {
        let (own, other) = (Path::new("/a/data"), Path::new("/b/data"));
        let (name, value) = mark(own);
        // This program, as the system does not tell the environment of its own ones.
        let program = std::env::current_exe().unwrap().canonicalize().unwrap();
        let started = Command::new("/usr/bin/perl")
            .args(["-e", DETACHED])
            .arg(&program)
            .args(["--ignored", "--exact", "admit::tests::waits"])
            .env(name, value)
            .stdout(Stdio::piped())
            .spawn();
        let mut child = started.unwrap();
        let mut line = String::new();
        let mut output = std::io::BufReader::new(child.stdout.take().unwrap());
        std::io::BufRead::read_line(&mut output, &mut line).unwrap();
        child.wait().unwrap();
        let pid: i32 = line.trim().parse().unwrap();
        let start = Instant::now();
        while !is_program(pid, &program) {
            assert!(start.elapsed() < Duration::from_secs(10), "it runs");
            std::thread::sleep(LOCK_POLL);
        }
        let found = (
            is_from(pid, std::process::id()),
            is_marked(pid, own),
            is_marked(pid, other),
        );
        assert!(tell(pid, Signal::Kill));
        assert_eq!(found, (false, Some(true), Some(false)));
    }

    #[test]
    fn what_the_host_starts_is_from_it() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let (own, below) = (std::process::id(), child.id().cast_signed());
        assert!(is_from(below, own));
        assert!(!is_from(own.cast_signed(), own));
        assert!(!is_from(own.cast_signed(), child.id()));
        let _ = child.kill();
        let _ = child.wait();
    }
}
