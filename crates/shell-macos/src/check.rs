// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Asks the agents' programs about themselves, each on a thread of its own. What is asked and what
//! the answers mean is the agent's to know ([`Agent::health`]).

use std::io::Read;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use redshift_agent::{Agent, Answered, Health, Offers};

use crate::cocoa::on_main;
use crate::process::{command_of, find_program};
use crate::work::spawn;

/// A program that takes longer for one answer is ended.
const LIMIT: Duration = Duration::from_secs(30);
/// Between asking it to end and ending it.
const GRACE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(30);
/// Bytes of an answer that are read.
const MAX_ANSWER: u64 = 256_000;

/// The groups of the programs that run now, to end them when the app quits. A group is taken out
/// before its ID can go to another.
static RUNNING: Mutex<Vec<libc::pid_t>> = Mutex::new(Vec::new());

/// `report` runs on the main thread, with `None` if the program is not there.
pub(crate) fn health(
    agent: &'static dyn Agent,
    report: impl FnOnce(Option<Health>) + Send + 'static,
) {
    spawn(move || {
        let program = agent.program();
        let health = find_program(program.name, program.folders)
            .map(|_| agent.health(&mut |arguments| ask(agent, arguments)));
        on_main(move || report(health));
    });
}

/// `report` runs on the main thread, with `None` if the agent did not say.
pub(crate) fn offers(
    agent: &'static dyn Agent,
    report: impl FnOnce(Option<Offers>) + Send + 'static,
) {
    spawn(move || {
        let offers = agent.offers(&mut |arguments| ask(agent, arguments));
        on_main(move || report(offers));
    });
}

/// Ends the programs that still run.
pub(crate) fn end_all() {
    for group in running().drain(..) {
        signal(group, libc::SIGKILL);
    }
}

fn ask(agent: &dyn Agent, arguments: &[&str]) -> Option<Answered> {
    let mut command = command_of(&agent.program())?;
    command
        .args(arguments)
        // Not in a project: some programs read settings from the folder they are in.
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let (mut child, group) = {
        let mut running = running();
        let child = command.spawn().ok()?;
        let group = libc::pid_t::try_from(child.id()).ok()?;
        running.push(group);
        (child, group)
    };
    let said = child.stdout.take().map(read);
    let complained = child.stderr.take().map(read);
    let success = wait(&mut child, group)?;
    // A process it left behind may hold the pipe.
    let text = |heard: Option<Receiver<String>>| heard?.recv_timeout(GRACE).ok();
    Some(Answered {
        success,
        said: text(said)?,
        complained: text(complained)?,
    })
}

/// Whether it succeeded; `None` if it did not end by itself.
fn wait(child: &mut Child, group: libc::pid_t) -> Option<bool> {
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
                if began.elapsed() > LIMIT + GRACE {
                    signal(group, libc::SIGKILL);
                } else if began.elapsed() > LIMIT && !asked_to_end {
                    asked_to_end = true;
                    signal(group, libc::SIGTERM);
                }
            }
        }
        std::thread::sleep(POLL);
    }
}

fn read(pipe: impl Read + Send + 'static) -> Receiver<String> {
    let (send, heard) = channel();
    spawn(move || {
        let mut pipe = pipe;
        let mut bytes = Vec::new();
        let _ = pipe.by_ref().take(MAX_ANSWER).read_to_end(&mut bytes);
        let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
        // Read to its end, so that writing more does not stop the program.
        let _ = std::io::copy(&mut pipe, &mut std::io::sink());
    });
    heard
}

fn running() -> std::sync::MutexGuard<'static, Vec<libc::pid_t>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn signal(group: libc::pid_t, signal: libc::c_int) {
    // SAFETY: A plain system call. The group is in the list, so its leader was not waited for and
    // the ID is still its own.
    unsafe { libc::killpg(group, signal) };
}
