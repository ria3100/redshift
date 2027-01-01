// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Redshift's state and decisions, independent of the UI: projects, sessions, bots, the timeline of
//! a conversation, and how they are saved.

pub mod address;
pub mod agent;
pub mod attention;
pub mod bot;
pub mod carry_over;
pub mod clearing;
pub mod completion;
pub mod delegation;
pub mod detail;
pub mod draft;
pub mod errand;
pub mod find;
pub mod fold;
pub mod git;
pub mod icon;
pub mod id;
pub mod launched;
pub mod limit;
pub mod log;
pub mod lost;
pub mod machine;
pub mod memory;
pub mod operation;
pub mod output;
pub mod pull;
pub mod put_away;
pub mod queue;
pub mod quote;
pub mod recall;
pub mod rewind;
pub mod said;
pub mod saving;
pub mod schedule;
pub mod settings;
pub mod sidebar;
pub mod spent;
pub mod start;
pub mod store;
pub mod text;
pub mod timeline;
pub mod trigger;
pub mod usage;
pub mod watch;
pub mod workspace;
pub mod writing;
