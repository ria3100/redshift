// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! REMOVE BEFORE THE RELEASE, with its call in `redshift_host::serve::run`.
//!
//! The symbols of bots were saved by their names in SF Symbols, and are now a [`Symbol`]. Every file
//! that has some is written anew once. How it was stays in the folder [`BEFORE`].

use std::ffi::OsStr;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use redshift_os::files::make_folders;
use serde_json::Value;

use crate::draft::Drafts;
use crate::saving::write;
use crate::store::{
    CONVERSATION_VERSION, DRAFT, DRAFT_VERSION, ERRANDS, SESSIONS_DIR, Versioned, WORKSPACE_FILE,
    WORKSPACE_VERSION, record_of, rewind_of,
};
use crate::workspace::{Symbol, Workspace};

const BEFORE: &str = "before-symbols";

/// What a file has, which it is read as once more before it is written.
#[derive(Clone, Copy)]
enum Holds {
    Workspace,
    Items,
    Rewind,
    Errand,
    Drafts,
}

impl Holds {
    fn version(self) -> u32 {
        match self {
            Self::Workspace => WORKSPACE_VERSION,
            Self::Items | Self::Rewind | Self::Errand => CONVERSATION_VERSION,
            Self::Drafts => DRAFT_VERSION,
        }
    }

    fn can_be_read(self, data: Value) -> bool {
        match self {
            Self::Workspace => serde_json::from_value::<Workspace>(data).is_ok(),
            Self::Items => data.is_array(),
            Self::Rewind => rewind_of(data).is_ok(),
            Self::Errand => record_of(data).is_ok(),
            Self::Drafts => serde_json::from_value::<Drafts>(data).is_ok(),
        }
    }
}

/// Before anything else reads what is in the folder `root`. A file that cannot be read stays as it
/// is. The workspace comes last and says that all is done, so what a crash left is gone on with.
///
/// # Errors
///
/// A file cannot be written. The others must not be used then: they would be taken for unreadable.
pub fn carry_over(root: &Path) -> io::Result<()> {
    let workspace = root.join(WORKSPACE_FILE);
    if !is_older(&workspace, Holds::Workspace) {
        return Ok(());
    }
    for path in files_in(&root.join(SESSIONS_DIR)) {
        let extension = path.extension().and_then(OsStr::to_str);
        match extension {
            Some("json") => renew(root, &path, Holds::Items)?,
            Some("rewind") => renew(root, &path, Holds::Rewind)?,
            Some(DRAFT) => renew(root, &path, Holds::Drafts)?,
            Some(ERRANDS) => {
                for path in files_in(&path) {
                    if path.extension() == Some(OsStr::new("json")) {
                        renew(root, &path, Holds::Errand)?;
                    }
                }
            }
            _ => {}
        }
    }
    renew(root, &workspace, Holds::Workspace)
}

fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten();
    entries.flatten().map(|entry| entry.path()).collect()
}

fn read(path: &Path, holds: Holds) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    let file: Versioned<Value> = serde_json::from_slice(&bytes).ok()?;
    (file.version + 1 == holds.version()).then_some(file.data)
}

/// Without reading all of it, as there may be many.
fn is_older(path: &Path, holds: Holds) -> bool {
    use std::io::Read as _;
    let done = format!("{{\"version\":{},", holds.version());
    let mut head = vec![0; done.len()];
    let read = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut head));
    read.is_ok() && head != done.as_bytes()
}

fn renew(root: &Path, path: &Path, holds: Holds) -> io::Result<()> {
    if !is_older(path, holds) {
        return Ok(());
    }
    let Some(mut data) = read(path, holds) else {
        return Ok(());
    };
    name_anew(&mut data);
    if !holds.can_be_read(data.clone()) {
        return Ok(());
    }
    let version = holds.version();
    let bytes = serde_json::to_vec(&Versioned { version, data })?;
    keep(root, path)?;
    write(path, &bytes)
}

/// The file that is written takes the place of this one, which then has only the other name.
fn keep(root: &Path, path: &Path) -> io::Result<()> {
    let inner = path.strip_prefix(root).map_err(io::Error::other)?;
    let before = root.join(BEFORE).join(inner);
    if let Some(folder) = before.parent() {
        make_folders(&root.join(BEFORE))?;
        make_folders(folder)?;
    }
    match std::fs::hard_link(path, before) {
        // From an attempt that did not come to an end.
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        linked => linked,
    }
}

fn name_anew(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                if matches!(name.as_str(), "look" | "project_bot")
                    && let Some(symbol) = field.get_mut("symbol")
                {
                    *symbol = serde_json::json!(new_name(symbol.as_str().unwrap_or_default()));
                }
                name_anew(field);
            }
        }
        Value::Array(values) => values.iter_mut().for_each(name_anew),
        _ => {}
    }
}

