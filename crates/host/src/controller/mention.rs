// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Bots that the user points at in a message. The session's agent gets the message as it is, and
//! hears with it which bots it may ask. The user agrees to a project's bot before that.

use redshift_core::draft::Waiting;
use redshift_core::errand::{Helper, Mention, Said, introduction, pointed_at, written};
use redshift_core::schedule::BotRef;
use redshift_core::workspace::Look;

use super::bots::{look_of, own_look};
use super::screen::ScreenId;
use super::{State, When, refresh_soon, with};
use crate::bots::{self, Head, Home, Problem, Read};
use crate::snapshot;
use crate::work;
use redshift_protocol::contract::{BotMention, BotSheetPurpose, PointedBot};

/// What is done with a message.
#[derive(Clone)]
pub(super) enum Then {
    Say(When),
    /// The session starts over with it.
    Redo,
}

/// A message that the user agreed to all bots of.
pub(super) struct Held {
    /// Where it was sent.
    at: ScreenId,
    pub(super) waiting: Waiting,
    pub(super) when: When,
    /// The project's bots that are agreed to.
    agreed: Vec<String>,
}

/// A message that waits until the user agreed to a bot.
pub(super) struct Asking {
    session: String,
    waiting: Waiting,
    then: Then,
    sheet: String,
}

#[cfg(test)]
impl Asking {
    pub(super) fn new(session: &str, waiting: Waiting, then: Then, sheet: &str) -> Self {
        Self {
            session: session.to_owned(),
            waiting,
            then,
            sheet: sheet.to_owned(),
        }
    }
}

pub(super) fn mention(BotMention { at, bot }: BotMention) -> Mention {
    Mention {
        at: usize::try_from(at).unwrap_or(usize::MAX),
        helper: helper(bot),
    }
}

fn helper(PointedBot { bot, of_project }: PointedBot) -> Helper {
    Helper {
        look: Look {
            symbol: bot.symbol.into(),
        },
        name: bot.name,
        bot: if of_project {
            BotRef::Project(bot.id)
        } else {
            BotRef::Own(bot.id)
        },
    }
}

impl State {
    /// What the user wrote, with the bots that the screen marked in it, and those that the user
    /// wrote without choosing them where they cannot mean a file.
    pub(super) fn said(&self, session: &str, text: &str, mentions: Vec<BotMention>) -> Said {
        let mentions = mentions.into_iter().map(mention);
        let mut said = Said::new(text, mentions.collect());
        if said.text.contains('@') {
            let folder = self.folder(session);
            let is_file = |name: &str| {
                let folder = folder.as_ref();
                folder.is_some_and(|folder| folder.join(name).exists())
            };
            let bots = self.bots_to_point_at(session).into_iter();
            let bots = bots.map(|(bot, _)| helper(bot));
            let bots: Vec<Helper> = bots.filter(|bot| !is_file(&bot.name)).collect();
            let written = written(&said.text, &said.mentions, &bots);
            said.mentions.extend(written);
            said.mentions.sort_by_key(|mention| mention.at);
        }
        said
    }

    /// Has the user agree to the project's bots in the message and its comments first, as far as they
    /// did not or the bots have changed since.
    pub(super) fn say_if_agreed(
        &mut self,
        at: ScreenId,
        session: &str,
        waiting: Waiting,
        then: Then,
    ) {
        let bots = self.bots_of_project(session, &waiting, &then);
        let entry = self.workspace.session(session);
        let project = entry.and_then(|entry| self.workspace.project(&entry.project));
        let Some(path) = project.map(|project| project.path.clone()) else {
            return;
        };
        if bots.is_empty() {
            self.say_or_redo(at, session, waiting, then, bots);
            return;
        }
        let session = session.to_owned();
        let read = move || {
            let home = Home::Project(path);
            let read = bots.into_iter().map(|bot| {
                let read = bots::read(&home, &bot);
                (bot, read)
            });
            read.collect()
        };
        work::away(read, move |read| {
            with(|state| state.check_agreed(at, &session, waiting, then, read));
            refresh_soon();
        });
    }

    /// The project's bots that the message points at, and the comments that go with it now.
    fn bots_of_project(&self, session: &str, waiting: &Waiting, then: &Then) -> Vec<String> {
        let comments = match then {
            Then::Say(_) => {
                let entry = self.workspace.session(session);
                entry.map_or(&[][..], |entry| &entry.comments)
            }
            // They wait for the next message.
            Then::Redo => &[],
        };
        let in_comments = comments.iter().flat_map(|comment| &comment.mentions);
        let mut bots: Vec<String> = Vec::new();
        for mention in waiting.said.mentions.iter().chain(in_comments) {
            if let BotRef::Project(folder) = &mention.helper.bot
                && !bots.contains(folder)
            {
                bots.push(folder.clone());
            }
        }
        bots
    }

