// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How the user arranged the sidebar of the app on this Mac.

use std::io::Result;

pub use redshift_core::sidebar::Layout;

use crate::place;

/// # Errors
///
/// It cannot be read.
pub fn load() -> Result<Layout> {
    place::store().load_layout()
}

/// # Errors
///
/// It cannot be written.
pub fn save(layout: &Layout) -> Result<()> {
    place::store().save_layout(layout)
}
