// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user reads if something that they did does not come about.

use redshift_i18n::tr;
use redshift_protocol::message::Refusal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotDone {
    Refused(Refusal),
    /// It could not be sent.
    TooLarge,
    /// There is no connection with the other machine.
    NotConnected,
    /// The shells of another machine cannot be used here.
    NoShells,
    /// The page is on the other machine itself.
    OnlyThere,
}

impl NotDone {
    /// `None` if the screen shows by itself what happened.
    pub fn words(self) -> Option<String> {
        Some(match self {
            Self::Refused(Refusal::Gone) => return None,
            Self::Refused(Refusal::Unknown) => tr!("host-refused-unknown"),
            Self::Refused(Refusal::Busy) => tr!("host-refused-busy"),
            Self::Refused(Refusal::Elsewhere) => tr!("host-refused-elsewhere"),
            Self::Refused(Refusal::NotShown) => tr!("host-refused-not-shown"),
            Self::Refused(Refusal::NoFile) => tr!("host-refused-no-file"),
            Self::Refused(Refusal::Outside) => tr!("host-refused-outside"),
            Self::TooLarge => tr!("host-refused-too-large"),
            Self::NotConnected => tr!("host-refused-not-connected"),
            Self::NoShells => tr!("terminal-not-far"),
            Self::OnlyThere => tr!("host-refused-only-there"),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn each_reason_has_its_own_words_but_what_shows_by_itself() {
        assert_eq!(NotDone::Refused(Refusal::Gone).words(), None);
        let all = [
            NotDone::Refused(Refusal::Unknown),
            NotDone::Refused(Refusal::Busy),
            NotDone::Refused(Refusal::Elsewhere),
            NotDone::Refused(Refusal::NotShown),
            NotDone::Refused(Refusal::NoFile),
            NotDone::Refused(Refusal::Outside),
            NotDone::TooLarge,
            NotDone::NotConnected,
            NotDone::NoShells,
            NotDone::OnlyThere,
        ];
        let words: HashSet<_> = all.into_iter().filter_map(NotDone::words).collect();
        assert_eq!(words.len(), all.len());
    }
}
