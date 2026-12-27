// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Saving: the workspace in one file, and each session's conversation in its own.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::{AgentId, Offers};
use crate::detail::Detail;
use crate::errand::{Given, Record};
use crate::id::is_valid_id;
use crate::launched::{Launched, LaunchedGroup};
use crate::rewind::Rewind;
use crate::schedule::Schedules;
use crate::settings::Settings;
use crate::timeline::Item;
use crate::upgrade;
use crate::workspace::Workspace;

/// Raised when older data can no longer be read as it is.
const VERSION: u32 = 1;
/// The same for conversations.
const CONVERSATION_VERSION: u32 = 2;

const WORKSPACE_FILE: &str = "workspace.json";
const AGENTS_FILE: &str = "agents.json";
const OPERATIONS_FILE: &str = "operations.json";
const SETTINGS_FILE: &str = "settings.json";
const OFFERS_FILE: &str = "offers.json";
const SCHEDULES_FILE: &str = "schedules.json";
const SESSIONS_DIR: &str = "sessions";
/// What earlier versions called [`SESSIONS_DIR`].
const OLD_SESSIONS_DIR: &str = "tasks";

/// The extension of the folder with the errands of a session.
const ERRANDS: &str = "errands";

/// Bytes of a session's tool results after which no more are kept.
const MAX_DETAILS: u64 = 64_000_000;

/// Whose conversation something is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose<'a> {
    Session(&'a str),
    /// A bot on an errand for the agent of a session.
    Errand {
        session: &'a str,
        id: &'a str,
    },
}

/// A saved [`Record`].
#[derive(Serialize, Deserialize)]
struct SavedErrand<R, G, I> {
    request: R,
    given: G,
    items: I,
}

/// A line of the file with a session's tool results.
#[derive(Serialize, Deserialize)]
struct DetailLine<T> {
    id: String,
    detail: T,
}

