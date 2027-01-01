// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Does what [`App`](crate::app::App) wants and needs no window: the socket, the processes of
//! hosts, waiting. Nothing else here touches them.

use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use redshift_core::log::{self, Entry, Past, Version};
use redshift_os::{after, soon};
use redshift_protocol::envelope::{FROM_SCREEN, TO_SCREEN};
use redshift_protocol::layout::Layout;
use redshift_protocol::link::{Heard, Link};
use redshift_protocol::marks;
use redshift_protocol::message::{Bytes, FromScreen, Shown, ToScreen};
use redshift_protocol::picture::small_enough;
use redshift_protocol::place;
use redshift_protocol::reach::{self, Peer, Reached, Refusal};

use crate::about_host::{Facts, Question};
use crate::app::{Alarm, Look};
use crate::connection::{Event, OwnHost, Unreached, Who};
use crate::hosts::HostId;
use crate::machine;

mod machines;

/// Bytes of an image that go at once. In Base64 they are one piece of the connection.
const PORTION: usize = 24_000;

use machines::Machines;

/// How a host is sent something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// That of this Mac. Without a connection it is dropped.
    Own,
    /// On this connection with another machine. Once that is gone it is dropped.
    Machine(u64),
}

/// What comes later, on the main thread.
#[derive(Debug)]
pub enum Post {
    Heard {
        number: u64,
        what: Heard<ToScreen<Shown>>,
    },
    Time(Alarm),
    Looks {
        at: HostId,
        look: Look,
    },
    Noted {
        system: Version,
        past: Past,
    },
    Machine(machine::Event),
    Arranged(Layout),
}

/// What [`App`](crate::app::App) wants of it.
#[derive(Debug)]
pub enum Order {
    /// Answered with [`Event::Opened`] or [`Event::NotOpened`].
    Open {
        number: u64,
    },
    /// Starts a host. Answered only if that fails.
    Launch,
    /// Without a connection it is dropped.
    Send(FromScreen),
    /// The bytes of a pasted image in Base64, made small enough, for what the host was told of with
    /// this ID. They go beside what is sent later, in the place of those of an image before on the same
    /// connection.
    Bring {
        way: Way,
        id: String,
        data: Arc<str>,
    },
    /// That one is not needed any more.
    StopBringing(Way),
    Close,
    End(Who),
    /// Answered only if it cannot be done.
    Kill(Who),
    /// Answered with [`Post::Time`].
    Wait {
        alarm: Alarm,
        after: Duration,
    },
    /// Answered with [`Post::Looks`].
    LookSoon {
        at: HostId,
        look: Look,
        after: Duration,
    },
    /// For the log.
    Note(Entry),
    /// Answered with [`Post::Noted`]: the version of macOS, and what the log has of so long.
    LookBack(Duration),
    /// How the user arranged the sidebar. Answered with [`Post::Arranged`].
    LoadLayout,
    SaveLayout(Layout),
    /// About another machine than that of the connection. Answered with [`Post::Machine`].
    Machine(machine::Order),
}

pub struct Wire {
    link: Option<Link<FromScreen>>,
    /// What goes on that.
    image: Sending,
    /// The host of the last connection.
    host: Option<Peer>,
    /// The host of another build that there was no connection with.
    other: Option<Peer>,
    /// The host that this app started last.
    child: Option<Child>,
    machines: Machines,
    post: fn(Post),
}

/// The bytes of an image on their way, if any. Dropping it ends that.
#[derive(Default)]
struct Sending {
    is_enough: Arc<AtomicBool>,
}

