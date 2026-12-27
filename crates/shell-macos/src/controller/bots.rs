// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The user's own bots, those of the selected project, and what they remember. A session gets a
//! copy of the project's bot that the user agreed to, so what happens to its files afterwards
//! changes nothing in it.

use std::borrow::Cow;
use std::io;
use std::path::{Path, PathBuf};

use objc2::MainThreadMarker;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSFileManager, NSString, NSURL};
use redshift_agent::{Agent, BotLaunch, Memo, meets};
use redshift_core::bot::{SKILLS, Soul, with_skills};
use redshift_core::id::new_id;
use redshift_core::memory::{Note, brief};
use redshift_core::schedule::{BotRef, Schedule};
use redshift_core::store::{Store, Whose};
use redshift_core::text::visible;
use redshift_core::timeline::{Item, Notice};
use redshift_core::workspace::{Bot, Look, Place, Project, Session, Tint, Worker, Workspace};

use super::mention::Asking;
use super::{State, refresh_soon, tell_later, with};
use crate::bots::{self, Draft, FOLDER, Found, Home, Problem, Read, Saved};
use crate::cocoa::{confirm, on_main};
use crate::memory::{Edit, Memory, Page};
use crate::profile;
use crate::snapshot;
use crate::swift_ui::Action;
use crate::swift_ui::contract::{
    BotItem, BotSaved, BotSheet, BotSheetPurpose, BotTint, MemoryPage, MemorySheet,
};
use crate::work::spawn;

#[derive(Default)]
pub(crate) struct Bots {
    /// The user's own.
    pub(crate) own: Vec<Found>,
    /// The project that `found` is of.
    project: Option<String>,
    found: Vec<Found>,
    /// Tells the latest reading from those before it.
    serial: u64,
    pub(crate) sheet: Option<Sheet>,
    pub(crate) saved: Option<BotSaved>,
    pub(crate) memory: Option<Remembered>,
    /// A message that waits until the user agreed to the bots it points at.
    pub(super) asking: Option<Asking>,
}

impl Bots {
    pub(super) fn new(own: Vec<Found>) -> Self {
        Self {
            own,
            ..Self::default()
        }
    }

    pub(crate) fn of(&self, project: Option<&Project>) -> &[Found] {
        if self.project.as_ref() == project.map(|project| &project.id) {
            &self.found
        } else {
            &[]
        }
    }

    pub(crate) fn own(&self, folder: &str) -> Option<&Found> {
        self.own.iter().find(|bot| bot.folder == folder)
    }
}

/// A bot that is shown to the user. What it holds is used, not what the files say by then.
pub(crate) struct Sheet {
    id: String,
    purpose: BotSheetPurpose,
    project: Option<String>,
    folder: String,
    look: Look,
    read: Read,
    /// The file that is shown.
    shown: usize,
}

impl Sheet {
    pub(crate) fn item(&self) -> BotSheet {
        let (_, text) = &self.read.files[self.shown];
        let path = match self.project {
            Some(_) => format!("{FOLDER}/{}", self.folder),
            None => self.folder.clone(),
        };
        BotSheet {
            id: self.id.clone(),
            purpose: self.purpose.clone(),
            project: self.project.clone(),
            mark: self.read.mark.clone(),
            bot: snapshot::bot(&self.folder, &self.read.name, &self.look),
            body: self.read.soul.body.clone(),
            path: visible(&path).into_owned(),
            files: self
                .read
                .files
                .iter()
                .map(|(path, _)| visible(path).into_owned())
                .collect(),
            shown: u32::try_from(self.shown).unwrap_or_default(),
            text: visible(text).into_owned(),
        }
    }

    fn copy(&self) -> Bot {
        copy_of(&self.folder, &self.read, &self.look)
    }
}

/// The bot that an agent works as.
pub(super) enum At<'a> {
    /// One of the user's own, by its folder.
    Own(&'a str),
    /// The project's, as the user agreed to it, with where its files were copied to.
    Project {
        bot: &'a Bot,
        copy: PathBuf,
        project: &'a Path,
    },
}

/// A call of one of the app's tools.
pub(super) struct Asked {
    pub(super) session: String,
    /// The bot on this errand called it, not the session's agent.
    pub(super) errand: Option<String>,
    /// The process that waits for the answer.
    pub(super) serial: u64,
    pub(super) call: String,
}

