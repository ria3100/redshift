// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a screen and the host have to agree on.

pub mod arguments;
pub mod contract;
pub mod envelope;
mod flow;
pub mod known_hosts;
pub mod layout;
pub mod link;
pub mod machines;
pub mod marks;
pub mod message;
pub mod opening;
pub mod picture;
pub mod place;
pub mod reach;
#[cfg(test)]
mod samples;
pub mod ssh;