impl Sending {
    fn begin(link: &Link<FromScreen>, id: String, data: Arc<str>) -> Self {
        let sending = Self::default();
        let (outlet, is_enough) = (link.outlet(), sending.is_enough.clone());
        let none = FromScreen::Portion {
            id: id.clone(),
            at: 0,
            of: 0,
            data: Bytes(Vec::new()),
        };
        let thread = std::thread::Builder::new().name("bring".into());
        let begun = thread.spawn(move || {
            let image = small_enough(&data);
            send_portions(&id, &image, |portion| {
                !is_enough.load(Ordering::Relaxed) && outlet.send_in_turn(portion)
            });
        });
        if let Err(error) = begun {
            log::could_not("start a thread", &error);
            // The host then says that it did not come.
            link.send(none);
        }
        sending
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.is_enough.store(true, Ordering::Relaxed);
    }
}

impl Wire {
    pub fn new(post: fn(Post)) -> Self {
        Self {
            link: None,
            image: Sending::default(),
            host: None,
            other: None,
            child: None,
            machines: Machines::new(post),
            post,
        }
    }

    /// Returns what the connection has to hear of it at once.
    pub fn carry_out(&mut self, order: Order) -> Option<Event> {
        match order {
            Order::Open { number } => {
                return Some(match self.open(number) {
                    Ok(host) => Event::Opened {
                        number,
                        program: host.program().to_owned(),
                    },
                    Err(refusal) => Event::NotOpened {
                        number,
                        why: self.unreached(refusal),
                        own: self.own_host(),
                    },
                });
            }
            Order::Launch => match reach::launch(std::env::args_os().skip(1)) {
                Ok(child) => self.child = Some(child),
                Err(error) => return Some(Event::NotLaunched((&error).into())),
            },
            Order::Send(message) => self.send(message),
            Order::Bring { way, id, data } => match way {
                Way::Own => {
                    if let Some(link) = &self.link {
                        self.image = Sending::begin(link, id, data);
                    }
                }
                Way::Machine(number) => self.machines.bring(number, id, data),
            },
            Order::StopBringing(Way::Own) => self.image = Sending::default(),
            Order::StopBringing(Way::Machine(number)) => self.machines.stop_bringing(number),
            Order::Close => {
                self.link = None;
                self.image = Sending::default();
            }
            Order::End(who) => {
                if let Some(host) = self.peer(who) {
                    host.end();
                }
            }
            Order::Kill(who) => {
                if !self.kill(who) {
                    return Some(Event::NotKilled(self.own_host()));
                }
            }
            Order::Wait { alarm, after: wait } => self.post_after(wait, Post::Time(alarm)),
            Order::LookSoon {
                at,
                look,
                after: wait,
            } => self.post_after(wait, Post::Looks { at, look }),
            Order::Note(entry) | Order::Machine(machine::Order::Note(entry)) => {
                log::tell(entry.clone(), &entry);
            }
            Order::Machine(machine::Order::Wait { alarm, after: wait }) => {
                self.post_after(wait, Post::Machine(machine::Event::Time(alarm)));
            }
            Order::Machine(order) => self.machines.carry_out(order),
            Order::LoadLayout => self.machines.load_layout(),
            Order::SaveLayout(layout) => self.machines.save_layout(layout),
            Order::LookBack(time) => self.look_back(time),
        }
        None
    }

    /// The app quits. This waits a moment, for other machines to hear of it.
    pub fn finish(&mut self) {
        self.machines.finish();
    }

    /// Without a connection it is dropped.
    pub fn send(&self, message: FromScreen) {
        if let Some(link) = &self.link {
            link.send(message);
        }
    }

    fn post_after(&self, wait: Duration, what: Post) {
        let post = self.post;
        after(wait.as_secs_f64(), move || post(what));
    }

    fn look_back(&self, time: Duration) {
        let post = self.post;
        let look = move || {
            let now = SystemTime::now();
            let since = now.checked_sub(time).unwrap_or(now);
            let noted = log::since(&place::logs(), since);
            let system = redshift_os::process::system_version().unwrap_or_default();
            let system = Version::of(&system);
            soon(move || {
                post(Post::Noted {
                    system,
                    past: noted,
                });
            });
        };
        let thread = std::thread::Builder::new().name("look-back".into());
        if let Err(error) = thread.spawn(look) {
            log::could_not("start a thread", &error);
            look();
        }
    }

