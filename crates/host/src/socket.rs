// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where the host listens for screens. Only this program itself gets in: an agent runs as the same
//! user, and could otherwise approve what it asks for.

use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use crate::macos::process::{own_user, peer, peer_user};
use crate::macos::sha256;
use crate::profile;

const NAME: &str = "host.sock";
/// Characters of a hash that tells the folders of different data apart.
const HASH_LENGTH: usize = 16;

/// Where the socket can be: with the data, or else in a temporary folder, as the path of a socket
/// has room for about 100 bytes.
fn places(data: &Path) -> [PathBuf; 2] {
    let hash = sha256(data.as_os_str().as_encoded_bytes());
    let folder = format!("redshift-host-{}", &hash[..HASH_LENGTH]);
    [data.to_owned(), std::env::temp_dir().join(folder)].map(|folder| folder.join(NAME))
}

/// The socket, which is gone when this is dropped.
pub(crate) struct Door {
    path: PathBuf,
}

impl Door {
    pub(crate) fn open(data: &Path) -> Result<(Self, UnixListener)> {
        let [with_data, apart] = places(data);
        let listener = listen(&with_data).map(|listener| (with_data, listener));
        let (path, listener) =
            listener.or_else(|_| Ok::<_, Error>((apart.clone(), listen(&apart)?)))?;
        Ok((Self { path }, listener))
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        // It stays if it has data.
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

fn listen(path: &Path) -> Result<UnixListener> {
    SocketAddr::from_pathname(path)?;
    if let Some(folder) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
        if !is_private(folder)? {
            return Err(Error::from(ErrorKind::PermissionDenied));
        }
    }
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Whether only this user gets into the folder.
fn is_private(folder: &Path) -> Result<bool> {
    let folder = folder.symlink_metadata()?;
    Ok(folder.is_dir() && folder.uid() == own_user() && folder.mode() & 0o777 == 0o700)
}

/// Connects a screen to the host of the same data.
///
/// # Errors
///
/// No host listens there that may be trusted.
pub fn connect() -> Result<UnixStream> {
    connect_to(&profile::data())
}

fn connect_to(data: &Path) -> Result<UnixStream> {
    let mut last = Error::from(ErrorKind::NotFound);
    for path in places(data) {
        match UnixStream::connect(path) {
            Ok(stream) if is_own(&stream) => return Ok(stream),
            Ok(_) => last = Error::from(ErrorKind::PermissionDenied),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// Whether this process is at the other end too.
pub(crate) fn is_own(stream: &UnixStream) -> bool {
    peer_user(stream) == Some(own_user())
        && peer(stream).is_some_and(|peer| u32::try_from(peer) == Ok(std::process::id()))
}

#[cfg(test)]
mod tests {
    use redshift_core::id::new_id;

    use super::*;

    /// Below `/tmp`, where a path can be short.
    fn folder(name: &str) -> PathBuf {
        let folder = Path::new("/tmp").join(format!("redshift-{}", &new_id()[..8]));
        folder.join(name)
    }

    fn mode(path: &Path) -> u32 {
        path.symlink_metadata().unwrap().mode() & 0o777
    }

    #[test]
    fn only_the_user_reaches_the_socket() {
        let data = folder("data");
        // One that was left there.
        std::fs::create_dir_all(data.parent().unwrap()).unwrap();
        for _ in 0..2 {
            let (door, _listener) = Door::open(&data).unwrap();
            assert_eq!(door.path, data.join(NAME));
            assert_eq!((mode(&data), mode(&door.path)), (0o700, 0o600));
            assert!(connect_to(&data).is_ok());
            std::mem::forget(door);
        }
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn a_long_path_or_an_open_folder_is_not_used() {
        let (long, open) = (folder(&"long".repeat(40)), folder("open"));
        std::fs::create_dir_all(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        for data in [long, open] {
            let (door, listener) = Door::open(&data).unwrap();
            let apart = places(&data)[1].clone();
            assert_eq!(door.path, apart);
            assert_eq!(mode(apart.parent().unwrap()), 0o700);
            let screen = connect_to(&data).unwrap();
            let (guest, _) = listener.accept().unwrap();
            assert!(is_own(&screen) && is_own(&guest));
            drop(door);
            assert!(!apart.parent().unwrap().exists());
            let _ = std::fs::remove_dir_all(data.parent().unwrap());
        }
    }

    #[test]
    fn another_process_is_refused() {
        let data = folder("data");
        let (door, listener) = Door::open(&data).unwrap();
        let mut other = std::process::Command::new("/usr/bin/nc")
            .arg("-U")
            .arg(&door.path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let (guest, _) = listener.accept().unwrap();
        assert!(!is_own(&guest));
        let _ = other.kill();
        let _ = other.wait();
        drop(door);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }
}
