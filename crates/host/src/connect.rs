// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `redshift --connect`: the way in for an app on another machine, which starts it through `ssh`. It
//! carries the bytes between that and the host and reads none of them. It starts no host: agents
//! need the user's login, and one started from here would not have that.

use std::io::{Read, Result, Write};
use std::sync::mpsc::channel;

use redshift_os::wait::Reading;

use redshift_protocol::reach::{self, Reached, Refusal};

const CHUNK: usize = 1 << 16;

const DONE: i32 = 0;
const FAILED: i32 = 1;

/// Returns the exit code. A host that does not let this in only closes the connection.
pub fn run() -> i32 {
    let carried = match reach::connect() {
        Ok(reached) => carry(&reached).map_err(|error| error.to_string()),
        Err(Refusal::Stranger(_)) => Err("a host of another build or version runs".to_owned()),
        Err(Refusal::NoHost(error)) => Err(format!("there is no host: {error}")),
    };
    match carried {
        Ok(()) => DONE,
        Err(reason) => {
            eprintln!("redshift: cannot connect: {reason}");
            FAILED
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
            copy(Reading(&from), std::io::stdout(), || trusts(&from));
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
}
