// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Saving: the workspace in one file, and each session's conversation in its own.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::channel;

use redshift_os::files::{Opening as _, make_folders};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::{AgentId, Offers};
use crate::carry_over::layout::Before;
use crate::carry_over::schedules::carry_over;
use crate::detail::Detail;
use crate::draft::Drafts;
use crate::errand::{Given, Record, Talk};
use crate::icon::Owners;
use crate::id::is_valid_id;
use crate::launched::{Keeper, Launched, LaunchedGroup, Login};
use crate::machine::{Identity, Machine};
use crate::rewind::{Rewind, Stage};
use crate::saving::{Change, Failing, Heard, Line, Pending, Told, remove_folder};
use crate::schedule::Schedules;
use crate::settings::Settings;
use crate::sidebar::Layout;
use crate::timeline::Item;
use crate::workspace::Workspace;

/// Raised when older data can no longer be read as it is.
const VERSION: u32 = 1;
/// The same for the workspace.
pub(crate) const WORKSPACE_VERSION: u32 = 2;
/// The same for conversations.
pub(crate) const CONVERSATION_VERSION: u32 = 3;
/// The same for what is being written.
pub(crate) const DRAFT_VERSION: u32 = 2;
/// The same for schedules.
const SCHEDULES_VERSION: u32 = 2;

pub(crate) const WORKSPACE_FILE: &str = "workspace.json";
const AGENTS_FILE: &str = "agents.json";
const OPERATIONS_FILE: &str = "operations.json";
const SETTINGS_FILE: &str = "settings.json";
const OFFERS_FILE: &str = "offers.json";
const OWNERS_FILE: &str = "owners.json";
const SCHEDULES_FILE: &str = "schedules.json";
const REST_FILE: &str = "host.rest";
const KEEPER_FILE: &str = "host.keeper";
const MACHINES_FILE: &str = "machines.json";
const LAYOUT_FILE: &str = "window.json";
const IDENTITY_FILE: &str = "host.identity";
pub(crate) const SESSIONS_DIR: &str = "sessions";

/// The extension of the folder with the errands of a session.
pub(crate) const ERRANDS: &str = "errands";

/// The extension of the file with what is being written in a session.
pub(crate) const DRAFT: &str = "draft";

/// Bytes of a session's tool results after which no more are kept.
const MAX_DETAILS: u64 = 64_000_000;

/// Whose conversation something is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose<'a> {
    Session(&'a str),
    /// A bot on an errand for the agent of a session, or a worker with all its errands.
    Errand {
        session: &'a str,
        id: &'a str,
    },
}

/// A saved [`Record`].
#[derive(Serialize, Deserialize)]
struct SavedErrand<R, G, I, T> {
    request: R,
    given: G,
    items: I,
    #[serde(default = "Option::default", skip_serializing_if = "Option::is_none")]
    talk: Option<T>,
}

/// A line of the file with a session's tool results.
#[derive(Serialize, Deserialize)]
struct DetailLine<T> {
    id: String,
    detail: T,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Versioned<T> {
    pub(crate) version: u32,
    pub(crate) data: T,
}

/// A file that can be waited for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved<'a> {
    Workspace,
    Agents,
    Schedules,
    Settings,
    Items(&'a str),
    Errand { session: &'a str, id: &'a str },
    Drafts(&'a str),
    Rewind(&'a str),
}

/// What is saved. With [`Store::in_line`] what saves returns at once, and a thread does it; what is
/// read is what was saved last all the same.
#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
    line: Option<Arc<Line>>,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            line: None,
        }
    }

    /// The folder that has all.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `heard` hears when a file begins or ceases to be left unsaved, as it cannot be written. After
    /// it begins, nothing is saved until [`Store::go_on`].
    pub fn in_line(root: impl Into<PathBuf>, heard: Heard) -> io::Result<Self> {
        Ok(Self {
            root: root.into(),
            line: Some(Arc::new(Line::begin(heard)?)),
        })
    }

    /// Tells once `files` are as they were saved last, or that they cannot be.
    pub fn once_saved(&self, files: &[Saved<'_>], failing: Failing, told: Told) {
        let paths: io::Result<Vec<PathBuf>> =
            files.iter().map(|file| self.path_of(*file)).collect();
        match (paths, &self.line) {
            (Err(error), _) => told(Err(error)),
            (Ok(_), None) => told(Ok(())),
            (Ok(paths), Some(line)) => line.once_saved(&paths, failing, told),
        }
    }

    /// Waits until it is as it was saved last. Not for the main thread.
    pub fn wait_for(&self, file: Saved<'_>, failing: Failing) -> io::Result<()> {
        let (tell, told) = channel();
        let tell = move |result| drop(tell.send(result));
        self.once_saved(&[file], failing, Box::new(tell));
        told.recv().map_err(io::Error::other)?
    }

    /// Whether what saves is done when it returns.
    pub fn is_direct(&self) -> bool {
        self.line.is_none()
    }

    /// Whether it is left unsaved, as it cannot be written.
    pub fn is_unsaved(&self, file: Saved<'_>) -> bool {
        let path = self.path_of(file).ok();
        let both = self.line.as_ref().zip(path);
        both.is_some_and(|(line, path)| line.is_aside(&path))
    }

    /// Goes on after it was heard that something is left unsaved. The workspace that was saved last
    /// takes the place of those that still wait.
    pub fn go_on(&self) {
        if let Some(line) = &self.line {
            line.go_on(&self.root.join(WORKSPACE_FILE));
        }
    }

    /// Waits until all is saved. What saves later does so at once.
    pub fn end(&self) {
        if let Some(line) = &self.line {
            line.end();
        }
    }

    fn path_of(&self, file: Saved<'_>) -> io::Result<PathBuf> {
        Ok(match file {
            Saved::Workspace => self.root.join(WORKSPACE_FILE),
            Saved::Agents => self.root.join(AGENTS_FILE),
            Saved::Schedules => self.root.join(SCHEDULES_FILE),
            Saved::Settings => self.root.join(SETTINGS_FILE),
            Saved::Items(session) => self.session_file(session, "json")?,
            Saved::Errand { session, id } => self.file_of(Whose::Errand { session, id }, "json")?,
            Saved::Drafts(session) => self.session_file(session, DRAFT)?,
            Saved::Rewind(session) => self.session_file(session, "rewind")?,
        })
    }

    fn make(&self, change: Change) -> io::Result<()> {
        self.make_after(&[], change)
    }

    /// Not while one of `files` cannot be written: a crash would then lose what is in neither.
    fn make_after(&self, files: &[Saved<'_>], change: Change) -> io::Result<()> {
        match &self.line {
            Some(line) => {
                let files: io::Result<_> = files.iter().map(|file| self.path_of(*file)).collect();
                line.put(change, files?)
            }
            None => change.make_or_note(),
        }
    }

    fn remove(&self, path: PathBuf) -> io::Result<()> {
        self.make(removal(path))
    }

    fn write<T: Serialize>(&self, path: PathBuf, data: &T) -> io::Result<()> {
        self.write_as(VERSION, path, data)
    }

    fn write_as<T: Serialize>(&self, version: u32, path: PathBuf, data: &T) -> io::Result<()> {
        self.make(writing(version, path, data)?)
    }

    /// `None` when there is no such file, and an error inside when it is not what was saved.
    fn read_as<T: DeserializeOwned>(
        &self,
        version: u32,
        path: &Path,
    ) -> io::Result<Option<Result<T, String>>> {
        let pending = self.line.as_ref().and_then(|line| line.pending(path));
        let bytes = match pending {
            Some(Pending::Bytes(bytes)) => bytes.to_vec(),
            Some(Pending::Removed) => return Ok(None),
            None => match std::fs::read(path) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error),
            },
        };
        Ok(Some(match serde_json::from_slice::<Versioned<T>>(&bytes) {
            Ok(file) if file.version == version => Ok(file.data),
            Ok(file) => Err(format!("unknown version {}", file.version)),
            Err(error) => Err(error.to_string()),
        }))
    }

