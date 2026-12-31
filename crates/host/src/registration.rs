// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Having macOS start the keeper at login. That is for one app at one place: once the app is another,
//! macOS does not start the keeper, but still calls it enabled. So it is noted for which app it was
//! registered, and a host of another registers it again. Doing so ends the keeper, not the host.
//!
//! For an app without a certificate macOS goes on asking for the signature of the one before, also of
//! what is registered anew, until it failed to start that twice. So only a keeper that runs counts,
//! and it is registered once more if none came in that time.

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use redshift_core::id::new_id;
use redshift_core::launched::{Keeper, Registered};
use redshift_core::store::Store;

use crate::macos::bundle_id;
use crate::macos::code::own_hash;
use crate::macos::login_item::Agent;
use crate::macos::process::own_program;
use crate::socket::Lock;
use crate::{keep, profile};

/// Ends the label of the keeper, after the bundle ID. `scripts/bundle.sh` makes its property list.
const LABEL_SUFFIX: &str = ".keeper";

/// Who has the lock of this file in the data may change the registration.
const LOCK: &str = "keeper.registration";

/// How often it is registered before that is left to the next host.
const MOST_ATTEMPTS: usize = 3;
/// For a keeper to come. macOS starts one that failed again after 10 s.
const PATIENCE: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(250);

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
    /// It may start. That does not tell whether it can.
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

    /// Whether the keeper of `own` runs, also if it leaves the host alone.
    fn runs(&self, data: &Path, own: &Registered) -> bool {
        keep::running(data).as_ref() == Some(own)
    }

    fn nap(&self) {
        std::thread::sleep(POLL);
    }
}

/// Registers the keeper again if the user wants one and it is not registered for the app `own`. Takes
/// a while if macOS does not start it, but others can change the registration meanwhile.
fn renew(service: &impl Service, data: &Path, own: &Registered) -> Result<(), String> {
    let attempt = new_id();
    for is_first in std::iter::once(true).chain(std::iter::repeat_n(false, MOST_ATTEMPTS - 1)) {
        if register(service, data, own, &attempt, is_first)? == Outcome::Settled {
            return Ok(());
        }
        if comes(service, data, own) {
            let _lock = lock(data)?;
            let store = Store::new(data);
            return if is_last(&store, &attempt)? {
                note(&store, Some(own), None)
            } else {
                Ok(())
            };
        }
    }
    Err("macOS does not start it".into())
}

#[derive(PartialEq, Eq)]
enum Outcome {
    /// There is nothing more to do for this attempt.
    Settled,
    /// The keeper is to come now.
    Awaited,
}

fn register(
    service: &impl Service,
    data: &Path,
    own: &Registered,
    attempt: &str,
    is_first: bool,
) -> Result<Outcome, String> {
    let _lock = lock(data)?;
    let store = Store::new(data);
    let Some(keeper) = load(&store)? else {
        return Ok(Outcome::Settled);
    };
    let state = service.state();
    if is_first {
        if state.is_registered() && keeper.registered.as_ref() == Some(own) {
            return Ok(Outcome::Settled);
        }
    } else if !is_last(&store, attempt)? {
        return Ok(Outcome::Settled);
    }
    // One that is not allowed any more, or came after all.
    let is_done = match state {
        State::NeedsApproval => !is_first,
        State::Enabled => service.runs(data, own),
        State::NotRegistered | State::NotFound => false,
    };
    if is_done {
        note(&store, Some(own), None)?;
        return Ok(Outcome::Settled);
    }
    // If this does not come to its end, the next host does it.
    note(&store, None, Some(attempt))?;
    if state.is_registered() {
        service.unregister()?;
    }
    let done = service.register();
    // It is registered also if the user has to allow it, which counts as an error. It cannot run then.
    match (service.state(), done) {
        (State::NeedsApproval, _) => {
            note(&store, Some(own), None)?;
            Ok(Outcome::Settled)
        }
        (State::Enabled, Ok(())) => Ok(Outcome::Awaited),
        (_, Err(error)) => Err(error),
        (state, Ok(())) => Err(format!("it is {state:?} after that")),
    }
}

