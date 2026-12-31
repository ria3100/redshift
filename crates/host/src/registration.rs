// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Having macOS start the keeper at login. That is for one app at one place: once the app is another,
//! macOS does not start the keeper, but still calls it enabled. So it is noted for which app it was
//! registered, and a host of another registers it again. Doing so ends the keeper, not the host.

use std::ffi::OsStr;
use std::sync::{Mutex, PoisonError};

use redshift_core::launched::{Keeper, Registered};
use redshift_core::store::Store;

use crate::macos::bundle_id;
use crate::macos::code::own_hash;
use crate::macos::login_item::Agent;
use crate::macos::process::own_program;
use crate::profile;

/// Ends the label of the keeper, after the bundle ID. `scripts/bundle.sh` makes its property list.
const LABEL_SUFFIX: &str = ".keeper";

/// Has a debug build register its keeper, for trying it: `on`, `off` or `status`.
pub const ARGUMENT: Option<&str> = if cfg!(debug_assertions) {
    Some("--registration")
} else {
    None
};

/// What macOS says of the keeper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    NotRegistered,
    /// It may start. Whether it can is not told.
    Enabled,
    /// The user has to allow it in the settings.
    NeedsApproval,
    NotFound,
}

impl State {
    fn is_registered(self) -> bool {
        matches!(self, Self::Enabled | Self::NeedsApproval)
    }
}

pub(crate) trait Service {
    fn state(&self) -> State;
    fn register(&self) -> Result<(), String>;
    /// Also ends it if it runs.
    fn unregister(&self) -> Result<(), String>;
}

/// Registers the keeper again if the user wants one and it is not registered for the app `own`.
fn renew(service: &impl Service, store: &Store, own: &Registered) -> Result<(), String> {
    let Some(keeper) = store.load_keeper().map_err(|error| error.to_string())? else {
        return Ok(());
    };
    let is_registered = service.state().is_registered();
    if is_registered && keeper.registered.as_ref() == Some(own) {
        return Ok(());
    }
    // If this does not come to its end, the next host does it.
    note(store, None)?;
    if is_registered {
        service.unregister()?;
    }
    let done = service.register();
    // It is registered also if the user has to allow it, which counts as an error.
    match (service.state(), done) {
        (State::NeedsApproval, _) | (State::Enabled, Ok(())) => note(store, Some(own.clone())),
        (_, Err(error)) => Err(error),
        (state, Ok(())) => Err(format!("it is {state:?} after that")),
    }
}

fn note(store: &Store, registered: Option<Registered>) -> Result<(), String> {
    let saved = store.save_keeper(&Keeper { registered });
    saved.map_err(|error| error.to_string())
}

/// The user wants a keeper. If it cannot be registered, all is as before.
fn turn_on(service: &impl Service, store: &Store, own: &Registered) -> Result<(), String> {
    let was_on = store.load_keeper().ok().flatten().is_some();
    if !was_on {
        note(store, None)?;
    }
    renew(service, store, own).inspect_err(|_| {
        if !was_on && let Err(error) = turn_off(service, store) {
            eprintln!("redshift: the keeper is still registered: {error}");
        }
    })
}

/// The user wants none any more.
fn turn_off(service: &impl Service, store: &Store) -> Result<(), String> {
    if service.state().is_registered() {
        service.unregister()?;
    }
    store.remove_keeper().map_err(|error| error.to_string())
}

/// Runs `act` for this app. One at a time.
fn with_own<R>(
    act: impl FnOnce(&Agent, &Store, &Registered) -> Result<R, String>,
) -> Result<R, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    if !profile::may_be_kept() {
        return Err("no keeper may be registered for this data".into());
    }
    let id = bundle_id().ok_or("this is not an app")?;
    let own = Registered {
        code: own_hash().ok_or("the signature of this app cannot be read")?,
        program: own_program().map_err(|error| error.to_string())?.to_owned(),
    };
    let agent = Agent::new(&format!("{id}{LABEL_SUFFIX}"));
    act(&agent, &profile::store(), &own)
}