    fn open(&mut self, number: u64) -> Result<Peer, Refusal> {
        let reached = reach::connect()?;
        let trusts = reached.trusts();
        let Reached { stream, host, .. } = reached;
        let post = self.post;
        let link = Link::new(
            &stream,
            (FROM_SCREEN, TO_SCREEN),
            None,
            trusts,
            move |what| {
                soon(move || post(Post::Heard { number, what }));
            },
        )?;
        self.link = Some(link);
        self.image = Sending::default();
        self.host = Some(host.clone());
        Ok(host)
    }

    fn unreached(&mut self, refusal: Refusal) -> Unreached {
        match refusal {
            Refusal::NoHost(error) => Unreached::NoHost((&error).into()),
            Refusal::Stranger(None) => Unreached::Stranger,
            Refusal::Stranger(Some(host)) => {
                let program = host.program().to_owned();
                self.other = Some(host);
                Unreached::Other { program }
            }
        }
    }

    fn peer(&self, who: Who) -> Option<&Peer> {
        match who {
            Who::Last => self.host.as_ref(),
            Who::Other => self.other.as_ref(),
        }
    }

    /// What the user is told of when they are asked that.
    pub fn facts(&self, question: &Question) -> Facts {
        Facts {
            pid: question.who().and_then(|who| self.pid(who)),
            agents: if question.counts() {
                marks::running_agents()
            } else {
                0
            },
        }
    }

    /// The process ID of a host.
    fn pid(&self, who: Who) -> Option<i32> {
        let child = self.child.as_ref().filter(|_| who == Who::Last);
        let host = self.peer(who).filter(|host| host.is_running());
        // One that never let the app in is only known as the child.
        host.map(Peer::pid)
            .or_else(|| child.and_then(|child| child.id().try_into().ok()))
    }

    /// Returns whether macOS took it. One that this app started may never have been connected to.
    fn kill(&mut self, who: Who) -> bool {
        let is_told = self.peer(who).is_some_and(Peer::kill);
        let child = self.child.as_mut().filter(|_| who == Who::Last);
        let is_child_told = child.is_some_and(|child| {
            // Of one that ended it would say the same.
            matches!(child.try_wait(), Ok(None)) && child.kill().is_ok()
        });
        is_told || is_child_told
    }

    /// What is so now of this Mac's own host.
    pub fn own_host(&mut self) -> OwnHost {
        // This also lets go of one that ended.
        let ended = self.child.as_mut().map(Child::try_wait);
        let is_child = matches!(ended, Some(Ok(None)));
        let is_running = |host: &Option<Peer>| host.as_ref().is_some_and(Peer::is_running);
        OwnHost {
            runs: is_child || is_running(&self.host),
            other_runs: is_running(&self.other),
            has_failed: matches!(ended, Some(Ok(Some(status))) if !status.success()),
            is_stopped: marks::is_stopped(),
            is_updated: marks::is_updated(),
            is_shared: marks::is_shared(),
        }
    }
}

