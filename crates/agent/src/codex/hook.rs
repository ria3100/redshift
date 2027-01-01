// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The hook that has Codex ask the app before each edit. It is given at the start, besides the
//! user's hooks and settings, which stay as they are.
//!
//! Codex passes over a hook that is not trusted without a word, so this one is looked up and trusted
//! for the conversation before that opens. If it is not there, nothing could hold back an edit.

use redshift_core::delegation::REFUSED;
use serde_json::{Value, json};

use crate::{GATE_ARGUMENT, Gate, Host, quoted};

/// The first version in which an edit does not go through when its hook fails.
pub(super) const SINCE: [u64; 3] = [0, 173, 0];
pub(super) const SINCE_NAME: &str = "0.173.0";

/// The tool for edits.
const EDITOR: &str = "apply_patch";
/// In seconds.
const PATIENCE: u32 = 60;

const ALLOWED: &str = "allowed";
/// The app has to say that an edit is allowed, in its own word: what else is written, as by the
/// user's shell when it starts, counts for nothing. Codex holds back an edit at the status 2 with a
/// reason. Otherwise this says nothing, so that Codex asks about the edit as it does without a hook.
const SCRIPT: &str = r#"[ "$("$1" "$2" "$3" "$4")" = "$5" ] || { echo "$6" >&2; exit 2; }"#;

pub(super) fn gate() -> Gate {
    Gate {
        file: None,
        allows: ALLOWED.to_owned(),
        refuses: "refused".to_owned(),
    }
}

/// Codex runs it with the user's shell, whichever that is.
pub(super) fn command(host: &Host) -> String {
    let protocol = host.protocol.to_string();
    let words = [
        "/bin/sh",
        "-c",
        SCRIPT,
        "redshift",
        &host.executable.to_string_lossy(),
        GATE_ARGUMENT,
        &host.gate.to_string_lossy(),
        &protocol,
        ALLOWED,
        REFUSED,
    ];
    words.map(quoted).join(" ")
}

pub(super) fn setting(host: &Host) -> String {
    // A string of JSON is one of TOML too.
    let command = json!(command(host));
    format!(
        "hooks.PreToolUse=[{{matcher=\"{EDITOR}\",hooks=[{{type=\"command\",command={command},\
         timeout={PATIENCE},onFailure=\"block\"}}]}}]"
    )
}

/// What the conversation's settings say so that Codex runs it. `None` if what `hooks/list` told does
/// not have it, as when the user or an organization turned hooks off.
pub(super) fn trusted(listed: &Value, host: &Host) -> Option<Value> {
    let command = command(host);
    let folders = listed["data"].as_array()?;
    let mut hooks = folders
        .iter()
        .filter_map(|folder| folder["hooks"].as_array())
        .flatten();
    let own = hooks.find(|hook| {
        hook["source"] == "sessionFlags"
            && hook["eventName"] == "preToolUse"
            && hook["matcher"] == EDITOR
            && hook["handlerType"] == "command"
            && hook["command"] == *command
            && hook["async"] != true
    })?;
    let (key, hash) = (own["key"].as_str()?, own["currentHash"].as_str()?);
    Some(json!({ key: { "enabled": true, "trusted_hash": hash } }))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use redshift_core::id::new_id;

    use super::*;

    fn host(executable: PathBuf) -> Host {
        Host {
            folder: "/w".into(),
            executable,
            protocol: 3,
            socket: "/run/tools".into(),
            token: "secret".into(),
            gate: "/run/it's a gate".into(),
            gate_files: "/run/hooks".into(),
            resolve: |path: &Path| Some(path.to_path_buf()),
        }
    }

    #[test]
    fn an_edit_goes_through_only_if_the_app_says_so() {
        let folder = std::env::temp_dir().join(format!("it's {}", new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("redshift");
        let command = command(&host(program.clone()));
        let run = |shell: &str, before: &str| {
            let line = format!("{before}{command}");
            let done = Command::new(shell).args(["-c", &line]).output().unwrap();
            let expected = if before.is_empty() { "" } else { "allowed\n" };
            assert_eq!(String::from_utf8(done.stdout).unwrap(), expected);
            let said = String::from_utf8(done.stderr).unwrap();
            (done.status.code(), said.contains(REFUSED))
        };
        assert_eq!(run("/bin/sh", ""), (Some(2), true), "no program");
        let asks = r#"[ "$*" = "--ask-to-edit /run/it's a gate 3" ] || exit 9"#;
        for (says, is_allowed) in [
            ("echo allowed", true),
            ("echo refused", false),
            ("exit 1", false),
            ("true", false),
            ("echo allowed, or not", false),
        ] {
            std::fs::write(&program, format!("#!/bin/sh\n{asks}\n{says}\n")).unwrap();
            let runs = std::fs::Permissions::from_mode(0o700);
            std::fs::set_permissions(&program, runs).unwrap();
            let expected = if is_allowed {
                (Some(0), false)
            } else {
                (Some(2), true)
            };
            for shell in ["/bin/sh", "/bin/zsh", "/bin/bash"] {
                assert_eq!(run(shell, ""), expected, "{shell}: {says}");
                assert_eq!(run(shell, "echo allowed; "), expected, "{shell}: {says}");
            }
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
