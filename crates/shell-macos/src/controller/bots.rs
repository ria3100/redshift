// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The bots of the selected project. A session gets a copy of the instructions that the user agreed
//! to, so what happens to the file afterwards changes nothing in it.

use std::path::PathBuf;

use objc2::MainThreadMarker;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSFileManager, NSString, NSURL};
use redshift_core::id::new_id;
use redshift_core::text::visible;
use redshift_core::workspace::{Bot, Look, Place, Project, Tint, Worker};

use super::{State, refresh_soon, tell_later, with};
use crate::bots::{self, Draft, FOLDER, Found, Problem, Read};
use crate::cocoa::{confirm, on_main};
use crate::snapshot;
use crate::swift_ui::Action;
use crate::swift_ui::contract::{BotSaved, BotSheet, BotSheetPurpose, BotTint};
use crate::work::spawn;

#[derive(Default)]
pub(crate) struct ProjectBots {
    /// The project that `found` is of.
    project: Option<String>,
    found: Vec<Found>,
    /// Tells the latest reading from those before it.
    serial: u64,
    pub(crate) sheet: Option<Sheet>,
    pub(crate) saved: Option<BotSaved>,
}

impl ProjectBots {
    pub(crate) fn of(&self, project: Option<&Project>) -> &[Found] {
        if self.project.as_ref() == project.map(|project| &project.id) {
            &self.found
        } else {
            &[]
        }
    }
}

/// A bot that is shown to the user. What it holds is used, not what the file says by then.
pub(crate) struct Sheet {
    id: String,
    purpose: BotSheetPurpose,
    project: String,
    file: String,
    look: Look,
    read: Read,
}

impl Sheet {
    pub(crate) fn item(&self) -> BotSheet {
        let mut bot = snapshot::bot(&self.bot());
        if self.purpose != BotSheetPurpose::Edit {
            bot.instructions = visible(&bot.instructions).into_owned();
        }
        BotSheet {
            id: self.id.clone(),
            purpose: self.purpose.clone(),
            project: self.project.clone(),
            file: self.file.clone(),
            path: visible(&format!("{FOLDER}/{}", self.file)).into_owned(),
            mark: self.read.mark.clone(),
            bot,
            description: self.read.description.clone(),
        }
    }

    fn bot(&self) -> Bot {
        Bot {
            id: self.file.clone(),
            name: self.read.name.clone(),
            instructions: self.read.instructions.clone(),
            symbol: self.look.symbol.clone(),
            tint: self.look.tint,
        }
    }
}

pub(crate) fn look_of(project: &Project, file: &str) -> Look {
    let known = project.bots.get(file);
    known.and_then(|bot| bot.look.clone()).unwrap_or_default()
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

fn folder_of(project: &str) -> Option<PathBuf> {
    with(|state| Some(state.workspace.project(project)?.path.clone())).flatten()
}

pub(super) fn reveal(project: &str, file: &str) {
    if let Some(path) = folder_of(project).and_then(|folder| bots::place(&folder, file)) {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
    }
}

/// Moves the file to the Trash if the user is sure.
pub(super) fn delete(project: &str, file: &str) {
    let (Some(folder), Some(mtm)) = (folder_of(project), MainThreadMarker::new()) else {
        return;
    };
    let sure = confirm(
        mtm,
        &tr!("dialog-delete-project-bot-title", file = visible(file)),
        &tr!("dialog-delete-project-bot-message"),
        &tr!("dialog-delete-project-bot-button"),
    );
    if !sure {
        return;
    }
    let trashed = bots::regular(&folder, file).and_then(|path| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|error| {
                Problem::Other(std::io::Error::other(
                    error.localizedDescription().to_string(),
                ))
            })
    });
    if let Err(problem) = trashed {
        tell_later(tr!("bots-delete-failed-title"), problem.text());
        return;
    }
    with(|state| {
        if let Some(project) = state.workspace.project_mut(project) {
            project.bots.remove(file);
        }
        state.read_bots();
    });
}

