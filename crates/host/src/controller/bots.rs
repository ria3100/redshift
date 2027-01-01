// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The user's own bots, those of the selected projects, and what they remember. A session gets a
//! copy of the project's bot that the user agreed to, so what happens to its files afterwards
//! changes nothing in it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use redshift_agent::{Agent, BotLaunch, Memo, meets};
use redshift_core::bot::{SKILLS, Soul, folder_name, with_skills};
use redshift_core::id::new_id;
use redshift_core::memory::{Note, brief};
use redshift_core::schedule::BotRef;
use redshift_core::store::Whose;
use redshift_core::text::{visible, visible_in_one_line};
use redshift_core::timeline::{Item, Notice};
use redshift_core::workspace::{Bot, BotAgent, Look, Mode, Project, Session, Worker, Workspace};
use redshift_os::{on_main, trash};

use super::question::{About, is_with};
use super::screen::ScreenId;
use super::{State, refresh_soon, with};
use crate::bots::{self, Draft, FOLDER, Found, Home, Problem, Read, Saved};
use crate::memory::{Edit, Memory, Page};
use crate::profile;
use crate::snapshot;
use crate::work::spawn;
use redshift_i18n as i18n;
use redshift_protocol::contract::{self, Action};
use redshift_protocol::contract::{
    BotItem, BotSaved, BotSheet, BotSheetPurpose, BotSymbol, MemoryPage, MemorySheet,
};
use redshift_protocol::message::{SelectedBot, ToScreen};
use serde::{Deserialize, Serialize};

#[derive(Default)]
pub(crate) struct Bots {
    /// The user's own.
    pub(crate) own: Vec<Found>,
    /// Those of the projects that the screens show, by project.
    pub(super) found: HashMap<String, Vec<Found>>,
    /// Tells the latest reading from those before it.
    serial: u64,
}

impl Bots {
    pub(super) fn new(own: Vec<Found>) -> Self {
        Self {
            own,
            ..Self::default()
        }
    }

    pub(crate) fn of(&self, project: Option<&Project>) -> &[Found] {
        let found = project.and_then(|project| self.found.get(&project.id));
        found.map_or(&[], Vec::as_slice)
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
    /// What the user chose for it to work with.
    agent: Option<BotAgent>,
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
            path: visible_in_one_line(&path).into_owned(),
            files: self
                .read
                .files
                .iter()
                .map(|(path, _)| visible_in_one_line(path).into_owned())
                .collect(),
            shown: u32::try_from(self.shown).unwrap_or_default(),
            text: visible(text).into_owned(),
            agent: self.agent.clone().map(|with| contract::BotAgent {
                agent: with.agent.into(),
                model: with.model,
            }),
        }
    }

    fn copy(&self) -> Bot {
        copy_of(&self.folder, &self.read, &self.look)
    }
}

/// What the editor of a bot has that is not in its files.
struct Chosen {
    look: Look,
    agent: Option<BotAgent>,
}

