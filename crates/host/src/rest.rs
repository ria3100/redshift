// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! That the user stopped the host. It counts until a host starts or the user logs in again. Only
//! who holds the lock of the data writes it.

use redshift_core::store::Store;

use crate::macos::process::login;

/// A failure is only told: the host ends all the same.
pub(crate) fn begin(store: &Store) {
    let Some(login) = login() else {
        eprintln!("redshift: the login of the host is not known");
        return;
    };
    if let Err(error) = store.save_rest(&login) {
        eprintln!("redshift: could not save that the host was stopped: {error}");
    }
}

pub(crate) fn end(store: &Store) {
    if let Err(error) = store.remove_rest() {
        eprintln!("redshift: could not remove that the host was stopped: {error}");
    }
}

pub(crate) fn is_on(store: &Store) -> bool {
    let stopped = store.load_rest().ok().flatten();
    stopped.is_some() && stopped == login()
}

#[cfg(test)]
mod tests {
    use redshift_core::id::new_id;
    use redshift_core::launched::Login;

    use super::*;

    #[test]
    fn it_lasts_for_this_login_or_until_a_host_starts() {
        let folder = std::env::temp_dir().join(format!("redshift-rest-{}", new_id()));
        let store = Store::new(folder.clone());
        assert!(!is_on(&store));
        end(&store);
        begin(&store);
        assert!(is_on(&store));
        end(&store);
        assert!(!is_on(&store));
        let now = login().unwrap();
        let later = Login {
            session: now.session + 1,
            ..now.clone()
        };
        let restarted = Login {
            boot: "another".into(),
            ..now
        };
        for other in [later, restarted] {
            store.save_rest(&other).unwrap();
            assert!(!is_on(&store), "{other:?}");
        }
        let _ = std::fs::remove_dir_all(folder);
    }
}
