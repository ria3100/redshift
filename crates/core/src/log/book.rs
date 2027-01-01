// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The files of the log: one a day for each kind of process, and no more than a certain age and size.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use redshift_os::files::{Opening as _, free_space, make_folders};

use super::entry::{Entry, Version, date, is_cut_off, line, stamp};
use super::known::{known, time_of};
use super::{Past, Who};

const DAY: Duration = Duration::from_hours(24);
/// With today.
const DAYS: u32 = 14;
/// Bytes of all files. Old ones go before it comes to that, as other processes write too.
const MOST: u64 = 4 << 20;
const SPARE: u64 = 256 << 10;
/// Bytes of one file.
const MOST_A_DAY: u64 = 1 << 20;
/// Of these, what the line needs that says so.
const LAST_LINE: u64 = 100;
/// Bytes that are written until the size of all is looked at again.
const LOOK_AFTER: u64 = 64 << 10;
/// Free bytes of the disk below which nothing is written: that room is for what the user has to save.
const LEAST_FREE: u64 = 64 << 20;
/// Until it is tried again after a write failed.
const REST: Duration = Duration::from_secs(60);
/// Bytes of one file that are read to look back.
const MOST_READ: u64 = 256 << 10;
/// How long the same entry is only counted.
const REPEAT: Duration = Duration::from_secs(60);

const ALL: [Who; 2] = [Who::Host, Who::App];

impl Who {
    fn name(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::App => "app",
        }
    }
}

struct Last {
    entry: Entry,
    since: SystemTime,
    again: u64,
}

pub(super) struct Book {
    folder: PathBuf,
    who: Who,
    process: u32,
    /// How much room the disk has.
    free: fn(&Path) -> Option<u64>,
    last: Option<Last>,
    left_out: u64,
    /// Some of these for want of room.
    had_no_room: bool,
    /// Nothing is written until then.
    rests_until: Option<SystemTime>,
    /// The day whose file is full.
    full: Option<String>,
    /// The day of the last look at all files, and what was written since.
    looked: Option<(String, u64)>,
    /// A line may have been cut off.
    is_torn: bool,
}

impl Book {
    pub(super) fn new(folder: PathBuf, who: Who, process: u32) -> Self {
        Self {
            folder,
            who,
            process,
            free: |folder| free_space(folder).ok(),
            last: None,
            left_out: 0,
            had_no_room: false,
            rests_until: None,
            full: None,
            looked: None,
            is_torn: false,
        }
    }

    pub(super) fn begin(&mut self, at: SystemTime) {
        // The app may be the first to need it. Later it is not made again, as the data may have gone.
        let _ = make_folders(&self.folder);
        let is_cut_off = self.newest().is_some_and(|lines| is_cut_off(&lines));
        self.note(
            at,
            Entry::Began {
                version: Version::of(env!("CARGO_PKG_VERSION")),
                system: Version::of(&redshift_os::process::system_version().unwrap_or_default()),
            },
        );
        if is_cut_off {
            self.note(at, Entry::Vanished);
        }
    }