pub(super) fn real(path: PathBuf) -> PathBuf {
    path.canonicalize().unwrap_or(path)
}

/// Whether the agent would not work by itself in `folder`, since the files of bots are there too.
pub(super) fn refuses_auto(agent: &dyn Agent, folder: &Path) -> bool {
    agent.abilities().auto_needs_bot_apart && meets(&real(profile::bots()), folder)
}

/// What a session keeps of a project's bot.
pub(super) fn copy_of(folder: &str, read: &Read, look: &Look) -> Bot {
    Bot {
        id: folder.to_owned(),
        name: read.name.clone(),
        instructions: read.text().to_owned(),
        symbol: look.symbol.clone(),
        tint: look.tint,
        skills: read.skills.clone(),
    }
}

/// What a bot remembers as it was read for the user.
pub(crate) struct Remembered {
    id: String,
    bot: BotItem,
    memory: Memory,
    pages: Vec<Page>,
    problem: Option<String>,
}

impl Remembered {
    pub(crate) fn item(&self) -> MemorySheet {
        MemorySheet {
            id: self.id.clone(),
            bot: self.bot.clone(),
            path: snapshot::with_tilde(&self.memory.folder()),
            pages: self
                .pages
                .iter()
                .map(|page| MemoryPage {
                    file: page.file.clone(),
                    text: page.text.clone(),
                })
                .collect(),
            problem: self.problem.clone(),
        }
    }
}

pub(crate) fn look_of(project: &Project, folder: &str) -> Look {
    let known = project.bots.get(folder);
    known.and_then(|bot| bot.look.clone()).unwrap_or_default()
}

pub(crate) fn own_look(workspace: &Workspace, folder: &str) -> Look {
    let known = workspace.own_bots.iter().find(|bot| bot.folder == folder);
    known.map_or_default(|bot| bot.look.clone())
}

pub(super) fn tint_of(tint: &BotTint) -> Tint {
    match tint {
        BotTint::Green => Tint::Green,
        BotTint::Orange => Tint::Orange,
        BotTint::Yellow => Tint::Yellow,
        BotTint::Blue => Tint::Blue,
        BotTint::Purple => Tint::Purple,
    }
}

/// Gives the bots of an earlier version, and the first ones, a folder each. A folder's name is
/// saved before it is made, and a bot leaves the workspace only after its folder is written, so
/// this can end anywhere and goes on the next time.
pub(super) fn move_bots(
    store: &Store,
    workspace: &mut Workspace,
    home: &Home,
) -> Result<(), Problem> {
    if workspace.unmoved_bots.is_empty() {
        return Ok(());
    }
    let known = workspace.own_bots.iter().map(|bot| bot.folder.clone());
    let chosen = workspace
        .unmoved_bots
        .iter()
        .filter_map(|b| b.folder.clone());
    let mut taken: Vec<String> = known.chain(chosen).collect();
    for unmoved in &mut workspace.unmoved_bots {
        if unmoved.folder.is_none() {
            let folder = bots::free_folder(home, &unmoved.bot.name, &taken)?;
            taken.push(folder.clone());
            unmoved.folder = Some(folder);
        }
    }
    store.save_workspace(workspace)?;
    let mut failed = None;
    let mut index = 0;
    while let Some(unmoved) = workspace.unmoved_bots.get(index) {
        let name = unmoved.bot.name.split_whitespace().collect::<Vec<_>>();
        let soul = Soul {
            name: Some(name.join(" ")),
            body: unmoved.bot.instructions.clone(),
        };
        let folder = unmoved.folder.as_deref().unwrap_or_default();
        match bots::make(home, folder, &soul.write()) {
            Ok(()) => workspace.bot_moved(index),
            Err(problem) => {
                failed = Some(problem);
                index += 1;
            }
        }
    }
    store.save_workspace(workspace)?;
    failed.map_or(Ok(()), Err)
}

fn home_of(project: Option<&str>) -> Option<Home> {
    with(|state| state.home(project)).flatten()
}

fn url_of(path: &std::path::Path) -> objc2::rc::Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

