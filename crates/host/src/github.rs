// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The `gh` command, through which GitHub is asked: whether it can be used, and what kept it from
//! answering.

use std::io::{self, Read as _, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use redshift_agent::{Guide, Health, Standing};
use redshift_core::watch::Heard;
use serde_json::Value;

use crate::login_path::login_path;
use crate::process::find_program;

pub(crate) const NAME: &str = "GitHub CLI";
/// Commands that the user runs in a terminal, as its documentation has them.
pub(crate) const GUIDE: Guide = Guide {
    install: "brew install gh",
    update: "brew upgrade gh",
    sign_in: "gh auth login",
    page: "https://cli.github.com",
};

const LIMIT: Duration = Duration::from_secs(20);
/// GitHub can take long for a merge, and what came of it is not known if `gh` is ended.
const WRITE_LIMIT: Duration = Duration::from_mins(1);
/// Requests of the hour that are left to the user's own commands.
pub(crate) const RESERVE: u64 = 500;
/// Bytes of what `gh` says about an error that are kept.
const MOST_ERROR: u64 = 64 * 1024;
const POLL: Duration = Duration::from_millis(50);
/// Of a user, with room for what GitHub adds to those of a company.
const LONGEST_NAME: usize = 64;
/// What `gh` ends with when it knows no account.
const NO_ACCOUNT: i32 = 4;

/// Why there is no answer of GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// `gh` was not found.
    Missing,
    SignedOut,
    /// It may answer the next time. What was said about it, if anything was.
    NoAnswer(String),
}

impl Trouble {
    /// GitHub was asked too much.
    pub(crate) fn is_limit(&self) -> bool {
        matches!(self, Self::NoAnswer(said) if said.to_lowercase().contains("rate limit"))
    }

    /// What it means for the next question.
    pub(crate) fn heard(&self) -> Heard {
        if self.is_limit() {
            Heard::Limit
        } else {
            Heard::Failure
        }
    }

    /// GitHub answered that there is no such thing, or none that the user may see.
    pub(crate) fn is_gone(&self) -> bool {
        matches!(self, Self::NoAnswer(said) if said.contains("Could not resolve to a "))
    }
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::NoAnswer(error.to_string())
    }
}

impl From<serde_json::Error> for Trouble {
    fn from(error: serde_json::Error) -> Self {
        Self::NoAnswer(error.to_string())
    }
}

/// How `gh` ended.
#[derive(Debug)]
pub(crate) struct Output {
    /// `None` if a signal ended it.
    code: Option<i32>,
    stdout: Vec<u8>,
    pub(crate) stderr: String,
}

impl Output {
    /// What it wrote, if it succeeded.
    pub(crate) fn answer(self) -> Result<Vec<u8>, Trouble> {
        if self.code == Some(0) {
            return Ok(self.stdout);
        }
        let knows_no_account = self.code == Some(NO_ACCOUNT)
            || self.stderr.contains("HTTP 401")
            // Of a remote on GitHub it says this when it has only accounts elsewhere.
            || self.stderr.contains("point to a known GitHub host");
        Err(if knows_no_account {
            Trouble::SignedOut
        } else {
            Trouble::NoAnswer(self.stderr.trim().to_owned())
        })
    }

    /// What it wrote, if that is in JSON, also if it failed.
    pub(crate) fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.stdout).ok()
    }

    /// The answer to a query of several things. Those that GitHub could not tell are null in it,
    /// which `gh` takes for a failure.
    pub(crate) fn answer_in_part(self) -> Result<Value, Trouble> {
        match self.json().filter(|told| told["data"].is_object()) {
            Some(told) => Ok(told),
            None => Ok(serde_json::from_slice(&self.answer()?)?),
        }
    }
}

/// Whether an answer with `rateLimit { remaining }` says that no more is to be asked for a while.
pub(crate) fn nears_limit(answer: &Value) -> bool {
    let left = answer["data"]["rateLimit"]["remaining"].as_u64();
    left.is_some_and(|left| left < RESERVE)
}

/// Runs `gh` in `folder`. An answer of more than `most` bytes is an error.
pub(crate) fn gh(folder: &Path, args: &[&str], most: u64) -> Result<Output, Trouble> {
    gh_told(folder, args, None, most)
}

/// As [`gh`], which reads `input`.
pub(crate) fn gh_told(
    folder: &Path,
    args: &[&str],
    input: Option<&str>,
    most: u64,
) -> Result<Output, Trouble> {
    let gh = find_program("gh", &[]).ok_or(Trouble::Missing)?;
    Ok(run(&gh, folder, args, input, most, LIMIT)?)
}

/// The same for what changes something on GitHub. Only what the user does on a screen comes here.
pub(crate) fn write(args: &[&str]) -> Result<Output, Trouble> {
    let gh = find_program("gh", &[]).ok_or(Trouble::Missing)?;
    let folder = std::env::temp_dir();
    Ok(run(&gh, &folder, args, None, MOST_ERROR, WRITE_LIMIT)?)
}

