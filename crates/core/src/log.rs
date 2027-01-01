// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What Redshift notes of itself, for the user to look at and to give along with a report. It stays
//! on this Mac. Only what [`Entry`] has can be noted: none of its fields takes text or a path, so
//! nothing of a conversation, a command, a project or an error's words gets there.

mod book;
mod entry;
mod known;

use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::time::{Duration, SystemTime};

use book::Book;
pub use entry::{Entry, Exit, Fault, Spot, Tag, Unusable, Version};

/// Entries that wait for the disk. What comes when there are more is only counted.
const MOST_WAITING: usize = 1000;
/// For what is noted last, when the process ends.
const PATIENCE: Duration = Duration::from_secs(1);
const THREAD: &str = "log";

/// Whose files these are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Host,
    App,
}

enum Order {
    Note(SystemTime, Entry),
    /// Tells once all before it is written.
    Settle(Sender<()>),
}

static ORDERS: OnceLock<SyncSender<Order>> = OnceLock::new();
/// How many entries did not get to wait.
static LOST: AtomicU64 = AtomicU64::new(0);

/// Begins to note what this process does, panics too. Until then, [`note`] does nothing.
pub fn open(folder: PathBuf, who: Who) {
    let (orders, received) = sync_channel(MOST_WAITING);
    let began = SystemTime::now();
    let thread = std::thread::Builder::new()
        .name(THREAD.into())
        .spawn(move || {
            let mut book = Book::new(folder, who, std::process::id());
            book.begin(began);
            keep(&mut book, &received);
        });
    if thread.is_ok() && ORDERS.set(orders).is_ok() {
        note_panics();
    }
}

/// Never waits for the disk.
pub fn note(entry: Entry) {
    let Some(orders) = ORDERS.get() else {
        return;
    };
    if orders
        .try_send(Order::Note(SystemTime::now(), entry))
        .is_err()
    {
        LOST.fetch_add(1, Ordering::Relaxed);
    }
}

/// The same with words for a developer, which may have anything in them and are never kept. They go to
/// the standard error output of a debug build, or of a process that has no log, as a command.
pub fn tell(entry: Entry, words: impl Display) {
    if cfg!(debug_assertions) || ORDERS.get().is_none() {
        redshift_os::eprintln!("redshift: {words}");
    }
    note(entry);
}

pub fn could_not(what: &'static str, error: &io::Error) {
    let fault = Some(error.into());
    let words = format_args!("could not {what}: {error}");
    tell(Entry::CouldNot { what, fault }, words);
}

/// For an error that is not of the system. Only its words tell what it was, so it is not kept.
pub fn could_not_for(what: &'static str, why: impl Display) {
    let words = format_args!("could not {what}: {why}");
    tell(Entry::CouldNot { what, fault: None }, words);
}

/// `who` are words for a developer.
pub fn refused(what: &'static str, why: Option<&'static str>, who: impl Display) {
    let words = format_args!("refused {what} to {who}");
    tell(Entry::Refused { what, why }, words);
}

/// What was noted of late.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Past {
    /// By their time, each with who wrote it.
    pub lines: Vec<String>,
    /// How many others there were, which are as no [`Entry`] is written.
    pub left_out: usize,
    /// There are more before these.
    pub is_cut: bool,
}

/// What the app and its hosts noted in `folder` from `at` on. Reads the disk.
pub fn since(folder: &Path, at: SystemTime) -> Past {
    book::since(folder, at)
}

/// Notes what may be the last of this process, and waits a moment until it is on the disk.
pub fn finish(entry: Entry) {
    note(entry);
    settle();
}

/// Waits a moment until all that was noted is on the disk.
pub fn settle() {
    let (told, hears) = channel();
    let orders = ORDERS.get();
    if orders.is_some_and(|orders| orders.try_send(Order::Settle(told)).is_ok()) {
        let _ = hears.recv_timeout(PATIENCE);
    }
}

fn keep(book: &mut Book, orders: &Receiver<Order>) {
    loop {
        // Without repeats there is nothing to wake up for.
        let next = match book.repeats_until() {
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(wait) => orders.recv_timeout(wait),
        };
        book.leave_out(LOST.swap(0, Ordering::Relaxed));
        match next {
            Ok(Order::Note(at, entry)) => book.note(at, entry),
            Ok(Order::Settle(told)) => {
                book.tell_repeats(SystemTime::now());
                let _ = told.send(());
            }
            Err(RecvTimeoutError::Timeout) => book.tell_repeats(SystemTime::now()),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn note_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        before(panic);
        // It cannot wait for itself.
        if std::thread::current().name() != Some(THREAD) {
            finish(Entry::Panicked {
                spot: panic.location().map(Spot::of),
                // Any other text was put together, maybe from what the user wrote.
                said: panic.payload().downcast_ref::<&'static str>().copied(),
            });
        }
    }));
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    const FOLDER: &str = "REDSHIFT_TEST_LOG";

    /// Runs in a process of its own, as the log is one for each.
    #[test]
    #[ignore = "it is run by the test below"]
    fn it_panics() {
        let folder = std::env::var_os(FOLDER).unwrap();
        open(folder.into(), Who::App);
        let of_the_user = String::from("caf\u{e9} of the user");
        could_not("open the door", &io::Error::other(of_the_user.clone()));
        could_not_for("look", &of_the_user);
        refused("the host", Some("it is late"), &of_the_user);
        let threads = [
            std::thread::spawn(|| panic!("only from the code")),
            std::thread::spawn(move || {
                let _ = &of_the_user[..4];
            }),
        ];
        for thread in threads {
            thread.join().unwrap_err();
        }
        finish(Entry::Ended);
        // What comes after that is of no interest.
        std::process::exit(0);
    }

    #[test]
    fn a_panic_and_a_failure_are_noted_without_what_they_were_about() {
        let folder = std::env::temp_dir().join(format!("redshift-log-{}", crate::id::new_id()));
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "log::tests::it_panics", "--ignored"])
            .env(FOLDER, &folder)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        assert!(status.unwrap().success());
        let file = std::fs::read_dir(&folder).unwrap().next().unwrap();
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let has = |words: &str| text.lines().any(|line| line.ends_with(words));
        assert!(has(" said=\"only from the code\""), "{text}");
        assert!(
            text.contains(" panicked at=crates/core/src/log.rs:"),
            "{text}"
        );
        assert_eq!(text.matches(" panicked ").count(), 2, "{text}");
        assert!(!text.contains("caf") && !text.contains("user"), "{text}");
        assert!(has(" could-not what=open-the-door kind=Other"), "{text}");
        assert!(has(" could-not what=look"), "{text}");
        assert!(has(" refused what=the-host why=it-is-late"), "{text}");
        assert!(has(" ended"), "{text}");
    }
}