pub(super) fn reveal(project: Option<&str>, bot: &str) {
    if let Some(path) = home_of(project).and_then(|home| bots::place(&home, bot)) {
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url_of(&path)]));
    }
}

/// Moves the bot's folder to the Trash if the user is sure.
pub(super) fn delete(project: Option<&str>, bot: &str) {
    let (Some(home), Some(mtm)) = (home_of(project), MainThreadMarker::new()) else {
        return;
    };
    let message = match project {
        Some(id) => {
            let memory = with(|state| {
                let path = &state.workspace.project(id)?.path;
                Memory::of_project(&profile::bots(), path, bot)
            });
            let folder = memory.flatten().map(|memory| memory.folder());
            match folder.filter(|folder| folder.exists()) {
                Some(folder) => tr!(
                    "dialog-delete-project-bot-memory",
                    folder = snapshot::with_tilde(&folder)
                ),
                None => tr!("dialog-delete-project-bot-message"),
            }
        }
        None => tr!("dialog-delete-bot-message"),
    };
    let is_its = |schedule: &Schedule| match (&schedule.plan.bot, project) {
        (BotRef::Own(folder), None) => folder == bot,
        (BotRef::Project(folder), Some(project)) => {
            folder == bot && schedule.plan.project == project
        }
        _ => false,
    };
    let message = with_schedules(message, is_its);
    let sure = confirm(
        mtm,
        &tr!("dialog-delete-bot-title", folder = visible(bot)),
        &message,
        &tr!("dialog-delete-bot-button"),
    );
    if !sure {
        return;
    }
    let trashed = bots::regular(&home, bot).and_then(|path| {
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url_of(&path), None)
            .map_err(|error| {
                Problem::Other(io::Error::other(error.localizedDescription().to_string()))
            })
    });
    if let Err(problem) = trashed {
        tell_later(tr!("bots-delete-failed-title"), problem.text());
        return;
    }
    with(|state| {
        match project {
            Some(project) => {
                if let Some(project) = state.workspace.project_mut(project) {
                    project.bots.remove(bot);
                }
            }
            None => state.workspace.remove_bot(bot),
        }
        state.drop_schedules(is_its);
        state.read_bots();
    });
}

/// Adds to a question how many schedules go too.
pub(super) fn with_schedules(message: String, goes: impl Fn(&Schedule) -> bool) -> String {
    match with(|state| state.count_schedules(goes)).unwrap_or_default() {
        0 => message,
        count => format!("{message}\n\n{}", tr!("schedules-go-too", count = count)),
    }
}

/// Reads a bot, then shows or uses it.
fn read(home: Home, bot: String, then: impl FnOnce(&mut State, Read) + Send + 'static) {
    spawn(move || {
        let read = bots::read(&home, &bot);
        on_main(move || {
            match read {
                Ok(read) => {
                    with(|state| then(state, read));
                }
                Err(problem) => {
                    tell_later(tr!("bots-read-failed-title"), problem.text());
                    with(State::read_bots);
                }
            }
            refresh_soon();
        });
    });
}

impl State {
    fn home(&self, project: Option<&str>) -> Option<Home> {
        Some(match project {
            Some(project) => Home::Project(self.workspace.project(project)?.path.clone()),
            None => Home::Own(profile::bots()),
        })
    }

    /// Reads the bots when another project is selected.
    pub(super) fn follow_project(&mut self) {
        let project = self.workspace.current_project().map(|project| &project.id);
        if self.bots.project.as_ref() != project {
            self.read_bots();
        }
    }

    pub(super) fn read_bots(&mut self) {
        let bots = &mut self.bots;
        bots.serial += 1;
        let serial = bots.serial;
        let project = self.workspace.current_project();
        if bots.project.as_ref() != project.map(|project| &project.id) {
            bots.project = project.map(|project| project.id.clone());
            bots.found = Vec::new();
        }
        let folder = project.map(|project| project.path.clone());
        spawn(move || {
            let own = bots::read_all(&Home::Own(profile::bots()));
            let found = folder.map_or_else(Vec::new, |path| bots::read_all(&Home::Project(path)));
            on_main(move || {
                with(|state| {
                    if state.bots.serial == serial {
                        state.bots.own = own;
                        state.bots.found = found;
                    }
                });
                refresh_soon();
            });
        });
    }

