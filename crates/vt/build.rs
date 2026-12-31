// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Links libghostty-vt, which flake.nix fetches.

use std::path::Path;

const FOLDER: &str = "LIBGHOSTTY_VT";

fn main() {
    println!("cargo:rerun-if-env-changed={FOLDER}");
    let folder = std::env::var(FOLDER).unwrap_or_default();
    assert!(
        Path::new(&folder).join("libghostty-vt.a").is_file(),
        "{FOLDER} does not name a folder with libghostty-vt.a. The development shell sets it: \
         run `nix develop` first, or use scripts/check.sh and scripts/bundle.sh, which do that \
         themselves."
    );
    println!("cargo:rustc-link-search=native={folder}");
    println!("cargo:rustc-link-lib=static:-bundle=ghostty-vt");
}
