// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What can be noted, and how it reads.

use std::fmt::{self, Write as _};
use std::io;
use std::panic::Location;
use std::process::ExitStatus;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use redshift_os::group::signal_of;

const DAY: u64 = 24 * 60 * 60;
/// Characters of what a panic says.
const MOST_SAID: usize = 200;

/// Something that is noted. What is in here may be put where everyone can read it: a field is a
/// number, a word from the code, or one of the types below, which let nothing else through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Began {
        version: Version,
        system: Version,
    },
    /// The process before this one did not note its end.
    Vanished,
    Ended,
    /// The host let another one have the data before it was gone itself, as something did not end.
    LetGo,
    /// The process ends as it cannot do what it is for.
    Failed {
        fault: Fault,
    },
    Panicked {
        spot: Option<Spot>,
        said: Option<&'static str>,
    },
    SaveFailed {
        what: &'static str,
        fault: Fault,
    },
    /// `what` is as in "could not open the door".
    CouldNot {
        what: &'static str,
        fault: Option<Fault>,
    },
    /// Somebody who may not have `what`.
    Refused {
        what: &'static str,
        why: Option<&'static str>,
    },
    /// Something between a screen and the host, which is known by its size alone.
    Message {
        is: Unusable,
        bytes: usize,
    },
    /// So many processes were to end and did not.
    Unended {
        processes: usize,
        /// They were to be killed.
        is_forced: bool,
    },
    /// How the app has its host.
    Host {
        is: &'static str,
    },
    /// The app and its host do not understand each other.
    OtherHost {
        version: Version,
    },
    AgentEnded {
        session: Tag,
        agent: &'static str,
        exit: Exit,
        after: Duration,
        /// Redshift ended it.
        is_asked: bool,
    },
    /// The entry before came again so many times.
    Again {
        times: u64,
    },
    /// So many entries could not be written.
    LeftOut {
        entries: u64,
        /// The disk was full.
        had_no_room: bool,
    },
    /// The rest of the day is not noted.
    DayIsFull,
}

macro_rules! names {
    ($($name:ident = $text:literal,)*) => {
        /// The first word of a line: of those that are written, and of those that are known again.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(super) enum Name {
            $($name,)*
        }

        impl Name {
            pub(super) const ALL: &[Self] = &[$(Self::$name,)*];

            pub(super) fn text(self) -> &'static str {
                match self {
                    $(Self::$name => $text,)*
                }
            }
        }
    };
}

names! {
    Began = "began",
    Vanished = "vanished",
    Ended = "ended",
    LetGo = "let-go",
    Failed = "failed",
    Panicked = "panicked",
    SaveFailed = "save-failed",
    CouldNot = "could-not",
    Refused = "refused",
    Message = "message",
    Unended = "unended",
    Host = "host",
    OtherHost = "other-host",
    AgentEnded = "agent-ended",
    Again = "again",
    LeftOut = "left-out",
    DayIsFull = "day-is-full",
}

impl Entry {
    fn name(&self) -> Name {
        match self {
            Self::Began { .. } => Name::Began,
            Self::Vanished => Name::Vanished,
            Self::Ended => Name::Ended,
            Self::LetGo => Name::LetGo,
            Self::Failed { .. } => Name::Failed,
            Self::Panicked { .. } => Name::Panicked,
            Self::SaveFailed { .. } => Name::SaveFailed,
            Self::CouldNot { .. } => Name::CouldNot,
            Self::Refused { .. } => Name::Refused,
            Self::Message { .. } => Name::Message,
            Self::Unended { .. } => Name::Unended,
            Self::Host { .. } => Name::Host,
            Self::OtherHost { .. } => Name::OtherHost,
            Self::AgentEnded { .. } => Name::AgentEnded,
            Self::Again { .. } => Name::Again,
            Self::LeftOut { .. } => Name::LeftOut,
            Self::DayIsFull => Name::DayIsFull,
        }
    }
}