    fn read<T: DeserializeOwned>(&self, path: &Path) -> io::Result<Option<T>> {
        or_aside(path, self.read_as(VERSION, path)?)
    }

    /// A file with a conversation, or part of one.
    fn conversation(&self, path: &Path) -> io::Result<Option<Result<Value, String>>> {
        self.read_as(CONVERSATION_VERSION, path)
    }

    /// `None` when nothing was saved. A file that cannot be read is renamed, so that saving does
    /// not overwrite it.
    pub fn load_workspace(&self) -> io::Result<Option<Workspace>> {
        let path = self.root.join(WORKSPACE_FILE);
        or_aside(&path, self.read_as(WORKSPACE_VERSION, &path)?)
    }

    pub fn save_workspace(&self, workspace: &Workspace) -> io::Result<()> {
        let path = self.root.join(WORKSPACE_FILE);
        self.write_as(WORKSPACE_VERSION, path, workspace)
    }

    /// The agent processes that ran when this was last saved.
    pub fn load_agents(&self) -> io::Result<Option<Vec<Launched>>> {
        self.read(&self.root.join(AGENTS_FILE))
    }

    pub fn save_agents(&self, agents: &[Launched]) -> io::Result<()> {
        self.write(self.root.join(AGENTS_FILE), &agents)
    }

    /// The processes of operations that ran when this was last saved.
    pub fn load_operations(&self) -> io::Result<Option<Vec<LaunchedGroup>>> {
        self.read(&self.root.join(OPERATIONS_FILE))
    }

    pub fn save_operations(&self, groups: &[LaunchedGroup]) -> io::Result<()> {
        self.write(self.root.join(OPERATIONS_FILE), &groups)
    }

    /// The login in which the user stopped the host, unless it started again since.
    pub fn load_rest(&self) -> io::Result<Option<Login>> {
        self.read(&self.root.join(REST_FILE))
    }

    pub fn save_rest(&self, login: &Login) -> io::Result<()> {
        self.write(self.root.join(REST_FILE), login)
    }

    pub fn remove_rest(&self) -> io::Result<()> {
        self.remove(self.root.join(REST_FILE))
    }

    /// `None` if the user does not want one.
    pub fn load_keeper(&self) -> io::Result<Option<Keeper>> {
        self.read(&self.root.join(KEEPER_FILE))
    }

    pub fn save_keeper(&self, keeper: &Keeper) -> io::Result<()> {
        self.write(self.root.join(KEEPER_FILE), keeper)
    }

    pub fn remove_keeper(&self) -> io::Result<()> {
        self.remove(self.root.join(KEEPER_FILE))
    }

    pub fn load_identity(&self) -> io::Result<Option<Identity>> {
        self.read(&self.root.join(IDENTITY_FILE))
    }

    pub fn save_identity(&self, identity: &Identity) -> io::Result<()> {
        self.write(self.root.join(IDENTITY_FILE), identity)
    }

    pub fn load_machines(&self) -> io::Result<Vec<Machine>> {
        let machines = self.read(&self.root.join(MACHINES_FILE))?;
        Ok(machines.unwrap_or_default())
    }

    pub fn save_machines(&self, machines: &[Machine]) -> io::Result<()> {
        self.write(self.root.join(MACHINES_FILE), &machines)
    }

    /// How the user arranged the sidebar. Only the app writes it, and the host once
    /// ([`Self::carry_over_layout`]).
    pub fn load_layout(&self) -> io::Result<Layout> {
        let layout = self.read(&self.root.join(LAYOUT_FILE))?;
        Ok(layout.or_else(|| self.layout_before()).unwrap_or_default())
    }

    pub fn save_layout(&self, layout: &Layout) -> io::Result<()> {
        self.write(self.root.join(LAYOUT_FILE), layout)
    }

    fn layout_before(&self) -> Option<Layout> {
        // The app may read it before the host has carried it over from an older version.
        let bytes = std::fs::read(self.root.join(WORKSPACE_FILE)).ok()?;
        let before: Versioned<Before> = serde_json::from_slice(&bytes).ok()?;
        before.data.layout()
    }

    /// To be called before the workspace is saved, which is without it then.
    pub fn carry_over_layout(&self) -> io::Result<()> {
        if self.root.join(LAYOUT_FILE).try_exists()? {
            return Ok(());
        }
        let before = self.layout_before();
        before.map_or(Ok(()), |layout| self.save_layout(&layout))
    }

    pub fn load_settings(&self) -> io::Result<Option<Settings>> {
        self.read(&self.root.join(SETTINGS_FILE))
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        self.write(self.root.join(SETTINGS_FILE), settings)
    }

