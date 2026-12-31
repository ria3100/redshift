// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Whether a process came in through this Mac's Remote Login from another machine. An agent runs as
//! the same user, and could otherwise connect to its own Mac and approve what it asks for. What
//! cannot be read counts as a no.

use std::net::IpAddr;
use std::path::Path;

use redshift_os::ancestry::{Ancestor, LOGIN_SERVERS, ancestor, far_ends, own_addresses};
use redshift_os::process::own_user;

const ROOT: [u32; 2] = [0; 2];
/// Processes above another one that are looked at.
const MOST_ABOVE: usize = 100;

/// Has the host of a debug build let in connections of this Mac to itself, for trials.
const OWN_MAC: Option<&str> = if cfg!(debug_assertions) {
    Some("REDSHIFT_DEBUG_OWN_MAC")
} else {
    None
};

/// Says why not, for the log.
pub(crate) fn check(pid: i32) -> Result<(), &'static str> {
    let above = line(pid).ok_or("what started it cannot be read")?;
    let session =
        session(&above, own_user()).ok_or("it did not come through this Mac's Remote Login")?;
    let far = far_ends(session).ok_or("its connection cannot be read")?;
    // An ID may have gone to another process in between.
    if line(pid).as_ref() != Some(&above) {
        return Err("what started it has changed");
    }
    if OWN_MAC.is_some_and(|name| std::env::var_os(name).is_some()) {
        return Ok(());
    }
    let own = own_addresses().ok_or("the addresses of this Mac cannot be read")?;
    if is_another(&far, &own) {
        Ok(())
    } else {
        Err("it does not come from another machine")
    }
}

/// The process and those above it, up to the server that runs as root or the first of all.
fn line(pid: i32) -> Option<Vec<Ancestor>> {
    let mut line = vec![ancestor(pid)?];
    while line.len() < MOST_ABOVE {
        let last = line.last()?;
        if last.parent <= 1 || is_server(last) && last.users == ROOT {
            return Some(line);
        }
        line.push(ancestor(last.parent)?);
    }
    None
}

fn is_server(process: &Ancestor) -> bool {
    LOGIN_SERVERS
        .iter()
        .any(|server| process.program == Path::new(server))
}

/// The server's process that holds the connection, if `line` is all of `user` and ends with the
/// server that runs as root.
fn session(line: &[Ancestor], user: u32) -> Option<i32> {
    let (root, below) = line.split_last()?;
    let session = below.last()?;
    let is_through = is_server(root) && root.users == ROOT && is_server(session);
    let is_users = below.iter().all(|process| process.users == [user; 2]);
    // A parent that is younger is another process with the ID of the one before.
    let is_in_order = line
        .windows(2)
        .all(|pair| pair[0].parent == pair[1].pid && pair[1].started <= pair[0].started);
    (is_through && is_users && is_in_order).then_some(session.pid)
}

/// Whether the connection with the other ends `far` is one, and from a machine without any of the
/// addresses `own`.
fn is_another(far: &[IpAddr], own: &[IpAddr]) -> bool {
    let mut far = far.iter().copied().map(plain);
    let Some(first) = far.next() else {
        return false;
    };
    far.all(|other| other == first)
        && !own.is_empty()
        && !first.is_loopback()
        && !first.is_unspecified()
        && !own.iter().copied().map(plain).any(|own| own == first)
}

/// The same address has one form: of IPv4 also when it comes in one of IPv6, and without the
/// interface that macOS puts into those that count only on one link.
fn plain(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(address) if address.is_unicast_link_local() => {
            let mut parts = address.segments();
            parts[1] = 0;
            IpAddr::from(parts)
        }
        address => address,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: u32 = 501;

    type Change = fn(&mut Vec<Ancestor>);

    fn process(pid: i32, parent: i32, user: u32, program: &str) -> Ancestor {
        Ancestor {
            pid,
            parent,
            users: [user; 2],
            started: (i64::from(pid), 0),
            program: program.into(),
        }
    }

    fn through() -> Vec<Ancestor> {
        vec![
            process(40, 30, USER, "/Applications/Redshift.app/redshift"),
            process(30, 20, USER, "/bin/zsh"),
            process(20, 10, USER, LOGIN_SERVERS[0]),
            process(10, 1, 0, LOGIN_SERVERS[0]),
        ]
    }

    #[test]
    fn only_what_is_below_the_server_of_macos_came_through_it() {
        assert_eq!(session(&through(), USER), Some(20));
        let changed = |change: Change| {
            let mut line = through();
            change(&mut line);
            session(&line, USER)
        };
        // An older macOS, or no shell.
        assert_eq!(
            changed(|line| line[3].program = LOGIN_SERVERS[1].into()),
            Some(20)
        );
        assert_eq!(
            changed(|line| {
                line.remove(1);
                line[0].parent = 20;
            }),
            Some(20)
        );
        let refused: [(&str, Change); 10] = [
            ("nothing", Vec::clear),
            ("put aside", |line| line.truncate(1)),
            ("the server is of the user", |line| {
                line[3].users = [USER; 2];
            }),
            ("it was started by the user", |line| {
                line[3].users = [0, USER];
            }),
            ("another program of root", |line| {
                line[3].program = "/usr/bin/login".into();
            }),
            ("no process holds the connection", |line| {
                line.remove(2);
                line[1].parent = 10;
            }),
            ("it is of another user", |line| line[2].users = [502; 2]),
            ("root is in between", |line| line[1].users = [0; 2]),
            ("a parent is younger", |line| line[2].started = (31, 0)),
            ("a parent is another", |line| line[1].parent = 21),
        ];
        for (what, change) in refused {
            assert_eq!(changed(change), None, "{what}");
        }
    }

    #[test]
    fn a_connection_from_this_mac_is_told_from_one_of_another() {
        let list = |all: &[&str]| -> Vec<IpAddr> {
            all.iter().map(|address| address.parse().unwrap()).collect()
        };
        // The second is as macOS lists one of `en0`, which is the fourth interface.
        let own = list(&[
            "127.0.0.1",
            "fe80:4::1c2b:3aff:fe4d:5e6f",
            "192.0.2.10",
            "2001:db8::10",
        ]);
        for (far, expected) in [
            (&["192.0.2.11"][..], true),
            (&["::ffff:192.0.2.11"], true),
            (&["2001:db8::11"], true),
            (&["fe80::1"], true),
            // Two files of one connection.
            (&["192.0.2.11", "::ffff:192.0.2.11"], true),
            (&["127.0.0.1"], false),
            (&["127.8.9.10"], false),
            (&["::1"], false),
            (&["::ffff:127.0.0.1"], false),
            (&["192.0.2.10"], false),
            (&["::ffff:192.0.2.10"], false),
            (&["2001:db8::10"], false),
            (&["fe80::1c2b:3aff:fe4d:5e6f"], false),
            (&["fe80:5::1c2b:3aff:fe4d:5e6f"], false),
            (&["0.0.0.0"], false),
            (&["::"], false),
            (&["192.0.2.11", "192.0.2.12"], false),
            (&["192.0.2.11", "192.0.2.10"], false),
            (&[], false),
        ] {
            assert_eq!(is_another(&list(far), &own), expected, "{far:?}");
        }
        assert!(!is_another(&list(&["192.0.2.11"]), &[]));
    }

    #[test]
    fn a_process_of_this_mac_did_not_come_through_it() {
        assert!(check(i32::try_from(std::process::id()).unwrap()).is_err());
        assert!(check(i32::MAX).is_err());
        let own = own_addresses().unwrap();
        for address in &own {
            assert!(!is_another(&[*address], &own), "{address}");
        }
    }
}
