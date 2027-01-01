// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `redshift host …` in a terminal: how the host is, stopping it, and having it go on without a window
//! for other machines to connect. It starts no host itself: the keeper does.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use redshift_os::process::own_program;
use serde::Serialize;

use crate::admit::{self, Lock};
use crate::registration::{self, Standing};
use redshift_i18n as i18n;
use redshift_protocol::contract::{Sharing, SharingState};
use redshift_protocol::envelope::{FROM_SCREEN, TO_SCREEN};
use redshift_protocol::link::{Heard, Link};
use redshift_protocol::marks::{self, rest};
use redshift_protocol::message::{FromScreen, Shown, Speaks, ToScreen};
use redshift_protocol::place;
use redshift_protocol::reach::{self, Peer, Reached, Refusal};

/// For the host to answer.
const PATIENCE: Duration = Duration::from_secs(10);
/// For it to end its work.
const END_PATIENCE: Duration = Duration::from_secs(60);
const END_POLL: Duration = Duration::from_millis(50);
/// For macOS to start the keeper, which it may be asked three times.
const SHARE_PATIENCE: Duration = Duration::from_secs(70);
/// For the keeper to start the host, which may just have failed to.
const START_PATIENCE: Duration = Duration::from_secs(30);
const START_POLL: Duration = Duration::from_millis(250);
/// macOS takes this and the value after it for the program's language.
const LANGUAGES_ARGUMENT: &str = "-AppleLanguages";

const DONE: i32 = 0;
const FAILED: i32 = 1;
const MISUSED: i32 = 2;
const NOT_RUNNING: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    Status(Form),
    Start,
    Stop { now: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Text,
    Json,
}

fn order(arguments: impl IntoIterator<Item = OsString>) -> Option<Order> {
    let mut words = Vec::new();
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        if argument == LANGUAGES_ARGUMENT {
            arguments.next();
        } else {
            words.push(argument.into_string().ok()?);
        }
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["status"] => Some(Order::Status(Form::Text)),
        ["status", "--json"] => Some(Order::Status(Form::Json)),
        ["start"] if cfg!(debug_assertions) => Some(Order::Start),
        ["stop"] => Some(Order::Stop { now: false }),
        ["stop", "--now"] => Some(Order::Stop { now: true }),
        _ => None,
    }
}

/// What there is in place of the host.
enum Found {
    Nothing,
    Host(Asked),
    /// Of another build or version. `working` is how many agents do, if it says so.
    Other {
        host: Peer,
        working: Option<usize>,
    },
    /// It runs, but does not talk to this process.
    Silent,
    /// Something that is not Redshift.
    Stranger,
}

struct Asked {
    host: Peer,
    version: String,
    link: Link<FromScreen>,
    heard: Receiver<Heard<ToScreen<Shown>>>,
}

impl Asked {
    /// What it says next. `None` if it does not, or not in time.
    fn next(&self) -> Option<ToScreen<Shown>> {
        self.next_within(PATIENCE)
    }

    fn next_within(&self, patience: Duration) -> Option<ToScreen<Shown>> {
        match self.hear(patience) {
            Some(Heard::Message(message)) => Some(message),
            _ => None,
        }
    }

    /// `None` if nothing comes in time that is for this process.
    fn hear(&self, patience: Duration) -> Option<Heard<ToScreen<Shown>>> {
        let until = Instant::now() + patience;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.heard.recv_timeout(left) {
                Ok(Heard::Part) => {}
                heard => return heard.ok(),
            }
        }
    }
}

fn find() -> Found {
    let reached = match reach::connect() {
        Ok(reached) => reached,
        Err(Refusal::NoHost(_)) => return Found::Nothing,
        Err(Refusal::Stranger(None)) => return Found::Stranger,
        Err(Refusal::Stranger(Some(host))) => {
            let working = None;
            return Found::Other { host, working };
        }
    };
    let trusts = reached.trusts();
    let Reached { stream, host, .. } = reached;
    let (hear, heard) = channel();
    let limits = (FROM_SCREEN, TO_SCREEN);
    let Ok(link) = Link::new(&stream, limits, None, trusts, move |what| {
        drop(hear.send(what));
    }) else {
        return Found::Silent;
    };
    let mut asked = Asked {
        host,
        version: String::new(),
        link,
        heard,
    };
    loop {
        let message = match asked.hear(PATIENCE) {
            Some(Heard::Message(message)) => Some(message),
            // Any version can read what comes before it lets a screen in.
            Some(Heard::Unreadable) => {
                let host = asked.host;
                return Found::Other {
                    host,
                    working: None,
                };
            }
            _ => None,
        };
        match message {
            Some(ToScreen::Greet { key }) => asked.link.send(FromScreen::Hello {
                speaks: Speaks::own(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
                language: i18n::language().to_owned(),
                key,
            }),
            Some(ToScreen::Welcome {
                speaks,
                version,
                working,
                ..
            }) => {
                if Speaks::own().understands(&speaks) {
                    asked.version = version;
                    return Found::Host(asked);
                }
                let working = Some(working);
                let host = asked.host;
                return Found::Other { host, working };
            }
            Some(_) => {}
            None if asked.host.is_running() => return Found::Silent,
            None => return Found::Nothing,
        }
    }
}

/// Does what the arguments after `host` say, and returns the exit code.
pub fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    match order(arguments) {
        Some(Order::Status(form)) => status(form),
        Some(Order::Start) => start(),
        Some(Order::Stop { now }) => stop(now),
        None => {
            complain(&tr!("host-command-usage"));
            if cfg!(debug_assertions) {
                complain(&tr!("host-command-usage-start"));
            }
            MISUSED
        }
    }
}