    /// What agents last told that can be chosen.
    pub fn load_offers(&self) -> io::Result<Option<HashMap<AgentId, Offers>>> {
        self.read(&self.root.join(OFFERS_FILE))
    }

    pub fn save_offers(&self, offers: &HashMap<AgentId, Offers>) -> io::Result<()> {
        self.write(self.root.join(OFFERS_FILE), offers)
    }

    /// The pictures of those who own repositories.
    pub fn load_owners(&self) -> io::Result<Option<Owners>> {
        self.read(&self.root.join(OWNERS_FILE))
    }

    pub fn save_owners(&self, owners: &Owners) -> io::Result<()> {
        self.write(self.root.join(OWNERS_FILE), owners)
    }

    /// `offset_at` is how far local time is ahead of UTC. A file of the first version stays beside
    /// the one that is made of it.
    pub fn load_schedules(&self, offset_at: impl Fn(i64) -> i64) -> io::Result<Option<Schedules>> {
        let path = self.root.join(SCHEDULES_FILE);
        let Some(Ok(mut old)) = self.read_as::<Value>(VERSION, &path)? else {
            return or_aside(&path, self.read_as(SCHEDULES_VERSION, &path)?);
        };
        carry_over(&mut old, offset_at);
        let read = serde_json::from_value(old).map_err(text);
        let read: Option<Schedules> = or_aside(&path, Some(read))?;
        if let Some(schedules) = &read {
            std::fs::copy(&path, path.with_extension("version-1.json"))?;
            self.save_schedules(schedules)?;
        }
        Ok(read)
    }

    pub fn save_schedules(&self, schedules: &Schedules) -> io::Result<()> {
        self.write_as(SCHEDULES_VERSION, self.root.join(SCHEDULES_FILE), schedules)
    }

    pub fn load_items(&self, session: &str) -> io::Result<Option<Vec<Item>>> {
        let path = self.session_file(session, "json")?;
        let read = self.conversation(&path)?;
        or_aside(
            &path,
            read.map(|data| serde_json::from_value(data?).map(items).map_err(text)),
        )
    }

    pub fn save_items(&self, session: &str, items: &[Item]) -> io::Result<()> {
        let path = self.session_file(session, "json")?;
        self.write_as(CONVERSATION_VERSION, path, &items)
    }

    /// What undoes that the session started over. A file that cannot be read stays, so that the
    /// next launch does not take it for none.
    pub fn load_rewind(&self, session: &str) -> io::Result<Option<Rewind>> {
        let path = self.session_file(session, "rewind")?;
        self.conversation(&path)?
            .map(|data| rewind_of(data?))
            .transpose()
            .map_err(|reason| io::Error::new(io::ErrorKind::InvalidData, reason))
    }

    /// Puts one that cannot be read where it is not found any more.
    pub fn set_rewind_aside(&self, session: &str) -> io::Result<()> {
        set_aside(&self.session_file(session, "rewind")?).map(drop)
    }

    pub fn save_rewind(&self, session: &str, rewind: &Rewind) -> io::Result<()> {
        let path = self.session_file(session, "rewind")?;
        let change = writing(CONVERSATION_VERSION, path, rewind)?;
        let after = [Saved::Items(session), Saved::Workspace];
        let is_done = rewind.stage == Stage::Done;
        self.make_after(if is_done { &after } else { &[] }, change)
    }

    pub fn remove_rewind(&self, session: &str) -> io::Result<()> {
        let removal = removal(self.session_file(session, "rewind")?);
        self.make_after(&[Saved::Items(session), Saved::Workspace], removal)
    }

    /// What is being written in the session.
    pub fn load_drafts(&self, session: &str) -> io::Result<Option<Drafts>> {
        let path = self.session_file(session, DRAFT)?;
        or_aside(&path, self.read_as(DRAFT_VERSION, &path)?)
    }

    /// What was sent goes from it only once it is in the conversation or the queue.
    pub fn save_drafts(&self, session: &str, drafts: &Drafts) -> io::Result<()> {
        let path = self.session_file(session, DRAFT)?;
        let change = if drafts.is_empty() {
            removal(path)
        } else {
            writing(DRAFT_VERSION, path, drafts)?
        };
        self.make_after(&[Saved::Items(session), Saved::Workspace], change)
    }

    /// Keeps what came of the tool call `id`.
    pub fn add_detail(&self, of: Whose<'_>, id: &str, detail: &Detail) -> io::Result<()> {
        let mut line = serde_json::to_vec(&DetailLine {
            id: id.to_owned(),
            detail,
        })?;
        line.push(b'\n');
        self.make(Change::Append {
            path: self.file_of(of, "details")?,
            line: line.into(),
            most: MAX_DETAILS,
        })
    }

