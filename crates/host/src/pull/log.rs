// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The end of the log of a failed check that ran in GitHub Actions.

use std::rc::Rc;

use redshift_core::pull::PullRef;
use redshift_core::text::{plain_output, visible};

use super::Ask;
use crate::checks::{Check, Outcome};
use crate::github::{Output, Trouble};

/// Bytes of a log that are read. One of a large project had 8 MB.
pub(crate) const MOST_BYTES: u64 = 64 * 1024 * 1024;
const MOST_LINES: usize = 200;
/// Characters of a line that are shown.
const MOST_LINE: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Log {
    Reading,
    Read(Rc<Excerpt>),
    Failed(Trouble),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Excerpt {
    pub(crate) text: String,
    /// Not all of the log is here.
    pub(crate) is_cut: bool,
}

/// The ID of the job, if the check failed and its log can be read.
pub(crate) fn job_of<'a>(check: &'a Check, pull: &PullRef) -> Option<&'a str> {
    let address = check.url.strip_prefix("https://")?;
    let mut parts = address.split(['?', '#']).next()?.split('/');
    let mut next_is = |expected: &str| {
        let part = parts.next();
        part.is_some_and(|part| part.eq_ignore_ascii_case(expected))
    };
    let (owner, name) = pull.repository.split_once('/')?;
    let is_here = next_is(&pull.host)
        && next_is(owner)
        && next_is(name)
        && next_is("actions")
        && next_is("runs");
    let (_run, job_word, job) = (parts.next()?, parts.next()?, parts.next()?);
    let is_job = job_word == "job" && !job.is_empty() && job.bytes().all(|b| b.is_ascii_digit());
    (is_here && is_job && check.outcome == Outcome::Failed).then_some(job)
}

pub(crate) fn read(ask: Ask<'_>, pull: &PullRef, job: &str) -> Result<Excerpt, Trouble> {
    let repository = format!("{}/{}", pull.host, pull.repository);
    let args = [
        "run",
        "view",
        "--job",
        job,
        "-R",
        &repository,
        "--log-failed",
    ];
    let log = ask(&args).and_then(Output::answer)?;
    Ok(excerpt(&String::from_utf8_lossy(&log)))
}

/// Ends with the last error, as what cleans up after it can be long.
fn excerpt(log: &str) -> Excerpt {
    let lines: Vec<&str> = log.lines().map(said).collect();
    let last_error = lines.iter().rposition(|line| line.starts_with("##[error]"));
    let end = last_error.map_or(lines.len(), |last| last + 1);
    let mut shown: Vec<String> = (lines[..end].iter().rev())
        .filter_map(|line| shown(line))
        .take(MOST_LINES + 1)
        .collect();
    let is_cut = shown.len() > MOST_LINES || end < lines.len();
    shown.truncate(MOST_LINES);
    shown.reverse();
    Excerpt {
        text: shown.join("\n"),
        is_cut,
    }
}

/// A line without the job, the step and the time, which `gh` and GitHub put before it.
fn said(line: &str) -> &str {
    let line = line.splitn(3, '\t').last().unwrap_or(line);
    let line = line.trim_start_matches('\u{FEFF}');
    match line.split_once(' ') {
        Some((time, rest)) if time.ends_with('Z') && super::seconds_of(time).is_some() => rest,
        _ => line,
    }
}

/// `None` for a line that only tells GitHub how to show the others.
fn shown(line: &str) -> Option<String> {
    let (before, line) = match line.strip_prefix("##[").and_then(|it| it.split_once(']')) {
        Some(("error", rest)) => ("Error: ", rest),
        Some(("warning", rest)) => ("Warning: ", rest),
        Some(("group" | "section" | "notice" | "debug", rest)) => ("", rest),
        Some(_) => return None,
        None => ("", line),
    };
    let plain = plain_output(line);
    let kept: String = plain.chars().take(MOST_LINE).collect();
    let cut = if kept.len() < plain.len() { "…" } else { "" };
    Some(format!("{before}{}{cut}", visible(&kept)))
}