impl Chosen {
    fn new(symbol: BotSymbol, agent: Option<contract::BotAgent>) -> Self {
        Self {
            look: Look {
                symbol: symbol.into(),
            },
            agent: agent.map(|with| BotAgent {
                agent: with.agent.into(),
                model: with.model,
            }),
        }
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

/// Whether the agent would not work in `folder` in this mode, since the files of bots are there too.
pub(super) fn refuses(agent: &dyn Agent, mode: Mode, folder: &Path) -> bool {
    needs_bot_apart(agent, mode) && meets(&real(profile::bots()), folder)
}

/// Whether the agent could change the files of bots without asking if they are in its folder.
fn needs_bot_apart(agent: &dyn Agent, mode: Mode) -> bool {
    agent.abilities().needs_bot_apart.contains(&mode)
}

/// `mode`, or the next stricter one in which the agent leaves the files of bots in `folder` alone.
pub(super) fn mode_for_bot(agent: &dyn Agent, mode: Mode, folder: &Path) -> Mode {
    stricter(agent, mode, || meets(&real(profile::bots()), folder))
}

fn stricter(agent: &dyn Agent, mode: Mode, is_together: impl FnOnce() -> bool) -> Mode {
    if !needs_bot_apart(agent, mode) || !is_together() {
        return mode;
    }
    let mut modes = Mode::ALL.into_iter().rev().filter(|other| *other < mode);
    modes
        .find(|mode| !needs_bot_apart(agent, *mode))
        .unwrap_or(Mode::Ask)
}

/// What a session keeps of a project's bot.
pub(super) fn copy_of(folder: &str, read: &Read, look: &Look) -> Bot {
    Bot {
        id: folder.to_owned(),
        name: read.name.clone(),
        instructions: read.text().to_owned(),
        symbol: look.symbol,
        skills: read.skills.clone(),
    }
}

/// The bot that has a memory.
#[derive(Clone, Serialize, Deserialize)]
struct Owner {
    /// `None` if it is the user's own.
    project: Option<String>,
    folder: String,
}

/// What a bot remembers as it was read for the user.
pub(crate) struct Remembered {
    id: String,
    owner: Owner,
    bot: BotItem,
    memory: Memory,
    pages: Vec<Page>,
    problem: Option<String>,
}

/// A memory that is shown, for the next host.
#[derive(Serialize, Deserialize)]
pub(super) struct KeptMemory {
    id: String,
    owner: Owner,
    bot: BotItem,
    pages: Vec<MemoryPage>,
}

impl Remembered {
    pub(super) fn kept(&self) -> KeptMemory {
        KeptMemory {
            id: self.id.clone(),
            owner: self.owner.clone(),
            bot: self.bot.clone(),
            pages: self.item().pages,
        }
    }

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

/// What an agent gets to work as `bot`. `None` if the user removed it.
pub(super) fn launch_as(agent: &dyn Agent, bot: &At<'_>) -> io::Result<Option<BotLaunch>> {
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
            launch.instructions = with_skills(&bot.instructions, &bot.skills, &copy.join(SKILLS));
            if !bot.skills.is_empty() {
                launch.reads.push(copy.clone());
                launch.locked.push(copy.clone());
            }
        }
        At::Own(folder) => {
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
    if let Some(memory) = memory_at(bot).filter(|_| abilities.tools) {
        let folder = root.join(memory.path());
        launch.memory = match memory.index() {
            Ok(index) => brief(&index, &folder),
            Err(problem) => format!("Your memory cannot be read: {}", problem.text()),
        };
        launch.reads.push(folder);
    }
    Ok(Some(launch))
}

fn memory_at(bot: &At<'_>) -> Option<Memory> {
    let root = profile::bots();
    match bot {
        At::Project { bot, project, .. } => Memory::of_project(&root, project, &bot.id),
        At::Own(folder) => Memory::of_own(&root, folder),
    }
}

/// Makes the bots of a new installation. A folder that has a bot stays as it is.
pub(super) fn make_first_bots(
    workspace: &mut Workspace,
    home: &Home,
    first: Vec<(Soul, Look)>,
) -> Result<(), Problem> {
    let mut failed = None;
    for (soul, look) in first {
        let folder = first_folder(&soul);
        match bots::make(home, &folder, &soul.write()) {
            Ok(()) => {
                let agent = workspace.agent_of_bot("", &BotRef::Own(folder.clone()));
                let agent = agent.cloned();
                workspace.keep_bot(&folder, look, agent);
            }
            Err(problem) => failed = Some(problem),
        }
    }
    failed.map_or(Ok(()), Err)
}

/// Nothing but the first bots is there, as when the app ended while it made them.
pub(super) fn has_first_only(found: &[Found], first: &[(Soul, Look)]) -> bool {
    let folders: Vec<String> = first.iter().map(|(soul, _)| first_folder(soul)).collect();
    found.iter().all(|bot| folders.contains(&bot.folder))
}

fn first_folder(soul: &Soul) -> String {
    folder_name(soul.name.as_deref().unwrap_or_default())
}

/// Moves the bot's folder to the Trash.
pub(super) fn delete(at: ScreenId, project: Option<&str>, bot: &str) {
    let Some(home) = with(|state| state.home(project)).flatten() else {
        return;
    };
    let trashed = bots::regular(&home, bot).and_then(|path| trash(&path).map_err(Problem::Other));
    if let Err(problem) = trashed {
        let words = || (tr!("bots-delete-failed-title"), problem.text());
        with(|state| state.tell_user(Some(at), words));
        return;
    }
    with(|state| {
        match project {
            Some(id) => {
                if let Some(project) = state.workspace.project_mut(id) {
                    project.bots.remove(bot);
                }
            }
            None => state.workspace.remove_bot(bot),
        }
        state.drop_schedules(|schedule| is_with(schedule, project, bot));
        state.read_bots();
    });
}

/// Reads a bot, then shows or uses it.
fn read(
    at: ScreenId,
    home: Home,
    bot: String,
    then: impl FnOnce(&mut State, Read) + Send + 'static,
) {
    spawn(move || {
        let read = bots::read(&home, &bot);
        on_main(move || {
            match read {
                Ok(read) => {
                    with(|state| then(state, read));
                }
                Err(problem) => {
                    with(|state| {
                        let words = || (tr!("bots-read-failed-title"), problem.text());
                        state.tell_user(Some(at), words);
                        state.read_bots();
                    });
                }
            }
            refresh_soon();
        });
    });
}

impl State {
    pub(super) fn home(&self, project: Option<&str>) -> Option<Home> {
        Some(match project {
            Some(project) => Home::Project(self.workspace.project(project)?.path.clone()),
            None => Home::Own(profile::bots()),
        })
    }

    /// The projects that the screens show, with their folders.
    fn shown_projects(&self) -> HashMap<String, PathBuf> {
        let selected = self.screens.iter().map(|screen| screen.selected.as_deref());
        let projects = selected.filter_map(|selected| self.workspace.current_project(selected));
        projects
            .map(|project| (project.id.clone(), project.path.clone()))
            .collect()
    }

    /// Reads the bots when another project is selected.
    pub(super) fn follow_project(&mut self) {
        let shown = self.shown_projects();
        let found = &self.bots.found;
        if shown.len() != found.len() || shown.keys().any(|project| !found.contains_key(project)) {
            self.read_bots();
        }
    }

    pub(super) fn read_bots(&mut self) {
        let shown = self.shown_projects();
        let bots = &mut self.bots;
        bots.serial += 1;
        let serial = bots.serial;
        bots.found.retain(|project, _| shown.contains_key(project));
        for project in shown.keys() {
            bots.found.entry(project.clone()).or_default();
        }
        spawn(move || {
            let own = bots::read_all(&Home::Own(profile::bots()));
            let read = |(project, path)| (project, bots::read_all(&Home::Project(path)));
            let found = shown.into_iter().map(read).collect();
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

    pub(super) fn perform_bot(&mut self, at: ScreenId, action: Action) {
        match action {
            Action::DeleteBot { project, bot } => {
                self.ask_user(at, About::DeleteBot { project, bot });
            }
            Action::RevealBot { project, bot } => {
                let home = self.home(project.as_deref());
                if let Some(path) = home.and_then(|home| bots::place(&home, &bot)) {
                    self.send_to(
                        at,
                        ToScreen::Reveal {
                            path: path.to_string_lossy().into_owned(),
                        },
                    );
                }
            }
            Action::UseProjectBot { project, bot } => {
                if let Some(home) = self.home(Some(&project)) {
                    let number = self.acting;
                    read(at, home, bot.clone(), move |state, read| {
                        state.as_part_of(number, |state| state.use_bot(at, project, bot, read));
                    });
                }
            }
            Action::EditBot { project, bot } => {
                if let Some(home) = self.home(project.as_deref()) {
                    // The editor is on it.
                    self.reveal_sidebar(at);
                    read(at, home, bot.clone(), move |state, read| {
                        state.show_bot(at, BotSheetPurpose::Edit, project, bot, read);
                    });
                }
            }
            Action::ShowBotFile { sheet, file } => {
                let file = usize::try_from(file).unwrap_or_default();
                let screen = self.screens.get_mut(at);
                if let Some(shown) = screen.and_then(|screen| screen.bot_sheet.as_mut())
                    && shown.id == sheet
                    && file < shown.read.files.len()
                {
                    shown.shown = file;
                }
            }
            Action::AgreeToBot { sheet } => {
                let shown = self.screens.get_mut(at).and_then(|screen| {
                    let agrees = |shown: &mut Sheet| {
                        shown.id == sheet && shown.purpose != BotSheetPurpose::Edit
                    };
                    screen.bot_sheet.take_if(agrees)
                });
                if let Some(shown) = shown
                    && let Some(project) = shown.project.clone()
                {
                    self.agree(&project, &shown.folder, &shown.read);
                    match shown.purpose {
                        BotSheetPurpose::AgreeForSchedule => self.agreed_for_schedule(at),
                        BotSheetPurpose::AgreeToAsk { .. } => self.go_on_asking(at, &shown.id),
                        _ => self.begin_with(at, &project, &shown),
                    }
                }
            }
            Action::CloseBotSheet { sheet } => {
                if let Some(screen) = self.screens.get_mut(at) {
                    screen.bot_sheet.take_if(|shown| shown.id == sheet);
                }
                self.give_up_asking(at, &sheet);
            }
            Action::SaveBot {
                draft,
                project,
                bot,
                mark,
                name,
                body,
                symbol,
                agent,
            } => {
                let content = Draft { name, body };
                let chosen = Chosen::new(symbol, agent);
                self.save_bot(at, draft, project, bot.zip(mark), content, chosen);
            }
            Action::ShowMemory { project, bot } => {
                self.reveal_sheets(at);
                self.show_memory(at, project, bot);
            }
            Action::ShowSessionMemory { session, errand } => {
                if let Some(owner) = self.owner_in(&session, errand.as_deref())
                    && let Some(memory) = self.memory_of(&owner)
                    && let Some(bot) = self.bot_in(&session, errand.as_deref())
                {
                    self.reveal_sheets(at);
                    show(at, owner, memory, bot);
                }
            }
            Action::SaveMemory { sheet, pages } => self.save_memory(at, sheet, pages),
            Action::CloseMemory { sheet } => {
                if let Some(screen) = self.screens.get_mut(at) {
                    screen.memory.take_if(|shown| shown.id == sheet);
                }
            }
            _ => {}
        }
    }

    /// Shows the files of a project's bot.
    pub(super) fn review(
        &mut self,
        at: ScreenId,
        project: String,
        folder: String,
        purpose: BotSheetPurpose,
    ) {
        if let Some(home) = self.home(Some(&project)) {
            read(at, home, folder.clone(), move |state, read| {
                state.show_bot(at, purpose, Some(project), folder, read);
            });
        }
    }

    fn use_bot(&mut self, at: ScreenId, project: String, folder: String, read: Read) {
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
                    agent: None,
                    project: None,
                    folder,
                    read,
                    shown: 0,
                };
                self.begin_with(at, &project, &sheet);
                return;
            }
            Some(_) => BotSheetPurpose::AgreeAgain,
            None => BotSheetPurpose::Agree,
        };
        self.show_bot(at, purpose, Some(project), folder, read);
    }

    /// Returns the ID of the sheet.
    pub(super) fn show_bot(
        &mut self,
        at: ScreenId,
        purpose: BotSheetPurpose,
        project: Option<String>,
        folder: String,
        read: Read,
    ) -> Option<String> {
        let look = match &project {
            Some(project) => look_of(self.workspace.project(project)?, &folder),
            None => own_look(&self.workspace, &folder),
        };
        let agent = self.chosen_for(project.as_deref(), &folder).cloned();
        let id = new_id();
        self.screens.get_mut(at)?.bot_sheet = Some(Sheet {
            id: id.clone(),
            purpose,
            look,
            agent,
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

    fn begin_with(&mut self, at: ScreenId, project: &str, sheet: &Sheet) {
        let new = self.new_session(
            at,
            Some(project),
            Some(Worker::ProjectBot(sheet.copy())),
            None,
        );
        if let Some(id) = new {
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
                let words = || (tr!("bots-skills-failed-title"), error.to_string());
                self.tell_user(Some(at), words);
            }
        }
        self.save_workspace();
        self.follow_selection();
    }

    fn save_bot(
        &mut self,
        at: ScreenId,
        draft: String,
        project: Option<String>,
        of: Option<(String, String)>,
        content: Draft,
        chosen: Chosen,
    ) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        screen.bot_saved = None;
        let language = screen.language;
        let old = of.as_ref();
        let old = old.and_then(|(bot, _)| self.chosen_for(project.as_deref(), bot));
        let refused = i18n::within(language, || {
            self.refuses_for_bot(old, chosen.agent.as_ref())
        });
        if refused.is_some() {
            return self.told_of_bot(at, draft, refused);
        }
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
                            if let Some(project) = project {
                                let mark = of.map(|(_, mark)| mark);
                                let mark = mark.as_ref();
                                state.saved_project_bot(&project, mark, &saved, chosen);
                            } else {
                                let Chosen { look, agent } = chosen;
                                state.workspace.keep_bot(&saved.folder, look, agent);
                            }
                            state.save_workspace();
                            None
                        }
                        Err(problem) => Some(problem.text()),
                    };
                    state.told_of_bot(at, draft, problem);
                    state.read_bots();
                });
                refresh_soon();
            });
        });
    }

    fn told_of_bot(&mut self, at: ScreenId, draft: String, problem: Option<String>) {
        if let Some(screen) = self.screens.get_mut(at) {
            screen.bot_saved = Some(BotSaved {
                id: new_id(),
                draft,
                problem,
            });
        }
    }

    /// What the user chose for a bot to work with: of the project, or else one of their own.
    pub(super) fn chosen_for(&self, project: Option<&str>, folder: &str) -> Option<&BotAgent> {
        let bot = match project {
            Some(_) => BotRef::Project(folder.to_owned()),
            None => BotRef::Own(folder.to_owned()),
        };
        let project = project.unwrap_or_default();
        self.workspace.agent_of_bot(project, &bot)
    }

    /// What the user wrote needs no question. But the editor does not show every character that
    /// came with the file, nor the skills.
    fn saved_project_bot(
        &mut self,
        project: &str,
        old: Option<&String>,
        saved: &Saved,
        chosen: Chosen,
    ) {
        let Some(entry) = self.workspace.project_mut(project) else {
            return;
        };
        let known = entry.bots.entry(saved.folder.clone()).or_default();
        known.look = Some(chosen.look);
        known.agent = chosen.agent;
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
            Some(bot) => launch_as(agent, &bot),
            None => Ok(None),
        }
    }

    /// The memory of the session's bot, or of the one on an errand.
    fn memory_in(&self, session: &str, errand: Option<&str>) -> Option<Memory> {
        self.memory_of(&self.owner_in(session, errand)?)
    }

    fn owner_in(&self, session: &str, errand: Option<&str>) -> Option<Owner> {
        let entry = self.workspace.session(session)?;
        let (is_own, folder) = match errand {
            Some(errand) => match &self.errand(session, errand)?.helper.as_ref()?.bot {
                BotRef::Own(folder) => (true, folder),
                BotRef::Project(folder) => (false, folder),
            },
            None => match &entry.project_bot {
                Some(bot) => (false, &bot.id),
                None => (true, entry.bot.as_ref()?),
            },
        };
        Some(Owner {
            project: (!is_own).then(|| entry.project.clone()),
            folder: folder.clone(),
        })
    }

    fn memory_of(&self, owner: &Owner) -> Option<Memory> {
        let root = profile::bots();
        match &owner.project {
            Some(project) => {
                let project = self.workspace.project(project)?;
                Memory::of_project(&root, &project.path, &owner.folder)
            }
            None => Memory::of_own(&root, &owner.folder),
        }
    }

    /// As it was shown by the last host.
    pub(super) fn as_shown(&self, kept: KeptMemory) -> Option<Remembered> {
        let memory = self.memory_of(&kept.owner)?;
        let pages = kept.pages.into_iter().map(|page| Page {
            file: page.file,
            text: page.text,
        });
        Some(Remembered {
            id: kept.id,
            owner: kept.owner,
            bot: kept.bot,
            memory,
            pages: pages.collect(),
            problem: None,
        })
    }

    /// The bot of the session, as long as its card in the sidebar can be edited.
    pub(super) fn selected_bot(&self, session: &Session) -> Option<SelectedBot> {
        let (project, found) = match &session.project_bot {
            Some(bot) => {
                let project = self.workspace.project(&session.project)?;
                let mut found = self.bots.of(Some(project)).iter();
                let found = found.find(|found| found.folder == bot.id)?;
                (Some(project.id.clone()), found)
            }
            None => (None, self.bots.own(session.bot.as_deref()?)?),
        };
        found.bot.is_ok().then(|| SelectedBot {
            project,
            bot: found.folder.clone(),
        })
    }

    fn bot_in(&self, session: &str, errand: Option<&str>) -> Option<BotItem> {
        if let Some(errand) = errand {
            let helper = self.errand(session, errand)?.helper.as_ref()?;
            return Some(snapshot::helper(helper));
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

    fn show_memory(&self, at: ScreenId, project: Option<String>, folder: String) {
        let (found, look) = match &project {
            Some(id) => {
                let Some(project) = self.workspace.project(id) else {
                    return;
                };
                let found = self.bots.of(Some(project)).iter();
                (found, look_of(project, &folder))
            }
            None => (self.bots.own.iter(), own_look(&self.workspace, &folder)),
        };
        let mut found = found.filter(|found| found.folder == folder);
        let name = found
            .find_map(|found| Some(found.bot.as_ref().ok()?.name.as_str()))
            .unwrap_or(&folder);
        let bot = snapshot::bot(&folder, name, &look);
        let owner = Owner { project, folder };
        if let Some(memory) = self.memory_of(&owner) {
            show(at, owner, memory, bot);
        }
    }

    fn save_memory(&mut self, at: ScreenId, sheet: String, pages: Vec<MemoryPage>) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let Some(shown) = screen.memory.as_mut().filter(|shown| shown.id == sheet) else {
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
            screen.memory = None;
            return;
        }
        spawn(move || {
            let saved = memory.save(&edits);
            on_main(move || {
                with(|state| {
                    let Some(screen) = state.screens.get_mut(at) else {
                        return;
                    };
                    let shown = &mut screen.memory;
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
fn show(at: ScreenId, owner: Owner, memory: Memory, bot: BotItem) {
    spawn(move || {
        let pages = memory.pages();
        on_main(move || {
            match pages {
                Ok(pages) => {
                    with(|state| {
                        if let Some(screen) = state.screens.get_mut(at) {
                            screen.memory = Some(Remembered {
                                id: new_id(),
                                owner,
                                bot,
                                memory,
                                pages,
                                problem: None,
                            });
                        }
                    });
                }
                Err(problem) => {
                    let words = || (tr!("memory-read-failed-title"), problem.text());
                    with(|state| state.tell_user(Some(at), words));
                }
            }
            refresh_soon();
        });
    });
}

#[cfg(test)]
pub(super) mod testing {
    use super::*;

    /// The folder that has that of the user's own bots, which other tests may make meanwhile.
    pub(in super::super) fn beside_own() -> PathBuf {
        let bots = profile::bots();
        std::fs::create_dir_all(&bots).unwrap();
        real(bots).parent().unwrap().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::testing::with_sessions;
    use super::*;

    #[test]
    fn an_asked_bot_gets_a_mode_that_leaves_the_files_of_bots_alone() {
        use redshift_core::agent::AgentId;
        let mode = |id: &AgentId, mode, together| {
            stricter(redshift_agent::agent(id).unwrap(), mode, || together)
        };
        for (id, auto, accepts) in [
            (AgentId::Codex, Mode::Ask, Mode::Ask),
            (AgentId::Antigravity, Mode::AcceptEdits, Mode::AcceptEdits),
            (AgentId::ClaudeCode, Mode::Auto, Mode::AcceptEdits),
        ] {
            assert_eq!(mode(&id, Mode::Auto, true), auto, "{id:?}");
            assert_eq!(mode(&id, Mode::AcceptEdits, true), accepts, "{id:?}");
            assert_eq!(mode(&id, Mode::Ask, true), Mode::Ask);
            assert_eq!(mode(&id, Mode::Auto, false), Mode::Auto);
        }
    }

    #[test]
    fn the_editor_shows_the_folder_and_the_files_of_a_bot_in_one_line() {
        let file = |path: &str| (path.to_owned(), String::new());
        let sheet = |project: Option<&str>| Sheet {
            id: "s".into(),
            purpose: BotSheetPurpose::Edit,
            project: project.map(str::to_owned),
            folder: "a\n\u{202E}b".into(),
            look: look(),
            agent: None,
            read: Read {
                name: "a".into(),
                description: String::new(),
                soul: Soul {
                    name: None,
                    body: String::new(),
                },
                skills: Vec::new(),
                files: vec![file("SOUL.md"), file("skills/c\n\u{202E}d/SKILL.md")],
                mark: String::new(),
            },
            shown: 0,
        };
        let item = sheet(None).item();
        assert_eq!(item.path, "a⟨U+000A⟩⟨U+202E⟩b");
        assert_eq!(item.bot.id, "a\n\u{202E}b", "it is known by its folder");
        assert_eq!(
            item.files,
            ["SOUL.md", "skills/c⟨U+000A⟩⟨U+202E⟩d/SKILL.md"]
        );
        let path = format!("{FOLDER}/a⟨U+000A⟩⟨U+202E⟩b");
        assert_eq!(sheet(Some("p")).item().path, path);
    }

    #[test]
    fn the_menus_are_about_the_bot_as_its_card_is() {
        let (mut state, data) = with_sessions();
        let found = |folder: &str, bot| Found {
            folder: folder.into(),
            bot,
        };
        let head = || {
            Ok(bots::Head {
                name: "Checker".into(),
                description: String::new(),
            })
        };
        let bot = |state: &State| {
            let menus = state.menus(state.screens.get(ScreenId::WINDOW).unwrap());
            menus.selected.unwrap().bot
        };
        let is = |project: Option<&str>| {
            Some(SelectedBot {
                project: project.map(str::to_owned),
                bot: "b".into(),
            })
        };
        assert_eq!(bot(&state), None, "it has no bot");

        state.workspace.session_mut("a").unwrap().bot = Some("b".into());
        assert_eq!(bot(&state), None, "the bot is gone");
        state.bots.own = vec![found("b", head())];
        assert_eq!(bot(&state), is(None));
        state.bots.own = vec![found("b", Err(Problem::Link))];
        assert_eq!(bot(&state), None, "it cannot be read");

        let project = state.workspace.projects[0].id.clone();
        let session = state.workspace.session_mut("a").unwrap();
        session.bot = None;
        session.project_bot = Some(Bot {
            id: "b".into(),
            name: "Checker".into(),
            instructions: String::new(),
            symbol: look().symbol,
            skills: Vec::new(),
        });
        state.bots.own = vec![found("b", head())];
        assert_eq!(bot(&state), None, "only the user has such a one");
        let of_project = vec![found("b", head())];
        state.bots.found.insert(project.clone(), of_project);
        assert_eq!(bot(&state), is(Some(&project)));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_editor_of_a_bot_shows_a_hidden_sidebar() {
        let (mut state, data) = with_sessions();
        for is_shown in [true, false] {
            let screen = state.screens.get_mut(ScreenId::WINDOW).unwrap();
            screen.sidebar_shown = is_shown;
            state.perform_bot(
                ScreenId::WINDOW,
                Action::EditBot {
                    project: None,
                    bot: "nobody".into(),
                },
            );
            let sent = state.for_screens.drain(..);
            let shows = sent.filter(|(_, it)| *it == ToScreen::ShowSidebar).count();
            assert_eq!(shows, usize::from(!is_shown));
        }
        std::fs::remove_dir_all(data).unwrap();
    }

    struct Data(PathBuf);

    impl Data {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("redshift-first-{}", new_id())))
        }

        fn home(&self) -> Home {
            Home::Own(self.0.clone())
        }

        fn soul(&self, folder: &str) -> String {
            fs::read_to_string(self.0.join(folder).join("SOUL.md")).unwrap()
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn look() -> Look {
        Look {
            symbol: redshift_core::workspace::Symbol::Hammer,
        }
    }

    fn first() -> Vec<(Soul, Look)> {
        let bot = |name: &str, body: &str| {
            let soul = Soul {
                name: Some(name.into()),
                body: body.into(),
            };
            (soul, look())
        };
        vec![bot("Code review", "One"), bot("On call", "Two")]
    }

    fn check(data: &Data, workspace: &Workspace) {
        let folders = workspace.own_bots.iter().map(|bot| &*bot.folder);
        assert_eq!(folders.collect::<Vec<_>>(), ["Code-review", "On-call"]);
        assert!(workspace.own_bots.iter().all(|bot| bot.look == look()));
        assert_eq!(data.soul("Code-review"), "# Code review\n\nOne\n");
        assert_eq!(data.soul("On-call"), "# On call\n\nTwo\n");
    }

    #[test]
    fn the_first_bots_are_made() {
        let data = Data::new();
        let mut workspace = Workspace::default();
        assert!(has_first_only(&bots::read_all(&data.home()), &first()));
        make_first_bots(&mut workspace, &data.home(), first()).unwrap();
        check(&data, &workspace);
    }

    #[test]
    fn the_first_bots_are_finished_if_the_app_ended_meanwhile() {
        let data = Data::new();
        let mut one = first();
        one.truncate(1);
        make_first_bots(&mut Workspace::default(), &data.home(), one).unwrap();
        fs::create_dir(data.0.join("On-call")).unwrap();
        assert!(has_first_only(&bots::read_all(&data.home()), &first()));
        let mut workspace = Workspace::default();
        make_first_bots(&mut workspace, &data.home(), first()).unwrap();
        check(&data, &workspace);

        bots::make(&data.home(), "Mine", "# Mine\n").unwrap();
        assert!(!has_first_only(&bots::read_all(&data.home()), &first()));
    }

    #[test]
    fn a_first_bot_that_cannot_be_made_does_not_keep_the_others() {
        let data = Data::new();
        fs::create_dir_all(&data.0).unwrap();
        fs::write(data.0.join("Code-review"), "").unwrap();
        let mut workspace = Workspace::default();
        assert!(make_first_bots(&mut workspace, &data.home(), first()).is_err());
        assert_eq!(workspace.own_bots.len(), 1);
        assert_eq!(data.soul("On-call"), "# On call\n\nTwo\n");
    }
}