#[derive(Serialize, Deserialize)]
struct Versioned<T> {
    version: u32,
    data: T,
}

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `None` when nothing was saved. A file that cannot be read is renamed, so that saving does
    /// not overwrite it.
    pub fn load_workspace(&self) -> io::Result<Option<Workspace>> {
        let (old, new) = (
            self.root.join(OLD_SESSIONS_DIR),
            self.root.join(SESSIONS_DIR),
        );
        if old.is_dir() && !new.exists() {
            // The list of sessions is still good without their conversations, and an error here
            // would have the caller start with an empty one.
            let _ = std::fs::rename(old, new);
        }
        read(&self.root.join(WORKSPACE_FILE))
    }

    pub fn save_workspace(&self, workspace: &Workspace) -> io::Result<()> {
        write(&self.root.join(WORKSPACE_FILE), workspace)
    }

    /// The agent processes that ran when this was last saved.
    pub fn load_agents(&self) -> io::Result<Option<Vec<Launched>>> {
        read(&self.root.join(AGENTS_FILE))
    }

    pub fn save_agents(&self, agents: &[Launched]) -> io::Result<()> {
        write(&self.root.join(AGENTS_FILE), &agents)
    }

    /// The processes of operations that ran when this was last saved.
    pub fn load_operations(&self) -> io::Result<Option<Vec<LaunchedGroup>>> {
        read(&self.root.join(OPERATIONS_FILE))
    }

    pub fn save_operations(&self, groups: &[LaunchedGroup]) -> io::Result<()> {
        write(&self.root.join(OPERATIONS_FILE), &groups)
    }

    pub fn load_settings(&self) -> io::Result<Option<Settings>> {
        read(&self.root.join(SETTINGS_FILE))
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        write(&self.root.join(SETTINGS_FILE), settings)
    }

    /// What agents last told that can be chosen.
    pub fn load_offers(&self) -> io::Result<Option<HashMap<AgentId, Offers>>> {
        read(&self.root.join(OFFERS_FILE))
    }

    pub fn save_offers(&self, offers: &HashMap<AgentId, Offers>) -> io::Result<()> {
        write(&self.root.join(OFFERS_FILE), offers)
    }

    pub fn load_schedules(&self) -> io::Result<Option<Schedules>> {
        read(&self.root.join(SCHEDULES_FILE))
    }

    pub fn save_schedules(&self, schedules: &Schedules) -> io::Result<()> {
        write(&self.root.join(SCHEDULES_FILE), schedules)
    }

    pub fn load_items(&self, session: &str) -> io::Result<Option<Vec<Item>>> {
        let path = self.session_file(session, "json")?;
        let read = conversation(&path)?;
        or_aside(
            &path,
            read.map(|data| serde_json::from_value(data?).map(items).map_err(text)),
        )
    }

    pub fn save_items(&self, session: &str, items: &[Item]) -> io::Result<()> {
        let path = self.session_file(session, "json")?;
        write_as(CONVERSATION_VERSION, &path, &items)
    }

    /// What undoes that the session started over. A file that cannot be read stays, so that the
    /// next launch does not take it for none.
    pub fn load_rewind(&self, session: &str) -> io::Result<Option<Rewind>> {
        let path = self.session_file(session, "rewind")?;
        conversation(&path)?
            .map(|data| {
                let mut rewind = data?;
                let saved = serde_json::from_value(rewind["items"].take()).map_err(text)?;
                rewind["items"] = serde_json::to_value(items(saved)).map_err(text)?;
                serde_json::from_value(rewind).map_err(text)
            })
            .transpose()
            .map_err(|reason| io::Error::new(io::ErrorKind::InvalidData, reason))
    }

    /// Puts one that cannot be read where it is not found any more.
    pub fn set_rewind_aside(&self, session: &str) -> io::Result<()> {
        set_aside(&self.session_file(session, "rewind")?).map(drop)
    }

    pub fn save_rewind(&self, session: &str, rewind: &Rewind) -> io::Result<()> {
        let path = self.session_file(session, "rewind")?;
        write_as(CONVERSATION_VERSION, &path, rewind)
    }

    pub fn remove_rewind(&self, session: &str) -> io::Result<()> {
        let path = self.session_file(session, "rewind")?;
        remove_file(&upgrade::kept(&path))?;
        remove_file(&path)
    }

    /// Keeps what came of the tool call `id`.
    pub fn add_detail(&self, of: Whose<'_>, id: &str, detail: &Detail) -> io::Result<()> {
        let path = self.made_for(of, "details")?;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(path)?;
        if file.metadata()?.len() > MAX_DETAILS {
            return Ok(());
        }
        let mut line = serde_json::to_vec(&DetailLine {
            id: id.to_owned(),
            detail,
        })?;
        line.push(b'\n');
        file.write_all(&line)
    }

    /// What came of the tool calls `ids`, as far as it was kept.
    pub fn load_details(
        &self,
        of: Whose<'_>,
        ids: &HashSet<String>,
    ) -> io::Result<HashMap<String, Detail>> {
        let file = match std::fs::File::open(self.file_of(of, "details")?) {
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
        };
        write_as(CONVERSATION_VERSION, &path, &saved)
    }

    pub fn load_errand(&self, session: &str, id: &str) -> io::Result<Option<Record>> {
        let path = self.file_of(Whose::Errand { session, id }, "json")?;
        let read = conversation(&path)?.map(|data| {
            let saved: SavedErrand<String, Given, Vec<Value>> =
                serde_json::from_value(data?).map_err(text)?;
            Ok(Record {
                request: saved.request,
                given: saved.given,
                items: items(saved.items),
            })
        });
        or_aside(&path, read)
    }

    /// Removes the errands that no conversation has any more.
    pub fn keep_errands(&self, session: &str, used: &HashSet<&str>) -> io::Result<()> {
        let entries = match std::fs::read_dir(self.session_file(session, ERRANDS)?) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            entries => entries?,
        };
        for entry in entries {
            let path = entry?.path();
            let name = path.file_name().and_then(|name| name.to_str());
            let id = name.and_then(|name| name.split('.').next());
            if id.is_some_and(|id| used.contains(id)) {
                continue;
            }
            if path.is_dir() {
                remove_dir(&path)?;
            } else {
                remove_file(&path)?;
            }
        }
        Ok(())
    }

    pub fn remove_session(&self, session: &str) -> io::Result<()> {
        for extension in ["json", "log", "details", "rewind"] {
            let path = self.session_file(session, extension)?;
            remove_file(&upgrade::kept(&path))?;
            remove_file(&path)?;
        }
        for extension in ["files", "bot", ERRANDS] {
            remove_dir(&self.session_file(session, extension)?)?;
        }
        Ok(())
    }

    /// Where the copy of the project's bot that works in it is. It may not exist.
    pub fn bot_folder(&self, of: Whose<'_>) -> io::Result<PathBuf> {
        self.file_of(of, "bot")
    }

    /// Replaces that copy; the paths are relative to it. The files cannot be written afterwards.
    pub fn save_bot_files(&self, of: Whose<'_>, files: &[(String, String)]) -> io::Result<()> {
        let folder = self.bot_folder(of)?;
        remove_dir(&folder)?;
        for (path, text) in files {
            let path = folder.join(path);
            if let Some(parent) = path.parent() {
                create_private_dir(parent)?;
            }
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o400)
                .open(path)?
                .write_all(text.as_bytes())?;
        }
        Ok(())
    }

    /// The folder for the images of a session's messages; it exists afterwards.
    pub fn files_folder(&self, session: &str) -> io::Result<PathBuf> {
        let folder = self.session_file(session, "files")?;
        create_private_dir(&self.root.join(SESSIONS_DIR))?;
        create_private_dir(&folder)?;
        Ok(folder)
    }

    /// Removes the images of messages that were never sent.
    pub fn keep_files(&self, session: &str, used: &HashSet<PathBuf>) -> io::Result<()> {
        let entries = match std::fs::read_dir(self.session_file(session, "files")?) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            entries => entries?,
        };
        for entry in entries {
            let path = entry?.path();
            if !used.contains(&path) {
                std::fs::remove_file(path)?;
            }
        }
        Ok(())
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
            create_private_dir(folder)?;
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