/// As [`write`], for a `gh` which reads `input`.
pub(crate) fn write_from(args: &[&str], input: &str) -> Result<Output, Trouble> {
    let gh = find_program("gh", &[]).ok_or(Trouble::Missing)?;
    let folder = std::env::temp_dir();
    Ok(run(
        &gh,
        &folder,
        args,
        Some(input),
        MOST_ERROR,
        WRITE_LIMIT,
    )?)
}

fn run(
    gh: &Path,
    folder: &Path,
    args: &[&str],
    input: Option<&str>,
    most: u64,
    limit: Duration,
) -> io::Result<Output> {
    let mut command = Command::new(gh);
    command
        .args(args)
        .current_dir(folder)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.env("PATH", login_path());
    let mut child = command.spawn()?;
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), input.map(str::to_owned)) {
        // If it ends without reading all, its answer says why.
        std::thread::spawn(move || drop(pipe.write_all(input.as_bytes())));
    }
    // One byte more tells that there is more.
    let output = reader(child.stdout.take(), most.saturating_add(1));
    let error = reader(child.stderr.take(), MOST_ERROR);
    let began = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if began.elapsed() > limit {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        std::thread::sleep(POLL);
    };
    let stdout = output.join().unwrap_or_default();
    if stdout.len() as u64 > most {
        return Err(io::Error::from(io::ErrorKind::FileTooLarge));
    }
    Ok(Output {
        code: status.code(),
        stdout,
        stderr: String::from_utf8_lossy(&error.join().unwrap_or_default()).into_owned(),
    })
}

/// Reads on a thread, so that neither pipe fills up while the other is read.
fn reader(
    pipe: Option<impl io::Read + Send + 'static>,
    most: u64,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            // What was read before an error is still of use.
            let _ = pipe.take(most).read_to_end(&mut bytes);
        }
        bytes
    })
}

/// Asks `gh` about itself. `None` if it is not there.
pub(crate) fn health() -> Option<Health> {
    let folder = std::env::temp_dir();
    health_by(&mut |args| gh(&folder, args, MOST_ERROR))
}

fn health_by(ask: &mut dyn FnMut(&[&str]) -> Result<Output, Trouble>) -> Option<Health> {
    let mut answer = |args: &[&str]| ask(args).and_then(Output::answer);
    let version = match answer(&["--version"]) {
        Ok(said) => version(&String::from_utf8_lossy(&said)),
        Err(Trouble::Missing) => return None,
        Err(Trouble::SignedOut | Trouble::NoAnswer(_)) => None,
    };
    let standing = match answer(&["api", "user", "--silent"]) {
        Ok(_) => Standing::Usable,
        Err(Trouble::Missing) => return None,
        Err(Trouble::SignedOut) => Standing::SignedOut,
        Err(Trouble::NoAnswer(_)) => Standing::Unclear,
    };
    Some(Health { version, standing })
}

/// Of `gh version 2.106.0 (2026-11-25)`.
fn version(said: &str) -> Option<String> {
    let version = said
        .strip_prefix("gh version ")?
        .split_whitespace()
        .next()?;
    Some(version.to_owned())
}

/// Whether a remote's address is on GitHub, as far as the address tells: a company's own server can
/// have any name.
pub(crate) fn is_github(address: &str) -> bool {
    let host = host_of(address);
    is_public(&host) || host.ends_with(".ghe.com")
}

/// Who owns the repository at `address`, if that is on github.com itself, whose users all can see.
pub(crate) fn public_owner(address: &str) -> Option<&str> {
    let is_name = |owner: &&str| {
        let allowed = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
        owner.len() <= LONGEST_NAME && owner.chars().all(allowed)
    };
    owner(address)
        .filter(|_| is_public(&host_of(address)))
        .filter(is_name)
}

fn is_public(host: &str) -> bool {
    ["github.com", "ssh.github.com"].contains(&host)
}

fn host_of(address: &str) -> String {
    let host = match address.split_once("://") {
        Some((_, rest)) => rest.split('/').next(),
        // As in `git@github.com:owner/name`.
        None => address.split_once(':').map(|(host, _)| host),
    };
    let host = host.unwrap_or_default().to_lowercase();
    let host = host.rsplit('@').next().unwrap_or_default();
    host.split(':').next().unwrap_or_default().to_owned()
}

