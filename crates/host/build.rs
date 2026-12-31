// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Lists the UI string catalogs (`locales/<language>/*.ftl`) for `i18n` to embed.

use std::fmt::Write as _;
use std::path::Path;

fn main() {
    // As it is now: the script may have been built in another folder.
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    list_locales(Path::new(&manifest));
}

/// Writes `$OUT_DIR/locales.rs`: for each language directory, its `.ftl` files as `include_str!`.
fn list_locales(manifest: &Path) {
    let root = manifest.join("locales");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut languages: Vec<_> = std::fs::read_dir(&root)
        .expect("locales/ exists")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    languages.sort();
    let mut code = String::from("pub(crate) const CATALOGS: &[(&str, &[&str])] = &[\n");
    for language in &languages {
        println!("cargo:rerun-if-changed={}", language.display());
        let mut files: Vec<_> = std::fs::read_dir(language)
            .expect("readable language directory")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "ftl"))
            .collect();
        files.sort();
        let name = language
            .file_name()
            .and_then(|n| n.to_str())
            .expect("UTF-8 language directory name");
        let _ = writeln!(code, "    ({name:?}, &[");
        for file in &files {
            println!("cargo:rerun-if-changed={}", file.display());
            let _ = writeln!(
                code,
                "        include_str!({:?}),",
                file.display().to_string()
            );
        }
        code.push_str("    ]),\n");
    }
    code.push_str("];\n");
    let out = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    std::fs::write(Path::new(&out).join("locales.rs"), code).expect("writable OUT_DIR");
}
