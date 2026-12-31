// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! That `scripts/update.sh` is about to replace the app. It keeps its mark new, so that one that was
//! left behind stops to count.

use std::fs;
use std::io::{ErrorKind, Result};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Written by the script.
const MARK: &str = "host.update";
/// How many agents the host waits for, which the script tells the user.
const WAITS: &str = "host.waits";
/// The script renews its mark each minute.
const LASTS: Duration = Duration::from_mins(10);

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

pub(crate) fn wait_for(data: &Path, agents: usize) {
    told(fs::write(data.join(WAITS), format!("{agents}\n")));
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
        wait_for(&data, 2);
        assert!(is_on(&data));
        assert_eq!(fs::read_to_string(data.join(WAITS)).unwrap(), "2\n");
        end(&data);
        assert!(!is_on(&data));
        assert_eq!(fs::read_dir(&data).unwrap().count(), 0);
        fs::remove_dir(&data).unwrap();
    }
}
