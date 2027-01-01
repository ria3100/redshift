// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! That the user stopped the host. It counts until a host starts or the user logs in again. Only
//! who holds the lock of the data writes it.
//!
//! A command can be in another login than the keeper, as over SSH. So its mark names none, and the
//! keeper that waits by then puts in its own. One that is there when a keeper starts is from before.

use redshift_core::launched::Login;
use redshift_core::log;
use redshift_core::store::Store;

/// That of this process.
fn login() -> Option<Login> {
    let login = redshift_os::process::login()?;
    Some(Login {
        boot: login.boot,
        session: Some(login.session),
    })
}

/// The host ends for the user.
pub fn begin(store: &Store) {
    save(store, login());
}

/// The user stopped the host while there was none.
pub fn begin_unclaimed(store: &Store) {
    let login = login();
    save(
        store,
        login.map(|login| Login {
            session: None,
            ..login
        }),
    );
}

/// A failure is only told: the host ends all the same.
fn save(store: &Store, login: Option<Login>) {
    let Some(login) = login else {
        log::could_not_for("note that the host was stopped", "this login is not known");
        return;
    };
    if let Err(error) = store.save_rest(&login) {
        log::could_not("note that the host was stopped", &error);
    }
}

pub fn end(store: &Store) {
    if let Err(error) = store.remove_rest() {
        log::could_not("forget that the host was stopped", &error);
    }
}

pub fn is_on(store: &Store) -> bool {
    let stopped = load(store).zip(login());
    stopped.is_some_and(|(stopped, now)| {
        stopped.boot == now.boot && (stopped.session.is_none() || stopped.session == now.session)
    })
}

/// For a process in another login than the host's, as over SSH: it does not know whether the login
/// that the host was stopped in is over.
pub fn may_be_on(store: &Store) -> bool {
    let stopped = load(store).zip(login());
    stopped.is_some_and(|(stopped, now)| stopped.boot == now.boot)
}

pub fn is_unclaimed(store: &Store) -> bool {
    load(store).is_some_and(|stopped| stopped.session.is_none())
}

/// For a keeper that waited already when the mark was made.
pub fn claim(store: &Store) {
    if is_unclaimed(store) {
        begin(store);
    }
}

/// For a keeper that starts.
pub fn drop_unclaimed(store: &Store) {
    if is_unclaimed(store) {
        end(store);
    }
}

fn load(store: &Store) -> Option<Login> {
    store.load_rest().ok().flatten()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use redshift_core::id::new_id;

    use super::*;

    struct Data(PathBuf, Store);

    impl Data {
        fn new() -> Self {
            let folder = std::env::temp_dir().join(format!("redshift-rest-{}", new_id()));
            Self(folder.clone(), Store::new(folder))
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn it_lasts_for_this_login_or_until_a_host_starts() {
        let data = Data::new();
        let store = &data.1;
        assert!(!is_on(store));
        end(store);
        begin(store);
        assert!(is_on(store) && !is_unclaimed(store));
        end(store);
        assert!(!is_on(store) && !may_be_on(store));
        let now = login().unwrap();
        let later = Login {
            session: now.session.map(|session| session + 1),
            ..now.clone()
        };
        let restarted = Login {
            boot: "another".into(),
            ..now
        };
        for other in [later, restarted] {
            store.save_rest(&other).unwrap();
            claim(store);
            drop_unclaimed(store);
            assert_eq!(load(store).as_ref(), Some(&other));
            assert!(!is_on(store), "{other:?}");
            assert_eq!(may_be_on(store), other.boot != "another");
        }
    }

    #[test]
    fn a_mark_without_a_login_is_for_the_keeper_that_waits() {
        let data = Data::new();
        let store = &data.1;
        begin_unclaimed(store);
        assert!(is_on(store) && is_unclaimed(store));
        claim(store);
        assert_eq!(load(store), login(), "it ends with this login");
        drop_unclaimed(store);
        assert!(is_on(store), "a keeper that starts again leaves it");
        begin_unclaimed(store);
        drop_unclaimed(store);
        assert!(!is_on(store) && load(store).is_none());
    }
}