    pub(super) fn perform_bot(&mut self, action: Action) {
        match action {
            Action::UseProjectBot { project, bot } => {
                if let Some(home) = self.home(Some(&project)) {
                    read(home, bot.clone(), move |state, read| {
                        state.use_bot(project, bot, read);
                    });
                }
            }
            Action::EditBot { project, bot } => {
                if let Some(home) = self.home(project.as_deref()) {
                    read(home, bot.clone(), move |state, read| {
                        state.show_bot(BotSheetPurpose::Edit, project, bot, read);
                    });
                }
            }
            Action::ShowBotFile { sheet, file } => {
                let file = usize::try_from(file).unwrap_or_default();
                if let Some(shown) = &mut self.bots.sheet
                    && shown.id == sheet
                    && file < shown.read.files.len()
                {
                    shown.shown = file;
                }
            }
            Action::AgreeToBot { sheet } => {
                let shown = self
                    .bots
                    .sheet
                    .take_if(|shown| shown.id == sheet && shown.purpose != BotSheetPurpose::Edit);
                if let Some(shown) = shown
                    && let Some(project) = shown.project.clone()
                {
                    self.agree(&project, &shown.folder, &shown.read);
                    match shown.purpose {
                        BotSheetPurpose::AgreeForSchedule => self.show_schedules(None),
                        BotSheetPurpose::AgreeToAsk { .. } => self.go_on_asking(&shown.id),
                        _ => self.begin_with(&project, &shown),
                    }
                }
            }
            Action::CloseBotSheet { sheet } => {
                self.bots.sheet.take_if(|shown| shown.id == sheet);
                self.give_up_asking(&sheet);
            }
            Action::SaveBot {
                draft,
                project,
                bot,
                mark,
                name,
                body,
                symbol,
                tint: color,
            } => {
                let look = Look {
                    symbol,
                    tint: tint_of(&color),
                };
                self.save_bot(draft, project, bot.zip(mark), Draft { name, body }, look);
            }
            Action::ShowMemory { project, bot } => self.show_memory(project.as_deref(), &bot),
            Action::ShowSessionMemory { session, errand } => {
                if let Some(memory) = self.memory_in(&session, errand.as_deref())
                    && let Some(bot) = self.bot_in(&session, errand.as_deref())
                {
                    show(memory, bot);
                }
            }
            Action::SaveMemory { sheet, pages } => self.save_memory(sheet, pages),
            Action::CloseMemory { sheet } => {
                self.bots.memory.take_if(|shown| shown.id == sheet);
            }
            _ => {}
        }
    }

    /// Shows the files of a project's bot.
    pub(super) fn review(&mut self, project: String, folder: String, purpose: BotSheetPurpose) {
        if let Some(home) = self.home(Some(&project)) {
            read(home, folder.clone(), move |state, read| {
                state.show_bot(purpose, Some(project), folder, read);
            });
        }
    }

    fn use_bot(&mut self, project: String, folder: String, read: Read) {
        let Some(entry) = self.workspace.project(&project) else {
            return;
        };
        let agreed = entry.bots.get(&folder).and_then(|bot| bot.agreed.as_ref());
        let purpose = match agreed {
            Some(mark) if *mark == read.mark => {
                let sheet = Sheet {
                    id: String::new(),
                    purpose: BotSheetPurpose::Agree,
                    look: look_of(entry, &folder),
                    project: None,
                    folder,
                    read,
                    shown: 0,
                };
                self.begin_with(&project, &sheet);
                return;
            }
            Some(_) => BotSheetPurpose::AgreeAgain,
            None => BotSheetPurpose::Agree,
        };
        self.show_bot(purpose, Some(project), folder, read);
    }

    /// Returns the ID of the sheet.
    pub(super) fn show_bot(
        &mut self,
        purpose: BotSheetPurpose,
        project: Option<String>,
        folder: String,
        read: Read,
    ) -> Option<String> {
        let look = match &project {
            Some(project) => look_of(self.workspace.project(project)?, &folder),
            None => own_look(&self.workspace, &folder),
        };
        let id = new_id();
        self.bots.sheet = Some(Sheet {
            id: id.clone(),
            purpose,
            look,
            project,
            folder,
            read,
            shown: 0,
        });
        Some(id)
    }

