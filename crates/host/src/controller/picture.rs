// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Small pictures of the images that go with messages. A screen asks for each that it shows, as it
//! may be on another machine, and is always answered.

use std::path::{Path, PathBuf};

use redshift_core::draft::Drafts;
use redshift_core::log;
use redshift_core::timeline::Attachment;
use redshift_protocol::link::Outlet;
use redshift_protocol::message::{Bytes, ToScreen};

use super::rewind::sent;
use super::{State, with};
use crate::attach::small;

/// A screen shows the image at `path` in the session.
pub fn ask_picture(session: &str, path: String, outlet: &Outlet<ToScreen>) {
    let image = with(|state| state.image(session, &path)).flatten();
    answer(path, image, outlet, small);
}

/// Makes the picture on a thread of its own, so that nothing else waits for that.
fn answer(
    path: String,
    image: Option<PathBuf>,
    outlet: &Outlet<ToScreen>,
    make: fn(&Path) -> Option<Vec<u8>>,
) {
    let none = ToScreen::Picture {
        path: path.clone(),
        data: None,
    };
    let Some(image) = image else {
        return outlet.send(none);
    };
    let other = outlet.clone();
    let begun = std::thread::Builder::new()
        .name("picture".into())
        .spawn(move || {
            let data = make(&image).map(Bytes);
            other.send_in_turn(&ToScreen::Picture { path, data });
        });
    if let Err(error) = begun {
        log::could_not("start a thread", &error);
        outlet.send(none);
    }
}

impl State {
    /// The image that a screen means by `path`, if it goes or went with a message of the session: a
    /// screen gets no other file.
    fn image(&self, session: &str, path: &str) -> Option<PathBuf> {
        let file = self.attachment(session, path)?;
        file.is_image.then(|| file.path.clone())
    }

    /// The file at `path` that goes or went with a message of the session.
    pub(super) fn attachment(&self, session: &str, path: &str) -> Option<&Attachment> {
        let live = self.lives.get(session)?;
        let queued = self.workspace.session(session)?.queue.items();
        let queued = queued.iter().flat_map(|message| &message.attachments);
        // One that was just sent may be in any of them.
        let drafted = self.drafts.get(session).into_iter().flat_map(Drafts::files);
        sent(live.exchange.timeline.items().iter())
            .chain(queued)
            .chain(drafted)
            .find(|file| file.path.as_os_str() == path)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use redshift_core::queue::Queued;
    use redshift_core::timeline::Item;
    use redshift_os::local::UnixStream;
    use redshift_protocol::link::{Heard, Link};
    use redshift_protocol::message::{FromScreen, Speaks};

    use super::super::testing;
    use super::*;

    const PATIENCE: Duration = Duration::from_secs(10);

    fn file(path: &str, is_image: bool) -> Attachment {
        Attachment {
            name: "a".into(),
            path: path.into(),
            is_image,
        }
    }

    #[test]
    fn only_images_that_go_with_something_of_the_session_are_shown() {
        let (mut state, data) = testing::with_sessions();
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.push(Item::User {
            text: "1".into(),
            mentions: Vec::new(),
            attachments: vec![file("/f/sent.png", true), file("/f/text.txt", false)],
            quotes: None,
            point: None,
        });
        let entry = state.workspace.session_mut("a").unwrap();
        entry.queue.push(Queued {
            id: "q".into(),
            text: "2".into(),
            attachments: vec![file("/f/queued.png", true)],
            mentions: Vec::new(),
            quotes: None,
            asks: None,
        });
        state.change_drafts("a", |drafts| {
            drafts.attachments.push(file("/f/drafted.png", true));
        });
        for path in ["/f/sent.png", "/f/queued.png", "/f/drafted.png"] {
            assert_eq!(state.image("a", path), Some(path.into()));
            assert_eq!(state.image("b", path), None, "it is of another session");
            assert_eq!(state.image("gone", path), None);
        }
        for path in [
            "/f/text.txt",
            "/f/other.png",
            "/f/../f/sent.png",
            "/f//sent.png",
            "",
        ] {
            assert_eq!(state.image("a", path), None, "{path}");
        }
        drop(state);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_picture_holds_up_nothing_while_it_is_made_and_each_question_is_answered() {
        let (host, screen) = UnixStream::pair().unwrap();
        let limits = (1 << 20, 1 << 20);
        let own = Link::new(&host, limits, None, |_| true, |_: Heard<FromScreen>| {}).unwrap();
        let (hear, heard) = channel();
        let _theirs = Link::<FromScreen>::new(
            &screen,
            limits,
            None,
            |_| true,
            move |what: Heard<ToScreen<()>>| drop(hear.send(what)),
        )
        .unwrap();
        own.send(ToScreen::Welcome {
            speaks: Speaks::own(),
            version: "1".into(),
            working: 0,
            machine: None,
            host: None,
            now: None,
        });
        let folder = std::env::temp_dir().join(redshift_core::id::new_id());
        std::fs::create_dir(&folder).unwrap();
        let wait: fn(&Path) -> Option<Vec<u8>> = |folder| {
            while !folder.join("go").exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            Some(vec![7])
        };
        answer("slow".into(), Some(folder.clone()), &own.outlet(), wait);
        answer("none".into(), None, &own.outlet(), wait);
        own.send(ToScreen::Pong);
        let next = || loop {
            match heard.recv_timeout(PATIENCE).unwrap() {
                Heard::Message(ToScreen::Picture { path, data }) => return Some((path, data)),
                Heard::Message(ToScreen::Pong) => return None,
                _ => {}
            }
        };
        let mut first = [next(), next()];
        first.sort_by_key(Option::is_some);
        assert_eq!(first, [None, Some(("none".into(), None))]);
        std::fs::write(folder.join("go"), "").unwrap();
        assert_eq!(next(), Some(("slow".into(), Some(Bytes(vec![7])))));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