    /// What came of the tool calls `ids`, as far as it was kept. Not for the main thread: it waits
    /// for what is still to be saved of them.
    pub fn load_details(
        &self,
        of: Whose<'_>,
        ids: &HashSet<String>,
    ) -> io::Result<HashMap<String, Detail>> {
        let path = self.file_of(of, "details")?;
        if let Some(line) = &self.line {
            line.wait_for(&path);
        }
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
            Err(error) => return Err(error),
        };
        let mut found = HashMap::new();
        for line in io::BufReader::new(file).split(b'\n') {
            // A line that was cut off by a crash is passed over.
            let line = line?;
            if let Ok(DetailLine { id, .. }) =
                serde_json::from_slice::<DetailLine<IgnoredAny>>(&line)
                && ids.contains(&id)
                && let Ok(DetailLine { detail, .. }) = serde_json::from_slice(&line)
            {
                found.insert(id, detail);
            }
        }
        Ok(found)
    }

    /// Where the agent's error output goes; its folder exists afterwards.
    pub fn log_file(&self, of: Whose<'_>) -> io::Result<PathBuf> {
        self.made_for(of, "log")
    }

    pub fn save_errand(&self, session: &str, id: &str, record: &Record) -> io::Result<()> {
        let path = self.file_of(Whose::Errand { session, id }, "json")?;
        let saved = SavedErrand {
            request: &record.request,
            given: &record.given,
            items: &record.items,
            talk: record.talk.as_ref(),
        };
        self.write_as(CONVERSATION_VERSION, path, &saved)
    }

    pub fn load_errand(&self, session: &str, id: &str) -> io::Result<Option<Record>> {
        let path = self.file_of(Whose::Errand { session, id }, "json")?;
        let read = self.conversation(&path)?.map(|data| record_of(data?));
        or_aside(&path, read)
    }

    /// Removes the errands that no conversation has any more.
    pub fn keep_errands(&self, session: &str, used: &HashSet<&str>) -> io::Result<()> {
        let change = Change::KeepIds {
            folder: self.session_file(session, ERRANDS)?,
            used: used.iter().map(|id| (*id).to_owned()).collect(),
        };
        self.make_after(&[Saved::Items(session), Saved::Rewind(session)], change)
    }

    pub fn remove_session(&self, session: &str) -> io::Result<()> {
        let all = |extensions: &[&str]| -> io::Result<Vec<PathBuf>> {
            let paths = extensions.iter();
            paths
                .map(|extension| self.session_file(session, extension))
                .collect()
        };
        let change = Change::Remove {
            files: all(&["json", "log", "details", "rewind", DRAFT])?,
            folders: all(&["files", "bot", ERRANDS])?,
        };
        self.make_after(&[Saved::Workspace], change)
    }

    /// Where the copy of the project's bot that works in it is. It may not exist.
    pub fn bot_folder(&self, of: Whose<'_>) -> io::Result<PathBuf> {
        self.file_of(of, "bot")
    }

    /// Replaces that copy; the paths are relative to it. The files cannot be written afterwards.
    pub fn save_bot_files(&self, of: Whose<'_>, files: &[(String, String)]) -> io::Result<()> {
        let folder = self.bot_folder(of)?;
        remove_folder(&folder)?;
        for (path, text) in files {
            let path = folder.join(path);
            if let Some(parent) = path.parent() {
                make_folders(parent)?;
            }
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .read_only_later()
                .open(path)?
                .write_all(text.as_bytes())?;
        }
        Ok(())
    }

    /// The folder for the images of a session's messages; it exists afterwards.
    pub fn files_folder(&self, session: &str) -> io::Result<PathBuf> {
        let folder = self.session_file(session, "files")?;
        make_folders(&self.root.join(SESSIONS_DIR))?;
        make_folders(&folder)?;
        Ok(folder)
    }

    /// Removes the images of messages that were never sent.
    pub fn keep_files(&self, session: &str, used: &HashSet<PathBuf>) -> io::Result<()> {
        let change = Change::KeepFiles {
            folder: self.session_file(session, "files")?,
            used: used.clone(),
        };
        let after = [
            Saved::Workspace,
            Saved::Items(session),
            Saved::Rewind(session),
            Saved::Drafts(session),
        ];
        self.make_after(&after, change)
    }

    fn file_of(&self, of: Whose<'_>, extension: &str) -> io::Result<PathBuf> {
        match of {
            Whose::Session(session) => self.session_file(session, extension),
            Whose::Errand { session, id } if is_valid_id(id) => Ok(self
                .session_file(session, ERRANDS)?
                .join(format!("{id}.{extension}"))),
            Whose::Errand { .. } => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not an errand's ID",
            )),
        }
    }

    /// The same, in a folder that exists.
    fn made_for(&self, of: Whose<'_>, extension: &str) -> io::Result<PathBuf> {
        let path = self.file_of(of, extension)?;
        if let Some(folder) = path.parent() {
            make_folders(folder)?;
        }
        Ok(path)
    }

    fn session_file(&self, session: &str, extension: &str) -> io::Result<PathBuf> {
        if !is_valid_id(session) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a session ID",
            ));
        }
        Ok(self
            .root
            .join(SESSIONS_DIR)
            .join(format!("{session}.{extension}")))
    }
}

fn removal(path: PathBuf) -> Change {
    Change::Remove {
        files: vec![path],
        folders: Vec::new(),
    }
}

fn writing<T: Serialize>(version: u32, path: PathBuf, data: &T) -> io::Result<Change> {
    let bytes = serde_json::to_vec(&Versioned { version, data })?.into();
    Ok(Change::Write { path, bytes })
}

pub(crate) fn rewind_of(mut saved: Value) -> Result<Rewind, String> {
    let read = serde_json::from_value(saved["items"].take()).map_err(text)?;
    saved["items"] = serde_json::to_value(items(read)).map_err(text)?;
    serde_json::from_value(saved).map_err(text)
}

pub(crate) fn record_of(saved: Value) -> Result<Record, String> {
    let saved: SavedErrand<String, Given, Vec<Value>, Talk> =
        serde_json::from_value(saved).map_err(text)?;
    Ok(Record {
        request: saved.request,
        given: saved.given,
        items: items(saved.items),
        talk: saved.talk,
    })
}

/// Each by itself, so that one that cannot be read does not take the others with it.
fn items(saved: Vec<Value>) -> Vec<Item> {
    let read = |item: Value| {
        Item::deserialize(&item).unwrap_or_else(|_| Item::Unreadable {
            json: item.to_string(),
        })
    };
    saved.into_iter().map(read).collect()
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let aside = path.with_extension(format!("unreadable-{}", crate::id::new_id()));
    std::fs::rename(path, &aside)?;
    Ok(aside)
}

