// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The line that `redshift --connect` says before it carries a connection. Any version reads that of
//! any other, so what is there keeps its name and its meaning.

use serde::Serialize;

const LONGEST_MARK: usize = 64;

/// What the host is to an app on another machine. It tells only kinds, nothing of this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Standing {
    /// The host greets; all that follows is the connection.
    Ready,
    /// The user lets no other machine connect.
    Off,
    /// The user stopped the host.
    Stopped,
    /// There is no host yet, but its keeper runs.
    Starting,
    /// There is no host, and nothing that starts one. The user has to log in there.
    Absent,
    /// The host is of another build.
    OtherBuild,
    /// The host does not answer.
    Silent,
    /// What the host runs wants to connect to it.
    FromHost,
    /// The connection comes from the host's own machine.
    SameMachine,
    /// It did not come through Remote Login.
    NotRemote,
    /// The host refused it, and it cannot be told why.
    Refused,
}

#[derive(Debug, Serialize)]
struct Opening<'a> {
    state: Standing,
    /// Of the program that says it.
    version: &'a str,
}

/// Whether `mark` can begin the line. Who connects makes one up, to tell the line from what the login
/// shell says before.
#[must_use]
pub fn is_mark(mark: &str) -> bool {
    (1..=LONGEST_MARK).contains(&mark.len()) && mark.bytes().all(|it| it.is_ascii_alphanumeric())
}

/// The line, with its end.
///
/// # Errors
///
/// It cannot be written as JSON.
pub fn line(mark: &str, state: Standing, version: &str) -> serde_json::Result<String> {
    let opening = serde_json::to_string(&Opening { state, version })?;
    Ok(format!("{mark} {opening}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_stays_as_it_is() {
        for (state, name) in [
            (Standing::Ready, "ready"),
            (Standing::Off, "off"),
            (Standing::Stopped, "stopped"),
            (Standing::Starting, "starting"),
            (Standing::Absent, "absent"),
            (Standing::OtherBuild, "otherBuild"),
            (Standing::Silent, "silent"),
            (Standing::FromHost, "fromHost"),
            (Standing::SameMachine, "sameMachine"),
            (Standing::NotRemote, "notRemote"),
            (Standing::Refused, "refused"),
        ] {
            let expected = format!("a1 {{\"state\":\"{name}\",\"version\":\"1.2.3\"}}\n");
            assert_eq!(line("a1", state, "1.2.3").unwrap(), expected);
        }
    }

    #[test]
    fn a_mark_is_one_plain_word() {
        assert!(is_mark("a") && is_mark(&"aZ09".repeat(16)));
        for mark in ["", "a b", "a\n", "--host", "é", &"a".repeat(65)] {
            assert!(!is_mark(mark), "{mark:?}");
        }
    }
}
