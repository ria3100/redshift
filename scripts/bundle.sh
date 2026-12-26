#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Builds Redshift into target/<profile>/Redshift.app (a test build into Redshift Test.app).
#
# Usage: scripts/bundle.sh [--release] [--test]
#   --test: a test build, with the bundle ID <ID>.test. It always runs with a temporary profile, so it
#           keeps apart from the installed app's data.
# Run: open target/debug/Redshift.app
#      (run Contents/MacOS/redshift in it directly to see logs)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
if [[ -z "${IN_NIX_SHELL:-}" ]]; then
    exec nix develop "$root" -c "$root/scripts/bundle.sh" "$@"
fi

# macOS keys data and permissions to it, so it must not change after release.
BUNDLE_ID="io.github.ria3100.redshift"

name="Redshift"
profile="debug"
cargo_args=()
unset REDSHIFT_BUNDLE_ID
for arg in "$@"; do
    case "$arg" in
    --release)
        profile="release"
        cargo_args+=(--release)
        ;;
    --test)
        BUNDLE_ID="$BUNDLE_ID.test"
        name="Redshift Test"
        export REDSHIFT_BUNDLE_ID="$BUNDLE_ID"
        ;;
    *)
        echo "error: unknown option $arg" >&2
        exit 1
        ;;
    esac
done

cd "$root"
cargo build -q -p redshift-shell-macos ${cargo_args[@]+"${cargo_args[@]}"}
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"

app="$root/target/$profile/$name.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
# Delete before copying: rewriting a signed file in place gets the app killed at launch.
rm -f "$contents/MacOS/redshift"
cp "$root/target/$profile/redshift" "$contents/MacOS/redshift"

# The Nix toolchain links its own copy of Apple's libiconv (same exports and compatibility version as the
# OS's); point the executable at the OS's. Stop if anything else outside the OS is loaded.
binary="$contents/MacOS/redshift"
while read -r dylib; do
    if [[ "$dylib" == /nix/store/*-libiconv-*/lib/libiconv.2.dylib ]]; then
        install_name_tool -change "$dylib" /usr/lib/libiconv.2.dylib "$binary" 2>&1 |
            { grep -v 'invalidate the code signature' >&2 || true; }
    fi
done < <(otool -L "$binary" | tail -n +2 | awk '{print $1}')
outside="$(otool -L "$binary" | tail -n +2 | awk '{print $1}' | grep -v -E '^(/usr/lib/|/System/)' || true)"
if [[ -n "$outside" ]]; then
    echo "error: redshift loads outside /usr/lib and /System:" >&2
    echo "$outside" >&2
    exit 1
fi

plist="$contents/Info.plist"
cp "$root/crates/shell-macos/Info.plist" "$plist"
set_key() { plutil -replace "$1" -string "$2" "$plist"; }
set_key CFBundleIdentifier "$BUNDLE_ID"
set_key CFBundleExecutable redshift
set_key CFBundleDisplayName "$name"
set_key CFBundlePackageType APPL
set_key CFBundleShortVersionString "$version"
set_key CFBundleVersion "$version"
set_key CFBundleDevelopmentRegion en
set_key LSMinimumSystemVersion 26.0
set_key NSPrincipalClass NSApplication
plutil -replace NSHighResolutionCapable -bool true "$plist"
plutil -lint -s "$plist"

# One .lproj per UI language, so macOS knows the app's localizations (the UI language follows them).
for dir in "$root"/crates/shell-macos/locales/*/; do
    mkdir -p "$contents/Resources/$(basename "$dir").lproj"
done

codesign --force --sign - --identifier "$BUNDLE_ID" "$app" 2>&1 | { grep -v 'replacing existing signature' >&2 || true; }
echo "$app"