impl fmt::Display for Entry {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.name().text())?;
        match self {
            Self::Began { version, system } => write!(out, " version={version} macos={system}"),
            Self::Failed { fault } => write!(out, " {fault}"),
            Self::Panicked { spot, said } => {
                if let Some(spot) = spot {
                    write!(out, " at={spot}")?;
                }
                if let Some(said) = said {
                    let said: String = said.chars().take(MOST_SAID).collect();
                    write!(out, " said={said:?}")?;
                }
                Ok(())
            }
            Self::SaveFailed { what, fault } => write!(out, " what={} {fault}", Joined(what)),
            Self::CouldNot { what, fault } => {
                write!(out, " what={}", Joined(what))?;
                fault.map_or(Ok(()), |fault| write!(out, " {fault}"))
            }
            Self::Refused { what, why } => {
                write!(out, " what={}", Joined(what))?;
                why.map_or(Ok(()), |why| write!(out, " why={}", Joined(why)))
            }
            Self::Message { is, bytes } => write!(out, " {is} bytes={bytes}"),
            Self::Unended {
                processes,
                is_forced,
            } => {
                write!(out, " processes={processes} forced={is_forced}")
            }
            Self::Host { is } => write!(out, " is={}", Joined(is)),
            Self::OtherHost { version } => write!(out, " version={version}"),
            Self::AgentEnded {
                session,
                agent,
                exit,
                after,
                is_asked,
            } => {
                let after = after.as_secs_f64();
                write!(out, " session={session} agent={} {exit}", Joined(agent))?;
                write!(out, " after={after:.1}s asked={is_asked}")
            }
            Self::Again { times } => write!(out, " times={times}"),
            Self::LeftOut {
                entries,
                had_no_room,
            } => write!(out, " entries={entries} disk-full={had_no_room}"),
            Self::Vanished | Self::Ended | Self::LetGo | Self::DayIsFull => Ok(()),
        }
    }
}

/// Words from the code as one, of letters, digits and hyphens alone.
struct Joined(&'static str);

impl fmt::Display for Joined {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for letter in self.0.chars() {
            match letter {
                ' ' | '-' => out.write_char('-')?,
                _ if letter.is_ascii_alphanumeric() => out.write_char(letter)?,
                _ => {}
            }
        }
        Ok(())
    }
}

/// Why a message could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unusable {
    /// It was not sent.
    TooLarge,
    /// Another version may know it.
    Unknown,
    /// `at` is how far it could be read.
    Unreadable { at: usize },
}

impl fmt::Display for Unusable {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => out.write_str("is=too-large"),
            Self::Unknown => out.write_str("is=unknown"),
            Self::Unreadable { at } => write!(out, "is=unreadable at={at}"),
        }
    }
}

/// An error without its words, which can be another program's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fault {
    kind: io::ErrorKind,
    number: Option<i32>,
}

impl From<&io::Error> for Fault {
    fn from(error: &io::Error) -> Self {
        Self {
            kind: error.kind(),
            number: error.raw_os_error(),
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "kind={:?}", self.kind)?;
        match self.number {
            Some(number) => write!(out, " errno={number}"),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Signal(i32),
    Unknown,
}

impl From<Option<ExitStatus>> for Exit {
    fn from(status: Option<ExitStatus>) -> Self {
        let code = status.and_then(|status| status.code()).map(Self::Code);
        let signal = || signal_of(status?).map(Self::Signal);
        code.or_else(signal).unwrap_or(Self::Unknown)
    }
}

impl fmt::Display for Exit {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(code) => write!(out, "code={code}"),
            Self::Signal(signal) => write!(out, "signal={signal}"),
            Self::Unknown => out.write_str("code=?"),
        }
    }
}

/// Tells the sessions in the log apart: the beginning of the ID, as far as that is only random.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag(Option<String>);

impl Tag {
    /// Any ID that is not a random UUID is left out, as something may be read from it.
    pub fn of(session: &str) -> Self {
        let parts: Vec<&str> = session.split('-').collect();
        let is_random = parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12])
            && parts.concat().bytes().all(|byte| byte.is_ascii_hexdigit())
            && parts[2].starts_with('4')
            && parts[3].starts_with(['8', '9', 'a', 'b']);
        Self(is_random.then(|| parts[0].to_owned()))
    }
}

impl fmt::Display for Tag {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.0.as_deref().unwrap_or("?"))
    }
}

/// The numbers of a version, without anything after them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version(String);

impl Version {
    pub fn of(text: &str) -> Self {
        const MOST: usize = 20;
        let numbers = text.chars().take(MOST);
        let numbers = numbers.take_while(|one| one.is_ascii_digit() || *one == '.');
        Self(numbers.collect())
    }
}

impl fmt::Display for Version {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(if self.0.is_empty() { "?" } else { &self.0 })
    }
}

/// A line of the code, without the folders of the Mac that it was built on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    file: String,
    line: u32,
}

impl Spot {
    pub fn of(place: &Location<'_>) -> Self {
        Self::at(place.file(), place.line())
    }

    fn at(file: &str, line: u32) -> Self {
        // Of this repository, of Rust itself, or of a crate from elsewhere.
        let begins = |folder: &str| {
            let is_whole = |at: &usize| *at == 0 || file[..*at].ends_with('/');
            file.rfind(folder).filter(is_whole)
        };
        let begin = begins("crates/").or_else(|| begins("library/"));
        let file = begin.map(|begin| &file[begin..]).or_else(|| {
            let (_, crates) = file.split_once("/registry/src/")?;
            crates.split_once('/').map(|(_, file)| file)
        });
        Self {
            file: file.unwrap_or("?").to_owned(),
            line,
        }
    }
}

