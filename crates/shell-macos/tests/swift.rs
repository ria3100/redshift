// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Views that can be tried on their own, each with a program in `tests/swift` that shows nothing.

use std::path::Path;
use std::process::Command;

const FLAGS: [&str; 6] = [
    "-swift-version",
    "6",
    "-default-isolation",
    "MainActor",
    "-target",
    "arm64-apple-macos26.0",
];

#[test]
fn a_menu_marks_what_holds_when_a_choice_does_not_come_about() {
    let crate_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let program = Path::new(env!("CARGO_TARGET_TMPDIR")).join("answerable-picker");
    // As the build script does: a nix shell sets these to an SDK that Xcode's compiler cannot use.
    let status = Command::new("/usr/bin/xcrun")
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .args(["--sdk", "macosx", "swiftc", "-parse-as-library"])
        .args(FLAGS)
        .arg("-o")
        .arg(&program)
        .arg(crate_folder.join("swift/UI/Sources/AnswerablePicker.swift"))
        .arg(crate_folder.join("tests/swift/AnswerablePickerTest.swift"))
        .status()
        .unwrap();
    assert!(status.success());
    let output = Command::new(&program).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
}