fn remove_file(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn remove_dir(path: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// `None` when there is no such file, and an error inside when it is not what was saved.
fn parsed<T: DeserializeOwned>(path: &Path) -> io::Result<Option<Result<Versioned<T>, String>>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(Some(
        serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
    ))
}

fn unknown(version: u32) -> String {
    format!("unknown version {version}")
}

/// A file with a conversation, or part of one.
fn conversation(path: &Path) -> io::Result<Option<Result<Value, String>>> {
    let Some(parsed) = parsed::<Value>(path)? else {
        return Ok(None);
    };
    Ok(Some(match parsed {
        Ok(file) if file.version == CONVERSATION_VERSION => Ok(file.data),
        // Not read if it cannot be kept, as the next save would take its place.
        Ok(file) if file.version == upgrade::VERSION => upgrade::keep(path)
            .map(|()| upgrade::from_first(file.data))
            .map_err(text),
        Ok(file) => Err(unknown(file.version)),
        Err(reason) => Err(reason),
    }))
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

fn read<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    let parsed = parsed::<T>(path)?.map(|file| {
        let file = file?;
        (file.version == VERSION)
            .then_some(file.data)
            .ok_or_else(|| unknown(file.version))
    });
    or_aside(path, parsed)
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

/// Writes a new file and renames it, so a crash keeps the old contents.
fn write<T: Serialize>(path: &Path, data: &T) -> io::Result<()> {
    write_as(VERSION, path, data)
}

fn write_as<T: Serialize>(version: u32, path: &Path, data: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        create_private_dir(dir)?;
    }
    let json = serde_json::to_vec(&Versioned { version, data })?;
    let temporary = path.with_extension("tmp");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(&json)?;
    file.sync_all()?;
    std::fs::rename(&temporary, path)
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detail::Excerpt;
    use crate::id::new_id;
    use crate::rewind::{Halfway, Stage, Talk};
    use crate::timeline::Reason;

    fn store() -> Store {
        Store::new(std::env::temp_dir().join(format!("redshift-store-{}", new_id())))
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
            },
            moment: None,
            files: false,
            kept: None,
        };
        store.save_rewind("a", &rewind).unwrap();
        assert_eq!(store.load_rewind("a").unwrap(), Some(rewind));
        assert_eq!(store.load_items("a").unwrap().as_deref(), Some(&items[..]));
        store.remove_session("a").unwrap();
        store.remove_session("a").unwrap();
        assert_eq!(store.load_items("a").unwrap(), None);
        assert_eq!(store.load_rewind("a").unwrap(), None);
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn an_unreadable_undo_is_never_taken_for_none() {
        let store = store();
        std::fs::create_dir_all(store.root.join(SESSIONS_DIR)).unwrap();
        assert_eq!(Halfway::found(&store.load_rewind("a")), None);
        let path = store.root.join(SESSIONS_DIR).join("a.rewind");
        for text in ["", "{", r#"{"version":9,"data":{}}"#] {
            std::fs::write(&path, text).unwrap();
            for _ in 0..2 {
                let found = Halfway::found(&store.load_rewind("a"));
                assert_eq!(found, Some(Halfway::Unreadable), "{text}");
            }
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

    /// As a version saved it that knew one agent only.
    const BEFORE_AGENTS: &str = r#"{"version":1,"data":{
        "projects":[{"id":"p","name":"shop","path":"/tmp/shop","expanded":true}],
        "sessions":[{"id":"s","project":"p","title":"Work","bot":null,"model":"haiku",
            "mode":"acceptEdits","place":{"type":"folder"},"conversation":"c","started":true,
            "last":"m","updated_at":1,"unseen":null}],
        "own_bots":[],"selected":"s"}}"#;

    #[test]
    fn sessions_from_before_there_were_agents_go_on_with_claude_code() {
        let store = store();
        std::fs::create_dir_all(store.root.join(SESSIONS_DIR)).unwrap();
        std::fs::write(store.root.join(WORKSPACE_FILE), BEFORE_AGENTS).unwrap();
        let workspace = store.load_workspace().unwrap().unwrap();
        let session = &workspace.sessions[0];
        assert_eq!(session.agent, AgentId::ClaudeCode);
        assert_eq!(session.conversation.as_deref(), Some("c"));
        assert!(session.started && session.origin().is_some());
        store.save_workspace(&workspace).unwrap();
        assert_eq!(store.load_workspace().unwrap(), Some(workspace));

        let undo = r#"{"version":1,"data":{"stage":"done","at":0,"items":[],"moment":null,
            "talk":{"conversation":"c","started":true},"files":false,"kept":null}}"#;
        std::fs::write(store.root.join(SESSIONS_DIR).join("s.rewind"), undo).unwrap();
        let rewind = store.load_rewind("s").unwrap().unwrap();
        assert_eq!(rewind.talk.conversation.as_deref(), Some("c"));
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn a_conversation_without_an_id_is_saved_as_an_empty_one() {
        let store = store();
        std::fs::create_dir_all(store.root.join(SESSIONS_DIR)).unwrap();
        let file = store.root.join(WORKSPACE_FILE);
        for unknown in ["null", r#""""#] {
            let named =
                format!(r#""agent":"antigravity","conversation":{unknown},"started":false"#);
            let json = BEFORE_AGENTS.replace(r#""conversation":"c","started":true"#, &named);
            std::fs::write(&file, json).unwrap();
            let workspace = store.load_workspace().unwrap().unwrap();
            assert_eq!(workspace.sessions[0].conversation, None, "{unknown}");
            store.save_workspace(&workspace).unwrap();
            let saved = std::fs::read_to_string(&file).unwrap();
            assert!(saved.contains(r#""conversation":"""#), "{saved}");
            assert_eq!(store.load_workspace().unwrap(), Some(workspace));
        }
        for unknown in [r#""conversation":null,"#, r#""conversation":"","#, ""] {
            let undo = format!(
                r#"{{"version":1,"data":{{"stage":"done","at":0,"items":[],"moment":null,
                "talk":{{{unknown}"started":false}},"files":false,"kept":null}}}}"#
            );
            let path = store.root.join(SESSIONS_DIR).join("s.rewind");
            std::fs::write(&path, undo).unwrap();
            let rewind = store.load_rewind("s").unwrap().unwrap();
            assert_eq!(rewind.talk.conversation, None);
            store.save_rewind("s", &rewind).unwrap();
            let saved = std::fs::read_to_string(&path).unwrap();
            assert!(saved.contains(r#""conversation":"""#), "{saved}");
        }
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn settings_and_offers_are_read_as_saved() {
        let store = store();
        assert_eq!(store.load_settings().unwrap(), None);
        let settings = Settings {
            agent: Some(AgentId::Antigravity),
            auto_push: true,
            auto_resume: true,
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
        let json = BEFORE_AGENTS.replace(r#""conversation":"c","started":true"#, named);
        std::fs::write(&file, &json).unwrap();
        let mut workspace = store.load_workspace().unwrap().unwrap();
        let kept = workspace.sessions[0].clone();
        assert_eq!(kept.agent, AgentId::Unknown("Later One".into()));
        workspace.sessions[0].title.clear();
        let new = workspace.new_session(
            "p",
            None,
            crate::workspace::Place::Folder,
            &AgentId::ClaudeCode,
            2,
        );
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

    /// As the first form had it: all kinds of items.
    const FIRST_ITEMS: &str = r#"[
        {"type":"user","text":"Look at @a.txt","attachments":[{"name":"b.png","path":"/f/b.png","isImage":true}],
         "point":{"origin":"start","moment":{"head":"h","branch":"main","index":"i","tree":"t","rules":"r"}}},
        {"type":"assistant","text":"I see."},
        {"type":"tool","id":"t1","kind":"command","name":"Bash","detail":"ls","status":"running"},
        {"type":"notice","notice":"remembered","note":"figs","file":"fruit.md"},
        {"type":"notice","notice":"notRemembered","note":"x","reason":"full"},
        {"type":"turnEnd","seconds":3,"changes":{"before":"a","after":"b","files":1,"added":2,"removed":0}},
        {"type":"watch","text":"CI failed"},
        {"type":"notice","notice":"failed","text":"limit","at_limit":true},
        {"type":"turnEnd","seconds":1},
        {"type":"watch","text":"Go on","resumes":true},
        {"type":"notice","notice":"redone"},
        {"type":"watch","text":"Every day","scheduled":true},
        {"type":"hologram","text":"?"},
        {"type":"user","text":"thanks","point":{"origin":{"after":{"conversation":"c","at":"m"}}}}
    ]"#;

    fn put(store: &Store, name: &str, text: &str) -> PathBuf {
        let folder = store.root.join(SESSIONS_DIR);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(name), text).unwrap();
        folder.join(name)
    }

    fn assert_first_items(items: &[Item]) {
        let app = |text: &str, reason| Item::App {
            text: text.into(),
            reason,
        };
        assert_eq!(items.len(), 14, "each keeps its position");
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
    fn a_conversation_in_the_first_form_is_read_and_kept() {
        let store = store();
        let first = format!(r#"{{"version":1,"data":{FIRST_ITEMS}}}"#);
        let path = put(&store, "a.json", &first);
        let items = store.load_items("a").unwrap().unwrap();
        assert_first_items(&items);
        store.save_items("a", &items).unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .starts_with(r#"{"version":2,"#)
        );
        assert_eq!(store.load_items("a").unwrap(), Some(items));
        let kept = upgrade::kept(&path);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), first);
        store.remove_session("a").unwrap();
        assert!(!kept.exists());
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn an_undo_in_the_first_form_is_read_and_kept() {
        let store = store();
        let first = format!(
            r#"{{"version":1,"data":{{"stage":"done","at":4,"items":{FIRST_ITEMS},
                "talk":{{"conversation":"c","started":true}},"moment":null,"files":false,"kept":null}}}}"#
        );
        let path = put(&store, "a.rewind", &first);
        let rewind = store.load_rewind("a").unwrap().unwrap();
        assert_first_items(&rewind.items);
        assert_eq!((rewind.at, rewind.stage), (4, Stage::Done));
        store.save_rewind("a", &rewind).unwrap();
        assert_eq!(store.load_rewind("a").unwrap(), Some(rewind));
        assert_eq!(
            std::fs::read_to_string(upgrade::kept(&path)).unwrap(),
            first
        );
        store.remove_rewind("a").unwrap();
        assert!(!path.exists() && !upgrade::kept(&path).exists());
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn a_conversation_that_was_cut_off_or_is_of_a_later_version_is_set_aside() {
        let store = store();
        let cut = r#"{"version":1,"data":[{"type":"user","te"#;
        for text in [cut, r#"{"version":3,"data":[]}"#] {
            let path = put(&store, "a.json", text);
            assert!(store.load_items("a").is_err());
            assert!(!path.exists() && !upgrade::kept(&path).exists());
            let files = std::fs::read_dir(path.parent().unwrap()).unwrap();
            let kept = files.map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap());
            assert!(kept.collect::<Vec<_>>().contains(&text.to_owned()));
        }
        std::fs::remove_dir_all(&store.root).unwrap();
    }

    #[test]
    fn data_with_the_old_name_is_read() {
        let store = store();
        let mut workspace = Workspace::default();
        workspace.add_project(Path::new("/tmp/shop"));
        let project = workspace.projects[0].id.clone();
        let id = workspace
            .new_session(
                &project,
                None,
                crate::workspace::Place::Folder,
                &AgentId::ClaudeCode,
                1,
            )
            .unwrap();
        store.save_workspace(&workspace).unwrap();
        let items = [Item::user("hi")];
        store.save_items(&id, &items).unwrap();
        let file = store.root.join(WORKSPACE_FILE);
        let json = std::fs::read_to_string(&file).unwrap();
        assert!(json.contains("\"sessions\""), "the name to replace");
        std::fs::write(&file, json.replace("\"sessions\"", "\"tasks\"")).unwrap();
        std::fs::rename(
            store.root.join(SESSIONS_DIR),
            store.root.join(OLD_SESSIONS_DIR),
        )
        .unwrap();

        assert_eq!(store.load_workspace().unwrap(), Some(workspace));
        assert_eq!(store.load_items(&id).unwrap().as_deref(), Some(&items[..]));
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
