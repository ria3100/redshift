// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user can give along with a report of a problem. They see all of it and copy it; the app
//! sends it nowhere.

use std::fmt::Write as _;
use std::time::Duration;

use redshift_protocol::contract::ReportSnapshot;
use redshift_protocol::message::FoundAgent;

use crate::log::{Past, Version};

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
    /// `system` is the version of macOS, and `past` is the log since [`LOOKS_BACK`].
    pub(crate) fn new(
        system: &Version,
        language: &str,
        host: Option<&Host<'_>>,
        past: &Past,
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
            log: log(past),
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

fn log(past: &Past) -> String {
    let all = past.lines.len();
    let last = &past.lines[all.saturating_sub(MOST)..];
    let count = match last.len() {
        0 => "nothing".to_owned(),
        shown if shown < all || past.is_cut => format!("the last {shown} lines"),
        shown => lines(shown),
    };
    let mut text = format!("Log, last {HOURS} hours ({count})\n");
    if past.left_out > 0 {
        let _ = writeln!(text, "{} left out", lines(past.left_out));
    }
    for line in last {
        let _ = writeln!(text, "{line}");
    }
    text
}

fn lines(count: usize) -> String {
    match count {
        1 => "1 line".into(),
        _ => format!("{count} lines"),
    }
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

    fn past(count: usize) -> Past {
        Past {
            lines: (0..count).map(|number| format!("line {number}")).collect(),
            ..Past::default()
        }
    }

    fn report(host: Option<&Host<'_>>, count: usize) -> Report {
        Report::new(&Version::of("26.3"), "ja", host, &past(count))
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
        let expected = "(the last 200 lines)\nline 50\n";
        assert!(
            text.contains(expected) && text.ends_with("line 249\n"),
            "{text}"
        );
    }

    #[test]
    fn what_is_not_in_it_is_told_as_a_number() {
        let text = |left_out, is_cut| {
            log(&Past {
                left_out,
                is_cut,
                ..past(2)
            })
        };
        assert!(text(1, false).contains("(2 lines)\n1 line left out\nline 0\n"));
        assert!(text(3, true).contains("(the last 2 lines)\n3 lines left out\nline 0\n"));
    }

    /// From the files to the text that the user copies.
    #[test]
    fn nothing_that_somebody_wrote_into_the_log_is_in_the_report() {
        use std::time::{Duration, UNIX_EPOCH};
        let folder = std::env::temp_dir().join(format!("redshift-report-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let time = "2027-01-01T00:00:01.000Z";
        let text = format!(
            "{time} 7 ended\n\
             Please look at the login page\n\
             {time} 7 could-not what=rm -rf build\n\
             {time} 7 could-not what=/Users/jane/shop\n\
             {time} 7 host is=janes-mac.local\n"
        );
        std::fs::write(folder.join("app-2027-01-01.log"), text).unwrap();
        let noted = crate::log::since(&folder, UNIX_EPOCH + Duration::from_hours(499_656));
        std::fs::remove_dir_all(&folder).unwrap();
        let text = Report::new(&Version::of("26.3"), "en", None, &noted).text();
        assert!(
            text.ends_with(&format!("(1 line)\n4 lines left out\n{time} app 7 ended\n")),
            "{text}"
        );
        for word in ["login", "rm ", "Users", "shop", "jane"] {
            assert!(!text.contains(word), "{word}: {text}");
        }
    }

    #[test]
    fn the_page_that_opens_is_told_nothing() {
        assert!(crate::address::can_open(PAGE));
        let (_, query) = PAGE.split_once('?').unwrap();
        assert_eq!(query, "template=bug_report.yml");
    }
}