impl fmt::Display for Spot {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}:{}", self.file, self.line)
    }
}

/// Of the time zone of Greenwich, as `2027-01-31`.
pub(super) fn date(at: SystemTime) -> String {
    let (year, month, day) = civil(since_1970(at).as_secs() / DAY);
    format!("{year:04}-{month:02}-{day:02}")
}

/// As `2027-01-31T06:41:02.114Z`: a later one comes after it as a text too.
pub(super) fn stamp(at: SystemTime) -> String {
    let time = since_1970(at);
    let second = time.as_secs() % DAY;
    let (hour, minute) = (second / 3600, second / 60 % 60);
    let (second, part) = (second % 60, time.subsec_millis());
    let date = date(at);
    format!("{date}T{hour:02}:{minute:02}:{second:02}.{part:03}Z")
}

/// One line of the log.
pub(super) fn line(at: SystemTime, process: u32, entry: &Entry) -> String {
    format!("{} {process} {entry}\n", stamp(at))
}

/// Whether the process that wrote these lines last did not say that it ends.
pub(super) fn is_cut_off(lines: &str) -> bool {
    let names = lines
        .lines()
        .rev()
        .filter_map(|line| line.split(' ').nth(2));
    let mut ends = names.filter(|name| {
        [Name::Began, Name::Ended, Name::Failed]
            .iter()
            .any(|one| one.text() == *name)
    });
    ends.next() == Some(Name::Began.text())
}

