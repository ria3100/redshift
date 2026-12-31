// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What this Mac knows of its host without asking it: marks in the folder of the data, and processes.

pub mod rest;
pub mod update;

use redshift_core::launched::{Identity, Launched};
use redshift_os::group::Member;

use crate::place;

/// Whether the user stopped the host, and none started since.
#[must_use]
pub fn is_stopped() -> bool {
    rest::is_on(&place::store())
}

/// Whether the app is about to be replaced, so that its host is to end too.
#[must_use]
pub fn is_updated() -> bool {
    update::is_on(&place::data())
}

/// Whether the host goes on without a window, for which the user wants a keeper. macOS is not asked.
#[must_use]
pub fn is_shared() -> bool {
    place::may_be_kept() && matches!(place::store().load_keeper(), Ok(Some(_)))
}

/// How many agents a host that cannot be asked has started, whether they work or not.
#[must_use]
pub fn running_agents() -> usize {
    let agents = place::store().load_agents().ok().flatten();
    let is_there = |agent: &Launched| identity(agent.pid).as_ref() == Some(&agent.identity);
    agents.map_or(0, |agents| {
        agents.iter().filter(|agent| is_there(agent)).count()
    })
}

/// `None` also for a process of another user.
#[must_use]
pub fn identity(pid: i32) -> Option<Identity> {
    let member = Member::find(pid)?;
    Some(Identity {
        started: member.started,
        program: member.program,
    })
}

#[cfg(test)]
mod tests {
    use redshift_core::id::new_id;
    use redshift_core::launched::{Keeper, Login};
    use redshift_core::store::Store;

    use super::update;
    use crate::message::Work;

    /// Another build of the app and `scripts/update.sh` look for them too.
    #[test]
    fn the_marks_keep_their_names() {
        let data = std::env::temp_dir().join(format!("redshift-marks-{}", new_id()));
        let store = Store::new(&data);
        store.save_keeper(&Keeper::default()).unwrap();
        let login = Login {
            boot: "b".into(),
            session: None,
        };
        store.save_rest(&login).unwrap();
        std::fs::write(data.join("host.update"), "").unwrap();
        assert!(update::is_on(&data));
        update::wait_for(&data, &update::Waits::of(&Work::default()));
        for name in ["host.keeper", "host.rest", "host.waits"] {
            assert!(data.join(name).is_file(), "{name}");
        }
        std::fs::remove_dir_all(&data).unwrap();
    }
}