fn new_name(old: &str) -> Symbol {
    match old {
        "eyeglasses" => Symbol::Glasses,
        "light.beacon.max" => Symbol::Beacon,
        "hammer" => Symbol::Hammer,
        "ladybug" => Symbol::Ladybug,
        "checklist" => Symbol::Checklist,
        "doc.text" => Symbol::Document,
        "shield" => Symbol::Shield,
        "wand.and.stars" => Symbol::Wand,
        "magnifyingglass" => Symbol::Magnifier,
        "shippingbox" => Symbol::Box,
        "paintbrush" => Symbol::Brush,
        _ => Symbol::default(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::id::new_id;
    use crate::store::Store;
    use crate::timeline::Item;

    const OLD: [(&str, Symbol); 13] = [
        ("sparkles", Symbol::Sparkles),
        ("eyeglasses", Symbol::Glasses),
        ("light.beacon.max", Symbol::Beacon),
        ("hammer", Symbol::Hammer),
        ("ladybug", Symbol::Ladybug),
        ("checklist", Symbol::Checklist),
        ("doc.text", Symbol::Document),
        ("shield", Symbol::Shield),
        ("wand.and.stars", Symbol::Wand),
        ("magnifyingglass", Symbol::Magnifier),
        ("shippingbox", Symbol::Box),
        ("paintbrush", Symbol::Brush),
        ("eye", Symbol::Sparkles),
    ];

    /// What was saved before, in a folder of its own.
    struct Data(PathBuf);

    impl Data {
        fn new(symbol: &str) -> Self {
            let data = Self(std::env::temp_dir().join(format!("redshift-symbols-{}", new_id())));
            let look = json!({ "symbol": symbol, "tint": "blue" });
            let helper = json!({
                "bot": { "type": "own", "folder": "b" }, "name": "bot", "look": look,
            });
            let user = json!({
                "type": "user", "text": "@bot", "mentions": [{ "at": 0, "helper": helper }],
            });
            let errand = json!({
                "type": "errand", "id": "e", "helper": helper, "state": "done",
                "began": 5, "seconds": 7, "remembered": 1, "isOwed": false,
            });
            let items = json!([user, errand, { "type": "later", "look": "x" }]);
            let mention = json!([{ "at": 0, "helper": helper }]);
            let mut workspace: Value = serde_json::from_str(WORKSPACE).unwrap();
            workspace["own_bots"][0]["look"] = look.clone();
            workspace["projects"][0]["bots"]["look"]["look"] = look;
            workspace["sessions"][0]["project_bot"]["symbol"] = symbol.into();
            workspace["sessions"][0]["queue"][0]["mentions"] = mention.clone();
            data.write("workspace.json", 1, &workspace);
            data.write("sessions/s.json", 2, &items);
            let rewind = json!({
                "stage": "done", "at": 0, "items": items, "moment": null,
                "talk": { "conversation": null, "started": false, "last": null }, "files": false,
            });
            data.write("sessions/s.rewind", 2, &rewind);
            let record = json!({
                "request": "look",
                "given": { "scope": { "type": "unknown" }, "files": [] },
                "items": items,
            });
            data.write("sessions/s.errands/e.json", 2, &record);
            data
        }

        fn write(&self, path: &str, version: u32, data: &Value) {
            let file = format!("{{\"version\":{version},\"data\":{data}}}");
            self.put(path, &file);
        }

        fn put(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn text(&self, path: &str) -> String {
            std::fs::read_to_string(self.0.join(path)).unwrap()
        }

        fn files(&self) -> Vec<String> {
            FILES.iter().map(|path| self.text(path)).collect()
        }

        /// Every symbol that the program reads.
        fn symbols(&self) -> Vec<Symbol> {
            let store = Store::new(&self.0);
            let workspace = store.load_workspace().unwrap().unwrap();
            let session = &workspace.sessions[0];
            let mut found = vec![
                workspace.own_bots[0].look.symbol,
                workspace.projects[0].bots["look"]
                    .look
                    .as_ref()
                    .unwrap()
                    .symbol,
                session.project_bot.as_ref().unwrap().symbol,
                session.queue.items()[0].mentions[0].helper.look.symbol,
            ];
            let conversations = [
                store.load_items("s").unwrap().unwrap(),
                store.load_rewind("s").unwrap().unwrap().items,
                store.load_errand("s", "e").unwrap().unwrap().items,
            ];
            for items in conversations {
                let [
                    Item::User { mentions, .. },
                    Item::Errand(errand),
                    Item::Unreadable { json },
                ] = &items[..]
                else {
                    panic!("{items:?}");
                };
                assert!(json.contains("later"));
                found.push(mentions[0].helper.look.symbol);
                found.push(errand.helper.as_ref().unwrap().look.symbol);
            }
            found
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const FILES: [&str; 4] = [
        "workspace.json",
        "sessions/s.json",
        "sessions/s.rewind",
        "sessions/s.errands/e.json",
    ];

    const WORKSPACE: &str = r#"{
        "projects":[{"id":"p","name":"shop","path":"/tmp/shop","expanded":true,"setup":"",
            "archive_expanded":false,"bots":{"look":{"agreed":"m"}}}],
        "sessions":[{"id":"s","project":"p","title":"Work","bot":null,
            "project_bot":{"id":"lint","name":"Lint","instructions":"Look."},
            "model":null,"effort":null,"mode":"ask","place":{"type":"folder"},
            "agent":"claudeCode","conversation":null,"started":false,"last":null,"updated_at":5,
            "unseen":null,"cut_off":false,"archived":false,"returned":false,"comments":[],
            "queue":[{"id":"q","text":"@bot","attachments":[]}]}],
        "own_bots":[{"folder":"b"}],"selected":null}"#;

    #[test]
    fn every_symbol_is_the_same_as_before() {
        for (old, new) in OLD {
            let data = Data::new(old);
            let before = data.files();
            carry_over(&data.0).unwrap();
            assert_eq!(data.symbols(), [new; 10], "{old}");
            for (path, text) in FILES.iter().zip(before) {
                assert_eq!(data.text(&format!("{BEFORE}/{path}")), text);
            }
        }
    }

    #[test]
    fn drafts_are_carried_over() {
        let data = Data::new("hammer");
        let store = Store::new(&data.0);
        let mut drafts = Drafts::default();
        let helper = crate::errand::Helper {
            bot: crate::schedule::BotRef::Own("b".into()),
            name: "bot".into(),
            look: crate::workspace::Look {
                symbol: Symbol::Glasses,
            },
        };
        let mention = crate::errand::Mention { at: 0, helper };
        drafts.add(&crate::errand::Said::new("@bot", vec![mention]));
        store.save_drafts("s", &drafts).unwrap();
        let saved = store.load_drafts("s").unwrap();
        let new = data.text("sessions/s.draft");
        let old = new
            .replace("\"version\":2", "\"version\":1")
            .replace("\"glasses\"", "\"eyeglasses\"");
        assert!(old.contains("eyeglasses"));
        data.put("sessions/s.draft", &old);
        carry_over(&data.0).unwrap();
        assert_eq!(store.load_drafts("s").unwrap(), saved);
    }

    #[test]
    fn it_is_done_once_and_gone_on_with_after_a_crash() {
        let data = Data::new("hammer");
        let old = data.files();
        carry_over(&data.0).unwrap();
        let new = data.files();
        carry_over(&data.0).unwrap();
        assert_eq!(data.files(), new);
        // The app ended after some of the files.
        for left in [&FILES[..1], &FILES[..3]] {
            for (path, text) in FILES.iter().zip(&old) {
                if left.contains(path) {
                    data.put(path, text);
                }
            }
            carry_over(&data.0).unwrap();
            assert_eq!(data.symbols(), [Symbol::Hammer; 10]);
        }
        // Nothing is looked for once the workspace is done.
        data.put(FILES[1], &old[1]);
        carry_over(&data.0).unwrap();
        assert_eq!(data.text(FILES[1]), old[1]);
    }

    #[test]
    fn what_cannot_be_read_stays_as_it_is() {
        for bad in [
            "",
            "{",
            r#"{"version":9,"data":[]}"#,
            r#"{"version":2,"data":{}}"#,
        ] {
            let data = Data::new("hammer");
            data.put(FILES[1], bad);
            data.put(FILES[2], bad);
            carry_over(&data.0).unwrap();
            assert_eq!(
                (data.text(FILES[1]), data.text(FILES[2])),
                (bad.into(), bad.into())
            );
            assert!(data.text(FILES[0]).starts_with(r#"{"version":2,"#));
        }
    }

    #[test]
    fn nothing_is_lost_if_a_file_cannot_be_written() {
        let data = Data::new("hammer");
        let old = data.files();
        data.put(BEFORE, "in the way");
        assert!(carry_over(&data.0).is_err());
        assert_eq!(data.files(), old);
        std::fs::remove_file(data.0.join(BEFORE)).unwrap();
        carry_over(&data.0).unwrap();
        assert_eq!(data.symbols(), [Symbol::Hammer; 10]);
    }

    #[test]
    fn there_may_be_nothing_yet() {
        let root = std::env::temp_dir().join(format!("redshift-symbols-{}", new_id()));
        carry_over(&root).unwrap();
        assert!(!root.exists());
    }
}