/// Waits until the keeper runs. Returns whether it does.
fn comes(service: &impl Service, data: &Path, own: &Registered) -> bool {
    let looks = PATIENCE.as_millis() / POLL.as_millis();
    (0..looks).any(|_| {
        service.runs(data, own) || {
            service.nap();
            false
        }
    })
}

/// Not so if the user wants no keeper any more, or another attempt began.
fn is_last(store: &Store, attempt: &str) -> Result<bool, String> {
    let keeper = load(store)?;
    Ok(keeper.is_some_and(|keeper| keeper.attempt.as_deref() == Some(attempt)))
}

fn lock(data: &Path) -> Result<Lock, String> {
    Lock::wait_for(data, LOCK).map_err(|error| error.to_string())
}

fn load(store: &Store) -> Result<Option<Keeper>, String> {
    store.load_keeper().map_err(|error| error.to_string())
}

fn note(
    store: &Store,
    registered: Option<&Registered>,
    attempt: Option<&str>,
) -> Result<(), String> {
    let saved = store.save_keeper(&Keeper {
        registered: registered.cloned(),
        attempt: attempt.map(Into::into),
    });
    saved.map_err(|error| error.to_string())
}

/// The user wants a keeper. If it cannot be registered, all is as before.
fn turn_on(service: &impl Service, data: &Path, own: &Registered) -> Result<(), String> {
    let was_on = {
        let _lock = lock(data)?;
        let store = Store::new(data);
        let was_on = load(&store)?.is_some();
        if !was_on {
            note(&store, None, None)?;
        }
        was_on
    };
    renew(service, data, own).inspect_err(|_| {
        if !was_on && let Err(error) = turn_off(service, data) {
            eprintln!("redshift: the keeper is still registered: {error}");
        }
    })
}

/// The user wants none any more.
fn turn_off(service: &impl Service, data: &Path) -> Result<(), String> {
    let _lock = lock(data)?;
    if service.state().is_registered() {
        service.unregister()?;
    }
    let removed = Store::new(data).remove_keeper();
    removed.map_err(|error| error.to_string())
}

/// What a keeper of this app is registered for.
pub(crate) fn own_app() -> Result<Registered, String> {
    Ok(Registered {
        code: own_hash().ok_or("the signature of this app cannot be read")?,
        program: own_program().map_err(|error| error.to_string())?.to_owned(),
    })
}

