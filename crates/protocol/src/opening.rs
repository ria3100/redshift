// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The line that `redshift --connect` says before it carries a connection. Any version reads that of
//! any other, so what is there keeps its name and its meaning.

use redshift_core::id::new_id;
use serde::{Deserialize, Serialize};

const LONGEST_MARK: usize = 64;
/// Of the version of another machine, which may say anything there.
const LONGEST_VERSION: usize = 32;

/// What the host is to an app on another machine. It tells only kinds, nothing of this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Something that this version does not know yet. It is only read.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Serialize)]
struct Opening<'a> {
    state: Standing,
    /// Of the program that says it.
    version: &'a str,
}

/// What another machine said in its line.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Opened {
    pub state: Standing,
    /// Of the Redshift there, if it can be shown.
    #[serde(default, deserialize_with = "shown")]
    pub version: Option<String>,
}

fn shown<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    let version = String::deserialize(from)?;
    let is_plain = version.len() <= LONGEST_VERSION
        && version
            .bytes()
            .all(|it| it.is_ascii_alphanumeric() || b".-+".contains(&it));
    Ok((is_plain && !version.is_empty()).then_some(version))
}

/// What a line says after its mark.
///
/// # Errors
///
/// It is not such a line.
pub fn read(said: &[u8]) -> serde_json::Result<Opened> {
    serde_json::from_slice(said)
}

/// One that nobody can guess.
#[must_use]
pub fn new_mark() -> String {
    new_id().replace('-', "")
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
            let line = line("a1", state, "1.2.3").unwrap();
            assert_eq!(line, expected);
            let version = Some("1.2.3".to_owned());
            assert_eq!(
                read(&line.as_bytes()[3..]).unwrap(),
                Opened { state, version }
            );
        }
    }

    #[test]
    fn a_line_of_a_later_version_can_be_read() {
        let read = |said: &str| read(said.as_bytes()).ok();
        let unknown = |version: Option<&str>| {
            Some(Opened {
                state: Standing::Unknown,
                version: version.map(str::to_owned),
            })
        };
        let later = r#"{"state":"later","version":"9.0.0-b+1","more":[1]}"#;
        assert_eq!(read(later), unknown(Some("9.0.0-b+1")));
        for version in ["", "a b", "\\u001b[1m", &"1".repeat(33)] {
            let said = format!(r#"{{"state":"later","version":"{version}"}}"#);
            assert_eq!(read(&said), unknown(None), "{version:?}");
        }
        assert_eq!(read(r#"{"state":"later"}"#), unknown(None));
        assert_eq!(read("missing"), None);
    }

    #[test]
    fn a_mark_is_one_plain_word() {
        assert!(is_mark(&new_mark()) && new_mark() != new_mark());
        assert!(is_mark("a") && is_mark(&"aZ09".repeat(16)));
        for mark in ["", "a b", "a\n", "--host", "é", &"a".repeat(65)] {
            assert!(!is_mark(mark), "{mark:?}");
        }
    }
}
