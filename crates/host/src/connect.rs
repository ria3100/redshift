// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `redshift --connect`: the way in for an app on another machine, which starts it through `ssh`. It
//! says in one line how the host stands, then carries the bytes between the two and reads none of
//! them. It starts no host: agents need the user's login, and one started from here would not have
//! that.

use std::ffi::OsStr;
use std::io::{ErrorKind, Read, Result, Write};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use redshift_os::wait::{Reading, has_input};
use redshift_protocol::arguments::START_ARGUMENT;
use redshift_protocol::marks::{self, rest};
use redshift_protocol::opening::{Standing, is_mark, line};
use redshift_protocol::place;
use redshift_protocol::reach::{self, Peer, Reached, Refusal};

use crate::admit::Lock;
use crate::remote_login::{self, Doubt};
use crate::{admit, keep};

const CHUNK: usize = 1 << 16;
/// For a host that starts, and for its greeting.
const PATIENCE: Duration = Duration::from_secs(10);
/// For a host to start that was stopped.
const STOPPED_PATIENCE: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(250);

const DONE: i32 = 0;
const FAILED: i32 = 1;

/// Returns the exit code. `mark` begins the line. `wish` is [`START_ARGUMENT`] or nothing.
pub fn run(mark: Option<&OsStr>, wish: Option<&OsStr>) -> i32 {
    let Some(mark) = mark.and_then(OsStr::to_str).filter(|mark| is_mark(mark)) else {
        eprintln!("redshift: --connect needs a mark of letters and digits");
        return FAILED;
    };
    let starts = wish.is_some_and(|wish| wish == START_ARGUMENT);
    if wish.is_some() && !starts {
        eprintln!("redshift: --connect takes nothing but \"{START_ARGUMENT}\" after the mark");
        return FAILED;
    }
    let started = if starts { let_start() } else { Ok(()) };
    let carried = match started.and_then(|()| reach_host()) {
        Ok((reached, greeting)) => {
            tell(mark, Standing::Ready, &greeting).and_then(|()| carry(&reached))
        }
        Err(state) => tell(mark, state, &[]).and(Err(ErrorKind::NotConnected.into())),
    };
    if carried.is_ok() { DONE } else { FAILED }
}

fn tell(mark: &str, state: Standing, greeting: &[u8]) -> Result<()> {
    let line = line(mark, state, env!("CARGO_PKG_VERSION"))?;
    let mut out = std::io::stdout().lock();
    out.write_all(line.as_bytes())?;
    out.write_all(greeting)?;
    out.flush()
}

/// Has the keeper start a host that the user stopped. No host is there to refuse, so this makes sure of
/// all that one would: else an agent on this Mac could undo what the user did.
fn let_start() -> std::result::Result<(), Standing> {
    let (data, store) = (place::data(), place::store());
    if !rest::may_be_on(&store) {
        return Ok(());
    }
    let own = i32::try_from(std::process::id()).map_err(|_| Doubt::Origin);
    let asks = Asks {
        is_shared: marks::is_shared(),
        is_from_host: admit::is_from_host(&data),
        doubt: own.and_then(remote_login::check).err(),
        is_kept: keep::running(&data).is_some(),
    };
    if let Some(state) = asks.refused() {
        return Err(state);
    }
    // Nobody has it unless a host runs, which needs no start.
    if let Ok(Some(_lock)) = Lock::try_take(&data) {
        rest::end(&store);
    }
    Ok(())
}

/// Who asks for a start, and what there is for it.
struct Asks {
    is_shared: bool,
    is_from_host: bool,
    doubt: Option<Doubt>,
    is_kept: bool,
}

impl Asks {
    fn refused(&self) -> Option<Standing> {
        if self.is_from_host {
            Some(Standing::FromHost)
        } else if !self.is_shared {
            Some(Standing::Off)
        } else if self.doubt.is_some() {
            Some(refused_for(self.doubt))
        } else if !self.is_kept {
            // The mark stays, as nothing would start one.
            Some(Standing::Absent)
        } else {
            None
        }
    }
}

/// The host that let this process in, with the first bytes that it sent.
fn reach_host() -> std::result::Result<(Reached, Vec<u8>), Standing> {
    let start = Instant::now();
    loop {
        match reach::connect() {
            Ok(reached) => match greeting(&reached) {
                Greeting::Came(bytes) => return Ok((reached, bytes)),
                Greeting::Late => return Err(Standing::Silent),
                // It may have ended instead.
                Greeting::Closed if reached.host.is_running() => {
                    return Err(why_refused(&reached.host));
                }
                Greeting::Closed => {}
            },
            Err(Refusal::Stranger(Some(_))) => return Err(Standing::OtherBuild),
            Err(Refusal::Stranger(None)) => return Err(Standing::Refused),
            Err(Refusal::NoHost(_)) => {}
        }
        let without = Without {
            waited: start.elapsed(),
            is_shared: marks::is_shared(),
            may_be_stopped: rest::may_be_on(&place::store()),
            is_kept: keep::running(&place::data()).is_some(),
        };
        if let Some(state) = without.standing() {
            return Err(state);
        }
        std::thread::sleep(POLL);
    }
}

/// What is so while there is no host.
struct Without {
    waited: Duration,
    is_shared: bool,
    may_be_stopped: bool,
    is_kept: bool,
}

impl Without {
    /// `None` if it is worth to wait on.
    fn standing(&self) -> Option<Standing> {
        if !self.is_shared {
            Some(Standing::Off)
        } else if self.may_be_stopped && self.waited >= STOPPED_PATIENCE {
            Some(Standing::Stopped)
        } else if self.waited < PATIENCE {
            None
        } else if self.is_kept {
            Some(Standing::Starting)
        } else {
            Some(Standing::Absent)
        }
    }
}

