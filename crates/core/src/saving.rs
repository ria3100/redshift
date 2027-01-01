// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is to be saved, in the order it was asked for, and the one thread that does it. The order
//! counts across files: after a crash the disk has what came up to some point, and nothing later.
//! Only a file that cannot be written is passed over in the end.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use redshift_os::files::{Opening as _, make_folders};
use redshift_os::sha256;

use crate::{log, writing};

/// Between the attempts to write a file. After the last of them, what comes later goes first.
const PAUSES: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];
/// Between the attempts for a file that was passed over.
const LATER: [Duration; 4] = [
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(16),
    Duration::from_secs(30),
];

/// Hears once whether something was saved, on any thread.
pub type Told = Box<dyn FnOnce(io::Result<()>) + Send>;

/// What becomes of something that cannot be saved at the first attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failing {
    /// It is dropped, and that is told: who asked takes back what it did, and saves that.
    Drop,
    /// That is told at once, and it is tried again.
    Tell,
    /// It is tried again, and only told once it is passed over.
    Wait,
}

/// Hears on the thread that saves when a file begins or ceases to be passed over. The line goes on with
/// [`Line::go_on`].
pub type Heard = Box<dyn Fn(Option<Trouble>) + Send>;

/// Why something is not saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    DiskFull,
    Other,
}

/// One change of what is on the disk.
#[derive(Debug, Clone)]
pub(crate) enum Change {
    /// All that the file has.
    Write { path: PathBuf, bytes: Arc<[u8]> },
    /// Unless the file has more than `most` bytes.
    Append {
        path: PathBuf,
        line: Arc<[u8]>,
        most: u64,
    },
    Remove {
        files: Vec<PathBuf>,
        folders: Vec<PathBuf>,
    },
    /// Removes all else in the folder.
    KeepFiles {
        folder: PathBuf,
        used: HashSet<PathBuf>,
    },
    /// Removes all whose name begins with another ID.
    KeepIds {
        folder: PathBuf,
        used: HashSet<String>,
    },
}

impl Change {
    fn make(&self) -> io::Result<()> {
        writing::write(|| self.write())
    }

    fn write(&self) -> io::Result<()> {
        match self {
            Self::Write { path, bytes } => write(path, bytes),
            Self::Append { path, line, most } => append(path, line, *most),
            Self::Remove { files, folders } => {
                files.iter().try_for_each(|path| remove_file(path))?;
                folders.iter().try_for_each(|path| remove_folder(path))
            }
            Self::KeepFiles { folder, .. } | Self::KeepIds { folder, .. } => {
                clear(folder, |path| self.removes(path))
            }
        }
    }

    /// The same, and a failure is noted.
    pub(crate) fn make_or_note(&self) -> io::Result<()> {
        self.make().inspect_err(|error| {
            let (what, fault) = (self.what(), error.into());
            let words = format_args!("could not save: {error}");
            log::tell(log::Entry::SaveFailed { what, fault }, words);
        })
    }

    /// For the log, which has no names of files.
    fn what(&self) -> &'static str {
        const FILES: [&str; 6] = [
            "workspace",
            "agents",
            "operations",
            "settings",
            "offers",
            "schedules",
        ];
        let (Self::Write { path, .. } | Self::Append { path, .. }) = self else {
            return "removal";
        };
        let is = |name: &&'static str| path.file_stem() == Some(name.as_ref());
        if let Some(name) = FILES.iter().copied().find(is) {
            return name;
        }
        match path.extension().and_then(|kind| kind.to_str()) {
            Some("json") => "conversation",
            Some("details") => "details",
            Some("rewind") => "rewind",
            Some("draft") => "draft",
            _ => "other",
        }
    }

    fn writes(&self, file: &Path) -> bool {
        matches!(self, Self::Write { path, .. } if path == file)
    }

    fn removes(&self, file: &Path) -> bool {
        match self {
            Self::Remove { files, folders } => {
                files.iter().any(|path| path == file)
                    || folders.iter().any(|folder| file.starts_with(folder))
            }
            Self::KeepFiles { folder, used } => file.starts_with(folder) && !used.contains(file),
            Self::KeepIds { folder, used } => file.strip_prefix(folder).is_ok_and(|file| {
                let name = file.iter().next().and_then(|name| name.to_str());
                let id = name.and_then(|name| name.split('.').next());
                id.is_none_or(|id| !used.contains(id))
            }),
            Self::Write { .. } | Self::Append { .. } => false,
        }
    }

    fn touches(&self, file: &Path) -> bool {
        let adds = matches!(self, Self::Append { path, .. } if path == file);
        adds || self.writes(file) || self.removes(file)
    }
}