    fn agree(&mut self, project: &str, folder: &str, read: &Read) {
        if let Some(project) = self.workspace.project_mut(project) {
            project.bots.entry(folder.to_owned()).or_default().agreed = Some(read.mark.clone());
        }
    }

    fn begin_with(&mut self, project: &str, sheet: &Sheet) {
        self.new_session(
            Some(project),
            Some(Worker::ProjectBot(sheet.copy())),
            Place::NewWorktree,
        );
        if let Some(id) = self.workspace.selected.clone() {
            let copied = self
                .store
                .save_bot_files(Whose::Session(&id), sheet.read.skill_files());
            if let Err(error) = copied {
                if let Some(bot) = self
                    .workspace
                    .session_mut(&id)
                    .and_then(|session| session.project_bot.as_mut())
                {
                    bot.skills.clear();
                }
                tell_later(tr!("bots-skills-failed-title"), error.to_string());
            }
        }
        self.save_workspace();
        self.follow_selection();
    }

    fn save_bot(
        &mut self,
        draft: String,
        project: Option<String>,
        of: Option<(String, String)>,
        content: Draft,
        look: Look,
    ) {
        self.bots.saved = None;
        let Some(home) = self.home(project.as_deref()) else {
            return;
        };
        spawn(move || {
            let known = of.as_ref().map(|(bot, mark)| (&**bot, &**mark));
            let saved = bots::save(&home, known, &content);
            on_main(move || {
                with(|state| {
                    let problem = match saved {
                        Ok(saved) => {
                            match project {
                                Some(project) => {
                                    let mark = of.map(|(_, mark)| mark);
                                    state.saved_project_bot(&project, mark.as_ref(), &saved, look);
                                }
                                None => state.workspace.keep_bot(&saved.folder, look),
                            }
                            state.save_workspace();
                            None
                        }
                        Err(problem) => Some(problem.text()),
                    };
                    state.bots.saved = Some(BotSaved {
                        id: new_id(),
                        draft,
                        problem,
                    });
                    state.read_bots();
                });
                refresh_soon();
            });
        });
    }

    /// What the user wrote needs no question. But the editor does not show every character that
    /// came with the file, nor the skills.
    fn saved_project_bot(
        &mut self,
        project: &str,
        old: Option<&String>,
        saved: &Saved,
        look: Look,
    ) {
        let Some(entry) = self.workspace.project_mut(project) else {
            return;
        };
        let known = entry.bots.entry(saved.folder.clone()).or_default();
        known.look = Some(look);
        let is_new = old != Some(&saved.read.mark);
        let is_shown = matches!(visible(saved.read.text()), Cow::Borrowed(_));
        let knows_skills = saved.read.skill_files().is_empty()
            || (saved.same_skills && old.is_some() && known.agreed.as_ref() == old);
        if is_new && is_shown && knows_skills {
            self.agree(project, &saved.folder, &saved.read);
        }
    }

    fn bot_at<'a>(&'a self, session: &'a Session) -> io::Result<Option<At<'a>>> {
        if let Some(bot) = &session.project_bot {
            let project = self.workspace.project(&session.project);
            return Ok(Some(At::Project {
                bot,
                copy: self.store.bot_folder(Whose::Session(&session.id))?,
                project: project.map_or(Path::new(""), |project| &project.path),
            }));
        }
        Ok(session.bot.as_deref().map(At::Own))
    }

    /// What the session's agent gets to work as its bot.
    pub(super) fn bot_launch(
        &self,
        agent: &dyn Agent,
        session: &Session,
    ) -> io::Result<Option<BotLaunch>> {
        match self.bot_at(session)? {
            Some(bot) => self.launch_as(agent, &bot),
            None => Ok(None),
        }
    }

