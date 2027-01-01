// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What Redshift needs of the system, but for what is shown on the screen. No other crate without a
//! screen calls its APIs or goes by where it has things.
//!
//! What each system does in its own way is in a module of its name, and this file alone says which
//! one that is. What is taken from `system`, here and in the modules that are shared, is what it has
//! to have.

pub mod files;
pub mod group;
pub mod lock;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod process;
pub mod pty;
pub mod shell;
pub mod wait;

use std::fmt::Write as _;

#[cfg(target_os = "macos")]
use macos as system;

pub use system::app::{bundle_id, languages};
pub use system::main_thread::{after, on_main, run_main_loop, soon};
pub use system::places::{CURL, app_data, trash};
pub use system::text::{decomposed, sha256_digest};
pub use system::time::{time_offset, time_offset_in, time_zone};

/// Where a process came from, also one of another user.
pub mod ancestry {
    pub use crate::system::ancestry::{Ancestor, LOGIN_SERVERS, ancestor, far_ends, own_addresses};
}

/// What the user calls this computer, and what tells it from others.
pub mod computer {
    pub use crate::system::computer::{hardware, name};
}

/// Reads images and makes them smaller.
pub mod image {
    pub use crate::system::image::{
        FOR_AGENT, FOR_CHAT, Limits, fits, fitted, icon, image_at, image_in, pixels,
    };
}

/// What the system starts at login.
pub mod login_item {
    pub use crate::system::login_item::{Agent, State};
}

/// Who is at the other end of a socket.
pub mod peer {
    pub use crate::system::peer::{Token, has_argument, own_hash, peer, peer_user};
}

/// Keeps the computer from going to sleep.
pub mod power {
    pub use crate::system::power::StaysAwake;
}

/// Sockets between processes of this Mac.
pub mod local {
    pub use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};

    /// What a program that is started has as its input or output.
    pub fn stdio(stream: UnixStream) -> std::process::Stdio {
        std::os::fd::OwnedFd::from(stream).into()
    }
}

/// As the one of `std`, but goes on if nobody takes what is logged any more: a process can outlive
/// the terminal that it is from.
#[macro_export]
macro_rules! eprintln {
    ($($argument:tt)*) => {{
        use ::std::io::Write as _;
        let _ = ::std::writeln!(::std::io::stderr(), $($argument)*);
    }};
}

/// The SHA-256 of `bytes` in hexadecimal.
pub fn sha256(bytes: &[u8]) -> String {
    let digest = sha256_digest(bytes);
    digest.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}
