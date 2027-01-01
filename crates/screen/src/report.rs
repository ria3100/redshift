// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user can give along with a report of a problem. They see all of it and copy it; the app
//! sends it nowhere.

use std::fmt::Write as _;
use std::time::Duration;

use redshift_protocol::contract::ReportSnapshot;
use redshift_protocol::message::FoundAgent;

use crate::log::Version;

/// Where the user puts it. Nothing of the report is in the address, as that would send it.
pub const PAGE: &str = "https://github.com/ria3100/redshift/issues/new?template=bug_report.yml";

/// How far back the log goes.
const HOURS: u32 = 24;
/// Lines of the log, the last ones.
const MOST: usize = 200;

pub(crate) const LOOKS_BACK: Duration = Duration::from_hours(HOURS as u64);

/// What only the host knows, if there is a connection.
pub(crate) struct Host<'a> {
    pub(crate) version: &'a Version,
    pub(crate) is_silent: bool,
    pub(crate) agents: &'a [FoundAgent],
}

pub(crate) struct Report {
    /// All but the log.
    about: String,
    log: String,
    has_log: bool,
}

impl Report {
    /// `system` is the version of macOS, and `lines` are all of the log since [`LOOKS_BACK`].
    pub(crate) fn new(
        system: &Version,
        language: &str,
        host: Option<&Host<'_>>,
        lines: &[String],
    ) -> Self {
        let app = Version::of(env!("CARGO_PKG_VERSION"));
        let (host, agents) = match host {
            Some(host) => {
                let silent = if host.is_silent {
                    ", does not answer"
                } else {
                    ""
                };
                (format!("{}{silent}", host.version), agents(host.agents))
            }
            None => ("not connected".into(), "unknown".into()),
        };
        Self {
            about: format!(
                "Redshift {app}\nmacOS {system}, {language}\nHost: {host}\nAgents: {agents}\n"
            ),
            log: log(lines),
            has_log: true,
        }
    }

    pub(crate) fn has_log(&self) -> bool {
        self.has_log
    }

    pub(crate) fn include_log(&mut self, on: bool) {
        self.has_log = on;
    }

    /// What the user sees, and what is copied.
    pub(crate) fn text(&self) -> String {
        if self.has_log {
            format!("{}\n{}", self.about, self.log)
        } else {
            self.about.clone()
        }
    }

    pub(crate) fn snapshot(&self) -> ReportSnapshot {
        ReportSnapshot {
            text: self.text(),
            has_log: self.has_log,
            hours: HOURS,
        }
    }
}

fn agents(found: &[FoundAgent]) -> String {
    let one = |agent: &FoundAgent| {
        let name = &agent.name;
        match &agent.version {
            _ if agent.is_missing => format!("{name} not found"),
            Some(version) => format!("{name} {}", Version::of(version)),
            None => format!("{name} unknown"),
        }
    };
    let all: Vec<String> = found.iter().map(one).collect();
    all.join(", ")
}

fn log(lines: &[String]) -> String {
    let all = lines.len();
    let last = &lines[all.saturating_sub(MOST)..];
    let count = match last.len() {
        0 => "nothing".to_owned(),
        shown if shown < all => format!("the last {shown} of {all} lines"),
        1 => "1 line".to_owned(),
        shown => format!("{shown} lines"),
    };
    let mut text = format!("Log, last {HOURS} hours ({count})\n");
    for line in last {
        let _ = writeln!(text, "{line}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str, version: Option<&str>, is_missing: bool) -> FoundAgent {
        FoundAgent {
            name: name.into(),
            version: version.map(str::to_owned),
            is_missing,
        }
    }

    fn lines(count: usize) -> Vec<String> {
        (0..count).map(|number| format!("line {number}")).collect()
    }

    fn report(host: Option<&Host<'_>>, count: usize) -> Report {
        Report::new(&Version::of("26.3"), "ja", host, &lines(count))
    }

    #[test]
    fn it_tells_the_versions_and_the_log() {
        let agents = [
            found("Claude Code", Some("2.1.358 (/Users/me)"), false),
            found("Codex", None, true),
            found("Antigravity", None, false),
        ];
        let host = Host {
            version: &Version::of("0.1.0"),
            is_silent: false,
            agents: &agents,
        };
        let app = env!("CARGO_PKG_VERSION");
        let expected = format!(
            "Redshift {app}\nmacOS 26.3, ja\nHost: 0.1.0\n\
             Agents: Claude Code 2.1.358, Codex not found, Antigravity unknown\n\n\
             Log, last 24 hours (2 lines)\nline 0\nline 1\n"
        );
        assert_eq!(report(Some(&host), 2).text(), expected);
        let silent = Host {
            is_silent: true,
            ..host
        };
        let text = report(Some(&silent), 0).text();
        assert!(text.contains("\nHost: 0.1.0, does not answer\n"), "{text}");
        assert!(text.ends_with("Log, last 24 hours (nothing)\n"), "{text}");
    }

    #[test]
    fn without_a_host_there_is_still_the_rest() {
        let text = report(None, 1).text();
        assert!(
            text.contains("\nHost: not connected\nAgents: unknown\n"),
            "{text}"
        );
        assert!(text.ends_with("(1 line)\nline 0\n"), "{text}");
    }

    #[test]
    fn of_a_long_log_the_last_lines_are_shown() {
        assert!(report(None, MOST).text().contains("(200 lines)\nline 0\n"));
        let text = report(None, MOST + 50).text();
        let expected = "(the last 200 of 250 lines)\nline 50\n";
        assert!(
            text.contains(expected) && text.ends_with("line 249\n"),
            "{text}"
        );
    }

    #[test]
    fn the_page_that_opens_is_told_nothing() {
        assert!(crate::address::can_open(PAGE));
        let (_, query) = PAGE.split_once('?').unwrap();
        assert_eq!(query, "template=bug_report.yml");
    }
}