fn or_aside<T>(path: &Path, parsed: Option<Result<T, String>>) -> io::Result<Option<T>> {
    match parsed.transpose() {
        Ok(data) => Ok(data),
        Err(reason) => {
            let aside = set_aside(path)?;
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{reason}; kept as {}", aside.display()),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentId;
    use crate::delegation::Delegation;
    use crate::detail::Excerpt;
    use crate::id::new_id;
    use crate::rewind::{Halfway, Talk};
    use crate::schedule::BotRef;
    use crate::settings::{Choice, Notifications};
    use crate::sidebar::{Heading, Tab};
    use crate::timeline::Reason;
    use crate::workspace::{BotAgent, Mode, Symbol};

    fn store() -> Store {
        Store::new(std::env::temp_dir().join(format!("redshift-store-{}", new_id())))
    }

    #[test]
    fn other_machines_are_kept_where_only_the_user_can_read_them() {
        use std::os::unix::fs::PermissionsExt as _;
        let store = store();
        assert_eq!(store.load_machines().unwrap(), []);
        let mut machines = vec![Machine::new("me@mac.example"), Machine::new("mini")];
        assert_eq!(machines[0].name, "mac.example");
        machines[0].key_name = Some("[mac.example]:2222".into());
        machines[0].host = Some("h".into());
        store.save_machines(&machines).unwrap();
        assert_eq!(store.load_machines().unwrap(), machines);
        let about = std::fs::metadata(store.root.join(MACHINES_FILE)).unwrap();
        assert_eq!(about.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn schedules_of_the_first_version_are_carried_over_once() {
        let store = store();
        let path = store.root.join(SCHEDULES_FILE);
        let old = r#"{"version":1,"data":{"zone":"UTC","all":[{"id":"s",
            "bot":{"type":"own","folder":"review"},"project":"p","instruction":"Look",
            "trigger":{"type":"hourly","minute":15},"agent":"claude-code","model":null,
            "effort":null,"mode":"auto","on":true,"checkedThrough":0,"owed":false,
            "failures":0,"told":false,"runs":[]}]}}"#;
        std::fs::create_dir_all(&store.root).unwrap();
        std::fs::write(&path, old).unwrap();
        let load = || store.load_schedules(|_| 0).unwrap().unwrap();
        let read = load();
        assert_eq!(read.all[0].next(0, |_| 0), Some(15 * 60));
        let beside = path.with_extension("version-1.json");
        assert_eq!(std::fs::read_to_string(&beside).unwrap(), old);
        std::fs::remove_file(&beside).unwrap();
        assert_eq!(load(), read);
        assert!(!beside.exists(), "it is of the second by now");
        std::fs::write(&path, r#"{"version":1,"data":{"all":[1]}}"#).unwrap();
        assert!(store.load_schedules(|_| 0).is_err());
        assert!(!path.exists(), "it is set aside");
    }

    #[test]
    fn what_was_saved_is_read() {
        let store = store();
        assert_eq!(store.load_workspace().unwrap(), None);
        let mut workspace = Workspace::default();
        workspace.add_project(Path::new("/tmp/shop"));
        store.save_workspace(&workspace).unwrap();
        assert_eq!(store.load_workspace().unwrap(), Some(workspace));

        let items = [Item::user("hi")];
        store.save_items("a", &items).unwrap();
        let rewind = Rewind {
            stage: Stage::Begun,
            at: 0,
            items: items.to_vec(),
            talk: Talk {
                conversation: Some("c".into()),
                started: true,
                cut: None,
                last: Some("m".into()),
                lost: None,
            },
            moment: None,
            files: false,
            kept: None,
        };
        store.save_rewind("a", &rewind).unwrap();
        assert_eq!(store.load_rewind("a").unwrap(), Some(rewind));
        assert_eq!(store.load_items("a").unwrap().as_deref(), Some(&items[..]));
        assert_eq!(store.load_drafts("a").unwrap(), None);
        let mut drafts = Drafts::default();
        drafts.took("s");
        store.save_drafts("a", &drafts).unwrap();
        assert_eq!(store.load_drafts("a").unwrap(), Some(drafts.clone()));
        store.save_drafts("a", &Drafts::default()).unwrap();
        assert_eq!(store.load_drafts("a").unwrap(), None);
        store.save_drafts("a", &drafts).unwrap();
        store.remove_session("a").unwrap();
        store.remove_session("a").unwrap();
        assert_eq!(store.load_drafts("a").unwrap(), None);
        assert_eq!(store.load_items("a").unwrap(), None);
        assert_eq!(store.load_rewind("a").unwrap(), None);
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn what_waits_in_line_is_read_as_saved() {
        let root = store().root;
        let line = Store::in_line(&root, Box::new(|_| {})).unwrap();
        let items = [Item::user("hi")];
        for number in 0..20 {
            line.save_items(&format!("s{number}"), &items).unwrap();
        }
        assert_eq!(line.load_items("s19").unwrap().as_deref(), Some(&items[..]));
        line.save_items("a", &items).unwrap();
        line.remove_session("a").unwrap();
        assert_eq!(line.load_items("a").unwrap(), None);
        let saved = line.wait_for(Saved::Items("s19"), Failing::Tell);
        saved.unwrap();
        let direct = Store::new(&root);
        assert!(direct.load_items("s19").unwrap().is_some());
        line.end();
        assert_eq!(direct.load_items("a").unwrap(), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_unreadable_undo_is_never_taken_for_none() {
        let store = store();
        std::fs::create_dir_all(store.root.join(SESSIONS_DIR)).unwrap();
        assert_eq!(Halfway::found(&store.load_rewind("a")), None);
        let path = store.root.join(SESSIONS_DIR).join("a.rewind");
        let first = r#"{"version":1,"data":{"stage":"done","at":0,"items":[],"moment":null,
            "talk":{"conversation":"c","started":true},"files":false,"kept":null}}"#;
        for text in ["", "{", r#"{"version":9,"data":{}}"#, first] {
            std::fs::write(&path, text).unwrap();
            for _ in 0..2 {
                let found = Halfway::found(&store.load_rewind("a"));
                assert_eq!(found, Some(Halfway::Unreadable), "{text}");
            }
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        store.set_rewind_aside("a").unwrap();
        assert_eq!(Halfway::found(&store.load_rewind("a")), None);
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn unreadable_files_are_kept() {
        let store = store();
        std::fs::create_dir_all(&store.root).unwrap();
        std::fs::write(store.root.join(WORKSPACE_FILE), "{").unwrap();
        assert!(store.load_workspace().is_err(), "reports the bad file");
        assert_eq!(store.load_workspace().unwrap(), None);
        assert_eq!(
            std::fs::read_dir(&store.root).unwrap().count(),
            1,
            "the bad file is still there under another name"
        );
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn operations_that_were_saved_before_shells_were_are_read() {
        let store = store();
        std::fs::create_dir_all(&store.root).unwrap();
        let path = store.root.join(OPERATIONS_FILE);
        let process = r#"{"pid":7,"started":1000,"program":"/bin/zsh"}"#;
        let saved = format!(
            r#"{{"version":1,"data":[{{"session":"s","name":"Dev","app":{process},"group":7,
                "members":[{process}]}}]}}"#
        );
        std::fs::write(&path, saved).unwrap();
        let mut groups = store.load_operations().unwrap().unwrap();
        assert_eq!((groups[0].group, groups[0].in_terminal), (7, false));
        groups[0].in_terminal = true;
        store.save_operations(&groups).unwrap();
        assert_eq!(store.load_operations().unwrap(), Some(groups));
        std::fs::write(&path, "{").unwrap();
        assert!(store.load_operations().is_err(), "nothing is known then");
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    const SAVED: &str = r#"{"version":2,"data":{
        "projects":[{"id":"p","name":"shop","path":"/tmp/shop","expanded":true,"setup":"",
            "archive_expanded":false}],
        "sessions":[{"id":"s","project":"p","title":"Work","bot":null,"model":"haiku","effort":null,
            "mode":"acceptEdits","place":{"type":"folder"},
            "agent":"claudeCode","conversation":"c","started":true,
            "last":"m","updated_at":1,"unseen":null,"cut_off":false,"archived":false,
            "returned":false,"comments":[]}],
        "own_bots":[],"selected":"s"}}"#;

    #[test]
    fn which_lists_were_open_goes_from_the_workspace_to_the_app() {
        let store = store();
        std::fs::create_dir_all(&store.root).unwrap();
        let save = |saved: &str| std::fs::write(store.root.join(WORKSPACE_FILE), saved).unwrap();
        let of_first = r#""expanded":true,"setup":"",
            "archive_expanded":false}"#;
        let more = r#""expanded":false,"setup":"","archive_expanded":true,"inactive_expanded":true},
            {"id":"q","name":"new","path":"/tmp/new","expanded":true,"setup":"","archive_expanded":false}"#;
        let saved = SAVED.replace(of_first, more).replace(
            r#""own_bots":[]"#,
            r#""own_bots":[],"sidebar":{"tab":"projects","closed":["done","archived"]}"#,
        );
        save(&saved.replace(r#""version":2"#, r#""version":1"#));
        let expected: Layout = serde_json::from_str(
            r#"{"tab":"projects","closed":["done","archived"],"projects":[
                {"project":"p","isOpen":false,"showsInactive":true,"showsArchived":true}]}"#,
        )
        .unwrap();
        assert_eq!(store.load_layout().unwrap(), expected, "the app is first");
        save(&saved);
        assert_eq!(store.load_layout().unwrap(), expected);

        let workspace = store.load_workspace().unwrap().unwrap();
        store.carry_over_layout().unwrap();
        store.save_workspace(&workspace).unwrap();
        assert_eq!(store.load_layout().unwrap(), expected, "the host is first");

        let mut changed = expected;
        changed.tab = Tab::Inbox;
        store.save_layout(&changed).unwrap();
        save(&saved);
        store.carry_over_layout().unwrap();
        assert_eq!(store.load_layout().unwrap(), changed, "only once");
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn a_workspace_from_before_the_tabs_keeps_what_was_open() {
        let store = store();
        assert_eq!(store.load_layout().unwrap(), Layout::default());
        store.carry_over_layout().unwrap();
        assert!(!store.root.join(LAYOUT_FILE).exists(), "nothing to keep");
        std::fs::create_dir_all(&store.root).unwrap();
        let saved = SAVED.replace(r#""expanded":true"#, r#""expanded":false"#);
        std::fs::write(store.root.join(WORKSPACE_FILE), saved).unwrap();
        store.carry_over_layout().unwrap();
        let layout = store.load_layout().unwrap();
        assert!(!layout.fold(None, "p").is_open);
        assert!(!layout.is_open(Heading::Inactive));
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn what_a_bot_works_with_is_kept_also_if_the_agent_is_not_known() {
        let store = store();
        std::fs::create_dir_all(&store.root).unwrap();
        let json = SAVED
            .replace(
                r#""own_bots":[]"#,
                r#""own_bots":[{"folder":"old","look":{"symbol":"glasses"}},
                    {"folder":"new","look":{"symbol":"glasses"},"agent":{"agent":"later","model":"m"}}]"#,
            )
            .replace(
                r#""setup":"","#,
                r#""setup":"","bots":{"old":{"agreed":"m","look":null},
                    "new":{"agreed":"m","look":null,"agent":{"agent":"codex"}}},"#,
            );
        std::fs::write(store.root.join(WORKSPACE_FILE), json).unwrap();
        let workspace = store.load_workspace().unwrap().unwrap();
        let agents = |workspace: &Workspace| {
            let own = |folder: &str| BotRef::Own(folder.into());
            let theirs = |folder: &str| BotRef::Project(folder.into());
            [own("old"), own("new"), theirs("old"), theirs("new")]
                .map(|bot| workspace.agent_of_bot("p", &bot).cloned())
        };
        let chosen = |agent, model: Option<&str>| {
            let model = model.map(str::to_owned);
            Some(BotAgent { agent, model })
        };
        let later = AgentId::Unknown("later".into());
        let expected = [
            None,
            chosen(later, Some("m")),
            None,
            chosen(AgentId::Codex, None),
        ];
        assert_eq!(agents(&workspace), expected);
        store.save_workspace(&workspace).unwrap();
        let again = store.load_workspace().unwrap().unwrap();
        assert_eq!(agents(&again), expected);
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn bots_that_were_saved_with_a_color_are_read() {
        let store = store();
        std::fs::create_dir_all(&store.root).unwrap();
        let json = SAVED
            .replace(
                r#""own_bots":[]"#,
                r#""own_bots":[{"folder":"review","look":{"symbol":"glasses","tint":"green"}}]"#,
            )
            .replace(
                r#""setup":"","#,
                r#""setup":"","bots":{"lint":{"agreed":"m","look":{"symbol":"hammer","tint":"purple"}}},"#,
            )
            .replace(
                r#""bot":null"#,
                r#""bot":null,"project_bot":{"id":"lint","name":"Lint","instructions":"Look.","symbol":"hammer","tint":"orange"}"#,
            );
        std::fs::write(store.root.join(WORKSPACE_FILE), json).unwrap();
        let workspace = store.load_workspace().unwrap().unwrap();
        assert_eq!(workspace.own_bots[0].look.symbol, Symbol::Glasses);
        let known = &workspace.projects[0].bots["lint"];
        assert_eq!(known.agreed.as_deref(), Some("m"));
        assert_eq!(known.look.as_ref().unwrap().symbol, Symbol::Hammer);
        let bot = workspace.sessions[0].project_bot.as_ref().unwrap();
        assert_eq!((&*bot.name, bot.symbol), ("Lint", Symbol::Hammer));
        store.save_workspace(&workspace).unwrap();
        assert_eq!(store.load_workspace().unwrap(), Some(workspace));
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn a_conversation_without_an_id_is_saved_without_one() {
        let store = store();
        std::fs::create_dir_all(store.root.join(SESSIONS_DIR)).unwrap();
        let file = store.root.join(WORKSPACE_FILE);
        let json = SAVED.replace(
            r#""agent":"claudeCode","conversation":"c","started":true"#,
            r#""agent":"antigravity","conversation":null,"started":false"#,
        );
        std::fs::write(&file, json).unwrap();
        let workspace = store.load_workspace().unwrap().unwrap();
        assert_eq!(workspace.sessions[0].conversation, None);
        store.save_workspace(&workspace).unwrap();
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.contains(r#""conversation":null"#), "{saved}");
        assert_eq!(store.load_workspace().unwrap(), Some(workspace));

        let undo = r#"{"version":3,"data":{"stage":"done","at":0,"items":[],"moment":null,
            "talk":{"conversation":null,"started":false},"files":false,"kept":null}}"#;
        let path = store.root.join(SESSIONS_DIR).join("s.rewind");
        std::fs::write(&path, undo).unwrap();
        let rewind = store.load_rewind("s").unwrap().unwrap();
        assert_eq!(rewind.talk.conversation, None);
        store.save_rewind("s", &rewind).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains(r#""conversation":null"#), "{saved}");
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn settings_and_offers_are_read_as_saved() {
        let store = store();
        assert_eq!(store.load_settings().unwrap(), None);
        let settings = Settings {
            agent: Some(AgentId::Antigravity),
            mode: Some(Mode::Ask),
            choices: HashMap::from([(
                AgentId::ClaudeCode,
                Choice {
                    model: Some("m".to_owned()),
                    effort: Some("low".to_owned()),
                },
            )]),
            auto_push: true,
            auto_resume: true,
            keep_worktrees: true,
            keeps_awake: false,
            option_is_meta: true,
            delegation: Delegation::Always,
            worker_models: HashMap::from([(AgentId::ClaudeCode, "m".to_owned())]),
            notifications: Notifications {
                answers: false,
                sound: false,
                ..Notifications::default()
            },
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings().unwrap(), Some(settings));
        let mut offers = Offers::default();
        offers.set_efforts(None, Vec::new());
        offers.set_efforts(Some("m"), Vec::new());
        let offers = HashMap::from([(AgentId::Antigravity, offers)]);
        store.save_offers(&offers).unwrap();
        assert_eq!(store.load_offers().unwrap(), Some(offers));
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn a_session_of_an_unknown_agent_is_kept_as_it_is() {
        let store = store();
        std::fs::create_dir_all(&store.root).unwrap();
        let file = store.root.join(WORKSPACE_FILE);
        let named = r#""agent":"Later One","conversation":null,"started":false"#;
        let json = SAVED.replace(
            r#""agent":"claudeCode","conversation":"c","started":true"#,
            named,
        );
        std::fs::write(&file, &json).unwrap();
        let mut workspace = store.load_workspace().unwrap().unwrap();
        let kept = workspace.sessions[0].clone();
        assert_eq!(kept.agent, AgentId::Unknown("Later One".into()));
        workspace.sessions[0].title.clear();
        let new = workspace.begin("p", None, crate::workspace::Place::Folder, 2);
        assert_ne!(new.as_deref(), Some("s"), "it is not begun with another");
        assert_eq!(workspace.sessions[0].agent, AgentId::ClaudeCode);
        assert_eq!(workspace.sessions[0].model, None, "a model of the other");
        store.save_workspace(&workspace).unwrap();
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("\"Later One\"")
        );
        let mut read = store.load_workspace().unwrap().unwrap().sessions.remove(1);
        read.title.clone_from(&kept.title);
        assert_eq!(read, kept);
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    /// All kinds of items, and one that is not known.
    const ITEMS: &str = r#"[
        {"type":"user","text":"Look at @a.txt","attachments":[{"name":"b.png","path":"/f/b.png","isImage":true}],
         "point":{"origin":"start","moment":{"head":"h","branch":"main","index":"i","tree":"t","rules":"r"}}},
        {"type":"assistant","text":"I see."},
        {"type":"tool","id":"t1","kind":"command","name":"Bash","detail":"ls","status":"running"},
        {"type":"notice","notice":"remembered","note":"figs","file":"fruit.md"},
        {"type":"notice","notice":"notRemembered","note":"x","reason":"full"},
        {"type":"turnEnd","seconds":3,"changes":{"before":"a","after":"b","files":1,"added":2,"removed":0}},
        {"type":"app","text":"CI failed","reason":"watch"},
        {"type":"notice","notice":"failed","text":"limit","at_limit":true},
        {"type":"turnEnd","seconds":1},
        {"type":"app","text":"Go on","reason":"limit"},
        {"type":"notice","notice":"redone"},
        {"type":"app","text":"Every day","reason":"schedule"},
        {"type":"hologram","text":"?"},
        {"type":"user","text":"thanks","point":{"origin":{"after":{"conversation":"c","at":"m"}}}},
        {"type":"notice","notice":"notAsked","why":"otherBranch"},
        {"type":"notice","notice":"noWorkers","why":{"tooOld":{"needed":"1.2"}}},
        {"type":"notice","notice":"noWorkers","why":"noHook"}
    ]"#;

    fn put(store: &Store, name: &str, text: &str) -> PathBuf {
        let folder = store.root.join(SESSIONS_DIR);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(name), text).unwrap();
        folder.join(name)
    }

    fn assert_items(items: &[Item]) {
        let app = |text: &str, reason| Item::App {
            text: text.into(),
            reason,
        };
        assert_eq!(items.len(), 17, "each keeps its position");
        assert_eq!(items[6], app("CI failed", Reason::Watch));
        assert_eq!(items[9], app("Go on", Reason::Limit));
        assert_eq!(items[11], app("Every day", Reason::Schedule));
        let odd = matches!(&items[12], Item::Unreadable { json } if json.contains("hologram"));
        assert!(odd, "{:?}", items[12]);
        let others = items.iter().enumerate().filter(|(at, _)| *at != 12);
        for (at, item) in others {
            assert!(!matches!(item, Item::Unreadable { .. }), "{at}");
        }
    }

    #[test]
    fn an_item_that_is_not_known_leaves_the_others_as_they_are() {
        let store = store();
        put(
            &store,
            "a.json",
            &format!(r#"{{"version":3,"data":{ITEMS}}}"#),
        );
        let items = store.load_items("a").unwrap().unwrap();
        assert_items(&items);
        store.save_items("a", &items).unwrap();
        assert_eq!(store.load_items("a").unwrap(), Some(items));

        let undo = format!(
            r#"{{"version":3,"data":{{"stage":"done","at":4,"items":{ITEMS},
                "talk":{{"conversation":"c","started":true}},"moment":null,"files":false,"kept":null}}}}"#
        );
        put(&store, "a.rewind", &undo);
        let rewind = store.load_rewind("a").unwrap().unwrap();
        assert_items(&rewind.items);
        assert_eq!((rewind.at, rewind.stage), (4, Stage::Done));
        store.save_rewind("a", &rewind).unwrap();
        assert_eq!(store.load_rewind("a").unwrap(), Some(rewind));
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn a_conversation_that_was_cut_off_or_is_of_another_version_is_set_aside() {
        let cut = r#"{"version":3,"data":[{"type":"user","te"#;
        let first = r#"{"version":1,"data":[{"type":"user","text":"hi"},{"type":"watch","text":"CI failed"}]}"#;
        for text in [cut, first, r#"{"version":4,"data":[]}"#] {
            let store = store();
            let path = put(&store, "a.json", text);
            assert!(store.load_items("a").is_err(), "{text}");
            assert_eq!(store.load_items("a").unwrap(), None);
            let items = [Item::user("new")];
            store.save_items("a", &items).unwrap();
            assert_eq!(store.load_items("a").unwrap().as_deref(), Some(&items[..]));
            let files = std::fs::read_dir(path.parent().unwrap()).unwrap();
            let kept = files.map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap());
            assert!(kept.collect::<Vec<_>>().contains(&text.to_owned()));
            std::fs::remove_dir_all(&store.root).unwrap();
        }
    }

    #[test]
    fn an_errand_of_another_version_is_set_aside() {
        let store = store();
        let errand = Whose::Errand {
            session: "s",
            id: "a",
        };
        let path = store.made_for(errand, "json").unwrap();
        let first = r#"{"version":1,"data":{"request":"look","given":{},"items":[]}}"#;
        std::fs::write(&path, first).unwrap();
        let error = store.load_errand("s", "a").unwrap_err().to_string();
        assert!(error.starts_with("unknown version 1;"), "{error}");
        store.save_errand("s", "a", &Record::default()).unwrap();
        let files = std::fs::read_dir(path.parent().unwrap()).unwrap();
        let kept = files.map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap());
        assert!(kept.collect::<Vec<_>>().contains(&first.to_owned()));
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn an_errand_from_before_there_were_workers_is_read() {
        let store = store();
        let of = Whose::Errand {
            session: "s",
            id: "a",
        };
        let path = store.made_for(of, "json").unwrap();
        let saved = r#"{"version":3,"data":{"request":"look","given":{"scope":{"type":"unknown"},"files":[]},"items":[{"type":"assistant","text":"fine"}]}}"#;
        std::fs::write(&path, saved).unwrap();
        let record = store.load_errand("s", "a").unwrap().unwrap();
        assert_eq!((&*record.request, record.items.len()), ("look", 1));
        assert_eq!(record.talk, None);
        store.save_errand("s", "a", &record).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn details_are_read_by_call() {
        let store = store();
        let detail = |text: &str| Detail::Text(Excerpt::of(text));
        let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
        assert!(
            store
                .load_details(Whose::Session("s"), &ids(&["a"]))
                .unwrap()
                .is_empty()
        );
        store
            .add_detail(Whose::Session("s"), "a", &detail("one"))
            .unwrap();
        store
            .add_detail(Whose::Session("s"), "b", &detail("two"))
            .unwrap();
        let path = store.session_file("s", "details").unwrap();
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"id\":\"c\",\"det\n");
        std::fs::write(&path, text).unwrap();
        store
            .add_detail(Whose::Session("s"), "d", &detail("three"))
            .unwrap();
        let found = store
            .load_details(Whose::Session("s"), &ids(&["b", "c", "d"]))
            .unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found["b"], detail("two"));
        store.remove_session("s").unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn a_session_has_its_own_copy_of_a_bot() {
        let store = store();
        let file = |path: &str| (path.to_owned(), "x".to_owned());
        let copy = |path: &str| store.bot_folder(Whose::Session("s")).unwrap().join(path);
        store
            .save_bot_files(
                Whose::Session("s"),
                &[file("SOUL.md"), file("skills/a/SKILL.md")],
            )
            .unwrap();
        assert!(copy("skills/a/SKILL.md").exists());
        assert!(std::fs::write(copy("SOUL.md"), "y").is_err());
        store
            .save_bot_files(Whose::Session("s"), &[file("SOUL.md")])
            .unwrap();
        assert!(copy("SOUL.md").exists() && !copy("skills").exists());
        store.remove_session("s").unwrap();
        assert!(!copy("").exists());
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn session_ids_cannot_leave_the_folder() {
        assert!(store().save_items("../x", &[]).is_err(), "not an ID");
    }

    #[test]
    fn errands_are_kept_as_long_as_a_conversation_has_them() {
        let store = store();
        let record = Record {
            request: "look".into(),
            items: vec![Item::user("a")],
            ..Record::default()
        };
        let detail = Detail::Text(Excerpt::of("one"));
        for id in ["a", "b"] {
            store.save_errand("s", id, &record).unwrap();
            let talk = Whose::Errand { session: "s", id };
            store.add_detail(talk, "t", &detail).unwrap();
            store
                .save_bot_files(talk, &[("x.md".into(), "x".into())])
                .unwrap();
        }
        assert!(store.save_errand("s", "../a", &record).is_err());
        store.keep_errands("s", &HashSet::from(["b"])).unwrap();
        assert_eq!(store.load_errand("s", "a").unwrap(), None);
        assert_eq!(store.load_errand("s", "b").unwrap(), Some(record));
        let talk = Whose::Errand {
            session: "s",
            id: "b",
        };
        assert_eq!(
            store
                .load_details(talk, &HashSet::from(["t".to_owned()]))
                .unwrap()
                .len(),
            1
        );
        store.remove_session("s").unwrap();
        assert_eq!(store.load_errand("s", "b").unwrap(), None);
    }
}
