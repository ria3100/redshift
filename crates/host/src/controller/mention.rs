// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Bots that the user points at in a message. The session's agent gets the message as it is, and
//! hears with it which bots it may ask. The user agrees to a project's bot before that.

use redshift_core::draft::Waiting;
use redshift_core::errand::{Called, Helper, Mention, Said, choose, unclear, written};
use redshift_core::schedule::BotRef;
use redshift_core::text::visible;
use redshift_core::timeline::Item;
use redshift_core::workspace::Look;

use super::bots::{look_of, own_look};
use super::question::About;
use super::screen::ScreenId;
use super::{From, Message, State, When, refresh_soon, with};
use crate::bots::{self, Head, Home, Problem, Read};
use crate::{profile, snapshot, work};
use redshift_protocol::contract::{BotMention, BotSheetPurpose, PointedBot};
use redshift_protocol::message::{Answer, Choice, Question};

/// What is done with a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Then {
    Say(When),
    /// The session starts over with it.
    Redo,
}

/// A message on its way out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Outgoing {
    pub(super) session: String,
    pub(super) waiting: Waiting,
    pub(super) then: Then,
    /// Names that two bots have and that the user meant neither with.
    plain: Vec<String>,
    /// What came with it from its screen is here.
    has_files: bool,
}

impl Outgoing {
    pub(super) fn new(session: &str, waiting: Waiting, then: Then) -> Self {
        Self {
            session: session.to_owned(),
            waiting,
            then,
            plain: Vec::new(),
            has_files: false,
        }
    }
}

/// A message whose bots are all known, and agreed to where they are the project's.
pub(super) struct Held {
    /// Where it was sent.
    pub(super) at: ScreenId,
    pub(super) waiting: Waiting,
    pub(super) when: When,
    known: Vec<BotRef>,
    plain: Vec<String>,
    pub(super) has_files: bool,
    /// The IDs of what it waits for.
    pub(super) awaits: Vec<String>,
}

/// A message that waits until the user agreed to a bot.
pub(super) struct Asking {
    pub(super) outgoing: Outgoing,
    pub(super) sheet: String,
}

