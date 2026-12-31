// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! That `scripts/update.sh` is about to replace the app. It keeps its mark new, so that one that was
//! left behind stops to count.

use std::fs;
use std::io::{ErrorKind, Result};
use std::path::Path;
use std::time::{Duration, SystemTime};

use redshift_protocol::message::Work;

/// Written by the script.
const MARK: &str = "host.update";
/// What the host waits for, which the script tells the user ([`Waits::written`]).
const WAITS: &str = "host.waits";
/// It gets the name above at once, so that the script does not read a part of it.
const NEW_WAITS: &str = "host.waits.new";
/// The script renews its mark each minute.
const LASTS: Duration = Duration::from_mins(10);

/// What is to be over before the host ends for an update.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Waits {
    /// The agents, or 1 if only something else goes on.
    work: usize,
    /// The names of the programs in each shell in which some run. Nobody was asked about them.
    shells: Vec<String>,
}

impl Waits {
    pub(crate) fn of(work: &Work) -> Self {
        Self {
            work: work.agents.max(usize::from(work.goes_on())),
            shells: work.in_shells(),
        }
    }

    pub(crate) fn is_over(&self) -> bool {
        self.work == 0 && self.shells.is_empty()
    }

    /// The number, and a line for each shell.
    fn written(&self) -> String {
        let mut text = format!("{}\n", self.work);
        for names in &self.shells {
            text.push_str(&names.replace('\n', " "));
            text.push('\n');
        }
        text
    }
}

pub(crate) fn is_on(data: &Path) -> bool {
    let written = fs::metadata(data.join(MARK)).and_then(|file| file.modified());
    written.is_ok_and(|written| counts(written, SystemTime::now()))
}

/// A mark from later than now is from before the clock was set back.
fn counts(written: SystemTime, now: SystemTime) -> bool {
    let age = now.duration_since(written);
    age.unwrap_or_else(|error| error.duration()) < LASTS
}

/// For a host that starts.
pub(crate) fn end(data: &Path) {
    told(remove(&data.join(MARK)));
    end_wait(data);
}

pub(crate) fn wait_for(data: &Path, waits: &Waits) {
    let new = data.join(NEW_WAITS);
    told(fs::write(&new, waits.written()).and_then(|()| fs::rename(&new, data.join(WAITS))));
}

pub(crate) fn end_wait(data: &Path) {
    told(remove(&data.join(WAITS)));
}

fn remove(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn told(result: Result<()>) {
    if let Err(error) = result {
        eprintln!("redshift: the mark of an update: {error}");
    }
}

#[cfg(test)]
mod tests {
    use redshift_core::id::new_id;

    use super::*;
    use redshift_protocol::message::Running;

    fn program(name: &str) -> Running {
        Running {
            id: new_id(),
            name: name.into(),
        }
    }

    #[test]
    fn an_update_waits_for_agents_and_for_programs_in_shells() {
        assert!(Waits::of(&Work::default()).is_over());
        let mut work = Work {
            stays: vec!["Server".into()],
            ..Work::default()
        };
        assert!(Waits::of(&work).is_over(), "it does not end by itself");
        work.has_others = true;
        assert_eq!(Waits::of(&work).written(), "1\n");
        work.shells = vec![vec![program("vim")], vec![program("a\nb"), program("less")]];
        assert_eq!(Waits::of(&work).written(), "1\nvim\na b, less\n");
        work.has_others = false;
        assert!(!Waits::of(&work).is_over(), "nobody was asked about vim");
        assert_eq!(Waits::of(&work).written(), "0\nvim\na b, less\n");
    }

    #[test]
    fn a_mark_counts_while_it_is_new() {
        let now = SystemTime::now();
        assert!(counts(now, now));
        assert!(counts(now - LASTS / 2, now));
        assert!(counts(now + LASTS / 2, now));
        assert!(!counts(now - LASTS, now));
        assert!(!counts(now + LASTS, now));
    }

    #[test]
    fn a_host_that_starts_takes_both_files_away() {
        let data = std::env::temp_dir().join(format!("redshift-update-{}", new_id()));
        fs::create_dir(&data).unwrap();
        assert!(!is_on(&data));
        fs::write(data.join(MARK), "").unwrap();
        let work = Work {
            agents: 2,
            ..Work::default()
        };
        wait_for(&data, &Waits::of(&work));
        assert!(is_on(&data));
        assert_eq!(fs::read_to_string(data.join(WAITS)).unwrap(), "2\n");
        end(&data);
        assert!(!is_on(&data));
        assert_eq!(fs::read_dir(&data).unwrap().count(), 0);
        fs::remove_dir(&data).unwrap();
    }
}