    /// What an agent gets to work as `bot`. `None` if the user removed it.
    pub(super) fn launch_as(
        &self,
        agent: &dyn Agent,
        bot: &At<'_>,
    ) -> io::Result<Option<BotLaunch>> {
        let abilities = agent.abilities();
        if !abilities.instructions {
            let reason = tr!("agent-no-bots", agent = agent.name());
            return Err(io::Error::other(reason));
        }
        let root = real(profile::bots());
        let mut launch = BotLaunch {
            instructions: String::new(),
            memory: String::new(),
            reads: Vec::new(),
            locked: vec![root.clone()],
        };
        match bot {
            At::Project { bot, copy, .. } => {
                launch.instructions =
                    with_skills(&bot.instructions, &bot.skills, &copy.join(SKILLS));
                if !bot.skills.is_empty() {
                    launch.reads.push(copy.clone());
                    launch.locked.push(copy.clone());
                }
            }
            At::Own(folder) => {
                if let Some(unmoved) = self.unmoved(folder) {
                    launch.instructions.clone_from(&unmoved.instructions);
                    return Ok(Some(launch));
                }
                let bot = match bots::read(&Home::Own(root.clone()), folder) {
                    Err(problem) if problem.is_missing() => return Ok(None),
                    read => read.map_err(|problem| io::Error::other(problem.text()))?,
                };
                let skills = root.join(folder).join(SKILLS);
                launch.instructions = with_skills(bot.text(), &bot.skills, &skills);
                if !bot.skills.is_empty() {
                    launch.reads.push(skills);
                }
            }
        }
        if let Some(memory) = self.memory_at(bot).filter(|_| abilities.tools) {
            let folder = root.join(memory.path());
            launch.memory = match memory.index() {
                Ok(index) => brief(&index, &folder),
                Err(problem) => format!("Your memory cannot be read: {}", problem.text()),
            };
            launch.reads.push(folder);
        }
        Ok(Some(launch))
    }

    fn unmoved(&self, bot: &str) -> Option<&Bot> {
        let mut unmoved = self.workspace.unmoved_bots.iter();
        unmoved.find_map(|unmoved| (unmoved.bot.id == bot).then_some(&unmoved.bot))
    }

    fn memory_at(&self, bot: &At<'_>) -> Option<Memory> {
        let root = profile::bots();
        match bot {
            At::Project { bot, project, .. } => Memory::of_project(&root, project, &bot.id),
            At::Own(folder) if self.unmoved(folder).is_some() => None,
            At::Own(folder) => Memory::of_own(&root, folder),
        }
    }

    /// The memory of the session's bot, or of the one on an errand.
    fn memory_in(&self, session: &str, errand: Option<&str>) -> Option<Memory> {
        let entry = self.workspace.session(session)?;
        let Some(errand) = errand else {
            return self.memory_at(&self.bot_at(entry).ok()??);
        };
        let root = profile::bots();
        match &self.errand(session, errand)?.helper.bot {
            BotRef::Own(folder) => Memory::of_own(&root, folder),
            BotRef::Project(folder) => {
                let project = self.workspace.project(&entry.project)?;
                Memory::of_project(&root, &project.path, folder)
            }
        }
    }

    fn bot_in(&self, session: &str, errand: Option<&str>) -> Option<BotItem> {
        if let Some(errand) = errand {
            return Some(snapshot::helper(&self.errand(session, errand)?.helper));
        }
        let entry = self.workspace.session(session)?;
        snapshot::bot_of(&self.workspace, &self.bots, entry)
    }

    /// Adds what the bot that works there wants to remember to its memory, and to no other.
    pub(super) fn remember(
        &mut self,
        session: &str,
        errand: Option<&str>,
        call: String,
        memo: &Memo,
    ) {
        let memory = self
            .memory_in(session, errand)
            .ok_or_else(|| "This session has no memory.".to_owned());
        let agent = self
            .exchange_mut(session, errand)
            .and_then(|exchange| exchange.agent.as_ref());
        let Some(serial) = agent.map(|agent| agent.serial) else {
            return;
        };
        let asked = Asked {
            session: session.to_owned(),
            errand: errand.map(str::to_owned),
            serial,
            call,
        };
        let note = Note::new(&memo.note, memo.topic.as_deref(), memo.details.as_deref());
        let (memory, note) = match memory.and_then(|memory| Ok((memory, note?))) {
            Ok(both) => both,
            Err(reason) => return self.answer_call(&asked, Err(&reason)),
        };
        spawn(move || {
            let added = memory.add(&note);
            on_main(move || {
                with(|state| state.remembered(&asked, note, added));
                refresh_soon();
            });
        });
    }

