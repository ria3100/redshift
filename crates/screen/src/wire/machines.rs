// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The ways to other machines, and the files that only the app has. All that can take time is done on other
//! threads than the main one.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::Builder;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use redshift_core::log;
use redshift_core::text::visible;
use redshift_os::soon;
use redshift_protocol::envelope::{FROM_SCREEN, TO_SCREEN};
use redshift_protocol::known_hosts::{HostKey, KnownHosts};
use redshift_protocol::layout::{self, Layout};
use redshift_protocol::link::{Heard, Link};
use redshift_protocol::machines::{self, Machine};
use redshift_protocol::message::FromScreen;
use redshift_protocol::ssh::{
    Connected, Destination, Examined, Failure, Refusal, Running, Ssh, Stop, Wish,
};

use super::{Post, Sending};
use crate::machine::{Event, Found, Order, Why};

/// For a host to hear that the app leaves it.
const FAREWELL: Duration = Duration::from_secs(1);
/// The same for all of them, and for the files, when the app quits.
const LAST_FAREWELL: Duration = Duration::from_millis(500);

/// What there is under a number.
enum Line {
    Tries(Stop),
    /// A key that the user is to compare, after the one that it would replace.
    Key(Option<HostKey>, HostKey),
    Open(Open),
    /// The host is being told.
    Leaves(Stop),
}

struct Open {
    link: Link<FromScreen>,
    image: Sending,
    ssh: Running,
    stop: Stop,
}

enum Job {
    Load,
    Save(Vec<Machine>),
    LoadLayout,
    SaveLayout(Layout),
    Remember(u64, Option<HostKey>, HostKey),
    Forget(String),
    /// Nothing; it is dropped after all before.
    Last {
        _done: Sender<()>,
    },
}

#[derive(Clone)]
struct Lines(Arc<Mutex<HashMap<u64, Line>>>);

impl Lines {
    fn lock(&self) -> MutexGuard<'_, HashMap<u64, Line>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) struct Machines {
    lines: Lines,
    /// Files are changed one after the other.
    files: Option<Sender<Job>>,
    post: fn(Post),
}

fn tell(post: fn(Post), event: Event) {
    soon(move || post(Post::Machine(event)));
}

impl Machines {
    pub(super) fn new(post: fn(Post)) -> Self {
        Self {
            lines: Lines(Arc::default()),
            files: None,
            post,
        }
    }

    pub(super) fn carry_out(&mut self, order: Order) {
        match order {
            Order::Load => self.in_files(Job::Load),
            Order::Save(machines) => self.in_files(Job::Save(machines)),
            Order::Forget { key_name } => self.in_files(Job::Forget(key_name)),
            Order::Remember { number } => {
                let line = self.lines.lock().remove(&number);
                if let Some(Line::Key(before, key)) = line {
                    self.in_files(Job::Remember(number, before, key));
                }
            }
            Order::Connect {
                number,
                destination,
                starts,
            } => {
                let wish = if starts { Wish::Start } else { Wish::Join };
                self.connect(number, &destination, wish);
            }
            Order::Look {
                number,
                destination,
            } => self.look(number, &destination),
            Order::Examine {
                number,
                destination,
            } => self.examine(number, &destination),
            Order::Send { number, message } => {
                if let Some(Line::Open(open)) = self.lines.lock().get(&number) {
                    open.link.send(message);
                }
            }
            Order::Close { number } => self.close(number, FAREWELL, None),
            // The rest is done where that of the app is.
            Order::Wait { .. } | Order::Note(_) => {}
        }
    }

    pub(super) fn bring(&self, number: u64, id: String, data: Arc<str>) {
        if let Some(Line::Open(open)) = self.lines.lock().get_mut(&number) {
            open.image = Sending::begin(&open.link, id, data);
        }
    }

    pub(super) fn stop_bringing(&self, number: u64) {
        if let Some(Line::Open(open)) = self.lines.lock().get_mut(&number) {
            open.image = Sending::default();
        }
    }

    pub(super) fn load_layout(&mut self) {
        self.in_files(Job::LoadLayout);
    }

    pub(super) fn save_layout(&mut self, layout: Layout) {
        self.in_files(Job::SaveLayout(layout));
    }

    fn in_files(&mut self, job: Job) {
        let post = self.post;
        let files = self.files.get_or_insert_with(|| {
            let (files, jobs) = channel();
            let work = move || do_jobs(&jobs, post);
            if let Err(error) = Builder::new().name("machine-files".into()).spawn(work) {
                log::could_not("begin with the files about other machines", &error);
            }
            files
        });
        if files.send(job).is_err() {
            self.files = None;
        }
    }

