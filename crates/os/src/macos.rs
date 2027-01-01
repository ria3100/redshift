// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What is done in its own way on macOS. Only the app uses what this module gives out itself; the
//! rest is given out by the modules that every system has.

pub(crate) mod ancestry;
pub(crate) mod app;
pub(crate) mod computer;
pub(crate) mod files;
pub(crate) mod image;
pub(crate) mod login_item;
pub(crate) mod main_thread;
pub mod network;
pub(crate) mod peer;
pub(crate) mod places;
pub(crate) mod power;
pub(crate) mod process;
pub(crate) mod pty;
pub(crate) mod shell;
pub(crate) mod text;
pub(crate) mod time;
pub(crate) mod wait;

pub use files::clone_file;
pub use login_item::open_login_items;
