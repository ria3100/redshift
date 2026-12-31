// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Asks the agents' programs about themselves, each on a thread of its own. What is asked and what
//! the answers mean is the agent's to know ([`Agent::health`]). Other programs that may not answer
//! are asked with [`answer`].

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use redshift_agent::{Agent, Answered, Health, Offers};
use redshift_core::usage::Usage;
use redshift_os::group::{Signal, lead_group, tell_group};
use redshift_os::on_main;

use crate::process::{command_of, find_program};
use crate::work::spawn;

/// A program that takes longer for one answer is ended.
const LIMIT: Duration = Duration::from_secs(30);
/// Between asking it to end and ending it.
const GRACE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(30);
/// Bytes of an answer that are read. Some list all commands and skills of the user.
const MAX_ANSWER: usize = 8_000_000;

/// The groups of the programs that run now, to end them when the app quits. A group is taken out
/// before its ID can go to another.
static RUNNING: Mutex<Vec<i32>> = Mutex::new(Vec::new());

/// `report` runs on the main thread, with `None` if the program is not there.
pub(crate) fn health(
    agent: &'static dyn Agent,
    report: impl FnOnce(Option<Health>) + Send + 'static,
) {
    spawn(move || {
        let program = agent.program();
        let health = find_program(program.name, program.folders)
            .map(|_| agent.health(&mut |arguments, input| ask(agent, arguments, input)));
        on_main(move || report(health));
    });
}

/// `report` runs on the main thread, with `None` if the agent did not say.
pub(crate) fn offers(
    agent: &'static dyn Agent,
    report: impl FnOnce(Option<Offers>) + Send + 'static,
) {
    spawn(move || {
        let offers = agent.offers(&mut |arguments, input| ask(agent, arguments, input));
        on_main(move || report(offers));
    });
}

/// `report` runs on the main thread, with `None` if the agent did not say.
pub(crate) fn usage(
    agent: &'static dyn Agent,
    report: impl FnOnce(Option<Usage>) + Send + 'static,
) {
    spawn(move || {
        let usage = agent.usage(&mut |arguments, input| ask(agent, arguments, input));
        on_main(move || report(usage));
    });
}

/// Ends the programs that still run.
pub(crate) fn end_all() {
    for group in running().drain(..) {
        tell_group(group, Signal::Kill);
    }
}

fn ask(agent: &dyn Agent, arguments: &[&str], input: &str) -> Option<Answered> {
    let mut command = command_of(&agent.program())?;
    command.args(arguments);
    answer(command, input, LIMIT)
}

/// Runs a program to its end, with an input of a few lines at most. `None` if it did not end by
/// itself in time.
pub(crate) fn answer(mut command: Command, input: &str, limit: Duration) -> Option<Answered> {
    command
        // Not in a project: some programs read settings from the folder they are in.
        .current_dir(std::env::temp_dir())
        .stdin(if input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    lead_group(&mut command);
    let (mut child, group) = {
        let mut running = running();
        let child = command.spawn().ok()?;
        let group = i32::try_from(child.id()).ok()?;
        running.push(group);
        (child, group)
    };
    if let Some(mut stdin) = child.stdin.take() {
        // One that does not read it has ended, which shows below.
        let _ = stdin.write_all(input.as_bytes());
    }
    let said = child.stdout.take().map(read);
    let complained = child.stderr.take().map(read);
    let success = wait(&mut child, group, limit)?;
    // A process it left behind may hold the pipe. What the program itself said is there by then.
    let text = |heard: Option<Heard>| {
        let heard = heard?;
        let _ = heard.ended.recv_timeout(GRACE);
        let bytes = heard.bytes.lock().unwrap_or_else(PoisonError::into_inner);
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    Some(Answered {
        success,
        said: text(said)?,
        complained: text(complained)?,
    })
}

/// Whether it succeeded; `None` if it did not end by itself.
fn wait(child: &mut Child, group: i32, limit: Duration) -> Option<bool> {
    let began = Instant::now();
    let mut asked_to_end = false;
    loop {
        {
            let mut running = running();
            // Waiting for it frees its ID.
            let ended = child.try_wait();
            if !matches!(ended, Ok(None)) {
                running.retain(|other| *other != group);
                return ended
                    .ok()?
                    .filter(|_| !asked_to_end)
                    .map(|end| end.success());
            }
            if running.contains(&group) {
                if began.elapsed() > limit + GRACE {
                    tell_group(group, Signal::Kill);
                } else if began.elapsed() > limit && !asked_to_end {
                    asked_to_end = true;
                    tell_group(group, Signal::End);
                }
            }
        }
        std::thread::sleep(POLL);
    }
}

/// What came through a pipe so far.
struct Heard {
    bytes: Arc<Mutex<Vec<u8>>>,
    ended: Receiver<()>,
}

fn read(mut pipe: impl Read + Send + 'static) -> Heard {
    let (send, ended) = channel();
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let kept = bytes.clone();
    spawn(move || {
        let mut chunk = [0; 8192];
        // Read to its end, so that writing more does not stop the program.
        while let Ok(count @ 1..) = pipe.read(&mut chunk) {
            let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
            let room = MAX_ANSWER.saturating_sub(kept.len());
            kept.extend_from_slice(&chunk[..count.min(room)]);
        }
        let _ = send.send(());
    });
    Heard { bytes, ended }
}

fn running() -> std::sync::MutexGuard<'static, Vec<i32>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}