    /// Runs `work` for `number` on a thread of its own. `failed` tells if there is none.
    fn begin(
        &self,
        number: u64,
        failed: impl FnOnce() -> Event,
        work: impl FnOnce(&Lines, Stop) + Send + 'static,
    ) {
        let (stop, lines) = (Stop::default(), self.lines.clone());
        self.lines.lock().insert(number, Line::Tries(stop.clone()));
        let thread = Builder::new().name("machine".into());
        if let Err(error) = thread.spawn(move || work(&lines, stop)) {
            log::could_not("begin to connect to another machine", &error);
            self.lines.lock().remove(&number);
            tell(self.post, failed());
        }
    }

    fn connect(&self, number: u64, to: &str, wish: Wish) {
        let post = self.post;
        let failed = move |why| Event::Tried {
            number,
            key_name: None,
            result: Err(why),
        };
        let Some(to) = Destination::new(to) else {
            return tell(post, failed(Why::NoDestination));
        };
        self.begin(
            number,
            move || failed(Why::Here),
            move |lines, stop| {
                let tried = Ssh::default().connect(&to, wish, &stop);
                let key_name = tried.name;
                match tried.result {
                    Ok(connected) => open(lines, number, key_name, connected, stop, post),
                    Err(failure) => {
                        if lines.lock().remove(&number).is_some() {
                            let result = Err(why(failure));
                            tell(
                                post,
                                Event::Tried {
                                    number,
                                    key_name,
                                    result,
                                },
                            );
                        }
                    }
                }
            },
        );
    }

    fn look(&self, number: u64, at: &str) {
        let post = self.post;
        let failed = move |why| Event::Looked {
            number,
            result: Err(why),
        };
        let Some(at) = Destination::new(at) else {
            return tell(post, failed(Why::NoDestination));
        };
        self.begin(
            number,
            move || failed(Why::Here),
            move |lines, stop| {
                let looked = Ssh::default().look(&at, &stop);
                let mut lines = lines.lock();
                if lines.remove(&number).is_none() {
                    return;
                }
                let result = match looked {
                    Ok(key) => {
                        let fingerprint = key.fingerprint();
                        lines.insert(number, Line::Key(None, key));
                        Ok(fingerprint)
                    }
                    Err(failure) => Err(why(failure)),
                };
                tell(post, Event::Looked { number, result });
            },
        );
    }

    fn examine(&self, number: u64, at: &str) {
        let post = self.post;
        let failed = move |why| Event::Examined {
            number,
            result: Err(why),
        };
        let Some(at) = Destination::new(at) else {
            return tell(post, failed(Why::NoDestination));
        };
        self.begin(
            number,
            move || failed(Why::Here),
            move |lines, stop| {
                let examined = Ssh::default().examine(&at, &stop);
                let mut lines = lines.lock();
                if lines.remove(&number).is_none() {
                    return;
                }
                let result = match examined {
                    Ok(Examined::Own { before, key }) => {
                        let found = Found::Keys {
                            before: before.as_ref().map(HostKey::fingerprint),
                            now: key.fingerprint(),
                        };
                        lines.insert(number, Line::Key(before, key));
                        Ok(found)
                    }
                    Ok(Examined::Users { clears }) => Ok(Found::Users { clears }),
                    Err(failure) => Err(why(failure)),
                };
                tell(post, Event::Examined { number, result });
            },
        );
    }

    /// `done` is dropped once the host was told, or cannot be.
    fn close(&self, number: u64, patience: Duration, done: Option<Sender<()>>) {
        let mut lines = self.lines.lock();
        match lines.remove(&number) {
            Some(Line::Tries(stop)) => stop.stop(),
            Some(Line::Open(open)) => {
                let stop = open.stop.clone();
                lines.insert(number, Line::Leaves(stop.clone()));
                let all = self.lines.clone();
                let work = move || {
                    leave(open, patience);
                    all.lock().remove(&number);
                    drop(done);
                };
                if Builder::new().name("machine".into()).spawn(work).is_err() {
                    stop.stop();
                    lines.remove(&number);
                }
            }
            Some(line @ Line::Leaves(_)) => {
                lines.insert(number, line);
            }
            Some(Line::Key(..)) | None => {}
        }
    }