/// A message with a name that one of the user's own bots and one of the project have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Unclear {
    outgoing: Outgoing,
    own: Helper,
    of_project: Helper,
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
        let bots = self.bots_to_write(session, [&*said.text]);
        let written = written(&said.text, &said.mentions, &bots);
        said.mentions.extend(written);
        said.mentions.sort_by_key(|mention| mention.at);
        said
    }

    /// The bots that a name in one of `texts` can mean.
    fn bots_to_write<'a>(
        &self,
        session: &str,
        texts: impl IntoIterator<Item = &'a str>,
    ) -> Vec<Helper> {
        if !texts.into_iter().any(|text| text.contains('@')) {
            return Vec::new();
        }
        let folder = self.folder(session);
        let is_file = |name: &str| {
            let folder = folder.as_ref();
            folder.is_some_and(|folder| folder.join(name).exists())
        };
        let bots = self.bots_to_point_at(session).into_iter();
        let bots = bots.map(|(bot, _)| helper(bot));
        bots.filter(|bot| !is_file(&bot.name)).collect()
    }

    /// Says it once it is clear which bots the message and its comments mean, these are there, and
    /// the user agreed to those of the project as they are now.
    pub(super) fn say_if_agreed(&mut self, at: ScreenId, outgoing: Outgoing) {
        let session = &outgoing.session;
        let entry = self.workspace.session(session);
        let project = entry.and_then(|entry| self.workspace.project(&entry.project));
        let Some(path) = project.map(|project| project.path.clone()) else {
            return;
        };
        if let Some(unclear) = self.unclear(&outgoing) {
            if self.screens.get(at).is_some() {
                self.ask_user(at, About::WhichBot(Box::new(unclear)));
            } else {
                self.give_back(outgoing);
            }
            return;
        }
        let bots = self.bots_in(&outgoing);
        if bots.is_empty() {
            self.say_or_redo(at, outgoing, bots);
            return;
        }
        let read = move || {
            let (own, of_project) = (Home::Own(profile::bots()), Home::Project(path));
            let read = bots.into_iter().map(|bot| {
                let read = match &bot {
                    BotRef::Own(folder) => bots::read(&own, folder),
                    BotRef::Project(folder) => bots::read(&of_project, folder),
                };
                (bot, read)
            });
            read.collect()
        };
        work::away(read, move |read| {
            with(|state| state.check_agreed(at, outgoing, read));
            refresh_soon();
        });
    }

    /// The texts that go out with the marks in them: the message, and the comments that go with it
    /// now.
    fn texts_of<'a>(
        &'a self,
        outgoing: &'a Outgoing,
    ) -> impl Iterator<Item = (&'a str, &'a [Mention])> + Clone {
        let comments = match outgoing.then {
            Then::Say(_) => {
                let entry = self.workspace.session(&outgoing.session);
                entry.map_or(&[][..], |entry| &entry.comments)
            }
            // They wait for the next message.
            Then::Redo => &[],
        };
        let said = &outgoing.waiting.said;
        let comments = comments.iter();
        let comments = comments.map(|comment| (&*comment.text, &*comment.mentions));
        std::iter::once((&*said.text, &*said.mentions)).chain(comments)
    }

    /// What the user has to be asked about the message first.
    fn unclear(&self, outgoing: &Outgoing) -> Option<Unclear> {
        let texts = self.texts_of(outgoing);
        let bots = self.bots_to_write(&outgoing.session, texts.clone().map(|(text, _)| text));
        let mut found = texts.flat_map(|(text, marked)| unclear(text, marked, &bots));
        found.find_map(|(_, fits)| {
            let is_own = |bot: &&&Helper| matches!(bot.bot, BotRef::Own(_));
            let own = fits.iter().find(is_own)?;
            let of_project = fits.iter().find(|bot| !is_own(bot))?;
            let is_plain = outgoing.plain.contains(&own.name);
            (!is_plain).then(|| Unclear {
                outgoing: outgoing.clone(),
                own: (*own).clone(),
                of_project: (*of_project).clone(),
            })
        })
    }

    pub(super) fn question_of_which(&self, unclear: &Unclear) -> Option<Question> {
        let entry = self.workspace.session(&unclear.outgoing.session)?;
        let project = self.workspace.project(&entry.project)?;
        let safe = |label| Choice::Safe { label };
        Some(Question::Choose {
            title: tr!(
                "errand-which-title",
                bot = snapshot::shown(&unclear.own.name)
            ),
            message: tr!("errand-which-message"),
            output: String::new(),
            choices: vec![
                safe(tr!("errand-origin-own")),
                safe(tr!(
                    "errand-origin-project",
                    project = visible(&project.name).into_owned()
                )),
                safe(tr!("errand-which-none")),
                Choice::Cancel {
                    label: tr!("dialog-cancel"),
                },
            ],
        })
    }

    fn decide_which(&mut self, at: ScreenId, unclear: Unclear, answer: &Answer) {
        let Unclear {
            mut outgoing,
            own,
            of_project,
        } = unclear;
        let session = outgoing.session.clone();
        match answer {
            Answer::Chosen { index: 0 } => self.choose_bot(&mut outgoing, &own),
            Answer::Chosen { index: 1 } => self.choose_bot(&mut outgoing, &of_project),
            Answer::Chosen { index: 2 } => outgoing.plain.push(own.name),
            _ => {
                self.give_back(outgoing);
                self.goes_on_writing(at, &session);
                self.save_drafts(&session);
                return;
            }
        }
        self.say_if_agreed(at, outgoing);
        self.save_drafts(&session);
    }

    /// Wherever it is not clear which bot is meant, it is `chosen`.
    fn choose_bot(&mut self, outgoing: &mut Outgoing, chosen: &Helper) {
        let texts = self.texts_of(outgoing).map(|(text, _)| text);
        let bots = self.bots_to_write(&outgoing.session, texts);
        let Said { text, mentions } = &mut outgoing.waiting.said;
        choose(text, mentions, &bots, chosen);
        if matches!(outgoing.then, Then::Say(_))
            && let Some(entry) = self.workspace.session_mut(&outgoing.session)
        {
            for comment in &mut entry.comments {
                choose(&comment.text, &mut comment.mentions, &bots, chosen);
            }
            self.screens.mark_changes(&outgoing.session);
        }
    }

    /// The bots that the message and its comments point at.
    fn bots_in(&self, outgoing: &Outgoing) -> Vec<BotRef> {
        let mut bots: Vec<BotRef> = Vec::new();
        for mention in self.texts_of(outgoing).flat_map(|(_, marked)| marked) {
            if !bots.contains(&mention.helper.bot) {
                bots.push(mention.helper.bot.clone());
            }
        }
        bots
    }

    fn check_agreed(
        &mut self,
        at: ScreenId,
        outgoing: Outgoing,
        bots: Vec<(BotRef, Result<Read, Problem>)>,
    ) {
        let project = self.workspace.session(&outgoing.session);
        let project = project.and_then(|entry| self.workspace.project(&entry.project));
        let Some(project) = project else {
            return;
        };
        let mut known = Vec::new();
        for (bot, read) in bots {
            let read = match read {
                Ok(read) => read,
                Err(problem) => {
                    let words = || (tr!("bots-read-failed-title"), problem.text());
                    self.tell_user(Some(at), words);
                    let session = outgoing.session.clone();
                    self.give_back(outgoing);
                    self.goes_on_writing(at, &session);
                    return;
                }
            };
            let BotRef::Project(folder) = &bot else {
                known.push(bot);
                continue;
            };
            let agreed = project.bots.get(folder);
            let agreed = agreed.and_then(|bot| bot.agreed.as_ref());
            if agreed == Some(&read.mark) {
                known.push(bot);
                continue;
            }
            let purpose = BotSheetPurpose::AgreeToAsk {
                again: agreed.is_some(),
            };
            let project = project.id.clone();
            let before = self.screens.get_mut(at);
            if let Some(before) = before.and_then(|screen| screen.asking.take()) {
                self.give_back(before.outgoing);
            }
            let sheet = self.show_bot(at, purpose, Some(project), folder.clone(), read);
            match (self.screens.get_mut(at), sheet) {
                (Some(screen), Some(sheet)) => screen.asking = Some(Asking { outgoing, sheet }),
                _ => self.give_back(outgoing),
            }
            return;
        }
        self.say_or_redo(at, outgoing, known);
    }

    /// The files of a message are here. Comments may have come meanwhile.
    pub(super) fn send_held(&mut self, session: &str, held: Held) {
        let outgoing = Outgoing {
            session: session.to_owned(),
            waiting: held.waiting,
            then: Then::Say(held.when),
            plain: held.plain,
            has_files: true,
        };
        self.say_or_redo(held.at, outgoing, held.known);
    }

    /// Looks again if a comment with another bot, or with a name that is not clear, came since the
    /// bots were `known`.
    fn say_or_redo(&mut self, at: ScreenId, outgoing: Outgoing, known: Vec<BotRef>) {
        let bots = self.bots_in(&outgoing);
        if bots.iter().any(|bot| !known.contains(bot)) || self.unclear(&outgoing).is_some() {
            return self.say_if_agreed(at, outgoing);
        }
        let Outgoing {
            session,
            waiting,
            then,
            plain,
            has_files,
        } = outgoing;
        match then {
            Then::Say(when) => {
                let held = Held {
                    at,
                    waiting,
                    when,
                    known,
                    plain,
                    has_files,
                    awaits: Vec::new(),
                };
                self.send(&session, held);
            }
            Then::Redo => self.redo_with_files(at, &session, waiting.said),
        }
        self.save_workspace();
        self.save_drafts(&session);
    }

    /// The user agreed to what the sheet had. Another bot may be left.
    pub(super) fn go_on_asking(&mut self, at: ScreenId, sheet: &str) {
        if let Some(asking) = self.take_asking(at, sheet) {
            self.say_if_agreed(at, asking.outgoing);
        }
    }

    /// The user closed the sheet.
    pub(super) fn give_up_asking(&mut self, at: ScreenId, sheet: &str) {
        if let Some(asking) = self.take_asking(at, sheet) {
            let session = asking.outgoing.session.clone();
            self.give_back(asking.outgoing);
            self.goes_on_writing(at, &session);
        }
    }

    fn take_asking(&mut self, at: ScreenId, sheet: &str) -> Option<Asking> {
        let asking = &mut self.screens.get_mut(at)?.asking;
        asking.take_if(|asking| asking.sheet == sheet)
    }

    /// Nobody is left to answer.
    pub(super) fn give_unclear_back(&mut self, unclear: Unclear) {
        self.give_back(unclear.outgoing);
    }

    /// Puts a message that is not sent back into its field, which still has one to start over with.
    pub(super) fn give_back(&mut self, outgoing: Outgoing) {
        if let Outgoing {
            session,
            waiting,
            then: Then::Say(_),
            ..
        } = outgoing
            && self.workspace.session(&session).is_some()
        {
            self.change_drafts(&session, |drafts| drafts.give_back(&waiting));
        }
    }

    /// What the agent gets for the user's message at `index` in the conversation: the bots in it by
    /// the names it calls them, and who these are. `None` if there is no such message.
    pub(super) fn message_at(&self, session: &str, index: usize) -> Option<Message> {
        let agent = self.agent_of(session)?;
        let items = self.lives.get(session)?.exchange.timeline.items();
        let Item::User {
            text,
            mentions,
            attachments,
            ..
        } = items.get(index)?
        else {
            return None;
        };
        if mentions.is_empty() {
            return Some(Message::new(From::User, agent, text, attachments));
        }
        let called = Called::in_items(&items[..=index]);
        let before = Called::in_items(&items[..index]);
        let role = |bot: &BotRef| self.role(session, bot);
        let told = called.told(text, mentions);
        Some(Message {
            material: called.introduction(mentions, &before, role),
            ..Message::new(From::User, agent, &told, attachments)
        })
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

/// The user answered what [`State::question_of_which`] asks, or closed it.
pub(super) fn answered(at: ScreenId, unclear: Unclear, answer: &Answer) {
    with(|state| state.decide_which(at, unclear, answer));
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use redshift_core::id::new_id;
    use redshift_core::timeline::Attachment;
    use redshift_core::workspace::{Comment, Side};
    use redshift_protocol::contract::{Action, BotItem, ChatRow, Completing, CompletionItem};
    use redshift_protocol::message::ToScreen;

    use super::super::question;
    use super::super::testing::{open, take, with_sessions};
    use super::super::{STATE, close_screen, shown};
    use super::*;
    use crate::bots::{FOLDER, Found};

    const AT: ScreenId = ScreenId::WINDOW;
    const OWN: usize = 0;
    const THEIRS: usize = 1;
    const NEITHER: usize = 2;
    const CANCEL: usize = 3;

    /// The user has a bot "Review", and so has the project "shop". What is said waits in the queue
    /// of "a".
    struct Twins {
        data: PathBuf,
        own: PathBuf,
    }

    impl Drop for Twins {
        fn drop(&mut self) {
            drop(STATE.take());
            let _ = std::fs::remove_dir_all(&self.data);
            let _ = std::fs::remove_dir_all(&self.own);
        }
    }

    fn make(folder: &Path) -> Found {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("SOUL.md"), "# Review\n\nReads.").unwrap();
        Found {
            folder: folder.file_name().unwrap().to_str().unwrap().into(),
            bot: Ok(Head {
                name: "Review".into(),
                description: "Reads.".into(),
            }),
        }
    }

    impl Twins {
        fn new() -> Self {
            let (mut state, data) = with_sessions();
            let own = profile::bots().join(format!("review-{}", new_id()));
            state.bots.own.push(make(&own));
            let theirs = make(&data.join("shop").join(FOLDER).join("r"));
            let project = state.workspace.projects[0].id.clone();
            state.bots.found.insert(project, vec![theirs]);
            state.lives.get_mut("a").unwrap().working_since = Some(1);
            STATE.set(Some(state));
            Self { data, own }
        }

        fn own(&self) -> BotRef {
            let folder = self.own.file_name().unwrap();
            BotRef::Own(folder.to_str().unwrap().into())
        }
    }

    fn on<R>(f: impl FnOnce(&mut State) -> R) -> R {
        with(f).unwrap()
    }

    fn theirs() -> BotRef {
        BotRef::Project("r".into())
    }

    fn helper_of(bot: BotRef) -> Helper {
        Helper {
            bot,
            name: "Review".into(),
            look: Look::default(),
        }
    }

    fn comment(text: &str) {
        let comment = Comment {
            id: new_id(),
            path: "f".into(),
            side: Side::New,
            first: 1,
            last: 1,
            excerpt: String::new(),
            is_outdated: false,
            text: text.into(),
            mentions: Vec::new(),
        };
        on(|state| {
            let entry = state.workspace.session_mut("a").unwrap();
            entry.comments.push(comment);
        });
    }

    fn send(text: &str) {
        send_from(AT, text);
    }

    fn send_from(at: ScreenId, text: &str) {
        let action = Action::Queue {
            session: "a".into(),
            text: text.into(),
            mentions: Vec::new(),
        };
        on(|state| state.send_by_itself(at, action));
        while work::go_on() {}
    }

    /// The question that the screen has now.
    fn asked() -> Option<(String, Question)> {
        on(State::refresh);
        shown(AT, u64::MAX);
        let all = on(|state| take(state, AT)).into_iter();
        all.rev().find_map(|what| match what {
            ToScreen::Ask { id, question } => Some((id, question)),
            _ => None,
        })
    }

    fn answer(index: usize) {
        let (id, question) = asked().expect("it asks");
        assert!(matches!(question, Question::Choose { .. }), "{question:?}");
        question::answered(AT, &id, Answer::Chosen { index });
        while work::go_on() {}
    }

    /// The sheet for a bot of the project.
    fn sheet() -> Option<String> {
        on(|state| Some(state.screens.get(AT)?.asking.as_ref()?.sheet.clone()))
    }

    /// The messages in the queue, each with the bots it points at.
    fn sent() -> Vec<(String, Vec<BotRef>)> {
        on(|state| {
            let queue = state.workspace.session("a").unwrap().queue.items().iter();
            let bots = |marks: &[Mention]| marks.iter().map(|m| m.helper.bot.clone()).collect();
            let all = queue.map(|queued| (queued.text.clone(), bots(&queued.mentions)));
            all.collect()
        })
    }

    fn written() -> String {
        on(|state| state.change_drafts("a", |drafts| drafts.message.value().text.clone()))
    }

    #[test]
    fn a_name_that_two_bots_have_is_asked_about_once_for_all_places() {
        let twins = Twins::new();
        comment("@Review here");
        send("@Review and @Review");
        assert_eq!(sent(), []);
        let (id, question) = asked().unwrap();
        let Question::Choose { title, choices, .. } = question else {
            panic!("{question:?}");
        };
        assert!(title.contains("Review"), "{title}");
        let Choice::Safe { label } = &choices[THEIRS] else {
            panic!("{choices:?}");
        };
        assert_eq!(label, "Bot of shop");
        assert!(matches!(choices[CANCEL], Choice::Cancel { .. }));
        question::answered(AT, &id, Answer::Chosen { index: OWN });
        while work::go_on() {}
        let text = "@Review and @Review\n\nf:1\n\n@Review here";
        assert_eq!(sent(), [(text.into(), vec![twins.own(); 3])]);
        assert_eq!((asked(), sheet()), (None, None));
    }

    #[test]
    fn the_user_agrees_to_the_bot_of_the_project_and_is_not_asked_again_which() {
        let _twins = Twins::new();
        send("@Review");
        answer(THEIRS);
        let sheet = sheet().expect("it has to be agreed to");
        assert_eq!((asked(), sent()), (None, vec![]));
        on(|state| state.perform(AT, Action::AgreeToBot { sheet }));
        while work::go_on() {}
        assert_eq!(asked(), None);
        assert_eq!(sent(), [("@Review".into(), vec![theirs()])]);
        // It is agreed to now.
        send("@Review");
        answer(THEIRS);
        assert_eq!((self::sheet(), sent().len()), (None, 2));
    }

    #[test]
    fn neither_bot_can_be_meant_or_nothing_be_sent() {
        let _twins = Twins::new();
        comment("@Review");
        send("@Review");
        answer(CANCEL);
        assert_eq!((written(), sent()), ("@Review".into(), vec![]));
        on(|state| {
            let entry = state.workspace.session("a").unwrap();
            assert_eq!(entry.comments[0].mentions, []);
            state.change_drafts("a", |drafts| drafts.message.change(Said::default()));
        });
        send("@Review");
        answer(NEITHER);
        assert_eq!(sent(), [("@Review\n\nf:1\n\n@Review".into(), vec![])]);
    }

    #[test]
    fn text_and_files_go_back_to_the_field_if_the_user_gives_up() {
        let _twins = Twins::new();
        let file = Attachment {
            name: "a.png".into(),
            path: "/tmp/a.png".into(),
            is_image: true,
        };
        on(|state| {
            state.change_drafts("a", |drafts| drafts.attachments_mut().push(file.clone()));
        });
        let has = || on(|state| state.change_drafts("a", |drafts| drafts.attachments().clone()));
        let clear = || {
            on(|state| state.change_drafts("a", |drafts| drafts.message.change(Said::default())));
        };
        send("@Review");
        answer(CANCEL);
        assert_eq!((written(), has()), ("@Review".into(), vec![file.clone()]));
        clear();
        send("@Review");
        answer(THEIRS);
        let sheet = sheet().expect("it has to be agreed to");
        on(|state| state.perform(AT, Action::CloseBotSheet { sheet }));
        assert_eq!((written(), has()), ("@Review".into(), vec![file.clone()]));
        assert_eq!((asked(), sent()), (None, vec![]));
        clear();
        send("@Review");
        answer(OWN);
        assert_eq!((has(), sent().len()), (vec![], 1));
        on(|state| {
            let queue = &state.workspace.session("a").unwrap().queue;
            assert_eq!(queue.items()[0].attachments, [file]);
        });
    }

    #[test]
    fn a_comment_with_such_a_name_that_comes_later_is_asked_about_too() {
        let twins = Twins::new();
        on(|state| {
            let files = super::super::bring::Coming::files("f".into(), AT);
            state.lives.get_mut("a").unwrap().attaching.push(files);
        });
        send("@Review");
        answer(OWN);
        assert_eq!((asked(), sent()), (None, vec![]), "its files are read");
        comment("@Review");
        on(|state| state.attached(AT, "a", "f", crate::attach::Attached::default()));
        answer(OWN);
        assert_eq!(sent()[0].1, vec![twins.own(); 2]);
    }

    #[test]
    fn what_a_closed_screen_was_asked_goes_back_to_the_field() {
        let _twins = Twins::new();
        let far = on(|state| {
            let far = state.screens.add(Some("a".into()));
            open(state, far);
            far
        });
        send_from(far, "@Review");
        assert!(on(|state| {
            let screen = state.screens.get(far).unwrap();
            screen.has_dialog()
        }));
        close_screen(far);
        assert_eq!((written(), sent()), ("@Review".into(), vec![]));
        assert_eq!(asked(), None);
    }

    #[test]
    fn a_bot_of_the_user_that_is_gone_is_told_of_before_anything_is_sent() {
        let twins = Twins::new();
        on(|state| state.bots.found.clear());
        std::fs::remove_dir_all(&twins.own).unwrap();
        send("@Review");
        let (_, question) = asked().unwrap();
        assert!(matches!(question, Question::Notice { .. }), "{question:?}");
        assert_eq!((written(), sent()), ("@Review".into(), vec![]));
    }

    fn says(state: &mut State, text: &str, bots: &[(usize, BotRef)]) {
        let marks = bots.iter().map(|(at, bot)| Mention {
            at: *at,
            helper: helper_of(bot.clone()),
        });
        let live = state.lives.get_mut("a").unwrap();
        live.exchange.timeline.push(Item::User {
            text: text.into(),
            mentions: marks.collect(),
            attachments: Vec::new(),
            quotes: None,
            point: None,
        });
    }

    #[test]
    fn the_agent_hears_names_that_mean_one_bot_and_the_user_reads_their_own_words() {
        let twins = Twins::new();
        on(|state| {
            says(state, "@Review, look", &[(0, twins.own())]);
            let first = state.message_at("a", 0).unwrap();
            assert_eq!(first.text, "@Review, look");
            assert!(first.material.unwrap().ends_with("- \"Review\": Reads."));
            let text = "@Review, then @Review";
            says(state, text, &[(0, twins.own()), (14, theirs())]);
            let second = state.message_at("a", 1).unwrap();
            assert_eq!(second.text, "@Review (user), then @Review (project)");
            assert!(second.material.unwrap().contains("was called"));
            let Item::User { text: kept, .. } = &state.lives["a"].exchange.timeline.items()[1]
            else {
                panic!("it is no message");
            };
            assert_eq!(kept, text);
            let again = state.messages_in("a", 0..2);
            let again: Vec<_> = again.iter().map(|message| &*message.text).collect();
            assert_eq!(
                again,
                ["@Review, look", "@Review (user), then @Review (project)"]
            );
            assert!(state.message_at("a", 2).is_none());
        });
    }

    #[test]
    fn what_is_offered_says_whose_it_is() {
        let _twins = Twins::new();
        let details = on(|state| {
            let bots = state.bots_to_point_at("a");
            let agent = state.agent_of("a").unwrap();
            let of = Completing::File { text: "rev".into() };
            let place = redshift_protocol::contract::ComposePlace::Message;
            let list = snapshot::completion(agent, place, of, &[], &[], &bots, "shop");
            let items = list.unwrap().items.into_iter();
            items
                .map(|CompletionItem { detail, .. }| detail)
                .collect::<Vec<_>>()
        });
        assert_eq!(details, ["Bot of shop · Reads.", "Your Bot · Reads."]);
    }

    #[test]
    fn both_bots_of_one_name_can_be_chosen_and_say_whose_they_are() {
        let twins = Twins::new();
        on(|state| {
            let project = state.workspace.projects[0].id.clone();
            let listed = |state: &State| -> Vec<(bool, Option<String>)> {
                let sidebar = state.sidebar(state.screens.get(AT).unwrap());
                let bots = sidebar.bots.into_iter();
                bots.map(|bot| (bot.project.is_some(), bot.origin))
                    .collect()
            };
            let both = vec![(true, Some("shop".into())), (false, Some("yours".into()))];
            assert_eq!(listed(state), both);
            let in_schedule = |state: &State, bot: &BotRef| {
                let item = state.bot_item(&project, bot);
                (item.is_of_project, item.origin)
            };
            assert_eq!(in_schedule(state, &theirs()), both[0]);
            assert_eq!(in_schedule(state, &twins.own()), both[1]);
            state.bots.found.clear();
            assert_eq!(listed(state), [(false, None)]);
            assert_eq!(in_schedule(state, &twins.own()), (false, None));
        });
    }

    #[test]
    fn errands_of_bots_with_one_name_are_told_apart() {
        let twins = Twins::new();
        let names = |state: &State| -> Vec<String> {
            let live = &state.lives["a"];
            let names = snapshot::Names::new(live, &state.workspace, "a");
            let rows = snapshot::rows(&live.exchange, None, None, None, &names).into_iter();
            let errands = rows.filter_map(|row| match row {
                ChatRow::Errand { errand, .. } => Some(errand),
                _ => None,
            });
            errands
                .map(|errand| {
                    let BotItem { name, .. } = errand.bot.unwrap();
                    assert_eq!(name, "Review", "what the bot is called");
                    errand.name
                })
                .collect()
        };
        on(|state| {
            let errand = r#"{"type":"errand","id":"e","state":"done","began":5,"seconds":7,"remembered":0,"isOwed":false}"#;
            let Ok(Item::Errand(errand)) = serde_json::from_str(errand) else {
                panic!("it is no errand");
            };
            for (bot, expected) in [
                (twins.own(), &["Review"][..]),
                (theirs(), &["Review (yours)", "Review (shop)"]),
            ] {
                says(state, "@Review", &[(0, bot.clone())]);
                let live = state.lives.get_mut("a").unwrap();
                live.exchange
                    .timeline
                    .push(Item::Errand(redshift_core::errand::Errand {
                        helper: Some(helper_of(bot)),
                        ..errand.clone()
                    }));
                assert_eq!(names(state), expected);
            }
        });
    }
}
