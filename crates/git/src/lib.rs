// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Git through its command line: a worktree for each session, and what changed between two states
//! of a folder. Every call blocks, so run them off the main thread.

mod diff;
mod latest;
mod name;
mod origin;
mod pull;
mod remote;
mod repository;
mod rewind;

pub use diff::{Change, DiffLine, FileDiff, Hunk, LineKind};
pub use latest::{Base, Branches, RemoteBranch, main_in};
pub use name::{branch_name, chance_name, folder_name};
pub use pull::{Open, Source};
pub use repository::{
    Destination, Detached, Gone, Known, Left, Made, NewWorktree, Publication, PullBranch,
    Repository, Start, Stats, Unremoved, Unrestored,
};
pub use rewind::{Altered, Failure, Look, Moment, Moved, Pushed, Reach};
