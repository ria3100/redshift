// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a screen decides by itself, whatever draws it. It relies on neither the host nor AppKit.
//! [`App`](app::App) takes in what happens and tells what is to be done; [`Wire`](wire::Wire) does
//! what of it needs no window.

// One in each line, as `scripts/check.sh` reads them.
pub use redshift_core::address;
pub use redshift_core::fold;
pub use redshift_core::log;
pub use redshift_core::text::visible;

pub mod about_host;
pub mod alarms;
pub mod app;
pub mod asking;
mod bringing;
mod clock;
pub mod connection;
mod contrast;
pub mod dialog;
pub mod drafts;
pub mod guard;
pub mod hosts;
pub mod leaving;
pub mod machine;
pub mod menus;
mod not_done;
pub mod paste;
mod picking;
mod pictures;
pub mod pointer;
pub mod put_away;
pub mod questions;
pub mod quitting;
pub mod replica;
pub mod report;
mod screen;
mod sidebar;
pub mod typing;
pub mod wire;
