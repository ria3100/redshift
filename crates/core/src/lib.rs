// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Redshift's state and decisions, independent of the UI: projects, tasks, bots, the timeline of
//! a conversation, and how they are saved.

pub mod git;
pub mod id;
pub mod store;
pub mod timeline;
pub mod workspace;
