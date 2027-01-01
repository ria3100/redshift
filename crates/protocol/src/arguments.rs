// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What this program is started with to be something else than the app.

/// Makes this program the host.
pub const HOST_ARGUMENT: &str = "--host";

/// After [`HOST_ARGUMENT`]: the keeper started it, not the user.
pub const KEPT_ARGUMENT: &str = "--kept";

/// Makes this program the keeper.
pub const KEEP_ARGUMENT: &str = "--keep";

/// Makes this program a command about the host.
pub const COMMAND_ARGUMENT: &str = "host";

/// Makes this program the way in for an app on another machine. A mark for its first line follows.
pub const CONNECT_ARGUMENT: &str = "--connect";

/// After that mark: the user wants the host to start, though they stopped it.
pub const START_ARGUMENT: &str = "start";

/// Has the app of a debug build count as one on another Mac.
pub const AS_FAR: Option<&str> = if cfg!(debug_assertions) {
    Some("--as-far")
} else {
    None
};