/// `--json`. What is not known is left out.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    is_running: bool,
    /// The user stopped it in this login.
    is_stopped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    program: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    is_other_build: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    sharing: Option<Shared>,
    #[serde(flatten)]
    report: Option<Counts>,
    /// Of another build: agents that run, whether they work or not.
    #[serde(skip_serializing_if = "Option::is_none")]
    agents: Option<usize>,
}

#[derive(Debug, Default, Serialize)]
struct Counts {
    screens: usize,
    working: usize,
    runs: usize,
    stays: Vec<String>,
    /// What runs in each shell in which something does.
    shells: Vec<String>,
}

/// Whether other machines can connect.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Shared {
    on: bool,
    /// Only the host knows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<&'static str>,
    #[serde(skip)]
    note: Option<String>,
}

impl Shared {
    fn told(sharing: &Sharing) -> Self {
        let (state, note) = match sharing.state {
            SharingState::Ready => ("ready", None),
            SharingState::Preparing => ("preparing", Some(tr!("settings-sharing-preparing"))),
            SharingState::NeedsApproval => {
                ("needsApproval", Some(tr!("settings-sharing-approval")))
            }
            SharingState::Failed => ("failed", Some(tr!("settings-sharing-failed"))),
            SharingState::Kept => ("kept", Some(tr!("settings-sharing-kept"))),
            SharingState::Missing => ("missing", Some(tr!("settings-sharing-missing"))),
        };
        Self {
            on: sharing.on,
            state: Some(state),
            note,
        }
    }

    /// Without a host that says it.
    fn noted() -> Option<Self> {
        cfg!(debug_assertions).then(|| Self {
            on: marks::is_shared(),
            state: None,
            note: None,
        })
    }
}

fn status(form: Form) -> i32 {
    let status = match find() {
        Found::Nothing => Status {
            is_stopped: rest::is_on(&place::store()),
            sharing: Shared::noted(),
            ..Status::default()
        },
        Found::Other { host, .. } => Status {
            is_running: true,
            program: Some(host.program().to_owned()),
            is_other_build: true,
            agents: Some(marks::running_agents()),
            sharing: Shared::noted(),
            ..Status::default()
        },
        Found::Host(asked) => {
            asked.link.send(FromScreen::AskReport);
            let Some(ToScreen::Report { report }) = asked.next() else {
                return no_answer();
            };
            Status {
                is_running: true,
                program: Some(asked.host.program().to_owned()),
                version: Some(asked.version),
                sharing: report.sharing.as_ref().map(Shared::told),
                report: Some(Counts {
                    screens: report.screens,
                    working: report.work.agents,
                    runs: report.work.runs.len(),
                    shells: report.work.in_shells(),
                    stays: report.work.stays,
                }),
                ..Status::default()
            }
        }
        Found::Silent => return no_answer(),
        Found::Stranger => return stranger(),
    };
    match form {
        Form::Text => say(&described(&status)),
        Form::Json => match serde_json::to_string(&status) {
            Ok(json) => say(&json),
            Err(error) => {
                complain(&error.to_string());
                return FAILED;
            }
        },
    }
    if status.is_running { DONE } else { NOT_RUNNING }
}