/// Writes a new file that only the user can read and renames it, so a crash keeps the old contents.
///
/// # Errors
///
/// It cannot be written, or the folder cannot be made.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        make_folders(folder)?;
    }
    let temporary = path.with_extension("tmp");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .private()
        .open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&temporary, path)
}

fn append(path: &Path, line: &[u8], most: u64) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        make_folders(folder)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .private()
        .open(path)?;
    if file.metadata()?.len() > most {
        return Ok(());
    }
    file.write_all(line)
}

fn clear(folder: &Path, goes: impl Fn(&Path) -> bool) -> io::Result<()> {
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let path = entry?.path();
        if !goes(&path) {
            continue;
        }
        if path.is_dir() {
            remove_folder(&path)?;
        } else {
            remove_file(&path)?;
        }
    }
    Ok(())
}

/// Also if it is gone already.
fn remove_file(path: &Path) -> io::Result<()> {
    or_gone(std::fs::remove_file(path))
}

pub(crate) fn remove_folder(path: &Path) -> io::Result<()> {
    or_gone(std::fs::remove_dir_all(path))
}

fn or_gone(removed: io::Result<()>) -> io::Result<()> {
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Who waits for several files hears once.
struct Waiter {
    left: usize,
    failing: Failing,
    told: Option<Told>,
}

type Waiters = Vec<Arc<Mutex<Waiter>>>;

fn tell(waiters: Waiters, result: &io::Result<()>) {
    for waiter in waiters {
        let told = {
            let mut waiter = lock(&waiter);
            waiter.left = waiter.left.saturating_sub(1);
            if result.is_err() || waiter.left == 0 {
                waiter.told.take()
            } else {
                None
            }
        };
        if let Some(told) = told {
            told(copy(result));
        }
    }
}

fn copy(result: &io::Result<()>) -> io::Result<()> {
    match result {
        Ok(()) => Ok(()),
        Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
    }
}

struct Job {
    change: Change,
    /// Files without which it is not to be made: if they cannot be written, it waits for them.
    after: Vec<PathBuf>,
    waiters: Waiters,
    /// Who waits takes it back if it fails, so it is not tried again.
    once: bool,
}

/// What was passed over, to be made later.
struct Aside {
    change: Change,
    after: Vec<PathBuf>,
    trouble: Trouble,
}

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each says something else about the thread"
)]
struct State {
    waiting: VecDeque<Job>,
    /// Being made, or to be tried again.
    current: Option<Job>,
    aside: Vec<Aside>,
    /// How often those were tried, and when they are again.
    later: Option<(usize, Instant)>,
    /// The hash of what a file has once all is made.
    last: HashMap<PathBuf, String>,
    /// It is not known yet what is passed over.
    holds: bool,
    /// All is to be made now, and the thread ends.
    ends: bool,
    /// So were those that were passed over.
    tried_last: bool,
    has_ended: bool,
}

/// What is found of a file before it is on the disk.
pub(crate) enum Pending {
    Bytes(Arc<[u8]>),
    Removed,
}

fn found_in(change: &Change, file: &Path) -> Option<Pending> {
    match change {
        Change::Write { path, bytes } if path == file => Some(Pending::Bytes(bytes.clone())),
        change if change.removes(file) => Some(Pending::Removed),
        _ => None,
    }
}

impl State {
    fn jobs(&self) -> impl Iterator<Item = &Job> {
        self.waiting.iter().rev().chain(&self.current)
    }

    /// Why something that comes after `files` has to wait.
    fn hindrance(&self, files: &[PathBuf]) -> Option<Trouble> {
        let mut aside = self.aside.iter();
        let first = aside.find(|aside| files.iter().any(|file| aside.change.touches(file)))?;
        Some(first.trouble)
    }