    fn remembered(&mut self, asked: &Asked, note: Note, added: Result<bool, Problem>) {
        let notice = match added {
            Ok(true) => {
                self.answer_call(asked, Ok("Remembered."));
                Notice::Remembered {
                    note: note.text,
                    file: note.topic.map(|topic| topic.file),
                }
            }
            Ok(false) => return self.answer_call(asked, Ok("That is in your memory already.")),
            Err(problem) => {
                let reason = problem.text();
                self.answer_call(asked, Err(&reason));
                Notice::NotRemembered {
                    note: note.text,
                    reason,
                }
            }
        };
        self.show_memo(&asked.session, asked.errand.as_deref(), notice);
    }

    fn show_memo(&mut self, session: &str, errand: Option<&str>, notice: Notice) {
        if let Some(errand) = errand
            && matches!(notice, Notice::Remembered { .. })
        {
            self.count_memo(session, errand);
        }
        if let Some(exchange) = self.exchange_mut(session, errand) {
            exchange.timeline.push(Item::Notice(notice));
            self.save_talk(session, errand);
        }
    }

    /// Tells the agent what came of a tool of the app, unless it is another process by now.
    pub(super) fn answer_call(&mut self, asked: &Asked, result: Result<&str, &str>) {
        self.tell_agent(&asked.session, asked.errand.as_deref(), |agent| {
            if agent.serial == asked.serial {
                agent.returned(&asked.call, result)
            } else {
                Vec::new()
            }
        });
    }

    fn show_memory(&self, project: Option<&str>, folder: &str) {
        let root = profile::bots();
        let (found, memory, look) = match project {
            Some(id) => {
                let Some(project) = self.workspace.project(id) else {
                    return;
                };
                (
                    self.bots.of(Some(project)).iter(),
                    Memory::of_project(&root, &project.path, folder),
                    look_of(project, folder),
                )
            }
            None => (
                self.bots.own.iter(),
                Memory::of_own(&root, folder),
                own_look(&self.workspace, folder),
            ),
        };
        let mut found = found.filter(|found| found.folder == folder);
        let name = found
            .find_map(|found| Some(found.bot.as_ref().ok()?.name.as_str()))
            .unwrap_or(folder);
        if let Some(memory) = memory {
            show(memory, snapshot::bot(folder, name, &look));
        }
    }

    fn save_memory(&mut self, sheet: String, pages: Vec<MemoryPage>) {
        let Some(shown) = self.bots.memory.as_mut().filter(|shown| shown.id == sheet) else {
            return;
        };
        shown.problem = None;
        let memory = shown.memory.clone();
        let edits: Vec<Edit> = pages
            .into_iter()
            .filter_map(|page| {
                let base = &shown.pages.iter().find(|p| p.file == page.file)?.text;
                (page.text != *base).then(|| Edit {
                    file: page.file,
                    base: base.clone(),
                    text: page.text,
                })
            })
            .collect();
        if edits.is_empty() {
            self.bots.memory = None;
            return;
        }
        spawn(move || {
            let saved = memory.save(&edits);
            on_main(move || {
                with(|state| {
                    let shown = &mut state.bots.memory;
                    match saved {
                        Ok(()) => {
                            shown.take_if(|shown| shown.id == sheet);
                        }
                        Err(problem) => {
                            if let Some(shown) = shown.as_mut().filter(|shown| shown.id == sheet) {
                                shown.problem = Some(problem.text());
                            }
                        }
                    }
                });
                refresh_soon();
            });
        });
    }
}

/// Reads the memory and shows it.
fn show(memory: Memory, bot: BotItem) {
    spawn(move || {
        let pages = memory.pages();
        on_main(move || {
            match pages {
                Ok(pages) => {
                    with(|state| {
                        state.bots.memory = Some(Remembered {
                            id: new_id(),
                            bot,
                            memory,
                            pages,
                            problem: None,
                        });
                    });
                }
                Err(problem) => tell_later(tr!("memory-read-failed-title"), problem.text()),
            }
            refresh_soon();
        });
    });
}

#[cfg(test)]
mod tests {
    use redshift_core::workspace::UnmovedBot;
    use std::fs;

    use redshift_core::agent::AgentId;

    use super::*;

    struct Data(PathBuf);