fn described(status: &Status) -> String {
    let is_shared = status.sharing.as_ref().is_some_and(|sharing| sharing.on);
    let mut lines = Vec::new();
    if !status.is_running {
        lines.push(tr!("host-status-none"));
        if is_shared && status.is_stopped {
            lines.push(tr!("host-status-rests", program = typed_program()));
        }
    }
    if let Some(version) = &status.version {
        lines.push(tr!("host-status-running", version = version.as_str()));
    } else if let Some(program) = &status.program {
        let program = program.display().to_string();
        lines.push(tr!("host-status-other", program = program));
    }
    if let Some(report) = &status.report {
        lines.push(tr!("host-status-screens", count = report.screens));
        lines.push(tr!("host-status-working", count = report.working));
        lines.push(tr!(
            "host-status-runs",
            count = report.runs + report.stays.len()
        ));
        if !report.shells.is_empty() {
            lines.push(tr!(
                "host-status-shells",
                count = report.shells.len(),
                names = report.shells.join(", ")
            ));
        }
    }
    if let Some(agents) = status.agents {
        lines.push(tr!("host-status-agents", count = agents));
    }
    if let Some(sharing) = &status.sharing {
        lines.push(if sharing.on {
            tr!("host-status-shared")
        } else {
            tr!("host-status-not-shared")
        });
        lines.extend(sharing.note.clone());
    }
    if status.is_running {
        lines.push(if is_shared {
            tr!("host-status-stop-shared", program = typed_program())
        } else {
            tr!("host-status-stop", program = typed_program())
        });
    }
    lines.join("\n")
}

/// This program, as it can be typed.
fn typed_program() -> String {
    let program = own_program().map_or_else(|_| "redshift".into(), |own| own.display().to_string());
    quoted(&program)
}

