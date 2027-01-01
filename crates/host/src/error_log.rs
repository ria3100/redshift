// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The file that an agent, or the command that sets a worktree up, writes its error output to. It
//! writes there itself, so it never waits for Redshift and goes on without it. Only the end is read,
//! so what is old is given up while it writes.

use std::fs::{File, OpenOptions};
use std::io::Result;
use std::path::Path;
use std::process::Stdio;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use redshift_core::writing;
use redshift_os::files::{end_of, free_start, on_disk, rewrite};

use crate::process::tail_of;

struct Limits {
    /// Bytes on the disk after which the old ones go.
    most: u64,
    /// Bytes that stay then.
    kept: u64,
    /// Between looks at how many there are.
    pause: Duration,
}

const LIMITS: Limits = Limits {
    most: 4 << 20,
    kept: 1 << 20,
    pause: Duration::from_secs(2),
};

pub(crate) struct ErrorLog {
    file: File,
    limits: Limits,
    /// Dropped to end `trimmer`.
    writes: Option<Sender<()>>,
    trimmer: Option<JoinHandle<()>>,
}

impl ErrorLog {
    /// Begins the file anew.
    pub(crate) fn create(path: &Path) -> Result<Self> {
        Self::with(path, LIMITS)
    }

    fn with(path: &Path, limits: Limits) -> Result<Self> {
        // What is written later goes to the end wherever that is by then.
        let mut options = OpenOptions::new();
        options.read(true).append(true).create(true);
        let file = writing::write(|| {
            let file = options.open(path)?;
            file.set_len(0).map(|()| file)
        })?;
        let same = file.try_clone()?;
        let (writes, ended) = channel::<()>();
        let Limits { most, kept, pause } = limits;
        let trimmer = std::thread::Builder::new()
            .name("error-log".into())
            .spawn(move || {
                while ended.recv_timeout(pause) == Err(RecvTimeoutError::Timeout) {
                    let _ = trim(&same, most, kept);
                }
            })?;
        Ok(Self {
            file,
            limits,
            writes: Some(writes),
            trimmer: Some(trimmer),
        })
    }

    pub(crate) fn output(&self) -> Result<Stdio> {
        self.file.try_clone().map(Stdio::from)
    }

    /// The end of what was written, once nothing more is.
    pub(crate) fn finish(mut self) -> String {
        self.stop();
        let Ok(end) = end_of(&self.file, self.limits.kept) else {
            return String::new();
        };
        // The part that was given up still counts to its length.
        if self
            .file
            .metadata()
            .is_ok_and(|file| file.len() > self.limits.most)
        {
            let _ = writing::write(|| rewrite(&self.file, &end));
        }
        tail_of(&end)
    }

    fn stop(&mut self) {
        drop(self.writes.take());
        if let Some(trimmer) = self.trimmer.take() {
            let _ = trimmer.join();
        }
    }
}

impl Drop for ErrorLog {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Gives up all but the last `kept` bytes if more than `most` are on the disk.
fn trim(file: &File, most: u64, kept: u64) -> Result<()> {
    if on_disk(file)? <= most {
        return Ok(());
    }
    let length = file.metadata()?.len();
    // Not every kind of disk can do that; there, all goes.
    writing::write(|| free_start(file, length.saturating_sub(kept)).or_else(|_| file.set_len(0)))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::Instant;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let name = format!("redshift-error-log-{}", redshift_core::id::new_id());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn small() -> Limits {
        Limits {
            most: 1 << 20,
            kept: 1 << 16,
            pause: Duration::from_millis(5),
        }
    }

    fn run(log: &ErrorLog, script: &str) -> std::process::Child {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]).stderr(log.output().unwrap());
        command.spawn().unwrap()
    }

    #[test]
    fn what_is_old_goes_while_the_program_writes_and_the_end_stays_whole() {
        let folder = Folder::new();
        let path = folder.0.join("log");
        let log = ErrorLog::with(&path, small()).unwrap();
        let script =
            "/usr/bin/seq -f %.0f 1000000 1 2000000 >&2; echo done; read -r _; echo last >&2";
        let mut command = Command::new("/bin/sh");
        let mut child = command
            .args(["-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(log.output().unwrap())
            .spawn()
            .unwrap();
        let written = 8 * 1_000_001;
        let began = Instant::now();
        let on_disk = || on_disk(&File::open(&path).unwrap()).unwrap();
        while path.metadata().unwrap().len() < written || on_disk() > small().most {
            assert!(began.elapsed().as_secs() < 60, "{} bytes", on_disk());
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success(), "it writes on");
        let end = log.finish();
        assert!(end.ends_with("1999999\n2000000\nlast"), "{end}");
        assert!(
            end.lines()
                .skip(1)
                .all(|line| line.len() == 7 || line == "last")
        );
        assert_eq!(path.metadata().unwrap().len(), small().kept);
    }

    #[test]
    fn what_a_program_leaves_behind_writes_on_and_the_end_is_whole() {
        let folder = Folder::new();
        let (path, goes) = (folder.0.join("log"), folder.0.join("goes"));
        std::fs::write(&goes, "").unwrap();
        let limits = Limits {
            most: 1 << 14,
            kept: 1 << 12,
            ..small()
        };
        let log = ErrorLog::with(&path, limits).unwrap();
        // It ends by itself once the folder is gone.
        let script = format!(
            "while [ -e '{}' ]; do echo 1234567 >&2; done &",
            goes.display()
        );
        assert!(run(&log, &script).wait().unwrap().success());
        let length = || path.metadata().unwrap().len();
        let waits_for = |is: &dyn Fn() -> bool| {
            let began = Instant::now();
            while !is() {
                assert!(began.elapsed().as_secs() < 60, "{} bytes", length());
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        waits_for(&|| length() > 1 << 16);
        let end = log.finish();
        assert_ne!(end, "");
        assert!(end.lines().skip(1).all(|line| line == "1234567"), "{end}");
        let after = length();
        waits_for(&|| length() > after);
    }

    #[test]
    fn a_short_one_stays_as_it_is_and_is_begun_anew() {
        let folder = Folder::new();
        let path = folder.0.join("log");
        for text in ["one", "other"] {
            let log = ErrorLog::create(&path).unwrap();
            run(&log, &format!("echo {text} >&2")).wait().unwrap();
            assert_eq!(log.finish(), text);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{text}\n"));
        }
        assert_eq!(ErrorLog::create(&path).unwrap().finish(), "");
    }

    #[test]
    fn who_ends_does_not_wait_for_the_next_look() {
        let folder = Folder::new();
        let began = Instant::now();
        let limits = Limits {
            pause: Duration::from_secs(600),
            ..LIMITS
        };
        drop(ErrorLog::with(&folder.0.join("log"), limits).unwrap());
        assert!(began.elapsed().as_secs() < 60);
    }
}
