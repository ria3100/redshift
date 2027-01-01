// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which host something is of. What hosts give IDs to can have the same one on two of them.

/// Between the machine and what it has an ID for. The ID of a machine is without it.
const BETWEEN: char = '\n';

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HostId {
    /// That of this Mac.
    Own,
    /// That of another machine, by its ID in the list.
    Machine(String),
}

impl HostId {
    /// The name here of what this host calls `id`.
    pub fn join(&self, id: &str) -> String {
        let machine = match self {
            Self::Own => "",
            Self::Machine(machine) => machine,
        };
        format!("{machine}{BETWEEN}{id}")
    }

    /// What [`Self::join`] was given.
    pub fn split(name: &str) -> Option<(Self, &str)> {
        let (machine, id) = name.split_once(BETWEEN)?;
        let host = if machine.is_empty() {
            Self::Own
        } else {
            Self::Machine(machine.to_owned())
        };
        Some((host, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_two_hosts_call_the_same_has_two_names() {
        let hosts = [
            HostId::Own,
            HostId::Machine("m".into()),
            HostId::Machine("n".into()),
        ];
        let names = hosts.each_ref().map(|host| host.join("a\nb"));
        for (host, name) in hosts.iter().zip(&names) {
            assert_eq!(HostId::split(name), Some((host.clone(), "a\nb")));
            assert_eq!(names.iter().filter(|other| *other == name).count(), 1);
        }
        assert_eq!(HostId::split("a"), None);
    }
}