    /// What the last file of this kind of process says.
    fn newest(&self) -> Option<String> {
        let files = files(&self.folder).into_iter();
        let mine = files.filter(|file| file.who == self.who);
        let newest = mine.max_by(|one, other| one.date.cmp(&other.date))?;
        let bytes = std::fs::read(newest.path).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub(super) fn note(&mut self, at: SystemTime, entry: Entry) {
        if let Some(last) = &mut self.last
            && last.entry == entry
            && at.duration_since(last.since).is_ok_and(|age| age < REPEAT)
        {
            last.again += 1;
            return;
        }
        self.tell_repeats(at);
        self.write(at, &entry);
        self.last = Some(Last {
            entry,
            since: at,
            again: 0,
        });
    }

    /// How long until [`Self::tell_repeats`] is due, if there are any.
    pub(super) fn repeats_until(&self) -> Option<Duration> {
        let last = self.last.as_ref().filter(|last| last.again > 0)?;
        let age = last.since.elapsed().unwrap_or_default();
        Some(REPEAT.saturating_sub(age))
    }

    pub(super) fn tell_repeats(&mut self, at: SystemTime) {
        if let Some(last) = self.last.take_if(|last| last.again > 0) {
            self.write(at, &Entry::Again { times: last.again });
        }
    }

    pub(super) fn leave_out(&mut self, entries: u64) {
        self.left_out += entries;
    }

    fn write(&mut self, at: SystemTime, entry: &Entry) {
        let has_room = (self.free)(&self.folder).is_none_or(|free| free >= LEAST_FREE);
        self.had_no_room |= !has_room;
        if !has_room || self.rests(at) {
            self.left_out += 1;
            return;
        }
        let today = date(at);
        self.look_at_all(at, &today);
        if self.full.as_ref() == Some(&today) {
            return;
        }
        let mut text = String::new();
        if self.is_torn {
            text.push('\n');
        }
        if self.left_out > 0 {
            let left_out = Entry::LeftOut {
                entries: self.left_out,
                had_no_room: self.had_no_room,
            };
            text.push_str(&line(at, self.process, &left_out));
        }
        text.push_str(&line(at, self.process, entry));
        if self.append(&today, text, at).is_ok() {
            self.left_out = 0;
            self.had_no_room = false;
            self.is_torn = false;
            self.rests_until = None;
        } else {
            self.left_out += 1;
            self.is_torn = true;
            self.rests_until = Some(at + REST);
        }
    }

    /// Whether a write failed a moment ago. Not if the clock was set back since.
    fn rests(&self, at: SystemTime) -> bool {
        let left = self
            .rests_until
            .and_then(|until| until.duration_since(at).ok());
        left.is_some_and(|left| !left.is_zero() && left <= REST)
    }

    fn append(&mut self, today: &str, mut text: String, at: SystemTime) -> io::Result<()> {
        let mut file = open(&self.path_of(today))?;
        let is = file.metadata()?.len();
        if is + text.len() as u64 > MOST_A_DAY - LAST_LINE {
            self.full = Some(today.to_owned());
            text = line(at, self.process, &Entry::DayIsFull);
            if is + text.len() as u64 > MOST_A_DAY {
                return Ok(());
            }
        }
        if let Some((_, written)) = &mut self.looked {
            *written += text.len() as u64;
        }
        // In one go, so that the lines of two processes stay whole.
        file.write_all(text.as_bytes())
    }

    fn path_of(&self, date: &str) -> PathBuf {
        self.folder.join(format!("{}-{date}.log", self.who.name()))
    }

    /// Removes what is too old, and then the oldest until the rest is small enough.
    fn look_at_all(&mut self, at: SystemTime, today: &str) {
        let is_known = |(day, written): &(String, u64)| day == today && *written < LOOK_AFTER;
        if self.looked.as_ref().is_some_and(is_known) {
            return;
        }
        self.looked = Some((today.to_owned(), 0));
        let oldest = at.checked_sub(DAY * (DAYS - 1)).map(date);
        let mut files = files(&self.folder);
        files.sort_by(|one, other| other.date.cmp(&one.date));
        let mut bytes = 0;
        for file in files {
            bytes += file.bytes;
            let is_old = oldest.as_ref().is_some_and(|oldest| file.date < *oldest);
            if is_old || (bytes > MOST - SPARE && file.date != today) {
                let _ = std::fs::remove_file(file.path);
            }
        }
    }
}

fn open(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.append(true).create(true).private().open(path)
}

/// Reads only the end of each file. Of a line that no entry is written as, nothing is told.
pub(super) fn since(folder: &Path, at: SystemTime) -> Past {
    let (day, first) = (date(at), stamp(at));
    let first = first.as_str();
    let mut past = Past::default();
    for file in files(folder) {
        if file.date < day {
            continue;
        }
        let bytes = end_of(&file.path).unwrap_or_default();
        let mut reaches_back = file.bytes <= MOST_READ;
        for line in bytes.split_inclusive(|byte| *byte == b'\n') {
            let whole = line.strip_suffix(b"\n");
            let text = whole.and_then(|line| std::str::from_utf8(line).ok());
            let text = text.unwrap_or("?");
            if time_of(text).is_some_and(|time| time < first) {
                reaches_back = true;
            } else if let Some((time, rest)) = known(text) {
                let who = file.who.name();
                past.lines.push(format!("{time} {who} {rest}"));
            } else if !text.is_empty() {
                past.left_out += 1;
            }
        }
        past.is_cut |= !reaches_back;
    }
    let time = |line: &String| line[..first.len()].to_owned();
    past.lines.sort_by_key(time);
    past
}

/// The last lines of a file, as many as may be read.
fn end_of(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let begin = file.metadata()?.len().saturating_sub(MOST_READ);
    file.seek(SeekFrom::Start(begin))?;
    let mut bytes = Vec::new();
    file.take(MOST_READ).read_to_end(&mut bytes)?;
    if begin > 0 {
        let line = bytes.iter().position(|byte| *byte == b'\n');
        bytes.drain(..line.map_or(bytes.len(), |line| line + 1));
    }
    Ok(bytes)
}

struct Kept {
    path: PathBuf,
    who: Who,
    date: String,
    bytes: u64,
}

/// The files of the log. Anything else in the folder is not Redshift's to remove.
fn files(folder: &Path) -> Vec<Kept> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = entries.filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let (who, date) = name.strip_suffix(".log")?.split_once('-')?;
        let digits = date.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
        let is = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
        (digits && date.len() == 10).then_some(Kept {
            path: entry.path(),
            who: ALL.into_iter().find(|one| one.name() == who)?,
            date: date.to_owned(),
            bytes: is.len(),
        })
    });
    files.collect()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::UNIX_EPOCH;

    use super::super::{Exit, Fault, Tag};
    use super::*;
    use crate::id::new_id;

    /// The beginning of 2027.
    const NOW: u64 = 1_798_761_600;

    struct Trial {
        folder: PathBuf,
        book: Book,
    }

    impl Trial {
        fn new() -> Self {
            let above = std::env::temp_dir().join(format!("redshift-log-{}", new_id()));
            std::fs::create_dir(&above).unwrap();
            let folder = above.join("logs");
            let mut book = Book::new(folder.clone(), Who::Host, 7);
            book.free = |_| Some(u64::MAX);
            Self { folder, book }
        }

        fn begun() -> Self {
            let mut trial = Self::new();
            trial.book.begin(at(0));
            trial
        }

        fn read(&self, name: &str) -> String {
            std::fs::read_to_string(self.folder.join(name)).unwrap_or_default()
        }

        /// The lines of the first day without their time.
        fn lines(&self) -> Vec<String> {
            let text = self.read("host-2027-01-01.log");
            let lines = text.lines().map(|line| line.splitn(3, ' ').nth(2));
            lines
                .map(|line| line.unwrap_or_default().to_owned())
                .collect()
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.folder)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        fn has(&self, name: &str, bytes: usize) {
            std::fs::write(self.folder.join(name), vec![b'x'; bytes]).unwrap();
        }
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.folder.parent().unwrap());
        }
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(NOW + seconds)
    }

    fn ended(code: i32) -> Entry {
        Entry::AgentEnded {
            session: Tag::of(""),
            agent: "claude",
            exit: Exit::Code(code),
            after: Duration::ZERO,
            is_asked: false,
        }
    }

    fn save_failed() -> Entry {
        Entry::SaveFailed {
            what: "workspace",
            fault: Fault::from(&io::Error::from(io::ErrorKind::StorageFull)),
        }
    }

    #[test]
    fn only_the_user_can_read_it() {
        let trial = Trial::begun();
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&trial.folder), 0o700);
        assert_eq!(mode(&trial.folder.join("host-2027-01-01.log")), 0o600);
    }

    #[test]
    fn who_begins_says_that_the_one_before_did_not_end() {
        let mut trial = Trial::begun();
        let again = |trial: &mut Trial, seconds| {
            trial.book = Book::new(trial.folder.clone(), Who::Host, 8);
            trial.book.free = |_| Some(u64::MAX);
            trial.book.begin(at(seconds));
            trial.lines().last().cloned().unwrap()
        };
        assert_eq!(again(&mut trial, 1), "vanished");
        trial.book.note(at(2), Entry::Ended);
        assert!(again(&mut trial, 3).starts_with("began"));
        // The app's own files say nothing of the host.
        trial.book.note(at(4), Entry::Ended);
        std::fs::write(trial.folder.join("app-2027-01-02.log"), "t 1 began\n").unwrap();
        assert!(again(&mut trial, 5).starts_with("began"));
    }

    #[test]
    fn the_same_again_is_counted_for_a_minute() {
        let mut trial = Trial::begun();
        for second in 0..50 {
            trial.book.note(at(second), ended(1));
        }
        assert!(trial.book.repeats_until().is_some());
        trial.book.note(at(50), ended(2));
        assert_eq!(trial.book.repeats_until(), None);
        for second in [51, 109, 110, 111] {
            trial.book.note(at(second), ended(2));
        }
        trial.book.tell_repeats(at(120));
        let lines: Vec<String> = trial.lines().drain(1..).collect();
        let [one, two] = [1, 2].map(|code| ended(code).to_string());
        let is = [
            &*one,
            "again times=49",
            &two,
            "again times=2",
            &two,
            "again times=1",
        ];
        assert_eq!(lines, is);
    }

    #[test]
    fn what_is_too_old_goes_and_nothing_else() {
        let mut trial = Trial::begun();
        for name in [
            "host-2026-12-18.log",
            "app-2026-12-18.log",
            "host-2026-12-19.log",
            "notes-2026-01-01.log",
            "host-2026-01-01.txt",
            "host-old.log",
        ] {
            trial.has(name, 1);
        }
        trial.book.looked = None;
        trial.book.note(at(0), ended(1));
        let kept = [
            "host-2026-01-01.txt",
            "host-2026-12-19.log",
            "host-2027-01-01.log",
            "host-old.log",
            "notes-2026-01-01.log",
        ];
        assert_eq!(trial.names(), kept);
        trial.book.note(at(24 * 60 * 60), ended(1));
        assert!(!trial.names().contains(&"host-2026-12-19.log".to_owned()));
        assert!(trial.read("host-2027-01-02.log").contains("agent-ended"));
    }

    #[test]
    fn all_together_have_a_limit() {
        let mut trial = Trial::begun();
        for day in 25..=31 {
            trial.has(&format!("host-2026-12-{day}.log"), 1 << 20);
        }
        trial.book.looked = None;
        trial.book.note(at(0), ended(1));
        let kept = files(&trial.folder);
        assert!(kept.iter().map(|file| file.bytes).sum::<u64>() <= MOST - SPARE);
        let names = trial.names();
        assert_eq!(names[0], "host-2026-12-29.log", "the oldest go first");
        assert_eq!(names.len(), 4);
    }

    #[test]
    fn a_day_has_a_limit_and_the_next_one_begins_anew() {
        let mut trial = Trial::begun();
        for code in 0..20_000 {
            trial.book.note(at(1), ended(code));
        }
        let length = trial.read("host-2027-01-01.log").len() as u64;
        assert!(
            (MOST_A_DAY - 300..=MOST_A_DAY).contains(&length),
            "{length}"
        );
        assert_eq!(trial.lines().last().unwrap(), "day-is-full");
        trial.book.note(at(24 * 60 * 60), ended(1));
        let next = trial.read("host-2027-01-02.log");
        assert_eq!(next.lines().count(), 1, "{next}");
    }

    #[test]
    fn nothing_is_written_while_the_disk_has_no_room() {
        static FREE: AtomicU64 = AtomicU64::new(u64::MAX);
        let mut trial = Trial::begun();
        trial.book.free = |_| Some(FREE.load(Ordering::Relaxed));
        let before = trial.lines();
        FREE.store(LEAST_FREE - 1, Ordering::Relaxed);
        for second in 0..5 {
            trial.book.note(at(second), save_failed());
        }
        trial.book.note(at(6), ended(1));
        trial.book.note(at(24 * 60 * 60), ended(2));
        assert_eq!(trial.lines(), before);
        assert_eq!(trial.names(), ["host-2027-01-01.log"], "no new file either");
        FREE.store(LEAST_FREE, Ordering::Relaxed);
        trial.book.note(at(7), ended(3));
        let lines = trial.lines();
        let last = [
            String::from("left-out entries=4 disk-full=true"),
            ended(3).to_string(),
        ];
        assert_eq!(lines[before.len()..], last);
        trial.book.note(at(8), ended(4));
        assert_eq!(trial.lines().last(), Some(&ended(4).to_string()));
    }

    #[test]
    fn after_a_failed_write_it_rests_and_goes_on_with_a_new_line() {
        let mut trial = Trial::begun();
        let path = trial.folder.join("host-2027-01-01.log");
        let text = trial.read("host-2027-01-01.log");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        trial.book.note(at(0), ended(1));
        std::fs::remove_dir(&path).unwrap();
        // As if half of the line had been written.
        std::fs::write(&path, format!("{text}2027-01-0")).unwrap();
        trial.book.note(at(59), ended(2));
        assert_eq!(trial.lines().len(), 2, "it rests");
        trial.book.note(at(60), ended(3));
        let last = [
            "left-out entries=2 disk-full=false".to_owned(),
            ended(3).to_string(),
        ];
        assert_eq!(trial.lines()[2..], last);
    }

    #[test]
    fn a_folder_that_is_removed_with_all_above_it_does_not_come_back() {
        let mut trial = Trial::begun();
        let above = trial.folder.parent().unwrap().to_owned();
        std::fs::remove_dir_all(&above).unwrap();
        trial.book.note(at(0), ended(1));
        assert!(!above.exists());
    }

    #[test]
    fn what_was_noted_since_then_is_in_the_order_of_time() {
        let trial = Trial::new();
        std::fs::create_dir(&trial.folder).unwrap();
        for (name, text) in [
            ("host-2026-12-30.log", "2026-12-31T23:00:00.000Z 1 ended\n"),
            (
                "host-2026-12-31.log",
                "2026-12-31T11:59:59.999Z 1 ended\n2026-12-31T12:00:00.000Z 2 ended\n",
            ),
            (
                "host-2027-01-01.log",
                "2027-01-0\n\nmy secret\n2027-01-01T00:00:02.000Z 4 vanished\n\
                 2027-01-01T00:00:02.000Z 4 wrote=secret\n2027-01-01T00:00:02.000Z 4 ended\n",
            ),
            (
                "app-2027-01-01.log",
                "2027-01-01T00:00:01.000Z 3 again times=1\n",
            ),
            ("notes-2027-01-01.log", "2027-01-01T00:00:01.000Z 5 ended\n"),
        ] {
            std::fs::write(trial.folder.join(name), text).unwrap();
        }
        let half_a_day = Duration::from_hours(12);
        let past = since(&trial.folder, at(0) - half_a_day);
        let expected = [
            "2026-12-31T12:00:00.000Z host 2 ended",
            "2027-01-01T00:00:01.000Z app 3 again times=1",
            "2027-01-01T00:00:02.000Z host 4 vanished",
            "2027-01-01T00:00:02.000Z host 4 ended",
        ];
        assert_eq!(past.lines, expected);
        assert_eq!((past.left_out, past.is_cut), (3, false));
        assert_eq!(since(&trial.folder.join("none"), at(0)), Past::default());
    }

    /// The names are of what is in the line.
    #[test]
    fn nothing_that_somebody_else_wrote_is_told() {
        let mut trial = Trial::begun();
        trial.book.note(at(1), ended(1));
        let path = trial.folder.join("host-2027-01-01.log");
        let mut text = trial.read("host-2027-01-01.log");
        let time = "2027-01-01T00:00:02.000Z";
        for foreign in [
            "Please look at the login page".to_owned(),
            format!("{time} 7 said Please look at the login page"),
            format!("{time} 7 could-not what=rm -rf build"),
            format!("{time} 7 could-not what=/Users/jane/work/shop"),
            format!("{time} 7 ended project=shop"),
            format!("{time} 7 began version=0.1.0 macos=26.3 user=jane"),
            format!("{time} 7 host is=janes-mac.local"),
            format!("{time} 7 refused what=jane@example.com"),
            format!("{time} 7 host is=\u{202e}tsol"),
            format!("{time} 7 panicked at=/Users/jane/a.rs:1 said=\"no\""),
            format!("{time} 7 host is={}", "shop".repeat(1000)),
            format!("{time} 7 ended{time} 8 ended"),
        ] {
            text.push_str(&foreign);
            text.push('\n');
        }
        let mut bytes = text.into_bytes();
        bytes.extend_from_slice(b"\xff\xfe\n");
        // It may still be written.
        bytes.extend_from_slice(format!("{time} 7 ended").as_bytes());
        std::fs::write(path, bytes).unwrap();
        let past = since(&trial.folder, at(0));
        let names: Vec<_> = past.lines.iter().map(|line| &line[25..]).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(
            names[0].starts_with("host 7 began ") && names[1].starts_with("host 7 agent-ended ")
        );
        assert_eq!((past.left_out, past.is_cut), (14, false));
    }

    #[test]
    fn of_a_large_file_only_the_end_is_read() {
        let trial = Trial::new();
        std::fs::create_dir(&trial.folder).unwrap();
        let of = |second: u64| line(at(second), 7, &Entry::Ended);
        let text: String = (0..10_000).map(of).collect();
        assert!(text.len() as u64 > MOST_READ);
        std::fs::write(trial.folder.join("host-2027-01-01.log"), &text).unwrap();
        let past = since(&trial.folder, at(0));
        let read: usize = past.lines.iter().map(|line| line.len() - 4).sum();
        assert!(read as u64 <= MOST_READ && read > 200_000, "{read}");
        assert!(past.lines.last().unwrap().starts_with(&stamp(at(9_999))));
        assert_eq!((past.left_out, past.is_cut), (0, true));
        // All of the last minute is in what is read.
        let past = since(&trial.folder, at(9_940));
        assert_eq!((past.lines.len(), past.is_cut), (60, false));
    }

    #[test]
    fn two_that_write_at_once_leave_whole_lines() {
        let trial = Trial::begun();
        let began = trial.lines().len();
        std::thread::scope(|scope| {
            for process in [8, 9] {
                let folder = trial.folder.clone();
                scope.spawn(move || {
                    let mut book = Book::new(folder, Who::Host, process);
                    book.free = |_| Some(u64::MAX);
                    (0..500).for_each(|code| book.note(at(1), ended(code)));
                });
            }
        });
        let lines = trial.lines();
        assert_eq!(lines.len(), began + 1000);
        assert!(
            lines[began..]
                .iter()
                .all(|line| line.starts_with("agent-ended ") && line.ends_with("asked=false"))
        );
    }
}
