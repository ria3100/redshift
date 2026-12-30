// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Bots that the user points at in a message. The session's agent gets the message as it is, and
//! hears with it which bots it may ask. The user agrees to a project's bot before that.

use redshift_core::errand::{Helper, Mention, Said, introduction, pointed_at, written};
use redshift_core::schedule::BotRef;
use redshift_core::workspace::Look;

use super::bots::{look_of, own_look, tint_of};
use super::screen::ScreenId;
use super::{State, When, refresh_soon, with};
use crate::bots::{self, Head, Home, Problem, Read};
use crate::contract::{BotMention, BotSheetPurpose, Insertion, PointedBot};
use crate::macos::on_main;
use crate::message::ToScreen;
use crate::snapshot;
use crate::work::spawn;

/// What is done with a message.
#[derive(Clone, Copy)]
pub(super) enum Then {
    Say(When),
    /// The session starts over with it.
    Redo,
}

/// A message that waits until the user agreed to a bot.
pub(super) struct Asking {
    session: String,
    said: Said,
    then: Then,
    sheet: String,
}

fn helper(PointedBot { bot, of_project }: PointedBot) -> Helper {
    Helper {
        look: Look {
            symbol: bot.symbol,
            tint: tint_of(&bot.tint),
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
        let mentions = mentions.into_iter().map(|mention| Mention {
            at: usize::try_from(mention.at).unwrap_or(usize::MAX),
            helper: helper(mention.bot),
        });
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

    /// Has the user agree to the project's bots in the message first, as far as they did not or the
    /// bots have changed since.
    pub(super) fn say_if_agreed(&mut self, at: ScreenId, session: &str, said: Said, then: Then) {
        let mut bots: Vec<String> = Vec::new();
        for mention in &said.mentions {
            if let BotRef::Project(folder) = &mention.helper.bot
                && !bots.contains(folder)
            {
                bots.push(folder.clone());
            }
        }
        let project = self.workspace.session(session);
        let project = project.and_then(|entry| self.workspace.project(&entry.project));
        let Some(path) = project.map(|project| project.path.clone()) else {
            return;
        };
        if bots.is_empty() {
            self.say_or_redo(session, said, then);
            return;
        }
        if let Some(live) = self.lives.get_mut(session) {
            live.agreeing += 1;
        }
        let session = session.to_owned();
        spawn(move || {
            let home = Home::Project(path);
            let read = bots.into_iter().map(|bot| {
                let read = bots::read(&home, &bot);
                (bot, read)
            });
            let read = read.collect();
            on_main(move || {
                with(|state| state.check_agreed(at, session, said, then, read));
                refresh_soon();
            });
        });
    }

    fn check_agreed(
        &mut self,
        at: ScreenId,
        session: String,
        said: Said,
        then: Then,
        bots: Vec<(String, Result<Read, Problem>)>,
    ) {
        if let Some(live) = self.lives.get_mut(&session) {
            live.agreeing = live.agreeing.saturating_sub(1);
        }
        let project = self.workspace.session(&session);
        let project = project.and_then(|entry| self.workspace.project(&entry.project));
        let Some(project) = project else {
            return;
        };
        for (bot, read) in bots {
            let read = match read {
                Ok(read) => read,
                Err(problem) => {
                    let words = || (tr!("bots-read-failed-title"), problem.text());
                    self.tell_user(Some(at), words);
                    self.give_back(at, session, said, then);
                    return;
                }
            };
            let agreed = project.bots.get(&bot).and_then(|bot| bot.agreed.as_ref());
            if agreed == Some(&read.mark) {
                continue;
            }
            let purpose = BotSheetPurpose::AgreeToAsk {
                again: agreed.is_some(),
            };
            let project = project.id.clone();
            let before = self.screens.get_mut(at);
            if let Some(before) = before.and_then(|screen| screen.asking.take()) {
                self.give_back(at, before.session, before.said, before.then);
            }
            let sheet = self.show_bot(at, purpose, Some(project), bot, read);
            if let Some(screen) = self.screens.get_mut(at) {
                screen.asking = sheet.map(|sheet| Asking {
                    session,
                    said,
                    then,
                    sheet,
                });
            }
            return;
        }
        self.say_or_redo(&session, said, then);
    }

    pub(super) fn holds_text(&self, session: &str) -> bool {
        let live = self.lives.get(session);
        live.is_some_and(|live| live.agreeing > 0 || !live.held.is_empty())
            || self.screens.iter().any(|screen| {
                let asking = screen.asking.as_ref();
                asking.is_some_and(|asking| asking.session == session)
            })
    }

    fn say_or_redo(&mut self, session: &str, said: Said, then: Then) {
        match then {
            Then::Say(when) => self.send(session, said, when),
            Then::Redo => self.redo(session, said),
        }
        self.save_workspace();
    }

    /// The user agreed to what the sheet had. Another bot may be left.
    pub(super) fn go_on_asking(&mut self, at: ScreenId, sheet: &str) {
        if let Some(asking) = self.take_asking(at, sheet) {
            self.say_if_agreed(at, &asking.session, asking.said, asking.then);
        }
    }

    /// The user closed the sheet.
    pub(super) fn give_up_asking(&mut self, at: ScreenId, sheet: &str) {
        if let Some(asking) = self.take_asking(at, sheet) {
            self.give_back(at, asking.session, asking.said, asking.then);
        }
    }

    fn take_asking(&mut self, at: ScreenId, sheet: &str) -> Option<Asking> {
        let asking = &mut self.screens.get_mut(at)?.asking;
        asking.take_if(|asking| asking.sheet == sheet)
    }

    /// Puts a message that is not sent back into its field, which still has one to start over with.
    fn give_back(&mut self, at: ScreenId, session: String, said: Said, then: Then) {
        if matches!(then, Then::Say(_)) {
            let insertion = Insertion {
                session,
                text: said.text,
                mentions: snapshot::mentions(&said.mentions),
            };
            self.send_to(at, ToScreen::Insert(insertion));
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
