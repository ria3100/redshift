// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A user looks for a text in the conversation that their screen shows. The host does it, as the
//! screen may have only the last rows. What the agent ran and what came of it is left out.

use redshift_core::find::{Said, Search};

use super::State;
use super::screen::{Screen, ScreenId};
use redshift_protocol::contract::{Action, ChatRow, ChatSnapshot, FindItem, FindPlace};

pub(super) struct Finding {
    session: String,
    search: Search,
    /// Where the user is was not sent to the screen yet.
    pub(super) lacks_row: bool,
}

impl State {
    pub(super) fn perform_find(&mut self, at: ScreenId, action: Action) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        match action {
            Action::Find {
                session,
                text,
                near,
            } => {
                if text.is_empty() {
                    screen.finding = None;
                    return;
                }
                if screen.finding_in(&session).is_none() {
                    screen.finding = Some(Finding {
                        session,
                        search: Search::default(),
                        lacks_row: false,
                    });
                }
                if let Some(finding) = &mut screen.finding {
                    finding.search.look_for(text, near);
                }
            }
            Action::FindBeside { session, forward } => {
                if let Some(finding) = screen.finding_in(&session) {
                    finding.search.go(forward);
                }
            }
            _ => {}
        }
    }
}

impl Screen {
    fn finding_in(&mut self, session: &str) -> Option<&mut Finding> {
        let finding = self.finding.as_mut();
        finding.filter(|finding| finding.session == session)
    }

    pub(super) fn lacks_found_row(&self) -> bool {
        self.finding.as_ref().is_some_and(|it| it.lacks_row)
    }

    /// `chat` has all rows. The search ends as the user goes to another session.
    pub(super) fn find_in(&mut self, chat: &mut ChatSnapshot) {
        let session = chat.session.as_ref().map(|session| &*session.id);
        let Some(finding) = session.and_then(|session| self.finding_in(session)) else {
            self.finding = None;
            return;
        };
        let said = chat.rows.iter().filter_map(|row| match row {
            ChatRow::User {
                id, text, quotes, ..
            } => {
                let quotes = quotes.iter().map(|quote| &*quote.text);
                let texts = std::iter::once(&**text).chain(quotes).collect();
                Some((*id, Said::Plain(texts)))
            }
            ChatRow::Assistant { id, text, .. } => Some((*id, Said::Markdown(text))),
            _ => None,
        });
        let found = finding.search.look(said);
        finding.lacks_row = false;
        chat.find = Some(FindItem {
            text: finding.search.text().to_owned(),
            total: found.total,
            at: found.at.map(|(number, at)| FindPlace {
                number,
                row: at.row,
                nth: at.nth,
            }),
        });
    }
}
