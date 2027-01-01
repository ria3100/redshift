// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The sheets that a screen has open, for the next host. What the user types is only on the screen; what
//! it is compared with when it is saved is here. So the screen keeps that too, and gives it to a host
//! that does not know it: this one may crash, or be stopped while the user writes.

use redshift_protocol::message::ToScreen;
use serde::{Deserialize, Serialize};

use super::bots::{KeptMemory, Remembered};
use super::screen::{Screen, ScreenId};
use super::{State, operation, schedule};
use crate::log;

/// What the app of a screen was told of its sheets.
#[derive(Default)]
pub(super) enum Told {
    /// No app ever had this screen.
    #[default]
    Never,
    /// Its app came, and may have those of another host.
    Unsure,
    Of(Option<String>),
}

#[derive(Serialize, Deserialize)]
struct Sheets {
    memory: Option<KeptMemory>,
    commands: Option<operation::Kept>,
    schedule: Option<schedule::Kept>,
}

impl Sheets {
    fn of(screen: &Screen) -> Option<Self> {
        let sheets = Self {
            memory: screen.memory.as_ref().map(Remembered::kept),
            commands: screen.command_sheet.as_ref().map(operation::Sheet::kept),
            schedule: screen.schedule_sheet.as_ref().map(schedule::Sheet::kept),
        };
        let is_any =
            sheets.memory.is_some() || sheets.commands.is_some() || sheets.schedule.is_some();
        is_any.then_some(sheets)
    }
}

impl State {
    /// Before the app is sent what the screen shows, as it closes what is not open there.
    pub(super) fn reopen_sheets(&mut self, at: ScreenId, kept: Option<&str>) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        // What this host knows of the screen is newer.
        let is_new = matches!(
            std::mem::replace(&mut screen.told_sheets, Told::Unsure),
            Told::Never
        );
        let Some(kept) = kept.filter(|_| is_new) else {
            return;
        };
        let sheets: Sheets = match serde_json::from_str(kept) {
            Ok(sheets) => sheets,
            Err(error) => return log::could_not("read the open sheets", &error.into()),
        };
        let memory = sheets.memory.and_then(|kept| self.as_shown(kept));
        if let Some(screen) = self.screens.get_mut(at) {
            screen.memory = memory;
            screen.command_sheet = sheets.commands.map(Into::into);
            screen.schedule_sheet = sheets.schedule.map(Into::into);
        }
    }

    pub(super) fn tell_sheets(&mut self, at: ScreenId) {
        let Some(screen) = self.screens.get_mut(at) else {
            return;
        };
        let kept = Sheets::of(screen).and_then(|sheets| serde_json::to_string(&sheets).ok());
        if matches!(&screen.told_sheets, Told::Of(told) if *told == kept) {
            return;
        }
        screen.told_sheets = Told::Of(kept.clone());
        self.send_to(at, ToScreen::Sheets { kept });
    }
}
