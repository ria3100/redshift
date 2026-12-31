// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The host without the app: it can do all that the host does, and has no window. It shows that the
//! host needs no screen, and is not in the app.

use redshift_host::COMMAND_ARGUMENT;

fn main() {
    let code = redshift_host::run(std::env::args_os().skip(1))
        // A command that says nothing is told how to use it.
        .or_else(|| redshift_host::run([COMMAND_ARGUMENT.into()]));
    std::process::exit(code.unwrap_or(1));
}