    /// The app quits. No `ssh` is left after this.
    pub(super) fn finish(&mut self) {
        let (done, all_done) = channel();
        let numbers: Vec<u64> = self.lines.lock().keys().copied().collect();
        for number in numbers {
            self.close(number, LAST_FAREWELL, Some(done.clone()));
        }
        if self.files.is_some() {
            self.in_files(Job::Last { _done: done });
        } else {
            drop(done);
        }
        // Nothing is ever sent: it ends once all of them are done.
        let _ = all_done.recv_timeout(LAST_FAREWELL);
        for line in self.lines.lock().values() {
            if let Line::Leaves(stop) = line {
                stop.stop();
            }
        }
    }
}

fn open(
    lines: &Lines,
    number: u64,
    key_name: Option<String>,
    connected: Connected,
    stop: Stop,
    post: fn(Post),
) {
    let mut lines = lines.lock();
    if lines.remove(&number).is_none() {
        // Nobody wants it any more. Ending it takes time.
        drop(lines);
        return drop(connected);
    }
    // It is to be heard before anything from the host.
    let result = Ok(());
    tell(
        post,
        Event::Tried {
            number,
            key_name,
            result,
        },
    );
    let hear = move |what| {
        let at = seconds_now();
        tell(post, Event::Heard { number, what, at });
    };
    // Only `ssh` has the other end, and it made sure of the machine.
    let trusts = |_: &_| true;
    let limits = (FROM_SCREEN, TO_SCREEN);
    match Link::new(&connected.stream, limits, None, trusts, hear) {
        Ok(link) => {
            let ssh = connected.ssh;
            let image = Sending::default();
            let open = Open {
                link,
                image,
                ssh,
                stop,
            };
            lines.insert(number, Line::Open(open));
        }
        Err(error) => {
            drop(lines);
            log::could_not("talk to another machine", &error);
            hear(Heard::Closed);
        }
    }
}

/// What the clock shows, in seconds since 1970.
fn seconds_now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
    })
}

fn leave(open: Open, patience: Duration) {
    let Open {
        link,
        image,
        mut ssh,
        ..
    } = open;
    drop(image);
    let start = Instant::now();
    link.send(FromScreen::Leave);
    link.finish(patience);
    ssh.wait(patience.saturating_sub(start.elapsed()));
}

fn do_jobs(jobs: &Receiver<Job>, post: fn(Post)) {
    for job in jobs {
        match job {
            Job::Load => match machines::load() {
                Ok(machines) => tell(post, Event::Loaded(machines)),
                Err(error) => {
                    log::could_not("read the list of other machines", &error);
                    tell(post, Event::Unreadable);
                }
            },
            Job::Save(machines) => {
                let saved = machines::save(&machines);
                if let Err(error) = &saved {
                    log::could_not("save the list of other machines", error);
                }
                tell(post, Event::Saved(saved.is_ok()));
            }
            Job::LoadLayout => {
                // What cannot be read is set aside.
                let layout = layout::load().unwrap_or_else(|error| {
                    log::could_not("read how the sidebar was arranged", &error);
                    Layout::default()
                });
                soon(move || post(Post::Arranged(layout)));
            }
            Job::SaveLayout(layout) => {
                if let Err(error) = layout::save(&layout) {
                    log::could_not("save how the sidebar is arranged", &error);
                }
            }
            Job::Remember(number, before, key) => {
                let keys = KnownHosts::own();
                let is_done = match before {
                    Some(before) => keys.replace(&before, &key),
                    None => keys.add(&key),
                }
                .is_ok();
                tell(post, Event::Remembered { number, is_done });
            }
            // It is in the log if that fails. A key that stays lets nobody in.
            Job::Forget(key_name) => {
                let _ = KnownHosts::own().remove(&key_name);
            }
            Job::Last { .. } => {}
        }
    }
}

fn why(failure: Failure) -> Why {
    match failure {
        Failure::Refused(refusal) => match refusal {
            Refusal::UnknownKey => Why::UnknownKey,
            Refusal::ChangedKey => Why::ChangedKey,
            Refusal::RevokedKey => Why::RevokedKey,
            Refusal::NoSuchName => Why::NoSuchName,
            Refusal::NoAnswer => Why::NoAnswer,
            Refusal::NotListening => Why::NotListening,
            Refusal::NotLetIn => Why::NotLetIn,
        },
        Failure::Other(words) => Why::Other(visible(&words).into_owned()),
        Failure::NoRedshift => Why::NoRedshift,
        Failure::NoLine => Why::NoLine,
        Failure::Told(opened) => Why::Told(opened.state),
        Failure::Late => Why::Late,
        Failure::Keys(_) => Why::Keys,
        Failure::Stopped | Failure::Io(_) => Why::Here,
    }
}
