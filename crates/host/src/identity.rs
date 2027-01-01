// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tells an app on another machine whether it knows this host by another address already. It is random,
//! and says nothing of the machine. Nobody is shown it.

use std::sync::OnceLock;

use redshift_core::id::new_id;
use redshift_core::log;
use redshift_core::machine::Identity;
use redshift_core::store::Store;
use redshift_os::{computer, sha256};
use redshift_protocol::place;

/// `None` if it cannot be sure to be the only one that has it.
pub fn own() -> Option<String> {
    static OWN: OnceLock<Option<String>> = OnceLock::new();
    let find = || find(&place::store(), computer::hardware()?);
    OWN.get_or_init(find).clone()
}

/// The data may have come from another Mac, which still has its own.
fn find(store: &Store, hardware: [u8; 16]) -> Option<String> {
    let mark = |id: &str| sha256(&[id.as_bytes(), &hardware].concat());
    let saved = store
        .load_identity()
        .inspect_err(|error| log::could_not("read the ID of this host", error))
        .ok()?;
    if let Some(Identity { id, made_on }) = saved
        && made_on == mark(&id)
    {
        return Some(id);
    }
    let id = new_id();
    let made_on = mark(&id);
    let identity = Identity { id, made_on };
    store
        .save_identity(&identity)
        .inspect_err(|error| log::could_not("save the ID of this host", error))
        .ok()?;
    Some(identity.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_on_one_mac_and_is_another_one_on_the_next() {
        let root = std::env::temp_dir().join(new_id());
        let store = Store::new(root.clone());
        let first = find(&store, [1; 16]).unwrap();
        assert_eq!(find(&store, [1; 16]), Some(first.clone()));
        let other = find(&store, [2; 16]).unwrap();
        assert_ne!(other, first);
        assert_eq!(find(&store, [2; 16]), Some(other));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn there_is_none_if_it_cannot_be_kept() {
        let root = std::env::temp_dir().join(new_id());
        std::fs::write(&root, "a file where the folder would be").unwrap();
        assert_eq!(find(&Store::new(root.clone()), [1; 16]), None);
        std::fs::remove_file(root).unwrap();
    }
}
