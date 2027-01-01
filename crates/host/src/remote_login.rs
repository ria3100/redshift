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
use redshift_protocol::known_hosts::HostKey;

const ROOT: [u32; 2] = [0; 2];
/// Processes above another one that are looked at.
const MOST_ABOVE: usize = 100;

/// Has the host of a debug build let in connections of this Mac to itself, for trials.
const OWN_MAC: Option<&str> = if cfg!(debug_assertions) {
    Some("REDSHIFT_DEBUG_OWN_MAC")
} else {
    None
};

/// Where Remote Login has the keys of this Mac, the one first that `ssh` asks for first.
const KEYS: [&str; 3] = [
    "/etc/ssh/ssh_host_ed25519_key.pub",
    "/etc/ssh/ssh_host_ecdsa_key.pub",
    "/etc/ssh/ssh_host_rsa_key.pub",
];

/// What `ssh` on another machine shows of the key of this one. There is none before Remote Login was
/// turned on once.
pub(crate) fn fingerprint() -> Option<String> {
    let mut keys = KEYS
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok());
    keys.find_map(|key| fingerprint_of(&key))
}

fn fingerprint_of(public: &str) -> Option<String> {
    const NAME: &str = "this";
    // After the key there may be a comment.
    let (kind, rest) = public.trim_ascii().split_once(' ')?;
    let key = rest.split(' ').next()?;
    Some(HostKey::read(&format!("{NAME} {kind} {key}"), NAME)?.fingerprint())
}

/// Why a process does not count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Doubt {
    /// What started it cannot be read.
    Origin,
    /// It did not come through Remote Login.
    NotThrough,
    /// Its connection cannot be read, or has more than one other end.
    Connection,
    /// What started it has changed meanwhile.
    Changed,
    /// The addresses of this Mac cannot be read.
    Addresses,
    /// It comes from this Mac.
    SameMachine,
}

impl Doubt {
    /// For the log.
    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::Origin => "what started it cannot be read",
            Self::NotThrough => "it did not come through Remote Login",
            Self::Connection => "its connection cannot be read",
            Self::Changed => "what started it has changed",
            Self::Addresses => "the addresses of this Mac cannot be read",
            Self::SameMachine => "it does not come from another machine",
        }
    }
}

pub(crate) fn check(pid: i32) -> Result<(), Doubt> {
    let above = line(pid).ok_or(Doubt::Origin)?;
    let session = session(&above, own_user()).ok_or(Doubt::NotThrough)?;
    let far = far_ends(session).ok_or(Doubt::Connection)?;
    // An ID may have gone to another process in between.
    if line(pid).as_ref() != Some(&above) {
        return Err(Doubt::Changed);
    }
    if OWN_MAC.is_some_and(|name| std::env::var_os(name).is_some()) {
        return Ok(());
    }
    let own = own_addresses().ok_or(Doubt::Addresses)?;
    doubt(&far, &own).map_or(Ok(()), Err)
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

/// `None` if the connection with the other ends `far` is one, and from a machine without any of the
/// addresses `own`.
fn doubt(far: &[IpAddr], own: &[IpAddr]) -> Option<Doubt> {
    let mut far = far.iter().copied().map(plain);
    let Some(first) = far.next() else {
        return Some(Doubt::Connection);
    };
    if !far.all(|other| other == first) || first.is_unspecified() {
        Some(Doubt::Connection)
    } else if own.is_empty() {
        Some(Doubt::Addresses)
    } else if first.is_loopback() || own.iter().copied().map(plain).any(|own| own == first) {
        Some(Doubt::SameMachine)
    } else {
        None
    }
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

    #[test]
    fn the_fingerprint_is_what_ssh_shows() {
        let key =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
        let shown = "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU";
        for public in [format!("{key}\n"), format!("{key} me@example.com\n")] {
            assert_eq!(fingerprint_of(&public).as_deref(), Some(shown));
        }
        assert_eq!(fingerprint_of("ssh-ed25519 ?"), None);
    }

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
            (&["192.0.2.11"][..], None),
            (&["::ffff:192.0.2.11"], None),
            (&["2001:db8::11"], None),
            (&["fe80::1"], None),
            // Two files of one connection.
            (&["192.0.2.11", "::ffff:192.0.2.11"], None),
            (&["127.0.0.1"], Some(Doubt::SameMachine)),
            (&["127.8.9.10"], Some(Doubt::SameMachine)),
            (&["::1"], Some(Doubt::SameMachine)),
            (&["::ffff:127.0.0.1"], Some(Doubt::SameMachine)),
            (&["192.0.2.10"], Some(Doubt::SameMachine)),
            (&["::ffff:192.0.2.10"], Some(Doubt::SameMachine)),
            (&["2001:db8::10"], Some(Doubt::SameMachine)),
            (&["fe80::1c2b:3aff:fe4d:5e6f"], Some(Doubt::SameMachine)),
            (&["fe80:5::1c2b:3aff:fe4d:5e6f"], Some(Doubt::SameMachine)),
            (&["0.0.0.0"], Some(Doubt::Connection)),
            (&["::"], Some(Doubt::Connection)),
            (&["192.0.2.11", "192.0.2.12"], Some(Doubt::Connection)),
            (&["192.0.2.11", "192.0.2.10"], Some(Doubt::Connection)),
            (&[], Some(Doubt::Connection)),
        ] {
            assert_eq!(doubt(&list(far), &own), expected, "{far:?}");
        }
        let unknown = doubt(&list(&["192.0.2.11"]), &[]);
        assert_eq!(unknown, Some(Doubt::Addresses));
    }

    #[test]
    fn a_process_of_this_mac_did_not_come_through_it() {
        let pid = i32::try_from(std::process::id()).unwrap();
        assert!(check(pid).is_err());
        assert_eq!(check(i32::MAX), Err(Doubt::Origin));
        let own = own_addresses().unwrap();
        for address in &own {
            assert!(doubt(&[*address], &own).is_some(), "{address}");
        }
    }
}