    impl Data {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("redshift-move-{}", new_id())))
        }

        fn store(&self) -> Store {
            Store::new(&self.0)
        }

        fn bots(&self) -> PathBuf {
            self.0.join("bots")
        }

        fn home(&self) -> Home {
            Home::Own(self.bots())
        }

        fn soul(&self, folder: &str) -> String {
            fs::read_to_string(self.bots().join(folder).join("SOUL.md")).unwrap()
        }

        fn folders(&self) -> Vec<String> {
            let found = bots::read_all(&self.home());
            found.into_iter().map(|bot| bot.folder).collect()
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Two bots with the same name, each with a session.
    fn old() -> Workspace {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Path::new("/shop"));
        for (id, instructions) in [("1", "One"), ("2", "Two")] {
            workspace.unmoved_bots.push(UnmovedBot {
                bot: Bot {
                    id: id.into(),
                    name: "Code review".into(),
                    instructions: instructions.into(),
                    symbol: "hammer".into(),
                    tint: Tint::Purple,
                    skills: Vec::new(),
                },
                folder: None,
            });
            let session = workspace
                .new_session(
                    &project,
                    Some(Worker::Bot(id.into())),
                    Place::Folder,
                    &AgentId::ClaudeCode,
                    0,
                )
                .unwrap();
            workspace.session_mut(&session).unwrap().title = id.into();
        }
        workspace
    }

    /// The instructions that each session's bot has now, by title.
    fn check(data: &Data, workspace: &Workspace) {
        assert_eq!(data.folders(), ["Code-review", "Code-review-2"]);
        assert_eq!(workspace.unmoved_bots, []);
        assert_eq!(workspace.own_bots.len(), 2);
        assert!(
            workspace
                .own_bots
                .iter()
                .all(|bot| bot.look.symbol == "hammer")
        );
        for (title, soul) in [
            ("1", "# Code review\n\nOne\n"),
            ("2", "# Code review\n\nTwo\n"),
        ] {
            let mut sessions = workspace.sessions.iter();
            let session = sessions.find(|session| session.title == title).unwrap();
            assert_eq!(data.soul(session.bot.as_deref().unwrap()), soul);
        }
    }

    #[test]
    fn bots_move_to_folders_once() {
        let data = Data::new();
        let mut workspace = old();
        move_bots(&data.store(), &mut workspace, &data.home()).unwrap();
        check(&data, &workspace);
        let mut saved = data.store().load_workspace().unwrap().unwrap();
        assert_eq!(saved, workspace);
        move_bots(&data.store(), &mut saved, &data.home()).unwrap();
        check(&data, &saved);
    }

    #[test]
    fn a_move_that_was_cut_off_goes_on() {
        let data = Data::new();
        let mut workspace = old();
        fs::create_dir_all(data.bots()).unwrap();
        // The names were saved, one folder is there, and the next has no file yet.
        for (unmoved, folder) in workspace
            .unmoved_bots
            .iter_mut()
            .zip(["Code-review", "Code-review-2"])
        {
            unmoved.folder = Some(folder.into());
        }
        bots::make(&data.home(), "Code-review", "# Code review\n\nOne\n").unwrap();
        fs::create_dir(data.bots().join("Code-review-2")).unwrap();
        move_bots(&data.store(), &mut workspace, &data.home()).unwrap();
        check(&data, &workspace);
    }

    #[test]
    fn a_bot_that_cannot_be_written_stays() {
        let data = Data::new();
        let mut workspace = old();
        fs::create_dir_all(data.bots()).unwrap();
        workspace.unmoved_bots[0].folder = Some("Code-review".into());
        // Something else took its place.
        fs::write(data.bots().join("Code-review"), "").unwrap();
        assert!(move_bots(&data.store(), &mut workspace, &data.home()).is_err());
        let saved = data.store().load_workspace().unwrap().unwrap();
        assert_eq!(saved.unmoved_bots.len(), 1);
        assert_eq!(saved.unmoved_bots[0].bot.instructions, "One");
        fs::remove_file(data.bots().join("Code-review")).unwrap();
        move_bots(&data.store(), &mut workspace, &data.home()).unwrap();
        check(&data, &{
            let mut sorted = workspace;
            sorted.own_bots.sort_by(|a, b| a.folder.cmp(&b.folder));
            sorted
        });
    }
}