fn since_1970(at: SystemTime) -> Duration {
    at.duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// The year, month and day that so many days after the beginning of 1970 are.
fn civil(days: u64) -> (u64, u64, u64) {
    // Counted from March of the year 0, so that a leap day is the last one of its year, in periods
    // of 400 years that are all alike.
    const PERIOD: u64 = 146_097;
    let days = days + 719_468;
    let day = days % PERIOD;
    let year = (day - day / 1460 + day / 36_524 - day / (PERIOD - 1)) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let year = days / PERIOD * 400 + year;
    if month < 10 {
        (year, month + 3, day)
    } else {
        (year + 1, month - 9, day)
    }
}

#[cfg(test)]
mod tests {
    use super::super::known::known;
    use super::*;
    use crate::agent::AgentId;
    use crate::id::new_id;
    use crate::workspace::Session;

    const SECRET: &str = "/Users/me/secret token=abc";

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    /// What goes wrong, and when the log and its process begin and end.
    fn first_examples() -> Vec<(Entry, &'static str)> {
        let fault = Fault::from(&io::Error::new(io::ErrorKind::StorageFull, SECRET));
        let full = Fault::from(&io::Error::from_raw_os_error(28));
        vec![
            (
                Entry::Began {
                    version: Version::of("0.1.0 /Users/me"),
                    system: Version::of("26.3"),
                },
                "began version=0.1.0 macos=26.3",
            ),
            (Entry::Vanished, "vanished"),
            (Entry::Ended, "ended"),
            (Entry::LetGo, "let-go"),
            (
                Entry::CouldNot {
                    what: "remove a bot's .git",
                    fault: None,
                },
                "could-not what=remove-a-bots-git",
            ),
            (Entry::DayIsFull, "day-is-full"),
            (Entry::Again { times: 2 }, "again times=2"),
            (
                Entry::LeftOut {
                    entries: 4,
                    had_no_room: true,
                },
                "left-out entries=4 disk-full=true",
            ),
            (Entry::Failed { fault }, "failed kind=StorageFull"),
            (
                Entry::SaveFailed {
                    what: "workspace",
                    fault: full,
                },
                "save-failed what=workspace kind=StorageFull errno=28",
            ),
            (
                Entry::CouldNot {
                    what: "start a thread",
                    fault: Some(fault),
                },
                "could-not what=start-a-thread kind=StorageFull",
            ),
            (
                Entry::CouldNot {
                    what: "look at a pull request",
                    fault: None,
                },
                "could-not what=look-at-a-pull-request",
            ),
        ]
    }

    fn other_examples() -> Vec<(Entry, &'static str)> {
        let session = Tag::of("3f2a91c0-1111-4111-8111-111111111111");
        vec![
            (
                Entry::Refused {
                    what: "the relay",
                    why: Some("it is another program"),
                },
                "refused what=the-relay why=it-is-another-program",
            ),
            (
                Entry::Message {
                    is: Unusable::Unreadable { at: 3 },
                    bytes: 70,
                },
                "message is=unreadable at=3 bytes=70",
            ),
            (
                Entry::Unended {
                    processes: 3,
                    is_forced: false,
                },
                "unended processes=3 forced=false",
            ),
            (Entry::Host { is: "connected" }, "host is=connected"),
            (
                Entry::OtherHost {
                    version: Version::of("0.2 /Users/me"),
                },
                "other-host version=0.2",
            ),
            (
                Entry::AgentEnded {
                    session,
                    agent: "claude",
                    exit: Exit::Signal(9),
                    after: Duration::from_millis(12_440),
                    is_asked: true,
                },
                "agent-ended session=3f2a91c0 agent=claude signal=9 after=12.4s asked=true",
            ),
            (
                Entry::Panicked {
                    spot: Some(Spot::at("crates/core/src/a.rs", 7)),
                    said: Some("not\nso"),
                },
                "panicked at=crates/core/src/a.rs:7 said=\"not\\nso\"",
            ),
        ]
    }

    #[test]
    fn a_line_has_the_time_and_only_what_is_known_to_be_harmless() {
        let examples = [first_examples(), other_examples()].concat();
        for name in Name::ALL {
            let has = examples.iter().any(|(entry, _)| entry.name() == *name);
            assert!(has, "{name:?} needs an example here");
        }
        for (entry, text) in examples {
            let time = at(1_798_785_662) + Duration::from_millis(114);
            let line = line(time, 7, &entry);
            assert_eq!(line, format!("2027-01-01T06:41:02.114Z 7 {text}\n"));
            assert!(known(line.trim_end()).is_some(), "{line}");
            assert!(
                !line.contains("Users") && !line.contains("secret"),
                "{line}"
            );
        }
    }

    #[test]
    fn dates_are_those_of_the_calendar() {
        for (seconds, day) in [
            (0, "1970-01-01"),
            (951_782_400, "2000-02-29"),
            (951_868_800, "2000-03-01"),
            (1_709_164_800, "2024-02-29"),
            (1_798_761_599, "2026-12-31"),
            (1_798_761_600, "2027-01-01"),
            (4_107_542_400, "2100-03-01"),
        ] {
            assert_eq!(date(at(seconds)), day);
        }
    }

    #[test]
    fn the_mark_of_a_session_is_only_random() {
        let session = || Session::new("project", &AgentId::default(), 0).id;
        let tags: Vec<String> = (0..100).map(|_| Tag::of(&session()).to_string()).collect();
        for tag in &tags {
            assert!(tag.len() == 8 && tag.bytes().all(|byte| byte.is_ascii_hexdigit()));
        }
        // Each digit of the mark has nearly every value, and none stands for another.
        for place in 0..8 {
            let digits: std::collections::HashSet<_> =
                tags.iter().map(|tag| tag.as_bytes()[place]).collect();
            assert!(digits.len() > 8, "{place}: {digits:?}");
        }
        let id = new_id();
        assert_eq!(Tag::of(&id).to_string(), id[..8]);
        for id in [
            "shop",
            "customer-list",
            "",
            // Made from the time and the Mac.
            "2f1acc6e-e7ab-11f0-8de9-0242ac120002",
            "secretss-1111-4111-8111-111111111111",
        ] {
            assert_eq!(Tag::of(id).to_string(), "?");
        }
    }

    #[test]
    fn a_line_of_the_code_does_not_tell_who_built_it() {
        for (file, is) in [
            ("crates/core/src/log.rs", "crates/core/src/log.rs"),
            (
                "/Users/me/app/crates/core/src/log.rs",
                "crates/core/src/log.rs",
            ),
            (
                "/Users/me/.cargo/registry/src/index.crates.io-1949/serde-1.0.1/src/lib.rs",
                "serde-1.0.1/src/lib.rs",
            ),
            (
                "/rustc/0123/library/core/src/option.rs",
                "library/core/src/option.rs",
            ),
            ("/Users/me/mycrates/x.rs", "?"),
        ] {
            assert_eq!(Spot::at(file, 1).to_string(), format!("{is}:1"));
        }
    }

    #[test]
    fn only_a_process_that_said_so_has_ended() {
        let of = |entries: &[Entry]| -> String {
            entries.iter().map(|entry| line(at(0), 7, entry)).collect()
        };
        let began = || Entry::Began {
            version: Version::of("1"),
            system: Version::of("26"),
        };
        let fault = Fault::from(&io::Error::from(io::ErrorKind::NotFound));
        assert!(!is_cut_off(""));
        assert!(is_cut_off(&of(&[Entry::Ended, began(), Entry::Vanished])));
        assert!(!is_cut_off(&of(&[began(), Entry::Ended])));
        assert!(!is_cut_off(&of(&[began(), Entry::Ended, Entry::LetGo])));
        assert!(!is_cut_off(&of(&[began(), Entry::Failed { fault }])));
    }
}