/// As it can be typed into a shell.
fn quoted(path: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/._-".contains(c);
    if path.chars().all(is_plain) {
        path.to_owned()
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

/// Has the host go on without a window, now and after each login.
fn start() -> i32 {
    // Without a host nobody else refuses it.
    if admit::is_from_host(&place::data()) {
        return no_answer();
    }
    let start = Instant::now();
    loop {
        match find() {
            Found::Nothing if is_free() => return start_without_host(),
            // A host starts or ends.
            Found::Nothing if start.elapsed() < PATIENCE => std::thread::sleep(END_POLL),
            Found::Nothing | Found::Silent => return no_answer(),
            Found::Stranger => return stranger(),
            Found::Other { host, .. } => {
                let program = host.program().display().to_string();
                complain(&tr!("host-status-other", program = program));
                return FAILED;
            }
            Found::Host(asked) => return start_with(&asked),
        }
    }
}

/// Whether nobody has the lock of the data.
fn is_free() -> bool {
    let data = place::data();
    !data.exists() || matches!(Lock::try_take(&data), Ok(Some(_)))
}

fn start_with(asked: &Asked) -> i32 {
    complain(&tr!("settings-sharing-preparing"));
    asked.link.send(FromScreen::Share);
    let Some(ToScreen::Report { report }) = asked.next_within(SHARE_PATIENCE) else {
        return no_answer();
    };
    match report.sharing.map(|sharing| sharing.state) {
        Some(SharingState::Ready) => started(),
        Some(SharingState::NeedsApproval) => needs_approval(),
        Some(SharingState::Missing) => {
            complain(&tr!("settings-sharing-missing"));
            FAILED
        }
        _ => not_turned_on(),
    }
}

/// The keeper starts the host once the mark is gone that the user stopped it. That is taken away only
/// when there is a keeper, and does not come back: a host that starts late is wanted, too.
fn start_without_host() -> i32 {
    complain(&tr!("settings-sharing-preparing"));
    if let Err(error) = registration::turn_own(true) {
        complain(&error);
    }
    let needs_approval = match registration::own_standing() {
        Ok(Standing::Done) => false,
        Ok(Standing::NeedsApproval) => true,
        Ok(Standing::Missing) => {
            complain(&tr!("settings-sharing-missing"));
            return FAILED;
        }
        Ok(Standing::Off) | Err(_) => return not_turned_on(),
    };
    if let Ok(Some(_lock)) = Lock::try_take(&place::data()) {
        rest::end(&place::store());
    }
    if needs_approval {
        return self::needs_approval();
    }
    let start = Instant::now();
    while start.elapsed() < START_PATIENCE {
        if let Found::Host(_) = find() {
            return started();
        }
        std::thread::sleep(START_POLL);
    }
    complain(&tr!("host-start-none"));
    FAILED
}

fn started() -> i32 {
    say(&tr!("host-start-done"));
    say(&tr!("host-start-undo", program = typed_program()));
    DONE
}

fn needs_approval() -> i32 {
    complain(&tr!("settings-sharing-approval"));
    complain(&tr!("host-start-approval"));
    FAILED
}

fn not_turned_on() -> i32 {
    complain(&tr!("host-start-failed"));
    FAILED
}

fn stop(now: bool) -> i32 {
    let start = Instant::now();
    loop {
        match find() {
            Found::Nothing if keep_stopped() => {
                say(&tr!("host-status-none"));
                return DONE;
            }
            // A host starts or ends.
            Found::Nothing if start.elapsed() < PATIENCE => std::thread::sleep(END_POLL),
            Found::Nothing => return no_answer(),
            found => return stop_found(found, now),
        }
    }
}

/// Has a keeper start no host either. Returns whether nobody had the lock.
fn keep_stopped() -> bool {
    let data = place::data();
    if !data.exists() {
        return true;
    }
    match Lock::try_take(&data) {
        Ok(None) => false,
        Ok(Some(_lock)) => {
            rest::begin_unclaimed(&place::store());
            true
        }
        Err(error) => {
            complain(&error.to_string());
            true
        }
    }
}

fn stop_found(found: Found, now: bool) -> i32 {
    match found {
        Found::Nothing => DONE,
        Found::Other { host, working } => {
            let count = working.unwrap_or_else(marks::running_agents);
            if count > 0 && !now {
                let is_known = working.is_some();
                complain(&if is_known {
                    tr!("host-stop-working", count = count)
                } else {
                    tr!("host-stop-running", count = count)
                });
                return FAILED;
            }
            host.end();
            await_end(&host)
        }
        Found::Host(asked) => {
            asked.link.send(FromScreen::Stop { now });
            match asked.next() {
                Some(ToScreen::Report { report }) => {
                    let work = report.work;
                    if work.agents > 0 {
                        complain(&tr!("host-stop-working", count = work.agents));
                    }
                    if !work.runs.is_empty() {
                        complain(&tr!("host-stop-runs", count = work.runs.len()));
                    }
                    if !work.shells.is_empty() {
                        complain(&tr!(
                            "host-stop-shells",
                            count = work.shells.len(),
                            names = work.in_shells().join(", ")
                        ));
                    }
                    if work.has_others {
                        complain(&tr!("host-stop-others"));
                    }
                    FAILED
                }
                Some(ToScreen::Stopped) => await_end(&asked.host),
                _ if !asked.host.is_running() => await_end(&asked.host),
                _ => no_answer(),
            }
        }
        Found::Silent => no_answer(),
        Found::Stranger => stranger(),
    }
}

fn await_end(host: &Peer) -> i32 {
    let start = Instant::now();
    while host.is_running() {
        if start.elapsed() > END_PATIENCE {
            complain(&tr!("host-stop-slow"));
            return FAILED;
        }
        std::thread::sleep(END_POLL);
    }
    say(&tr!("host-stop-done"));
    DONE
}

fn no_answer() -> i32 {
    complain(&tr!("host-command-refused"));
    FAILED
}

fn stranger() -> i32 {
    complain(&tr!("host-stranger-message"));
    FAILED
}

/// Whoever reads it may be gone.
fn say(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn complain(text: &str) {
    let _ = writeln!(std::io::stderr(), "{text}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_words_are_taken() {
        let order = |words: &str| order(words.split_whitespace().map(OsString::from));
        assert_eq!(order("status"), Some(Order::Status(Form::Text)));
        assert_eq!(order("status --json"), Some(Order::Status(Form::Json)));
        assert_eq!(order("stop"), Some(Order::Stop { now: false }));
        assert_eq!(order("stop --now"), Some(Order::Stop { now: true }));
        assert_eq!(order("start"), Some(Order::Start));
        let in_japanese = order("-AppleLanguages (ja) stop --now");
        assert_eq!(in_japanese, Some(Order::Stop { now: true }));
        for other in [
            "",
            "start --now",
            "status --now",
            "stop --json",
            "stop now",
            "stop --now --now",
        ] {
            assert_eq!(order(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_path_can_be_typed() {
        assert_eq!(quoted("/A/b.app/c-d_e"), "/A/b.app/c-d_e");
        assert_eq!(quoted("/A b/it's"), r"'/A b/it'\''s'");
    }

    #[test]
    fn what_is_not_known_is_left_out() {
        let json = |status: &Status| serde_json::to_value(status).unwrap();
        let none =
            serde_json::json!({"isRunning": false, "isStopped": false, "isOtherBuild": false});
        assert_eq!(json(&Status::default()), none);
        let status = Status {
            report: Some(Counts::default()),
            sharing: Some(Shared::told(&Sharing {
                on: true,
                state: SharingState::NeedsApproval,
                fingerprint: None,
            })),
            ..Status::default()
        };
        assert_eq!(json(&status)["working"], 0);
        let sharing = serde_json::json!({"on": true, "state": "needsApproval"});
        assert_eq!(json(&status)["sharing"], sharing);
    }
}
