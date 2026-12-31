#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Writes the licenses of what is linked into the app: the Rust crates (cargo-about) to
# licenses/ThirdPartyLicenses.html, and the Rust standard library to licenses/RustStandardLibrary.html.
# licenses/Sparkle.txt is from the version in scripts/release.sh, which compares the two;
# licenses/libghostty-vt.txt is from the one in flake.nix, which a test in crates/vt compares;
# licenses/Symbols.txt is for the font that scripts/symbols.sh makes.
#
# Usage: scripts/licenses.sh [--check]
#   --check: only fail if they were written for other crates, or another Rust.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
if [[ -z "${IN_NIX_SHELL:-}" ]]; then
    exec nix develop "$root" -c "$root/scripts/licenses.sh" "$@"
fi
cd "$root"

page="licenses/ThirdPartyLicenses.html"

# "<name> v<version>" of each crate in the executable, without the ones of this repository.
crates="$(cargo tree -q --locked -e normal,no-proc-macro --target aarch64-apple-darwin -p redshift-shell-macos \
    --prefix none --no-dedupe -f '{p}' | grep -v ' (/' | sort -u)"
inputs="$({
    echo "$crates"
    rustc --version
    cat licenses/about.toml licenses/Sparkle.txt licenses/libghostty-vt.txt licenses/Symbols.txt \
        scripts/licenses.sh scripts/licenses.py
} | shasum -a 256 | cut -d ' ' -f 1)"

if [[ "${1:-}" == --check ]]; then
    if ! grep -qF "inputs: $inputs" "$page"; then
        echo "error: $page is out of date; run scripts/licenses.sh and commit what it writes" >&2
        exit 1
    fi
    exit
elif (($# > 0)); then
    echo "error: unknown option $1" >&2
    exit 1
fi

about="$(mktemp)"
trap 'rm -f "$about"' EXIT
cargo about generate --locked --offline --fail -c licenses/about.toml --format json -o "$about"
install -m 644 "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" licenses/RustStandardLibrary.html
python3 -I scripts/licenses.py "$about" "$inputs" "$page" <<<"$crates"