/// Runs `act` for this app and the data.
fn with_own<R>(
    act: impl FnOnce(&Agent, &Path, &Registered) -> Result<R, String>,
) -> Result<R, String> {
    if !profile::may_be_kept() {
        return Err("no keeper may be registered for this data".into());
    }
    let id = bundle_id().ok_or("this is not an app")?;
    let agent = Agent::new(&format!("{id}{LABEL_SUFFIX}"));
    act(&agent, &profile::data(), &own_app()?)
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
        Some("off") => with_own(|service, data, _| turn_off(service, data)),
        Some("status") => Ok(()),
        _ => return 2,
    };
    let now = with_own(|service, data, own| {
        let (state, keeper) = (service.state(), Store::new(data).load_keeper());
        let running = keep::running(data);
        Ok(format!(
            "{state:?}\nnoted: {keeper:?}\nrunning: {running:?}\nthis app: {own:?}"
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
        /// How many keepers that are registered do not start, from now on.
        broken: Cell<usize>,
        running: RefCell<Option<Registered>>,
        /// What a keeper that starts is of.
        app: RefCell<Registered>,
        calls: RefCell<Vec<&'static str>>,
        naps: Cell<u32>,
        /// What the user does in the first nap.
        meanwhile: Cell<Option<fn(&Self)>>,
        data: PathBuf,
    }

    impl Fake {
        fn new(state: State) -> Self {
            Self {
                state: Cell::new(state),
                leads_to: Cell::new(State::Enabled),
                fails: Cell::new(None),
                broken: Cell::new(0),
                running: RefCell::default(),
                app: RefCell::new(app("", "")),
                calls: RefCell::default(),
                naps: Cell::new(0),
                meanwhile: Cell::new(None),
                data: std::env::temp_dir().join(format!("redshift-keeper-{}", new_id())),
            }
        }

        /// One with a keeper of `app` that runs.
        fn kept(app: &Registered) -> Self {
            let fake = Self::new(State::NotFound);
            fake.turn_on(app).unwrap();
            fake.calls();
            fake
        }

        fn renew(&self, app: &Registered) -> Result<(), String> {
            self.app.replace(app.clone());
            renew(self, &self.data, app)
        }

        fn turn_on(&self, app: &Registered) -> Result<(), String> {
            self.app.replace(app.clone());
            turn_on(self, &self.data, app)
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
            Store::new(&self.data).load_keeper().unwrap()
        }

        /// Whether the next host is to register it.
        fn is_undone(&self) -> bool {
            self.noted()
                .is_some_and(|keeper| keeper.registered.is_none())
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data);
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
            if self.state.get() == State::Enabled {
                if let Some(broken) = self.broken.get().checked_sub(1) {
                    self.broken.set(broken);
                } else {
                    self.running.replace(Some(self.app.borrow().clone()));
                }
            }
            done
        }

        fn unregister(&self) -> Result<(), String> {
            self.call("unregister")?;
            self.state.set(State::NotRegistered);
            self.running.take();
            Ok(())
        }

        fn runs(&self, _: &Path, own: &Registered) -> bool {
            self.running.borrow().as_ref() == Some(own)
        }

        fn nap(&self) {
            self.naps.set(self.naps.get() + 1);
            if let Some(act) = self.meanwhile.take() {
                act(self);
            }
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
            attempt: None,
        }
    }

    const AGAIN: [&str; 2] = ["unregister", "register"];

    #[test]
    fn nothing_is_registered_that_the_user_does_not_want() {
        for state in [State::NotFound, State::NotRegistered, State::Enabled] {
            let fake = Fake::new(state);
            fake.renew(&app("a", "/A")).unwrap();
            assert_eq!((fake.calls(), fake.noted()), (vec![], None));
        }
    }

    #[test]
    fn another_app_or_place_is_registered_again() {
        let first = app("a", "/A");
        let fake = Fake::new(State::NotFound);
        fake.turn_on(&first).unwrap();
        assert_eq!(
            (fake.calls(), fake.noted()),
            (vec!["register"], Some(keeper(&first)))
        );
        fake.renew(&first).unwrap();
        assert_eq!(fake.calls(), [""; 0], "it is the same");
        // macOS says of each that it is enabled.
        for other in [app("b", "/A"), app("b", "/B")] {
            fake.renew(&other).unwrap();
            assert_eq!(fake.calls(), AGAIN, "{other:?}");
            assert_eq!(fake.noted(), Some(keeper(&other)));
        }
        fake.state.set(State::NotRegistered);
        fake.renew(&app("b", "/B")).unwrap();
        assert_eq!(fake.calls(), ["register"], "it was taken away");
        assert_eq!(fake.naps.get(), 0);
    }

    #[test]
    fn one_that_does_not_start_is_registered_once_more() {
        let new = app("b", "/A");
        let looks = u32::try_from(PATIENCE.as_millis() / POLL.as_millis()).unwrap();
        let fake = Fake::kept(&app("a", "/A"));
        fake.broken.set(1);
        fake.renew(&new).unwrap();
        assert_eq!(fake.calls(), [AGAIN, AGAIN].concat());
        assert_eq!(fake.naps.take(), looks);
        assert_eq!(fake.noted(), Some(keeper(&new)));
        // It never starts.
        let newer = app("c", "/A");
        fake.broken.set(usize::MAX);
        assert!(fake.renew(&newer).is_err());
        assert_eq!(fake.calls(), [AGAIN; MOST_ATTEMPTS].concat());
        assert_eq!(fake.naps.take(), looks * 3);
        assert!(fake.is_undone());
        fake.broken.set(0);
        fake.renew(&newer).unwrap();
        assert_eq!(
            (fake.calls(), fake.noted()),
            (AGAIN.into(), Some(keeper(&newer)))
        );
    }

    #[test]
    fn what_the_user_does_meanwhile_counts() {
        let new = app("b", "/A");
        let after = |act: fn(&Fake)| {
            let fake = Fake::kept(&app("a", "/A"));
            fake.broken.set(1);
            fake.meanwhile.set(Some(act));
            fake.renew(&new).unwrap();
            fake
        };
        // Off. It has the lock for that, though the attempt waits.
        let fake = after(|fake| turn_off(fake, &fake.data).unwrap());
        assert_eq!(fake.calls(), [&AGAIN[..], &["unregister"]].concat());
        assert_eq!((fake.state(), fake.noted()), (State::NotRegistered, None));
        // Off and on.
        let fake = after(|fake| {
            turn_off(fake, &fake.data).unwrap();
            fake.turn_on(&app("b", "/A")).unwrap();
        });
        assert_eq!(fake.calls(), [AGAIN, AGAIN].concat());
        assert_eq!(fake.noted(), Some(keeper(&new)));
        // Off in the settings of macOS.
        let fake = after(|fake| fake.state.set(State::NeedsApproval));
        assert_eq!(
            (fake.calls(), fake.noted()),
            (AGAIN.into(), Some(keeper(&new)))
        );
    }

    #[test]
    fn what_failed_on_the_way_is_done_by_the_next_host() {
        let (old, new) = (app("a", "/A"), app("b", "/A"));
        for (fails, first, then) in [
            ("unregister", vec!["unregister"], AGAIN.to_vec()),
            ("register", AGAIN.to_vec(), vec!["register"]),
        ] {
            let fake = Fake::kept(&old);
            fake.fails.set(Some(fails));
            assert!(fake.renew(&new).is_err());
            assert!(fake.calls() == first && fake.is_undone());
            fake.fails.set(None);
            fake.renew(&new).unwrap();
            assert_eq!((fake.calls(), fake.noted()), (then, Some(keeper(&new))));
        }
        // The host ended while it waited. The keeper came, or not.
        for (running, calls) in [(Some(new.clone()), vec![]), (None, AGAIN.to_vec())] {
            let fake = Fake::kept(&old);
            note(&Store::new(&fake.data), None, Some("before")).unwrap();
            fake.running.replace(running);
            fake.renew(&new).unwrap();
            assert_eq!((fake.calls(), fake.noted()), (calls, Some(keeper(&new))));
        }
        // macOS says that it did, but there is none.
        let fake = Fake::kept(&old);
        fake.leads_to.set(State::NotFound);
        assert!(fake.renew(&new).is_err() && fake.is_undone());
    }

    #[test]
    fn one_that_the_user_has_to_allow_is_registered() {
        let own = app("a", "/A");
        for fails in [None, Some("register")] {
            let fake = Fake::new(State::NotRegistered);
            fake.leads_to.set(State::NeedsApproval);
            fake.fails.set(fails);
            fake.turn_on(&own).unwrap();
            assert_eq!(fake.noted(), Some(keeper(&own)));
            fake.calls();
            fake.renew(&own).unwrap();
            assert_eq!(fake.calls(), [""; 0], "it is not tried over and over");
            assert_eq!(fake.naps.get(), 0);
        }
    }

    #[test]
    fn turning_it_on_or_off_is_done_or_not() {
        let own = app("a", "/A");
        let fake = Fake::new(State::NotFound);
        fake.fails.set(Some("register"));
        assert!(fake.turn_on(&own).is_err());
        assert_eq!(fake.noted(), None);
        // macOS has it, but it does not start.
        fake.fails.set(None);
        fake.broken.set(MOST_ATTEMPTS);
        assert!(fake.turn_on(&own).is_err());
        assert_eq!((fake.state(), fake.noted()), (State::NotRegistered, None));
        fake.turn_on(&own).unwrap();
        fake.fails.set(Some("register"));
        assert!(fake.turn_on(&app("b", "/A")).is_err());
        assert!(fake.is_undone(), "the user still wants it");
        fake.fails.set(None);
        fake.turn_on(&own).unwrap();
        fake.fails.set(Some("unregister"));
        assert!(turn_off(&fake, &fake.data).is_err());
        assert_eq!(fake.noted(), Some(keeper(&own)), "it is still there");
        fake.fails.set(None);
        fake.calls();
        turn_off(&fake, &fake.data).unwrap();
        turn_off(&fake, &fake.data).unwrap();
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