/// Reads a file, then shows or uses it.
fn read(folder: PathBuf, file: String, then: impl FnOnce(&mut State, Read) + Send + 'static) {
    spawn(move || {
        let read = bots::read(&folder, &file);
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
    /// Reads the bots when another project is selected.
    pub(super) fn follow_project(&mut self) {
        let project = self.workspace.current_project().map(|project| &project.id);
        if self.project_bots.project.as_ref() != project {
            self.read_bots();
        }
    }

    pub(super) fn read_bots(&mut self) {
        let bots = &mut self.project_bots;
        bots.serial += 1;
        let serial = bots.serial;
        let Some(project) = self.workspace.current_project() else {
            bots.project = None;
            bots.found = Vec::new();
            return;
        };
        if bots.project.as_ref() != Some(&project.id) {
            bots.project = Some(project.id.clone());
            bots.found = Vec::new();
        }
        let folder = project.path.clone();
        spawn(move || {
            let found = bots::read_all(&folder);
            on_main(move || {
                with(|state| {
                    if state.project_bots.serial == serial {
                        state.project_bots.found = found;
                    }
                });
                refresh_soon();
            });
        });
    }

    pub(super) fn project_bot(&mut self, action: Action) {
        match action {
            Action::UseProjectBot { project, file } => {
                if let Some(folder) = self.workspace.project(&project).map(|p| p.path.clone()) {
                    read(folder, file.clone(), move |state, read| {
                        state.use_bot(project, file, read);
                    });
                }
            }
            Action::EditProjectBot { project, file } => {
                if let Some(folder) = self.workspace.project(&project).map(|p| p.path.clone()) {
                    read(folder, file.clone(), move |state, read| {
                        state.show_bot(BotSheetPurpose::Edit, project, file, read);
                    });
                }
            }
            Action::AgreeToBot { sheet } => {
                let shown = self
                    .project_bots
                    .sheet
                    .take_if(|shown| shown.id == sheet && shown.purpose != BotSheetPurpose::Edit);
                if let Some(shown) = shown {
                    self.agree(&shown.project, &shown.file, &shown.read);
                    self.begin_with(&shown);
                }
            }
            Action::CloseBotSheet { sheet } => {
                self.project_bots.sheet.take_if(|shown| shown.id == sheet);
            }
            Action::SaveProjectBot {
                draft,
                project,
                file,
                mark,
                name,
                description,
                instructions,
                symbol,
                tint: color,
            } => {
                let content = Draft {
                    name,
                    description,
                    instructions,
                };
                let look = Look {
                    symbol,
                    tint: tint_of(&color),
                };
                self.save_bot(draft, project, file.zip(mark), content, look);
            }
            _ => {}
        }
    }

    fn use_bot(&mut self, project: String, file: String, read: Read) {
        let Some(entry) = self.workspace.project(&project) else {
            return;
        };
        let agreed = entry.bots.get(&file).and_then(|bot| bot.agreed.as_ref());
        let purpose = match agreed {
            Some(mark) if *mark == read.mark => {
                let look = look_of(entry, &file);
                self.begin_with(&Sheet {
                    id: String::new(),
                    purpose: BotSheetPurpose::Agree,
                    project,
                    file,
                    look,
                    read,
                });
                return;
            }
            Some(_) => BotSheetPurpose::AgreeAgain,
            None => BotSheetPurpose::Agree,
        };
        self.show_bot(purpose, project, file, read);
    }

    fn show_bot(&mut self, purpose: BotSheetPurpose, project: String, file: String, read: Read) {
        if let Some(entry) = self.workspace.project(&project) {
            self.project_bots.sheet = Some(Sheet {
                id: new_id(),
                purpose,
                look: look_of(entry, &file),
                project,
                file,
                read,
            });
        }
    }

    fn agree(&mut self, project: &str, file: &str, read: &Read) {
        if let Some(project) = self.workspace.project_mut(project) {
            project.bots.entry(file.to_owned()).or_default().agreed = Some(read.mark.clone());
        }
    }

    fn begin_with(&mut self, sheet: &Sheet) {
        self.new_session(
            Some(&sheet.project),
            Some(Worker::ProjectBot(sheet.bot())),
            Place::NewWorktree,
        );
        self.save_workspace();
        self.follow_selection();
    }

    fn save_bot(
        &mut self,
        draft: String,
        project: String,
        file: Option<(String, String)>,
        content: Draft,
        look: Look,
    ) {
        self.project_bots.saved = None;
        let Some(folder) = self.workspace.project(&project).map(|p| p.path.clone()) else {
            return;
        };
        spawn(move || {
            let of = file.as_ref().map(|(file, mark)| (&**file, &**mark));
            let saved = bots::save(&folder, of, &content);
            on_main(move || {
                with(|state| {
                    let problem = match saved {
                        Ok((name, read)) => {
                            // What the user wrote needs no question, but the editor does not
                            // show every character that came with the file.
                            let is_new = file.is_none_or(|(_, mark)| mark != read.mark);
                            let is_shown = matches!(
                                visible(&read.instructions),
                                std::borrow::Cow::Borrowed(_)
                            );
                            if is_new && is_shown {
                                state.agree(&project, &name, &read);
                            }
                            if let Some(project) = state.workspace.project_mut(&project) {
                                project.bots.entry(name).or_default().look = Some(look);
                            }
                            state.save_workspace();
                            None
                        }
                        Err(problem) => Some(problem.text()),
                    };
                    state.project_bots.saved = Some(BotSaved { draft, problem });
                    state.read_bots();
                });
                refresh_soon();
            });
        });
    }
}