#[cfg(test)]
mod tests {
    use super::super::tests::pull_ref;
    use super::*;
    use crate::github::tests::output;

    fn check(url: &str, outcome: Outcome) -> Check {
        Check {
            name: "test".into(),
            url: url.into(),
            run: String::new(),
            outcome,
            required: false,
        }
    }

    #[test]
    fn only_a_failed_job_of_the_repository_has_a_log() {
        let job = |url: &str, outcome| {
            let check = check(url, outcome);
            job_of(&check, &pull_ref(1)).map(str::to_owned)
        };
        let here = "https://github.com/O/r/actions/runs/1/job/23";
        assert_eq!(job(here, Outcome::Failed).as_deref(), Some("23"));
        let with_query = format!("{here}?pr=1");
        assert_eq!(job(&with_query, Outcome::Failed).as_deref(), Some("23"));
        for outcome in [Outcome::Passed, Outcome::Held, Outcome::Pending] {
            assert_eq!(job(here, outcome), None);
        }
        for url in [
            "",
            "https://ci.example/o/r/actions/runs/1/job/23",
            "https://github.com/o/other/actions/runs/1/job/23",
            "https://github.com/o/r/actions/runs/1",
            "https://github.com/o/r/actions/runs/1/job/--web",
            "https://github.com/o/r/actions/runs/1/job/",
        ] {
            assert_eq!(job(url, Outcome::Failed), None, "{url}");
        }
    }

    #[test]
    fn a_log_is_asked_for_without_changing_anything() {
        let mut asked = Vec::new();
        let read = read(
            &mut |args| {
                asked.push(args.join(" "));
                Ok(output(0, "j\ts\tx\n", ""))
            },
            &pull_ref(1),
            "23",
        );
        assert_eq!(read.unwrap().text, "x");
        assert_eq!(asked, ["run view --job 23 -R github.com/o/r --log-failed"]);
    }

    #[test]
    fn a_log_is_shown_without_what_is_only_for_github() {
        let log = "j\tUNKNOWN STEP\t\u{FEFF}2026-12-11T18:14:00.8632863Z ##[group]Run a\n\
            j\ts\t2026-12-11T18:14:00.8632863Z \u{1B}[31mred\u{1B}[0m\ta\u{202E}b\n\
            j\ts\t2026-12-11T18:14:00.8632863Z ##[endgroup]\n\
            j\ts\tZ is no time\n\
            j\ts\t2026-12-11T18:14:00.8632863Z ##[error]Exit code 1.\n\
            j\ts\t2026-12-11T18:14:00.8632863Z Cleaning up\n";
        let read = excerpt(log);
        assert_eq!(
            read.text,
            "Run a\nred\ta⟨U+202E⟩b\nZ is no time\nError: Exit code 1."
        );
        assert!(read.is_cut, "what came after the error is left out");
    }

    #[test]
    fn a_long_log_ends_with_the_error() {
        let lines = |count: usize| {
            let lines = (0..count).map(|n| format!("j\ts\t{n}\n"));
            lines.collect::<Vec<_>>().concat()
        };
        let log = format!("{}j\ts\t##[error]here\n{}", lines(300), lines(300));
        let read = excerpt(&log);
        assert_eq!(read.text.lines().count(), MOST_LINES);
        assert!(read.text.ends_with("299\nError: here") && read.is_cut);

        let read = excerpt(&lines(201));
        assert!(read.text.starts_with("1\n") && read.text.ends_with("\n200") && read.is_cut);
        let read = excerpt(&lines(200));
        assert!(read.text.starts_with("0\n") && !read.is_cut);
        assert_eq!(excerpt("").text, "");

        let read = excerpt(&format!("j\ts\t{}\n", "あ".repeat(MOST_LINE + 1)));
        assert_eq!(read.text.chars().count(), MOST_LINE + 1);
        assert!(read.text.ends_with("あ…"));
    }
}