    fn put_aside(&mut self, aside: Aside) {
        if let Change::Write { path, .. } = &aside.change {
            self.aside.retain(|other| !other.change.writes(path));
            // The same is not taken for written if it comes again.
            if !self.waiting.iter().any(|job| job.change.writes(path)) {
                self.last.remove(path);
            }
        }
        self.aside.push(aside);
        if self.later.is_none() {
            self.later = Some((0, Instant::now() + LATER[0]));
        }
    }

    fn settle(&mut self) {
        if self.aside.is_empty() {
            self.later = None;
        }
    }

    fn trouble(&self) -> Option<Trouble> {
        let mut all = self.aside.iter().map(|aside| aside.trouble);
        let first = all.next()?;
        Some(all.fold(first, |one, other| {
            if other == Trouble::DiskFull {
                other
            } else {
                one
            }
        }))
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct Line(Arc<Shared>);

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Line").finish_non_exhaustive()
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        lock(&self.0.state).ends = true;
        self.0.changed.notify_all();
    }
}

impl Line {
    pub(crate) fn begin(heard: Heard) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        let its = shared.clone();
        std::thread::Builder::new()
            .name("saving".into())
            .spawn(move || run(&its, &*heard))?;
        Ok(Self(shared))
    }

    /// Has `change` made after all others, and never while one of the files `after` cannot be
    /// written. Fails only once the line has ended.
    pub(crate) fn put(&self, change: Change, after: Vec<PathBuf>) -> io::Result<()> {
        let mut state = lock(&self.0.state);
        if state.has_ended {
            drop(state);
            return change.make_or_note();
        }
        if let Change::Write { path, bytes } = &change {
            let hash = sha256(bytes);
            if state.last.get(path) == Some(&hash) {
                return Ok(());
            }
            state.last.insert(path.clone(), hash);
        } else {
            state.last.retain(|path, _| !change.touches(path));
        }
        // Only the last one: to go before or after others would change the order.
        let last = state.waiting.back_mut().filter(|last| match &change {
            Change::Write { path, .. } => last.change.writes(path),
            _ => false,
        });
        if let Some(last) = last {
            last.change = change;
            last.after = after;
        } else {
            state.waiting.push_back(Job {
                change,
                after,
                waiters: Vec::new(),
                once: false,
            });
        }
        drop(state);
        self.0.changed.notify_all();
        Ok(())
    }

    /// Tells once all that was asked for with `files` is on the disk, or the first of it failed.
    pub(crate) fn once_saved(&self, files: &[PathBuf], failing: Failing, told: Told) {
        let mut state = lock(&self.0.state);
        let waiter = Arc::new(Mutex::new(Waiter {
            left: 0,
            failing,
            told: Some(told),
        }));
        let mut left = 0;
        let mut is_aside = false;
        for file in files {
            let State {
                waiting,
                current,
                aside,
                ..
            } = &mut *state;
            let mut jobs = waiting.iter_mut().rev().chain(current);
            if let Some(job) = jobs.find(|job| job.change.touches(file)) {
                job.waiters.push(waiter.clone());
                job.once |= failing == Failing::Drop;
                left += 1;
            } else {
                is_aside |= aside.iter().any(|aside| aside.change.touches(file));
            }
        }
        // Nobody can take from it before the state is let go of.
        lock(&waiter).left = left;
        drop(state);
        if is_aside {
            let failed = io::Error::other("the file cannot be written");
            tell(vec![waiter], &Err(failed));
        } else if left == 0 {
            tell(vec![waiter], &Ok(()));
        }
    }

    pub(crate) fn pending(&self, file: &Path) -> Option<Pending> {
        let state = lock(&self.0.state);
        let found = state.jobs().find_map(|job| found_in(&job.change, file));
        found.or_else(|| {
            let mut aside = state.aside.iter().rev();
            aside.find_map(|aside| found_in(&aside.change, file))
        })
    }

    /// Waits until nothing is to be made with the file any more. Not for the main thread.
    pub(crate) fn wait_for(&self, file: &Path) {
        let mut state = lock(&self.0.state);
        while !state.has_ended && state.jobs().any(|job| job.change.touches(file)) {
            state = self
                .0
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Whether the file is passed over, as it cannot be written.
    pub(crate) fn is_aside(&self, file: &Path) -> bool {
        let state = lock(&self.0.state);
        state.aside.iter().any(|aside| aside.change.touches(file))
    }

    /// Goes on after files were passed over. Of `file` only what came last is written.
    pub(crate) fn go_on(&self, file: &Path) {
        let mut state = lock(&self.0.state);
        let last = state
            .waiting
            .iter()
            .rposition(|job| job.change.writes(file));
        if let Some(last) = last {
            let mut waiters = Vec::new();
            let mut at = 0;
            state.waiting.retain_mut(|job| {
                at += 1;
                let goes = at <= last && job.change.writes(file);
                if goes {
                    waiters.append(&mut job.waiters);
                }
                !goes
            });
            let mut left = state.waiting.iter_mut().rev();
            if let Some(job) = left.find(|job| job.change.writes(file)) {
                job.waiters.append(&mut waiters);
            }
        }
        state.holds = false;
        drop(state);
        self.0.changed.notify_all();
    }

    /// Waits until all is made. What fails now is tried once more at most.
    pub(crate) fn end(&self) {
        let mut state = lock(&self.0.state);
        state.ends = true;
        self.0.changed.notify_all();
        while !state.has_ended {
            state = self
                .0
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

fn run(shared: &Shared, heard: &dyn Fn(Option<Trouble>)) {
    while let Some(change) = next(shared) {
        match change {
            Next::Change(change) => make(shared, &change, heard),
            Next::Aside => try_aside(shared, heard),
        }
    }
}

enum Next {
    Change(Change),
    Aside,
}

fn next(shared: &Shared) -> Option<Next> {
    let mut state = lock(&shared.state);
    loop {
        if !state.holds || state.ends {
            if let Some(job) = state.waiting.pop_front() {
                if let Some(trouble) = state.hindrance(&job.after) {
                    let Job {
                        change,
                        after,
                        waiters,
                        ..
                    } = job;
                    state.put_aside(Aside {
                        change,
                        after,
                        trouble,
                    });
                    drop(state);
                    shared.changed.notify_all();
                    let failed = io::Error::other("what it comes after cannot be written");
                    tell(waiters, &Err(failed));
                    state = lock(&shared.state);
                    continue;
                }
                let change = job.change.clone();
                state.current = Some(job);
                return Some(Next::Change(change));
            }
            if state.ends && !state.aside.is_empty() && !state.tried_last {
                state.tried_last = true;
                return Some(Next::Aside);
            }
            if state.ends {
                state.has_ended = true;
                shared.changed.notify_all();
                return None;
            }
        }
        let until = state.later.map(|(_, at)| at).filter(|_| !state.holds);
        let now = Instant::now();
        if until.is_some_and(|until| until <= now) {
            return Some(Next::Aside);
        }
        let patience = until.map_or(Duration::MAX, |until| until.saturating_duration_since(now));
        state = pause(shared, state, patience.max(Duration::from_millis(1)));
    }
}

fn pause<'a>(
    shared: &'a Shared,
    state: MutexGuard<'a, State>,
    patience: Duration,
) -> MutexGuard<'a, State> {
    if patience == Duration::MAX {
        let state = shared.changed.wait(state);
        return state.unwrap_or_else(PoisonError::into_inner);
    }
    let waited = shared.changed.wait_timeout(state, patience);
    waited.unwrap_or_else(PoisonError::into_inner).0
}

/// Makes the current change, and tries again for a while if that fails.
fn make(shared: &Shared, change: &Change, heard: &dyn Fn(Option<Trouble>)) {
    let mut pauses = PAUSES.iter();
    let mut last_try = false;
    loop {
        let result = change.make_or_note();
        let mut state = lock(&shared.state);
        let Some(job) = &mut state.current else {
            return;
        };
        let waiters = std::mem::take(&mut job.waiters);
        let once = job.once;
        let error = match &result {
            Ok(()) => {
                state.current = None;
                let before = state.aside.len();
                state.aside.retain(|aside| match &aside.change {
                    Change::Write { path, .. } => !change.touches(path),
                    _ => true,
                });
                let is_better = state.aside.len() < before;
                state.settle();
                let now = state.trouble();
                drop(state);
                shared.changed.notify_all();
                tell(waiters, &result);
                if is_better {
                    heard(now);
                }
                return;
            }
            Err(error) => error,
        };
        let trouble = if matches!(
            error.kind(),
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded
        ) {
            Trouble::DiskFull
        } else {
            Trouble::Other
        };
        let Change::Write { path, .. } = change else {
            state.current = None;
            drop(state);
            shared.changed.notify_all();
            return tell(waiters, &result);
        };
        let is_aside = state.aside.iter().any(|aside| aside.change.writes(path));
        let patience = pauses.next().filter(|_| !once && !is_aside && !last_try);
        if let Some(patience) = patience {
            let (patient, waiters): (Waiters, Waiters) = waiters
                .into_iter()
                .partition(|waiter| lock(waiter).failing == Failing::Wait);
            if let Some(job) = &mut state.current {
                job.waiters = patient;
            }
            drop(state);
            tell(waiters, &result);
            last_try = wait(shared, *patience);
            continue;
        }
        let after = state.current.take().map_or_else(Vec::new, |job| job.after);
        if once {
            state.last.remove(path);
            drop(state);
            shared.changed.notify_all();
            return tell(waiters, &result);
        }
        state.put_aside(Aside {
            change: change.clone(),
            after,
            trouble,
        });
        state.holds = !is_aside;
        let now = state.trouble();
        drop(state);
        shared.changed.notify_all();
        tell(waiters, &result);
        if !is_aside {
            heard(now);
        }
        return;
    }
}

/// Returns whether all is to end.
fn wait(shared: &Shared, patience: Duration) -> bool {
    let until = Instant::now() + patience;
    let mut state = lock(&shared.state);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if state.ends || left.is_zero() {
            return state.ends;
        }
        state = pause(shared, state, left);
    }
}

/// Tries each once, and first what others wait for.
fn try_aside(shared: &Shared, heard: &dyn Fn(Option<Trouble>)) {
    let mut state = lock(&shared.state);
    let mut open = std::mem::take(&mut state.aside);
    let before = open.len();
    let mut left: Vec<Aside> = Vec::new();
    let waits = |aside: &Aside, others: &[Aside]| {
        let touched = |file: &PathBuf| others.iter().any(|other| other.change.touches(file));
        aside.after.iter().any(touched)
    };
    while let Some(next) = (open.iter()).position(|it| !waits(it, &open) && !waits(it, &left)) {
        let aside = open.remove(next);
        // It is found while it is made.
        state.current = Some(Job {
            change: aside.change.clone(),
            after: Vec::new(),
            waiters: Vec::new(),
            once: false,
        });
        drop(state);
        let is_made = aside.change.make().is_ok();
        state = lock(&shared.state);
        state.current = None;
        if !is_made {
            left.push(aside);
        }
    }
    left.append(&mut open);
    let any = left.len() < before;
    state.aside = left;
    if let Some((tries, _)) = state.later {
        let tries = tries + 1;
        let pause = LATER[tries.min(LATER.len() - 1)];
        state.later = Some((tries, Instant::now() + pause));
    }
    state.settle();
    let now = state.trouble();
    drop(state);
    shared.changed.notify_all();
    if any {
        heard(now);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use super::*;
    use crate::id::new_id;

    struct Trial {
        line: Line,
        root: PathBuf,
        heard: Receiver<Option<Trouble>>,
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            self.line.end();
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn trial() -> Trial {
        let root = std::env::temp_dir().join(format!("redshift-saving-{}", new_id()));
        make_folders(&root).unwrap();
        let (tell, heard) = channel();
        let line = Line::begin(Box::new(move |trouble| {
            let _ = tell.send(trouble);
        }))
        .unwrap();
        Trial { line, root, heard }
    }

    impl Trial {
        fn at(&self, name: &str) -> PathBuf {
            self.root.join(name)
        }

        fn put(&self, name: &str, text: &str) {
            let (path, bytes) = (self.at(name), text.as_bytes().into());
            self.line
                .put(Change::Write { path, bytes }, Vec::new())
                .unwrap();
        }

        fn wait(&self, names: &[&str], failing: Failing) -> Receiver<io::Result<()>> {
            let (tell, told) = channel();
            let files: Vec<_> = names.iter().map(|name| self.at(name)).collect();
            let told_once = Box::new(move |result| tell.send(result).unwrap());
            self.line.once_saved(&files, failing, told_once);
            told
        }

        fn read(&self, name: &str) -> Option<String> {
            std::fs::read_to_string(self.at(name)).ok()
        }

        /// Nothing is made until the line goes on.
        fn hold(&self) {
            lock(&self.line.0.state).holds = true;
        }

        fn waiting(&self) -> usize {
            lock(&self.line.0.state).waiting.len()
        }

        /// Nothing can be written there.
        fn block(&self, name: &str) {
            std::fs::create_dir_all(self.at(name).join("x")).unwrap();
        }
    }

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn only_what_comes_right_after_takes_the_place_of_the_same_file() {
        let trial = trial();
        trial.hold();
        trial.put("a", "1");
        let first = trial.wait(&["a"], Failing::Tell);
        trial.put("a", "2");
        assert_eq!(trial.waiting(), 1);
        trial.put("b", "1");
        trial.put("a", "3");
        assert_eq!(trial.waiting(), 3, "the order of files counts");
        let both = trial.wait(&["a", "b"], Failing::Tell);
        assert!(first.try_recv().is_err(), "it waits");
        trial.line.go_on(&trial.at("none"));
        first.recv_timeout(LONG).unwrap().unwrap();
        both.recv_timeout(LONG).unwrap().unwrap();
        assert!(both.try_recv().is_err(), "once");
        assert_eq!(trial.read("a").as_deref(), Some("3"));
        assert_eq!(trial.read("b").as_deref(), Some("1"));
    }

    #[test]
    fn the_same_is_not_written_again() {
        let trial = trial();
        trial.put("a", "1");
        trial
            .wait(&["a"], Failing::Tell)
            .recv_timeout(LONG)
            .unwrap()
            .unwrap();
        std::fs::write(trial.at("a"), "other").unwrap();
        trial.put("a", "1");
        let told = trial.wait(&["a"], Failing::Tell);
        told.recv_timeout(LONG).unwrap().unwrap();
        assert_eq!(trial.read("a").as_deref(), Some("other"));
        let (files, folders) = (vec![trial.at("a")], Vec::new());
        trial
            .line
            .put(Change::Remove { files, folders }, Vec::new())
            .unwrap();
        trial.put("a", "1");
        trial.line.end();
        assert_eq!(trial.read("a").as_deref(), Some("1"), "it was removed");
    }

    #[test]
    fn what_waits_can_be_read_and_does_not_come_back_once_removed() {
        let trial = trial();
        trial.hold();
        trial.put("s/a", "1");
        let read = |name: &str| match trial.line.pending(&trial.at(name)) {
            Some(Pending::Bytes(bytes)) => String::from_utf8(bytes.to_vec()).unwrap(),
            Some(Pending::Removed) => "removed".into(),
            None => "on the disk".into(),
        };
        assert_eq!(read("s/a"), "1");
        assert_eq!(read("s/b"), "on the disk");
        let (files, folders) = (Vec::new(), vec![trial.at("s")]);
        trial
            .line
            .put(Change::Remove { files, folders }, Vec::new())
            .unwrap();
        assert_eq!(read("s/a"), "removed");
        trial.line.end();
        assert_eq!(trial.read("s/a"), None);
        assert_eq!(read("s/a"), "on the disk");
    }

    #[test]
    fn a_line_is_added_and_others_are_removed_in_their_turn() {
        let trial = trial();
        let add = |line: &str| {
            let (path, line) = (trial.at("log"), line.as_bytes().into());
            let most = 3;
            trial
                .line
                .put(Change::Append { path, line, most }, Vec::new())
                .unwrap();
        };
        add("one\n");
        add("two\n");
        trial.put("s/a.json", "1");
        trial.put("s/b.json", "1");
        let (folder, used) = (trial.at("s"), HashSet::from(["b".to_owned()]));
        trial
            .line
            .put(Change::KeepIds { folder, used }, Vec::new())
            .unwrap();
        trial.line.wait_for(&trial.at("log"));
        trial.line.end();
        assert_eq!(trial.read("log").as_deref(), Some("one\n"), "it was full");
        assert_eq!(
            (trial.read("s/a.json"), trial.read("s/b.json")),
            (None, Some("1".into()))
        );
        trial.put("late", "1");
        assert_eq!(
            trial.read("late").as_deref(),
            Some("1"),
            "at once after the end"
        );
    }

    #[test]
    fn a_file_that_cannot_be_written_holds_up_the_others_only_for_a_while() {
        let trial = trial();
        trial.block("a");
        trial.put("a", "1");
        let told = trial.wait(&["a"], Failing::Tell);
        let patient = trial.wait(&["a"], Failing::Wait);
        trial.put("b", "1");
        assert!(
            told.recv_timeout(LONG).unwrap().is_err(),
            "at the first failure"
        );
        assert_eq!(trial.read("b"), None, "it comes after");
        assert_eq!(
            trial.heard.recv_timeout(LONG).unwrap(),
            Some(Trouble::Other)
        );
        assert!(trial.line.is_aside(&trial.at("a")));
        assert!(patient.recv_timeout(LONG).unwrap().is_err());
        assert_eq!(trial.read("b"), None, "it is not known yet what is missing");
        trial.put("c", "1");
        trial.put("b", "2");
        trial.line.go_on(&trial.at("b"));
        trial
            .wait(&["b"], Failing::Tell)
            .recv_timeout(LONG)
            .unwrap()
            .unwrap();
        assert_eq!(trial.read("b").as_deref(), Some("2"));
        assert!(
            trial
                .wait(&["a"], Failing::Tell)
                .recv_timeout(LONG)
                .unwrap()
                .is_err()
        );
        std::fs::remove_dir_all(trial.at("a")).unwrap();
        assert_eq!(trial.heard.recv_timeout(LONG).unwrap(), None);
        assert_eq!(trial.read("a").as_deref(), Some("1"), "by itself");
    }

    #[test]
    fn what_comes_after_a_file_waits_for_it() {
        let trial = trial();
        trial.block("talk");
        trial.put("draft", "text");
        trial.put("talk", "text");
        let (files, folders) = (vec![trial.at("draft")], Vec::new());
        let removal = Change::Remove { files, folders };
        trial.line.put(removal, vec![trial.at("talk")]).unwrap();
        let told = trial.wait(&["talk", "draft"], Failing::Tell);
        assert!(told.recv_timeout(LONG).unwrap().is_err());
        assert!(trial.heard.recv_timeout(LONG).unwrap().is_some());
        trial.line.go_on(&trial.at("none"));
        // It is tried again later than what waits for it.
        trial.put("talk", "more text");
        trial.put("other", "1");
        trial
            .wait(&["other"], Failing::Tell)
            .recv_timeout(LONG)
            .unwrap()
            .unwrap();
        assert_eq!(
            trial.read("draft").as_deref(),
            Some("text"),
            "in one of both"
        );
        assert!(trial.line.is_aside(&trial.at("draft")));
        let found = trial.line.pending(&trial.at("draft"));
        assert!(matches!(found, Some(Pending::Removed)));
        std::thread::sleep(LATER[0] + LATER[0] / 4);
        assert_eq!(trial.read("draft").as_deref(), Some("text"), "tried again");
        std::fs::remove_dir_all(trial.at("talk")).unwrap();
        assert_eq!(trial.heard.recv_timeout(LONG).unwrap(), None);
        assert_eq!(trial.read("talk").as_deref(), Some("more text"));
        assert_eq!(trial.read("draft"), None);
    }

    #[test]
    fn what_is_taken_back_is_not_written_later() {
        let trial = trial();
        trial.block("a");
        trial.hold();
        trial.put("a", "1");
        let told = trial.wait(&["a"], Failing::Drop);
        trial.line.go_on(&trial.at("none"));
        assert!(told.recv_timeout(LONG).unwrap().is_err());
        std::fs::remove_dir_all(trial.at("a")).unwrap();
        trial.put("b", "1");
        trial
            .wait(&["b"], Failing::Tell)
            .recv_timeout(LONG)
            .unwrap()
            .unwrap();
        assert!(!trial.line.is_aside(&trial.at("a")));
        trial.put("a", "1");
        trial.line.end();
        assert_eq!(trial.read("a").as_deref(), Some("1"), "asked for again");
    }

    #[test]
    fn the_end_waits_for_all_but_not_for_what_cannot_be() {
        let trial = trial();
        trial.block("a");
        trial.put("a", "1");
        for number in 0..50 {
            trial.put(&format!("f{number}"), "1");
        }
        let start = Instant::now();
        trial.line.end();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(trial.read("f49").as_deref(), Some("1"));
    }
}