/// For a host that starts. It goes on meanwhile. Without a wish of the user, macOS is not even asked.
pub(crate) fn renew_soon() {
    if !matches!(profile::store().load_keeper(), Ok(Some(_))) || !profile::may_be_kept() {
        return;
    }
    let renews = std::thread::Builder::new()
        .name("registration".into())
        .spawn(|| {
            if let Err(error) = with_own(renew) {
                eprintln!("redshift: the keeper could not be registered again: {error}");
            }
        });
    if let Err(error) = renews {
        eprintln!("redshift: the keeper could not be registered again: {error}");
    }
}

/// What [`ARGUMENT`] is for. Returns the exit code.
pub fn run(what: Option<&OsStr>) -> i32 {
    if !bundle_id().is_some_and(|id| id.ends_with(profile::TEST_BUNDLE_SUFFIX)) {
        eprintln!("redshift: only a test build registers its keeper like this");
        return 2;
    }
    let done = match what.and_then(OsStr::to_str) {
        Some("on") => with_own(turn_on),
        Some("off") => with_own(|service, store, _| turn_off(service, store)),
        Some("status") => Ok(()),
        _ => return 2,
    };
    let now = with_own(|service, store, own| {
        let keeper = store.load_keeper();
        Ok(format!(
            "{:?}\nnoted: {keeper:?}\nthis app: {own:?}",
            service.state()
        ))
    });
    match (&done, now) {
        (_, Ok(now)) => eprintln!("{now}"),
        (_, Err(error)) => eprintln!("redshift: {error}"),
    }
    if let Err(error) = &done {
        eprintln!("redshift: {error}");
    }
    i32::from(done.is_err())
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;

    use redshift_core::id::new_id;

    use super::*;

    /// Stands in for macOS.
    struct Fake {
        state: Cell<State>,
        /// What registering leads to.
        leads_to: Cell<State>,
        fails: Cell<Option<&'static str>>,
        calls: RefCell<Vec<&'static str>>,
        store: Store,
        folder: PathBuf,
    }

    impl Fake {
        fn new(state: State) -> Self {
            let folder = std::env::temp_dir().join(format!("redshift-keeper-{}", new_id()));
            Self {
                state: Cell::new(state),
                leads_to: Cell::new(State::Enabled),
                fails: Cell::new(None),
                calls: RefCell::default(),
                store: Store::new(folder.clone()),
                folder,
            }
        }

        fn call(&self, name: &'static str) -> Result<(), String> {
            self.calls.borrow_mut().push(name);
            if self.fails.get() == Some(name) {
                return Err(name.into());
            }
            Ok(())
        }

        fn calls(&self) -> Vec<&'static str> {
            self.calls.take()
        }

        fn noted(&self) -> Option<Keeper> {
            self.store.load_keeper().unwrap()
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    impl Service for Fake {
        fn state(&self) -> State {
            self.state.get()
        }

        fn register(&self) -> Result<(), String> {
            let done = self.call("register");
            if done.is_ok() || self.leads_to.get() == State::NeedsApproval {
                self.state.set(self.leads_to.get());
            }
            done
        }

        fn unregister(&self) -> Result<(), String> {
            self.call("unregister")?;
            self.state.set(State::NotRegistered);
            Ok(())
        }
    }

    fn app(code: &str, program: &str) -> Registered {
        Registered {
            code: code.into(),
            program: program.into(),
        }
    }

    fn keeper(app: &Registered) -> Keeper {
        Keeper {
            registered: Some(app.clone()),
        }
    }

    const UNDONE: Option<Keeper> = Some(Keeper { registered: None });

    #[test]
    fn nothing_is_registered_that_the_user_does_not_want() {
        for state in [State::NotFound, State::NotRegistered, State::Enabled] {
            let fake = Fake::new(state);
            renew(&fake, &fake.store, &app("a", "/A")).unwrap();
            assert_eq!((fake.calls(), fake.noted()), (vec![], None));
        }
    }

    #[test]
    fn another_app_or_place_is_registered_again() {
        let first = app("a", "/A");
        let fake = Fake::new(State::NotFound);
        turn_on(&fake, &fake.store, &first).unwrap();
        assert_eq!(
            (fake.calls(), fake.noted()),
            (vec!["register"], Some(keeper(&first)))
        );
        renew(&fake, &fake.store, &first).unwrap();
        assert_eq!(fake.calls(), [""; 0], "it is the same");
        // macOS says of each that it is enabled.
        for other in [app("b", "/A"), app("b", "/B")] {
            renew(&fake, &fake.store, &other).unwrap();
            assert_eq!(fake.calls(), ["unregister", "register"], "{other:?}");
            assert_eq!(fake.noted(), Some(keeper(&other)));
        }
        fake.state.set(State::NotRegistered);
        renew(&fake, &fake.store, &app("b", "/B")).unwrap();
        assert_eq!(fake.calls(), ["register"], "it was taken away");
    }

    #[test]
    fn what_failed_on_the_way_is_done_by_the_next_host() {
        let (old, new) = (app("a", "/A"), app("b", "/A"));
        for (fails, first, then) in [
            (
                "unregister",
                vec!["unregister"],
                vec!["unregister", "register"],
            ),
            ("register", vec!["unregister", "register"], vec!["register"]),
        ] {
            let fake = Fake::new(State::Enabled);
            note(&fake.store, Some(old.clone())).unwrap();
            fake.fails.set(Some(fails));
            assert!(renew(&fake, &fake.store, &new).is_err());
            assert_eq!((fake.calls(), fake.noted()), (first, UNDONE));
            fake.fails.set(None);
            renew(&fake, &fake.store, &new).unwrap();
            assert_eq!((fake.calls(), fake.noted()), (then, Some(keeper(&new))));
        }
        // It ended right after macOS had registered it.
        let fake = Fake::new(State::Enabled);
        note(&fake.store, None).unwrap();
        renew(&fake, &fake.store, &new).unwrap();
        assert_eq!(fake.calls(), ["unregister", "register"]);
        // macOS says that it did, but there is none.
        fake.leads_to.set(State::NotFound);
        assert!(renew(&fake, &fake.store, &old).is_err());
        assert_eq!(fake.noted(), UNDONE);
    }

    #[test]
    fn one_that_the_user_has_to_allow_is_registered() {
        let own = app("a", "/A");
        for fails in [None, Some("register")] {
            let fake = Fake::new(State::NotRegistered);
            fake.leads_to.set(State::NeedsApproval);
            fake.fails.set(fails);
            turn_on(&fake, &fake.store, &own).unwrap();
            assert_eq!(fake.noted(), Some(keeper(&own)));
            fake.calls();
            renew(&fake, &fake.store, &own).unwrap();
            assert_eq!(fake.calls(), [""; 0], "it is not tried over and over");
        }
    }

    #[test]
    fn turning_it_on_or_off_is_done_or_not() {
        let own = app("a", "/A");
        let fake = Fake::new(State::NotFound);
        fake.fails.set(Some("register"));
        assert!(turn_on(&fake, &fake.store, &own).is_err());
        assert_eq!(fake.noted(), None);
        // macOS has it, but says that it failed.
        fake.state.set(State::Enabled);
        assert!(turn_on(&fake, &fake.store, &own).is_err());
        assert_eq!((fake.state(), fake.noted()), (State::NotRegistered, None));
        fake.fails.set(None);
        turn_on(&fake, &fake.store, &own).unwrap();
        fake.fails.set(Some("register"));
        assert!(turn_on(&fake, &fake.store, &app("b", "/A")).is_err());
        assert_eq!(fake.noted(), UNDONE, "the user still wants it");
        fake.fails.set(None);
        turn_on(&fake, &fake.store, &own).unwrap();
        fake.fails.set(Some("unregister"));
        assert!(turn_off(&fake, &fake.store).is_err());
        assert_eq!(fake.noted(), Some(keeper(&own)), "it is still there");
        fake.fails.set(None);
        fake.calls();
        turn_off(&fake, &fake.store).unwrap();
        turn_off(&fake, &fake.store).unwrap();
        assert_eq!((fake.calls(), fake.noted()), (vec!["unregister"], None));
    }

    #[test]
    fn this_program_has_a_hash() {
        let hash = own_hash().unwrap();
        assert!(
            hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "{hash}"
        );
    }
}