    fn check_agreed(
        &mut self,
        at: ScreenId,
        session: &str,
        waiting: Waiting,
        then: Then,
        bots: Vec<(String, Result<Read, Problem>)>,
    ) {
        let project = self.workspace.session(session);
        let project = project.and_then(|entry| self.workspace.project(&entry.project));
        let Some(project) = project else {
            return;
        };
        let asking = |sheet| Asking {
            session: session.to_owned(),
            waiting: waiting.clone(),
            then: then.clone(),
            sheet,
        };
        let mut all_agreed = Vec::new();
        for (bot, read) in bots {
            let read = match read {
                Ok(read) => read,
                Err(problem) => {
                    let words = || (tr!("bots-read-failed-title"), problem.text());
                    self.tell_user(Some(at), words);
                    self.give_back(asking(String::new()));
                    self.goes_on_writing(at, session);
                    return;
                }
            };
            let agreed = project.bots.get(&bot).and_then(|bot| bot.agreed.as_ref());
            if agreed == Some(&read.mark) {
                all_agreed.push(bot);
                continue;
            }
            let purpose = BotSheetPurpose::AgreeToAsk {
                again: agreed.is_some(),
            };
            let project = project.id.clone();
            let before = self.screens.get_mut(at);
            if let Some(before) = before.and_then(|screen| screen.asking.take()) {
                self.give_back(before);
            }
            let sheet = self.show_bot(at, purpose, Some(project), bot, read);
            match (self.screens.get_mut(at), sheet) {
                (Some(screen), Some(sheet)) => screen.asking = Some(asking(sheet)),
                _ => self.give_back(asking(String::new())),
            }
            return;
        }
        self.say_or_redo(at, session, waiting, then, all_agreed);
    }

    /// The files of a message are here. Comments may have come meanwhile.
    pub(super) fn send_held(&mut self, session: &str, held: Held) {
        self.say_or_redo(
            held.at,
            session,
            held.waiting,
            Then::Say(held.when),
            held.agreed,
        );
    }

    /// Asks again if a comment with another bot came since the user `agreed` to those.
    fn say_or_redo(
        &mut self,
        at: ScreenId,
        session: &str,
        waiting: Waiting,
        then: Then,
        agreed: Vec<String>,
    ) {
        let bots = self.bots_of_project(session, &waiting, &then);
        if bots.iter().any(|bot| !agreed.contains(bot)) {
            return self.say_if_agreed(at, session, waiting, then);
        }
        match then {
            Then::Say(when) => {
                let held = Held {
                    at,
                    waiting,
                    when,
                    agreed,
                };
                self.send(session, held);
            }
            Then::Redo => self.redo(session, waiting.said),
        }
        self.save_workspace();
        self.save_drafts(session);
    }

    /// The user agreed to what the sheet had. Another bot may be left.
    pub(super) fn go_on_asking(&mut self, at: ScreenId, sheet: &str) {
        if let Some(asking) = self.take_asking(at, sheet) {
            self.say_if_agreed(at, &asking.session, asking.waiting, asking.then);
        }
    }

    /// The user closed the sheet.
    pub(super) fn give_up_asking(&mut self, at: ScreenId, sheet: &str) {
        if let Some(asking) = self.take_asking(at, sheet) {
            let session = asking.session.clone();
            self.give_back(asking);
            self.goes_on_writing(at, &session);
        }
    }

    fn take_asking(&mut self, at: ScreenId, sheet: &str) -> Option<Asking> {
        let asking = &mut self.screens.get_mut(at)?.asking;
        asking.take_if(|asking| asking.sheet == sheet)
    }

    /// Puts a message that is not sent back into its field, which still has one to start over with.
    pub(super) fn give_back(&mut self, asking: Asking) {
        if let Asking {
            session,
            waiting,
            then: Then::Say(_),
            ..
        } = asking
            && self.workspace.session(&session).is_some()
        {
            self.change_drafts(&session, |drafts| drafts.give_back(&waiting));
        }
    }

    /// What the agent hears of the bots in a message that is in the conversation now.
    pub(super) fn introduce(&self, session: &str, mentions: &[Mention]) -> Option<String> {
        if mentions.is_empty() {
            return None;
        }
        let live = self.lives.get(session)?;
        let known = pointed_at(live.exchange.timeline.items());
        let is_meant = |helper: &Helper| mentions.iter().any(|m| m.helper.bot == helper.bot);
        let bots: Vec<(String, String)> = known
            .into_iter()
            .filter(|(_, helper)| is_meant(helper))
            .map(|(name, helper)| (name, self.role(session, &helper.bot)))
            .collect();
        Some(introduction(&bots))
    }

    /// What the bot is for, in its own words.
    fn role(&self, session: &str, bot: &BotRef) -> String {
        let project = self.workspace.session(session);
        let project = project.and_then(|entry| self.workspace.project(&entry.project));
        let found = match bot {
            BotRef::Own(folder) => self.bots.own(folder),
            BotRef::Project(folder) => {
                let mut found = self.bots.of(project).iter();
                found.find(|bot| bot.folder == *folder)
            }
        };
        let head = found.and_then(|found| found.bot.as_ref().ok());
        head.map_or_else(String::new, |head| head.description.clone())
    }

    /// The bots that the user can point at in the session, each with what it is for.
    pub(super) fn bots_to_point_at(&self, session: &str) -> Vec<(PointedBot, String)> {
        let can = self.agent_of(session).is_some_and(|agent| {
            let abilities = agent.abilities();
            abilities.tools && abilities.instructions
        });
        let project = self.workspace.session(session);
        let project = project.and_then(|entry| self.workspace.project(&entry.project));
        let Some(project) = project.filter(|_| can) else {
            return Vec::new();
        };
        let item = |of_project: bool, folder: &str, head: &Head, look: &Look| {
            let bot = PointedBot {
                bot: snapshot::bot(folder, &head.name, look),
                of_project,
            };
            (bot, head.description.clone())
        };
        let theirs = self.bots.of(Some(project)).iter().filter_map(|found| {
            let look = look_of(project, &found.folder);
            Some(item(true, &found.folder, found.bot.as_ref().ok()?, &look))
        });
        let own = self.bots.own.iter().filter_map(|found| {
            let look = own_look(&self.workspace, &found.folder);
            Some(item(false, &found.folder, found.bot.as_ref().ok()?, &look))
        });
        theirs.chain(own).collect()
    }
}
