// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a screen and the host have to agree on.

// For its `eprintln!`, which takes the place of the one of `std`.
#[macro_use]
extern crate redshift_os;

pub mod arguments;
pub mod contract;
pub mod envelope;
pub mod link;
pub mod marks;
pub mod message;
pub mod picture;
pub mod place;
pub mod reach;
#[cfg(test)]
mod samples;