/// Until `send` returns `false`. An empty image is one empty portion.
fn send_portions(id: &str, image: &[u8], mut send: impl FnMut(&FromScreen) -> bool) {
    let count = |bytes: usize| u64::try_from(bytes).unwrap_or(u64::MAX);
    let mut at = 0;
    loop {
        let end = image.len().min(at + PORTION);
        let portion = FromScreen::Portion {
            id: id.to_owned(),
            at: count(at),
            of: count(image.len()),
            data: Bytes(image[at..end].to_vec()),
        };
        if !send(&portion) || end == image.len() {
            return;
        }
        at = end;
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::process::Command;
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, channel, sync_channel};

    use redshift_protocol::message::Speaks;

    use super::*;

    #[test]
    fn an_image_goes_in_portions_that_say_where_they_belong() {
        let sent = |length: usize, most: usize| {
            let image: Vec<u8> = (0..length).map(|at| at.to_le_bytes()[0]).collect();
            let mut all = Vec::new();
            send_portions("i", &image, |portion| {
                let FromScreen::Portion { at, of, data, .. } = portion else {
                    panic!("{portion:?}");
                };
                let from = usize::try_from(*at).unwrap();
                assert_eq!(usize::try_from(*of), Ok(length));
                assert_eq!(data.0, image[from..from + data.0.len()]);
                all.push((from, data.0.len()));
                all.len() < most
            });
            all
        };
        assert_eq!(sent(0, 9), [(0, 0)]);
        assert_eq!(sent(PORTION, 9), [(0, PORTION)]);
        assert_eq!(sent(PORTION + 1, 9), [(0, PORTION), (PORTION, 1)]);
        assert_eq!(sent(PORTION * 5, 2).len(), 2, "until it is enough");
    }

    #[test]
    fn to_end_an_image_on_one_connection_leaves_that_on_another() {
        const SIZE: usize = PORTION * 200;
        // In Base64 these are that many zeros.
        let data: Arc<str> = "AAAA".repeat(SIZE / 3).into();
        let connect = || {
            let (here, there) = UnixStream::pair().unwrap();
            let link = Link::<FromScreen>::new(
                &here,
                (FROM_SCREEN, TO_SCREEN),
                None,
                |_| true,
                |_: Heard<ToScreen<Shown>>| {},
            );
            let (came, comes) = channel();
            // Takes no more until the test does.
            let (goes_on, waits) = sync_channel::<()>(SIZE);
            let waits = Mutex::new(waits);
            let hear = move |what: Heard<FromScreen>| {
                if let Heard::Message(FromScreen::Portion { data, .. }) = what {
                    let _ = came.send(data.0.len());
                    let _ = waits.lock().unwrap().recv();
                }
            };
            let limits = (TO_SCREEN, FROM_SCREEN);
            let host = Link::<ToScreen>::new(&there, limits, None, |_| true, hear);
            let link = link.unwrap();
            // Nothing large is taken before it.
            link.send(FromScreen::Hello {
                speaks: Speaks::own(),
                version: String::new(),
                language: String::new(),
                key: String::new(),
            });
            (link, host.unwrap(), comes, goes_on)
        };
        let (one, _host, from_one, one_goes_on) = connect();
        let (other, _other_host, from_other, other_goes_on) = connect();
        let sending = Sending::begin(&one, "i".into(), data.clone());
        let _other_sending = Sending::begin(&other, "i".into(), data);
        let patience = Duration::from_secs(20);
        let first = from_one.recv_timeout(patience).unwrap();
        assert_eq!(from_other.recv_timeout(patience), Ok(PORTION));
        drop(sending);
        drop((one_goes_on, other_goes_on));
        let rest = |from: &Receiver<usize>, size: usize| {
            let mut came = PORTION;
            while came < size
                && let Ok(more) = from.recv_timeout(Duration::from_secs(1))
            {
                came += more;
            }
            came
        };
        assert_eq!(rest(&from_other, SIZE), SIZE);
        assert!(first + rest(&from_one, SIZE) < SIZE);
    }

    #[test]
    fn a_host_that_ended_is_not_taken_for_killed() {
        let mut wire = Wire::new(|_| {});
        assert!(!wire.kill(Who::Last));
        let child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let pid = i32::try_from(child.id()).unwrap();
        wire.child = Some(child);
        assert_eq!(wire.pid(Who::Last), Some(pid));
        assert_eq!(wire.pid(Who::Other), None);
        assert!(!wire.kill(Who::Other));
        assert!(wire.kill(Who::Last));
        wire.child.as_mut().unwrap().wait().unwrap();
        assert!(!wire.kill(Who::Last));
    }
}
