// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Does what [`App`](crate::app::App) wants and needs no window: the socket, the processes of
//! hosts, waiting. Nothing else here touches them.

use std::process::Child;
use std::time::{Duration, SystemTime};

use redshift_core::log::{self, Entry, Past, Version};
use redshift_os::{after, soon};
use redshift_protocol::contract::Action;
use redshift_protocol::envelope::{FROM_SCREEN, TO_SCREEN};
use redshift_protocol::layout::Layout;
use redshift_protocol::link::{Heard, Link};
use redshift_protocol::marks;
use redshift_protocol::message::{FromScreen, Shown, ToScreen};
use redshift_protocol::picture::small_enough;
use redshift_protocol::place;
use redshift_protocol::reach::{self, Peer, Reached, Refusal};

use crate::about_host::{Facts, Question};
use crate::app::{Alarm, Look};
use crate::connection::{Event, OwnHost, Unreached, Who};
use crate::hosts::HostId;
use crate::machine;

mod machines;

use machines::Machines;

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
    /// An image that has to be made smaller first. What is sent later waits for it.
    SendPicture {
        number: u32,
        session: String,
        data: String,
    },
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
    /// The host of the last connection.
    host: Option<Peer>,
    /// The host of another build that there was no connection with.
    other: Option<Peer>,
    /// The host that this app started last.
    child: Option<Child>,
    machines: Machines,
    post: fn(Post),
}

impl Wire {
    pub fn new(post: fn(Post)) -> Self {
        Self {
            link: None,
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
            Order::SendPicture {
                number,
                session,
                data,
            } => {
                if let Some(link) = &self.link {
                    link.send_made(move || {
                        let data = small_enough(data);
                        FromScreen::Act {
                            number,
                            action: Box::new(Action::AttachImage { session, data }),
                            sent: None,
                        }
                    });
                }
            }
            Order::Close => self.link = None,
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

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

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
