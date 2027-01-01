// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Images that the user pasted, on their way to the host. It is told of each at once, so that what
//! is sent after it waits for it there. Their bytes go one image after another. After a new
//! connection, those that the host did not say to have go again from the start.

use std::sync::Arc;

use redshift_protocol::contract::Action;
use redshift_protocol::message::{FromScreen, Revision};

#[derive(Debug, PartialEq)]
pub(crate) enum Does {
    Tell(FromScreen),
    /// Sends the bytes of the image with this ID, which are in Base64.
    Bring {
        id: String,
        data: Arc<str>,
    },
    /// Sends no more of the one before.
    Stop,
}

struct Image {
    id: String,
    session: String,
    /// In Base64.
    data: Arc<str>,
    /// That of the action on this connection.
    number: u32,
}

/// Does nothing by itself: it says what is to be sent.
#[derive(Default)]
pub(crate) struct Bringing {
    all: Vec<Image>,
    /// The one whose bytes are being sent.
    sends: Option<String>,
}

impl Bringing {
    pub(crate) fn add(
        &mut self,
        number: u32,
        (session, data): (String, String),
        can_send: bool,
    ) -> Vec<Does> {
        let image = Image {
            id: Revision::new(Vec::new()).id,
            session,
            data: data.into(),
            number,
        };
        let told = tells(&image);
        self.all.push(image);
        if !can_send {
            return Vec::new();
        }
        [told].into_iter().chain(self.go_on()).collect()
    }

    /// The host let the app in, and knows nothing of what was on its way before.
    pub(crate) fn again(&mut self, mut number: impl FnMut() -> u32) -> Vec<Does> {
        self.sends = None;
        for image in &mut self.all {
            image.number = number();
        }
        let told: Vec<_> = self.all.iter().map(tells).collect();
        told.into_iter().chain(self.go_on()).collect()
    }

    /// The host needs nothing more of it.
    pub(crate) fn ended(&mut self, id: &str) -> Vec<Does> {
        self.all.retain(|image| image.id != id);
        let Some(_) = self.sends.take_if(|sends| sends == id) else {
            return Vec::new();
        };
        [Does::Stop].into_iter().chain(self.go_on()).collect()
    }

    /// The host did not do the action with this number.
    pub(crate) fn refused(&mut self, number: u32) -> Vec<Does> {
        let refused = self.all.iter().find(|image| image.number == number);
        let id = refused.map(|image| image.id.clone());
        id.map_or_else(Vec::new, |id| self.ended(&id))
    }

    fn go_on(&mut self) -> Option<Does> {
        if self.sends.is_some() {
            return None;
        }
        let Image { id, data, .. } = self.all.first()?;
        self.sends = Some(id.clone());
        Some(Does::Bring {
            id: id.clone(),
            data: data.clone(),
        })
    }
}

fn tells(image: &Image) -> Does {
    Does::Tell(FromScreen::Act {
        number: image.number,
        action: Box::new(Action::Bring {
            session: image.session.clone(),
            id: image.id.clone(),
        }),
        sent: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of each thing to do the image that it is about, by its data.
    struct Trial {
        bringing: Bringing,
        names: Vec<(String, String)>,
        number: u32,
    }

    impl Trial {
        fn new() -> Self {
            Self {
                bringing: Bringing::default(),
                names: Vec::new(),
                number: 0,
            }
        }

        fn words(&self, all: Vec<Does>) -> Vec<String> {
            let name = |id: &String| {
                let found = self.names.iter().find(|(known, _)| known == id);
                found.map_or("?", |(_, name)| name).to_owned()
            };
            let words = all.into_iter().map(|does| match does {
                Does::Tell(FromScreen::Act { number, action, .. }) => match *action {
                    Action::Bring { id, .. } => format!("{number} tell {}", name(&id)),
                    other => panic!("{other:?}"),
                },
                Does::Bring { id, data } => {
                    assert_eq!(*data, *name(&id));
                    format!("bring {}", name(&id))
                }
                Does::Stop => "stop".into(),
                other @ Does::Tell(_) => panic!("{other:?}"),
            });
            words.collect()
        }

        fn add(&mut self, name: &str, can_send: bool) -> Vec<String> {
            self.number += 1;
            let image = ("s".to_owned(), name.to_owned());
            let orders = self.bringing.add(self.number, image, can_send);
            let id = self.bringing.all.last().unwrap().id.clone();
            self.names.push((id, name.into()));
            self.words(orders)
        }

        fn id(&self, name: &str) -> String {
            let found = self.names.iter().find(|(_, known)| known == name);
            found.unwrap().0.clone()
        }

        fn ended(&mut self, name: &str) -> Vec<String> {
            let id = self.id(name);
            let orders = self.bringing.ended(&id);
            self.words(orders)
        }

        fn again(&mut self) -> Vec<String> {
            let number = &mut self.number;
            let orders = self.bringing.again(|| {
                *number += 1;
                *number
            });
            self.words(orders)
        }
    }

    #[test]
    fn the_host_hears_of_each_at_once_and_gets_one_after_another() {
        let mut trial = Trial::new();
        assert_eq!(trial.add("a", true), ["1 tell a", "bring a"]);
        assert_eq!(trial.add("b", true), ["2 tell b"]);
        assert_eq!(trial.add("c", true), ["3 tell c"]);
        assert_eq!(trial.ended("b"), [""; 0], "the user did not want it");
        assert_eq!(trial.ended("a"), ["stop", "bring c"]);
        assert_eq!(trial.ended("a"), [""; 0], "once");
        assert_eq!(trial.ended("c"), ["stop"]);
        assert_eq!(trial.again(), [""; 0]);
    }

    #[test]
    fn what_did_not_get_there_goes_again_with_the_same_id() {
        let mut trial = Trial::new();
        trial.add("a", true);
        trial.add("b", true);
        let all = ["3 tell a", "4 tell b", "bring a"];
        assert_eq!(trial.again(), all);
        trial.ended("a");
        assert_eq!(trial.again(), ["5 tell b", "bring b"]);
        let orders = trial.bringing.refused(4);
        assert_eq!(trial.words(orders), [""; 0], "of the last connection");
        let orders = trial.bringing.refused(5);
        assert_eq!(trial.words(orders), ["stop"]);
        assert_eq!(trial.again(), [""; 0]);
    }

    #[test]
    fn what_is_pasted_without_a_connection_goes_with_the_next_one() {
        let mut trial = Trial::new();
        assert_eq!(trial.add("a", false), [""; 0]);
        assert_eq!(trial.again(), ["2 tell a", "bring a"]);
    }
}