/// Who owns the repository at `address`, as in `git@github.com:owner/name.git`.
pub(crate) fn owner(address: &str) -> Option<&str> {
    let (before, _) = address.trim_end_matches('/').rsplit_once('/')?;
    before
        .rsplit(['/', ':'])
        .next()
        .filter(|owner| !owner.is_empty())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use redshift_core::id::new_id;

    use super::*;

    pub(crate) fn output(code: i32, stdout: &str, stderr: &str) -> Output {
        Output {
            code: Some(code),
            stdout: stdout.into(),
            stderr: stderr.to_owned(),
        }
    }

    const NO_NETWORK: &str = "error connecting to api.github.com";

    #[test]
    fn what_kept_gh_from_answering_is_told_apart() {
        let trouble = |code, stderr: &str| output(code, "", stderr).answer().unwrap_err();
        for (code, stderr) in [
            (
                4,
                "To get started with GitHub CLI, please run:  gh auth login",
            ),
            (
                1,
                "HTTP 401: Bad credentials (https://api.github.com/graphql)",
            ),
            (1, "gh: Bad credentials (HTTP 401)"),
            (
                1,
                "none of the git remotes configured for this repository point to a known GitHub host.",
            ),
        ] {
            assert_eq!(trouble(code, stderr), Trouble::SignedOut, "{stderr}");
        }
        assert_eq!(trouble(1, NO_NETWORK), Trouble::NoAnswer(NO_NETWORK.into()));
        assert!(trouble(1, "API rate limit exceeded").is_limit());
        assert!(!trouble(1, NO_NETWORK).is_limit());
        assert_eq!(output(0, "yes", "a warning").answer().unwrap(), b"yes");
    }

    #[test]
    fn the_command_is_run_to_its_end() {
        let folder = std::env::temp_dir().join(format!("redshift-gh-{}", new_id()));
        std::fs::create_dir(&folder).unwrap();
        let program = folder.join("gh");
        std::fs::write(&program, "#!/bin/sh\necho \"$1\"; echo why >&2; exit 4\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let ran = run(&program, &folder, &["word"], None, 100, LIMIT).unwrap();
        assert_eq!((ran.code, &*ran.stdout), (Some(4), &b"word\n"[..]));
        assert_eq!(ran.stderr, "why\n");
        let error = run(&program, &folder, &["word"], None, 2, LIMIT).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_it_reads_is_not_in_its_arguments() {
        let folder = std::env::temp_dir().join(format!("redshift-gh-{}", new_id()));
        std::fs::create_dir(&folder).unwrap();
        let program = folder.join("gh");
        let ran = |script: &str, input: &str| {
            std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
            run(&program, &folder, &["-"], Some(input), MOST_ERROR, LIMIT).unwrap()
        };
        let text = "$HOME `id`\n“é”\n";
        let shown = ran("echo \"$#$1\"; cat", text);
        assert_eq!(shown.stdout, format!("1-\n{text}").as_bytes());
        let long = "x".repeat(1024 * 1024);
        assert_eq!(ran("wc -c | tr -d ' '", &long).stdout, b"1048576\n");
        assert_eq!(ran("exit 4", &long).code, Some(4), "it reads nothing");
        assert_eq!(ran("cat", "").stdout, b"");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn its_state_is_told_as_that_of_an_agent() {
        let found = |user: fn() -> Result<Output, Trouble>| {
            health_by(&mut |args| match args {
                ["--version"] => Ok(output(0, "gh version 2.106.0 (2026-11-25)\nmore\n", "")),
                _ => user(),
            })
        };
        let standing = |user| found(user).map(|health| health.standing);
        assert_eq!(standing(|| Ok(output(0, "", ""))), Some(Standing::Usable));
        assert_eq!(
            standing(|| Ok(output(4, "", ""))),
            Some(Standing::SignedOut)
        );
        assert_eq!(
            standing(|| Ok(output(1, "", NO_NETWORK))),
            Some(Standing::Unclear)
        );
        let health = found(|| Ok(output(0, "", ""))).unwrap();
        assert_eq!(health.version.as_deref(), Some("2.106.0"));
        assert_eq!(health_by(&mut |_| Err(Trouble::Missing)), None);
    }

    #[test]
    fn github_is_told_by_the_address() {
        for address in [
            "https://github.com/o/r.git",
            "https://me@GitHub.com/o/r",
            "git@github.com:o/r.git",
            "ssh://git@ssh.github.com:443/o/r.git",
            "https://shop.ghe.com/o/r",
        ] {
            assert!(is_github(address), "{address}");
        }
        for address in [
            "https://gitlab.com/github.com/r",
            "https://github.com.example.com/o/r",
            "git@example.com:github.com/r",
            "/Users/me/github.com/r",
            "",
        ] {
            assert!(!is_github(address), "{address}");
        }
    }

    #[test]
    fn the_owner_is_told_by_the_address() {
        for address in [
            "https://github.com/alice/shop.git",
            "https://github.com/alice/shop/",
            "git@github.com:alice/shop.git",
            "ssh://git@ssh.github.com:443/alice/shop.git",
        ] {
            assert_eq!(owner(address), Some("alice"), "{address}");
        }
        for address in ["", "shop", "/shop", "origin"] {
            assert_eq!(owner(address), None, "{address}");
        }
        for (address, expected) in [
            ("https://me:secret@github.com/alice/shop.git", Some("alice")),
            ("git@github.com:alice/shop.git", Some("alice")),
            ("https://shop.ghe.com/alice/shop", None),
            ("https://gitlab.com/alice/shop", None),
            ("https://github.com/shop", None),
            ("https://github.com/a?b/shop", None),
            ("https://github.com/../shop", None),
        ] {
            assert_eq!(public_owner(address), expected, "{address}");
        }
    }
}