enum Greeting {
    Came(Vec<u8>),
    Closed,
    Late,
}

/// The host greets whom it lets in, and only closes the connection of others.
fn greeting(reached: &Reached) -> Greeting {
    let mut stream = &reached.stream;
    match has_input(stream, Some(PATIENCE)) {
        Ok(true) => {}
        Ok(false) => return Greeting::Late,
        Err(_) => return Greeting::Closed,
    }
    let mut bytes = vec![0; CHUNK];
    match stream.read(&mut bytes) {
        Ok(length) if length > 0 && reached.trusts()(stream) => {
            bytes.truncate(length);
            Greeting::Came(bytes)
        }
        _ => Greeting::Closed,
    }
}

/// The host decided, and does not say why. So this looks at the same things again.
fn why_refused(host: &Peer) -> Standing {
    if admit::is_below_host(&place::data(), host.pid()) {
        return Standing::FromHost;
    }
    if !marks::is_shared() {
        return Standing::Off;
    }
    let own = i32::try_from(std::process::id()).map_err(|_| Doubt::Origin);
    refused_for(own.and_then(remote_login::check).err())
}

fn refused_for(doubt: Option<Doubt>) -> Standing {
    match doubt {
        Some(Doubt::NotThrough) => Standing::NotRemote,
        Some(Doubt::SameMachine) => Standing::SameMachine,
        Some(Doubt::Origin | Doubt::Connection | Doubt::Changed | Doubt::Addresses) | None => {
            Standing::Refused
        }
    }
}

/// Until either side ends.
fn carry(reached: &Reached) -> Result<()> {
    let (from, to) = (reached.stream.try_clone()?, reached.stream.try_clone()?);
    let trusts = reached.trusts();
    // The process ends with either side.
    let (ends, ended) = channel();
    let other = ends.clone();
    std::thread::Builder::new()
        .name("connect-out".into())
        .spawn(move || {
            copy(Reading::new(&from), std::io::stdout(), || trusts(&from));
            let _ = ends.send(());
        })?;
    std::thread::Builder::new()
        .name("connect-in".into())
        .spawn(move || {
            copy(std::io::stdin().lock(), to, || true);
            let _ = other.send(());
        })?;
    let _ = ended.recv();
    Ok(())
}

/// Passes on what comes as it comes, for as long as `trusts` is true after it did.
fn copy(mut from: impl Read, mut to: impl Write, trusts: impl Fn() -> bool) {
    let mut bytes = vec![0; CHUNK];
    loop {
        let length = match from.read(&mut bytes) {
            Ok(0) => return,
            Ok(length) => length,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        let passes = trusts() && to.write_all(&bytes[..length]).is_ok() && to.flush().is_ok();
        if !passes {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_is_passed_on_as_it_is() {
        let bytes: Vec<u8> = (0..=u8::MAX).cycle().take(3 * CHUNK + 1).collect();
        let mut out = Vec::new();
        copy(&bytes[..], &mut out, || true);
        assert_eq!(out, bytes);
        let mut none = Vec::new();
        copy(&bytes[..], &mut none, || false);
        assert!(none.is_empty(), "the other end is another process");
    }

    #[test]
    fn a_stopped_host_starts_only_for_who_it_would_let_in() {
        let asks = |is_shared, is_from_host, doubt, is_kept| {
            let asks = Asks {
                is_shared,
                is_from_host,
                doubt,
                is_kept,
            };
            asks.refused()
        };
        assert_eq!(asks(true, false, None, true), None);
        assert_eq!(asks(false, false, None, true), Some(Standing::Off));
        assert_eq!(asks(true, true, None, true), Some(Standing::FromHost));
        assert_eq!(asks(true, false, None, false), Some(Standing::Absent));
        for (doubt, expected) in [
            (Doubt::Origin, Standing::Refused),
            (Doubt::NotThrough, Standing::NotRemote),
            (Doubt::Connection, Standing::Refused),
            (Doubt::Changed, Standing::Refused),
            (Doubt::Addresses, Standing::Refused),
            (Doubt::SameMachine, Standing::SameMachine),
        ] {
            assert_eq!(asks(true, false, Some(doubt), true), Some(expected));
        }
    }

    #[test]
    fn without_a_host_it_is_told_what_the_user_can_do() {
        let (now, soon, late) = (Duration::ZERO, STOPPED_PATIENCE, PATIENCE);
        for (waited, is_shared, may_be_stopped, is_kept, expected) in [
            (now, false, true, true, Some(Standing::Off)),
            (now, true, true, true, None),
            (soon, true, true, true, Some(Standing::Stopped)),
            (soon, true, false, false, None),
            (late, true, false, true, Some(Standing::Starting)),
            (late, true, false, false, Some(Standing::Absent)),
        ] {
            let without = Without {
                waited,
                is_shared,
                may_be_stopped,
                is_kept,
            };
            assert_eq!(without.standing(), expected);
        }
    }

    #[test]
    fn a_reason_is_told_only_if_it_is_known() {
        for (doubt, expected) in [
            (Some(Doubt::NotThrough), Standing::NotRemote),
            (Some(Doubt::SameMachine), Standing::SameMachine),
            (Some(Doubt::Origin), Standing::Refused),
            (Some(Doubt::Connection), Standing::Refused),
            (Some(Doubt::Changed), Standing::Refused),
            (Some(Doubt::Addresses), Standing::Refused),
            (None, Standing::Refused),
        ] {
            assert_eq!(refused_for(doubt), expected, "{doubt:?}");
        }
    }
}
