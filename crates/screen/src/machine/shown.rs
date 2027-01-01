// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The other machines as the user reads of them.

use redshift_i18n::tr;
use redshift_protocol::contract::{
    AddedMachine, MachineCheck, MachineItem, MachineStatus, MachineStep, MachinesSnapshot,
};
use redshift_protocol::opening::Standing;

use super::{Check, Entry, Found, Line, List, Machines, Status, Step, Why};

impl Machines {
    pub fn snapshot(&self, joins_copies: bool) -> MachinesSnapshot {
        MachinesSnapshot {
            joins_copies,
            machines: self.entries().map(|entry| self.item(entry)).collect(),
            can_add: self.list == List::Loaded,
            problem: match self.list {
                List::Unreadable => Some(tr!("machines-unreadable")),
                _ if self.is_unsaved => Some(tr!("machines-unsaved")),
                _ => None,
            },
            adding: self.adding().map(|(machine, step)| {
                let address = machine.destination.clone();
                let (fingerprint, problem) = match step {
                    Step::Connecting => (None, None),
                    Step::Asks { fingerprint } => (Some(fingerprint.clone()), None),
                    Step::Failed(why) => (None, Some(self.reason(why, &address, &address))),
                };
                AddedMachine {
                    address,
                    fingerprint,
                    problem,
                }
            }),
            check: self.check_shown(),
        }
    }

    fn check_shown(&self) -> Option<MachineCheck> {
        let checked = self.checked.as_ref()?;
        let entry = &self.listed[self.position(&checked.id)?];
        let (name, line) = (entry.machine.name.as_str(), &entry.line);
        // Without a key to compare with there is nothing to say of a change.
        let has_nothing = matches!(
            &checked.check,
            Check::Shows(Found::Keys { before: None, .. })
        );
        let is_changed = line.why == Some(Why::ChangedKey) && !has_nothing;
        let mut shown = MachineCheck {
            id: checked.id.clone(),
            title: if is_changed {
                tr!("machines-changed-title", name = name)
            } else {
                tr!("machines-unknown-title", name = name)
            },
            message: if is_changed {
                tr!("machines-changed-message", name = name)
            } else {
                tr!("machines-unknown-message")
            },
            before: None,
            now: None,
            command: None,
            is_busy: false,
            can_connect: false,
        };
        match &checked.check {
            Check::Looks | Check::Replaces => shown.is_busy = true,
            Check::Shows(Found::Keys { before, now }) => {
                shown.before.clone_from(before);
                shown.now = Some(now.clone());
            }
            Check::Shows(Found::Users { clears }) => {
                shown.message = if clears.is_some() {
                    tr!("machines-users-command")
                } else {
                    tr!("machines-users-no-command")
                };
                shown.command.clone_from(clears);
                shown.can_connect = true;
            }
            Check::Failed(why) => {
                shown.message = self.reason(why, name, &entry.machine.destination);
            }
        }
        Some(shown)
    }

    fn item(&self, entry: &Entry) -> MachineItem {
        let (machine, line) = (&entry.machine, &entry.line);
        let status = status(line);
        let name = machine.name.as_str();
        let detail = match (&status, &line.why) {
            (MachineStatus::Doubted, _) => Some(tr!("machines-not-safe")),
            // The status says it all.
            (MachineStatus::Resting, _) | (_, None) => None,
            (_, Some(why)) => Some(self.reason(why, name, &machine.destination)),
        };
        MachineItem {
            id: machine.id.clone(),
            name: machine.name.clone(),
            address: machine.destination.clone(),
            state: state(&status, line, name),
            status,
            detail,
            step: line.step(),
            can_connect: line.can_connect(),
        }
    }

    /// What the user can do about it, or what is the matter.
    fn reason(&self, why: &Why, name: &str, address: &str) -> String {
        if let Why::Twin(id) = why
            && let Some(at) = self.position(id)
        {
            return tr!(
                "machines-twin",
                name = self.listed[at].machine.name.as_str()
            );
        }
        reason(why, name, address)
    }
}

fn status(line: &Line) -> MachineStatus {
    match (line.status(), line.step()) {
        (Status::Connecting, _) => MachineStatus::Connecting,
        (Status::Reconnecting, _) => MachineStatus::Reconnecting,
        (Status::Connected, _) => MachineStatus::Connected,
        (Status::Late, _) => MachineStatus::Late,
        (Status::Stopped, Some(MachineStep::Start)) => MachineStatus::Resting,
        (Status::Stopped, Some(MachineStep::Check)) => MachineStatus::Doubted,
        (Status::Stopped, _) => MachineStatus::Failed,
    }
}

fn state(status: &MachineStatus, line: &Line, name: &str) -> String {
    match status {
        MachineStatus::Connecting => tr!("machines-connecting"),
        MachineStatus::Reconnecting => tr!("machines-reconnecting"),
        MachineStatus::Connected => tr!("machines-connected"),
        MachineStatus::Late => tr!("machines-late"),
        MachineStatus::Resting => tr!("machines-resting", name = name),
        MachineStatus::Doubted if line.why == Some(Why::ChangedKey) => {
            tr!("machines-changed", name = name)
        }
        MachineStatus::Doubted => tr!("machines-unknown", name = name),
        MachineStatus::Failed => tr!("machines-failed"),
    }
}

fn reason(why: &Why, name: &str, address: &str) -> String {
    match why {
        Why::NoDestination => tr!("machines-no-address"),
        Why::Listed | Why::Twin(_) => tr!("machines-listed"),
        Why::ChangedKey => tr!("machines-other-key"),
        Why::UnknownKey => tr!("machines-not-safe"),
        Why::RevokedKey => tr!("machines-revoked"),
        Why::NoSuchName => tr!("machines-no-such-name", address = address),
        Why::NoAnswer => tr!("machines-no-answer", name = name),
        Why::NotListening => tr!("machines-not-listening", name = name),
        Why::NotLetIn => tr!("machines-not-let-in", address = address),
        Why::Other(words) if !words.is_empty() => tr!("machines-other", words = words.as_str()),
        Why::NoRedshift => tr!("machines-no-redshift", name = name),
        Why::Told(Standing::Off) => tr!("machines-off", name = name),
        Why::Told(Standing::Stopped) => tr!("machines-resting", name = name),
        Why::Told(Standing::Absent) => tr!("machines-absent", name = name),
        Why::Told(Standing::Starting) => tr!("machines-starting", name = name),
        Why::Told(Standing::Silent) => tr!("machines-silent", name = name),
        Why::Told(Standing::SameMachine | Standing::FromHost) => tr!("machines-same"),
        Why::NoLine | Why::OtherVersion | Why::Told(Standing::OtherBuild) => {
            tr!("machines-version", name = name)
        }
        Why::Told(_) => tr!("machines-refused", name = name),
        Why::Late => tr!("machines-too-long"),
        Why::Keys => tr!("machines-keys"),
        Why::Lost => tr!("machines-goes-on", name = name),
        Why::Other(_) | Why::Here => tr!("machines-here"),
    }
}
