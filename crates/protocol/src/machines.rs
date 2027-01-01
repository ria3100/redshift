// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The list of other machines. Only the app has it, so the host of one machine never learns of
//! another, and an app that connects to this one does not either.

use std::io::Result;

pub use redshift_core::machine::Machine;

use crate::place;

/// # Errors
///
/// It cannot be read. It may have some then, so it is not to be replaced.
pub fn load() -> Result<Vec<Machine>> {
    place::store().load_machines()
}

/// # Errors
///
/// It cannot be written.
pub fn save(machines: &[Machine]) -> Result<()> {
    place::store().save_machines(machines)
}
